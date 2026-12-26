#!/usr/bin/env python3
# First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
# BLACKCHPOK_AI: MODULE=BLACKCHPOK-BUILD-EVIDENCE; STATE=IMPLEMENTED_UNVERIFIED
# PURPOSE: capture actual isolated release-test build artifacts and native link evidence.
# BOUNDARY: CI-only inventory; not proof of linked object inclusion or legal acceptance.
# HANDOFF: docs/blackchpok_handoff.md
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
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


def blackchpok_reconcile_map(target, map_bytes, archives):
    # Exact native archive member names, never Rust wrapper symbols.
    known = {member.encode("ascii") for archive in archives for member in archive["members"]}
    reported, positive, discarded = set(), set(), set()
    native = re.compile(rb"libaws_lc_sys-[0-9a-f]+\.rlib\(([^()]+)\)")
    state = None
    ids = {}
    markers = set()
    for line in map_bytes.splitlines():
        if target.endswith("-unknown-linux-gnu"):
            if line == b"Discarded input sections":
                state = "discarded"
                markers.add(state)
            elif line == b"Linker script and memory map":
                state = "mapped"
                markers.add(state)
            elif line == b"Memory Configuration":
                state = None
            match = native.search(line)
            if not match or match[1] not in known:
                continue
            member = match[1]
            reported.add(member)
            if state == "discarded":
                discarded.add(member)
            elif state == "mapped":
                address = re.search(rb"\b(0x[0-9a-fA-F]+)\s+(0x[0-9a-fA-F]+)\s+\S", line[:match.start()])
                # A positive mapped address and length is evidence, not
                # proof of a loadable or reachable instruction.
                if address and all(int(x, 16) > 0 for x in address.groups()):
                    positive.add(member)
        elif target.endswith("-apple-darwin"):
            if line in (b"# Object files:", b"# Symbols:", b"# Dead Stripped Symbols:"):
                state = line
                markers.add(state)
            elif line.startswith(b"# Sections:"):
                state = None
            elif state == b"# Object files:":
                index = re.match(rb"\[\s*(\d+)\]", line)
                member = native.search(line)
                if index and member and member[1] in known:
                    ids[int(index[1])] = member[1]
                    reported.add(member[1])
            elif state in (b"# Symbols:", b"# Dead Stripped Symbols:"):
                sym = re.match(rb"(0x[0-9a-fA-F]+|<<dead>>)\s+(0x[0-9a-fA-F]+)\s+\[\s*(\d+)\]", line)
                if sym and int(sym[3]) in ids:
                    member = ids[int(sym[3])]
                    if state == b"# Dead Stripped Symbols:" and sym[1] == b"<<dead>>":
                        discarded.add(member)
                    elif state == b"# Symbols:" and sym[1] != b"<<dead>>" and int(sym[1], 16) > 0 and int(sym[2], 16) > 0:
                        positive.add(member)
        elif target.endswith("-pc-windows-msvc"):
            if b"Publics by Value" in line and b"Lib:Object" in line:
                state = "public"
                markers.add(state)
            elif line.strip() == b"Static symbols":
                state = "static"
                markers.add(state)
            if state in ("public", "static"):
                match = re.search(rb"\blibaws_lc_sys-[0-9a-f]+:([^\s]+)\s*$", line)
                address = re.match(rb"\s*([0-9a-fA-F]{4}):[0-9a-fA-F]+\s+", line)
                if match and match[1] in known and address and int(address[1], 16) > 0:
                    reported.add(match[1])
                    positive.add(match[1])
        else:
            raise ValueError("Unsupported native linker target")
    required = ({"discarded", "mapped"} if target.endswith("-unknown-linux-gnu") else
                {b"# Object files:", b"# Symbols:", b"# Dead Stripped Symbols:"}
                if target.endswith("-apple-darwin") else {"public", "static"})
    if not required <= markers or not positive:
        raise ValueError("Missing expected linker map sections or native evidence")

    def blackchpok_names(items):
        return sorted(x.decode("ascii") for x in items)

    return {
        "archive_member_count": len(known),
        "reported": blackchpok_names(reported),
        "positive_evidence": blackchpok_names(positive),
        "discarded_evidence": blackchpok_names(discarded) if not target.endswith("-pc-windows-msvc") else None,
        "reported_without_positive_evidence": blackchpok_names(reported - positive),
        "not_reported": blackchpok_names(known - reported),
        "scope": "conservative linker evidence; absence is not exclusion proof; not source or legal acceptance",
    }


def blackchpok_collect(metadata, messages, output, sysroot, target, revision, link_map=None):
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
    if link_map is not None:
        # Preserve raw linker evidence; a reference is not proof that every
        # referenced section survived dead stripping or identical-code folding.
        if not link_map.is_file() or not 0 < link_map.stat().st_size <= 64 * 1024 * 1024:
            raise ValueError("Missing, empty or oversized linker map")
        map_bytes = link_map.read_bytes()
        # Search ASCII identifiers without assuming the platform's map encoding.
        references = sum(
            b"aws_lc_sys" in line.lower() or b"aws_lc_0_48_0" in line.lower()
            for line in map_bytes.splitlines()
        )
        if not references:
            raise ValueError("No AWS-LC references in linker map")
        destination = output / "blackchpok_release_link.map"
        shutil.copyfile(link_map, destination)
        digest = blackchpok_digest(link_map)
        if blackchpok_digest(destination) != digest:
            raise ValueError("Linker map changed during collection")
        report["link_map"] = {
            "path": destination.name, "bytes": len(map_bytes), "sha256": digest,
            "aws_lc_reference_lines": references,
            "scope": "linker-reported-references-not-exact-live-section-inventory",
        }
        report["native_member_evidence"] = blackchpok_reconcile_map(target, map_bytes, archives)
    (output / "blackchpok_build_evidence.json").write_text(
        json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(f"BlackChpok build evidence: {len(records)} compiler artifacts, "
          f"{len(scripts)} build scripts, {len(archives)} AWS-LC archives")


def blackchpok_map_flag(target, path):
    if target.endswith("-pc-windows-msvc"):
        return f"-Clink-arg=/MAP:{path}"
    if "," in str(path):
        raise ValueError("Comma in linker map path")
    if target.endswith("-apple-darwin"):
        return f"-Clink-arg=-Wl,-map,{path}"
    if target.endswith("-unknown-linux-gnu"):
        return f"-Clink-arg=-Wl,-Map,{path}"
    raise ValueError("Unsupported native linker target")


def blackchpok_messages(path):
    if not 0 < path.stat().st_size <= 16 * 1024 * 1024:
        raise ValueError("Missing or oversized Cargo message evidence")
    with path.open(encoding="utf-8") as stream:
        return [json.loads(line) for line in stream if line.strip()]


def blackchpok_test_executable(messages, root):
    candidates = [m for m in messages if m["reason"] == "compiler-artifact"
                  and m["target"]["name"] == "blackchpok_tls_probe"
                  and m["profile"]["test"] and m["executable"]]
    if len(candidates) != 1:
        raise ValueError("Expected exactly one probe test executable")
    executable, _ = blackchpok_inside(root, candidates[0]["executable"])
    return executable


def blackchpok_capture_release(args):
    # Separate target directory prevents a previous map or binary from
    # satisfying this evidence gate. No build-script linker flags: an
    # explicit native target restricts Cargo RUSTFLAGS to target artifacts.
    work = args.work.resolve()
    work.mkdir(parents=True, exist_ok=False)
    root = work / "target"
    link_map = work / "blackchpok_release_link.map"
    env = os.environ.copy()
    if env.get("RUSTFLAGS") or env.get("CARGO_ENCODED_RUSTFLAGS"):
        raise ValueError("Unexpected pre-existing Rust flags")
    env["CARGO_TARGET_DIR"] = str(root)
    env["CARGO_ENCODED_RUSTFLAGS"] = blackchpok_map_flag(args.target, link_map)
    cargo = ["cargo", "+" + args.toolchain]
    command = cargo + ["test", "--locked", "--offline", "--release", "--target", args.target]
    first = work / "blackchpok_initial_messages.jsonl"
    with first.open("wb") as stream:
        subprocess.run(command + ["--no-run", "--message-format=json"],
                       env=env, stdout=stream, check=True, timeout=900)
    executable = blackchpok_test_executable(blackchpok_messages(first), root.resolve(strict=True))
    if not link_map.is_file() or not 0 < link_map.stat().st_size <= 64 * 1024 * 1024:
        raise ValueError("Fresh native link map was not generated")
    binary_digest = blackchpok_digest(executable)
    map_digest = blackchpok_digest(link_map)
    # Retain ordinary Cargo test execution, including doc-test behavior.
    subprocess.run(command, env=env, check=True, timeout=300)
    second = work / "blackchpok_verified_messages.jsonl"
    with second.open("wb") as stream:
        subprocess.run(command + ["--no-run", "--message-format=json"],
                       env=env, stdout=stream, check=True, timeout=120)
    messages = blackchpok_messages(second)
    if blackchpok_test_executable(messages, root.resolve(strict=True)) != executable:
        raise ValueError("Test executable identity changed")
    if blackchpok_digest(executable) != binary_digest or blackchpok_digest(link_map) != map_digest:
        raise ValueError("Test executable or link map changed after compilation")
    metadata = json.loads(subprocess.check_output(
        cargo + ["metadata", "--locked", "--offline", "--format-version", "1"],
        env=env, timeout=120))
    if Path(metadata["target_directory"]).resolve(strict=True) != root.resolve(strict=True):
        raise ValueError("Unexpected target directory")
    sysroot = subprocess.check_output(
        ["rustc", "+" + args.toolchain, "--print", "sysroot"], timeout=30
    ).decode("utf-8").strip()
    blackchpok_collect(metadata, messages, args.output, sysroot, args.target,
                       args.revision, link_map)
    print("BlackChpok tested executable and native linker map identity verified")


def blackchpok_main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--metadata", type=Path)
    parser.add_argument("--messages", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--sysroot")
    parser.add_argument("--target", required=True)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--capture-release", action="store_true")
    parser.add_argument("--work", type=Path)
    parser.add_argument("--toolchain")
    args = parser.parse_args()
    if args.capture_release:
        if not args.work or not args.toolchain:
            parser.error("--capture-release requires --work and --toolchain")
        blackchpok_capture_release(args)
    else:
        if not args.metadata or not args.messages or not args.sysroot:
            parser.error("Direct collection requires --metadata, --messages and --sysroot")
        blackchpok_collect(json.loads(args.metadata.read_text(encoding="utf-8")),
                           blackchpok_messages(args.messages),
                           args.output, args.sysroot, args.target, args.revision)


if __name__ == "__main__":
    blackchpok_main()
