"""Normalize priced usage and explicit helper roles for the shared HUD."""
from collections import defaultdict
from datetime import datetime
import json
import math
import os
from pathlib import Path
import re
import sqlite3
import time

import codex_sessions
from local_database import read_database
import local_usage
import pricing
from reviewer_records import review_index


def is_reviewer(*roles):
    return local_usage.is_reviewer(*roles)


def helper(key, *roles, role=None, model=None):
    reviewer = is_reviewer(*roles)
    item = {"id": key, "reviewer": reviewer}
    if not reviewer and isinstance(role, str) and role.strip():
        item["role"] = role.strip()[:32]
    if not reviewer and isinstance(model, str) and model.strip():
        item["model"] = model.strip().rsplit("/", 1)[-1][:28]
    return item


_DELEGATION_PARENT_RE = re.compile(
    r"<source_thread_id>\s*([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})\s*</source_thread_id>",
    re.IGNORECASE,
)


def _clean_agent_path(path):
    if not isinstance(path, str) or not path.strip():
        return None
    parts = [p.strip() for p in path.strip().strip("/").split("/") if p.strip()]
    if parts and parts[0].lower() == "root":
        parts = parts[1:]
    return parts[-1] if parts else None


def _clean_subagent_title(title):
    if not isinstance(title, str):
        return None
    text = " ".join(title.split())
    if not text or text.startswith("<codex_delegation>"):
        return None
    return text


def _codex_display_role(record, sub, other_role):
    spawn = sub.get("thread_spawn") if isinstance(sub, dict) else None
    spawn = spawn if isinstance(spawn, dict) else {}
    path_slug = _clean_agent_path(record.get("agent_path") or spawn.get("agent_path"))
    raw_role = record.get("agent_role") or (other_role if isinstance(other_role, str) else None) or spawn.get("agent_role")
    specific_role = raw_role.strip() if isinstance(raw_role, str) and raw_role.strip() and raw_role.strip().lower() != "default" else None
    nickname = record.get("agent_nickname") or spawn.get("agent_nickname")
    nickname = nickname.strip() if isinstance(nickname, str) and nickname.strip() else None
    title = _clean_subagent_title(record.get("name") or record.get("title"))
    return path_slug or specific_role or title or nickname or (raw_role.strip() if isinstance(raw_role, str) and raw_role.strip() else None)


def codex_helpers(home):
    with codex_sessions.connect(home) as conn:
        conn.row_factory = sqlite3.Row
        cols = {r[1] for r in conn.execute("pragma table_info(threads)")}
        fields = [c for c in ("id", "thread_source", "model", "source", "attached_thread_parent_id",
                              "agent_role", "agent_nickname", "agent_path", "name", "title", "rollout_path") if c in cols]
        parents = {}
        if conn.execute("select 1 from sqlite_master where name='thread_spawn_edges'").fetchone():
            parents.update(conn.execute("select child_thread_id,parent_thread_id from thread_spawn_edges"))
        groups = defaultdict(list)
        reviews = {}
        review_parents = {}
        for row in conn.execute("select " + ",".join(fields) + " from threads"):
            record = dict(row)
            key = record["id"]
            source = record.get("source") or ""
            try:
                origin = json.loads(source) if source.startswith("{") else {}
                sub = origin.get("subagent", {}) if isinstance(origin, dict) else {}
            except ValueError:
                sub = {}
            role = sub.get("other") if isinstance(sub, dict) else sub
            spawn = sub.get("thread_spawn") if isinstance(sub, dict) and isinstance(sub.get("thread_spawn"), dict) else {}
            display_role = _codex_display_role(record, sub, role)
            item = helper(key, role, record.get("thread_source"), record.get("model"),
                          record.get("agent_role"), spawn.get("agent_role"),
                          role=display_role, model=record.get("model"))
            parent = parents.get(key) or record.get("attached_thread_parent_id") or spawn.get("parent_thread_id")
            if not parent and record.get("thread_source") == "subagent" and isinstance(record.get("title"), str):
                stripped_title = record["title"].lstrip()
                if stripped_title.startswith("<codex_delegation>"):
                    match = _DELEGATION_PARENT_RE.search(stripped_title)
                    if match:
                        parent = match.group(1).lower()
            if item["reviewer"] and record.get("rollout_path"):
                reviews[key] = record["rollout_path"]
                review_parents[key] = parent
            elif parent and parent != key:
                groups[parent].append(item)
        cache = Path.home() / "Library/Caches/io.github.anopows.cost-bubble/review-index.json"
        index = review_index(reviews, cache)
        for key in reviews:
            record = index.get(key, {})
            parent = review_parents[key] or record.get("parent")
            if parent and key != parent:
                item = helper(key, "guardian")
                if "calls" in record:
                    item["calls"] = record["calls"]
                groups[parent].append(item)
        return groups


def agy_helpers(db):
    with read_database(db) as conn:
        cols = {row[1] for row in conn.execute("pragma table_info(conversation_summaries)")}
        role = "agent_name" if "agent_name" in cols else "NULL"
        title = "title" if "title" in cols else "NULL"
        rows = conn.execute("select parent_conversation_id, conversation_id, " + role + ", " + title +
                            ", source from conversation_summaries where coalesce(parent_conversation_id,'') != ''")
        groups = defaultdict(list)
        for parent, key, agent, label, source in rows:
            if parent != key:
                display = (agent if isinstance(agent, str) and agent.strip() else None) or (label if isinstance(label, str) and label.strip() else None)
                groups[parent].append(helper(key, agent, source, role=display))
        return groups


def claude_helpers(projects):
    groups = defaultdict(list)
    for folder in projects.glob("*/*/subagents"):
        session = folder.parent.name
        for transcript in folder.rglob("agent-*.jsonl"):
            try:
                meta = json.loads(transcript.with_suffix(".meta.json").read_bytes())
            except (OSError, ValueError):
                meta = {}
            agent_type = meta.get("agentType")
            groups[session].append(helper(transcript.stem, agent_type, role=agent_type))
    return groups


def event_time(stamp):
    if isinstance(stamp, str):
        try:
            stamp = re.sub(r"\.(\d+)", lambda m: "." + m[1][:6].ljust(6, "0"), stamp, count=1)
            return datetime.fromisoformat(stamp.replace("Z", "+00:00")).timestamp()
        except (ValueError, OverflowError):
            pass
    return None


def amount(value):
    return type(value) in (int, float) and math.isfinite(value) and value >= 0


def rollup(events, now):
    ordered = sorted(events)
    return {"recent": [[stamp, cost] for stamp, cost in ordered if now - 3600 < stamp <= now + 60 and cost > 0]}


def descendants(groups, root):
    seen = {root}
    pending = list(groups.get(root, []))
    result = []
    while pending:
        item = pending.pop()
        key = item["id"]
        if key in seen:
            continue
        seen.add(key)
        result.append(dict(item))
        pending.extend(groups.get(key, []))
    return sorted(result, key=lambda item: item["id"])


def overview(provider, home, now=None, metadata_only=False, catalog=None):
    home = Path(home)
    if provider == "codex":
        groups = codex_helpers(Path(os.environ.get("CODEX_HOME") or home / ".codex"))
    elif provider == "antigravity":
        groups = agy_helpers(home / ".gemini/antigravity/conversation_summaries.db")
    elif provider == "claude":
        projects = Path(os.environ.get("CLAUDE_CONFIG_DIR") or home / ".claude") / "projects"
        return {key: {"helpers": items} for key, items in claude_helpers(projects).items()}
    else:
        return {}
    if metadata_only:
        return {key: {"helpers": descendants(groups, key)} for key in groups}

    cat = catalog if catalog is not None else pricing.load_catalog(pricing.default_cache_path(home))
    calls_by_session = local_usage.provider_calls(provider, home)
    events = defaultdict(list)
    own_splits = defaultdict(list)
    own_drivers = defaultdict(list)
    counts = defaultdict(int)
    priced_counts = defaultdict(int)
    priced_totals = defaultdict(float)
    latest_ts = {}
    models = {}
    for session, calls in calls_by_session.items():
        for call in calls:
            if call.get("estimated"):
                continue
            counts[session] += 1
            if call.get("model"):
                models[session] = str(call["model"]).rsplit("/", 1)[-1][:28]
            split = pricing.cost_split(
                call.get("model"),
                input_tokens=call.get("in", 0),
                output_tokens=call.get("out", 0),
                cache_read=call.get("cr", 0),
                cache_write=call.get("cw", 0),
                cache_write_1h=call.get("cw1h", 0),
                speed=call.get("speed", "standard"),
                catalog=cat,
            )
            if split is not None and amount(split[0]):
                cost_usd, unc_c, cac_c, out_c = split
                priced_counts[session] += 1
                priced_totals[session] += cost_usd
                own_drivers[session].append(local_usage.classify_call_driver(call, split, catalog=cat))
                stamp = call.get("ts")
                if stamp is not None:
                    events[session].append((stamp, cost_usd))
                    own_splits[session].append((stamp, unc_c, cac_c, out_c, 0.0))
                    latest_ts[session] = stamp if session not in latest_ts else max(latest_ts[session], stamp)

    now = time.time() if now is None else now
    day_start = local_usage._today_start(now)
    result = {}
    for session in groups.keys() | events.keys():
        children = descendants(groups, session)
        own = events.get(session, [])
        combined = list(own)
        combined_splits = list(own_splits.get(session, []))
        lifetime_drivers = list(own_drivers.get(session, []))
        today_drivers = [d for d in lifetime_drivers if d.get("ts") is not None and d["ts"] >= day_start]
        for child in children:
            detail = events.get(child["id"], [])
            combined.extend(detail)
            child_today_cost = 0.0
            child_today_ts = None
            for ts, cost_usd in detail:
                combined_splits.append((ts, 0.0, 0.0, 0.0, cost_usd))
                if ts >= day_start:
                    child_today_cost += cost_usd
                    child_today_ts = ts if child_today_ts is None else max(child_today_ts, ts)
            if not child.get("reviewer") and not child.get("model") and models.get(child["id"]):
                child["model"] = models[child["id"]]
            if counts.get(child["id"]):
                child["calls"] = counts[child["id"]]
                if priced_counts.get(child["id"]):
                    child["cost"] = priced_totals[child["id"]]
                    if not child.get("reviewer") and child["cost"] > 0:
                        lbl = f"Subagent · {child.get('role') or 'helper'}"
                        lifetime_drivers.append({
                            "ts": latest_ts.get(child["id"]),
                            "cost": round(child["cost"], 5),
                            "kind": "subagent",
                            "label": lbl,
                        })
                        if child_today_cost > 0 and child_today_ts is not None:
                            today_drivers.append({
                                "ts": child_today_ts,
                                "cost": round(child_today_cost, 5),
                                "kind": "subagent",
                                "label": lbl,
                            })
        record = rollup(combined, now) if combined else {}
        record["helpers"] = children
        buckets = local_usage.build_hourly_buckets(combined_splits, now)
        if buckets:
            record["buckets"] = buckets
        drivers = local_usage.select_top_drivers(today_drivers, now, lifetime_fallback=lifetime_drivers)
        if drivers:
            record["drivers"] = drivers
        if own:
            ordered_own = sorted(own)
            costs = [cost for _, cost in ordered_own]
            record.update(
                average=sum(costs) / len(costs),
                peak=max(costs),
                last=costs[-1],
                unit="requests",
                turns=[round(c, 5) for c in costs[-12:]],
            )
        result[session] = record
    return result
