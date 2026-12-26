#!/usr/bin/env python3
# First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
# BLACKCHPOK_AI: MODULE=BLACKCHPOK-TLS-PROBE-NOTICE-INVENTORY; STATE=IMPLEMENTED_UNVERIFIED
# PURPOSE: collect byte-exact candidate redistribution notices for the retained lock.
# INVARIANT: exact lock/metadata identity match; no dependency code execution here.
# BOUNDARY: CI-only evidence collection; not a legal or production acceptance gate.
# HANDOFF: docs/blackchpok_handoff.md
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import tempfile
import tomllib

BLACKCHPOK_REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"
BLACKCHPOK_NOTICE = re.compile(
    r"^(?:licen[cs]es?|copying|copyright|notices?|attribution|third[-_ ]?party|"
    r"patents|unlicense|legal|authors)(?:$|[-_. ])", re.IGNORECASE
)
BLACKCHPOK_MAX_FILE = 32 * 1024 * 1024
BLACKCHPOK_MAX_TOTAL = 128 * 1024 * 1024
BLACKCHPOK_MAX_FILES = 10000


def blackchpok_digest(data):
    return hashlib.sha256(data).hexdigest()


def blackchpok_key(package):
    return package["name"], package["version"], package.get("source")


def blackchpok_unique(packages):
    result = {}
    for package in packages:
        key = blackchpok_key(package)
        if key in result:
            raise ValueError(f"Duplicate package identity: {key}")
        result[key] = package
    return result


def blackchpok_candidate(relative):
    return any(BLACKCHPOK_NOTICE.match(part) for part in relative.parts)


def blackchpok_declared(root, value):
    if not value:
        return None
    path = root / value
    resolved = path.resolve(strict=True)
    if not resolved.is_relative_to(root) or not resolved.is_file():
        raise ValueError("Declared license file is not a regular in-package file")
    # Keep the exact path; reject symlink traversal rather than copying
    # potentially unrelated material into the artifact.
    if path.absolute() != resolved:
        raise ValueError("Declared license file uses a noncanonical or symlink path")
    return resolved.relative_to(root)


def blackchpok_collect(lock_path, metadata_path, output):
    lock_data = lock_path.read_bytes()
    locked = blackchpok_unique(tomllib.loads(lock_data.decode("utf-8"))["package"])
    metadata = blackchpok_unique(json.loads(metadata_path.read_bytes())["packages"])
    if locked.keys() != metadata.keys():
        raise ValueError("Cargo metadata does not exactly match the retained lock")
    output.mkdir(parents=False, exist_ok=False)
    (output / "Cargo.lock").write_bytes(lock_data)
    entries = []
    total = 0
    count = 0
    for key in sorted(locked, key=lambda item: (item[0], item[1], item[2] or "")):
        name, version, source = key
        package = metadata[key]
        if source is None:
            if name not in {"blackchpok-chain-core", "blackchpok-crypto", "blackchpok-tls-probe"}:
                raise ValueError(f"Unexpected local package: {name}")
            continue
        if source != BLACKCHPOK_REGISTRY:
            raise ValueError(f"Unexpected package source: {source}")
        if not re.fullmatch(r"[A-Za-z0-9_-]+", name) or not re.fullmatch(r"[A-Za-z0-9.+-]+", version):
            raise ValueError("Unsafe package identity")
        checksum = locked[key].get("checksum", "")
        if not re.fullmatch(r"[0-9a-f]{64}", checksum):
            raise ValueError(f"Missing exact registry checksum: {name}")
        manifest = Path(package["manifest_path"]).resolve(strict=True)
        root = manifest.parent
        if manifest.name != "Cargo.toml":
            raise ValueError("Unexpected package manifest")
        # The manifest is evidence of declared terms, not a license grant.
        declared = blackchpok_declared(root, package.get("license_file"))
        candidates = {Path("Cargo.toml")}
        if declared:
            candidates.add(declared)
        skipped = []
        for directory, directories, files in os.walk(root, followlinks=False):
            directory = Path(directory)
            for child in directories[:]:
                path = directory / child
                if path.is_symlink():
                    directories.remove(child)
                    skipped.append(path.relative_to(root).as_posix())
            for child in files:
                path = directory / child
                relative = path.relative_to(root)
                if path.is_symlink():
                    skipped.append(relative.as_posix())
                elif blackchpok_candidate(relative):
                    candidates.add(relative)
        files = []
        for relative in sorted(candidates, key=lambda path: path.as_posix()):
            source_path = root / relative
            if source_path.resolve(strict=True) != source_path or not source_path.is_file():
                raise ValueError(f"Unsafe notice candidate: {name}/{relative}")
            if source_path.stat().st_size > BLACKCHPOK_MAX_FILE:
                raise ValueError("Notice file exceeds collection bound")
            data = source_path.read_bytes()
            total += len(data)
            count += 1
            if len(data) > BLACKCHPOK_MAX_FILE or total > BLACKCHPOK_MAX_TOTAL or count > BLACKCHPOK_MAX_FILES:
                raise ValueError("Notice bundle exceeds collection bound")
            destination = output / "packages" / f"{name}-{version}" / relative
            destination.parent.mkdir(parents=True, exist_ok=True)
            destination.write_bytes(data)
            files.append({"path": relative.as_posix(), "bytes": len(data),
                          "sha256": blackchpok_digest(data)})
        entries.append({
            "name": name, "version": version, "source": source,
            "registry_checksum": checksum,
            "declared_license": package.get("license"),
            "declared_license_file": declared.as_posix() if declared else None,
            "files": files, "skipped_symlinks": sorted(skipped),
            "missing_notice_candidate": not any(item["path"] != "Cargo.toml" for item in files),
            "review_required": True,
        })
    result = {
        "format": 1, "status": "candidate-evidence-not-legal-acceptance",
        "lock_sha256": blackchpok_digest(lock_data), "locked_packages": len(locked),
        "registry_packages": len(entries), "file_count": count, "total_bytes": total,
        "packages": entries,
    }
    (output / "blackchpok_notice_inventory.json").write_text(
        json.dumps(result, sort_keys=True, indent=2) + "\n", encoding="utf-8"
    )
    print(json.dumps({
        "lock_sha256": result["lock_sha256"], "locked_packages": len(locked),
        "registry_packages": len(entries), "file_count": count, "total_bytes": total,
        "missing_notice_candidates": [
            f"{entry['name']}-{entry['version']}" for entry in entries if entry["missing_notice_candidate"]
        ],
        "packages_with_skipped_symlinks": [
            f"{entry['name']}-{entry['version']}" for entry in entries if entry["skipped_symlinks"]
        ],
    }, sort_keys=True))
    return result


def blackchpok_self_test():
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary).resolve()
        crate = root / "crate"
        crate.mkdir()
        manifest = crate / "Cargo.toml"
        manifest.write_bytes(b"[package]\nname = 'fixture'\n")
        (crate / "LICENSE-MIT").write_bytes(b"Exact notice\r\n")
        (crate / "licenses").mkdir()
        (crate / "licenses" / "nested.txt").write_bytes(b"Nested notice")
        (crate / "ignored.txt").write_bytes(b"not a notice")
        (crate / "outside-link").symlink_to(root / "not-present")
        lock = root / "Cargo.lock"
        lock.write_text(
            'version = 4\n[[package]]\nname = "fixture"\nversion = "1.0.0"\n'
            f'source = "{BLACKCHPOK_REGISTRY}"\nchecksum = "{"a" * 64}"\n',
            encoding="utf-8",
        )
        package = {"name": "fixture", "version": "1.0.0", "source": BLACKCHPOK_REGISTRY,
                   "manifest_path": str(manifest), "license": "MIT", "license_file": "LICENSE-MIT"}
        metadata = root / "metadata.json"
        metadata.write_text(json.dumps({"packages": [package]}), encoding="utf-8")
        output = root / "out"
        result = blackchpok_collect(lock, metadata, output)
        assert result["registry_packages"] == 1
        entry = result["packages"][0]
        assert entry["skipped_symlinks"] == ["outside-link"]
        assert not entry["missing_notice_candidate"]
        assert {file["path"] for file in entry["files"]} == {
            "Cargo.toml", "LICENSE-MIT", "licenses/nested.txt",
        }
        assert (output / "packages/fixture-1.0.0/LICENSE-MIT").read_bytes() == b"Exact notice\r\n"
        assert entry["files"][1]["sha256"] == blackchpok_digest(b"Exact notice\r\n")
        for changed in [
            {**package, "version": "1.0.1"},
            {**package, "license_file": "../Cargo.lock"},
        ]:
            metadata.write_text(json.dumps({"packages": [changed]}), encoding="utf-8")
            # Each failure gets its own new output directory; no overwrites.
            invalid = root / ("invalid-" + changed["version"] + str(changed["license_file"] is not None))
            try:
                blackchpok_collect(lock, metadata, invalid)
            except ValueError:
                pass
            else:
                raise AssertionError("Invalid inventory input was accepted")
        print("BlackChpok notice inventory self-test passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Collect exact candidate Cargo notices")
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--lock", type=Path)
    parser.add_argument("--metadata", type=Path)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    if args.self_test:
        blackchpok_self_test()
    else:
        if args.lock is None or args.metadata is None or args.output is None:
            parser.error("--lock, --metadata and --output are required")
        blackchpok_collect(args.lock, args.metadata, args.output)
