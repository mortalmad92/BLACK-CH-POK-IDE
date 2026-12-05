"""Standalone BlackChpok Chain process (no IDE or Tk event loop required).

The local relay is intentionally not a public internet service. Historical
ledgers failing strict validation may only be inspected, never activated.
"""
from __future__ import annotations

import argparse
from contextlib import nullcontext
import socket
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import threading
from .chain_client import HEALTH_PROTOCOL, read_chain_health
import signal

from . import chain_process, ledger_audit, swarm_mesh, chain_control


def review_handler(directory: Path, control=None):
    """Expose only redacted read-only audit results, even for blocked history."""
    def health():
        return {"protocol": HEALTH_PROTOCOL, "mode": "HISTORICAL_REVIEW_ONLY",
                "activation_authorized": False,
                "audit": ledger_audit.audit_file(directory / "chpok_ledger.json")}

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
            self._reply(200, health())

        def do_POST(self):
            if self.path != chain_control.PATH or control is None:
                self._reply(403, {"error": "Historical review is read-only"})
                return
            try:
                if self.headers.get("Content-Type", "") != "application/json":
                    raise ValueError("Invalid content type.")
                size = int(self.headers.get("Content-Length", "0"))
                if not 0 < size <= chain_control.MAX_BODY:
                    raise ValueError("Invalid content length.")
                raw = self.rfile.read(size)
                if len(raw) != size:
                    raise ValueError("Incomplete request.")
                request = chain_control.decode(raw)
                response = control.respond(request, health)
            except (OSError, ValueError, TypeError, KeyError, OverflowError, RecursionError):
                self._reply(403, {"error": "Control request refused"})
                return
            self._reply(200, response)

        def log_message(self, *_):
            pass
    return ReviewHandler


class ReviewHTTPServer(ThreadingHTTPServer):
    """Bounded concurrent local requests and exclusive listener binding."""
    allow_reuse_address = False
    daemon_threads = True

    def __init__(self, *args, **kwargs):
        self._slots = threading.BoundedSemaphore(8)
        super().__init__(*args, **kwargs)

    def server_bind(self):
        if hasattr(socket, "SO_EXCLUSIVEADDRUSE"):
            self.socket.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
        super().server_bind()

    def process_request(self, request, client_address):
        if not self._slots.acquire(blocking=False):
            self.shutdown_request(request)
            return
        try:
            super().process_request(request, client_address)
        except BaseException:
            self._slots.release()
            raise

    def process_request_thread(self, request, client_address):
        try:
            super().process_request_thread(request, client_address)
        finally:
            self._slots.release()


def _review_server(directory: Path, port: int, *, authenticated: bool = False) -> int:
    stop = threading.Event()
    def request_stop(*_):
        stop.set()
    signal.signal(signal.SIGINT, request_stop)
    if hasattr(signal, "SIGTERM"):
        signal.signal(signal.SIGTERM, request_stop)
    with ReviewHTTPServer(("127.0.0.1", port), review_handler(directory)) as server:
        # Bind before publishing the native session credential. A failed bind
        # must not rotate a running server's credential.
        lease = chain_control.native_session(server.server_port) if authenticated else nullcontext(None)
        with lease as key:
            if key is not None:
                server.RequestHandlerClass = review_handler(directory, chain_control.ControlSession(key))
            server.timeout = 0.5
            print(json.dumps({"status": "RUNNING", "mode": "HISTORICAL_REVIEW_ONLY",
                              "url": f"http://127.0.0.1:{server.server_port}/health",
                              "authenticated_control": key is not None,
                              "activation_authorized": False}), flush=True)
            while not stop.is_set():
                server.handle_request()
    return 0


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("audit", "review", "serve", "status", "secure-status"), nargs="?", default="audit")
    parser.add_argument("--port", type=int, default=39930)
    parser.add_argument("--authenticated", action="store_true", help="Enable native-session read-only review API")
    args = parser.parse_args(argv)
    if args.authenticated and args.mode != "review":
        parser.error("--authenticated is only available in review mode.")
    if not 1 <= args.port <= 65535:
        parser.error("Port must be between 1 and 65535.")
    if args.mode == "secure-status":
        report = chain_control.secure_status(args.port)
        print(json.dumps(report, indent=2, sort_keys=True))
        return 0 if report["status"] == "RUNNING" else 2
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
            return _review_server(directory, args.port, authenticated=args.authenticated)
        except (OSError, ValueError, RuntimeError):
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
