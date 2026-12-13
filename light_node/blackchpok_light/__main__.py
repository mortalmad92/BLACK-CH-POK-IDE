# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: LIGHT-01/03 reject special-file draft inputs and verify stable bounded read.
"""Independent CLI: identity initialization, reachability service and economics."""
from __future__ import annotations

import argparse
import json
from pathlib import Path

__version__ = "0.1.1"


def emit(result):
    print(json.dumps(result, sort_keys=True, ensure_ascii=False), flush=True)


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="blackchpok-light",
        description="BlackChpok Light Node — independent CPU-only reachability prototype",
    )
    parser.add_argument("--version", action="version", version=f"%(prog)s {__version__}")
    commands = parser.add_subparsers(dest="command", required=True)

    init = commands.add_parser("init", help="Create a separate service identity")
    init.add_argument("--key", type=Path, required=True)

    serve = commands.add_parser("serve", help="Serve signed reachability challenges only")
    serve.add_argument("--key", type=Path, required=True)
    serve.add_argument("--host", default="127.0.0.1", help="Explicit bind address; loopback by default")
    serve.add_argument("--port", type=int, default=39931)

    check = commands.add_parser("probe", help="Verify a pinned peer's fresh signed response")
    check.add_argument("--host", default="127.0.0.1")
    check.add_argument("--port", type=int, default=39931)
    check.add_argument("--public", required=True)
    check.add_argument("--watch", action="store_true", help="Monitor a pinned peer; no rewards")
    check.add_argument("--interval", type=int, default=60)
    check.add_argument("--retry-interval", type=int, default=5)
    check.add_argument("--samples", type=int, default=0,
                       help="Limit watch attempts; zero means continuous")

    bench = commands.add_parser("benchmark", help="Measure a pinned peer link (not ISP speed)")
    bench.add_argument("--host", default="127.0.0.1")
    bench.add_argument("--port", type=int, default=39931)
    bench.add_argument("--public", required=True)
    bench.add_argument("--attempts", type=int, default=3)

    discover = commands.add_parser(
        "discover",
        help="Bounded dual-stack (IPv4+IPv6) DHT scan; endpoints are untrusted hints",
    )
    discover.add_argument("--port", type=int, default=39931)
    discover.add_argument("--announce", action="store_true", help="Explicitly publish public endpoint hints")

    cabinet = commands.add_parser("wallet", help="Open independent review-only wallet cabinet")
    cabinet.add_argument("--key", type=Path, required=True)

    for name in ("wallet-backup", "wallet-restore"):
        command = commands.add_parser(name, help="Copy a verified encrypted wallet without overwrite")
        command.add_argument("--source", type=Path, required=True)
        command.add_argument("--destination", type=Path, required=True)
        command.add_argument("--expected-address")

    verify = commands.add_parser("verify-draft", help="Verify a review-only draft offline")
    verify.add_argument("--file", type=Path, required=True)

    budget = commands.add_parser("forecast", help="Calculate proposed 20-year reward budgets")
    budget.add_argument("--minted-micro", type=int, required=True)
    budget.add_argument("--nodes", type=int, required=True)

    simulation = commands.add_parser("simulate", help="Exact proposed interval budget (no rewards)")
    simulation.add_argument("--minted-micro", type=int, required=True)
    simulation.add_argument("--start-minute", type=int, default=0)
    simulation.add_argument("--minutes", type=int, required=True)
    simulation.add_argument("--nodes", type=int, required=True)

    status = commands.add_parser("status", help="Emit local diagnostics (no external network, no rewards)")
    status.add_argument("--check-lease", action="store_true", help="Check local singleton port availability")

    args = parser.parse_args(argv)
    if hasattr(args, "port") and not 1 <= args.port <= 65535:
        parser.error("Port must be between 1 and 65535.")

    try:
        if args.command == "forecast":
            from .economics import forecast
            emit(forecast(args.minted_micro, args.nodes))
            return 0

        if args.command == "simulate":
            from .economics import simulate_interval
            emit(simulate_interval(args.minted_micro, args.start_minute, args.minutes, args.nodes))
            return 0

        if args.command == "status":
            from . import metrics
            from .singleton import LOCK_PORT
            payload = {
                "status": "LIGHT_NODE_STATUS",
                "version": __version__,
                "singleton_lock_port": LOCK_PORT,
                "process": metrics.sample_process(),
                "host": metrics.sample_host_load(),
                "reward_eligible": False,
                "activation_authorized": False,
            }
            if args.check_lease:
                from .singleton import lease_status
                payload["singleton_lease"] = lease_status()
            emit(payload)
            return 0

        if args.command == "discover":
            from .dht import MainlineDhtClient
            result = MainlineDhtClient(service_port=args.port).discover_and_announce(
                max_hops=4, announce=args.announce
            )
            emit(
                dict(
                    result,
                    status="DHT_RESPONSES_RECEIVED" if result["dht_nodes_responded"] else "DHT_UNCONFIRMED",
                    reward_eligible=False,
                    activation_authorized=False,
                )
            )
            return 0 if result["dht_nodes_responded"] else 2

        if args.command == "verify-draft":
            from .wallet import verify_draft
            def unique(pairs):
                result={}
                for key,value in pairs:
                    if key in result:
                        raise ValueError("Duplicate draft field.")
                    result[key]=value
                return result
            import os
            import stat
            before=args.file.lstat()
            if (not stat.S_ISREG(before.st_mode) or not 0<before.st_size<=8192
                    or getattr(before,"st_file_attributes",0)&0x400):
                raise ValueError("Expected bounded regular draft file.")
            flags=(os.O_RDONLY|getattr(os,"O_BINARY",0)
                   |getattr(os,"O_NOFOLLOW",0)|getattr(os,"O_NONBLOCK",0))
            def revision(info):
                return (info.st_dev,info.st_ino,info.st_size,info.st_mtime_ns,info.st_ctime_ns)
            with os.fdopen(os.open(args.file,flags),"rb") as stream:
                opened=os.fstat(stream.fileno())
                if not stat.S_ISREG(opened.st_mode) or revision(opened)!=revision(before):
                    raise ValueError("Draft file changed.")
                raw=stream.read(8193)
                after=os.fstat(stream.fileno())
            if (revision(opened)!=revision(after) or revision(after)!=revision(args.file.lstat())
                    or len(raw)!=after.st_size):
                raise ValueError("Draft file changed.")
            valid=verify_draft(json.loads(raw,object_pairs_hook=unique))
            emit({"status":"DRAFT_SIGNATURE_VERIFIED" if valid else "DRAFT_INVALID",
                  "activation_authorized":False,"broadcast_allowed":False})
            return 0 if valid else 2

        if args.command == "wallet":
            from .cabinet import run
            return run(args.key)

        if args.command in {"wallet-backup", "wallet-restore"}:
            import getpass
            import sys
            import warnings
            from .wallet import copy_encrypted_wallet
            if not sys.stdin.isatty():
                raise PermissionError("Interactive password input required.")
            with warnings.catch_warnings():
                warnings.simplefilter("error",getpass.GetPassWarning)
                try:
                    password=getpass.getpass("Wallet password: ")
                except getpass.GetPassWarning as exc:
                    raise PermissionError("Hidden password input unavailable.") from exc
            identity = copy_encrypted_wallet(
                args.source, args.destination, password,
                expected_address=args.expected_address)
            emit({"status": "ENCRYPTED_WALLET_COPIED", "address": identity,
                  "activation_authorized": False, "broadcast_allowed": False})
            return 0

        from cryptography.exceptions import InvalidSignature
        from . import transport

        if args.command == "init":
            emit(
                {
                    "status": "IDENTITY_CREATED",
                    "service_public": transport.init_key(args.key),
                    "reward_eligible": False,
                    "activation_authorized": False,
                }
            )
            return 0

        if args.command == "benchmark":
            result = transport.benchmark(args.host, args.port, args.public, args.attempts)
            emit(result)
            return 0 if result["samples"] else 2

        if args.command == "serve":
            from .singleton import host_lease
            from . import metrics

            from .singleton import LOCK_PORT
            if args.port == LOCK_PORT:
                raise ValueError("Service port reserved for host lease.")
            key = transport.load_key(args.key)
            with host_lease(), transport.make_server(args.host, args.port, key) as server:
                bound_port = server.server_address[1]
                emit(
                    {
                        "status": "REACHABILITY_SERVICE_RUNNING",
                        "version": __version__,
                        "service_public": transport.public_hex(key),
                        "host": args.host,
                        "port": bound_port,
                        "process": metrics.sample_process(),
                        "host_load": metrics.sample_host_load(),
                        "reward_eligible": False,
                        "activation_authorized": False,
                    }
                )
                server.serve_forever(poll_interval=0.5)
            return 0

        # Reject a malformed pinned identity before entering watch mode.
        import re
        if not re.fullmatch(r"[0-9a-f]{64}", args.public):
            raise ValueError("Pinned peer identity required.")
        if args.watch:
            last_ok = False
            for report in transport.watch_peer(
                    args.host, args.port, args.public, interval=args.interval,
                    retry_interval=args.retry_interval, samples=args.samples):
                emit(report)
                last_ok = report["status"] == "REACHABILITY_VERIFIED"
            return 0 if last_ok else 2
        try:
            emit(transport.probe(args.host, args.port, args.public))
        except (OSError, ValueError, InvalidSignature):
            emit({"status": "REACHABILITY_UNCONFIRMED",
                  "reward_eligible": False, "activation_authorized": False})
            return 2
        return 0

    except KeyboardInterrupt:
        return 0
    except ImportError:
        emit({"status": "DEPENDENCY_UNAVAILABLE", "activation_authorized": False})
        return 2
    except (OSError, ValueError, RuntimeError, PermissionError):
        emit({"status": "OPERATION_REFUSED", "activation_authorized": False})
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
