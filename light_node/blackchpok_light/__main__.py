"""Independent CLI: identity initialization, reachability service and economics."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import time


def emit(result):
    print(json.dumps(result, sort_keys=True), flush=True)


def main(argv=None):
    parser = argparse.ArgumentParser(prog="blackchpok-light")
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
    check.add_argument("--watch", action="store_true", help="Observe reachability every 60 seconds; no rewards")
    budget = commands.add_parser("forecast", help="Calculate proposed 20-year reward budgets")
    budget.add_argument("--minted-micro", type=int, required=True)
    budget.add_argument("--nodes", type=int, required=True)
    args = parser.parse_args(argv)
    if hasattr(args, "port") and not 1 <= args.port <= 65535:
        parser.error("Port must be between 1 and 65535.")
    try:
        if args.command == "forecast":
            from .economics import forecast
            emit(forecast(args.minted_micro, args.nodes))
            return 0
        from cryptography.exceptions import InvalidSignature
        from . import transport
        if args.command == "init":
            emit({"status": "IDENTITY_CREATED", "service_public": transport.init_key(args.key),
                  "reward_eligible": False, "activation_authorized": False})
            return 0
        if args.command == "serve":
            key = transport.load_key(args.key)
            with transport.make_server(args.host, args.port, key) as server:
                emit({"status": "REACHABILITY_SERVICE_RUNNING", "service_public": transport.public_hex(key),
                      "host": args.host, "port": server.server_address[1],
                      "reward_eligible": False, "activation_authorized": False})
                server.serve_forever(poll_interval=0.5)
            return 0
        while True:
            start = time.monotonic()
            try:
                emit(transport.probe(args.host, args.port, args.public))
            except (OSError, ValueError, InvalidSignature):
                emit({"status": "REACHABILITY_UNCONFIRMED", "reward_eligible": False,
                      "activation_authorized": False})
                if not args.watch:
                    return 2
            if not args.watch:
                return 0
            time.sleep(max(0, 60 - (time.monotonic() - start)))
    except KeyboardInterrupt:
        return 0
    except ImportError:
        emit({"status": "DEPENDENCY_UNAVAILABLE", "activation_authorized": False})
        return 2
    except (OSError, ValueError, RuntimeError):
        emit({"status": "OPERATION_REFUSED", "activation_authorized": False})
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
