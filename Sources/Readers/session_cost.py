"""Resolve a visible desktop route to a local session estimate."""
from collections import deque
from datetime import datetime
import json
import math
import os
from pathlib import Path
import sqlite3
import sys
import uuid

import codex_sessions
from local_database import read_database
import local_usage
import pricing
import usage_activity

HOME = Path.home()
SUPPORT = HOME / "Library/Application Support"


def valid_id(value):
    if not isinstance(value, str) or len(value) != 36:
        return False
    try:
        return str(uuid.UUID(value)) == value.lower()
    except ValueError:
        return False


def agy_session(route):
    root = HOME / ".gemini/antigravity"
    storage = SUPPORT / "Antigravity/app_storage.json"
    layouts = json.loads(storage.read_bytes())
    layout = json.loads(layouts.get("antigravity-multi-conversation-layout-v3-" + route, "{}"))
    pane = layout.get("focusedPaneId")
    pending = [layout.get("rootNode")]
    target = route
    found = False
    while pending:
        node = pending.pop()
        if not isinstance(node, dict):
            continue
        if node.get("type") == "pane" and node.get("id") == pane:
            target = node.get("cascadeId")
            found = True
            break
        for child in node.values():
            if isinstance(child, dict):
                pending.append(child)
            elif isinstance(child, list):
                pending.extend(child)
    if pane and not found or not valid_id(target):
        return None
    db = root / "conversation_summaries.db"
    with read_database(db) as conn:
        row = conn.execute("SELECT title FROM conversation_summaries WHERE conversation_id=?", (target,)).fetchone()
    return (target, row[0] or "Antigravity session") if row else None


def claude_record(route):
    files = list((SUPPORT / "Claude/claude-code-sessions").glob("*/*/local_" + route + ".json"))
    if len(files) != 1:
        return None
    return files[0]


def claude_session(route):
    record = claude_record(route)
    if not record:
        return None
    data = json.loads(record.read_bytes())
    target = data.get("cliSessionId")
    if data.get("sessionId") != "local_" + route or not valid_id(target):
        return None
    return target, data.get("title") or "Claude Code session"


def picker_title(session):
    db = HOME / ".gemini/antigravity/conversation_summaries.db"
    with read_database(db) as conn:
        row = conn.execute("""
            SELECT title FROM conversation_summaries main WHERE conversation_id = ?
              AND title != '' AND NOT EXISTS (
                SELECT 1 FROM conversation_summaries other
                WHERE other.conversation_id != main.conversation_id AND
                      (other.title = main.title OR instr(other.title, main.title || ' ') = 1))
        """, (session,)).fetchone()
    return row[0] if row else None


def recent_sessions(provider, route, limit=12, extra_ids=()):
    if provider == "codex":
        return codex_sessions.chats(codex_sessions.codex_home(), limit=limit, extra_ids=extra_ids)
    if provider == "antigravity":
        db = HOME / ".gemini/antigravity/conversation_summaries.db"
        with read_database(db) as conn:
            rows = conn.execute("""
                SELECT conversation_id, title, unixepoch(last_modified_time) FROM conversation_summaries
                WHERE coalesce(parent_conversation_id, '') = '' AND coalesce(nesting_depth, 0) = 0
                  AND coalesce(source, '') != 'CORTEX_TRAJECTORY_SOURCE_CLI'
                  AND coalesce(killed, 0) = 0
                ORDER BY julianday(last_modified_time) DESC, conversation_id LIMIT ?
            """, (-1 if extra_ids else limit,)).fetchall()
        return [{"id": session, "title": title or "Antigravity session", "updated": stamp or 0}
                for i, (session, title, stamp) in enumerate(rows) if i < limit or session in extra_ids]
    if provider != "claude":
        return []
    if route == "new":
        records = list((SUPPORT / "Claude/claude-code-sessions").glob("*/*/local_*.json"))
    else:
        current = claude_record(route)
        if not current:
            return []
        records = list(current.parent.glob("local_*.json"))
    sessions = {}
    duplicates = set()
    for record in records:
        try:
            data = json.loads(record.read_bytes())
            session = data.get("cliSessionId")
            if data.get("isArchived") or data.get("sessionId") != record.stem or not valid_id(session):
                continue
            updated = data.get("lastActivityAt") or data.get("createdAt") or 0
            if session in sessions:
                duplicates.add(session)
            sessions[session] = (int(updated), data.get("title") or "Claude Code session", record.stem[6:])
        except (OSError, ValueError, TypeError, AttributeError):
            continue
    ordered = sorted(sessions.keys() - duplicates, key=lambda key: (-sessions[key][0], key))
    return [{"id": key, "title": sessions[key][1], "updated": sessions[key][0] / 1000,
             "route": sessions[key][2]} for i, key in enumerate(ordered) if i < limit or key in extra_ids]


def token_sum(usage, first, *cached):
    value = usage.get(first)
    extras = [usage.get(key, 0) for key in cached]
    if type(value) is int and value >= 0 and all(type(n) is int and n >= 0 for n in extras):
        return value + sum(extras)
    return None


def claude_detail(session):
    root = Path(os.environ.get("CLAUDE_CONFIG_DIR") or HOME / ".claude") / "projects"
    paths = list(root.glob("*/" + session + ".jsonl"))
    if len(paths) != 1:
        return {}
    source = paths[0]
    result = {}
    with source.open("rb") as stream:
        start = max(0, source.stat().st_size - 8 * 1024 * 1024)
        stream.seek(start)
        if start:
            stream.readline()
        lines = deque(stream, maxlen=8192)
    for line in reversed(lines):
        try:
            event = json.loads(line)
            if event.get("sessionId") != session or event.get("type") != "assistant" or event.get("isSidechain"):
                continue
            msg = event.get("message") or {}
            if msg.get("model") == "<synthetic>":
                continue
            usage = msg.get("usage") or {}
            tokens = token_sum(usage, "input_tokens", "cache_read_input_tokens",
                               "cache_creation_input_tokens")
            if tokens is not None and tokens > 0:
                cached = usage.get("cache_read_input_tokens", 0)
                cached = cached if type(cached) is int and cached >= 0 else 0
                result.update(context=tokens, cachedInput=min(cached, tokens),
                              freshInput=max(0, tokens - cached), model=msg.get("model"))
                window = usage.get("context_window_size")
                if type(window) is int and window > 0:
                    result["contextWindow"] = window
                break
        except (ValueError, TypeError, AttributeError):
            continue
    return result


def agy_detail(session):
    return local_usage.antigravity_detail(session, HOME)


def spend_stats(events, unit, now=None):
    if not events:
        return {}
    events.sort()
    now = datetime.now().timestamp() if now is None else now
    amounts = [cost for _, cost in events]
    return {"average": sum(amounts) / len(amounts), "peak": max(amounts), "last": amounts[-1],
            "unit": unit, "asOf": now,
            "score": sum(cost * 0.5 ** (max(0, now - when) / 150) for when, cost in events),
            "turns": [round(cost, 5) for _, cost in events[-12:]]}


def cost_event(stamp, cost):
    if not isinstance(stamp, str) or type(cost) not in (int, float) or not math.isfinite(cost) or cost < 0:
        return None
    try:
        return datetime.fromisoformat(stamp.replace("Z", "+00:00")).timestamp(), cost
    except (ValueError, OverflowError):
        return None


def session_spend(provider, session, now=None, catalog=None):
    if provider == "claude":
        return local_usage.claude_spend(session, HOME, now=now, catalog=catalog)
    if provider == "antigravity":
        cat = catalog if catalog is not None else pricing.load_catalog(pricing.default_cache_path(HOME))
        calls = local_usage.provider_calls("antigravity", HOME).get(session, [])
        events = []
        for call in calls:
            if call.get("estimated") or call.get("ts") is None:
                continue
            amt = pricing.cost(
                call.get("model"),
                input_tokens=call.get("in", 0),
                output_tokens=call.get("out", 0),
                cache_read=call.get("cr", 0),
                cache_write=call.get("cw", 0),
                cache_write_1h=call.get("cw1h", 0),
                speed=call.get("speed", "standard"),
                catalog=cat,
            )
            if amt is not None:
                events.append((call["ts"], amt))
        return spend_stats(events, "requests", now=now)
    return {}


def session_report(provider, period="lifetime", now=None, catalog=None):
    return local_usage.session_report(provider, HOME, period=period, now=now, catalog=catalog)


def read_cost(provider, session, catalog=None):
    return session_report(provider, catalog=catalog).get(session, {}).get("cost")


def main():
    if sys.argv[1:2] in (["--overview"], ["--helpers"]) and len(sys.argv) == 3:
        return usage_activity.overview(sys.argv[2], HOME, metadata_only=sys.argv[1] == "--helpers")
    if sys.argv[1:] == ["--daily-summary"]:
        return local_usage.daily_summary(HOME)
    if sys.argv[1:] == ["--check-bundle"]:
        return {"reader": True, "pricing": len(pricing._load_snapshot()) > 0}
    if sys.argv[1:2] in (["--report"], ["--today"]) and sys.argv[2:] in (["claude"], ["antigravity"], ["codex"]):
        return session_report(sys.argv[2], "today" if sys.argv[1] == "--today" else "lifetime")
    if sys.argv[1:2] == ["--picker-title"] and len(sys.argv) == 3 and valid_id(sys.argv[2]):
        return picker_title(sys.argv[2])
    if sys.argv[1:2] == ["--spend"] and len(sys.argv) == 4:
        provider, session = sys.argv[2:]
        return session_spend(provider, session) if provider in ("claude", "antigravity") and valid_id(session) else {}
    if sys.argv[1:2] in (["--details"], ["--detail"]) and len(sys.argv) >= 4:
        provider = sys.argv[2]
        cat = pricing.load_catalog(pricing.default_cache_path(HOME))
        results = {}
        for session in dict.fromkeys(sys.argv[3:]):
            if not valid_id(session):
                continue
            try:
                if provider == "codex":
                    item = codex_sessions.detail(codex_sessions.codex_home(), session)
                elif provider == "claude":
                    item = claude_detail(session)
                elif provider == "antigravity":
                    item = agy_detail(session)
                else:
                    continue
                if item and item.get("model"):
                    tier = pricing.model_tier_info(item["model"], catalog=cat)
                    if tier:
                        item["tierThreshold"] = tier["threshold"]
                        if tier.get("multiplier"):
                            item["tierMultiplier"] = tier["multiplier"]
                results[session] = item
            except (OSError, ValueError, sqlite3.Error):
                continue
        return results if sys.argv[1] == "--details" else results.get(sys.argv[3], {})
    if sys.argv[1:2] == ["--list"] and len(sys.argv) >= 4:
        provider, route = sys.argv[2:4]
        extra_ids = {key for key in sys.argv[4:] if valid_id(key)}
        allowed = (provider == "codex" and route == "current") or (provider in ("antigravity", "claude") and route == "new") or valid_id(route)
        return recent_sessions(provider, route, extra_ids=extra_ids) if allowed else []
    provider, route = sys.argv[1:3]
    if provider == "codex":
        home = codex_sessions.codex_home()
        selected = codex_sessions.selected_id(home, HOME / "Library/Logs/com.openai.codex") if route == "current" else route
        rows = codex_sessions.chats(home, selected, 1) if selected and valid_id(selected) else []
        return rows[0] if rows else {}
    if not valid_id(route):
        return {}
    if provider == "claude":
        found = claude_session(route)
    elif provider == "antigravity":
        found = agy_session(route)
    else:
        return {}
    if not found:
        return {}
    session, title = found
    result = {"id": session, "title": title}
    if "--identity" not in sys.argv[3:]:
        try:
            result["cost"] = read_cost(provider, session)
        except (OSError, ValueError, KeyError, sqlite3.Error):
            result["cost"] = None
    return result


if __name__ == "__main__":
    try:
        print(json.dumps(main(), allow_nan=False))
    except (ValueError, OSError, TypeError, KeyError, sqlite3.Error):
        sys.exit(1)
