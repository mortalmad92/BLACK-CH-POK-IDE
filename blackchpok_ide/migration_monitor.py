"""Bounded, read-only projection of the migration supervisor's real telemetry."""
from __future__ import annotations

from collections import deque
import datetime
import json
import time

from .migration_telemetry import safe_label

ROUTES = ("local", "Gemini", "kilo", "blockrun", "Free AI review", "Gemini review")
PHASES = frozenset({
    "request_started", "model_selected", "catalog_received", "response_received",
    "probe_pass", "probe_unexpected", "probe_failed", "request_failed", "busy",
    "loading", "loaded", "generation_started", "generation_progress",
    "watchdog_wait", "watchdog_stop", "watchdog_timeout", "worker_started",
    "worker_terminate", "worker_exited", "candidate_triaged", "review_response",
    "review_failed",
})
MAX_READ = 128 * 1024
MAX_LINE = 16 * 1024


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
        self.recent = deque(maxlen=12)

    def ingest(self, data):
        if not isinstance(data, dict):
            return
        provider, phase = data.get("provider"), data.get("phase")
        if not isinstance(provider, str) or not isinstance(phase, str) or phase not in PHASES:
            return
        route = provider + " review" if phase.startswith("review_") else provider
        if route not in ROUTES:
            return
        row = self.rows.setdefault(route, {"phase": "unknown", "responses": 0, "failures": 0,
                                          "probe": "unknown", "selected": 0})
        now = time.time()
        try:
            stamp = datetime.datetime.strptime(data["time"], "%Y-%m-%dT%H:%M:%S%z").timestamp()
        except (KeyError, ValueError, TypeError, OverflowError):
            return
        stamp = min(now, stamp)
        row["last_event"] = stamp
        if phase == "candidate_triaged":
            if data.get("selected") is True:
                row["selected"] += 1
            defects = data.get("findings")
            row["findings"] = [x for x in defects if x in ("stub", "unsafe", "platform", "panic", "missing")] if isinstance(defects, list) else []
        else:
            row["phase"] = phase
            row["phase_time"] = stamp
        if phase in ("request_started", "generation_started", "worker_started"):
            for key in ("chars", "seconds", "tokens_per_second", "completion_tokens", "finish", "reason"):
                row.pop(key, None)
        for key in ("model", "reason", "finish", "purpose"):
            if key in data:
                row[key] = safe_label(data[key])
        for key in ("chars", "seconds", "tokens_per_second", "completion_tokens",
                    "context", "gpu_layers", "eligible_models", "elapsed_seconds"):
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
        if phase not in ("generation_progress", "watchdog_wait", "catalog_received", "model_selected"):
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
                    self.recent.clear()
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
            if not line.startswith(b"[Model] ") or len(line) > MAX_LINE:
                continue
            try:
                self.ingest(json.loads(line[8:].decode("utf8")))
            except (ValueError, UnicodeError, RecursionError, TypeError):
                continue

    def snapshot(self):
        return {"rows": {route: dict(self.rows.get(route, {})) for route in ROUTES},
                "recent": list(self.recent)}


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
    if phase in ("loading", "worker_started", "request_started", "model_selected", "catalog_received"):
        return ("working", "accent") if age <= 100 else ("waiting", "warn")
    if phase in ("probe_failed", "request_failed", "review_failed", "watchdog_timeout", "probe_unexpected"):
        return "error", "error"
    if phase in ("worker_terminate", "worker_exited", "watchdog_stop"):
        return "stopped", "dim"
    if phase in ("probe_pass", "review_response", "response_received"):
        if phase == "response_received" and (not row.get("chars") or row.get("finish") not in ("stop", "STOP")):
            return "incomplete", "warn"
        return ("responded", "ok") if age <= 120 else ("last_reply", "dim")
    if phase == "loaded":
        return "loaded", "accent"
    return "unknown", "dim"
