#!/usr/bin/env python3
# First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
# BLACKCHPOK_AI: MODULE=BLACKCHPOK-TLS-PROBE-AUDIT-LOCK; STATE=IMPLEMENTED_UNVERIFIED
# PURPOSE: bound the CI-only cargo-audit lock repair to reviewed registry records.
# INVARIANT: all unrelated Cargo package records must remain identical.
# BOUNDARY: verifies Cargo-generated lock; does not generate dependency checksums.
# HANDOFF: docs/blackchpok_handoff.md
import argparse
import json
from pathlib import Path
import tomllib

BLACKCHPOK_SOURCE = "registry+https://github.com/rust-lang/crates.io-index"
# Exact records reviewed against the official crates.io index on 2026-12-26.
# Old version, old checksum, replacement version, replacement checksum.
BLACKCHPOK_REPLACEMENTS = {
    "serde": (
        "1.0.229", "4148590afebada386688f18773da617792bf2ef03ffc1e4cbd2b1d45b023e0ba",
        "1.0.230", "8437a8b4601ee770ce0c773480d21c760ee62f8fd64acfa662c4ab70a984f7a9",
    ),
    "serde_core": (
        "1.0.229", "67dca2c9c51e58a4791a4b1ed58308b39c64224d349a935ab5039aa360942a48",
        "1.0.230", "10d1b8f4d9b0d838d1d99669695e4f1624eee663c864b8082bf19e9ee97d9d28",
    ),
    "serde_derive": (
        "1.0.229", "e7a5d71263a5a7d47b41f6b3f06ba276f10cc18b0931f1799f710578e2309348",
        "1.0.230", "b0ae7ca74a3d1f19b1f0505dd53c9be96d8f4b54175516764124da7422cfb85e",
    ),
    "pin-project-lite": (
        "0.2.17", "a89322df9ebe1c1578d689c92318e070967d1042b512afbe49518723f4e6d5cd",
        "0.2.19", "f120c8d5021b34abd2f2ffd7ee96687cbcd6c54a3e68d86b6169f4a5cd480ffe",
    ),
    "quinn-proto": (
        "0.11.18", "a9746dbde176634f4f2f1faf2404e30a31b2bc1e9cafb5329c95d8177a18c9fc",
        "0.11.19", "0e750cca55fe4f0439a15d0bb529da9651e79993e8e72c61a899a36d462befbe",
    ),
    "quinn-udp": (
        "0.5.15", "35a133f956daabe89a61a685c2649f13d82d5aa4bd5d12d1277e1072a21c0694",
        "0.5.16", "af66907df18639dcf4db56ca65490cabc4b27a97dbadd96f2926cca73298f016",
    ),
    "serde_json": (
        "1.0.151", "c841b55ecdae098c80dcae9cf767f6f8a0c2cdb3416bbef72181df4d0fe73f14",
        "1.0.157", "debc07d7854b58dfc9e9b75c1ed833dbc8fa7e5a1458fc0c7e33d217567eb9cc",
    ),
    "form_urlencoded": (
        "1.2.2", "cb4cb245038516f5f85277875cdaa4f7d2c9a0fa0468de06ed190163b1581fcf",
        "1.2.3", "afa489199eaffb1211795df1c6236ce1ad0d41a6fa45250add73e3b02420f06e",
    ),
    "url": (
        "2.5.8", "ff67a8a4397373c3ef660812acab3268222035010ab8680ec4215f38ba3d0eed",
        "2.5.9", "f00cd2407bb42c0ef17be88d4cf020f5cceffd121665bac9b8b9493a369b3b1a",
    ),
    "rustix": (
        "1.1.5", "891efababe418670775f199f0d233d84843c227a0949a883ce15b37c78d6629d",
        "1.1.6", "e5e76742e5294153d4dde1207dbec5bdd81eef6fabdc0d2118babadabfd858aa",
    ),
}


def blackchpok_partition(lock):
    remaining = {}
    replacements = {}
    for record in lock["package"]:
        name = record["name"]
        identity = (name, record["version"], record.get("source"))
        target = replacements if name in BLACKCHPOK_REPLACEMENTS else remaining
        key = name if target is replacements else identity
        if key in target:
            raise ValueError(f"Duplicate or ambiguous lock identity: {key}")
        target[key] = record
    return remaining, replacements


def blackchpok_verify(before, after):
    old_other, old = blackchpok_partition(before)
    new_other, new = blackchpok_partition(after)
    if {k: v for k, v in before.items() if k != "package"} != {
        k: v for k, v in after.items() if k != "package"
    }:
        raise ValueError("Unexpected lock metadata change")
    if old_other != new_other:
        raise ValueError("Unreviewed audit-tool dependency change")
    if old.keys() != BLACKCHPOK_REPLACEMENTS.keys() or new.keys() != old.keys():
        raise ValueError("Missing reviewed replacement")
    for name, (old_version, old_sum, new_version, new_sum) in BLACKCHPOK_REPLACEMENTS.items():
        a, b = old[name], new[name]
        if (a.get("source"), a["version"], a.get("checksum")) != (
            BLACKCHPOK_SOURCE, old_version, old_sum
        ):
            raise ValueError(f"Unexpected original package: {name}")
        if (b.get("source"), b["version"], b.get("checksum")) != (
            BLACKCHPOK_SOURCE, new_version, new_sum
        ):
            raise ValueError(f"Unexpected replacement package: {name}")
        if {k: v for k, v in a.items() if k not in {"version", "checksum"}} != {
            k: v for k, v in b.items() if k not in {"version", "checksum"}
        }:
            raise ValueError(f"Unexpected dependency edges: {name}")
    return {"status": "reviewed-audit-tool-lock-delta", "replacements": len(new),
            "unchanged_records": len(old_other)}


def blackchpok_self_test():
    old = [{"name": "fixture", "version": "1.0.0"}]
    new = [old[0].copy()]
    for name, (a, b, c, d) in BLACKCHPOK_REPLACEMENTS.items():
        old.append({"name": name, "version": a, "checksum": b, "source": BLACKCHPOK_SOURCE})
        new.append({"name": name, "version": c, "checksum": d, "source": BLACKCHPOK_SOURCE})
    assert blackchpok_verify({"version": 4, "package": old},
                            {"version": 4, "package": new})["replacements"] == len(BLACKCHPOK_REPLACEMENTS)
    for changed in [
        [{**new[0], "version": "2.0.0"}, *new[1:]],
        [*new[:-1], {**new[-1], "checksum": "0" * 64}],
        [*new[:-1], {**new[-1], "dependencies": ["unexpected"]}],
        new[:-1],
    ]:
        try:
            blackchpok_verify({"version": 4, "package": old},
                              {"version": 4, "package": changed})
        except ValueError:
            pass
        else:
            raise AssertionError("Unreviewed lock change accepted")
    print("BlackChpok audit lock self-test passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--before", type=Path)
    parser.add_argument("--after", type=Path)
    args = parser.parse_args()
    if args.self_test:
        blackchpok_self_test()
    elif args.before is not None and args.after is not None:
        with args.before.open("rb") as source:
            before = tomllib.load(source)
        with args.after.open("rb") as source:
            after = tomllib.load(source)
        print(json.dumps(blackchpok_verify(before, after), sort_keys=True))
    else:
        parser.error("--before and --after are required")
