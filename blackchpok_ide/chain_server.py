# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: CHAIN-01 drain review workers before releasing native control credential; audit does not create profile.
"""Standalone BlackChpok Chain process (no IDE or Tk event loop required).

The local relay is intentionally not a public internet service. Historical
ledgers failing strict validation may only be inspected, never activated.
"""
from __future__ import annotations

import argparse
from contextlib import nullcontext
from http.server import BaseHTTPRequestHandler
import json
from pathlib import Path
import threading
import queue
from .chain_client import HEALTH_PROTOCOL, read_chain_health
import signal
from contextlib import contextmanager

from . import chain_process, ledger_audit, swarm_mesh, chain_control
from .chain_http import (LocalChainHTTPServer as ReviewHTTPServer, control_response,
                         discard_refused_body, install_bounded_input)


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
            install_bounded_input(self)

        def _reply(self, code, payload):
            raw = json.dumps(payload, sort_keys=True).encode("utf-8")
            self.send_response(code)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(raw)))
            self.send_header("Connection", "close")
            self.close_connection = True
            self.end_headers()
            self.wfile.write(raw)
            self.wfile.flush()

        def do_GET(self):
            if isinstance(self.server, ReviewHTTPServer) and not self.server.admit(self.request):
                return
            if self.path not in ("/health", "/swarm/status"):
                self._reply(404, {"error": "not found"})
                return
            self._reply(200, health())

        def do_POST(self):
            if self.path != chain_control.PATH or control is None:
                try:
                    discard_refused_body(self)
                except (OSError, ValueError):
                    return
                self._reply(403, {"error": "Historical review is read-only"})
                return
            try:
                response = control_response(self, control, health)
            except TimeoutError:
                return
            except (OSError, ValueError, TypeError, KeyError, OverflowError, RecursionError):
                self._reply(403, {"error": "Control request refused"})
                return
            self._reply(200, response)

        def log_message(self, *_):
            pass
    return ReviewHandler


@contextmanager
def _stop_signals(stop):
    """Restore caller's signal handlers after standalone service shutdown."""
    previous = []
    def request_stop(*_):
        stop.set()
    try:
        for name in ("SIGINT","SIGTERM"):
            sig = getattr(signal,name,None)
            if sig is not None:
                previous.append((sig,signal.signal(sig,request_stop)))
        yield
    finally:
        for sig,handler in reversed(previous):
            signal.signal(sig,handler)


def _review_server(directory: Path, port: int, *, authenticated: bool = False,parent_stop=None) -> int:
    stop = parent_stop if parent_stop is not None else threading.Event()
    with _stop_signals(stop), ReviewHTTPServer(("127.0.0.1", port), review_handler(directory)) as server:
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
            try:
                while not stop.is_set():
                    server.handle_request()
            finally:
                # Drain all admitted workers before native_session exits.
                server.server_close()
    return 0


def _serve_account_windows(engine, node, stop, requests, *, load_account_ui=None):
    """Tk stays in the single chain-owning process, never in an HTTP worker.

    Only an IDE-owned authenticated service receives these display requests.
    Acknowledgements mean queued, not signed in. No ledger writer or key copy
    is constructed in the IDE process, and no credentials cross HTTP.
    """
    root = None
    try:
        while not stop.wait(0.05 if root is not None else 0.5):
            if not engine.is_running():
                return "LISTENER_UNAVAILABLE"
            if getattr(node.chain, "_ledger_recovery_required", False):
                return "RECOVERY_REQUIRED"
            if root is not None:
                try:
                    root.update()
                except Exception:
                    if stop.is_set():
                        break
                    # A failed optional desktop window must not stop the ledger.
                    try:
                        root.destroy()
                    except Exception:
                        pass
                    root = None
                    print(json.dumps({"status": "ACCOUNT_UI_UNAVAILABLE", "code": "LOCAL_WINDOW_FAILED"}), flush=True)
            try:
                view = requests.get_nowait()
            except queue.Empty:
                continue
            try:
                if load_account_ui is None:
                    print(json.dumps({"status": "ACCOUNT_UI_UNAVAILABLE", "code": "LOCAL_WINDOW_UNAVAILABLE"}), flush=True)
                    continue
                tk, wallet_dialog = load_account_ui()
                if root is None:
                    root = tk.Tk()
                    root.withdraw()
                    def stop_ui():
                        if stop.is_set():
                            root.destroy()
                        else:
                            root.after(100, stop_ui)
                    root.after(100, stop_ui)
                attr = "_wallet_cabinet_win" if view == "wallet" else "_global_chain_chat_win"
                existing = getattr(root, attr, None)
                if existing is not None and existing.winfo_exists():
                    if existing.state() != "withdrawn":
                        existing.lift()
                    continue
                cls = wallet_dialog.WalletCabinetDialog if view == "wallet" else wallet_dialog.GlobalOnChainChatDialog
                cls(root, node, read_only=True)
            except Exception:
                # Never leak a wallet path, credentials or exception payload.
                print(json.dumps({"status": "ACCOUNT_UI_UNAVAILABLE", "code": "LOCAL_WINDOW_FAILED"}), flush=True)
    finally:
        if root is not None:
            try:
                root.destroy()
            except Exception:
                pass
    return None


def main(argv=None,*,parent_stop=None,load_account_ui=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("audit", "review", "serve", "status", "secure-status"), nargs="?", default="audit")
    parser.add_argument("--port", type=int, default=39930)
    parser.add_argument("--authenticated", action="store_true", help="Enable native-session read-only control API")
    args = parser.parse_args(argv)
    if args.authenticated and args.mode not in ("review", "serve"):
        parser.error("--authenticated requires review or serve mode.")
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
    directory = swarm_mesh.default_chain_dir(create=False)
    if args.mode == "audit":
        report = ledger_audit.audit_file(directory / "chpok_ledger.json")
        print(json.dumps(report, indent=2, sort_keys=True))
        return 0 if report["status"] == "PASS" else 2
    if args.mode == "review":
        try:
            return _review_server(directory, args.port, authenticated=args.authenticated,parent_stop=parent_stop)
        except chain_control.device.DeviceStoreUnavailable:
            # Read-only audit remains available without native credentials;
            # do not fall back to unauthenticated wallet access.
            print(json.dumps({"status": "START_BLOCKED", "code": "NATIVE_CREDENTIAL_STORE_UNAVAILABLE"}), flush=True)
            if args.authenticated:
                try:
                    return _review_server(directory, args.port, authenticated=False, parent_stop=parent_stop)
                except (OSError, ValueError, RuntimeError):
                    pass
            return 2
        except (OSError, ValueError, RuntimeError):
            print(json.dumps({"status": "START_BLOCKED", "code": "REVIEW_BIND_FAILED"}), flush=True)
            return 2
    engine = None
    sync_node = None
    try:
        try:
            chain_process.claim_chain_directory(directory)
        except PermissionError:
            print(json.dumps({"status": "START_BLOCKED", "code": "CHAIN_SESSION_UNAVAILABLE"}), flush=True)
            return 2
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
        options = {"port": args.port, "relay_only": True}
        if args.authenticated:
            options["authenticated_control"] = True
        engine = SwarmP2PEngine(node, **options)
        requests = queue.Queue(maxsize=2)
        if parent_stop is not None and args.authenticated and load_account_ui is not None:
            def open_account(view):
                if parent_stop.is_set() or not engine.is_running():
                    return False
                try:
                    requests.put_nowait(view)
                    return True
                except queue.Full:
                    return False
            engine._local_account_ui = open_account
        if not engine.start():
            print(json.dumps({"status": "START_BLOCKED",
                              "code": getattr(engine, "start_failure_code", "BIND_FAILED")}), flush=True)
            return 2
        # Enrolled encrypted wallets keep their existing background sync
        # even in relay-only mode, without starting GPU work. Do not expand
        # the legacy plaintext synchronization path to unattended relay use.
        if getattr(chain, "_encrypted_wallet_mode", False) is True:
            sync_node = node
            node.start_background_sync()
        stop = parent_stop if parent_stop is not None else threading.Event()
        with _stop_signals(stop):
            print(json.dumps({"status": "RUNNING", "mode": "LOCAL_RELAY",
                              "url": f"http://127.0.0.1:{engine.port}",
                              "gpu_worker": False, "authenticated_control": args.authenticated,
                              "activation_authorized": False}), flush=True)
            reason = _serve_account_windows(engine, node, stop, requests, load_account_ui=load_account_ui)
            if reason is not None:
                print(json.dumps({"status": "STOPPED", "code": reason}), flush=True)
                return 2
        return 0
    except KeyboardInterrupt:
        return 0
    except chain_control.device.DeviceStoreUnavailable:
        print(json.dumps({"status": "START_BLOCKED", "code": "NATIVE_CREDENTIAL_STORE_UNAVAILABLE"}), flush=True)
        return 2
    except PermissionError:
        print(json.dumps({"status": "START_BLOCKED", "code": "CHAIN_SESSION_OR_VAULT_REFUSED"}), flush=True)
        return 2
    except Exception:
        print(json.dumps({"status": "START_BLOCKED", "code": "CHAIN_SESSION_UNAVAILABLE"}), flush=True)
        return 2
    finally:
        try:
            if sync_node is not None:
                sync_node.stop_background_sync()
        finally:
            if engine is not None:
                engine.stop()


if __name__ == "__main__":
    raise SystemExit(main())
