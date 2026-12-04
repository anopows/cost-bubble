"""Read a request's context limit from Antigravity Desktop's generation metadata."""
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


def _field(data, number, wire_type):
    """Skip unneeded fields without copying the request's prompt or messages."""
    if data is None:
        return None
    offset = 0
    while offset < len(data):
        tag, offset = _varint(data, offset)
        wire = tag & 7
        if tag >> 3 == 0:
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
            if end > len(data):
                raise ValueError("Incomplete protobuf field")
            value, offset = data[offset:end], end
        if tag >> 3 == number and wire == wire_type:
            return value
    return None


def request_window(database, request_key):
    if not database.is_file() or not request_key:
        return None
    needle = request_key.encode("utf-8")
    # CodeBurn uses the row index when ModelUsageStats.response_id is absent.
    index = int(request_key) if request_key.isascii() and request_key.isdecimal() and len(request_key) < 19 else -1
    try:
        with read_database(database) as conn:
            rows = conn.execute("SELECT idx, data FROM gen_metadata "
                                "WHERE idx = ? OR instr(data, ?) > 0 ORDER BY idx DESC", (index, needle))
            for idx, blob in rows:
                if not isinstance(blob, bytes):
                    continue
                try:
                    # CortexStepGeneratorMetadata.chat_model -> ChatModelMetadata.
                    chat = _field(memoryview(blob), 1, 2)
                    usage = _field(chat, 4, 2)
                    if not usage:
                        continue
                    raw = _field(usage, 11, 2)
                    response = bytes(raw).decode("utf-8") if raw else ""
                    key = response if response and not any(c.isspace() for c in response) else str(idx)
                    if key != request_key:
                        continue
                    # chat_start_metadata.context_window_metadata.max_context_tokens.
                    start = _field(chat, 9, 2)
                    metadata = _field(start, 10, 2)
                    limit = _field(metadata, 4, 0)
                    if limit is not None and 0 < limit <= 2**31 - 1:
                        return limit
                    return None
                except ValueError:
                    continue
    except (OSError, sqlite3.Error):
        pass
    return None
