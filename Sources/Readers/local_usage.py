"""Incremental local session-usage scanner for Codex, Claude Code, and Antigravity."""
from collections import defaultdict
from contextlib import closing
from datetime import datetime
import json
import os
from pathlib import Path
import re
import sqlite3
import tempfile

import antigravity_context
import codex_sessions
import pricing
import reviewer_records

CACHE_VERSION = 1
_UUID_RE = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}", re.IGNORECASE)
_REVIEWER_ROLES = {
    "guardian",
    "guardian-review",
    "auto-review",
    "auto-reviewer",
    "codex-auto-review",
    "automatic-reviewer",
    "permission-reviewer",
}


def is_reviewer(*roles):
    return any(isinstance(role, str) and role.lower().replace("_", "-") in _REVIEWER_ROLES for role in roles)


def parse_timestamp(stamp):
    if isinstance(stamp, (int, float)) and not isinstance(stamp, bool):
        return float(stamp)
    if isinstance(stamp, str) and stamp:
        try:
            normalized = re.sub(r"\.(\d+)", lambda m: "." + m[1][:6].ljust(6, "0"), stamp, count=1)
            return datetime.fromisoformat(normalized.replace("Z", "+00:00")).timestamp()
        except (ValueError, OverflowError):
            pass
    return None


def _nonneg_int(value):
    return value if type(value) is int and value >= 0 else 0


def _file_signature(path):
    stat = path.stat()
    sig = [stat.st_ino, stat.st_size, stat.st_mtime_ns]
    if path.suffix == ".db":
        wal = Path(str(path) + "-wal")
        try:
            ws = wal.stat()
            sig.extend([ws.st_size, ws.st_mtime_ns])
        except OSError:
            sig.extend([0, 0])
    return sig


def default_cache_path(home=None):
    base = Path(home) if home is not None else Path.home()
    return base / "Library/Caches/io.github.anopows.cost-bubble/usage-v1.json"


def _load_cache(path):
    try:
        raw = json.loads(path.read_bytes())
        if isinstance(raw, dict) and raw.get("version") == CACHE_VERSION and isinstance(raw.get("files"), dict):
            return raw["files"]
    except (OSError, ValueError):
        pass
    return {}


def _save_cache(path, files):
    try:
        path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(mode="w", dir=path.parent, delete=False) as stream:
            json.dump({"version": CACHE_VERSION, "files": files}, stream, separators=(",", ":"))
        os.replace(stream.name, path)
    except OSError:
        pass


def _infer_codex_session_id(path):
    matches = _UUID_RE.findall(path.name)
    return matches[-1].lower() if matches else None


def _speed_from_tier(tier):
    if isinstance(tier, str) and tier.lower() in ("fast", "priority"):
        return "fast"
    if isinstance(tier, str) and tier:
        return "standard"
    return None


def scan_codex_file(path, fallback_session=None, fallback_model=None):
    session_id = fallback_session
    current_model = fallback_model
    current_speed = "standard"
    calls = []
    seen_response_ids = set()
    seen_modern = False
    prev_totals = None

    with reviewer_records.lines(path) as stream:
        for line in stream:
            if not any(
                marker in line
                for marker in (
                    b'"session_meta"',
                    b'"turn_context"',
                    b'"thread_settings_applied"',
                    b'"token_usage_record"',
                    b'"token_count"',
                )
            ):
                continue
            try:
                event = json.loads(line)
            except ValueError:
                continue
            kind = event.get("type")
            payload = event.get("payload") or {}
            if not isinstance(payload, dict):
                continue
            if kind == "session_meta":
                sid = payload.get("id") or payload.get("session_id")
                if isinstance(sid, str) and sid:
                    session_id = sid.lower()
                continue
            if kind == "turn_context":
                if isinstance(payload.get("model"), str) and payload["model"]:
                    current_model = payload["model"]
                spd = _speed_from_tier(payload.get("service_tier") or payload.get("speed"))
                if spd:
                    current_speed = spd
                continue
            if kind == "event_msg" and payload.get("type") == "thread_settings_applied":
                settings = payload.get("thread_settings")
                if isinstance(settings, dict):
                    spd = _speed_from_tier(settings.get("service_tier") or settings.get("speed"))
                    if spd:
                        current_speed = spd
                continue

            ts = parse_timestamp(event.get("timestamp"))
            if kind == "token_usage_record":
                usage = payload.get("usage")
                if not isinstance(usage, dict):
                    continue
                seen_modern = True
                resp_id = payload.get("response_id")
                if isinstance(resp_id, str) and resp_id:
                    if resp_id in seen_response_ids:
                        continue
                    seen_response_ids.add(resp_id)
                model = payload.get("model") or current_model or ""
                total_in = _nonneg_int(usage.get("input_tokens"))
                cached = _nonneg_int(usage.get("cached_input_tokens"))
                cache_write = _nonneg_int(usage.get("cache_write_input_tokens"))
                out = _nonneg_int(usage.get("output_tokens"))
                uncached_in = max(0, total_in - cached - cache_write)
                if total_in == 0 and out == 0:
                    continue
                record = {
                    "ts": ts,
                    "model": model,
                    "in": uncached_in,
                    "out": out,
                    "cr": cached,
                    "cw": cache_write,
                    "cw1h": 0,
                    "speed": current_speed,
                }
                if isinstance(resp_id, str) and resp_id:
                    record["rid"] = resp_id
                calls.append(record)
            elif kind == "event_msg" and payload.get("type") == "token_count":
                if seen_modern:
                    # Modern rollouts emit a companion token_count right after token_usage_record.
                    continue
                info = payload.get("info")
                if not isinstance(info, dict):
                    continue
                total_usage = info.get("total_token_usage")
                cur_totals = None
                if isinstance(total_usage, dict):
                    cur_totals = (
                        _nonneg_int(total_usage.get("input_tokens")),
                        _nonneg_int(total_usage.get("cached_input_tokens")),
                        _nonneg_int(total_usage.get("cache_write_input_tokens")),
                        _nonneg_int(total_usage.get("output_tokens")),
                    )
                    if cur_totals == prev_totals:
                        continue
                usage = info.get("last_token_usage")
                if isinstance(usage, dict):
                    total_in = _nonneg_int(usage.get("input_tokens"))
                    cached = _nonneg_int(usage.get("cached_input_tokens"))
                    cache_write = _nonneg_int(usage.get("cache_write_input_tokens"))
                    out = _nonneg_int(usage.get("output_tokens"))
                elif cur_totals is not None:
                    base = prev_totals or (0, 0, 0, 0)
                    if any(c < b for c, b in zip(cur_totals, base)):
                        prev_totals = cur_totals
                        continue
                    total_in, cached, cache_write, out = (c - b for c, b in zip(cur_totals, base))
                else:
                    continue
                if cur_totals is not None:
                    prev_totals = cur_totals
                uncached_in = max(0, total_in - cached - cache_write)
                if total_in == 0 and out == 0:
                    continue
                calls.append({
                    "ts": ts,
                    "model": current_model or "",
                    "in": uncached_in,
                    "out": out,
                    "cr": cached,
                    "cw": cache_write,
                    "cw1h": 0,
                    "speed": current_speed,
                })

    if not session_id:
        session_id = _infer_codex_session_id(path)
    return session_id, calls


def _is_tool_result_message(event):
    msg = event.get("message")
    if not isinstance(msg, dict):
        return False
    content = msg.get("content")
    return isinstance(content, list) and bool(content) and all(
        isinstance(item, dict) and item.get("type") == "tool_result" for item in content
    )


def scan_claude_file(path, expected_session=None, is_subagent=False):
    calls_by_key = {}
    order = []
    current_turn = 0
    last_user_uuid = None

    with path.open("rb") as stream:
        for line in stream:
            if b'"assistant"' not in line and b'"user"' not in line:
                continue
            try:
                event = json.loads(line)
            except ValueError:
                continue
            etype = event.get("type")
            if etype == "user" and not event.get("isMeta") and not _is_tool_result_message(event):
                uid = event.get("uuid")
                if uid != last_user_uuid:
                    current_turn += 1
                    last_user_uuid = uid
                continue
            if etype != "assistant":
                continue
            if not is_subagent and event.get("isSidechain"):
                continue
            if expected_session and event.get("sessionId") and event.get("sessionId") != expected_session:
                continue
            msg = event.get("message")
            if not isinstance(msg, dict):
                continue
            model = msg.get("model")
            if not isinstance(model, str) or not model or model == "<synthetic>":
                continue
            usage = msg.get("usage")
            if not isinstance(usage, dict):
                continue
            inp = _nonneg_int(usage.get("input_tokens"))
            out = _nonneg_int(usage.get("output_tokens"))
            cr = _nonneg_int(usage.get("cache_read_input_tokens"))
            cw = _nonneg_int(usage.get("cache_creation_input_tokens"))
            if inp == 0 and out == 0 and cr == 0 and cw == 0:
                continue
            cc_detail = usage.get("cache_creation")
            cw1h = _nonneg_int(cc_detail.get("ephemeral_1h_input_tokens")) if isinstance(cc_detail, dict) else 0
            speed = "fast" if usage.get("speed") == "fast" else "standard"
            ts = parse_timestamp(event.get("timestamp"))
            key = event.get("requestId") or msg.get("id") or f"line-{len(order)}"
            record = {
                "ts": ts,
                "model": model,
                "in": inp,
                "out": out,
                "cr": cr,
                "cw": cw,
                "cw1h": cw1h,
                "speed": speed,
                "turn": current_turn,
            }
            previous = calls_by_key.get(key)
            if previous is None:
                calls_by_key[key] = record
                order.append(key)
            elif out >= previous["out"]:
                record["turn"] = previous["turn"]
                calls_by_key[key] = record

    return [calls_by_key[key] for key in order]


def _codex_sources(codex_home):
    sources = {}
    try:
        with closing(codex_sessions.connect(codex_home)) as conn:
            cols = {row[1] for row in conn.execute("PRAGMA table_info(threads)")}
            if "rollout_path" in cols:
                model_col = "model" if "model" in cols else "NULL"
                for sid, rpath, model in conn.execute(f"SELECT id, rollout_path, {model_col} FROM threads"):
                    if not sid or not rpath:
                        continue
                    candidate = Path(rpath)
                    if not candidate.is_file():
                        zst = Path(rpath + ".zst")
                        candidate = zst if zst.is_file() else candidate
                    if candidate.is_file():
                        sources[str(candidate)] = (sid.lower(), model)
    except (OSError, sqlite3.Error):
        pass

    sessions_dir = codex_home / "sessions"
    if sessions_dir.is_dir():
        for pattern in ("*/*/*/*.jsonl", "*/*/*/*.jsonl.zst"):
            for path in sessions_dir.glob(pattern):
                key = str(path)
                if key not in sources:
                    sources[key] = (_infer_codex_session_id(path), None)
    return sources


def _claude_projects(home):
    return Path(os.environ.get("CLAUDE_CONFIG_DIR") or Path(home) / ".claude") / "projects"


def _antigravity_dbs(home):
    dbs = {}
    base = Path(home) / ".gemini"
    for app in ("antigravity", "antigravity-cli", "antigravity-ide"):
        folder = base / app / "conversations"
        if not folder.is_dir():
            continue
        for path in folder.glob("*.db"):
            sid = path.stem.lower()
            dbs.setdefault(sid, []).append(path)
    return {sid: paths[0] for sid, paths in dbs.items() if len(paths) == 1}


def _cached_calls(cache, path, scanner):
    key = str(path)
    try:
        sig = _file_signature(path)
    except OSError:
        return None, False
    entry = cache.get(key)
    if isinstance(entry, dict) and entry.get("sig") == sig:
        return entry, False
    try:
        scanned = scanner()
    except (OSError, ValueError, sqlite3.Error):
        return entry if isinstance(entry, dict) else None, False
    if scanned is None:
        return None, False
    record = dict(scanned, sig=sig)
    cache[key] = record
    return record, True


def provider_calls(provider, home, cache_path=None):
    """Return {session_id: [calls...]} for Codex or Antigravity, using the file cache."""
    cpath = Path(cache_path) if cache_path is not None else default_cache_path(home)
    cache = _load_cache(cpath)
    dirty = False
    by_session = defaultdict(list)

    if provider == "codex":
        chome = Path(os.environ.get("CODEX_HOME") or Path(home) / ".codex")
        entries = []
        for path_str, (fallback_sid, fallback_model) in _codex_sources(chome).items():
            path = Path(path_str)
            entry, changed = _cached_calls(
                cache,
                path,
                lambda p=path, s=fallback_sid, m=fallback_model: (
                    lambda res: {"session": res[0], "calls": res[1]} if res[0] else None
                )(scan_codex_file(p, s, m)),
            )
            dirty = dirty or changed
            if entry and entry.get("session"):
                entries.append((path_str, entry["session"], entry.get("calls") or []))
        # Sort by path (YYYY/MM/DD/rollout-timestamp) so original parent threads claim response_ids before forks.
        seen_rids = set()
        for _, sid, calls in sorted(entries, key=lambda item: item[0]):
            for call in calls:
                rid = call.get("rid")
                if rid:
                    if rid in seen_rids:
                        continue
                    seen_rids.add(rid)
                by_session[sid].append(call)
    elif provider == "antigravity":
        for sid, db in _antigravity_dbs(home).items():
            entry, changed = _cached_calls(
                cache,
                db,
                lambda d=db, s=sid: {"session": s, "calls": antigravity_context.parse_calls(d)},
            )
            dirty = dirty or changed
            if entry:
                by_session[sid].extend(entry.get("calls") or [])

    if dirty:
        _save_cache(cpath, cache)
    return dict(by_session)


def _claude_session_files(home):
    projects = _claude_projects(home)
    main_files = defaultdict(list)
    subagents = defaultdict(list)
    if not projects.is_dir():
        return main_files, subagents
    for project in projects.iterdir():
        if not project.is_dir():
            continue
        for transcript in project.glob("*.jsonl"):
            main_files[transcript.stem].append(transcript)
        for sub_dir in project.glob("*/subagents"):
            parent = sub_dir.parent.name
            for transcript in sub_dir.rglob("agent-*.jsonl"):
                subagents[parent].append(transcript)
    return main_files, subagents


def _claude_helper_role(transcript):
    try:
        meta = json.loads(transcript.with_suffix(".meta.json").read_bytes())
        return meta.get("agentType") if isinstance(meta, dict) else None
    except (OSError, ValueError):
        return None


def _fmt_compact_tokens(n):
    n = max(0, int(n or 0))
    if n >= 1_000_000:
        return f"{n / 1_000_000:.1f}M"
    if n >= 10_000:
        return f"{round(n / 1000)}k"
    if n >= 1_000:
        return f"{n / 1000:.1f}k"
    return str(n)


def _fmt_multiplier(mult):
    if abs(mult - round(mult)) < 0.05:
        return f"{int(round(mult))}×"
    return f"{mult:.1f}×"


def classify_call_driver(call, split, catalog=None):
    """Describe why a single model call was expensive using only token/tier metadata."""
    total, unc_cost, cac_cost, out_cost = split
    inp = max(0, int(call.get("in") or 0))
    cr = max(0, int(call.get("cr") or 0))
    cw = max(0, int(call.get("cw") or 0))
    out = max(0, int(call.get("out") or 0))
    fresh = inp + cw
    prompt = fresh + cr
    entry = pricing.lookup(call.get("model"), catalog)
    fast_mult = float(entry.get("fast") or 1.0) if (call.get("speed") == "fast" and isinstance(entry, dict)) else 1.0
    spd = f" · {_fmt_multiplier(fast_mult)}" if fast_mult > 1.01 else ""
    tier = pricing.model_tier_info(call.get("model"), catalog=catalog)
    threshold = tier["threshold"] if tier else None

    if unc_cost >= out_cost and unc_cost >= cac_cost:
        kind = "uncached"
        if prompt >= 50_000 and cr < prompt * 0.5:
            label = f"Cache miss · {_fmt_compact_tokens(fresh)} fresh{spd}"
        elif threshold and prompt > threshold:
            label = f">{threshold // 1000}k tier · {_fmt_compact_tokens(fresh)} fresh{spd}"
        else:
            label = f"Fresh input · {_fmt_compact_tokens(fresh)}{spd}"
    elif out_cost >= cac_cost:
        kind = "output"
        label = f"Long output · {_fmt_compact_tokens(out)}{spd}"
    else:
        kind = "cached"
        if threshold and prompt > threshold:
            label = f">{threshold // 1000}k tier · {_fmt_compact_tokens(prompt)} ctx{spd}"
        else:
            label = f"Large ctx · {_fmt_compact_tokens(prompt)}{spd}"
    return {"ts": call.get("ts"), "cost": round(total, 5), "kind": kind, "label": label}


def build_hourly_buckets(split_events, now):
    """Aggregate timestamped (ts, unc, cac, out, sub) events into 12 x 5-min clock buckets."""
    bucket_sec = 300.0
    end_ts = float(now)
    start_ts = end_ts - 12 * bucket_sec
    buckets = [[round(start_ts + i * bucket_sec, 1), 0.0, 0.0, 0.0, 0.0] for i in range(12)]
    any_nonzero = False
    for ts, unc, cac, out, sub in split_events:
        if ts is None or ts < start_ts or ts > end_ts + 60:
            continue
        idx = int((ts - start_ts) // bucket_sec)
        idx = max(0, min(11, idx))
        if unc + cac + out + sub > 0:
            any_nonzero = True
        buckets[idx][1] += unc
        buckets[idx][2] += cac
        buckets[idx][3] += out
        buckets[idx][4] += sub
    if not any_nonzero:
        return []
    return [[b[0], round(b[1], 5), round(b[2], 5), round(b[3], 5), round(b[4], 5)] for b in buckets]


def select_top_drivers(candidates, now, limit=3, lifetime_fallback=None):
    """Select top cost drivers, choosing today's period before applying the cost cutoff."""
    day_start = _today_start(now)
    positive = [c for c in candidates if c.get("cost", 0) > 0]
    today_positive = [c for c in positive if c.get("ts") is not None and c["ts"] >= day_start]
    if today_positive:
        pool = [c for c in today_positive if c["cost"] >= 0.005] or today_positive
    else:
        all_positive = [c for c in (lifetime_fallback if lifetime_fallback is not None else positive) if c.get("cost", 0) > 0]
        if not all_positive:
            return []
        pool = [c for c in all_positive if c["cost"] >= 0.005] or all_positive
    pool.sort(key=lambda c: (-c["cost"], -(c.get("ts") or 0)))
    return pool[:limit]


def _summarize_calls(calls, catalog, day_start=None, sub_calls=None):
    total_cost = 0.0
    uncached_cost = 0.0
    cached_cost = 0.0
    output_cost = 0.0
    subagent_cost = 0.0
    cache_miss_overhead = 0.0
    priced_calls = 0
    total_calls = 0
    in_sum = out_sum = cr_sum = cw_sum = 0
    latest_ts = None

    def accumulate(items, is_sub):
        nonlocal total_cost, uncached_cost, cached_cost, output_cost, subagent_cost, cache_miss_overhead
        nonlocal priced_calls, total_calls, in_sum, out_sum, cr_sum, cw_sum, latest_ts
        for call in items:
            if call.get("estimated"):
                continue
            ts = call.get("ts")
            if day_start is not None and (ts is None or ts < day_start):
                continue
            total_calls += 1
            in_sum += call.get("in", 0)
            out_sum += call.get("out", 0)
            cr_sum += call.get("cr", 0)
            cw_sum += call.get("cw", 0)
            if ts is not None and (latest_ts is None or ts > latest_ts):
                latest_ts = ts
            split = pricing.cost_split(
                call.get("model"),
                input_tokens=call.get("in", 0),
                output_tokens=call.get("out", 0),
                cache_read=call.get("cr", 0),
                cache_write=call.get("cw", 0),
                cache_write_1h=call.get("cw1h", 0),
                speed=call.get("speed", "standard"),
                catalog=catalog,
            )
            if split is not None:
                total_cost += split[0]
                cache_miss_overhead += pricing.cache_miss_overhead(
                    call.get("model"),
                    input_tokens=call.get("in", 0),
                    cache_read=call.get("cr", 0),
                    cache_write=call.get("cw", 0),
                    cache_write_1h=call.get("cw1h", 0),
                    speed=call.get("speed", "standard"),
                    catalog=catalog,
                )
                if is_sub:
                    subagent_cost += split[0]
                else:
                    uncached_cost += split[1]
                    cached_cost += split[2]
                    output_cost += split[3]
                priced_calls += 1

    accumulate(calls, False)
    if sub_calls:
        accumulate(sub_calls, True)

    if total_calls == 0:
        return None
    partial = 0 < priced_calls < total_calls
    record = {
        "cost": total_cost if priced_calls > 0 else None,
        "calls": total_calls,
        "inputTokens": in_sum,
        "outputTokens": out_sum,
        "cacheReadTokens": cr_sum,
        "cacheWriteTokens": cw_sum,
    }
    if priced_calls > 0:
        record["uncachedCost"] = uncached_cost
        record["cachedCost"] = cached_cost
        record["outputCost"] = output_cost
        if subagent_cost > 0:
            record["subagentCost"] = subagent_cost
        if cache_miss_overhead > 0:
            record["cacheMissOverhead"] = round(cache_miss_overhead, 4)
    if partial:
        record["partialCost"] = True
    if latest_ts is not None:
        record["ended"] = latest_ts
    return record


def _today_start(now=None):
    current = datetime.now() if now is None else datetime.fromtimestamp(now)
    return current.replace(hour=0, minute=0, second=0, microsecond=0).timestamp()


def session_report(provider, home, period="lifetime", now=None, catalog=None, cache_path=None):
    cat = catalog if catalog is not None else pricing.load_catalog(pricing.default_cache_path(home))
    day_start = _today_start(now) if period == "today" else None

    if provider in ("codex", "antigravity"):
        calls_map = provider_calls(provider, home, cache_path=cache_path)
        report = {}
        for sid, calls in calls_map.items():
            summary = _summarize_calls(calls, cat, day_start=day_start)
            if summary is not None:
                report[sid] = summary
        return report

    if provider != "claude":
        return {}

    cpath = Path(cache_path) if cache_path is not None else default_cache_path(home)
    cache = _load_cache(cpath)
    dirty = False
    main_files, subagents = _claude_session_files(home)
    report = {}

    for sid in set(main_files) | set(subagents):
        paths = main_files.get(sid, [])
        if len(paths) > 1:
            continue
        main_calls = []
        sub_calls = []
        if len(paths) == 1:
            p = paths[0]
            entry, changed = _cached_calls(
                cache, p, lambda path=p, s=sid: {"calls": scan_claude_file(path, expected_session=s, is_subagent=False)}
            )
            dirty = dirty or changed
            if entry:
                main_calls.extend(entry.get("calls") or [])
        for sub in subagents.get(sid, []):
            entry, changed = _cached_calls(
                cache, sub, lambda path=sub: {"calls": scan_claude_file(path, expected_session=None, is_subagent=True)}
            )
            dirty = dirty or changed
            if entry:
                sub_calls.extend(entry.get("calls") or [])
        summary = _summarize_calls(main_calls, cat, day_start=day_start, sub_calls=sub_calls)
        if summary is not None:
            report[sid] = summary

    if dirty:
        _save_cache(cpath, cache)
    return report


def daily_summary(home, now=None, catalog=None, cache_path=None):
    """Return today's total USD spend per provider and overall across all sessions."""
    cat = catalog if catalog is not None else pricing.load_catalog(pricing.default_cache_path(home))
    providers = {}
    total_cost = 0.0
    any_known = False
    any_partial = False
    any_unpriced = False
    any_error = False

    for provider in ("codex", "claude", "antigravity"):
        try:
            rep = session_report(provider, home, period="today", now=now, catalog=cat, cache_path=cache_path)
            if not rep:
                providers[provider] = {"cost": 0.0, "partial": False}
                any_known = True
                continue
            known = [item["cost"] for item in rep.values() if isinstance(item.get("cost"), (int, float))]
            partial = len(known) < len(rep) or any(item.get("partialCost") for item in rep.values())
            if known:
                subtotal = sum(known)
                providers[provider] = {"cost": subtotal, "partial": bool(partial)}
                total_cost += subtotal
                any_known = True
                if partial:
                    any_partial = True
            else:
                providers[provider] = {"cost": None, "partial": False}
                any_unpriced = True
        except (OSError, ValueError, sqlite3.Error):
            providers[provider] = None
            any_error = True

    if any_known:
        overall = {"cost": total_cost, "partial": bool(any_partial or any_unpriced or any_error)}
    else:
        overall = {"cost": None, "partial": False}
    providers["total"] = overall
    return providers


def claude_spend(session, home, now=None, catalog=None, cache_path=None):
    """Compute per-turn rates, recent spend window, and helper breakdown for one Claude session."""
    cat = catalog if catalog is not None else pricing.load_catalog(pricing.default_cache_path(home))
    cpath = Path(cache_path) if cache_path is not None else default_cache_path(home)
    cache = _load_cache(cpath)
    dirty = False
    main_files, subagents = _claude_session_files(home)
    paths = main_files.get(session, [])
    if len(paths) > 1:
        return {}

    now_ts = datetime.now().timestamp() if now is None else now
    day_start = _today_start(now_ts)
    recent_events = []
    split_events = []
    today_drivers = []
    lifetime_drivers = []
    turn_totals = defaultdict(float)
    turn_times = {}
    turn_unpriced = set()

    if len(paths) == 1:
        p = paths[0]
        entry, changed = _cached_calls(
            cache, p, lambda path=p, s=session: {"calls": scan_claude_file(path, expected_session=s, is_subagent=False)}
        )
        dirty = dirty or changed
        for call in (entry or {}).get("calls") or []:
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
            turn = call.get("turn", 0)
            ts = call.get("ts")
            if split is None:
                turn_unpriced.add(turn)
            else:
                amt, unc_c, cac_c, out_c = split
                turn_totals[turn] += amt
                drv = classify_call_driver(call, split, catalog=cat)
                lifetime_drivers.append(drv)
                if ts is not None and ts >= day_start:
                    today_drivers.append(drv)
                if ts is not None:
                    turn_times[turn] = max(turn_times.get(turn, ts), ts)
                    if now_ts - 3600 < ts <= now_ts + 60 and amt > 0:
                        recent_events.append((ts, amt))
                        split_events.append((ts, unc_c, cac_c, out_c, 0.0))

    helpers = []
    helper_total = 0.0
    for sub in sorted(subagents.get(session, [])):
        entry, changed = _cached_calls(
            cache, sub, lambda path=sub: {"calls": scan_claude_file(path, expected_session=None, is_subagent=True)}
        )
        dirty = dirty or changed
        sub_calls = (entry or {}).get("calls") or []
        role = _claude_helper_role(sub)
        reviewer = is_reviewer(role)
        item = {"id": sub.stem, "reviewer": reviewer}
        if not reviewer and isinstance(role, str) and role.strip():
            item["role"] = role.strip()
        sub_cost = 0.0
        sub_today_cost = 0.0
        sub_latest_ts = None
        sub_today_ts = None
        priced = 0
        sub_model = None
        for call in sub_calls:
            if call.get("model"):
                sub_model = str(call["model"]).rsplit("/", 1)[-1]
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
            ts = call.get("ts")
            if amt is not None:
                sub_cost += amt
                priced += 1
                if ts is not None:
                    sub_latest_ts = ts if sub_latest_ts is None else max(sub_latest_ts, ts)
                    if ts >= day_start:
                        sub_today_cost += amt
                        sub_today_ts = ts if sub_today_ts is None else max(sub_today_ts, ts)
                    if now_ts - 3600 < ts <= now_ts + 60 and amt > 0:
                        recent_events.append((ts, amt))
                        split_events.append((ts, 0.0, 0.0, 0.0, amt))
        if sub_model and not reviewer:
            item["model"] = sub_model
        if sub_calls:
            item["calls"] = len(sub_calls)
            if priced == len(sub_calls):
                item["cost"] = sub_cost
                helper_total += sub_cost
                if not reviewer and sub_cost > 0:
                    lbl = f"Subagent · {item.get('role') or 'helper'}"
                    lifetime_drivers.append({"ts": sub_latest_ts, "cost": round(sub_cost, 5), "kind": "subagent", "label": lbl})
                    if sub_today_cost > 0 and sub_today_ts is not None:
                        today_drivers.append({"ts": sub_today_ts, "cost": round(sub_today_cost, 5), "kind": "subagent", "label": lbl})
        helpers.append(item)

    if dirty:
        _save_cache(cpath, cache)

    priced_turns = sorted(
        (turn_times.get(t, float(t)), cost_val)
        for t, cost_val in turn_totals.items()
        if t not in turn_unpriced
    )
    result = {}
    if priced_turns:
        amounts = [c for _, c in priced_turns]
        result.update(
            average=sum(amounts) / len(amounts),
            peak=max(amounts),
            last=amounts[-1],
            unit="turns",
            asOf=now_ts,
            score=sum(c * 0.5 ** (max(0.0, now_ts - w) / 150.0) for w, c in priced_turns),
            turns=[round(c, 5) for _, c in priced_turns[-12:]],
        )
    recent_events.sort()
    result["recent"] = [[ts, amt] for ts, amt in recent_events]
    buckets = build_hourly_buckets(split_events, now_ts)
    if buckets:
        result["buckets"] = buckets
    drivers = select_top_drivers(today_drivers, now_ts, lifetime_fallback=lifetime_drivers)
    if drivers:
        result["drivers"] = drivers
    if helpers:
        result["helpers"] = helpers
        result["agentCost"] = helper_total
    return result


def antigravity_detail(session, home, cache_path=None):
    """Return latest measured request's context tokens, split, model, and context window."""
    db = _antigravity_dbs(home).get(session.lower())
    if db is None:
        return {}
    cpath = Path(cache_path) if cache_path is not None else default_cache_path(home)
    cache = _load_cache(cpath)
    entry, changed = _cached_calls(
        cache, db, lambda d=db, s=session.lower(): {"session": s, "calls": antigravity_context.parse_calls(d)}
    )
    if changed:
        _save_cache(cpath, cache)
    calls = [c for c in (entry or {}).get("calls") or [] if not c.get("estimated")]
    if not calls:
        return {}
    latest = max(enumerate(calls), key=lambda pair: (pair[1].get("ts") or -1.0, pair[0]))[1]
    cached = latest.get("cr", 0)
    fresh = latest.get("in", 0) + latest.get("cw", 0)
    context = fresh + cached
    result = {"context": context, "cachedInput": cached, "freshInput": fresh, "model": latest.get("model")}
    if isinstance(latest.get("window"), int) and latest["window"] > 0:
        result["contextWindow"] = latest["window"]
    return result
