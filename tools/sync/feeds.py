"""Read-only, bounded provider probes and public list-price lookups."""

import datetime as dt
import http.client
import json
import os
import re
import subprocess
import time
import urllib.request
from concurrent.futures import ThreadPoolExecutor

CATALOG = "https://models.dev/api.json"
FX = "https://api.frankfurter.dev/v1/latest?base=USD"
DAY = 86400
MODE = re.compile(r"-(?:low|medium|high|xhigh)$")


CURSOR_MODE = re.compile(
    r"(?:-(?:extra-high|low|medium|high|xhigh|minimal|none|max|fast|thinking))+$"
)
CURSOR_ID = re.compile(r"[a-zA-Z0-9][a-zA-Z0-9._/-]{0,95}")


def cursor_base(ident):
    """Use the same base IDs for CLI variants and SDK run records."""
    if ident == "auto":
        return "default"
    if ident.startswith("cursor-grok-"):
        ident = ident.removeprefix("cursor-")
    if ident.startswith(
        (
            "gpt-",
            "claude-",
            "gemini-",
            "grok-",
            "composer-",
            "muse-",
            "kimi-",
            "glm-",
            "deepseek-",
            "aws-bedrock-",
        )
    ):
        ident = CURSOR_MODE.sub("", ident)
    alias = re.fullmatch(r"claude-(\d+(?:\.\d+)?)-(sonnet|opus|haiku)", ident)
    if alias:
        ident = "claude-" + alias[2] + "-" + alias[1].replace(".", "-")
    return ident


def cursor_models(cli, root):
    """A catalog read only. Never treat a model listing as a completed request."""
    try:
        result = subprocess.run(
            [str(cli), "models"],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            cwd=root,
            env={**os.environ, "NO_COLOR": "1"},
            timeout=12,
            check=True,
        )
        if len(result.stdout) > 512 * 1024:
            return []
        lines = result.stdout.decode().splitlines()
        if not any(line.strip() == "Available models" for line in lines):
            return []
        ids = set()
        for line in lines:
            ident, sep, label = line.strip().partition(" - ")
            if sep and label and CURSOR_ID.fullmatch(ident):
                ids.add(cursor_base(ident))
        return sorted(ids) if len(ids) <= 512 else []
    except (OSError, ValueError, subprocess.SubprocessError):
        return []


def base_model(name):
    agent, _, model = name.partition(" · ")
    if agent == "Antigravity" and model.startswith("gemini-"):
        return MODE.sub("", model)
    return model


def fraction(value):
    return type(value) in (int, float) and 0 <= value <= 1


def window(kind, used, reset, now):
    if not fraction(used):
        return None
    if isinstance(reset, str):
        try:
            stamp = dt.datetime.fromisoformat(reset)
            if not stamp.tzinfo:
                return None
            reset = int(stamp.timestamp())
        except (ValueError, OSError, OverflowError):
            return None
    if type(reset) is not int or not now < reset <= now + 366 * DAY:
        return None
    return {
        "window": kind,
        "used": used,
        "reset": reset,
        "fetched_at": now,
        "valid_until": min(reset, now + 900),
    }


def antigravity(data, names, now):
    """agy usage --json, restricted to explicit group or exact model matches."""
    if data.get("status", "SUCCESS") != "SUCCESS":
        return {}
    payload = data.get("command", {}).get("data", data)
    found = {}
    for group in payload.get("groups", []):
        limits = {}
        for b in group.get("buckets", []):
            prefix, _, unit = b.get("id", "").rpartition("-")
            if prefix not in ("gemini", "3p"):
                continue
            kind = {"5h": "Session", "weekly": "Week"}.get(unit)
            remaining = b.get("remaining_fraction")
            if kind and fraction(remaining):
                q = window(kind, 1 - remaining, b.get("reset_time"), now)
                if q:
                    limits.setdefault(prefix, {})[kind] = q
        for prefix, parts in limits.items():
            # Show the window closest to exhaustion. Prefer 5h on a tie.
            q = max(parts.values(), key=lambda w: (w["used"], w["window"] == "Session"))
            if q["window"] == "Session" and "Week" in parts:
                q = dict(
                    q,
                    weekly=parts["Week"]["used"],
                    valid_until=min(q["valid_until"], parts["Week"]["reset"]),
                )
            for name in names:
                model = base_model(name)
                families = ("gemini-",) if prefix == "gemini" else ("claude-", "gpt-")
                if model.startswith(families):
                    found[name] = q
    return found


def grok(data, names, now):
    # Reject unlabelled numbers, session token counts and missing resets.
    limits = data.get("windows", [data])
    options = []
    for item in limits:
        used = item.get("used_fraction", item.get("usedFraction"))
        if used is None and fraction(item.get("remaining_fraction")):
            used = 1 - item["remaining_fraction"]
        if used is None and type(item.get("used_percent")) in (int, float):
            used = item["used_percent"] / 100
        q = window(
            "Week" if item.get("label") == "Week" else "Grok",
            used,
            item.get("resets_at", item.get("resetsAt", item.get("reset_time"))),
            now,
        )
        if q:
            options.append(q)
    return (
        dict.fromkeys(names, max(options, key=lambda v: v["used"])) if options else {}
    )


def probe(cli, agent, names, root):
    try:
        result = subprocess.run(
            [str(cli), "usage", "--json"],
            cwd=root,
            timeout=8,
            check=True,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
        )
        if len(result.stdout) > 1024 * 1024:
            return {}
        data = json.loads(result.stdout)
        parse = {"Grok": grok, "Antigravity": antigravity}[agent]
        return parse(data, names, int(time.time()))
    except (
        OSError,
        ValueError,
        KeyError,
        TypeError,
        AttributeError,
        OverflowError,
        subprocess.SubprocessError,
    ):
        return {}


def retained(q, now):
    """Validate a cached window before using it, including for historical display."""
    return (
        isinstance(q, dict)
        and q.get("window") in ("Week", "Session", "Cursor", "Grok", "Other")
        and fraction(q.get("used"))
        and ("weekly" not in q or fraction(q["weekly"]))
        and all(type(q.get(k)) is int for k in ("reset", "fetched_at", "valid_until"))
        and 0 <= now - q["fetched_at"] < DAY
        and now < q["reset"] <= q["fetched_at"] + 366 * DAY
        and q["valid_until"] <= q["fetched_at"] + 900
    )


def select(primary, secondary, now):
    """Fresh native readings win. Never average providers or refresh old timestamps."""

    def fresh(q):
        return (
            retained(q, now)
            and 0 <= now - q["fetched_at"] < 900
            and now < min(q["valid_until"], q["reset"])
        )

    if fresh(primary):
        return primary
    if fresh(secondary) and (
        not retained(primary, now) or secondary["fetched_at"] > primary["fetched_at"]
    ):
        return dict(secondary, source="snapshot")
    return primary if retained(primary, now) else None


def conflicts(a, b, now):
    if (
        not retained(a, now)
        or not retained(b, now)
        or min(a["valid_until"], b["valid_until"]) <= now
    ):
        return False
    return a["window"] == b["window"] and (
        abs(a["reset"] - b["reset"]) > 60 or abs(a["used"] - b["used"]) > 0.010001
    )


def fetch(url):
    # Both requests are fixed, public HTTPS URLs. Never send installed model IDs.
    req = urllib.request.Request(
        url,
        headers={
            "User-Agent": "TokenRail/0.8.1 (+https://github.com/yessur3808/TokenRail)",
            "Accept": "application/json",
        },
    )
    with urllib.request.urlopen(req, timeout=8) as response:
        limit = 16 * 1024 * 1024
        raw = response.read(limit + 1)
        if len(raw) > limit or response.url != url:
            raise ValueError("unexpected catalog response")
        return json.loads(raw)


def positive(n):
    return type(n) in (int, float) and 0 < n <= 1_000_000


def rates(cost):
    if not isinstance(cost, dict):
        return None
    row = [cost.get(k) for k in ("input", "output", "cache_read", "cache_write")]
    if not all(positive(x) for x in row[:2]):
        return None
    if not all(
        x is None or positive(x) or (type(x) in (float, int) and x == 0)
        for x in row[2:]
    ):
        return None
    return row


def price_table(data):
    # Namespace by API provider. A matching string from another vendor is not a price.
    table = {}
    for provider in ("openai", "anthropic", "google", "xai"):
        for ident, model in data.get(provider, {}).get("models", {}).items():
            cost = model.get("cost")
            base = rates(cost)
            if not base:
                continue
            tiers = []
            for item in cost.get("tiers", []):
                tier = item.get("tier", {})
                size = tier.get("size")
                if (
                    tier.get("type") == "context"
                    and type(size) is int
                    and size > 0
                    and rates(item)
                ):
                    tiers.append((size, rates(item)))
            table[provider + "/" + ident] = {"base": base, "tiers": sorted(tiers)}
    if not table:
        raise ValueError("empty catalog")
    return table


def exchange(data, now):
    date = dt.date.fromisoformat(data["date"])
    if not 0 <= (dt.datetime.fromtimestamp(now, dt.UTC).date() - date).days <= 7:
        raise ValueError("invalid FX date")
    if data.get("base") != "USD" or data.get("amount") != 1:
        raise ValueError("invalid FX base")
    fx = {
        k: v
        for k, v in data["rates"].items()
        if re.fullmatch("[A-Z]{3}", k) and positive(v)
    }
    if not fx:
        raise ValueError("empty FX table")
    return {**fx, "USD": 1}


def refresh_catalog(old, now):
    data = {}
    for key in ("prices", "fx"):
        entry = old.get(key)
        if (
            isinstance(entry, dict)
            and all(type(entry.get(k, 0)) is int for k in ("attempt", "checked"))
            and (not entry.get("checked") or isinstance(entry.get("values"), dict))
        ):
            data[key] = entry

    def update(key):
        entry = data.get(key, {})
        if (
            0 <= now - entry.get("attempt", 0) < 300
            or 0 <= now - entry.get("checked", 0) < DAY
        ):
            return
        try:
            result = (
                price_table(fetch(CATALOG))
                if key == "prices"
                else exchange(fetch(FX), now)
            )
            data[key] = {"checked": now, "attempt": now, "values": result}
        except (
            OSError,
            http.client.HTTPException,
            ValueError,
            TypeError,
            KeyError,
            AttributeError,
            OverflowError,
        ):
            data[key] = dict(entry, attempt=now)

    with ThreadPoolExecutor(2) as pool:
        list(pool.map(update, ("prices", "fx")))
    return data


def price_id(name):
    agent, _, _ = name.partition(" · ")
    ident = base_model(name)
    vendor = {
        "Codex": "openai",
        "Claude Code": "anthropic",
        "Grok": "xai",
        "Gemini CLI": "google",
    }.get(agent)
    if agent in ("Antigravity", "Cursor"):
        for family, supplier in (
            ("gemini-", "google"),
            ("claude-", "anthropic"),
            ("gpt-", "openai"),
            ("grok-", "xai"),
        ):
            if ident.startswith(family):
                vendor = supplier
                break
    return vendor + "/" + ident if vendor else None


def pricing(catalog, names, db, now):
    prices = catalog.get("prices", {})
    fx = catalog.get("fx", {})
    checked = prices.get("checked", 0)
    if not checked or not 0 <= now - checked < 7 * DAY:
        return {}
    conversion = (
        fx.get("values", {}) if 0 <= now - fx.get("checked", 0) < 7 * DAY else {}
    )
    items = {}
    for name in names:
        price = prices["values"].get(price_id(name))
        if price:
            items[name] = {"base": price["base"], "adjustments": {}}
    # A long-context premium applies to individual requests, never to daily totals.
    # Only scan events that might cross a listed threshold.
    thresholds = [
        limit
        for name in items
        for limit, _ in prices["values"][price_id(name)]["tiers"]
    ]
    if thresholds:
        for name, day, i, o, r, w in db.execute(
            """
            SELECT label,d,inp,outp,cache,writes FROM events e
            WHERE inp+cache+writes>? AND (secondary=0 OR NOT EXISTS
            (SELECT 1 FROM events n WHERE n.src=e.src AND n.sid=e.sid AND n.d=e.d AND n.secondary=0))
        """,
            (min(thresholds),),
        ):
            if name not in items:
                continue
            price = prices["values"][price_id(name)]
            tier = next(
                (row for limit, row in reversed(price["tiers"]) if i + r + w > limit),
                None,
            )
            if tier:
                delta = (
                    sum(
                        n * (b - a)
                        for n, a, b in zip((i, o, r, w), price["base"], tier)
                        if a is not None and b is not None
                    )
                    / 1e6
                )
                if delta:
                    days = items[name]["adjustments"]
                    days[str(day)] = days.get(str(day), 0) + delta
    return {
        "checked": checked,
        "fx_checked": fx.get("checked", 0),
        "fx": {**conversion, "USD": 1},
        "models": items,
    }
