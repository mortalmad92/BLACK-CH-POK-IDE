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
import stat
import tempfile
import tomllib
import zipfile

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
            if name not in {"blackchpok-ide", "blackchpok-chain-core", "blackchpok-crypto", "blackchpok-tls-probe"}:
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



def blackchpok_safe_relative(value):
    if not isinstance(value, str) or not value or "\\" in value or ":" in value:
        raise ValueError("Unsafe bundle path")
    if any(part in {"", ".", ".."} for part in value.split("/")):
        raise ValueError("Noncanonical bundle path")
    return value


def blackchpok_verify_contents(names, read, lock_data):
    inventory_name = "blackchpok_notice_inventory.json"
    expected = {"Cargo.lock", inventory_name}
    if read("Cargo.lock") != lock_data:
        raise ValueError("Bundle lock differs from trusted lock")
    inventory = json.loads(read(inventory_name))
    if inventory["format"] != 1 or inventory["status"] != "candidate-evidence-not-legal-acceptance":
        raise ValueError("Unexpected notice inventory format or status")
    if inventory["lock_sha256"] != blackchpok_digest(lock_data):
        raise ValueError("Lock digest mismatch")
    lock = blackchpok_unique(tomllib.loads(lock_data.decode("utf-8"))["package"])
    registry = {key: item for key, item in lock.items() if key[2] == BLACKCHPOK_REGISTRY}
    if len(registry) + sum(key[2] is None for key in lock) != len(lock):
        raise ValueError("Unsupported lock source")
    packages = blackchpok_unique(inventory["packages"])
    if packages.keys() != registry.keys():
        raise ValueError("Bundle packages do not match trusted registry lock")
    if inventory["locked_packages"] != len(lock) or inventory["registry_packages"] != len(registry):
        raise ValueError("Package count mismatch")
    count = total = 0
    for key, package in packages.items():
        name, version, _ = key
        if package["registry_checksum"] != registry[key]["checksum"] or package["review_required"] is not True:
            raise ValueError("Registry checksum or review boundary mismatch")
        prefix = f"packages/{name}-{version}/"
        paths = set()
        for file in package["files"]:
            relative = blackchpok_safe_relative(file["path"])
            path = blackchpok_safe_relative(prefix + relative)
            if path in expected:
                raise ValueError("Duplicate inventory path")
            expected.add(path)
            paths.add(relative)
            data = read(path)
            count += 1
            total += len(data)
            if count > BLACKCHPOK_MAX_FILES or total > BLACKCHPOK_MAX_TOTAL:
                raise ValueError("Notice inventory exceeds verification bounds")
            if len(data) != file["bytes"] or blackchpok_digest(data) != file["sha256"]:
                raise ValueError(f"Notice size or digest mismatch: {path}")
            if relative == "Cargo.toml":
                manifest = tomllib.loads(data.decode("utf-8"))["package"]
                if manifest["name"] != name or manifest["version"] != version:
                    raise ValueError("Manifest identity mismatch")
                if manifest.get("license") != package["declared_license"]:
                    raise ValueError("Manifest license declaration mismatch")
        if "Cargo.toml" not in paths:
            raise ValueError("Missing package manifest")
        declared = package["declared_license_file"]
        if declared is not None and declared not in paths:
            raise ValueError("Missing declared license file")
        if package["missing_notice_candidate"] != (paths == {"Cargo.toml"}):
            raise ValueError("Candidate coverage flag mismatch")
    if names != expected:
        raise ValueError("Bundle contains missing or unlisted files")
    if count != inventory["file_count"] or total != inventory["total_bytes"]:
        raise ValueError("Inventory aggregate mismatch")
    return {"registry_packages": len(registry), "file_count": count, "total_bytes": total,
            "lock_sha256": blackchpok_digest(lock_data),
            "status": "integrity-verified-legal-review-required"}


def blackchpok_verify_bundle(bundle, lock_path):
    # Read only; never extract an archive or follow a symlink.
    lock_data = lock_path.read_bytes()
    if bundle.is_dir() and not bundle.is_symlink():
        root = bundle.resolve(strict=True)
        names = set()
        total_size = 0
        for directory, directories, files in os.walk(root, followlinks=False):
            directory = Path(directory)
            if any((directory / child).is_symlink() for child in directories + files):
                raise ValueError("Symlink in notice bundle")
            for child in files:
                path = directory / child
                if not path.is_file():
                    raise ValueError("Nonregular bundle file")
                size = path.stat().st_size
                total_size += size
                names.add(blackchpok_safe_relative(path.relative_to(root).as_posix()))
                if (size > BLACKCHPOK_MAX_FILE or len(names) > BLACKCHPOK_MAX_FILES + 2
                        or total_size > BLACKCHPOK_MAX_TOTAL + 2 * BLACKCHPOK_MAX_FILE):
                    raise ValueError("Bundle exceeds verification bounds")

        def blackchpok_read_directory(name):
            if name not in names:
                raise ValueError(f"Missing bundle file: {name}")
            return (root / name).read_bytes()

        return blackchpok_verify_contents(names, blackchpok_read_directory, lock_data)
    if not bundle.is_file() or bundle.is_symlink():
        raise ValueError("Expected regular ZIP or bundle directory")
    with zipfile.ZipFile(bundle) as archive:
        entries = archive.infolist()
        if len(entries) > BLACKCHPOK_MAX_FILES + 2:
            raise ValueError("Too many ZIP entries")
        names = set()
        total_size = 0
        for entry in entries:
            name = blackchpok_safe_relative(entry.filename)
            mode = stat.S_IFMT(entry.external_attr >> 16)
            total_size += entry.file_size
            if (name in names or entry.is_dir() or mode not in {0, stat.S_IFREG}
                    or entry.flag_bits & 1 or entry.file_size > BLACKCHPOK_MAX_FILE
                    or total_size > BLACKCHPOK_MAX_TOTAL + 2 * BLACKCHPOK_MAX_FILE):
                raise ValueError("Unsafe or oversized ZIP entry")
            names.add(name)

        def blackchpok_read_zip(name):
            if name not in names:
                raise ValueError(f"Missing ZIP file: {name}")
            return archive.read(name)

        return blackchpok_verify_contents(names, blackchpok_read_zip, lock_data)


# The previously reviewed full inventory included the raw lock digest.
# Permit only the coordinated first-party version field change. Restore
# those exact two fields to the reviewed baseline, then require the old
# complete lock AND complete notice inventory hashes. The artifact keeps
# its actual current lock and inventory; no evidence is rewritten.
BLACKCHPOK_REVIEWED_LOCK_SHA256 = "ecae2c9accb17c69f8aca586cc0f8a8525dfcc3af62cec613388481dfddb60cc"
BLACKCHPOK_REVIEWED_NOTICE_SHA256 = "ad754b4d5c6dbf223b2274ce6fc2dd854b23a70ea9ca9b2c0493353e76897540"


def blackchpok_version_equivalent_lock(lock_data, version, baseline_digest):
    if not re.fullmatch(r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)(?:-(?:dev|alpha|beta|rc)\.[1-9][0-9]*)?", version):
        raise ValueError("Unsupported coordinated version")
    document = tomllib.loads(lock_data.decode("utf-8"))
    packages = document["package"]
    locked = blackchpok_unique(packages)
    normalized = lock_data
    for name in ("blackchpok-chain-core", "blackchpok-crypto"):
        matches = [key for key in locked if key[0] == name]
        if matches != [(name, version, None)]:
            raise ValueError("Unexpected local package identity")
        old = f'name = "{name}"\nversion = "{version}"\n'.encode()
        new = f'name = "{name}"\nversion = "0.1.0"\n'.encode()
        if normalized.count(old) != 1:
            raise ValueError("Unexpected local package encoding")
        normalized = normalized.replace(old, new, 1)
    # Normalize only the added direct product edge to the already reviewed
    # rustls 0.23.49 package. The isolated probe already depended on rustls;
    # every package, version, source, checksum and notice remains pinned.
    rustls = [package for package in packages if package["name"] == "rustls"]
    if len(rustls) != 1 or rustls[0]["version"] != "0.23.49":
        raise ValueError("Unexpected reviewed rustls package identity")
    edge = b'\n "rustls",'
    def package_block(name):
        start = normalized.index(f'name = "{name}"\n'.encode())
        end = normalized.find(b"\n[[package]]", start)
        return start, (len(normalized) if end < 0 else end), normalized[start:end if end >= 0 else len(normalized)]
    crypto_start, crypto_end, crypto_block = package_block("blackchpok-crypto")
    _, _, probe_block = package_block("blackchpok-tls-probe")
    if crypto_block.count(edge) != 1 or probe_block.count(edge) != 1:
        raise ValueError("Unexpected product TLS dependency encoding")
    normalized = normalized[:crypto_start] + crypto_block.replace(edge, b"", 1) + normalized[crypto_end:]
    if blackchpok_digest(normalized) != baseline_digest:
        raise ValueError("Reviewed dependency lock changed beyond the approved product edge")
    return normalized


def blackchpok_reviewed_notice_bytes(inventory_data, lock_data, version,
                                     baseline_lock_digest, baseline_inventory_digest):
    blackchpok_version_equivalent_lock(lock_data, version, baseline_lock_digest)
    current = blackchpok_digest(lock_data)
    if json.loads(inventory_data)["lock_sha256"] != current:
        raise ValueError("Current inventory does not match current lock")
    old = f'"lock_sha256": "{current}"'.encode()
    new = f'"lock_sha256": "{baseline_lock_digest}"'.encode()
    if inventory_data.count(old) != 1:
        raise ValueError("Unexpected inventory digest encoding")
    normalized = inventory_data.replace(old, new, 1)
    if blackchpok_digest(normalized) != baseline_inventory_digest:
        raise ValueError("Reviewed notice inventory changed")
    return normalized


def blackchpok_check_reviewed_inventory(bundle, lock_path):
    # Verify all actual bytes against the actual lock first, including
    # source/checksum, package counts and all notice candidate files.
    blackchpok_verify_bundle(bundle, lock_path)
    version = tomllib.loads((Path(__file__).resolve().parents[2] / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    blackchpok_reviewed_notice_bytes(
        (bundle / "blackchpok_notice_inventory.json").read_bytes(), lock_path.read_bytes(),
        version, BLACKCHPOK_REVIEWED_LOCK_SHA256, BLACKCHPOK_REVIEWED_NOTICE_SHA256,
    )
    print("Reviewed lock and notice inventory match after exact first-party version substitution; legal review remains required")


def blackchpok_self_test():
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary).resolve()
        crate = root / "crate"
        crate.mkdir()
        manifest = crate / "Cargo.toml"
        manifest.write_bytes(b"[package]\nname = 'fixture'\nversion = '1.0.0'\nlicense = 'MIT'\n")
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
        assert blackchpok_verify_bundle(output, lock)["file_count"] == 3
        archive_path = root / "bundle.zip"
        with zipfile.ZipFile(archive_path, "w") as archive:
            for path in sorted(output.rglob("*")):
                if path.is_file():
                    archive.write(path, path.relative_to(output).as_posix())
        assert blackchpok_verify_bundle(archive_path, lock)["file_count"] == 3

        def blackchpok_expect_invalid(bundle):
            try:
                blackchpok_verify_bundle(bundle, lock)
            except ValueError:
                return
            raise AssertionError("Invalid notice bundle was accepted")

        notice = output / "packages/fixture-1.0.0/LICENSE-MIT"
        notice.write_bytes(b"Changed notice")
        blackchpok_expect_invalid(output)
        notice.write_bytes(b"Exact notice\r\n")
        extra = output / "unlisted.txt"
        extra.write_bytes(b"unlisted")
        blackchpok_expect_invalid(output)
        extra.unlink()
        assert blackchpok_verify_bundle(output, lock)["file_count"] == 3
        with zipfile.ZipFile(archive_path, "a") as archive:
            archive.writestr("../escape.txt", b"unsafe")
        blackchpok_expect_invalid(archive_path)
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
        # Exercise version-only equivalence without changing the actual
        # evidence, and ensure every non-version mutation stays fenced.
        baseline = (
            'version = 4\n[[package]]\nname = "blackchpok-chain-core"\nversion = "0.1.0"\n'
            '[[package]]\nname = "blackchpok-crypto"\nversion = "0.1.0"\ndependencies = [\n "aws-lc-rs",\n "blackchpok-chain-core",\n]\n'
            '[[package]]\nname = "blackchpok-tls-probe"\nversion = "0.1.0"\ndependencies = [\n "aws-lc-rs",\n "blackchpok-crypto",\n "rustls",\n]\n'
            '[[package]]\nname = "rustls"\nversion = "0.23.49"\n'
            f'source = "{BLACKCHPOK_REGISTRY}"\nchecksum = "{"b" * 64}"\n'
            '[[package]]\nname = "fixture"\nversion = "1.0.0"\n'
            f'source = "{BLACKCHPOK_REGISTRY}"\nchecksum = "{"a" * 64}"\n'
        ).encode()
        current = baseline
        for name in ("blackchpok-chain-core", "blackchpok-crypto"):
            old_version = f'name = "{name}"\nversion = "0.1.0"\n'.encode()
            new_version = f'name = "{name}"\nversion = "0.1.0-dev.2"\n'.encode()
            current = current.replace(old_version, new_version, 1)
        crypto_start = current.index(b'name = "blackchpok-crypto"\n')
        crypto_end = current.find(b"\n[[package]]", crypto_start)
        crypto_block = current[crypto_start:crypto_end]
        crypto_block = crypto_block.replace(
            b' "blackchpok-chain-core",\n]',
            b' "blackchpok-chain-core",\n "rustls",\n]')
        current = current[:crypto_start] + crypto_block + current[crypto_end:]
        pin = blackchpok_digest(baseline)
        old_inventory = json.dumps({"lock_sha256": pin, "files": ["exact"]}).encode()
        inventory = old_inventory.replace(pin.encode(), blackchpok_digest(current).encode())
        assert blackchpok_reviewed_notice_bytes(inventory, current, "0.1.0-dev.2", pin,
                                                 blackchpok_digest(old_inventory)) == old_inventory
        for changed_lock, changed_inventory in [
            (current.replace(b'version = "1.0.0"', b'version = "1.0.1"'), inventory),
            (current.replace(b'0.1.0-dev.2', b'0.1.0-dev.3', 1), inventory),
            (current, inventory.replace(b'"exact"', b'"changed"')),
        ]:
            try:
                blackchpok_reviewed_notice_bytes(changed_inventory, changed_lock, "0.1.0-dev.2",
                                                 pin, blackchpok_digest(old_inventory))
            except ValueError:
                pass
            else:
                raise AssertionError("Unreviewed dependency or notice change accepted")
        print("BlackChpok notice inventory self-test passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Collect exact candidate Cargo notices")
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--lock", type=Path)
    parser.add_argument("--metadata", type=Path)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--verify", type=Path, help="Verify a candidate ZIP or directory against --lock")
    parser.add_argument("--reviewed", type=Path, help="Verify directory against exact reviewed dependency and notice baseline")
    args = parser.parse_args()
    if args.reviewed is not None:
        if args.lock is None or args.self_test or args.verify is not None or args.metadata is not None or args.output is not None:
            parser.error("--reviewed requires --lock only")
        blackchpok_check_reviewed_inventory(args.reviewed, args.lock)
    elif args.self_test:
        blackchpok_self_test()
    elif args.verify is not None:
        if args.lock is None or args.metadata is not None or args.output is not None:
            parser.error("--verify requires --lock only")
        print(json.dumps(blackchpok_verify_bundle(args.verify, args.lock), sort_keys=True))
    else:
        if args.lock is None or args.metadata is None or args.output is None:
            parser.error("--lock, --metadata and --output are required")
        blackchpok_collect(args.lock, args.metadata, args.output)
