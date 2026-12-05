"""Standalone BlackChpok Chain process (no IDE or Tk event loop required).

The local relay is intentionally not a public internet service. Historical
ledgers failing strict validation may only be inspected, never activated.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import threading
import signal

from . import chain_process, ledger_audit, swarm_mesh


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("audit", "serve"), nargs="?", default="audit")
    parser.add_argument("--port", type=int, default=39930)
    args = parser.parse_args(argv)
    if not 1 <= args.port <= 65535:
        parser.error("Port must be between 1 and 65535.")
    directory = swarm_mesh.default_chain_dir()
    if args.mode == "audit":
        report = ledger_audit.audit_file(directory / "chpok_ledger.json")
        print(json.dumps(report, indent=2, sort_keys=True))
        return 0 if report["status"] == "PASS" else 2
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
