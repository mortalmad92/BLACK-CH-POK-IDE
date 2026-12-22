"""Build a Windows x64/arm64 one-folder portable executable with PyInstaller.

Run only in a trusted clean build environment. No user profiles are packaged.
Use the resulting ZIP on a compatible Windows PC without Python or internet.
"""
from pathlib import Path
import argparse
import hashlib
import os
import platform
import runpy
import shutil
import subprocess
import sys
import tempfile
import zipfile

def build(output):
    if os.name != "nt" or platform.machine().lower() not in ("amd64", "x86_64", "arm64"):
        raise RuntimeError("A supported native 64-bit Windows build host is required")
    root = Path(__file__).resolve().parent
    legal = runpy.run_path(str(root/"package_standalone.py"))["license_payload"](root)
    output = Path(output).absolute()
    if output.exists():
        raise FileExistsError(output)
    with tempfile.TemporaryDirectory(prefix="chpok-light-build-") as work:
        work = Path(work)
        subprocess.run([sys.executable,"-I","-m","PyInstaller","--noconfirm",
                        "--clean","--onedir","--console","--name","BlackChpok-LightNode",
                        "--distpath",str(work/"dist"),"--workpath",str(work/"build"),
                        "--specpath",str(work),"--paths",str(root),
                        str(root/"launch_light_node.py")],cwd=root,check=True)
        folder = work/"dist"/"BlackChpok-LightNode"
        exe = folder/"BlackChpok-LightNode.exe"
        subprocess.run([str(exe),"--check"],check=True,timeout=30)
        subprocess.run([str(exe),"--gui-smoke"],check=True,timeout=40)
        for name in ("README.md","node_config.example.json"):
            shutil.copyfile(root/name,folder/name)
        for name,body in legal:
            target=folder/name
            target.parent.mkdir(parents=True,exist_ok=True)
            with target.open("xb") as stream:
                stream.write(body)
        for mode in ("gui","headless"):
            command = "gui" if mode=="gui" else "start"
            (folder/("start_"+mode+".bat")).write_text(
                '@echo off\n"%~dp0BlackChpok-LightNode.exe" '+command+'\nexit /b %ERRORLEVEL%\n',
                encoding="ascii")
        (folder/"install_light_node.bat").write_text(
            '@echo off\n"%~dp0BlackChpok-LightNode.exe" --check\n'
            'if errorlevel 1 exit /b 2\necho Portable runtime ready. No installation required.\n',
            encoding="ascii")
        env = dict(os.environ, CHPOK_LIGHT_TEST_EXE=str(exe))
        subprocess.run([sys.executable,"-m","unittest","discover","-s","tests",
                        "-p","test_recovery.py","-v"],cwd=root,env=env,check=True,timeout=120)
        try:
            with output.open("xb") as stream:
                with zipfile.ZipFile(stream,"w",compression=zipfile.ZIP_DEFLATED) as archive:
                    for item in sorted(folder.rglob("*")):
                        if item.is_symlink() or getattr(item.lstat(),"st_file_attributes",0)&0x400:
                            raise PermissionError("Unexpected linked build output")
                        if item.is_file():
                            archive.write(item,"BlackChpok-LightNode/"+item.relative_to(folder).as_posix())
        except Exception:
            # The caller's exclusive output creation must not be mistaken for a complete artifact.
            # An incomplete archive is deliberately not uploaded by CI.
            raise
    digest = hashlib.sha256()
    with output.open("rb") as stream:
        for block in iter(lambda:stream.read(1024*1024),b""):
            digest.update(block)
    return digest.hexdigest()

if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output",type=Path,required=True)
    args=parser.parse_args()
    print(build(args.output))
