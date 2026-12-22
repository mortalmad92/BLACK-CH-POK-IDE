"""Export a standalone chain source ZIP from the canonical shared chain code.

No IDE UI, models, credentials, user state, or private ledger is copied.
Keep shared protocol and storage implementation byte-identical to the source.
"""
from pathlib import Path
import argparse
import ast
import hashlib
import stat
import zipfile

MODULES=["chain_server","chain_client","chain_http","chain_control","chain_process","swarm_mesh","swarm_p2p","ledger_audit","ledger_disk","durable_io","device_key_store","wallet_process_lock","portable_key_vault","encrypted_wallet_storage","encrypted_owner_storage","ledger_migration","dht_discovery","config","secrets","provider_adapters","skill_security"]
PUBLIC_FILES=("README.md","requirements.txt","start_chain.bat","start_chain.sh",
              "launch_chain.py","reward_registry.py","light_settlement_review.py","tests/test_standalone.py","tests/test_settlement_review.py",
              "transfer_ledger_review.py","tests/test_transfer_review.py",
              "device_admission_review.py","tests/test_device_admission_review.py",
              "tpm_quote_review.py","tests/test_tpm_quote_review.py",
              "funded_service.py","tests/test_funded_service.py")
LEGAL_FILES=("LICENSE","LICENSE_UA.md","COPYRIGHT.md","COMMERCIAL_LICENSE.md","TRADEMARK_POLICY.md","CONTRIBUTORS.md","CONTRIBUTOR_AGREEMENT.md","docs/THIRD_PARTY_NOTICES.md")
MAX_FILE=2*1024*1024


def read_source(root,relative):
    root=root.resolve(strict=True)
    path=root/relative
    for part in (path,*[p for p in path.parents if p!=root and root in p.parents]):
        info=part.lstat()
        if stat.S_ISLNK(info.st_mode) or getattr(info,"st_file_attributes",0)&0x400:
            raise PermissionError("Linked distribution input refused")
    info=path.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_size>MAX_FILE:
        raise ValueError("Invalid distribution input")
    body=path.read_bytes()
    if len(body)!=info.st_size:
        raise ValueError("Distribution input changed")
    return body


def verify_imports(name,body):
    """Reject a missing relative dependency instead of silently shipping IDE."""
    for node in ast.walk(ast.parse(body,filename=name)):
        if isinstance(node,ast.ImportFrom) and node.level:
            if node.level!=1:
                raise ValueError("Unexpected nested import: "+name)
            dependencies=[node.module.split(".")[0]] if node.module else [a.name for a in node.names]
            if any(dep not in MODULES for dep in dependencies):
                raise ValueError("Unpackaged shared module in "+name+": "+str(dependencies))
        elif isinstance(node,ast.ImportFrom) and node.module and node.module.startswith("blackchpok_ide"):
            parts=node.module.split(".")
            dependencies=[parts[1]] if len(parts)>1 else [a.name for a in node.names]
            if any(dep not in MODULES for dep in dependencies):
                raise ValueError("Unpackaged absolute module in "+name)
        elif isinstance(node,ast.Import):
            for alias in node.names:
                if alias.name.startswith("blackchpok_ide."):
                    if alias.name.split(".")[1] not in MODULES:
                        raise ValueError("Unpackaged absolute module in "+name)


def build(repo,output):
    repo=Path(repo).resolve(strict=True)
    payload={name:read_source(repo/"chain_node",name) for name in PUBLIC_FILES}
    legal={name:read_source(repo,name) for name in LEGAL_FILES}
    if any(not body for body in legal.values()):
        raise ValueError("Empty required legal file")
    payload.update(legal)
    # Retain the internal namespace for existing relative imports, but NOT
    # the IDE's package initializer, which imports settings and launches UI.
    payload["blackchpok_ide/__init__.py"]=b'"""Shared BlackChpok Chain implementation; no IDE entry point."""\n'
    for name in MODULES:
        relative="blackchpok_ide/"+name+".py"
        body=read_source(repo,relative)
        verify_imports(relative,body)
        payload[relative]=body
    # Byte-identical shared Light Node verifier; no spending-key implementation.
    payload["blackchpok_light/__init__.py"]=b'"""Shared offline reward review protocol."""\n'
    for name in ("reward_binding.py","file_io.py","minute_review.py","transport.py","economics.py","mesh_directory.py","service_review.py","device_review.py","transfer_review.py"):
        payload["blackchpok_light/"+name]=read_source(repo/"light_node"/"blackchpok_light",name)
    with Path(output).open("xb") as stream:
        with zipfile.ZipFile(stream,"w",compression=zipfile.ZIP_DEFLATED) as archive:
            for name,body in sorted(payload.items()):
                item=zipfile.ZipInfo("chain_node/"+name,date_time=(2020,1,1,0,0,0))
                item.create_system=3
                item.external_attr=(0o100755 if name.endswith(".sh") else 0o100644)<<16
                item.compress_type=zipfile.ZIP_DEFLATED
                archive.writestr(item,body)
    return hashlib.sha256(Path(output).read_bytes()).hexdigest()


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output",required=True,type=Path)
    args=parser.parse_args()
    print(build(Path(__file__).resolve().parents[1],args.output))
    return 0


if __name__=="__main__":
    raise SystemExit(main())
