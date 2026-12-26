#!/usr/bin/env python3
# First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
# BLACKCHPOK_AI: MODULE=BLACKCHPOK-AUDIT-CANDIDATE; STATE=IMPLEMENTED_UNVERIFIED
# PURPOSE: fail-closed exact registry identity, checksum and yank checks for CI.
# HANDOFF: docs/blackchpok_handoff.md
import argparse
import concurrent.futures
import json
from pathlib import Path
import re
import tomllib
import urllib.request

BLACKCHPOK_SOURCE = "registry+https://github.com/rust-lang/crates.io-index"
BLACKCHPOK_INDEX = "https://index.crates.io/"
BLACKCHPOK_MAX_INDEX_BYTES = 16 * 1024 * 1024


def blackchpok_index_path(name):
    if not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", name):
        raise ValueError("Invalid crate name")
    name = name.lower()
    if len(name) <= 2:
        return f"{len(name)}/{name}"
    if len(name) == 3:
        return f"3/{name[0]}/{name}"
    return f"{name[:2]}/{name[2:4]}/{name}"


def blackchpok_verify_record(package, records):
    matches = [record for record in records if record.get("vers") == package["version"]]
    if len(matches) != 1:
        raise ValueError("Missing or ambiguous exact registry version")
    record = matches[0]
    if record.get("name") != package["name"] or record.get("cksum") != package["checksum"]:
        raise ValueError("Registry identity or checksum mismatch")
    if record.get("yanked") is not False:
        raise ValueError("Registry package is yanked or has unknown yank status")


def blackchpok_read_index(name):
    url = BLACKCHPOK_INDEX + blackchpok_index_path(name)
    request = urllib.request.Request(url, headers={
        "User-Agent": "BlackChpok-CI-Audit-Candidate/1",
        "Accept": "text/plain", "Cache-Control": "no-cache",
    })
    with urllib.request.urlopen(request, timeout=20) as response:
        if response.status != 200 or response.geturl() != url:
            raise ValueError("Unexpected registry response or redirect")
        data = response.read(BLACKCHPOK_MAX_INDEX_BYTES + 1)
    if len(data) > BLACKCHPOK_MAX_INDEX_BYTES:
        raise ValueError("Registry response exceeds bound")
    return [json.loads(line) for line in data.splitlines() if line.strip()]


def blackchpok_check_lock(path, allowed_local):
    packages = tomllib.loads(path.read_text(encoding="utf-8"))["package"]
    if not 0 < len(packages) <= 1000:
        raise ValueError("Unexpected package count")
    identities = set()
    local = set()
    by_name = {}
    for package in packages:
        name, version = package["name"], package["version"]
        identity = name, version, package.get("source")
        if identity in identities:
            raise ValueError("Duplicate lock identity")
        identities.add(identity)
        if package.get("source") is None:
            local.add(name)
            continue
        if package["source"] != BLACKCHPOK_SOURCE:
            raise ValueError("Unsupported registry source")
        if not re.fullmatch(r"[0-9a-f]{64}", package.get("checksum", "")):
            raise ValueError("Missing exact lock checksum")
        blackchpok_index_path(name)
        by_name.setdefault(name, []).append(package)
    if local != set(allowed_local):
        raise ValueError("Unexpected local package identities")
    if not by_name:
        raise ValueError("No registry packages to audit")

    def blackchpok_check_name(item):
        name, versions = item
        try:
            records = blackchpok_read_index(name)
            for package in versions:
                blackchpok_verify_record(package, records)
            return len(versions)
        except (ValueError, OSError, KeyError) as error:
            raise ValueError(f"{name}: {error}") from error

    with concurrent.futures.ThreadPoolExecutor(max_workers=6) as executor:
        checked = sum(executor.map(blackchpok_check_name, sorted(by_name.items())))
    print(f"BlackChpok candidate registry verification: {checked} exact non-yanked packages")


def blackchpok_self_test():
    assert blackchpok_index_path("x") == "1/x"
    assert blackchpok_index_path("ab") == "2/ab"
    assert blackchpok_index_path("AbC") == "3/a/abc"
    assert blackchpok_index_path("serde") == "se/rd/serde"
    package = {"name": "fixture", "version": "1.0.0", "checksum": "a" * 64}
    valid = {"name": "fixture", "vers": "1.0.0", "cksum": "a" * 64, "yanked": False}
    blackchpok_verify_record(package, [valid])
    for records in [[], [valid, valid], [{**valid, "yanked": True}],
                    [{**valid, "yanked": None}], [{**valid, "cksum": "b" * 64}],
                    [{**valid, "name": "other"}]]:
        try:
            blackchpok_verify_record(package, records)
        except ValueError:
            pass
        else:
            raise AssertionError("Invalid registry record accepted")
    print("BlackChpok candidate registry self-test passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--lock", type=Path)
    parser.add_argument("--local", action="append", default=[])
    args = parser.parse_args()
    if args.self_test:
        blackchpok_self_test()
    elif args.lock is not None:
        blackchpok_check_lock(args.lock, args.local)
    else:
        parser.error("--lock is required")
