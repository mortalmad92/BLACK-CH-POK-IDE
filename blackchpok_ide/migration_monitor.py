"""Bounded, read-only projection of the migration supervisor's real telemetry."""
from __future__ import annotations

from collections import deque
import datetime
import json
import re
import time
import unicodedata

from .migration_telemetry import safe_label, response_fields

ROUTES = ("local", "Gemini", "kilo", "blockrun", "grexlabs", "Free AI review", "Gemini review", "kilo review", "blockrun review", "grexlabs review", "discovery")
PHASES = frozenset({
    "stream_speed", "review_speed",
    "request_started", "model_selected", "catalog_received", "response_received",
    "probe_pass", "probe_unexpected", "probe_failed", "request_failed", "busy",
    "loading", "loaded", "generation_started", "generation_progress",
    "watchdog_wait", "watchdog_stop", "watchdog_timeout", "worker_started",
    "worker_terminate", "worker_exited", "candidate_triaged", "review_response",
    "review_failed", "discovery_candidate", "point_repair_applied",
    "point_repair_requested", "point_repair_skipped", "point_repair_rejected",
    "request_cancelled", "peer_skipped", "model_health", "duplicate_candidate",
    "provider_inventory", "peer_prefetch", "review_started", "directory_catalog", "model_quality",
})
HEALTH_FIELDS = ("health_known", "health_unreliable", "health_quarantined", "health_recoverable",
                 "health_failures", "health_empty", "health_incomplete",
                 "health_unavailable", "health_successes", "health_recovered",
                 "health_streak", "health_model_failures", "health_model_successes",
                 "health_retry_seconds")
MAX_READ = 128 * 1024
MAX_LINE = 32 * 1024
MAX_ACTIVITY = 40
LOG_HIGH_WATER = 16 * 1024 * 1024
LOG_KEEP_TAIL = 12 * 1024 * 1024
LOG_VIEW_TAIL = 256 * 1024


def read_log_tail(path, limit=LOG_VIEW_TAIL):
    with path.open("rb") as stream:
        size = stream.seek(0, 2)
        start = max(0, size - limit)
        stream.seek(start)
        data = stream.read(limit)
    if start:
        data = data.partition(b"\n")[2]
    return data.decode("utf8", errors="replace")
ERROR_PHASES = frozenset(("probe_failed", "request_failed", "review_failed", "watchdog_timeout", "probe_unexpected"))


def validated_inventory(value):
    """Accept bounded host-authored provider declarations, never URL credentials."""
    from urllib.parse import urlsplit
    result = {}
    if not isinstance(value, list):
        return result
    # Transport pages are bounded, not the total number of validated entries.
    for entry in value:
        if not isinstance(entry, dict):
            continue
        name, endpoint, access = (entry.get(k) for k in ("name", "endpoint", "access"))
        if (not isinstance(name, str) or not re.fullmatch(r"(?:Gemini|[a-z][a-z0-9_-]{0,39})", name)
                or name in ("local", "discovery") or access not in ("translation", "review", "protected", "pending")
                or not isinstance(endpoint, str) or len(endpoint) > 180):
            continue
        try:
            u = urlsplit(endpoint)
            if (u.scheme != "https" or not u.hostname or u.username or u.password
                    or u.port is not None or u.query or u.fragment
                    or not re.fullmatch(r"[a-z0-9.-]+", u.hostname)
                    or not re.fullmatch(r"(?:/[A-Za-z0-9_-]+){1,5}", u.path)
                    or safe_label(endpoint) != endpoint):
                continue
        except ValueError:
            continue
        result[name] = {"endpoint": endpoint, "access": access}
        count = entry.get("model_count")
        if type(count) is int and count >= 0:
            result[name]["model_count"] = count
        verified = entry.get("verified_at")
        if type(verified) in (int, float) and 0 < verified <= time.time() + 5:
            result[name]["verified_at"] = verified
        if access == "pending" and "reason" in entry:
            result[name].update(reason=safe_label(entry["reason"]), catalog_ok=entry.get("catalog_ok") is True)
            if entry.get("anonymous_quarantine") is True:
                result[name]["anonymous_quarantine"] = True
    return result


def api_toggle_ready(snapshot, name, online, now=None):
    """An endpoint is not eligible for manual re-enable on catalog evidence alone."""
    if not online:
        return False
    now = time.time() if now is None else now
    entry = snapshot.get("providers", {}).get(name, {})
    if entry.get("access") in (None, "pending"):
        return False
    rows = snapshot.get("rows", {})
    states = (rows.get(name, {}), rows.get(name + " review", {}))
    for row in states:
        if row.get("awaiting_recovery"):
            continue
        stamp = row.get("last_verified", 0)
        if 0 <= now - stamp <= 300:
            return True
    stamp = entry.get("verified_at", 0)
    return not any(row.get("awaiting_recovery") for row in states) and 0 <= now - stamp <= 300


def api_permission_status(snapshot, name, online, allowed, now=None):
    entry = snapshot.get("providers", {}).get(name, {})
    rows = snapshot.get("rows", {})
    reason = entry.get("reason") or rows.get(name, {}).get("reason") or rows.get(name + " review", {}).get("reason") or ""
    if not allowed:
        return "disabled", reason
    if not online:
        return "offline", reason
    if entry.get("access") in (None, "pending"):
        return "pending", reason
    if api_toggle_ready(snapshot, name, online, now):
        return "ready", reason
    return "retry", reason


def copy_api_inventory(snapshot, route="discovery", *, addresses_only=False):
    """Export validated HTTPS endpoints and public model metadata, never keys or logs."""
    providers = snapshot.get("providers", {})
    rows = snapshot.get("rows", {})
    entries = {}
    for name, entry in providers.items():
        if isinstance(entry, dict):
            entries.update(validated_inventory([dict(entry, name=name)]))
    if route != "discovery":
        name = route.removesuffix(" review")
        entries = {name: entries[name]} if name in entries else {}
    if addresses_only:
        return "\n".join(sorted({entry["endpoint"] for entry in entries.values()}))
    result = []
    for name, entry in sorted(entries.items()):
        models = set()
        for row in (rows.get(name, {}), rows.get(name + " review", {})):
            observed = row.get("models", [])
            if isinstance(observed, (list, tuple)):
                models.update(safe_label(model) for model in observed if isinstance(model, str))
            if isinstance(row.get("model"), str):
                models.add(safe_label(row["model"]))
        models.discard("")
        result.append("\n".join((name + " [" + entry["access"] + "]", entry["endpoint"],
                                 "Models: " + ", ".join(sorted(models)),
                                 *([entry["reason"]] if entry.get("reason") else []))))
    return "\n\n".join(result)


def live_speeds(row, now):
    """Rates are delivered characters per second, never token estimates."""
    return [(model, rate) for model, rate, stamp in row.get("rates", {}).values()
            if 0 <= now - stamp < 3]


def discovery_summary(snapshot):
    """Compact aggregate for the sidebar; the full registry stays in the table."""
    counts = {"total": 0, "admitted": 0, "pending": 0, "reasons": {}}
    for entry in snapshot.get("providers", {}).values():
        counts["total"] += 1
        if entry["access"] == "pending":
            counts["pending"] += 1
            reason = entry.get("reason") or "awaiting probe"
            counts["reasons"][reason] = counts["reasons"].get(reason, 0) + 1
        else:
            counts["admitted"] += 1
    return counts


def model_groups(snapshot):
    """The UI shows actual providers, not fabricated static model rows."""
    inventory = snapshot.get("providers", {})
    rows = snapshot.get("rows", {})
    approved = sorted(k for k, v in inventory.items() if v["access"] != "pending")
    # Before the first inventory, preserve actual legacy activity only.
    if not snapshot.get("inventory_received"):
        approved = sorted(k for k in ("Gemini", "kilo", "blockrun", "grexlabs") if rows.get(k))
    reviews = [k + " review" for k in approved if rows.get(k + " review")]
    if rows.get("Free AI review"):
        reviews.append("Free AI review")
    def visible(route):
        if inventory.get(route, {}).get("access") in ("protected", "review"):
            route += " review"
        row = rows.get(route, {})
        return not row.get("awaiting_recovery") and row.get("phase") not in ERROR_PHASES
    return (("discovery",), ("local",), tuple(filter(visible, approved)), tuple(filter(visible, reviews)))


def display_preview(value):
    """Display only bounded, filtered response previews, never private reasoning."""
    if not isinstance(value, str):
        return None
    checked = response_fields(value).get("response_preview", "[withheld]")
    clean = "".join(c for c in checked if c in "\n\t" or not unicodedata.category(c).startswith("C"))
    return response_fields(clean).get("response_preview", "[withheld]")


def activity_text(events, empty="No events yet"):
    """Plain text only: model output is never executed or interpreted as UI markup."""
    lines = []
    for event in events:
        clock = datetime.datetime.fromtimestamp(event["time"]).strftime("%H:%M:%S")
        bits = [clock, event["phase"]]
        for key in ("model", "purpose", "file", "reason", "finish"):
            if event.get(key):
                bits.append(str(event[key]))
        for key in ("chars", "fragments", "completion_tokens", "tokens_per_second", "seconds", "elapsed_seconds", "attempt", "eligible_models", "candidates"):
            if key in event:
                bits.append(f"{key}: {event[key]}")
        if event["phase"] == "model_health":
            for key in HEALTH_FIELDS:
                if key in event:
                    bits.append(f"{key}: {event[key]}")
        if event.get("findings"):
            bits.append("findings: " + ", ".join(event["findings"]))
        if "selected" in event:
            bits.append("selected" if event["selected"] else "not selected")
        lines.append(" · ".join(bits))
        if "response_preview" in event:
            lines.append(event["response_preview"] + ("\n[… truncated]" if event.get("preview_truncated") else ""))
    return "\n\n".join(lines) if lines else empty


def number(data, key):
    value = data.get(key)
    return value if type(value) in (int, float) and 0 <= value <= 10000000 else None


class MigrationMonitor:
    def __init__(self, path):
        self.path = path
        self.offset = 0
        self.partial = b""
        self.discard = False
        self.rows = {}
        self.inventories = {}
        self.pages = {}
        self.providers = {}
        self.recent = deque(maxlen=12)
        self.activity = {route: deque(maxlen=MAX_ACTIVITY) for route in ROUTES}

    def ingest(self, data):
        if not isinstance(data, dict):
            return
        provider, phase = data.get("provider"), data.get("phase")
        if not isinstance(provider, str) or not isinstance(phase, str) or phase not in PHASES:
            return
        if phase == "directory_catalog":
            if provider == "discovery":
                row = self.rows.setdefault("discovery", {"phase": "unknown", "responses": 0, "failures": 0})
                for key in ("directory_sources", "directory_endpoints", "review_endpoints", "review_admissions"):
                    value = number(data, key)
                    if value is not None:
                        row[key] = value
            return
        if phase == "provider_inventory":
            origin = data.get("origin")
            if provider != "discovery" or origin not in ("translation", "review"):
                return
            entries = validated_inventory(data.get("providers"))
            if "batch" in data:
                batch, page = data["batch"], data.get("page")
                if type(batch) is not str or not re.fullmatch("[a-f0-9]{32}", batch) or type(page) is not int:
                    return
                if page == 0:
                    self.pages[origin] = (batch, 0, {})
                pending = self.pages.get(origin)
                if not pending or pending[:2] != (batch, page):
                    return
                pending[2].update(entries)
                if data.get("final") is not True:
                    self.pages[origin] = (batch, page+1, pending[2])
                    return
                entries = pending[2]
            self.pages.pop(origin, None)
            self.inventories[origin] = entries
            self.providers = {}
            for source in ("review", "translation"):
                for name, entry in self.inventories.get(source, {}).items():
                    old = self.providers.get(name)
                    if old is None or entry["access"] == "translation" or old["access"] == "pending":
                        merged = dict(entry)
                        if old and old["endpoint"] == entry["endpoint"] and entry["access"] != "pending":
                            if old.get("verified_at"):
                                merged["verified_at"] = max(old["verified_at"], entry.get("verified_at", 0))
                            if old.get("model_count") and not merged.get("model_count"):
                                merged["model_count"] = old["model_count"]
                        self.providers[name] = merged
            # The supervisor owns anonymous admission. An old worker inventory
            # must not resurrect an endpoint after a failed revalidation.
            quarantined = {entry["endpoint"]: (name, entry)
                           for name, entry in self.inventories.get("review", {}).items()
                           if entry.get("anonymous_quarantine")}
            if quarantined:
                self.providers = {name: entry for name, entry in self.providers.items()
                                  if entry["endpoint"] not in quarantined}
                self.providers.update(dict(quarantined.values()))
            # Across the two producers, the same URL can have a reviewed alias
            # and a discovery hash. Prefer an admitted route over a pending alias.
            by_endpoint = {}
            ranks = {"translation": 3, "protected": 2, "review": 2, "pending": 1}
            for name, entry in self.providers.items():
                old_name = by_endpoint.get(entry["endpoint"])
                if old_name is None or ranks[entry["access"]] > ranks[self.providers[old_name]["access"]]:
                    by_endpoint[entry["endpoint"]] = name
            self.providers = {name: self.providers[name] for name in by_endpoint.values()}
            return
        route = provider + " review" if phase.startswith("review_") else provider
        if route not in ROUTES and provider not in self.providers:
            return
        if route not in self.activity:
            if len(self.activity) >= 160 and provider not in self.providers:
                return
            self.activity[route] = deque(maxlen=MAX_ACTIVITY)
        row = self.rows.setdefault(route, {"phase": "unknown", "responses": 0, "failures": 0,
                                          "probe": "unknown", "selected": 0})
        now = time.time()
        try:
            stamp = datetime.datetime.strptime(data["time"], "%Y-%m-%dT%H:%M:%S%z").timestamp()
        except (KeyError, ValueError, TypeError, OverflowError):
            return
        stamp = min(now, stamp)
        if phase in ("stream_speed", "review_speed"):
            request = data.get("request")
            if type(request) is not str or not re.fullmatch("[0-9a-f]{32}", request):
                return
            rates = {k:v for k,v in row.get("rates", {}).items() if now-v[2] < 3}
            rates.pop(request, None)
            speed = number(data, "cps")
            sampled = data.get("sampled")
            if (not data.get("ended") and speed and type(sampled) in (int, float)
                    and 0 <= now-sampled < 3 and len(rates) < 16):
                rates[request] = (safe_label(data.get("model")), speed, sampled)
            row["rates"] = rates
            return
        if route == "local" and phase == "generation_progress":
            chars, seconds = number(data, "chars"), number(data, "seconds")
            sampled = data.get("sampled", stamp)
            previous = row.pop("sample", None)
            row.pop("rates", None)
            if chars and seconds is not None and type(sampled) in (int, float):
                row["sample"] = (chars, seconds)
                if previous and chars > previous[0] and 0.5 <= seconds-previous[1] <= 3:
                    rate = (chars-previous[0])/(seconds-previous[1])
                    row["rates"] = {"local": ("", rate, min(now, sampled))}
        elif route == "local" and phase != "watchdog_wait":
            row.pop("sample", None)
            row.pop("rates", None)
        row["last_event"] = stamp
        if phase in ERROR_PHASES:
            row["awaiting_recovery"] = True
        elif (phase == "probe_pass" or
              (phase in ("review_response", "response_received") and number(data, "chars")
               and (phase == "review_response" or data.get("finish") in ("stop", "STOP")))):
            row.pop("awaiting_recovery", None)
            row.pop("reason", None)
            row["last_verified"] = stamp
        worker_registry = route == "discovery" and phase == "catalog_received" and data.get("purpose") == "worker-registry"
        if route == "discovery" and phase == "catalog_received" and not worker_registry:
            count = number(data, "scans")
            previous = row.get("catalog_scans", 0)
            row["catalog_scans"] = int(count) if count is not None else previous + 1
            if row["catalog_scans"] > previous:
                row["last_catalog"] = stamp
        if phase == "catalog_received" and isinstance(data.get("models"), list):
            row["models"] = list(dict.fromkeys(safe_label(v) for v in data["models"][:128]
                                                if isinstance(v, str) and safe_label(v) != "unknown"))
        if phase == "model_health":
            row["health_model"] = safe_label(data.get("health_model"))
            row["health_time"] = stamp
            for key in HEALTH_FIELDS:
                value = number(data, key)
                if value is not None:
                    row[key] = value
        elif phase == "model_quality":
            score = number(data, "quality_score")
            samples = number(data, "quality_samples")
            if score is not None and 0 <= score <= 100 and samples is not None:
                row.update(quality_model=safe_label(data.get("quality_model")),
                           quality_score=score, quality_samples=samples)
        elif phase == "candidate_triaged":
            if data.get("selected") is True:
                row["selected"] += 1
            defects = data.get("findings")
            row["findings"] = [x for x in defects if x in ("stub", "unsafe", "platform", "panic", "missing")] if isinstance(defects, list) else []
        elif phase == "duplicate_candidate":
            row["duplicate_candidates"] = row.get("duplicate_candidates", 0) + 1
        elif phase == "peer_prefetch":
            row["peer_prefetches"] = row.get("peer_prefetches", 0) + 1
        elif phase == "peer_skipped":
            row["peer_skips"] = row.get("peer_skips", 0) + 1
        elif phase.startswith("point_repair_"):
            field = {"point_repair_applied": "point_repairs", "point_repair_requested": "point_requests",
                     "point_repair_skipped": "point_skips", "point_repair_rejected": "point_rejections"}[phase]
            row[field] = row.get(field, 0) + 1
            row["point_reason"] = safe_label(data.get("reason"))
        else:
            row["phase"] = phase
            row["phase_time"] = stamp
        if phase in ("request_started", "generation_started", "worker_started"):
            for key in ("chars", "seconds", "tokens_per_second", "completion_tokens", "finish", "reason"):
                row.pop(key, None)
        for key in ("model", "reason", "finish", "purpose"):
            if key in data and not phase.startswith("point_repair_") and phase != "peer_skipped":
                row[key] = safe_label(data[key])
        if provider == "local" and phase in ("loading", "loaded", "worker_started"):
            row.pop("context", None)
            row.pop("gpu_layers", None)
            # Engine options report the configured offload, not measured residency.
            layers = data.get("gpu_layers")
            if phase == "loaded" and type(layers) is int and -1 <= layers <= 65536:
                row["gpu_layers"] = layers
        for key in ("chars", "seconds", "tokens_per_second", "completion_tokens",
                    "context", "eligible_models", "elapsed_seconds", "candidates",
                    "search_queries", "search_successes", "admission_pending", "admission_backoff",
                    "protected_admitted", "protected_backoff", "endpoint_candidates", "verified_admissions"):
            if worker_registry and key in ("eligible_models", "candidates", "search_queries", "search_successes",
                                            "endpoint_candidates", "verified_admissions", "protected_admitted", "protected_backoff"):
                continue
            value = number(data, key)
            if value is not None:
                row[key] = value
        if phase in ("response_received", "review_response") and (number(data, "chars") or 0) > 0:
            row["responses"] += 1
            row["last_response"] = stamp
            if row.get("purpose") == "translation":
                row["translation_responses"] = row.get("translation_responses", 0) + 1
        if phase in ("request_failed", "probe_failed", "review_failed", "watchdog_timeout"):
            row["failures"] += 1
        if phase.startswith("probe_"):
            row["probe"] = phase
        if phase == "generation_started":
            row.pop("last_generation", None)
        elif phase == "generation_progress":
            row["last_generation"] = stamp
        activity = {"time": stamp, "phase": phase}
        for key in ("model", "purpose", "file", "reason", "finish"):
            if key in data:
                activity[key] = safe_label(data[key])
        for key in ("chars", "fragments", "completion_tokens", "tokens_per_second", "seconds", "elapsed_seconds", "attempt", "eligible_models", "candidates"):
            value = number(data, key)
            if value is not None:
                activity[key] = value
        if phase == "model_health":
            activity["model"] = row["health_model"]
            for key in HEALTH_FIELDS:
                if key in row:
                    activity[key] = row[key]
        if phase == "candidate_triaged":
            activity["findings"] = tuple(row.get("findings", []))
            activity["selected"] = data.get("selected") is True
        if phase in ("response_received", "review_response"):
            # Local private source previews remain withheld, even for older or forged events.
            preview = "[withheld]" if route == "local" else display_preview(data.get("response_preview"))
            if preview is not None:
                activity["response_preview"] = preview
                activity["preview_truncated"] = data.get("preview_truncated") is True
        history = self.activity[route]
        # Coalesce adjacent progress samples without erasing completed responses.
        if history and phase in ("generation_progress", "watchdog_wait") and history[-1]["phase"] == phase:
            history[-1] = activity
        else:
            history.append(activity)
        if phase not in ("generation_progress", "watchdog_wait", "catalog_received", "model_selected", "model_health", "model_quality"):
            self.recent.append({"route": route, "phase": phase, "time": stamp,
                                "reason": safe_label(data.get("reason", "")) if data.get("reason") else "",
                                "findings": list(row.get("findings", [])) if phase == "candidate_triaged" else []})

    def poll(self):
        try:
            with self.path.open("rb") as stream:
                stream.seek(0, 2)
                if stream.tell() < self.offset:
                    self.offset = 0
                    self.partial = b""
                    self.discard = False
                    self.rows.clear()
                    self.inventories.clear()
                    self.pages.clear()
                    self.providers.clear()
                    self.recent.clear()
                    self.activity = {route: deque(maxlen=MAX_ACTIVITY) for route in ROUTES}
                stream.seek(self.offset)
                chunk = stream.read(MAX_READ)
        except OSError:
            return
        self.offset += len(chunk)
        if self.discard:
            _, sep, chunk = chunk.partition(b"\n")
            if not sep:
                return
            self.discard = False
        lines = (self.partial + chunk).split(b"\n")
        self.partial = lines.pop()
        if len(self.partial) > MAX_LINE:
            self.partial = b""
            self.discard = True
        for line in lines:
            # Native GGML progress dots can prefix structured events.
            line = line.lstrip(b".")
            if not line.startswith(b"[Model] ") or len(line) > MAX_LINE:
                continue
            try:
                self.ingest(json.loads(line[8:].decode("utf8")))
            except (ValueError, UnicodeError, RecursionError, TypeError):
                continue

    def compact_log(self, high_water=LOG_HIGH_WATER, keep=LOG_KEEP_TAIL):
        """Serialize with writers; preserve unread events and monitor counters."""
        import os
        import shutil
        import tempfile
        from pathlib import Path
        if not 0 < keep < high_water:
            raise ValueError("Invalid log retention")
        tmp = None
        try:
            with self.path.open("rb") as source:
                size = source.seek(0, 2)
                if size <= high_water:
                    return False
                safe = min(self.offset - len(self.partial), size)
                start = size - keep
                if start >= safe:
                    return False
                source.seek(start - 1)
                if source.read(1) != b"\n":
                    skipped = source.readline(min(MAX_LINE, safe - start))
                    if not skipped.endswith(b"\n"):
                        return False
                cut = source.tell()
                if cut > safe:
                    return False
                fd, tmp = tempfile.mkstemp(prefix=self.path.name + ".", suffix=".tmp", dir=self.path.parent)
                with os.fdopen(fd, "wb") as target:
                    shutil.copyfileobj(source, target, length=128 * 1024)
                    target.flush()
                    os.fsync(target.fileno())
            os.replace(tmp, self.path)
            self.offset -= cut
            return True
        except OSError:
            return False
        finally:
            if tmp is not None:
                try:
                    Path(tmp).unlink(missing_ok=True)
                except OSError:
                    pass

    def snapshot(self):
        return {"rows": {route: dict(self.rows.get(route, {})) for route in dict.fromkeys((*ROUTES, *self.rows))},
                "providers": {key: dict(value) for key, value in self.providers.items()},
                "inventory_received": bool(self.inventories),
                "recent": list(self.recent),
                "activity": {route: [dict(event) for event in history] for route, history in self.activity.items()}}


def display_state(row, now, online=True, route="local"):
    """Don't mistake an old answer, catalog, or static review for online inference."""
    if route != "local" and not online:
        return "disabled", "dim"
    phase = row.get("phase", "unknown")
    age = max(0, now - row.get("phase_time", now))
    if phase in ("watchdog_wait", "generation_started", "generation_progress"):
        last = row.get("last_generation")
        if last is not None and 0 <= now - last <= 25:
            return "generating", "ok"
        return ("working", "accent") if phase == "generation_started" and age <= 25 else ("waiting", "warn")
    if phase == "busy":
        return "working", "accent"
    if route == "discovery" and phase in ("catalog_received", "discovery_candidate"):
        return "catalog_ready", "accent"
    if phase in ("loading", "worker_started", "request_started", "review_started", "model_selected", "catalog_received"):
        return ("working", "accent") if age <= 100 else ("waiting", "warn")
    if phase in ERROR_PHASES:
        return "error", "error"
    if phase == "request_cancelled":
        return "cancelled", "dim"
    if phase in ("worker_terminate", "worker_exited", "watchdog_stop"):
        return "stopped", "dim"
    if phase in ("probe_pass", "review_response", "response_received"):
        if phase == "response_received" and (not row.get("chars") or row.get("finish") not in ("stop", "STOP")):
            return "incomplete", "warn"
        return ("responded", "ok") if age <= 120 else ("last_reply", "dim")
    if phase == "loaded":
        return "loaded", "accent"
    return "unknown", "dim"
