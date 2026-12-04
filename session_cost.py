"""Resolve a visible desktop route to a local CodeBurn session estimate."""
from collections import deque
from datetime import datetime
import json
import math
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys
import uuid

import antigravity_context
import codex_sessions
from local_database import read_database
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
    current = claude_record(route)
    if not current:
        return []
    sessions = {}
    duplicates = set()
    for record in current.parent.glob("local_*.json"):
        try:
            data = json.loads(record.read_bytes())
            session = data.get("cliSessionId")
            if (data.get("isArchived") or data.get("sessionId") != record.stem or not valid_id(session)):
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
    # Look at the tail only. A partial line or trailing progress event is common.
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
            tokens = token_sum(msg.get("usage") or {}, "input_tokens", "cache_read_input_tokens",
                               "cache_creation_input_tokens")
            if tokens is not None and tokens > 0:
                result.update(context=tokens, model=msg.get("model"))
                window = (msg.get("usage") or {}).get("context_window_size")
                if type(window) is int and window > 0:
                    result["contextWindow"] = window
                break
        except (ValueError, TypeError, AttributeError):
            continue
    return result


def agy_detail(session, cascades=None):
    result = {}
    calls = agy_calls(session, cascades)
    latest = None
    for call in calls:
        try:
            stamp = datetime.fromisoformat(call["timestamp"].replace("Z", "+00:00")).timestamp()
        except (ValueError, TypeError, KeyError, AttributeError):
            continue
        if latest is None or stamp >= latest[0]:
            latest = stamp, call
    if latest:
        call = latest[1]
        result.update(context=token_sum(call, "inputTokens", "cacheReadInputTokens", "cacheCreationInputTokens"),
                      model=call.get("model"))
        window = call.get("contextWindow")
        if not (type(window) is int and window > 0) and valid_id(session):
            key = call.get("deduplicationKey")
            prefix = "antigravity:" + session + ":"
            if isinstance(key, str) and key.startswith(prefix):
                paths = [HOME / ".gemini" / app / "conversations" / (session + ".db")
                         for app in ("antigravity", "antigravity-cli", "antigravity-ide")]
                matches = [path for path in paths if path.is_file()]
                if len(matches) == 1:
                    window = antigravity_context.request_window(matches[0], key[len(prefix):])
        if type(window) is int and window > 0:
            result["contextWindow"] = window
    return result


def agy_cascades():
    folder = Path(os.environ.get("CODEBURN_CACHE_DIR") or HOME / ".cache/codeburn")
    cache = folder / "antigravity-results.v11.json"
    if not cache.is_file():
        return {}
    data = json.loads(cache.read_bytes())
    return data.get("cascades", {}) if data.get("version") == 11 else {}


def agy_calls(session, cascades=None):
    if cascades is None:
        cascades = agy_cascades()
    calls = cascades.get(session, {}).get("calls", [])
    return [call for call in calls if call.get("provider") == "antigravity"
            and call.get("sessionId") == session and not call.get("costIsEstimated")]


def spend_stats(events, unit, now=None):
    if not events:
        return {}
    events.sort()
    now = datetime.now().timestamp() if now is None else now
    amounts = [cost for _, cost in events]
    return {"average": sum(amounts) / len(amounts), "peak": max(amounts), "last": amounts[-1],
            "unit": unit, "asOf": now,
            "score": sum(cost * 0.5 ** (max(0, now - when) / 150) for when, cost in events)}


def cost_event(stamp, cost):
    if not isinstance(stamp, str) or type(cost) not in (int, float) or not math.isfinite(cost) or cost < 0:
        return None
    try:
        return datetime.fromisoformat(stamp.replace("Z", "+00:00")).timestamp(), cost
    except (ValueError, OverflowError):
        return None


def session_spend(provider, session):
    if provider == "antigravity":
        events = [cost_event(call.get("timestamp"), call.get("costUSD")) for call in agy_calls(session)]
        return spend_stats([event for event in events if event is not None], "requests")
    report = codeburn_json(["sessions", "--provider", "claude", "--id", session, "--why", "--format", "json"])
    if not isinstance(report, dict) or report.get("sessionId") != session:
        return {}
    events = [cost_event(turn.get("ts"), turn.get("cost")) for turn in report.get("turns", [])]
    result = spend_stats([event for event in events if event is not None], "turns")
    # CodeBurn steps are offsets in milliseconds from the start of the turn.
    # Only model steps carry request prices. Adding the turn total again would double-count.
    requests = []
    helpers = {}

    def model_steps(base, steps):
        if base is None:
            return
        for step in steps:
            offset, cost = step.get("end"), step.get("cost")
            if step.get("kind") == "model" and usage_activity.amount(offset) and usage_activity.amount(cost):
                requests.append((base + offset / 1000, cost))

    for turn in report.get("turns", []):
        model_steps(usage_activity.event_time(turn.get("ts")), turn.get("steps", []))
        for entry in turn.get("helpers", []):
            key = entry.get("id")
            if not key or key in helpers:
                continue
            item = usage_activity.helper(key, entry.get("agentType"), entry.get("model"))
            for field in ("cost", "calls"):
                if usage_activity.amount(entry.get(field)):
                    item[field] = entry[field]
            helpers[key] = item
            steps = entry.get("steps") or []
            model = next((s for s in steps if s.get("kind") == "model"), {})
            base = usage_activity.event_time(entry.get("delegatedAt"))
            first = usage_activity.event_time(entry.get("firstCallAt"))
            if base is None and first is not None and usage_activity.amount(model.get("start")):
                base = first - model["start"] / 1000
            model_steps(base, steps)
            # A single priced request still has an exact timestamp when step details are omitted.
            if not steps and entry.get("calls") == 1:
                event = cost_event(entry.get("lastCallAt"), item.get("cost"))
                if event is not None:
                    requests.append(event)
    result.update(usage_activity.rollup(requests, datetime.now().timestamp()))
    if helpers:
        result["helpers"] = list(helpers.values())
    helper_cost = report.get("helperCost")
    if type(helper_cost) in (int, float) and math.isfinite(helper_cost) and helper_cost >= 0:
        result["agentCost"] = helper_cost
    return result


def codeburn_json(arguments):
    binary = os.environ.get("CODEBURN_BIN") or shutil.which("codeburn") or next((str(p) for p in (Path("/opt/homebrew/bin/codeburn"), Path("/usr/local/bin/codeburn")) if p.is_file()), None)
    if not binary:
        raise FileNotFoundError("CodeBurn is unavailable")
    env = dict(os.environ)
    env["PATH"] = os.pathsep.join(dict.fromkeys([*os.get_exec_path(env), str(Path(binary).parent)]))
    run = subprocess.run([binary] + arguments,
                         stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=env, timeout=20, check=True)
    return json.loads(run.stdout)


def session_report(provider, period="lifetime"):
    rows = codeburn_json(["sessions", "--provider", provider, "--period", period, "--format", "json"])
    if not isinstance(rows, list):
        raise ValueError("Unexpected CodeBurn session report")
    report = {}
    duplicates = set()
    for row in rows:
        session = row.get("sessionId")
        if row.get("provider") != provider or not isinstance(session, str) or not session:
            continue
        if session in report:
            duplicates.add(session)
            continue
        cost = row.get("cost")
        priced = usage_activity.amount(cost) and (cost > 0 or bool(row.get("costBasis")))
        report[session] = {
            "cost": cost if priced else None,
            **{k: row[k] for k in ("calls", "inputTokens", "outputTokens", "cacheReadTokens", "cacheWriteTokens")
               if type(row.get(k)) is int and row[k] >= 0},
        }
        ended = usage_activity.event_time(row.get("endedAt"))
        if ended is not None:
            report[session]["ended"] = ended
    for session in duplicates:
        del report[session]
    return report


def read_cost(provider, session):
    return session_report(provider).get(session, {}).get("cost")


def main():
    if sys.argv[1:2] in (["--overview"], ["--helpers"]) and len(sys.argv) == 3:
        return usage_activity.overview(sys.argv[2], HOME, metadata_only=sys.argv[1] == "--helpers")
    if sys.argv[1:] == ["--check-bundle"]:
        return {"reader": True}
    if sys.argv[1:2] in (["--report"], ["--today"]) and sys.argv[2:] in (["claude"], ["antigravity"], ["codex"]):
        return session_report(sys.argv[2], "today" if sys.argv[1] == "--today" else "lifetime")
    if sys.argv[1:2] == ["--picker-title"] and len(sys.argv) == 3 and valid_id(sys.argv[2]):
        return picker_title(sys.argv[2])
    if sys.argv[1:2] == ["--spend"] and len(sys.argv) == 4:
        provider, session = sys.argv[2:]
        return session_spend(provider, session) if provider in ("claude", "antigravity") and valid_id(session) else {}
    if sys.argv[1:2] in (["--details"], ["--detail"]) and len(sys.argv) >= 4:
        provider = sys.argv[2]
        results = {}
        cascades = agy_cascades() if provider == "antigravity" else None
        for session in dict.fromkeys(sys.argv[3:]):
            if not valid_id(session):
                continue
            try:
                if provider == "codex":
                    results[session] = codex_sessions.detail(codex_sessions.codex_home(), session)
                elif provider == "claude":
                    results[session] = claude_detail(session)
                elif provider == "antigravity":
                    results[session] = agy_detail(session, cascades)
            except (OSError, ValueError, sqlite3.Error):
                continue
        return results if sys.argv[1] == "--details" else results.get(sys.argv[3], {})
    if sys.argv[1:2] == ["--list"] and len(sys.argv) >= 4:
        provider, route = sys.argv[2:4]
        extra_ids = {key for key in sys.argv[4:] if valid_id(key)}
        return recent_sessions(provider, route, extra_ids=extra_ids) if (provider == "codex" and route == "current") or valid_id(route) else []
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
        except (subprocess.SubprocessError, OSError, ValueError, KeyError):
            result["cost"] = None
    return result


if __name__ == "__main__":
    try:
        print(json.dumps(main(), allow_nan=False))
    except (ValueError, OSError, TypeError, KeyError, sqlite3.Error, subprocess.SubprocessError):
        sys.exit(1)
