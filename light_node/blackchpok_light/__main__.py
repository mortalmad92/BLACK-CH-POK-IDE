# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: LIGHT-03 use independent verified reader for offline draft verification and return explicit invalid result.
"""Independent CLI: identity initialization, reachability service and economics."""
from __future__ import annotations

import argparse
import json
from pathlib import Path

from . import __version__


def emit(result):
    print(json.dumps(result, sort_keys=True, ensure_ascii=False), flush=True)


def main(argv=None):
    if argv is None:
        import sys
        argv=sys.argv[1:]
    if argv[:1]==["mesh-lookup"]:
        from .mesh_directory import lookup_cli
        return lookup_cli(argv[1:])
    if argv[:1]==["checkpoint-fetch"]:
        from .mesh_directory import checkpoint_cli
        return checkpoint_cli(argv[1:])
    parser = argparse.ArgumentParser(
        prog="blackchpok-light",
        description="BlackChpok Light Node — independent CPU-only reachability prototype",
    )
    parser.add_argument("--version", action="version", version=f"%(prog)s {__version__}")
    commands = parser.add_subparsers(dest="command", required=True)

    init = commands.add_parser("init", help="Create a separate service identity")
    init.add_argument("--key", type=Path, required=True)

    start = commands.add_parser("start", help="Initialize a separate local profile once and serve")
    start.add_argument("--data-dir", type=Path, help="Private profile (defaults to OS user data)")
    start.add_argument("--host", default="127.0.0.1")
    start.add_argument("--port", type=int, default=39931)
    start.add_argument("--mesh-scope",help="Enable private signed directory with this 64-hex scope")

    gui = commands.add_parser("gui", help="Run the same node in a lightweight desktop window")
    gui.add_argument("--data-dir", type=Path)
    gui.add_argument("--host", default="127.0.0.1")
    gui.add_argument("--port", type=int, default=39931)
    gui.add_argument("--mesh-scope")
    serve = commands.add_parser("serve", help="Serve signed reachability challenges only")
    serve.add_argument("--key", type=Path, required=True)
    serve.add_argument("--host", default="127.0.0.1", help="Explicit bind address; loopback by default")
    serve.add_argument("--port", type=int, default=39931)
    serve.add_argument("--mesh-scope")
    start.add_argument("--public-cache-key",type=Path,
                       help="Opt-in independent private 32-byte key for two encrypted public checkpoint slots")
    for service_parser in (start,serve):
        service_parser.add_argument("--public-checkpoint",type=Path,
                                    help="Explicit public bytes approved for sharing")
        service_parser.add_argument("--checkpoint-sha256",
                                    help="Independently verified expected public data digest")
        service_parser.add_argument("--recovery-roster",type=Path,
                                    help="Explicit JSON roster of up to four pinned recovery peers")
    commands.add_parser("checkpoint-fetch",help="Fetch pinned public data; no finality claim")
    commands.add_parser("mesh-lookup",help="Bounded multi-hop lookup with approved endpoint roster")

    contact=commands.add_parser("mesh-contact",help="Create signed private endpoint advertisement")
    contact.add_argument("--key",type=Path,required=True)
    contact.add_argument("--scope",required=True)
    contact.add_argument("--host",required=True)
    contact.add_argument("--port",type=int,required=True)
    contact.add_argument("--role",action="append",required=True)
    contact.add_argument("--output",type=Path,required=True)
    for name in ("mesh-publish","mesh-find"):
        cmd=commands.add_parser(name,help="Explicit query of a pinned private mesh directory")
        cmd.add_argument("--host",required=True)
        cmd.add_argument("--port",type=int,required=True)
        cmd.add_argument("--public",required=True)
        cmd.add_argument("--scope",required=True)
        if name=="mesh-publish":
            cmd.add_argument("--contact",type=Path,required=True)
        else:
            cmd.add_argument("--target",required=True)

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

    commands.add_parser("wallet-setup", help="Create an encrypted wallet with a confirmed password")
    cabinet = commands.add_parser("wallet", help="Open independent review-only wallet cabinet")
    cabinet.add_argument("--key", type=Path, help="Default: separate OS wallet profile")
    cabinet.add_argument("--service-key", type=Path, help="Existing service identity for reward review")

    for name in ("wallet-backup", "wallet-restore"):
        command = commands.add_parser(name, help="Copy a verified encrypted wallet without overwrite")
        command.add_argument("--source", type=Path, required=True)
        command.add_argument("--destination", type=Path, required=True)
        command.add_argument("--expected-address")

    bind = commands.add_parser("reward-bind", help="Sign an offline reward-address review challenge")
    bind.add_argument("--challenge", type=Path, required=True)
    bind.add_argument("--service-key", type=Path, required=True)
    bind.add_argument("--wallet-key", type=Path, required=True)
    bind.add_argument("--output", type=Path, required=True)

    transfer = commands.add_parser("transfer-review-sign", help="Sign a synthetic transfer; never live CHPOK")
    for field in ("scope","sender","recipient","amount","fee"):
        transfer.add_argument("--"+field,required=True)
    for field in ("nonce","issued","expires"):
        transfer.add_argument("--"+field,type=int,required=True)
    transfer.add_argument("--wallet-key",type=Path,required=True)
    transfer.add_argument("--output",type=Path,required=True)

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
        if args.command == "gui":
            from .dashboard import run
            return run(data_dir=args.data_dir, host=args.host, port=args.port,
                       mesh_scope=args.mesh_scope)
        if args.command in ("mesh-contact","mesh-publish","mesh-find"):
            import time
            from cryptography.exceptions import InvalidSignature
            from . import mesh_directory as md,reward_binding as rb,transport
            from .file_io import read_bytes,publish_new
            try:
                if args.command=="mesh-contact":
                    value=md.sign_contact(transport.load_key(args.key),scope=args.scope,
                        host=args.host,port=args.port,roles=args.role,now=int(time.time()))
                    publish_new(args.output,rb.canonical(value))
                    result={"status":"SIGNED_CONTACT_CREATED","service_public":value["public"]}
                elif args.command=="mesh-publish":
                    result=md.publish(args.host,args.port,args.public,scope=args.scope,
                                      contact=rb.decode(read_bytes(args.contact,limit=2048)))
                    result=dict(result,status="CONTACT_ADVERTISEMENT_ACCEPTED")
                else:
                    contacts=md.find(args.host,args.port,args.public,scope=args.scope,target=args.target)
                    result={"status":"DIRECTORY_HINTS","record_count":len(contacts)}
                emit(dict(result,reward_eligible=False,activation_authorized=False))
                return 0
            except (OSError,ValueError,TypeError,InvalidSignature,RecursionError):
                emit({"status":"DIRECTORY_OPERATION_REFUSED","activation_authorized":False})
                return 2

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
            # Endpoints are internal hints, not user-facing telemetry.
            for field in ("peers","peers_ipv4","peers_ipv6"):
                result[field+"_count"]=len(result.pop(field,[]))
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
            from .file_io import read_bytes
            try:
                raw=read_bytes(args.file,limit=8192)
                valid=verify_draft(json.loads(raw,object_pairs_hook=unique))
            except (OSError,ValueError,TypeError,RecursionError):
                valid=False
            emit({"status":"DRAFT_SIGNATURE_VERIFIED" if valid else "DRAFT_INVALID",
                  "activation_authorized":False,"broadcast_allowed":False})
            return 0 if valid else 2

        if args.command == "transfer-review-sign":
            import getpass
            import sys
            import warnings
            from . import wallet, transfer_review as tr, reward_binding as rb
            from .file_io import publish_new
            if not sys.stdin.isatty():
                raise PermissionError("Interactive confirmation required")
            sender=tr.address(args.sender)
            recipient=tr.address(args.recipient)
            amount,fee=wallet.parse_amount(args.amount),wallet.parse_amount(args.fee)
            if not rb._hex(args.scope,64) or sender==recipient:
                raise ValueError("Invalid review scope or recipient")
            print("SYNTHETIC TRANSFER ONLY. No actual CHPOK or broadcast.")
            print(json.dumps(dict(scope=args.scope,sender=sender,recipient=recipient,
                                  amount_micro=amount,fee_micro=fee,nonce=args.nonce,
                                  issued=args.issued,expires=args.expires),sort_keys=True))
            try:
                if input("Type REVIEW TRANSFER to confirm: ")!="REVIEW TRANSFER":
                    return 2
            except EOFError:
                return 2
            with warnings.catch_warnings():
                warnings.simplefilter("error",getpass.GetPassWarning)
                try:
                    password=getpass.getpass("Wallet password: ")
                except getpass.GetPassWarning as exc:
                    raise PermissionError("Hidden password input unavailable") from exc
            try:
                key=wallet.unlock(args.wallet_key,password)
                if wallet.address(key)!=sender:
                    raise PermissionError("Wallet identity changed or incorrect")
                envelope=tr.sign(key,scope=args.scope,recipient=recipient,amount=amount,fee=fee,
                                 nonce=args.nonce,issued=args.issued,expires=args.expires)
                _,txid,raw=tr.verify(envelope,scope=args.scope)
                publish_new(args.output,raw)
            finally:
                password=None
            emit(dict(status="SYNTHETIC_TRANSFER_SIGNED",transaction_id=txid,
                      activation_authorized=False,broadcast_allowed=False))
            return 0

        if args.command == "reward-bind":
            import getpass
            import sys
            import warnings
            from . import reward_binding, wallet, transport
            from .file_io import read_bytes,publish_new
            expected=reward_binding.validate_challenge(
                reward_binding.decode(read_bytes(args.challenge,limit=8192)))
            if not sys.stdin.isatty():
                raise PermissionError("Interactive review required.")
            service_key=transport.load_key(args.service_key)
            if transport.public_hex(service_key)!=expected["service_public"]:
                raise PermissionError("Service identity mismatch.")
            print("Review-only reward destination; no payments or enrollment.")
            print(json.dumps(expected,indent=2,sort_keys=True))
            try:
                confirmed=input("Type BIND to confirm the exact wallet and service identity: ")
            except EOFError:
                return 2
            if confirmed!="BIND":
                return 2
            with warnings.catch_warnings():
                warnings.simplefilter("error",getpass.GetPassWarning)
                try:
                    password=getpass.getpass("Wallet password: ")
                except getpass.GetPassWarning as exc:
                    raise PermissionError("Hidden password input unavailable.") from exc
            try:
                proof=reward_binding.sign_binding(expected,service_key,
                                                  wallet.unlock(args.wallet_key,password))
                publish_new(args.output,reward_binding.canonical(proof))
            finally:
                password=None
            emit({"status":"REVIEW_BINDING_SIGNED","reward_eligible":False,
                  "activation_authorized":False})
            return 0

        if args.command == "wallet-setup":
            import getpass
            import sys
            import warnings
            from .service import default_wallet_path, default_wallet_key
            from .wallet import create
            if not sys.stdin.isatty():
                raise PermissionError("Interactive hidden input required")
            path=default_wallet_path()
            # Never silently replace a missing key in an existing wallet profile.
            if path.parent.exists() or path.parent.is_symlink():
                emit({"status":"WALLET_PROFILE_EXISTS_USE_CABINET_OR_RESTORE",
                      "activation_authorized":False})
                return 2
            with warnings.catch_warnings():
                warnings.simplefilter("error",getpass.GetPassWarning)
                try:
                    password=getpass.getpass("New wallet password (min 16 chars): ")
                    confirmation=getpass.getpass("Confirm wallet password: ")
                except getpass.GetPassWarning as exc:
                    raise PermissionError("Hidden password input unavailable") from exc
            try:
                if password!=confirmation or not 16<=len(password)<=256:
                    raise ValueError("Invalid password confirmation")
                address=create(default_wallet_key(),password)
            finally:
                password=confirmation=None
            emit({"status":"ENCRYPTED_WALLET_CREATED","address":address,
                  "backup_required":True,"activation_authorized":False})
            return 0

        if args.command == "wallet":
            from .cabinet import run
            from .service import default_wallet_key,default_wallet_path,default_profile
            fresh=args.key is None and not default_wallet_path().parent.exists()
            return run(args.key if args.key is not None else default_wallet_key(),
                       service_path=args.service_key if args.service_key is not None
                       else default_profile()/"service.key",auto_create=fresh)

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

        if args.command in ("start","serve"):
            from .service import run_service
            return run_service(host=args.host,port=args.port,
                key_path=args.key if args.command=="serve" else None,
                data_dir=args.data_dir if args.command=="start" else None,
                mesh_scope=args.mesh_scope,public_checkpoint=args.public_checkpoint,
                public_cache_key=getattr(args,"public_cache_key",None),
                checkpoint_sha256=args.checkpoint_sha256,recovery_roster=args.recovery_roster,emit=emit)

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
