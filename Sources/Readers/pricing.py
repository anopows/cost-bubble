"""LiteLLM model pricing catalog with daily local caching and offline fallback."""
import json
import math
import os
from pathlib import Path
import re
import tempfile
import time
import urllib.request

LITELLM_URL = "https://raw.githubusercontent.com/BerriAI/litellm/main/model_prices_and_context_window.json"
CACHE_TTL_SECONDS = 24 * 60 * 60
RETRY_TTL_SECONDS = 30 * 60
ONE_HOUR_CACHE_MULTIPLIER = 1.6
SNAPSHOT_PATH = Path(__file__).resolve().with_name("pricing_snapshot.json")

_PROVIDER_PREFIXES = (
    "openai/",
    "anthropic/",
    "google/",
    "gemini/",
    "vertex_ai/",
    "bedrock/",
    "azure/",
    "openrouter/openai/",
    "openrouter/anthropic/",
    "openrouter/google/",
)
_TIER_KEY_RE = re.compile(
    r"^(input_cost_per_token|output_cost_per_token|cache_read_input_token_cost|cache_creation_input_token_cost)_above_(\d+)k_tokens$"
)
_DATE_SUFFIX_RE = re.compile(r"(?:[-@])(?:\d{8}|\d{4}-\d{2}-\d{2})$")
_TIER_SUFFIX_RE = re.compile(r"-tiered-(?:minimal|low|medium|high)$")
_TRAILING_TAGS = ("-latest", "-preview", "-exp")


def _finite_nonneg(value):
    return isinstance(value, (int, float)) and not isinstance(value, bool) and math.isfinite(value) and value >= 0


def parse_litellm(raw):
    """Convert LiteLLM model_prices_and_context_window.json into compact rate entries."""
    catalog = {}
    if not isinstance(raw, dict):
        return catalog
    for name, spec in raw.items():
        if not isinstance(name, str) or not isinstance(spec, dict) or name == "sample_spec":
            continue
        inp = spec.get("input_cost_per_token")
        outp = spec.get("output_cost_per_token")
        if not (_finite_nonneg(inp) or _finite_nonneg(outp)):
            continue
        in_rate = float(inp) if _finite_nonneg(inp) else 0.0
        out_rate = float(outp) if _finite_nonneg(outp) else 0.0
        entry = {"in": in_rate, "out": out_rate}
        cr = spec.get("cache_read_input_token_cost")
        if _finite_nonneg(cr):
            entry["cr"] = float(cr)
        cw = spec.get("cache_creation_input_token_cost")
        if _finite_nonneg(cw):
            entry["cw"] = float(cw)
        prio_in = spec.get("input_cost_per_token_priority")
        if _finite_nonneg(prio_in) and in_rate > 0:
            ratio = float(prio_in) / in_rate
            if 1.0 < ratio <= 100.0:
                entry["fast"] = round(ratio, 4)

        tiers = {}
        for field, value in spec.items():
            match = _TIER_KEY_RE.match(field)
            if match and _finite_nonneg(value):
                metric, k_tokens = match.group(1), int(match.group(2)) * 1000
                tiers.setdefault(k_tokens, {})[metric] = float(value)
        if tiers:
            threshold = min(tiers)
            tier_vals = tiers[threshold]
            entry["tier"] = [
                threshold,
                tier_vals.get("input_cost_per_token"),
                tier_vals.get("output_cost_per_token"),
                tier_vals.get("cache_read_input_token_cost"),
                tier_vals.get("cache_creation_input_token_cost"),
            ]

        key = name.lower()
        catalog[key] = entry
        for prefix in _PROVIDER_PREFIXES:
            if key.startswith(prefix):
                bare = key[len(prefix):]
                catalog.setdefault(bare, entry)
    return catalog


def default_cache_path(home=None):
    base = Path(home) if home is not None else Path.home()
    return base / "Library/Caches/io.github.anopows.cost-bubble/litellm-pricing.json"


def _load_snapshot():
    try:
        data = json.loads(SNAPSHOT_PATH.read_bytes())
        return data if isinstance(data, dict) else {}
    except (OSError, ValueError):
        return {}


def _write_json_atomic(path, payload):
    try:
        path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(mode="w", dir=path.parent, delete=False) as stream:
            json.dump(payload, stream, separators=(",", ":"))
        os.replace(stream.name, path)
    except OSError:
        pass


def _fetch_litellm(timeout=3.5):
    request = urllib.request.Request(LITELLM_URL, headers={"User-Agent": "cost-bubble"})
    with urllib.request.urlopen(request, timeout=timeout) as response:
        if getattr(response, "status", 200) != 200:
            raise OSError("Unexpected HTTP status")
        return parse_litellm(json.loads(response.read()))


def load_catalog(cache_path=None, allow_network=True, now=None):
    """Return merged pricing catalog (live LiteLLM cache overriding bundled snapshot)."""
    catalog = _load_snapshot()
    path = Path(cache_path) if cache_path is not None else default_cache_path()
    now = time.time() if now is None else now
    cached = {}
    fetched_at = 0.0
    failed_at = 0.0
    try:
        raw = json.loads(path.read_bytes())
        if isinstance(raw, dict) and raw.get("version") == 1:
            if isinstance(raw.get("data"), dict):
                cached = raw["data"]
            fetched_at = float(raw.get("fetchedAt") or 0)
            failed_at = float(raw.get("failedAt") or 0)
    except (OSError, ValueError, TypeError):
        pass

    network_allowed = allow_network and os.environ.get("COST_BUBBLE_NO_NETWORK") != "1"
    stale = (now - fetched_at) >= CACHE_TTL_SECONDS
    retry_ready = (now - failed_at) >= RETRY_TTL_SECONDS
    if network_allowed and stale and retry_ready:
        try:
            fresh = _fetch_litellm()
            if fresh:
                cached = fresh
                _write_json_atomic(path, {"version": 1, "fetchedAt": now, "data": fresh})
        except Exception:
            _write_json_atomic(path, {"version": 1, "fetchedAt": fetched_at, "failedAt": now, "data": cached})

    if cached:
        catalog.update(cached)
    return catalog


def _candidates(raw_model):
    if not isinstance(raw_model, str):
        return
    name = raw_model.strip().lower()
    if not name or name in ("unknown", "<synthetic>"):
        return
    if ":" in name:
        name = name.split(":", 1)[0]
    variants = [name]
    for prefix in _PROVIDER_PREFIXES:
        if name.startswith(prefix):
            variants.append(name[len(prefix):])
    if "/" in name:
        variants.append(name.rsplit("/", 1)[-1])

    seen = set()
    queue = list(variants)
    while queue:
        item = queue.pop(0)
        if not item or item in seen:
            continue
        seen.add(item)
        yield item
        stripped = _DATE_SUFFIX_RE.sub("", item)
        if stripped != item and stripped not in seen:
            queue.append(stripped)
        untiered = _TIER_SUFFIX_RE.sub("", item)
        if untiered != item and untiered not in seen:
            queue.append(untiered)
        for suffix in _TRAILING_TAGS:
            if item.endswith(suffix):
                queue.append(item[: -len(suffix)])
        # Claude version dots/hyphens: claude-opus-4.6 <-> claude-opus-4-6
        if item.startswith("claude-"):
            swapped = re.sub(r"(\d+)\.(\d+)", r"\1-\2", item)
            if swapped != item and swapped not in seen:
                queue.append(swapped)
            dotted = re.sub(r"(opus|sonnet|haiku)-(\d+)-(\d+)", r"\1-\2.\3", item)
            if dotted != item and dotted not in seen:
                queue.append(dotted)


def lookup(model, catalog):
    if not catalog:
        return None
    for key in _candidates(model):
        entry = catalog.get(key)
        if isinstance(entry, dict):
            return entry
    return None


def cost_split(
    model,
    input_tokens=0,
    output_tokens=0,
    cache_read=0,
    cache_write=0,
    cache_write_1h=0,
    speed="standard",
    catalog=None,
):
    """Price one model call in USD as (total, uncached_in, cached_in, output), or None when unpriced."""
    entry = lookup(model, catalog)
    if entry is None:
        return None
    inp = max(0, int(input_tokens or 0))
    outp = max(0, int(output_tokens or 0))
    cr = max(0, int(cache_read or 0))
    cw_1h = max(0, int(cache_write_1h or 0))
    cw_total = max(max(0, int(cache_write or 0)), cw_1h)
    cw_5m = max(0, cw_total - cw_1h)

    in_rate = float(entry.get("in") or 0.0)
    out_rate = float(entry.get("out") or 0.0)
    cr_rate = float(entry["cr"]) if entry.get("cr") is not None else in_rate
    if entry.get("cw") is not None:
        cw_rate = float(entry["cw"])
    elif isinstance(model, str) and ("claude" in model.lower() or "anthropic" in model.lower()):
        cw_rate = in_rate * 1.25
    else:
        cw_rate = in_rate

    prompt_tokens = inp + cr + cw_total
    tier = entry.get("tier")
    if isinstance(tier, list) and len(tier) >= 4 and tier[0] and prompt_tokens > tier[0]:
        if tier[1] is not None:
            in_rate = float(tier[1])
        if tier[2] is not None:
            out_rate = float(tier[2])
        if tier[3] is not None:
            cr_rate = float(tier[3])
        if len(tier) >= 5 and tier[4] is not None:
            cw_rate = float(tier[4])

    multiplier = float(entry.get("fast") or 1.0) if speed == "fast" else 1.0
    uncached_cost = multiplier * (inp * in_rate + cw_5m * cw_rate + cw_1h * cw_rate * ONE_HOUR_CACHE_MULTIPLIER)
    cached_cost = multiplier * (cr * cr_rate)
    output_cost = multiplier * (outp * out_rate)
    return uncached_cost + cached_cost + output_cost, uncached_cost, cached_cost, output_cost


def model_tier_info(model, catalog=None):
    """Return {'threshold': int, 'multiplier': float|None} when model has a long-context pricing tier."""
    entry = lookup(model, catalog)
    if not isinstance(entry, dict):
        return None
    tier = entry.get("tier")
    if not (isinstance(tier, list) and len(tier) >= 2 and tier[0]):
        return None
    in_rate = float(entry.get("in") or 0.0)
    tier_in = tier[1]
    multiplier = round(float(tier_in) / in_rate, 2) if (in_rate > 0 and tier_in is not None and float(tier_in) > in_rate) else None
    return {"threshold": int(tier[0]), "multiplier": multiplier}


def cache_miss_overhead(
    model,
    input_tokens=0,
    cache_read=0,
    cache_write=0,
    cache_write_1h=0,
    speed="standard",
    catalog=None,
):
    """Estimate extra USD spent on uncached/cache-write tokens vs. if they had been cache reads."""
    entry = lookup(model, catalog)
    if entry is None or entry.get("cr") is None:
        return 0.0
    inp = max(0, int(input_tokens or 0))
    cr = max(0, int(cache_read or 0))
    cw_1h = max(0, int(cache_write_1h or 0))
    cw_total = max(max(0, int(cache_write or 0)), cw_1h)
    cw_5m = max(0, cw_total - cw_1h)
    fresh_tokens = inp + cw_total
    if fresh_tokens == 0:
        return 0.0

    in_rate = float(entry.get("in") or 0.0)
    cr_rate = float(entry["cr"])
    if entry.get("cw") is not None:
        cw_rate = float(entry["cw"])
    elif isinstance(model, str) and ("claude" in model.lower() or "anthropic" in model.lower()):
        cw_rate = in_rate * 1.25
    else:
        cw_rate = in_rate

    prompt_tokens = inp + cr + cw_total
    tier = entry.get("tier")
    if isinstance(tier, list) and len(tier) >= 4 and tier[0] and prompt_tokens > tier[0]:
        if tier[1] is not None:
            in_rate = float(tier[1])
        if tier[3] is not None:
            cr_rate = float(tier[3])
        if len(tier) >= 5 and tier[4] is not None:
            cw_rate = float(tier[4])

    multiplier = float(entry.get("fast") or 1.0) if speed == "fast" else 1.0
    actual_uncached = multiplier * (inp * in_rate + cw_5m * cw_rate + cw_1h * cw_rate * ONE_HOUR_CACHE_MULTIPLIER)
    cached_equiv = multiplier * (fresh_tokens * cr_rate)
    return max(0.0, actual_uncached - cached_equiv)


def cost(
    model,
    input_tokens=0,
    output_tokens=0,
    cache_read=0,
    cache_write=0,
    cache_write_1h=0,
    speed="standard",
    catalog=None,
):
    """Price one model call in USD, returning None when the model is unpriced."""
    split = cost_split(
        model,
        input_tokens=input_tokens,
        output_tokens=output_tokens,
        cache_read=cache_read,
        cache_write=cache_write,
        cache_write_1h=cache_write_1h,
        speed=speed,
        catalog=catalog,
    )
    return split[0] if split is not None else None
