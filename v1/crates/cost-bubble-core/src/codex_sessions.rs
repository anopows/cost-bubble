use std::collections::{HashSet, BTreeSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, UNIX_EPOCH};

use chrono::{DateTime, Duration as ChronoDuration, Local, NaiveDate, Utc};
use memmap2::Mmap;
use percent_encoding::percent_decode_str;
use regex::Regex;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::local_database::sqlite_file_uri;
use crate::local_usage::TokenDetail;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RecentChat {
    pub id: String,
    pub title: String,
    pub updated: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
}

fn state_db_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^state_(\d+)\.sqlite$").unwrap())
}

fn owner_route_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\bownerRoutePath=(\S+)").unwrap())
}

fn rfind_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .rposition(|window| window == needle)
}

pub fn selected_id(codex_home: &Path, logs_dir: &Path) -> Option<String> {
    selected_from_sources(codex_home, std::iter::once(logs_dir))
}

pub(crate) fn selected_from_sources<'a>(
    codex_home: &Path,
    roots: impl Iterator<Item = &'a Path>,
) -> Option<String> {
    // Modern Codex can stop emitting browser sidebar events entirely.
    // A saved home/draft route also wins over an older chat in those logs.
    if let Some(saved) = desktop_setting(codex_home, "desktop-last-route-v1") {
        let route = saved.as_str().or_else(|| saved.get("route")?.as_str())?;
        return local_thread(codex_home, route);
    }
    // On New chat, desktop builds with workspace drafts *remove* the
    // route. Only older profiles should fall back to sidebar events.
    if desktop_setting(codex_home, "thread-workspace-draft-tabs-v1").is_some() {
        return None;
    }
    let marker = b"IAB_LIFECYCLE received browser sidebar owner sync ";
    let mut days: BTreeSet<NaiveDate> = BTreeSet::new();
    let local_today = Local::now().date_naive();
    let utc_today = Utc::now().date_naive();
    for base in [local_today, utc_today] {
        for i in 0..3 {
            days.insert(base - ChronoDuration::days(i));
        }
    }

    let mut files: Vec<(f64, PathBuf)> = Vec::new();
    for (logs_dir, day) in roots.flat_map(|root| days.iter().map(move |day| (root, day))) {
        let dir = logs_dir
            .join(day.format("%Y").to_string())
            .join(day.format("%m").to_string())
            .join(day.format("%d").to_string());
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !name.contains("-t0-") || !name.ends_with(".log") {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                if let Ok(mod_time) = meta.modified() {
                    if let Ok(dur) = mod_time.duration_since(UNIX_EPOCH) {
                        files.push((dur.as_secs_f64(), path));
                    }
                }
            }
        }
    }

    files.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    let mut latest: Option<(String, String)> = None;
    let mut latest_time: Option<f64> = None;

    for (modified, path) in files {
        if let Some(lt) = latest_time {
            if modified + 2.0 < lt {
                break;
            }
        }
        let Ok(file) = File::open(&path) else {
            continue;
        };
        let Ok(meta) = file.metadata() else {
            continue;
        };
        if meta.len() == 0 {
            continue;
        }
        // SAFETY: read-only mapping of log file; we handle truncation/empty checks conservatively.
        let Ok(mapped) = (unsafe { Mmap::map(&file) }) else {
            continue;
        };
        let mut end = mapped.len();
        while end > 0 {
            let Some(pos) = rfind_bytes(&mapped[..end], marker) else {
                break;
            };
            let stop = mapped[pos..end]
                .iter()
                .position(|&b| b == b'\n')
                .map(|rel| pos + rel)
                .unwrap_or(end);
            if let Ok(segment) = std::str::from_utf8(&mapped[pos..stop]) {
                if let Some(caps) = owner_route_re().captures(segment) {
                    let route_val = caps[1].to_string();
                    let start = mapped[..pos]
                        .iter()
                        .rposition(|&b| b == b'\n')
                        .map(|i| i + 1)
                        .unwrap_or(0);
                    let stamp_end = (start + 24).min(mapped.len());
                    if let Ok(stamp) = std::str::from_utf8(&mapped[start..stamp_end]) {
                        let stamp_str = stamp.to_string();
                        if latest.as_ref().is_none_or(|prev| stamp_str > prev.0) {
                            latest_time = DateTime::parse_from_rfc3339(&stamp_str)
                                .ok()
                                .map(|dt| dt.timestamp() as f64 + dt.timestamp_subsec_nanos() as f64 / 1e9);
                            latest = Some((stamp_str, route_val));
                        }
                    }
                    break;
                }
            }
            end = pos;
        }
    }

    let (_, route) = latest?;
    local_thread(codex_home, &route)
}

fn desktop_setting(home: &Path, key: &str) -> Option<Value> {
    let db = home.join(".codex-global-state.sqlite");
    if !db.is_file() {
        return None;
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(sqlite_file_uri(&db, "mode=ro"), flags).ok()?;
    conn.busy_timeout(Duration::from_millis(100)).ok()?;
    let mut stmt = conn.prepare("SELECT value FROM settings WHERE key=?1 LIMIT 2").ok()?;
    let mut rows = stmt.query([key]).ok()?;
    let text: String = rows.next().ok()??.get(0).ok()?;
    // Never attribute activity to an arbitrary account on a shared machine.
    if rows.next().ok()?.is_some() {
        return Some(Value::Null);
    }
    Some(serde_json::from_str(&text).unwrap_or(Value::Null))
}

fn local_thread(codex_home: &Path, route: &str) -> Option<String> {
    let rest = route.strip_prefix("/local/")?;
    let raw_key = rest.split('?').next()?.split('/').next()?;
    let decoded = percent_decode_str(raw_key).decode_utf8().ok()?.into_owned();
    let key = if decoded.starts_with("client-new-thread:") {
        let map = desktop_setting(codex_home, "client-thread-bindings-v1")?;
        map.get(&decoded)?.as_str()?.to_string()
    } else {
        decoded
    };

    Uuid::parse_str(&key).ok().map(|u| u.to_string())
}

pub fn connect(codex_home: &Path) -> rusqlite::Result<Connection> {
    let mut databases: Vec<(u64, PathBuf)> = Vec::new();
    if let Ok(entries) = fs::read_dir(codex_home) {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                if let Some(caps) = state_db_re().captures(name) {
                    if let Ok(num) = caps[1].parse::<u64>() {
                        databases.push((num, path));
                    }
                }
            }
        }
    }
    databases.sort_by(|a, b| b.0.cmp(&a.0));
    let Some((_, best)) = databases.first() else {
        return Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN),
            Some("No Codex state database".to_string()),
        ));
    };
    let uri = sqlite_file_uri(best, "mode=ro");
    let flags =
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(&uri, flags)?;
    let _ = conn.busy_timeout(Duration::from_millis(400));
    Ok(conn)
}

fn resolve_label(
    explicit: Option<&str>,
    agent_path: Option<&str>,
    nickname: Option<&str>,
) -> String {
    if let Some(s) = explicit {
        if !s.trim().is_empty() {
            return s.to_string();
        }
    }
    if let Some(p) = agent_path {
        if !p.trim().is_empty() {
            let mut parts: Vec<&str> = p
                .trim()
                .trim_matches('/')
                .split('/')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            if parts.first().is_some_and(|first| first.eq_ignore_ascii_case("root")) {
                parts.remove(0);
            }
            if let Some(last) = parts.last() {
                return (*last).to_string();
            }
        }
    }
    if let Some(nick) = nickname {
        if !nick.trim().is_empty() {
            return nick.trim().to_string();
        }
    }
    "Codex chat".to_string()
}

pub fn chats(
    codex_home: &Path,
    session: Option<&str>,
    limit: usize,
    extra_ids: &HashSet<String>,
) -> rusqlite::Result<Vec<RecentChat>> {
    let conn = connect(codex_home)?;
    let mut columns: HashSet<String> = HashSet::new();
    {
        let mut stmt = conn.prepare("PRAGMA table_info(threads)")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
        for col in rows.flatten() {
            columns.insert(col);
        }
    }

    let explicit_title = if columns.contains("name") {
        "coalesce(nullif(name,''),nullif(title,''))"
    } else {
        "nullif(title,'')"
    };
    let agent_path_col = if columns.contains("agent_path") {
        "nullif(agent_path,'')"
    } else {
        "NULL"
    };
    let agent_nick_col = if columns.contains("agent_nickname") {
        "nullif(agent_nickname,'')"
    } else {
        "NULL"
    };
    let updated = if columns.contains("updated_at_ms") {
        "coalesce(updated_at_ms/1000.0,updated_at)"
    } else {
        "updated_at"
    };

    let mut filters = vec!["archived=0".to_string()];
    if session.is_none() {
        if columns.contains("source") {
            filters.push(r#"coalesce(source,'') not like '{"subagent"%'"#.to_string());
        }
        if columns.contains("model") {
            filters.push("coalesce(model,'') != 'codex-auto-review'".to_string());
        }
        if columns.contains("thread_source") {
            filters.push("coalesce(thread_source,'') not in ('subagent','guardian_review')".to_string());
        }
        if columns.contains("attached_thread_parent_id") {
            filters.push("coalesce(attached_thread_parent_id,'')=''".to_string());
        }
        let has_edges: bool = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE name='thread_spawn_edges'",
                [],
                |_| Ok(true),
            )
            .unwrap_or(false);
        if has_edges {
            filters.push(
                "not exists(select 1 from thread_spawn_edges where child_thread_id=threads.id)"
                    .to_string(),
            );
        }
    } else {
        filters.push("id=?1".to_string());
    }

    let sql_limit = limit as i64;
    let query = format!(
        "SELECT id,{explicit_title},{agent_path_col},{agent_nick_col},{updated} FROM threads WHERE {} ORDER BY {updated} DESC,id LIMIT {}",
        filters.join(" AND "),
        if session.is_some() { "?2" } else { "?1" }
    );

    let mut stmt = conn.prepare(&query)?;
    let mapped = |row: &rusqlite::Row<'_>| -> rusqlite::Result<(String, Option<String>, Option<String>, Option<String>, Option<f64>)> {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
        ))
    };

    let mut rows_vec: Vec<_> = if let Some(sid) = session {
        stmt.query_map(rusqlite::params![sid, sql_limit], mapped)?
            .filter_map(Result::ok)
            .collect()
    } else {
        stmt.query_map(rusqlite::params![sql_limit], mapped)?
            .filter_map(Result::ok)
            .collect()
    };

    // Daily usage can include archived chats. Look up just those requested IDs
    // outside the recent list, without scanning all historical titles.
    if session.is_none() && !extra_ids.is_empty() {
        let mut missing = extra_ids.clone();
        for (id, ..) in &rows_vec {
            missing.remove(id);
        }
        filters[0] = "id=?1".to_string();
        let mut lookup = conn.prepare(&format!(
            "SELECT id,{explicit_title},{agent_path_col},{agent_nick_col},{updated} FROM threads WHERE {}",
            filters.join(" AND ")
        ))?;
        for id in missing {
            match lookup.query_row([id], mapped) {
                Ok(row) => rows_vec.push(row),
                Err(rusqlite::Error::QueryReturnedNoRows) => {}
                Err(err) => return Err(err),
            }
        }
    }
    let out = rows_vec.into_iter().map(|(key, explicit, apath, nick, stamp)| RecentChat {
        id: key,
        title: resolve_label(explicit.as_deref(), apath.as_deref(), nick.as_deref()),
        updated: stamp,
        route: None,
    }).collect();
    Ok(out)
}

pub fn detail(codex_home: &Path, session: &str) -> rusqlite::Result<Option<TokenDetail>> {
    let conn = connect(codex_home)?;
    let row: Option<(Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT rollout_path, model FROM threads WHERE id=?1",
            [session],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .or_else(|_| conn.query_row(
            "SELECT rollout_path FROM threads WHERE id=?1",
            [session],
            |r| Ok((r.get(0)?, None)),
        ))
        .ok();
    let Some((rollout_path, db_model)) = row else {
        return Ok(None);
    };

    let mut result = TokenDetail {
        context: None,
        model: db_model.clone(),
        context_window: None,
        cached_input: None,
        fresh_input: None,
        tier_threshold: None,
        tier_multiplier: None,
    };

    let mut path = PathBuf::from(rollout_path.unwrap_or_default());
    if !path.is_file() && path.extension().is_some_and(|e| e == "jsonl") {
        path.set_extension("jsonl.zst");
    }
    let mut buf = Vec::new();
    let mut reader: Box<dyn BufRead> = if path.extension().is_some_and(|e| e == "zst") {
        let Ok(reader) = crate::reviewer_records::open_jsonl_reader(&path) else {
            return Ok(Some(result));
        };
        reader
    } else {
        if !path.extension().is_some_and(|e| e == "jsonl") {
            return Ok(Some(result));
        }
        let Ok(mut file) = File::open(&path) else {
            return Ok(Some(result));
        };
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        let offset = size.saturating_sub(4 * 1024 * 1024);
        let _ = file.seek(SeekFrom::Start(offset));
        let mut reader = BufReader::new(file);
        if offset > 0 {
            let _ = reader.read_until(b'\n', &mut buf);
        }
        Box::new(reader)
    };

    let mut turn: Option<String> = None;
    let mut window: Option<i64> = None;
    let mut current_model = db_model;

    loop {
        buf.clear();
        let Ok(n) = reader.read_until(b'\n', &mut buf) else {
            break;
        };
        if n == 0 {
            break;
        }
        let Ok(line) = std::str::from_utf8(&buf) else {
            continue;
        };
        if !line.contains("\"token_usage_record\"")
            && !line.contains("\"token_count\"")
            && !line.contains("\"task_started\"")
            && !line.contains("\"turn_context\"")
        {
            continue;
        }
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let kind = event.get("type").and_then(Value::as_str).unwrap_or("");
        let Some(payload) = event.get("payload").and_then(Value::as_object) else {
            continue;
        };
        let event_kind = if kind == "event_msg" {
            payload.get("type").and_then(Value::as_str)
        } else {
            None
        };
        if !matches!(kind, "turn_context" | "token_usage_record")
            && !matches!(event_kind, Some("task_started") | Some("token_count"))
        {
            continue;
        }
        if kind == "turn_context" {
            if let Some(m) = payload
                .get("model")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                current_model = Some(m.to_string());
            }
        }
        if let Some(tid) = payload
            .get("turn_id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            if turn.as_deref() != Some(tid) {
                turn = Some(tid.to_string());
                window = None;
            }
        }
        let info_val = if event_kind == Some("token_count") {
            payload.get("info").and_then(Value::as_object)
        } else {
            Some(payload)
        };
        if let Some(info) = info_val {
            if let Some(limit) = info.get("model_context_window").and_then(Value::as_i64) {
                if limit > 0 {
                    window = Some(limit);
                }
            }
        }
        let usage = if kind == "token_usage_record" {
            payload.get("usage").and_then(Value::as_object)
        } else {
            info_val.and_then(|i| i.get("last_token_usage").and_then(Value::as_object))
        };
        if let Some(u) = usage {
            if let Some(count) = u.get("input_tokens").and_then(Value::as_i64) {
                if count >= 0 {
                    result.context = Some(count);
                    let rec_model = if kind == "token_usage_record" {
                        payload
                            .get("model")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                    } else {
                        None
                    };
                    if let Some(rm) = rec_model {
                        result.model = Some(rm.to_string());
                    } else if current_model.is_some() {
                        result.model = current_model.clone();
                    }
                    if let Some(cached) = u.get("cached_input_tokens").and_then(Value::as_i64) {
                        if cached >= 0 {
                            let c = cached.min(count);
                            result.cached_input = Some(c);
                            result.fresh_input = Some((count - c).max(0));
                        } else {
                            result.cached_input = None;
                            result.fresh_input = None;
                        }
                    } else {
                        result.cached_input = None;
                        result.fresh_input = None;
                    }
                    result.context_window = window;
                }
            }
        }
    }

    Ok(Some(result))
}
