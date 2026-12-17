"""Read Codex Desktop's selected local chat and its SQLite metadata."""
from contextlib import closing
from datetime import date, datetime, timedelta, timezone
import json
import mmap
import os
from pathlib import Path
import re
import sqlite3
from urllib.parse import unquote
from uuid import UUID


def codex_home():
    return Path(os.environ.get("CODEX_HOME") or Path.home() / ".codex")


def _desktop_setting(home, key):
    db = home / ".codex-global-state.sqlite"
    if not db.is_file():
        return None
    try:
        with closing(sqlite3.connect(db.as_uri() + "?mode=ro", uri=True, timeout=0.1)) as conn:
            rows = conn.execute("SELECT value FROM settings WHERE key=? LIMIT 2", (key,)).fetchall()
    except sqlite3.Error:
        return None
    if not rows:
        return None
    if len(rows) == 1:
        try:
            value = json.loads(rows[0][0])
            if isinstance(value, (str, dict)):
                return value
        except (ValueError, TypeError):
            pass
    return {}


def selected_id(home, logs):
    saved = _desktop_setting(home, "desktop-last-route-v1")
    if saved is not None:
        return _local_thread(home, saved.get("route") if isinstance(saved, dict) else saved)

    if _desktop_setting(home, "thread-workspace-draft-tabs-v1") is not None:
        return None
    marker = b"IAB_LIFECYCLE received browser sidebar owner sync "
    files = []
    days = {base - timedelta(days=i) for base in (date.today(), datetime.now(timezone.utc).date()) for i in range(3)}
    for day in days:
        for path in (logs / day.strftime("%Y/%m/%d")).glob("*-t0-*.log"):
            try:
                files.append((path.stat().st_mtime, path))
            except OSError:
                continue
    latest = None
    latest_time = None
    for modified, path in sorted(files, reverse=True):
        # Older files cannot contain a more recent event. Allow for coarse filesystem clocks.
        if latest_time is not None and modified + 2 < latest_time:
            break
        try:
            with path.open("rb") as stream, mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ) as mapped:
                end = len(mapped)
                while end:
                    pos = mapped.rfind(marker, 0, end)
                    if pos < 0:
                        break
                    stop = mapped.find(b"\n", pos, end)
                    route = re.search(rb"\bownerRoutePath=(\S+)", mapped[pos:end if stop < 0 else stop])
                    if route:
                        start = mapped.rfind(b"\n", 0, pos) + 1
                        candidate = (mapped[start:start + 24], route[1].decode("utf-8"))
                        if latest is None or candidate[0] > latest[0]:
                            latest = candidate
                            try:
                                latest_time = datetime.fromisoformat(candidate[0].decode("ascii").replace("Z", "+00:00")).timestamp()
                            except (ValueError, UnicodeError):
                                latest_time = None
                        break
                    end = pos
        except (OSError, ValueError):
            continue
    return _local_thread(home, latest[1]) if latest else None


def _local_thread(home, route):
    if not isinstance(route, str) or not route.startswith("/local/"):
        return None
    key = unquote(route[7:].split("?", 1)[0].split("/", 1)[0])
    if key.startswith("client-new-thread:"):
        bindings = _desktop_setting(home, "client-thread-bindings-v1")
        key = bindings.get(key) if isinstance(bindings, dict) else None
    try:
        return str(UUID(key)) if isinstance(key, str) else None
    except ValueError:
        return None


def connect(home):
    databases = sorted(((int(m[1]), p) for p in home.glob("state_*.sqlite")
                        if (m := re.fullmatch(r"state_(\d+)\.sqlite", p.name))), reverse=True)
    if not databases:
        raise sqlite3.OperationalError("No Codex state database")
    return sqlite3.connect(databases[0][1].as_uri() + "?mode=ro", uri=True, timeout=0.4)


def chats(home, session=None, limit=12, extra_ids=()):
    with closing(connect(home)) as conn:
        columns = {row[1] for row in conn.execute("PRAGMA table_info(threads)")}
        explicit_title = "coalesce(nullif(name,''),nullif(title,''))" if "name" in columns else "nullif(title,'')"
        agent_path_col = "nullif(agent_path,'')" if "agent_path" in columns else "NULL"
        agent_nick_col = "nullif(agent_nickname,'')" if "agent_nickname" in columns else "NULL"
        updated = "coalesce(updated_at_ms/1000,updated_at)" if "updated_at_ms" in columns else "updated_at"
        filters = ["archived=0"]
        args = []
        if session is None:
            if "source" in columns:
                filters.append("""coalesce(source,'') not like '{"subagent"%'""")
            if "model" in columns:
                filters.append("coalesce(model,'') != 'codex-auto-review'")
            if "thread_source" in columns:
                filters.append("coalesce(thread_source,'') not in ('subagent','guardian_review')")
            if "attached_thread_parent_id" in columns:
                filters.append("coalesce(attached_thread_parent_id,'')=''")
            if conn.execute("SELECT 1 FROM sqlite_master WHERE name='thread_spawn_edges'").fetchone():
                filters.append("not exists(select 1 from thread_spawn_edges where child_thread_id=threads.id)")
        else:
            filters.append("id=?")
            args.append(session)
        rows = conn.execute(
            f"SELECT id,{explicit_title},{agent_path_col},{agent_nick_col},{updated} FROM threads WHERE "
            + " AND ".join(filters)
            + f" ORDER BY {updated} DESC,id LIMIT ?",
            [*args, -1 if extra_ids else limit],
        )

        def resolve_label(explicit, agent_path, nickname):
            if isinstance(explicit, str) and explicit.strip():
                return explicit
            if isinstance(agent_path, str) and agent_path.strip():
                parts = [p.strip() for p in agent_path.strip().strip("/").split("/") if p.strip()]
                if parts and parts[0].lower() == "root":
                    parts = parts[1:]
                if parts:
                    return parts[-1]
            if isinstance(nickname, str) and nickname.strip():
                return nickname.strip()
            return "Codex chat"

        return [{"id": key, "title": resolve_label(explicit, apath, nick), "updated": stamp}
                for i, (key, explicit, apath, nick, stamp) in enumerate(rows)
                if i < limit or key in extra_ids]


def detail(home, session):
    with closing(connect(home)) as conn:
        row = conn.execute("SELECT rollout_path, model FROM threads WHERE id=?", (session,)).fetchone()
        if not row:
            return {}
        result = {"model": row[1]}
    path = Path(row[0] or "")
    if not path.is_file() or path.suffix != ".jsonl":
        return result
    with path.open("rb") as stream:
        offset = max(0, path.stat().st_size - 4 * 1024 * 1024)
        stream.seek(offset)
        if offset:
            stream.readline()
        turn = window = None
        current_model = result.get("model")
        for line in stream:
            if not any(marker in line for marker in (b'"token_usage_record"', b'"token_count"', b'"task_started"', b'"turn_context"')):
                continue
            try:
                event = json.loads(line)
                payload = event.get("payload") or {}
                kind = event.get("type")
                event_kind = payload.get("type") if kind == "event_msg" else None
                if kind not in ("turn_context", "token_usage_record") and event_kind not in ("task_started", "token_count"):
                    continue
                if kind == "turn_context" and isinstance(payload.get("model"), str) and payload["model"]:
                    current_model = payload["model"]
                turn_id = payload.get("turn_id")
                if turn_id and turn_id != turn:
                    turn, window = turn_id, None
                info = (payload.get("info") or {}) if event_kind == "token_count" else payload
                limit = info.get("model_context_window")
                if type(limit) is int and limit > 0:
                    window = limit
                usage = payload.get("usage") if kind == "token_usage_record" else info.get("last_token_usage")
                usage = usage if isinstance(usage, dict) else {}
                count = usage.get("input_tokens")
                if type(count) is int and count >= 0:
                    result["context"] = count
                    rec_model = payload.get("model") if kind == "token_usage_record" else None
                    if isinstance(rec_model, str) and rec_model:
                        result["model"] = rec_model
                    elif current_model:
                        result["model"] = current_model
                    cached = usage.get("cached_input_tokens")
                    if type(cached) is int and cached >= 0:
                        result["cachedInput"] = min(cached, count)
                        result["freshInput"] = max(0, count - cached)
                    else:
                        result.pop("cachedInput", None)
                        result.pop("freshInput", None)
                    if window:
                        result["contextWindow"] = window
                    else:
                        result.pop("contextWindow", None)
            except (ValueError, AttributeError):
                continue
    return result
