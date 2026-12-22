"""Bounded local-only model diagnostics for unattended migration.

Log actual responses, not prompts or reasoning. Credential-like answers are
withheld from this diagnostic channel; original candidate handling is separate.
"""
from __future__ import annotations

import hashlib
import json
import re
import time
import threading
from contextlib import contextmanager
from contextvars import ContextVar

from . import secrets


stream_observer = ContextVar("migration_stream_observer", default=None)


@contextmanager
def observe_stream(emit, provider, *, review=False):
    """Opt in only the current inference request. Never log generated text."""
    import uuid
    def start(model):
        request = uuid.uuid4().hex
        phase = "review_speed" if review else "stream_speed"
        seen = 0
        previous = None
        def sample(text):
            nonlocal previous, seen
            now = time.monotonic()
            if text is None:
                if previous is not None:
                    emit(provider, phase, request=request, ended=True)
                return
            if not text:
                return
            if previous is None:
                previous = now
                return
            seen += len(text)
            elapsed = now - previous
            if elapsed >= 1:
                emit(provider, phase, request=request, model=safe_label(model),
                     cps=round(seen/elapsed, 2), sampled=time.time())
                previous, seen = now, 0
        return sample
    token = stream_observer.set(start)
    try:
        yield
    finally:
        stream_observer.reset(token)

_PRIVATE = re.compile(r"AIza[0-9A-Za-z_-]{30,}|(?:ghp_|github_pat_|sk_live_|sk-proj-)[0-9A-Za-z_-]{12,}|"
                      r"-----BEGIN [A-Z ]*PRIVATE KEY-----|dpapi:v1:[A-Za-z0-9+/=]{16,}")


_inventory_lock = threading.Lock()
_INVENTORY_REFRESH_SECONDS = 30


def publish_inventory(emit, origin, inventory, pool):
    """Publish changes immediately, with periodic full snapshots for recovery.

    Only diagnostic transport is coalesced; discovery/admission is unchanged.
    Each pool and origin has independent snapshot identity.
    """
    import uuid
    checks = getattr(pool, "protected_checks", {})
    failures = getattr(pool, "protected_reasons", {})
    rows = [dict(row) for row in inventory]
    if isinstance(checks, dict) and isinstance(failures, dict):
        for name, check in list(checks.items()):
            if name in failures:
                rows.append({"name": name, "endpoint": check["endpoint"], "access": "pending",
                             "reason": safe_label(failures[name]), "catalog_ok": check["catalog_ok"],
                             "anonymous_quarantine": True})
    pending = getattr(pool, "pending_providers", {})
    pending_reasons = getattr(pool, "admission_reasons", {})
    if isinstance(pending, dict) and isinstance(pending_reasons, dict):
        rows.extend({"name": name, "endpoint": "https://" + row[1] + row[2],
                     "access": "pending", "reason": safe_label(pending_reasons.get(name, ""))}
                    for name, row in pending.items())
    # Surface every explicit discovered endpoint, even before a probe has run.
    # Search-result hosts and repository names are not API addresses.
    from .web_ai import DreamApiPool
    known = {row["endpoint"] for row in rows}
    candidates = getattr(pool, "candidates", ())
    if isinstance(candidates, (tuple, list)):
        for candidate in candidates:
            if not isinstance(candidate, str) or not candidate.startswith("endpoint:"):
                continue
            endpoint = "https://" + candidate[9:]
            if endpoint in known or DreamApiPool._endpoint_candidate(endpoint) != candidate:
                continue
            rows.append({"name": DreamApiPool._protected_key(candidate[9:]),
                         "endpoint": endpoint, "access": "pending"})
            known.add(endpoint)
    proofs = getattr(pool, "admission_proofs", {})
    if isinstance(proofs, dict):
        for row in rows:
            proof = proofs.get(row["name"], {})
            source = proof.get("row")
            if (isinstance(source, (tuple, list)) and len(source) == 4
                    and row["endpoint"] == "https://" + source[1] + source[2]
                    and proof.get("probe") in ("synthetic-review", "CHPOK_OK")):
                row["verified_at"] = proof.get("time", 0)
    # Merge repeated declarations before transport. Catalog count is metadata,
    # not proof that every advertised model can return a completion.
    catalogs = getattr(pool, "model_catalogs", {})
    unique = {}
    ranks = {"translation": 3, "protected": 2, "review": 2, "pending": 1}
    for row in rows:
        models = catalogs.get(row["name"], ()) if isinstance(catalogs, dict) else ()
        if isinstance(models, (tuple, list)) and models:
            row["model_count"] = len(models)
        old = unique.get(row["endpoint"])
        if old is None or ranks[row["access"]] >= ranks[old["access"]]:
            unique[row["endpoint"]] = row
    rows = sorted(unique.values(), key=lambda row: row["endpoint"])
    signature = hashlib.sha256(json.dumps(rows, sort_keys=True, ensure_ascii=True,
                                          separators=(",", ":")).encode("utf8")).hexdigest()
    with _inventory_lock:
        snapshots = getattr(pool, "_migration_inventory_published", None)
        if not isinstance(snapshots, dict):
            snapshots = {}
            pool._migration_inventory_published = snapshots
        now = time.monotonic()
        prior = snapshots.get(origin)
        if prior and prior[0] == signature and now - prior[1] < _INVENTORY_REFRESH_SECONDS:
            return
        batch = uuid.uuid4().hex
        for start in range(0, max(1, len(rows)), 48):
            emit("discovery", "provider_inventory", origin=origin, providers=rows[start:start+48],
                 batch=batch, page=start//48, final=start+48 >= len(rows))
        snapshots[origin] = (signature, now)


_catalog_events = {}
_catalog_lock = threading.Lock()


def event(provider, phase, **fields):
    """Single-line JSON; suppress only identical short-lived catalog repeats."""
    if phase == "catalog_received" and fields.get("purpose") == "translation":
        key = (provider, fields.get("purpose"))
        signature = (fields.get("eligible_models"), tuple(sorted(fields.get("models", ()))))
        now = time.monotonic()
        with _catalog_lock:
            prior = _catalog_events.get(key)
            if prior and prior[0] == signature and now - prior[1] < 15:
                return
            _catalog_events[key] = (signature, now)
    print("[Model] " + json.dumps({"time": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
                                   "provider": provider, "phase": phase, **fields},
                                  ensure_ascii=True, allow_nan=False), flush=True)


def response_fields(body, *, key="", preview=True):
    if not isinstance(body, str):
        return {"chars": 0, "response_type": type(body).__name__}
    result = {"chars": len(body), "sha256": hashlib.sha256(body.encode("utf8", errors="replace")).hexdigest()}
    if not preview or (key and key in body) or secrets.redact(body) != body or _PRIVATE.search(body):
        result["response_preview"] = "[withheld]"
    else:
        result["response_preview"] = body[:1200]
        result["preview_truncated"] = len(body) > 1200
    return result


def usage_fields(usage):
    if not isinstance(usage, dict):
        return {}
    result = {}
    for key in ("prompt_tokens", "completion_tokens", "total_tokens"):
        value = usage.get(key)
        if type(value) is int and 0 <= value <= 10000000:
            result[key] = value
    return result


def safe_label(value):
    return value if isinstance(value, str) and re.fullmatch(r"[A-Za-z0-9_.:/ -]{1,160}", value) and not _PRIVATE.search(value) and secrets.redact(value) == value else "unknown"
