"""Source-folder launcher, invoked with Python -I by the Windows batch file."""
from pathlib import Path
import sys


def main():
    # Isolated Python excludes the script directory. Add only this selected,
    # trusted distribution folder, not cwd, PYTHONPATH or an IDE checkout.
    sys.path.insert(0,str(Path(__file__).resolve().parent))
    from blackchpok_light.__main__ import main as cli
    if sys.argv[1:]==["--check"]:
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        key=Ed25519PrivateKey.generate()
        key.public_key().verify(key.sign(b"light-node-check"),b"light-node-check")
        return cli(["status"])
    return cli(sys.argv[1:] or ["start"])


if __name__=="__main__":
    raise SystemExit(main())
