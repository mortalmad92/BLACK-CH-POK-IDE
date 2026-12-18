"""Isolated source-folder launcher and shared explicit local configuration."""
from pathlib import Path
import json
import re
import sys


def configured_args(root, argv):
    if argv not in (["start"], ["gui"]):
        return argv
    config = root / "node_config.json"
    try:
        config.lstat()
    except FileNotFoundError:
        return argv
    from blackchpok_light.file_io import read_bytes
    from blackchpok_light.transport import _validate_endpoint
    def unique(pairs):
        result = {}
        for k, v in pairs:
            if k in result:
                raise ValueError("Duplicate config key")
            result[k] = v
        return result
    settings = json.loads(read_bytes(config, limit=2048), object_pairs_hook=unique)
    if type(settings) is not dict or set(settings) != {"host","port","mesh_scope"}:
        raise ValueError("Invalid node configuration")
    host, port, scope = settings["host"], settings["port"], settings["mesh_scope"]
    _validate_endpoint(host, port, bind=True)
    if not 1 <= port <= 65535 or (scope is not None and
            (type(scope) is not str or not re.fullmatch(r"[0-9a-f]{64}", scope))):
        raise ValueError("Invalid node configuration")
    args = argv + ["--host", host, "--port", str(port)]
    if scope is not None:
        args += ["--mesh-scope", scope]
    return args


def main():
    if getattr(sys, "frozen", False):
        root = Path(sys.executable).resolve().parent
    else:
        root = Path(__file__).resolve().parent
        sys.path.insert(0, str(root))
    from blackchpok_light.__main__ import main as cli
    if sys.argv[1:] == ["--check"]:
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        key = Ed25519PrivateKey.generate()
        key.public_key().verify(key.sign(b"light-node-check"), b"light-node-check")
        return cli(["status"])
    if sys.argv[1:] == ["--gui-smoke"]:
        # Isolated local test; never start a real profile or public listener.
        import tempfile
        from blackchpok_light.dashboard import run
        try:
            with tempfile.TemporaryDirectory() as folder:
                return run(data_dir=Path(folder)/"profile", port=0, smoke=True)
        except (ImportError, RuntimeError, OSError):
            return 2
    try:
        argv = configured_args(root, sys.argv[1:] or ["start"])
    except (OSError, ValueError, TypeError, RecursionError):
        print("Invalid node_config.json; no node started.", file=sys.stderr)
        return 2
    if (sys.argv[1:] in ([],["start"]) and argv[0]=="start" and sys.stdin.isatty()):
        from blackchpok_light.service import default_wallet_path
        if not default_wallet_path().parent.exists():
            print("First run: set up your encrypted CHPOK wallet. Ctrl+C cancels.")
            if cli(["wallet-setup"]) != 0:
                print("Wallet setup incomplete; no reward eligibility.")
    if argv[0] in ("start", "serve"):
        # Normal termination is handled like Ctrl+C, ensuring finally blocks run.
        import signal
        def terminate(_signum, _frame):
            raise KeyboardInterrupt
        signal.signal(signal.SIGTERM, terminate)
    return cli(argv)


if __name__ == "__main__":
    raise SystemExit(main())
