"""Build a portable source ZIP using an explicit public-file allowlist.

No runtime environments, user profiles, credentials, logs or IDE files are
included. The ZIP is not a bundled Python runtime or native executable.
"""
from pathlib import Path
import argparse
import hashlib
import stat
import zipfile

FILES=(
    "README.md","pyproject.toml","requirements.txt","launch_light_node.py",
    "start_light_node.bat","start_light_node.sh","start_wallet.bat","start_wallet.sh","package_standalone.py",".gitignore",
    "blackchpok_light/__init__.py","blackchpok_light/__main__.py",
    "blackchpok_light/cabinet.py","blackchpok_light/dht.py",
    "blackchpok_light/economics.py","blackchpok_light/file_io.py",
    "blackchpok_light/metrics.py","blackchpok_light/service.py",
    "blackchpok_light/reward_binding.py","blackchpok_light/minute_review.py",
    "blackchpok_light/mesh_directory.py","blackchpok_light/service_review.py",
    "blackchpok_light/singleton.py","blackchpok_light/transport.py",
    "blackchpok_light/wallet.py","blackchpok_light/device_review.py","tests/test_standalone.py",
    "blackchpok_light/recovery.py","blackchpok_light/dashboard.py",
    "install_light_node.bat","install_light_node.sh","start_gui.bat","start_gui.sh",
    "start_headless.bat","start_headless.sh","tests/test_recovery.py",
    "node_config.example.json","build_windows_portable.py",
    "blackchpok_light/relay_policy.py","tests/test_relay_policy.py",
    "blackchpok_light/transfer_review.py",
    "blackchpok_light/relay_envelope.py","tests/test_relay_envelope.py",
    "blackchpok_light/hybrid_session.py","tests/test_hybrid_session.py",
    "blackchpok_light/rendezvous_review.py","tests/test_rendezvous_review.py",
    "blackchpok_light/review_wire.py","tests/test_review_wire.py",
    "blackchpok_light/review_channel.py","blackchpok_light/relay_bridge_review.py","tests/test_review_channel.py",
    "blackchpok_light/public_cache.py","tests/test_public_cache.py",
    "blackchpok_light/recovery_capsule.py","blackchpok_light/recovery_link.py","tests/test_recovery_capsule.py",
)


def build(source,output):
    source=Path(source).resolve(strict=True)
    output=Path(output)
    # Exclusive creation avoids overwriting any existing file.
    payload=[]
    for relative in FILES:
        path=source/relative
        for candidate in (path,*[p for p in path.parents if p!=source and source in p.parents]):
            info=candidate.lstat()
            if stat.S_ISLNK(info.st_mode) or getattr(info,"st_file_attributes",0)&0x400:
                raise PermissionError("Linked distribution path refused")
        if not path.is_file() or path.stat().st_size>2*1024*1024:
            raise ValueError("Invalid distribution source")
        payload.append((relative,path.read_bytes()))
    with output.open("xb") as stream:
        with zipfile.ZipFile(stream,"w",compression=zipfile.ZIP_DEFLATED) as archive:
            for relative,body in payload:
                item=zipfile.ZipInfo("light_node/"+relative,date_time=(2020,1,1,0,0,0))
                item.create_system=3
                item.external_attr=(0o100755 if relative.endswith(".sh") else 0o100644)<<16
                item.compress_type=zipfile.ZIP_DEFLATED
                archive.writestr(item,body)
    return hashlib.sha256(output.read_bytes()).hexdigest()


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output",type=Path,required=True)
    args=parser.parse_args()
    print(build(Path(__file__).resolve().parent,args.output))
    return 0


if __name__=="__main__":
    raise SystemExit(main())
