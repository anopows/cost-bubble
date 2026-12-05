"""Decode Antigravity Desktop's generation metadata protobuf records."""
from datetime import datetime
import sqlite3

from local_database import read_database


def _varint(data, offset):
    value = 0
    for shift in range(0, 70, 7):
        if offset >= len(data):
            break
        byte = data[offset]
        offset += 1
        value |= (byte & 127) << shift
        if byte < 128:
            return value, offset
    raise ValueError("Invalid protobuf varint")


def _iter_fields(data):
    """Yield (field_number, wire_type, raw_value) without copying unneeded blobs."""
    if data is None:
        return
    offset = 0
    length_total = len(data)
    while offset < length_total:
        tag, offset = _varint(data, offset)
        wire = tag & 7
        number = tag >> 3
        if number == 0:
            raise ValueError("Invalid protobuf tag")
        if wire == 0:
            value, offset = _varint(data, offset)
        else:
            if wire == 2:
                length, offset = _varint(data, offset)
            elif wire in (1, 5):
                length = 8 if wire == 1 else 4
            else:
                raise ValueError("Unsupported protobuf wire type")
            end = offset + length
            if end > length_total:
                raise ValueError("Incomplete protobuf field")
            value, offset = data[offset:end], end
        yield number, wire, value


def _field(data, number, wire_type):
    for fn, wire, value in _iter_fields(data):
        if fn == number and wire == wire_type:
            return value
    return None


def _text(raw):
    if raw is None:
        return ""
    try:
        return bytes(raw).decode("utf-8").strip()
    except UnicodeDecodeError:
        return ""


def _decode_packed_varints(data):
    values = []
    offset = 0
    while offset < len(data):
        value, offset = _varint(data, offset)
        values.append(value)
    return values


def _decode_timestamp(raw_wire, raw_value):
    if raw_wire == 2:
        text = _text(raw_value)
        if text:
            try:
                return datetime.fromisoformat(text.replace("Z", "+00:00")).timestamp()
            except ValueError:
                pass
        try:
            seconds = _field(raw_value, 1, 0)
            if seconds is not None and seconds > 0:
                nanos = _field(raw_value, 2, 0) or 0
                return float(seconds) + float(nanos) / 1e9
        except ValueError:
            pass
    elif raw_wire == 0 and raw_value > 0:
        return float(raw_value) / 1000.0 if raw_value >= 1_000_000_000_000 else float(raw_value)
    return None


def _chat_model_name(chat):
    raw_model = ""
    display_name = ""
    attrs = {}
    for fn, wire, val in _iter_fields(chat):
        if fn == 19 and wire == 2 and not raw_model:
            raw_model = _text(val)
        elif fn == 21 and wire == 2 and not display_name:
            display_name = _text(val)
        elif fn == 20 and wire == 2:
            try:
                k = _text(_field(val, 1, 2))
                v = _text(_field(val, 2, 2))
                if k and v:
                    attrs[k] = v
            except ValueError:
                continue
    model_enum = attrs.get("model_enum", "")
    # Placeholder enum names without a display name are not directly billable/verified.
    estimated = bool(not display_name and not raw_model and model_enum.startswith("MODEL_PLACEHOLDER_"))
    model = raw_model or display_name or model_enum or "unknown"
    return model, estimated


def _chat_created_at(chat):
    start = _field(chat, 9, 2)
    if start is None:
        return None
    for fn, wire, val in _iter_fields(start):
        if fn == 4:
            return _decode_timestamp(wire, val)
    return None


def _chat_context_window(chat):
    start = _field(chat, 9, 2)
    metadata = _field(start, 10, 2)
    limit = _field(metadata, 4, 0)
    return limit if limit is not None and 0 < limit <= 2**31 - 1 else None


def _step_timestamp(blob):
    try:
        for fn, wire, val in _iter_fields(memoryview(blob)):
            if fn == 1:
                return _decode_timestamp(wire, val)
    except ValueError:
        pass
    return None


def parse_calls(database):
    """Read deduplicated model-usage calls from an Antigravity conversation SQLite DB."""
    if not database.is_file():
        return []
    calls = []
    seen = set()
    with read_database(database) as conn:
        rows = conn.execute("SELECT idx, data FROM gen_metadata ORDER BY idx").fetchall()
        if not rows:
            return []
        step_times = {}
        try:
            for idx, meta in conn.execute("SELECT idx, metadata FROM steps ORDER BY idx"):
                if isinstance(meta, bytes):
                    ts = _step_timestamp(meta)
                    if ts is not None:
                        step_times[idx] = ts
        except sqlite3.OperationalError:
            pass
        for idx, blob in rows:
            if not isinstance(blob, bytes):
                continue
            try:
                root = memoryview(blob)
                chat = None
                step_indices = []
                for fn, wire, val in _iter_fields(root):
                    if fn == 1 and wire == 2 and chat is None:
                        chat = val
                    elif fn == 2 and wire == 2:
                        try:
                            step_indices.extend(_decode_packed_varints(val))
                        except ValueError:
                            pass
                if chat is None:
                    continue
                usage = _field(chat, 4, 2)
                if usage is None:
                    continue
                input_tokens = _field(usage, 2, 0) or 0
                total_output = _field(usage, 3, 0)
                cache_write = _field(usage, 4, 0) or 0
                cache_read = _field(usage, 5, 0) or 0
                thinking = _field(usage, 9, 0) or 0
                response_out = _field(usage, 10, 0) or 0
                if total_output is None:
                    output_tokens = thinking + response_out
                else:
                    output_tokens = total_output
                if input_tokens == 0 and output_tokens == 0:
                    continue
                raw_id = _text(_field(usage, 11, 2))
                req_id = raw_id if raw_id and not any(c.isspace() for c in raw_id) else str(idx)
                if req_id in seen:
                    continue
                seen.add(req_id)
                model, estimated = _chat_model_name(chat)
                ts = _chat_created_at(chat)
                if ts is None and step_indices:
                    ts = step_times.get(step_indices[0])
                calls.append({
                    "id": req_id,
                    "ts": ts,
                    "model": model,
                    "in": input_tokens,
                    "out": output_tokens,
                    "cr": cache_read,
                    "cw": cache_write,
                    "cw1h": 0,
                    "speed": "standard",
                    "window": _chat_context_window(chat),
                    "estimated": estimated,
                })
            except ValueError:
                continue
    return calls


def request_window(database, request_key):
    if not database.is_file() or not request_key:
        return None
    needle = request_key.encode("utf-8")
    index = int(request_key) if request_key.isascii() and request_key.isdecimal() and len(request_key) < 19 else -1
    try:
        with read_database(database) as conn:
            rows = conn.execute("SELECT idx, data FROM gen_metadata "
                                "WHERE idx = ? OR instr(data, ?) > 0 ORDER BY idx DESC", (index, needle))
            for idx, blob in rows:
                if not isinstance(blob, bytes):
                    continue
                try:
                    chat = _field(memoryview(blob), 1, 2)
                    usage = _field(chat, 4, 2)
                    if not usage:
                        continue
                    response = _text(_field(usage, 11, 2))
                    key = response if response and not any(c.isspace() for c in response) else str(idx)
                    if key != request_key:
                        continue
                    return _chat_context_window(chat)
                except ValueError:
                    continue
    except (OSError, sqlite3.Error):
        pass
    return None
