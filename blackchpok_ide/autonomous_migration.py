"""Host-owned continuous Rust staging under the existing autonomous UI."""
from __future__ import annotations

import hashlib
import json
import os
import re
import random
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time


REVIEW_ORDER = ("stub", "unsafe", "platform", "panic", "missing")


def review_order(answer):
    """External ranking can reorder checks, never remove one or supply instructions."""
    if type(answer) is not str or len(answer) > 256:
        raise ValueError("Invalid review priorities")
    answer = answer.strip()
    if answer.startswith("["):
        values = json.loads(answer)
        if type(values) is not list or not all(type(v) is str for v in values):
            raise ValueError("Invalid review priorities")
    else:
        values = re.split(r"[,;\n]+", answer)
    order = tuple(x.strip().lower() for x in values)
    if len(order) != len(REVIEW_ORDER) or set(order) != set(REVIEW_ORDER):
        raise ValueError("Invalid review priorities")
    return order


MIGRATION_MEMORY_SOURCE = "rust-migration-evidence-v1"
MIGRATION_EVIDENCE = re.compile(
    r"Rust migration evidence v1 ([A-Za-z0-9_./-]{1,180}\.py) "
    r"source=([0-9a-f]{64}) rust=([0-9a-f]{64}) "
    r"metadata=(compiled|failed) functional=(passed|failed|not-covered|unknown) "
    r"codes=(-|E[0-9]{4}(?:,E[0-9]{4}){0,7})")


def parse_migration_evidence(value):
    if not isinstance(value, str) or len(value) > 512:
        return None
    match = MIGRATION_EVIDENCE.fullmatch(value)
    if not match or any(p in ("", ".", "..") for p in match[1].split("/")):
        return None
    if match[4] == "failed" and match[5] != "unknown":
        return None
    return match.groups()


def read_migration_exchange(path):
    if path.is_symlink() or path.resolve() != path or not path.is_file():
        return []
    with path.open("rb") as stream:
        raw = stream.read(256*1024 + 1)
    if len(raw) > 256*1024:
        return []
    data = json.loads(raw)
    if not isinstance(data, list):
        return []
    return list(dict.fromkeys(row for row in data[:512] if parse_migration_evidence(row)))


def merge_migration_evidence(previous, current, limit=512):
    """Retain bounded typed history across successful repairs and restarts."""
    rows = {}
    for row in list(previous) + list(current):
        if parse_migration_evidence(row):
            rows.pop(row, None)
            rows[row] = None
    return list(rows)[-limit:]


MIGRATION_LESSON_SOURCE = "rust-migration-lesson-v1"
# Host-authored advice, not instructions supplied by a model or API.
_MIGRATION_LESSONS = {
    "E0308": "Check expected and actual Rust types, return signatures and conversions against the original contract.",
    "E0382": "Check ownership and use-after-move; prefer borrowing when the contract allows it.",
    "E0499": "Check overlapping mutable borrows and narrow their lifetimes.",
    "E0502": "Check overlapping mutable and immutable borrows and shorten the borrow scope.",
    "E0597": "Check lifetime of borrowed values against their owners.",
    "E0599": "Check method availability, receiver type and trait imports.",
    "E0432": "Check imports, module boundaries and actual dependency availability.",
    "E0433": "Check the declared module path and dependency resolution.",
    "E0425": "Check missing symbols and scope against the original source.",
    "E0277": "Check trait bounds and concrete types rather than inventing an implementation.",
    "E0061": "Check function arity and caller signatures.",
}


def migration_lessons(evidence):
    """Extract bounded, transferable lessons from paired typed observations.

    A later successful candidate establishes a useful repair history, not
    causation or full behavioral equivalence. Never expose source paths,
    hashes, code, provider text or permissions as general agent knowledge.
    """
    groups = {}
    for value in evidence:
        row = parse_migration_evidence(value)
        if row:
            groups.setdefault(row[:2], []).append(row)
    learned = set()
    for rows in groups.values():
        passed = set()
        for row in rows:
            if row[3:5] == ("compiled", "passed"):
                passed.add(row[2])
        for row in rows:
            if row[3] != "failed" or not (passed - {row[2]}):
                continue
            learned.update(code for code in row[5].split(",") if code in _MIGRATION_LESSONS)
    return [
        "Rust migration repair experience: " + code + ". " + _MIGRATION_LESSONS[code]
        + " A different candidate for the same source passed metadata and bounded functional checks. "
          "This is a diagnostic hint, not proof of the repair cause or current correctness; retest."
        for code in sorted(learned)
    ]


def recall_migration_evidence(service, *, path=None):
    """Only typed migration observations from the same memory namespace.

    Never expose ordinary chat memory, model instructions, or source bodies.
    """
    if not callable(getattr(service, "search", None)):
        return []
    limit = 128
    query = "Rust migration evidence v1"
    if (isinstance(path, str) and re.fullmatch(r"[A-Za-z0-9_./-]{1,180}\.py", path)
            and all(p not in ("", ".", "..") for p in path.split("/"))):
        query += " " + path
    try:
        result = service.search(query, limit=limit, task="rust-migration")
    except TypeError:
        result = service.search(query, limit=limit)
    hits = result.get("hits", []) if isinstance(result, dict) else result
    if not isinstance(hits, list):
        return []
    rows = []
    for hit in hits[:limit]:
        if not isinstance(hit, dict):
            continue
        row = hit.get("memory", hit)
        if (isinstance(row, dict) and row.get("source") == MIGRATION_MEMORY_SOURCE
                and row.get("kind") == "fact" and parse_migration_evidence(row.get("content"))):
            rows.append(row["content"])
    return list(dict.fromkeys(rows))


def audit_staged_outputs(report, staging):
    """Read actual bounded artifacts, never infer saved code from status flags.

    The caller supplies the host-owned staging root, not a path from model
    output. Do not follow redirected directories or files.
    """
    staging = Path(staging)
    counts = {"verified_drafts": 0, "verified_compiled": 0,
              "verified_functions": 0, "verified_restored": 0,
              "verified_compile_failed": 0, "verified_compile_blocked": 0,
              "verified_isolation_blocked": 0,
              "artifact_missing": 0, "artifact_files": 0, "artifact_bytes": 0,
              "quality_locked": 0, "quality_functional_passed": 0,
              "quality_functional_failed": 0, "quality_not_covered": 0,
              "quality_conflicts": 0, "verified_cargo_checked": 0, "verified_transpiled": 0,
              "verified_cargo_failed": 0, "verified_cargo_blocked": 0,
              "verified_cargo_eligible": 0, "verified_cargo_cancelled": 0}
    def verify(path, expected):
        if (not isinstance(expected, str) or not re.fullmatch(r"[0-9a-f]{64}", expected)
                or not path.is_relative_to(staging)
                or staging.resolve() != staging or path.resolve() != path
                or not path.is_file()):
            return False
        with path.open("rb") as stream:
            raw = stream.read(1024 * 1024 + 1)
        if not raw or len(raw) > 1024 * 1024:
            return False
        canonical = raw.decode("utf8").replace("\r\n", "\n").replace("\r", "\n")
        if not canonical.strip() or hashlib.sha256(canonical.encode("utf8")).hexdigest() != expected:
            return False
        counts["artifact_files"] += 1
        counts["artifact_bytes"] += len(raw)
        return True

    for item in report.get("items", []):
        reviewed = item.get("ai_status") == "review_only"
        if item.get("reason") == "quality-lock-mismatch":
            counts["quality_conflicts"] += 1
        names = item.get("compiled_functions", [])
        if not reviewed and not names:
            continue
        try:
            relative = Path(item["folder"])
            if relative.anchor or ".." in relative.parts:
                raise ValueError("Invalid artifact location")
            folder = staging / relative
            if not relative.parts or folder.resolve() != folder:
                raise ValueError("Redirected artifact location")
        except (KeyError, OSError, RuntimeError, TypeError, ValueError):
            counts["artifact_missing"] += int(reviewed) + len(names)
            continue
        if reviewed:
            receipt = item.get("compile_receipt", {})
            digest = item.get("module_sha256") or receipt.get("sha256")
            try:
                valid = verify(folder / "module.rs.txt", digest)
            except (OSError, UnicodeError, RuntimeError, ValueError):
                valid = False
            if valid:
                counts["verified_drafts"] += 1
                if (item.get("producer") in ("native-ast", "py2many", "depyler")
                        and receipt.get("sha256") == digest and receipt.get("state") == "compiled"):
                    counts["verified_transpiled"] += 1
                if (receipt.get("sha256") == digest and receipt.get("state") == "failed"
                        and any(code in ("E0432", "E0433", "E0463", "E0583")
                                for code in receipt.get("codes", []))):
                    counts["verified_cargo_eligible"] += 1
                cargo = item.get("cargo_receipt", {})
                if (isinstance(cargo, dict) and cargo.get("state") in ("compiled", "failed", "blocked", "cancelled")
                        and cargo.get("target") == "linux-cargo-container"
                        and (cargo.get("compiler") == "1.85.1" or cargo.get("state") in ("blocked", "cancelled"))
                        and cargo.get("sha256") == digest
                        and re.fullmatch(r"[a-f0-9]{64}", str(cargo.get("profile", "")))
                        and re.fullmatch(r"sha256:[a-f0-9]{64}", str(cargo.get("image", "")))):
                    try:
                        cargo_path = folder / "cargo-receipt.json"
                        if cargo_path.resolve() == cargo_path and cargo_path.is_file():
                            with cargo_path.open("rb") as stream:
                                persisted = json.loads(stream.read(16385))
                            if persisted == cargo:
                                key = {"compiled": "verified_cargo_checked", "failed": "verified_cargo_failed",
                                       "blocked": "verified_cargo_blocked", "cancelled": "verified_cargo_cancelled"}[cargo["state"]]
                                counts[key] += 1
                    except (OSError, ValueError, TypeError, RecursionError):
                        pass
                if item.get("quality_locked"):
                    try:
                        lock_path = folder / "quality-lock.json"
                        if lock_path.resolve() != lock_path or not lock_path.is_file():
                            raise ValueError("Invalid quality record")
                        with lock_path.open("rb") as stream:
                            record = json.loads(stream.read(16385))
                        golden = folder / "golden.rs.txt"
                        metadata = record.get("metadata", {})
                        functional = record.get("functional", {})
                        if (record.get("version") != 1 or record.get("rust_sha256") != digest
                                or metadata.get("sha256") != digest or metadata.get("state") != "compiled"
                                or metadata.get("compiler") != "1.85.1" or metadata.get("target") != "linux-container"
                                or functional.get("state") not in ("passed", "not-covered")
                                or golden.resolve() != golden or not golden.is_file()
                                or golden.stat().st_size > 1024*1024
                                or hashlib.sha256(golden.read_bytes()).hexdigest() != digest):
                            raise ValueError("Quality record mismatch")
                        counts["quality_locked"] += 1
                        state = record.get("functional", {}).get("state")
                        if state == "passed":
                            counts["quality_functional_passed"] += 1
                        elif state == "not-covered":
                            counts["quality_not_covered"] += 1
                    except (OSError, ValueError, TypeError, AttributeError, RuntimeError):
                        counts["quality_conflicts"] += 1
                elif item.get("functional_receipt", {}).get("state") == "failed":
                    counts["quality_functional_failed"] += 1
                counts["verified_restored"] += int(item.get("restored") is True)
                if receipt.get("sha256") == digest:
                    if receipt.get("state") == "compiled":
                        counts["verified_compiled"] += 1
                    elif receipt.get("state") == "failed":
                        counts["verified_compile_failed"] += 1
                    elif receipt.get("state") == "blocked":
                        counts["verified_compile_blocked"] += 1
                        counts["verified_isolation_blocked"] += int(
                            receipt.get("reason") == "isolation-unavailable")
            else:
                counts["artifact_missing"] += 1
        for name in names:
            try:
                valid = (isinstance(name, str) and name.isidentifier()
                         and verify(folder / ("candidate-" + name + ".rs"),
                                    item.get("compiled_function_hashes", {}).get(name)))
            except (OSError, UnicodeError, RuntimeError, ValueError):
                valid = False
            if valid:
                counts["verified_functions"] += 1
            else:
                counts["artifact_missing"] += 1
    return dict(counts, staging_path=str(staging), artifact_checked_at=int(time.time()))


def queue_progress(report, *, audit=None):
    items = report["items"]
    total = report.get("discovered", 0)
    compiled = drafts = failed = 0
    current = ""
    current_priority = 0
    for item in items:
        status = item.get("ai_status")
        if item.get("compiler_repair_result") == "running":
            current_priority = 3
            current = item["path"] + " · compiler repair"
            if item.get("repair_part"):
                current += f" · {item['repair_part']}/{item.get('parts', 1)}"
            if item.get("repair_attempt"):
                current += f" · ↻ {item['repair_attempt']}"
        if item["status"] == "compiled_candidate":
            compiled += 1
        elif status == "review_only":
            drafts += 1
        elif status == "failed":
            failed += 1
        elif status in ("running", "retrying"):
            priority = 2 if status == "running" else 1
            if priority <= current_priority:
                continue
            current_priority = priority
            current = item["function"]
            if report.get("unit") == "file":
                current = item["path"]
                part, parts = item.get("part", 0), item.get("parts", 0)
                if priority == 2 and 1 <= part <= parts:
                    current += f"  ·  {part}/{parts}"
                    if item.get("findings"):
                        current += f"  ·  ↻ {item.get('attempt', 1)} · " + ", ".join(item["findings"])
    done = compiled + drafts + failed
    if not 0 <= done <= len(items) <= total:
        raise ValueError("inconsistent queue counts")
    if report.get("unit") == "file":
        compiled = sum(len(x.get("compiled_functions", [])) for x in items)
    result = dict(total=total, done=done, compiled=compiled, drafts=drafts,
                  failed=failed, current=current, percent=100 * done // total if total else 0)
    if report.get("unit") == "file":
        result["integrated_modules"] = len(set(report.get("integrated_files", [])))
        for key in ("work_started_monotonic", "work_completed", "work_total_seconds", "work_last_seconds"):
            value = report.get(key)
            if type(value) in (int, float) and 0 <= value < 10**12:
                result[key] = value
        if type(report.get("cargo_profile_available")) is bool:
            result["cargo_profile_available"] = report["cargo_profile_available"]
        result.update(context_rag_hits=sum(x.get("context_rag_hits", 0) for x in items),
                      context_memory_hits=sum(x.get("context_memory_hits", 0) for x in items),
                      context_dependency_hits=sum(x.get("context_dependency_hits", 0) for x in items),
                      context_web_hits=sum(x.get("context_web_hits", 0) for x in items))
        for key in ("machine_repairs", "partial_repairs"):
            result[key] = sum(x[key] for x in items if type(x.get(key)) is int and x[key] >= 0)
        result["stalled_repairs"] = sum(type(x.get("repair_stalls")) is int and x["repair_stalls"] > 0
                                        for x in items)
        checks = [x.get("compile_receipt", {}).get("state") for x in items]
        if "sweep_round" in report:
            sweep = report["sweep_round"]
            seen = sum(x.get("sweep_seen") == sweep for x in items)
            # Legacy first-pass progress remains readable; subsequent rounds
            # count only visits in the current sweep.
            if sweep > 1:
                result.update(done=seen, percent=100 * seen // total if total else 0)
            result.update(sweep_round=sweep, metadata_remaining=total-checks.count("compiled"))
        result.update(ai_compiled=checks.count("compiled"), ai_compile_failed=checks.count("failed"),
                      ai_compile_blocked=checks.count("blocked"),
                      ai_restored=sum(x.get("restored") is True and x.get("ai_status") == "review_only" for x in items),
                      point_repairs=sum(v for x in items for v in x.get("point_repairs_by_part", {}).values()
                                        if type(v) is int and v >= 0),
                      isolation_blocked=sum(x.get("compile_receipt", {}).get("reason") == "isolation-unavailable" for x in items))
    if audit is not None and report.get("unit") == "file":
        result.update(audit)
        result.update(drafts=audit["verified_drafts"],
                      compiled=audit["verified_functions"],
                      ai_compiled=audit["verified_compiled"],
                      ai_compile_failed=audit["verified_compile_failed"],
                      ai_compile_blocked=audit["verified_compile_blocked"],
                      isolation_blocked=audit["verified_isolation_blocked"],
                      ai_restored=audit["verified_restored"])
        if "metadata_remaining" in result:
            result["metadata_remaining"] = total - audit["verified_compiled"]
    return result


def prevent_sleep(enabled: bool) -> bool:
    """Windows execution-state request for the calling UI thread; no settings changes."""
    if sys.platform != "win32":
        return False
    import ctypes
    request = ctypes.windll.kernel32.SetThreadExecutionState
    request.argtypes = [ctypes.c_uint32]
    request.restype = ctypes.c_uint32
    return bool(request(0x80000001 if enabled else 0x80000000))


class MigrationSession:
    """One supervisor, one model owner, cooperative stop, no automatic source edits."""
    def __init__(self, checkout: Path, model: str, runtime, *, memory=None, online=None, cloud=None):
        self.checkout = checkout
        self.model = model
        self.runtime = runtime
        base = Path(os.environ.get("LOCALAPPDATA", str(Path.home()))) / "BlackChpokMigration"
        base.mkdir(parents=True, exist_ok=True)
        self.folder = Path(tempfile.mkdtemp(prefix="control-", dir=base))
        self.stop_file = self.folder / "stop"
        self.heartbeat_file = self.folder / "heartbeat"
        self.mesh_file = self.folder / "mesh.enabled"
        self.log_path = self.folder / "supervisor.log"
        self._log_lock = threading.Lock()
        self._stop = threading.Event()
        self.status = "preparing"
        self.progress = None
        self.started_monotonic = None
        from .migration_monitor import MigrationMonitor
        self.monitor = MigrationMonitor(self.log_path)
        self.model_activity = self.monitor.snapshot()
        self.memory = memory
        self.memory_records = 0
        self.memory_recalled = 0
        self.online = online
        self.cloud = cloud
        self.reviewer = "local"
        self.thread = threading.Thread(target=self._run, name="rust-migration-supervisor", daemon=True)

    @property
    def active(self):
        return self.thread.is_alive()

    def start(self):
        self.started_monotonic = time.monotonic()
        self.thread.start()
        if self.memory is not None:
            threading.Thread(target=self._migration_memory_loop, name="migration-memory", daemon=True).start()
        if self.online is not None:
            threading.Thread(target=self._review, name="migration-review", daemon=True).start()

    def display_progress(self, *, now=None):
        """Session clock is independent of worker checkpoints and reviewer changes."""
        data = dict(self.progress or {"total": 0, "done": 0})
        now = time.monotonic() if now is None else now
        if self.started_monotonic is not None:
            data["session_seconds"] = max(0, int(now - self.started_monotonic))
        active_since = data.get("work_started_monotonic")
        if (type(active_since) in (int, float) and self.started_monotonic is not None
                and self.started_monotonic <= active_since <= now
                and self.status == "running"):
            data["work_seconds"] = int(now - active_since)
        return data

    def _migration_memory_loop(self):
        """The IDE remains the sole owner of its existing memory service."""
        from .memory_bridge import MemoryBridge
        from tools.rust_migration_nightly import atomic_json
        bridge = MemoryBridge(self.memory)
        seen = set()
        learned = set()
        next_recall = 0.0
        last_path = None
        recalled = []
        while self.active and not self._stop.is_set():
            try:
                if bridge.ready():
                    evidence = read_migration_exchange(self.folder / "migration-evidence.json")
                    for row in evidence:
                        if row in seen or self._stop.is_set():
                            continue
                        path, *_ = parse_migration_evidence(row)
                        if bridge.remember_fact(row, kind="fact", source=MIGRATION_MEMORY_SOURCE,
                                                task="rust-migration", files=[path], confidence=1.0):
                            seen.add(row)
                            self.memory_records += 1
                        if len(seen) > 4096:
                            seen.clear()
                    progress = self.progress or {}
                    current = progress.get("current", "")
                    match = re.match(r"^([A-Za-z0-9_./-]{1,180}\.py)(?:\s|$)", current) if isinstance(current, str) else None
                    active_path = match[1] if match else None
                    if (time.monotonic() >= next_recall or active_path != last_path) and not self._stop.is_set():
                        next_recall = time.monotonic() + 30
                        last_path = active_path
                        general = recall_migration_evidence(self.memory)
                        targeted = recall_migration_evidence(self.memory, path=active_path) if active_path else []
                        recalled = merge_migration_evidence(recalled, general + targeted)
                        atomic_json(self.folder / "migration-memory.json", recalled)
                        self.memory_recalled = len(recalled)
                        # Share only fixed, transferable diagnostic facts with
                        # normal agent memory retrieval, never model instructions.
                        for lesson in migration_lessons(merge_migration_evidence(recalled, evidence)):
                            if self._stop.is_set():
                                break
                            if lesson not in learned and bridge.remember_fact(
                                    lesson, kind="fact", source=MIGRATION_LESSON_SOURCE,
                                    task="rust-diagnostics", confidence=0.8):
                                learned.add(lesson)
            except Exception:
                # Neither memory latency nor storage errors own the worker lease.
                next_recall = time.monotonic() + 30
            if self._stop.wait(5):
                break

    def _write_review_event(self, provider, phase, **fields):
        import time
        try:
            line = "[Model] " + json.dumps({"time": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
                     "provider": provider, "phase": phase, **fields}, ensure_ascii=True) + "\n"
            self._append_log(line.encode("utf8"))
        except OSError:
            pass

    def _append_log(self, data):
        with self._log_lock:
            with self.log_path.open("ab", buffering=0) as log:
                log.write(data)

    def _drain_worker_log(self, stream):
        """Drain stdout independently; rotating log has only host-owned writers."""
        with stream:
            while True:
                try:
                    data = stream.readline(64 * 1024)
                except OSError:
                    return
                if not data:
                    return
                try:
                    self._append_log(data)
                except OSError:
                    pass

    def _review_event(self, provider, answer, info):
        from .migration_telemetry import response_fields, safe_label
        self._write_review_event(provider, "review_response", model=safe_label(info.get("model")),
                                 **response_fields(answer))

    def _review_failure(self, provider, exc):
        from .migration_mesh import diagnostic_reason
        self._write_review_event(provider, "review_failed", reason=diagnostic_reason(exc))

    @staticmethod
    def _review_routes(health, previous, now, routes=("Free AI", "Gemini")):
        """Least-attempted eligible route first; never starve a healthy peer."""
        return sorted((route for route in dict.fromkeys(routes)
                       if now >= health.get(route, {}).get("retry", 0)),
                      key=lambda route: (health.get(route, {}).get("attempts", 0),
                                         route == previous, route))

    @staticmethod
    def _parallel_reviews(routes, run, cancelled):
        """Every eligible route gets its own independent review slot."""
        from concurrent.futures import ThreadPoolExecutor, as_completed
        if not routes or cancelled():
            return
        with ThreadPoolExecutor(thread_name_prefix="migration-review") as executor:
            futures = {executor.submit(run, route): route for route in routes}
            for future in as_completed(futures):
                route = futures[future]
                if cancelled():
                    for pending in futures:
                        pending.cancel()
                    return
                try:
                    yield route, future.result(), None
                except Exception as exc:
                    yield route, None, exc

    def _review(self):
        def cancelled():
            if self._stop.is_set() or not self.active:
                return True
            try:
                return not self.online()
            except Exception:
                return True  # Cloud gate fails closed; local work is independent.

        # A separate pool cannot be starved by the Dream memory lock.
        from .web_ai import DreamApiPool, gemini_migration_review
        from .migration_telemetry import safe_label
        pool = DreamApiPool(discovery_store=self.folder.parent / "discovery.sqlite3", migration_reviews=True)

        discovery_signature = None

        def publish_search_status():
            nonlocal discovery_signature
            fields = dict(purpose="supervisor-search", scans=pool.discovery_scans,
                          candidates=len(pool.candidates), search_queries=pool.discovery_queries,
                          search_successes=pool.discovery_successes,
                          eligible_models=len(pool.review_providers),
                          endpoint_candidates=sum(v.startswith("endpoint:") for v in pool.candidates),
                          verified_admissions=len(pool.admission_proofs),
                          protected_admitted=len(pool.protected_providers),
                          protected_backoff=sum(pool.clock() < due for due in pool.protected_retry.values()))
            signature = tuple(fields.items())
            if signature != discovery_signature:
                self._write_review_event("discovery", "catalog_received", **fields)
                discovery_signature = signature

        def publish_discovery():
            from .migration_mesh import publish_public_peer_routes
            from .migration_telemetry import publish_inventory
            try:
                publish_public_peer_routes(self.folder / "public-peer-routes.json", pool)
            except OSError:
                pass
            inventory = [{"name": key, "endpoint": "https://" + row[1] + row[2],
                          "access": "protected" if key in pool.protected_providers else "review"}
                         for key, row in pool.review_providers.items()]
            publish_inventory(self._write_review_event, "review", inventory, pool)
            publish_search_status()
            self._write_review_event("discovery", "directory_catalog",
                directory_sources=sum(row["status"] == "ok" for row in pool.directory_results.values()),
                directory_endpoints=sum(row["endpoints"] for row in pool.directory_results.values()),
                review_endpoints=sum(v.startswith("endpoint:") for v in pool.candidates),
                review_admissions=len(pool.admission_proofs))

        pool.on_discovery = publish_discovery
        gemini_attempts = {}

        def gemini_order(models):
            return sorted(models, key=lambda model: (gemini_attempts.get(model, 0), model))

        def gemini_started(model):
            gemini_attempts[model] = gemini_attempts.get(model, 0) + 1
        target = self.folder / "review.json"
        health = {}
        previous = None
        last_progress = None
        last_review = 0.0
        while self.active and not self._stop.is_set():
            selected = None
            if not cancelled():
                # Review independently of the worker. A failed reviewer never
                # owns the local execution slot or stops local validation.
                try:
                    pool.maintain(should_stop=cancelled)
                except Exception as exc:
                    if not cancelled():
                        self._review_failure("Free AI", exc)
                # The supervisor owns anonymous admission; the worker alone
                # dispatches public-source generation to these verified routes.
                from .migration_mesh import publish_public_peer_routes, read_public_peer_routes
                handoff = self.folder / "public-peer-routes.json"
                try:
                    publish_public_peer_routes(handoff, pool)
                except OSError:
                    pass
                public_routes = read_public_peer_routes(handoff)
                inventory = [{"name": key, "endpoint": "https://" + row[1] + row[2],
                              "access": "protected" if key in pool.protected_providers else "review"}
                             for key, row in pool.review_providers.items()]
                from .cloud_agents import gemini_free_confirmed
                try:
                    gemini_ready = self.cloud is not None and gemini_free_confirmed(self.cloud())
                except Exception:
                    gemini_ready = False
                if gemini_ready:
                    inventory.append({"name": "Gemini", "endpoint": "https://generativelanguage.googleapis.com/v1beta",
                                      "access": "review"})
                from .migration_telemetry import publish_inventory
                publish_inventory(self._write_review_event, "review", inventory, pool)
                publish_search_status()
                self._write_review_event("discovery", "directory_catalog",
                    directory_sources=sum(row["status"] == "ok" for row in pool.directory_results.values()),
                    directory_endpoints=sum(row["endpoints"] for row in pool.directory_results.values()),
                    review_endpoints=sum(v.startswith("endpoint:") for v in pool.candidates),
                    review_admissions=len(pool.admission_proofs))
                from .migration_mesh import api_allowed, api_endpoint
                def allowed(route):
                    return api_allowed(self.folder.parent, api_endpoint(route, pool.review_providers))
                routes = self._review_routes(health, previous, time.monotonic(),
                    tuple(route for route in (*pool.review_providers, *(("Gemini",) if gemini_ready else ()))
                          if allowed(route) and route not in public_routes))
                def run_review(route):
                    from .migration_telemetry import observe_stream
                    with observe_stream(self._write_review_event, route, review=True):
                        return request_review(route)

                def request_review(route):
                    def route_cancelled():
                        return cancelled() or not allowed(route)
                    if route_cancelled():
                        raise RuntimeError("Review cancelled")
                    if route == "Gemini":
                        answer, info = gemini_migration_review(
                            self.cloud(), should_stop=route_cancelled,
                            model_order=gemini_order, on_model=gemini_started)
                    else:
                        answer, info = pool.consult("rust", "rust_review",
                                                    provider=route, should_stop=route_cancelled)
                    if route_cancelled():
                        raise RuntimeError("Review cancelled")
                    return review_order(answer), answer, info

                # Each healthy provider participates. Publish the first valid
                # result immediately; do not wait for slow or failed peers.
                for route in routes:
                    state = health.setdefault(route, {})
                    state["attempts"] = state.get("attempts", 0) + 1
                    self._write_review_event(route, "review_started")
                successes = {}
                def publish(result):
                    order, info, provider = result
                    try:
                        tmp = target.with_suffix(".tmp")
                        tmp.write_text(json.dumps({"order": order, "model": info["model"],
                                                   "endpoint": info["endpoint"],
                                                   "provider": "Gemini" if provider == "Gemini" else "Free AI",
                                                   "review_route": safe_label(provider),
                                                   "review_contributors": sorted(successes),
                                                   "expires_at": time.time() + 1200}), encoding="utf8")
                        tmp.replace(target)
                        self.reviewer = safe_label(provider) + " · " + safe_label(info["model"])
                        return True
                    except (OSError, KeyError, ValueError):
                        return False

                for route, result, exc in self._parallel_reviews(routes, run_review, cancelled):
                    state = health[route]
                    display_route = route
                    if not allowed(route):
                        continue
                    if exc is None:
                        order, answer, info = result
                        shown = dict(info)
                        if display_route != route:
                            shown["model"] = route + "/" + str(info.get("model", ""))
                        self._review_event(display_route, answer, shown)
                        state.update(streak=0, retry=0, successes=state.get("successes", 0)+1)
                        successes[route] = (order, info)
                        if selected is None:
                            selected = (order, info, route)
                            if not publish(selected):
                                selected = None
                    elif not cancelled():
                        self._review_failure(display_route, exc)
                        state["failures"] = state.get("failures", 0) + 1
                        state["streak"] = state.get("streak", 0) + 1
                        state["retry"] = time.monotonic() + max(
                            min(1800, 60 * 2 ** min(5, state["streak"]-1)),
                            getattr(exc, "retry_after", 0))
                pool._sync_candidates()
                successes = {route: result for route, result in successes.items() if allowed(route)}
                if successes and not cancelled():
                    # All valid reviews contribute to ordering; none can
                    # remove a check. Rotate attribution independently of latency.
                    provider = next(route for route in routes if route in successes)
                    scores = {check: sum(order.index(check) for order, _ in successes.values())
                              for check in REVIEW_ORDER}
                    order = tuple(sorted(REVIEW_ORDER, key=lambda check: (scores[check], REVIEW_ORDER.index(check))))
                    selected = (order, successes[provider][1], provider)
                    previous = provider
                    if not publish(selected):
                        selected = None
                elif selected is not None and not allowed(selected[2]):
                    selected = None
            if selected is None or cancelled():
                self.reviewer = "local"
                try:
                    target.unlink(missing_ok=True)
                except OSError:
                    pass
            # Refresh after meaningful progress, or periodically even if the
            # active file is struggling. No extra inference while offline.
            if selected is not None:
                last_review = time.monotonic()
                progress = self.progress or {}
                last_progress = (progress.get("done"), progress.get("ai_compiled"),
                                 progress.get("ai_compile_failed"), progress.get("failed"))
                while not self._stop.wait(15) and self.active:
                    if cancelled() or not allowed(selected[2]):
                        target.unlink(missing_ok=True)
                        break
                    elapsed = time.monotonic() - last_review
                    progress = self.progress or {}
                    current = (progress.get("done"), progress.get("ai_compiled"),
                               progress.get("ai_compile_failed"), progress.get("failed"))
                    if elapsed >= 300 or (elapsed >= 60 and current != last_progress):
                        break
            elif self._stop.wait(60):
                break

    def _refresh_mesh_gate(self):
        try:
            if self.online is not None and self.online() and not self._stop.is_set():
                self.mesh_file.touch(exist_ok=True)
            else:
                self.mesh_file.unlink(missing_ok=True)
        except Exception:
            # A broken settings callback must not leave an old online grant.
            try:
                self.mesh_file.unlink(missing_ok=True)
            except OSError:
                pass

    def request_stop(self):
        self._stop.set()
        self._refresh_mesh_gate()
        try:
            self.stop_file.touch(exist_ok=True)
        except OSError:
            # Stopping heartbeat still makes the worker terminate cooperatively.
            self.status = "stop requested; waiting for heartbeat expiry"

    def _poll_telemetry(self):
        """Observability failures must not interrupt worker ownership."""
        try:
            with self._log_lock:
                self.monitor.poll()
                self.monitor.compact_log()
                self.model_activity = self.monitor.snapshot()
        except Exception as exc:
            self.status = "running; telemetry temporarily unavailable (" + type(exc).__name__ + ")"
        try:
            with self.heartbeat_file.with_suffix(".progress.json").open(encoding="utf8") as stream:
                data = json.loads(stream.read(4096))
            if (type(data) is dict and type(data.get("total")) is int
                    and type(data.get("done")) is int
                    and 0 <= data["done"] <= data["total"]
                    and all(type(data.get(k)) is int and data[k] >= 0
                            for k in ("compiled", "drafts", "failed"))):
                data.update(memory_records=self.memory_records, memory_recalled=self.memory_recalled)
                self.progress = data
        except Exception:
            # Keep the last good progress snapshot during atomic replacement.
            pass

    def _wait_worker(self, child):
        """Retain the model lease and child handle until actual process exit."""
        while True:
            try:
                return child.wait(timeout=1)
            except subprocess.TimeoutExpired:
                pass
            except OSError:
                # An uncertain wait is not evidence of exit. No replacement
                # worker may start while this process is still unconfirmed.
                self.status = "worker exit unconfirmed; retaining model reservation"
                time.sleep(1)
            if not self._stop.is_set():
                try:
                    self.heartbeat_file.touch(exist_ok=True)
                    self._refresh_mesh_gate()
                except Exception:
                    self.status = "heartbeat unavailable; waiting for worker exit"
            self._poll_telemetry()

    def _run(self):
        reserved = False
        try:
            while not self._stop.is_set():
                try:
                    if not reserved:
                        self.runtime.reserve_external_model()
                        reserved = True
                    if self._stop.is_set():
                        break
                    command = [sys.executable, "-u", "-X", "utf8", "-m",
                               "tools.rust_migration_nightly", "--continuous",
                               "--model", self.model, "--stop-file", str(self.stop_file),
                               "--heartbeat-file", str(self.heartbeat_file), "--cloud-mesh"]
                    from .point_edit import local_development_digest
                    trusted_digest = local_development_digest()
                    if trusted_digest:
                        command.extend(["--rust-point-edit", trusted_digest])
                    self.heartbeat_file.touch(exist_ok=True)
                    self._refresh_mesh_gate()
                    self.status = "running"
                    child = subprocess.Popen(command, cwd=self.checkout, stdin=subprocess.DEVNULL,
                                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                             creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
                    drain = threading.Thread(target=self._drain_worker_log, args=(child.stdout,),
                                             name="migration-log-drain", daemon=True)
                    try:
                        drain.start()
                    except RuntimeError:
                        child.stdout.close()
                        self.request_stop()
                        self._wait_worker(child)
                        raise
                    code = self._wait_worker(child)
                    drain.join(timeout=2)
                    self._poll_telemetry()
                    if not self._stop.is_set():
                        self.status = f"worker exited ({code}); retrying in 30s"
                except Exception as exc:
                    self.status = f"{type(exc).__name__}: {str(exc)[:200]}; retrying in 30s"
                if self._stop.wait(30):
                    break
        finally:
            if reserved:
                self.runtime.release_external_model()
            self.status = "stopped"
