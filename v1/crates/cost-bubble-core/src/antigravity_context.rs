use std::collections::{HashMap, HashSet};
use std::path::Path;

use chrono::DateTime;

use crate::local_database::open_read_only;
use crate::local_usage::CallRecord;

#[derive(Debug)]
enum FieldValue<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
}

fn read_varint(data: &[u8], mut offset: usize) -> Result<(u64, usize), ()> {
    let mut value: u64 = 0;
    for shift in (0..70).step_by(7) {
        if offset >= data.len() {
            break;
        }
        let byte = data[offset];
        offset += 1;
        value |= ((byte & 127) as u64) << shift;
        if byte < 128 {
            return Ok((value, offset));
        }
    }
    Err(())
}

fn iter_fields(data: &[u8]) -> Result<Vec<(u32, u8, FieldValue<'_>)>, ()> {
    let mut fields = Vec::new();
    let mut offset = 0;
    let total = data.len();
    while offset < total {
        let (tag, next_off) = read_varint(data, offset)?;
        offset = next_off;
        let wire = (tag & 7) as u8;
        let number = (tag >> 3) as u32;
        if number == 0 {
            return Err(());
        }
        if wire == 0 {
            let (val, next_off) = read_varint(data, offset)?;
            offset = next_off;
            fields.push((number, wire, FieldValue::Varint(val)));
        } else {
            let length = match wire {
                2 => {
                    let (len, next_off) = read_varint(data, offset)?;
                    offset = next_off;
                    len as usize
                }
                1 => 8,
                5 => 4,
                _ => return Err(()),
            };
            let end = offset.checked_add(length).ok_or(())?;
            if end > total {
                return Err(());
            }
            let slice = &data[offset..end];
            offset = end;
            fields.push((number, wire, FieldValue::Bytes(slice)));
        }
    }
    Ok(fields)
}

fn field_bytes<'a>(data: &'a [u8], number: u32) -> Result<Option<&'a [u8]>, ()> {
    for (fn_num, wire, val) in iter_fields(data)? {
        if fn_num == number && wire == 2 {
            if let FieldValue::Bytes(b) = val {
                return Ok(Some(b));
            }
        }
    }
    Ok(None)
}

fn field_varint(data: &[u8], number: u32) -> Result<Option<u64>, ()> {
    for (fn_num, wire, val) in iter_fields(data)? {
        if fn_num == number && wire == 0 {
            if let FieldValue::Varint(v) = val {
                return Ok(Some(v));
            }
        }
    }
    Ok(None)
}

fn decode_text(raw: &[u8]) -> String {
    std::str::from_utf8(raw)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn decode_packed_varints(data: &[u8]) -> Result<Vec<u64>, ()> {
    let mut values = Vec::new();
    let mut offset = 0;
    while offset < data.len() {
        let (v, next_off) = read_varint(data, offset)?;
        offset = next_off;
        values.push(v);
    }
    Ok(values)
}

fn decode_timestamp(wire: u8, val: &FieldValue<'_>) -> Option<f64> {
    match (wire, val) {
        (2, FieldValue::Bytes(bytes)) => {
            let text = decode_text(bytes);
            if !text.is_empty() {
                if let Ok(dt) = DateTime::parse_from_rfc3339(&text) {
                    return Some(dt.timestamp() as f64 + dt.timestamp_subsec_nanos() as f64 / 1e9);
                }
            }
            if let Ok(Some(seconds)) = field_varint(bytes, 1) {
                if seconds > 0 {
                    let nanos = field_varint(bytes, 2).ok().flatten().unwrap_or(0);
                    return Some(seconds as f64 + nanos as f64 / 1e9);
                }
            }
            None
        }
        (0, FieldValue::Varint(v)) if *v > 0 => {
            if *v >= 1_000_000_000_000 {
                Some(*v as f64 / 1000.0)
            } else {
                Some(*v as f64)
            }
        }
        _ => None,
    }
}

fn chat_model_name(chat: &[u8]) -> Result<(String, bool), ()> {
    let mut raw_model = String::new();
    let mut display_name = String::new();
    let mut attrs: HashMap<String, String> = HashMap::new();

    for (fn_num, wire, val) in iter_fields(chat)? {
        if fn_num == 19 && wire == 2 && raw_model.is_empty() {
            if let FieldValue::Bytes(b) = val {
                raw_model = decode_text(b);
            }
        } else if fn_num == 21 && wire == 2 && display_name.is_empty() {
            if let FieldValue::Bytes(b) = val {
                display_name = decode_text(b);
            }
        } else if fn_num == 20 && wire == 2 {
            if let FieldValue::Bytes(b) = val {
                if let (Ok(Some(kb)), Ok(Some(vb))) = (field_bytes(b, 1), field_bytes(b, 2)) {
                    let k = decode_text(kb);
                    let v = decode_text(vb);
                    if !k.is_empty() && !v.is_empty() {
                        attrs.insert(k, v);
                    }
                }
            }
        }
    }

    let model_enum = attrs.get("model_enum").cloned().unwrap_or_default();
    let estimated = display_name.is_empty()
        && raw_model.is_empty()
        && model_enum.starts_with("MODEL_PLACEHOLDER_");
    let model = if !raw_model.is_empty() {
        raw_model
    } else if !display_name.is_empty() {
        display_name
    } else if !model_enum.is_empty() {
        model_enum
    } else {
        "unknown".to_string()
    };
    Ok((model, estimated))
}

fn chat_created_at(chat: &[u8]) -> Option<f64> {
    let start = field_bytes(chat, 9).ok().flatten()?;
    for (fn_num, wire, val) in iter_fields(start).ok()? {
        if fn_num == 4 {
            return decode_timestamp(wire, &val);
        }
    }
    None
}

fn chat_context_window(chat: &[u8]) -> Option<i64> {
    let start = field_bytes(chat, 9).ok().flatten()?;
    let metadata = field_bytes(start, 10).ok().flatten()?;
    let limit = field_varint(metadata, 4).ok().flatten()?;
    if limit > 0 && limit <= i32::MAX as u64 {
        Some(limit as i64)
    } else {
        None
    }
}

fn step_timestamp(blob: &[u8]) -> Option<f64> {
    for (fn_num, wire, val) in iter_fields(blob).ok()? {
        if fn_num == 1 {
            return decode_timestamp(wire, &val);
        }
    }
    None
}

pub(crate) fn is_acp_conversation(path: &Path) -> bool {
    path.parent()
        .is_some_and(|dir| dir.ends_with("antigravity-acp/conversations"))
}

/// Read deduplicated model-usage calls from an Antigravity conversation SQLite DB.
pub fn parse_calls(database: &Path) -> rusqlite::Result<Vec<CallRecord>> {
    if !database.is_file() {
        return Ok(Vec::new());
    }
    let db = open_read_only(database)?;
    let mut stmt = db.prepare("SELECT idx, data FROM gen_metadata ORDER BY idx")?;
    let rows: Vec<(i64, Vec<u8>)> = stmt
        .query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?))
        })?
        .filter_map(Result::ok)
        .collect();

    let acp = is_acp_conversation(database);
    let mut step_times: HashMap<i64, f64> = HashMap::new();
    if let Ok(mut step_stmt) = db.prepare("SELECT idx, metadata FROM steps ORDER BY idx") {
        if let Ok(step_iter) = step_stmt.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?))
        }) {
            for (idx, meta) in step_iter.flatten() {
                if let Some(ts) = step_timestamp(&meta) {
                    step_times.insert(idx, ts);
                }
            }
        }
    }

    let mut calls = Vec::new();
    let mut seen = HashSet::new();
    let mut models = HashMap::<u64, String>::new();

    for (idx, blob) in rows {
        let Ok(root_fields) = iter_fields(&blob) else {
            continue;
        };
        let mut chat: Option<&[u8]> = None;
        let mut step_indices: Vec<u64> = Vec::new();
        for (fn_num, wire, val) in root_fields {
            if fn_num == 1 && wire == 2 && chat.is_none() {
                if let FieldValue::Bytes(b) = val {
                    chat = Some(b);
                }
            } else if fn_num == 2 && wire == 2 {
                if let FieldValue::Bytes(b) = val {
                    if let Ok(vals) = decode_packed_varints(b) {
                        step_indices.extend(vals);
                    }
                }
            }
        }
        let Some(chat_bytes) = chat else { continue };
        let Ok(Some(usage)) = field_bytes(chat_bytes, 4) else {
            continue;
        };
        let Ok((model, estimated)) = chat_model_name(chat_bytes) else {
            continue;
        };
        let mut ts = chat_created_at(chat_bytes);
        if ts.is_none() {
            if let Some(&first_step) = step_indices.first() {
                ts = step_times.get(&(first_step as i64)).copied();
            }
        }
        if acp && !estimated && model != "unknown" {
            if let Ok(Some(code)) = field_varint(usage, 1) {
                models
                    .entry(code)
                    .and_modify(|known| {
                        if *known != model {
                            *known = "unknown".into();
                        }
                    })
                    .or_insert_with(|| model.clone());
            }
        }
        calls.extend(usage_call(
            usage,
            Some(idx),
            model,
            estimated,
            ts,
            chat_context_window(chat_bytes),
            &mut seen,
        ));
    }

    if !acp {
        return Ok(calls);
    }
    // Antigravity ACP can store a context compaction request only in step metadata.
    // Require a real request ID and resolve its model code within this conversation.
    // Ordinary generations take precedence if the same request appears in both.
    if let Ok(mut stmt) = db.prepare("SELECT metadata FROM steps WHERE step_type = 23 ORDER BY idx")
    {
        let steps = stmt.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
        for meta in steps.flatten() {
            let Ok(Some(usage)) = field_bytes(&meta, 9) else {
                continue;
            };
            let model = field_varint(usage, 1)
                .ok()
                .flatten()
                .and_then(|code| models.get(&code))
                .cloned()
                .unwrap_or_else(|| "unknown".into());
            calls.extend(usage_call(
                usage,
                None,
                model,
                false,
                step_timestamp(&meta),
                None,
                &mut seen,
            ));
        }
    }
    Ok(calls)
}

fn usage_call(
    usage: &[u8],
    fallback_id: Option<i64>,
    model: String,
    estimated: bool,
    ts: Option<f64>,
    window: Option<i64>,
    seen: &mut HashSet<String>,
) -> Option<CallRecord> {
    let input_tokens = field_varint(usage, 2).ok().flatten().unwrap_or(0) as i64;
    let total_output = field_varint(usage, 3).ok().flatten();
    let cache_write = field_varint(usage, 4).ok().flatten().unwrap_or(0) as i64;
    let cache_read = field_varint(usage, 5).ok().flatten().unwrap_or(0) as i64;
    let thinking = field_varint(usage, 9).ok().flatten().unwrap_or(0) as i64;
    let response_out = field_varint(usage, 10).ok().flatten().unwrap_or(0) as i64;
    let output_tokens = match total_output {
        Some(v) => v as i64,
        None => thinking + response_out,
    };
    if input_tokens == 0 && output_tokens == 0 {
        return None;
    }
    let raw_id = field_bytes(usage, 11)
        .ok()
        .flatten()
        .map(decode_text)
        .unwrap_or_default();
    let req_id = if !raw_id.is_empty() && !raw_id.chars().any(char::is_whitespace) {
        raw_id
    } else {
        fallback_id?.to_string()
    };
    if !seen.insert(req_id.clone()) {
        return None;
    }
    Some(CallRecord {
        billing_provider: "antigravity".into(),
        upstream_provider: None,
        provider_id: None,
        billing: Default::default(),
        t3_thread_id: None,
        turn_id: None,
        id: Some(req_id),
        rid: None,
        ts,
        model,
        input: input_tokens,
        output: output_tokens,
        cr: cache_read,
        cw: cache_write,
        cw1h: 0,
        speed: "standard".to_string(),
        turn: None,
        window,
        estimated,
    })
}
