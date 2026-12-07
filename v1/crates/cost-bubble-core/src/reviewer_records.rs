use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReviewRecord {
    pub parent: Option<String>,
    pub calls: i64,
    #[serde(default)]
    pub file: Vec<u64>,
}

/// Open a `.jsonl` or `.jsonl.zst` file as a buffered line reader.
pub fn open_jsonl_reader(path: &Path) -> io::Result<Box<dyn BufRead>> {
    let file = File::open(path)?;
    if path.extension().and_then(|e| e.to_str()) == Some("zst") {
        let decoder = zstd::stream::read::Decoder::new(file)?;
        Ok(Box::new(BufReader::new(decoder)))
    } else {
        Ok(Box::new(BufReader::new(file)))
    }
}

fn file_sig(path: &Path) -> io::Result<Vec<u64>> {
    let meta = fs::metadata(path)?;
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(vec![meta.ino(), meta.len(), mtime_ns])
    }
    #[cfg(not(unix))]
    {
        Ok(vec![0, meta.len(), mtime_ns])
    }
}

pub fn scan_reviewer_rollout(path: &Path, session: &str) -> io::Result<(Option<String>, i64)> {
    let mut reader = open_jsonl_reader(path)?;
    let mut parent: Option<String> = None;
    let mut modern: i64 = 0;
    let mut legacy: i64 = 0;
    let mut buf = Vec::new();

    loop {
        buf.clear();
        let n = reader.read_until(b'\n', &mut buf)?;
        if n == 0 {
            break;
        }
        let Ok(line) = std::str::from_utf8(&buf) else {
            continue;
        };
        if !line.contains("\"session_meta\"")
            && !line.contains("\"token_usage_record\"")
            && !line.contains("\"token_count\"")
        {
            continue;
        }
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let etype = event.get("type").and_then(Value::as_str).unwrap_or("");
        let payload = event.get("payload").and_then(Value::as_object);
        if etype == "session_meta" {
            if let Some(p) = payload {
                let sid = p
                    .get("id")
                    .or_else(|| p.get("session_id"))
                    .and_then(Value::as_str);
                if sid == Some(session) {
                    if let Some(pid) = p
                        .get("parent_thread_id")
                        .or_else(|| p.get("forked_from_id"))
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        parent = Some(pid.to_string());
                    }
                }
            }
        } else if etype == "token_usage_record" {
            modern += 1;
        } else if etype == "event_msg" {
            if let Some(p) = payload {
                if p.get("type").and_then(Value::as_str) == Some("token_count")
                    && p.get("info").is_some_and(|v| !v.is_null())
                {
                    legacy += 1;
                }
            }
        }
    }

    Ok((parent, if modern > 0 { modern } else { legacy }))
}

pub fn review_index(
    paths: &HashMap<String, String>,
    cache_path: &Path,
) -> HashMap<String, ReviewRecord> {
    let previous: HashMap<String, ReviewRecord> = fs::read(cache_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();

    let mut result = HashMap::new();
    for (session, name) in paths {
        let mut path = PathBuf::from(name);
        if !path.is_file() {
            path = PathBuf::from(format!("{}.zst", name));
        }
        match file_sig(&path) {
            Ok(sig) => {
                let prev_entry = previous.get(session);
                if let Some(entry) = prev_entry {
                    if entry.file == sig {
                        result.insert(session.clone(), entry.clone());
                        continue;
                    }
                }
                match scan_reviewer_rollout(&path, session) {
                    Ok((parent, calls)) => {
                        if parent.is_none() {
                            if let Some(prev) = prev_entry {
                                if prev.parent.is_some() {
                                    result.insert(session.clone(), prev.clone());
                                    continue;
                                }
                            }
                        }
                        result.insert(
                            session.clone(),
                            ReviewRecord {
                                parent,
                                calls,
                                file: sig,
                            },
                        );
                    }
                    Err(_) => {
                        if let Some(prev) = prev_entry {
                            result.insert(session.clone(), prev.clone());
                        }
                    }
                }
            }
            Err(_) => {
                if let Some(prev) = previous.get(session) {
                    result.insert(session.clone(), prev.clone());
                }
            }
        }
    }

    if result != previous {
        if let Some(parent) = cache_path.parent() {
            if fs::create_dir_all(parent).is_ok() {
                if let Ok(mut tmp) = tempfile::NamedTempFile::new_in(parent) {
                    let write_ok = {
                        let mut writer = BufWriter::new(&mut tmp);
                        serde_json::to_writer(&mut writer, &result).is_ok() && writer.flush().is_ok()
                    };
                    if write_ok {
                        let _ = tmp.persist(cache_path);
                    }
                }
            }
        }
    }
    result
}
