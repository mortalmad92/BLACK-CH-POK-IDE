"""Launch only the extracted, independent chain distribution."""
from pathlib import Path
import sys


def main():
    root=Path(__file__).resolve().parent
    if not (root/"blackchpok_ide"/"chain_server.py").is_file():
        print("Build and extract BlackChpok-Chain.zip first.",file=sys.stderr)
        return 2
    sys.path.insert(0,str(root))
    if sys.argv[1:]==["--check"]:
        import cryptography
        import argon2
        import keyring
        from blackchpok_ide import chain_server, ledger_audit, swarm_p2p
        import json
        print(json.dumps({"status":"CHAIN_DEPENDENCIES_READY",
                          "activation_authorized":False,"wallet_operations_authorized":False}))
        return 0
    if sys.argv[1:2] and sys.argv[1] in ("registry-init","registry-issue","registry-register","registry-status"):
        from reward_registry import main as registry_cli
        return registry_cli(sys.argv[1:])
    if sys.argv[1:2] and sys.argv[1] in ("transfer-review-init","transfer-review-balance","transfer-review-submit"):
        from transfer_ledger_review import main as transfer_cli
        return transfer_cli(sys.argv[1:])
    if sys.argv[1:2]==["mesh-lookup"]:
        from blackchpok_light.mesh_directory import lookup_cli
        return lookup_cli(sys.argv[2:])
    if sys.argv[1:2]==["checkpoint-fetch"]:
        from blackchpok_light.mesh_directory import checkpoint_cli
        return checkpoint_cli(sys.argv[2:])
    if sys.argv[1:2] in (["reward-challenge"],["verify-reward-binding"]):
        from blackchpok_light.reward_binding import review_cli
        return review_cli(sys.argv[1:])
    from blackchpok_ide.chain_server import main as cli
    return cli(sys.argv[1:] or ["review"])


if __name__=="__main__":
    raise SystemExit(main())
