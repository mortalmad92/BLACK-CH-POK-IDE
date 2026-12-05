"""Standalone BlackChpok Chain process (no IDE or Tk event loop required).

The local relay is intentionally not a public internet service. Historical
ledgers failing strict validation may only be inspected, never activated.
"""
from __future__ import annotations

import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import threading
from .chain_client import HEALTH_PROTOCOL, read_chain_health
import signal

from . import chain_process, ledger_audit, swarm_mesh


def review_handler(directory: Path):
    """Expose only redacted read-only audit results, even for blocked history."""
    class ReviewHandler(BaseHTTPRequestHandler):
        def setup(self):
            self.request.settimeout(3)
            super().setup()

        def _reply(self, code, payload):
            raw = json.dumps(payload, sort_keys=True).encode("utf-8")
            self.send_response(code)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)

        def do_GET(self):
            if self.path not in ("/health", "/swarm/status"):
                self._reply(404, {"error": "not found"})
                return
            self._reply(200, {"protocol": HEALTH_PROTOCOL,
                              "mode": "HISTORICAL_REVIEW_ONLY",
                              "activation_authorized": False,
                              "audit": ledger_audit.audit_file(directory / "chpok_ledger.json")})

        def do_POST(self):
            self._reply(403, {"error": "Historical review is read-only"})

        def log_message(self, *_):
            pass
    return ReviewHandler


def _review_server(directory: Path, port: int) -> int:
    stop = threading.Event()
    def request_stop(*_):
        stop.set()
    signal.signal(signal.SIGINT, request_stop)
    if hasattr(signal, "SIGTERM"):
        signal.signal(signal.SIGTERM, request_stop)
    with ThreadingHTTPServer(("127.0.0.1", port), review_handler(directory)) as server:
        server.daemon_threads = True
        server.timeout = 0.5
        print(json.dumps({"status": "RUNNING", "mode": "HISTORICAL_REVIEW_ONLY",
                          "url": f"http://127.0.0.1:{server.server_port}/health",
                          "activation_authorized": False}), flush=True)
        while not stop.is_set():
            server.handle_request()
    return 0


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("audit", "review", "serve", "status"), nargs="?", default="audit")
    parser.add_argument("--port", type=int, default=39930)
    args = parser.parse_args(argv)
    if not 1 <= args.port <= 65535:
        parser.error("Port must be between 1 and 65535.")
    if args.mode == "status":
        report = read_chain_health(args.port)
        print(json.dumps(report, indent=2, sort_keys=True))
        return 0 if report["status"] == "RUNNING" else 2
    directory = swarm_mesh.default_chain_dir()
    if args.mode == "audit":
        report = ledger_audit.audit_file(directory / "chpok_ledger.json")
        print(json.dumps(report, indent=2, sort_keys=True))
        return 0 if report["status"] == "PASS" else 2
    if args.mode == "review":
        try:
            return _review_server(directory, args.port)
        except (OSError, ValueError):
            print(json.dumps({"status": "START_BLOCKED", "code": "REVIEW_BIND_FAILED"}))
            return 2
    engine = None
    try:
        chain_process.claim_chain_directory(directory)
        report = ledger_audit.audit_file(directory / "chpok_ledger.json")
        if report["status"] != "PASS":
            print(json.dumps({"status": "START_BLOCKED", "code": report["code"]}))
            return 2
        chain = swarm_mesh.BlackChpokChain()
        ok, _ = chain.validate_ledger_security(chain.blocks)
        if not ok:
            print(json.dumps({"status": "START_BLOCKED", "code": "LIVE_AUDIT_FAILED"}))
            return 2
        from .swarm_p2p import SwarmP2PEngine
        node = swarm_mesh.GlobalNeuroMeshNode(chain=chain)
        engine = SwarmP2PEngine(node, port=args.port, relay_only=True)
        if not engine.start():
            print(json.dumps({"status": "START_BLOCKED", "code": "BIND_FAILED"}))
            return 2
        stop = threading.Event()
        def request_stop(*_):
            stop.set()
        signal.signal(signal.SIGINT, request_stop)
        if hasattr(signal, "SIGTERM"):
            signal.signal(signal.SIGTERM, request_stop)
        print(json.dumps({"status": "RUNNING", "mode": "LOCAL_RELAY",
                          "url": f"http://127.0.0.1:{engine.port}",
                          "gpu_worker": False, "activation_authorized": False}), flush=True)
        while not stop.wait(0.5):
            if getattr(chain, "_ledger_recovery_required", False):
                print(json.dumps({"status": "STOPPED", "code": "RECOVERY_REQUIRED"}))
                return 2
        return 0
    except KeyboardInterrupt:
        return 0
    except Exception:
        print(json.dumps({"status": "START_BLOCKED", "code": "CHAIN_SESSION_UNAVAILABLE"}))
        return 2
    finally:
        if engine is not None:
            engine.stop()


if __name__ == "__main__":
    raise SystemExit(main())
