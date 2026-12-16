"""Explicit source installation for Windows, Linux and macOS.

Only the repository's .venv is created or updated. No system packages,
model weights, native runtime, wallet migration or privilege escalation.
Run from a trusted checkout. Python requirements are not a locked supply
chain; a successful install is not a Guardian or production certification.
"""
from __future__ import annotations

import argparse
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parent.parent

PROBE = """import pathlib, sys
if sys.version_info < (3, 11) or sys.maxsize <= 2**32:
    raise SystemExit('Python 3.11+ (64-bit) required')
import tkinter
tkinter.Tcl()
if len(sys.argv) == 2:
    if pathlib.Path(sys.prefix).resolve() != pathlib.Path(sys.argv[1]).resolve():
        raise SystemExit('Interpreter does not belong to the expected .venv')
    cfg = pathlib.Path(sys.argv[1]) / "pyvenv.cfg"
    values = dict(line.lower().strip().split("=", 1) for line in cfg.read_text(encoding="utf-8").splitlines() if "=" in line)
    if not any(k.strip() == "include-system-site-packages" and v.strip() == "false" for k, v in values.items()):
        raise SystemExit("An isolated venv without system site packages is required")
"""


def _run(python, *args, cwd, env=None):
    subprocess.run([str(python), "-I", "-X", "utf8", *map(str, args)], cwd=cwd,
                   env=env, check=True)


def _safe_directory(path):
    # Do not follow a junction or symlink into an unrelated environment.
    if path.is_symlink() or (path.exists() and
            (not path.is_dir() or path.resolve() != path)):
        raise ValueError("Refusing linked or invalid .venv directory")


def install(root=ROOT, *, check_only=False, upgrade=False):
    root = Path(root).resolve(strict=True)
    if sys.platform not in ("win32", "linux", "darwin"):
        raise ValueError("Unsupported OS; use Windows, Linux or macOS")
    venv = root / ".venv"
    _safe_directory(venv)
    python = venv / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
    requirements = root / "requirements.txt"
    entry = root / "main.py"
    if not requirements.is_file() or not entry.is_file():
        raise ValueError("Incomplete checkout: requirements.txt or main.py missing")
    if venv.exists() and not (python.is_file() and (venv / "pyvenv.cfg").is_file()):
        raise ValueError("Existing .venv is incomplete; inspect it and rename it before retrying")
    if python.is_file():
        print("[1/4] Checking existing environment", flush=True)
        _run(python, "-c", PROBE, venv, cwd=root)
    else:
        print("[1/4] Checking Python and Tcl/Tk", flush=True)
        _run(sys.executable, "-c", PROBE, cwd=root)
        if check_only:
            raise ValueError("No installed .venv; run the installer without --check-only")
        print("Creating .venv", flush=True)
        _run(sys.executable, "-m", "venv", venv, cwd=root)
        _run(python, "-c", PROBE, venv, cwd=root)
    # Fail before pip if the chosen interpreter is not the intended venv.
    print("[2/4] Python dependencies", flush=True)
    if not check_only:
        args = ["-m", "pip", "--isolated", "--disable-pip-version-check",
                "--require-virtualenv", "install", "--no-input",
                "--only-binary=:all:", "-r", requirements]
        if upgrade:
            args.append("--upgrade")
        _run(python, *args, cwd=root)
    print("[3/4] Checking installed dependencies", flush=True)
    _run(python, "-m", "pip", "--isolated", "--disable-pip-version-check",
         "--require-virtualenv", "check", cwd=root)
    _run(python, "-c", "import cryptography, argon2, keyring, pypdf, docx, "
         "openai, ollama, pymupdf, pikepdf, numpy, PIL, pygments; "
         "import sys, importlib.metadata; "
         "importlib.metadata.version('pywinauto') if sys.platform == 'win32' else None", cwd=root)
    print("[4/4] Checking application", flush=True)
    # -I would omit the source directory from sys.path; main.py explicitly
    # restores its own checkout before importing the application.
    with tempfile.TemporaryDirectory(prefix="blackchpok-install-check-") as temporary:
        env = dict(os.environ, BLACKCHPOK_HOME=temporary, PYTHONUTF8="1")
        _run(python, entry, "--selftest", cwd=root, env=env)
    print("Application setup checks passed. No model or native runtime was installed.", flush=True)
    print("Launch: run_ide.bat (Windows) or bash run_ide.sh (Linux/macOS)", flush=True)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check-only", action="store_true",
                        help="Validate existing environment without installing dependencies")
    parser.add_argument("--upgrade", action="store_true",
                        help="Explicitly upgrade requirements within their declared constraints")
    args = parser.parse_args(argv)
    if args.check_only and args.upgrade:
        parser.error("--check-only and --upgrade are mutually exclusive")
    try:
        install(check_only=args.check_only, upgrade=args.upgrade)
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        print(f"Installation/check failed: {exc}", file=sys.stderr)
        print("Check Python 3.11+ (64-bit), Tcl/Tk, venv/ensurepip, "
              "compatible binary wheels, network and disk permissions. "
              "Existing files and user profile are not reset.", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        print("Installation interrupted; inspect .venv before retrying.", file=sys.stderr)
        return 130
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
