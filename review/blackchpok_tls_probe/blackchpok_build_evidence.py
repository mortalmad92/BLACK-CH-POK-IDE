#!/usr/bin/env python3
# First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
# BLACKCHPOK_AI: MODULE=BLACKCHPOK-BUILD-EVIDENCE; STATE=IMPLEMENTED_UNVERIFIED
# PURPOSE: capture actual isolated release-test build artifacts and native link evidence.
# BOUNDARY: CI-only inventory; not proof of linked object inclusion or legal acceptance.
# HANDOFF: docs/blackchpok_handoff.md
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import sys

BLACKCHPOK_LIMIT = 256 * 1024 * 1024
BLACKCHPOK_PROBE = "blackchpok-tls-probe"


def blackchpok_digest(path):
    if not path.is_file() or path.stat().st_size > BLACKCHPOK_LIMIT:
        raise ValueError(f"Missing or oversized evidence input: {path.name}")
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def blackchpok_inside(root, path):
    path = Path(path).resolve(strict=True)
    return path, path.relative_to(root).as_posix()


def blackchpok_inspect(tool, flags, path):
    result = subprocess.run([str(tool), *flags, str(path)], check=True,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=90)
    if not result.stdout or len(result.stdout) > 16 * 1024 * 1024:
        raise ValueError("Empty or oversized tool output")
    return result.stdout.decode("utf-8", errors="strict")


def blackchpok_collect(metadata, messages, output, sysroot, target, revision):
    root = Path(metadata["target_directory"]).resolve(strict=True)
    packages = {p["id"]: p for p in metadata["packages"]}
    records = []
    scripts = []
    native_dirs = set()
    executable = None
    finished = False
    for message in messages:
        reason = message["reason"]
        if reason == "build-finished":
            if finished or message["success"] is not True:
                raise ValueError("Build did not complete successfully")
            finished = True
        elif reason in ("compiler-artifact", "build-script-executed"):
            package = packages[message["package_id"]]
            name, version = package["name"], package["version"]
            if name == "ring":
                raise ValueError("Unexpected active crypto provider")
            if reason == "compiler-artifact":
                files = []
                for filename in message["filenames"]:
                    path, relative = blackchpok_inside(root, filename)
                    if path.is_file():
                        files.append({"path": relative, "bytes": path.stat().st_size,
                                      "sha256": blackchpok_digest(path)})
                    elif not path.is_dir():
                        raise ValueError("Invalid compiler artifact")
                records.append({"name": name, "version": version, "kind": message["target"]["kind"],
                                "target_name": message["target"]["name"], "features": message["features"],
                                "test": message["profile"]["test"], "files": files})
                if name == BLACKCHPOK_PROBE and message["profile"]["test"] and message["executable"]:
                    if executable is not None or not message["fresh"]:
                        raise ValueError("Expected one unchanged release-test executable")
                    executable, _ = blackchpok_inside(root, message["executable"])
            else:
                directory, relative = blackchpok_inside(root, message["out_dir"])
                scripts.append({"name": name, "version": version, "out_dir": relative,
                                "linked_libs": message["linked_libs"], "linked_paths": message["linked_paths"]})
                if name == "aws-lc-sys" and version == "0.48.0":
                    native_dirs.add(directory)
    if not finished or executable is None or len(native_dirs) != 1:
        raise ValueError("Incomplete build or native provider evidence")
    names = {item["name"] for item in records}
    if not {BLACKCHPOK_PROBE, "rustls", "aws-lc-rs", "aws-lc-sys"}.issubset(names):
        raise ValueError("Missing expected compiled package")
    tools = Path(sysroot) / "lib" / "rustlib" / target / "bin"
    suffix = ".exe" if sys.platform == "win32" else ""
    ar = tools / ("llvm-ar" + suffix)
    objdump = tools / ("llvm-objdump" + suffix)
    archives = []
    for directory in native_dirs:
        for path in sorted(directory.rglob("*")):
            if path.suffix.lower() not in (".a", ".lib") or not path.is_file():
                continue
            if len(archives) >= 64:
                raise ValueError("Too many native archives")
            path, relative = blackchpok_inside(root, path)
            members = blackchpok_inspect(ar, ["t"], path).splitlines()
            if not members or len(members) > 20000:
                raise ValueError("Unexpected native archive member count")
            archives.append({"path": relative, "bytes": path.stat().st_size,
                             "sha256": blackchpok_digest(path), "members": members})
    if not archives:
        raise ValueError("No native AWS-LC archive found")
    output.mkdir(parents=True, exist_ok=False)
    (output / "blackchpok_executable_headers.txt").write_text(
        blackchpok_inspect(objdump, ["-p"], executable), encoding="utf-8")
    _, relative = blackchpok_inside(root, executable)
    report = {
        "format": 1, "status": "compiled-evidence-not-release-acceptance",
        "source_revision": revision, "target": target, "profile": "release-test",
        "executable": {"path": relative, "bytes": executable.stat().st_size,
                       "sha256": blackchpok_digest(executable)},
        "compiler_artifacts": records, "build_scripts": scripts,
        "aws_lc_archives": archives,
    }
    (output / "blackchpok_build_evidence.json").write_text(
        json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(f"BlackChpok build evidence: {len(records)} compiler artifacts, "
          f"{len(scripts)} build scripts, {len(archives)} AWS-LC archives")


def blackchpok_main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--metadata", type=Path, required=True)
    parser.add_argument("--messages", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--sysroot", required=True)
    parser.add_argument("--target", required=True)
    parser.add_argument("--revision", required=True)
    args = parser.parse_args()
    with args.messages.open(encoding="utf-8") as stream:
        blackchpok_collect(json.loads(args.metadata.read_text(encoding="utf-8")),
                           (json.loads(line) for line in stream if line.strip()),
                           args.output, args.sysroot, args.target, args.revision)


if __name__ == "__main__":
    blackchpok_main()
