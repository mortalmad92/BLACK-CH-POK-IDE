"""Prepare an offline image context from an explicitly reviewed bundle.

Only explicitly pinned public downloads; no host execution of dependencies,
Docker startup or auto approval.
An explicit trusted Docker path enables an optional local image build and smoke checks.
The operator's independent manifest pin is a trust input, not a license verdict.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import subprocess
import sys
from pathlib import Path, PurePosixPath
import re
import shutil
import stat
import tempfile
import tomllib
import tarfile
import time
from urllib import request, error
from urllib.parse import urlsplit

from blackchpok_ide.guardian_dependencies import review_wheel

HEX = re.compile(r"[a-f0-9]{64}")
BASE = re.compile(r"[a-z0-9][a-z0-9./:_-]*@sha256:[a-f0-9]{64}")
LIMIT = 512 * 1024 * 1024


def digest(data):
    return hashlib.sha256(data).hexdigest()


def read_file(path, root, limit):
    if not path.is_relative_to(root) or path.resolve(strict=True) != path:
        raise ValueError("Redirected bundle file")
    info = path.lstat()
    if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
            or getattr(info, "st_file_attributes", 0) & 0x400
            or info.st_size > limit):
        raise ValueError("Non-regular or oversized bundle file")
    with path.open("rb") as stream:
        data = stream.read(limit + 1)
    if len(data) != info.st_size or len(data) > limit:
        raise ValueError("Bundle changed")
    return data


def valid_name(name):
    if not isinstance(name, str) or len(name) > 512:
        return False
    parts = name.split("/")
    for p in parts:
        if (not re.fullmatch(r"[A-Za-z0-9_.+-]{1,180}", p) or p in (".", "..")
                or p.endswith(".") or re.fullmatch(r"(?i:CON|PRN|AUX|NUL|COM[0-9]|LPT[0-9])", p.split(".")[0])):
            return False
    if parts[0] == "wheels":
        return len(parts) == 2 and parts[1].endswith(".whl")
    if name == "bin/depyler":
        return True
    if parts[0] == "notices":
        return len(parts) >= 2
    if name in ("rust-deps/Cargo.toml", "rust-deps/Cargo.lock"):
        return True
    return len(parts) >= 4 and parts[:2] == ["rust-deps", "vendor"]


def unique_json(raw):
    def pairs(items):
        result = {}
        for key, value in items:
            if key in result:
                raise ValueError("Duplicate manifest key")
            result[key] = value
        return result
    return json.loads(raw, object_pairs_hook=pairs)


def approved_download(url, kind):
    """Fixed public artifact hosts; no credentials, arbitrary mirrors or queries."""
    if not isinstance(url, str) or len(url) > 2048:
        return False
    try:
        part = urlsplit(url)
        if (part.scheme != "https" or part.username or part.password or part.port is not None
                or part.query or part.fragment or part.netloc != part.hostname
                or not re.fullmatch(r"/[A-Za-z0-9_./+-]+", part.path)
                or any(x in (".", "..", "") for x in part.path[1:].split("/"))):
            return False
    except ValueError:
        return False
    if kind == "wheel":
        return part.hostname == "files.pythonhosted.org" and part.path.startswith("/packages/") and part.path.endswith(".whl")
    if kind == "crate":
        return part.hostname == "static.crates.io" and part.path.startswith("/crates/") and part.path.endswith(".crate")
    if kind == "notice":
        return (part.hostname == "raw.githubusercontent.com"
                and re.fullmatch(r"/[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+/[a-f0-9]{40}/.+", part.path) is not None)
    return False


class NoArtifactRedirect(request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        raise ValueError("Unexpected artifact redirect")


def fetch_pinned(url, sha256, target, kind, *, limit=LIMIT):
    """Stream only exact pinned bytes; bounded retries on transient transport errors."""
    if not approved_download(url, kind) or not isinstance(sha256, str) or not HEX.fullmatch(sha256):
        raise ValueError("Unapproved artifact source or checksum")
    target = Path(target)
    if target.exists() or target.is_symlink():
        raise ValueError("Artifact already exists")
    opener = request.build_opener(request.ProxyHandler({}), NoArtifactRedirect())
    for attempt in range(3):
        try:
            with opener.open(request.Request(url, headers={"User-Agent": "BlackChpokIDE-dependency-provision/1",
                            "Accept-Encoding": "identity"}), timeout=20) as response:
                if response.status != 200 or response.headers.get("Content-Encoding", "identity") != "identity":
                    raise ValueError("Unexpected artifact response")
                length = response.headers.get("Content-Length")
                if length is not None and (not length.isdecimal() or int(length) > limit):
                    raise ValueError("Artifact size limit")
                count = 0
                checksum = hashlib.sha256()
                deadline = time.monotonic() + 180
                with target.open("xb") as stream:
                    while True:
                        if time.monotonic() >= deadline:
                            raise TimeoutError("Artifact deadline")
                        block = response.read(min(65536, limit-count+1))
                        if not block:
                            break
                        count += len(block)
                        if count > limit:
                            raise ValueError("Artifact size limit")
                        checksum.update(block)
                        stream.write(block)
                if (not count or checksum.hexdigest() != sha256
                        or (length is not None and count != int(length))):
                    raise ValueError("Artifact checksum or size mismatch")
                return count
        except (OSError, error.URLError) as exc:
            target.unlink(missing_ok=True)
            if isinstance(exc, error.HTTPError) and exc.code not in (408, 429, 500, 502, 503, 504):
                raise ValueError("Artifact request rejected") from None
            if attempt == 2:
                raise ValueError("Artifact unavailable") from None
            # Do not retry before a provider's stated Retry-After.
            if isinstance(exc, error.HTTPError) and exc.headers.get("Retry-After"):
                raise ValueError("Artifact rate limited; retry provisioning later") from None
            time.sleep(2**attempt)
        except Exception:
            target.unlink(missing_ok=True)
            raise
    raise ValueError("Artifact unavailable")


def unpack_crate(archive, root, package, *, limit):
    """Manual extraction only; never extractall, links, devices or archive paths."""
    name, version, checksum = package["name"], package["version"], package["checksum"]
    prefix = name + "-" + version
    target = root / "rust-deps/vendor" / prefix
    target.mkdir(parents=True, exist_ok=False)
    seen = set()
    hashes = {}
    total = 0
    with tarfile.open(archive, "r:gz") as tar:
        for member in tar:
            if len(seen) >= 100000:
                raise ValueError("Crate member limit")
            path = member.name.rstrip("/")
            if path == prefix and member.isdir():
                continue
            if not path.startswith(prefix + "/"):
                raise ValueError("Unexpected crate root")
            rel = path[len(prefix)+1:]
            full = "rust-deps/vendor/" + prefix + "/" + rel
            if (not valid_name(full) or rel == ".cargo-checksum.json"
                    or rel.casefold() in seen or not (member.isfile() or member.isdir())
                    or getattr(member, "sparse", None)):
                raise ValueError("Unsafe crate member")
            seen.add(rel.casefold())
            output = target / PurePosixPath(rel)
            if member.isdir():
                output.mkdir(parents=True, exist_ok=True)
                continue
            if member.size < 0 or member.size > limit-total:
                raise ValueError("Expanded crate size limit")
            stream = tar.extractfile(member)
            if stream is None:
                raise ValueError("Missing crate bytes")
            output.parent.mkdir(parents=True, exist_ok=True)
            h = hashlib.sha256()
            remaining = member.size
            with stream, output.open("xb") as dst:
                while remaining:
                    chunk = stream.read(min(65536, remaining))
                    if not chunk:
                        raise ValueError("Truncated crate member")
                    remaining -= len(chunk)
                    h.update(chunk)
                    dst.write(chunk)
            total += member.size
            hashes[rel] = h.hexdigest()
    if "Cargo.toml" not in hashes:
        raise ValueError("Crate manifest missing")
    check = json.dumps({"package": checksum, "files": hashes}, sort_keys=True).encode("utf8")
    if len(check) > limit-total:
        raise ValueError("Expanded crate size limit")
    (target / ".cargo-checksum.json").write_bytes(check)
    return total + len(check)


def acquire_bundle(plan, plan_sha256, output):
    """Acquire a reviewed plan atomically, without executing any downloaded bytes.

    Cargo registry packages are derived from exact pinned Cargo.lock bytes,
    not selected by an LLM or a live resolver.
    """
    plan = Path(plan).absolute()
    root = plan.parent
    if not isinstance(plan_sha256, str) or not HEX.fullmatch(plan_sha256):
        raise ValueError("Explicit reviewed plan SHA-256 required")
    raw = read_file(plan, root, 8*1024*1024)
    if digest(raw) != plan_sha256:
        raise ValueError("Download plan checksum mismatch")
    spec = unique_json(raw)
    if (not isinstance(spec, dict) or set(spec) != {"version", "base", "files"}
            or spec["version"] != 1 or not isinstance(spec["base"], str) or not BASE.fullmatch(spec["base"])
            or not isinstance(spec["files"], dict)):
        raise ValueError("Invalid download plan")
    files = spec["files"]
    if (not files or len(files) > 10000 or len({k.casefold() for k in files}) != len(files)
            or not any(k.startswith("notices/") for k in files)):
        raise ValueError("Invalid download inventory")
    for name, entry in files.items():
        if (not valid_name(name) or name.startswith("rust-deps/vendor/")
                or not isinstance(entry, dict) or set(entry) not in ({"sha256", "local"}, {"sha256", "url"})
                or not isinstance(entry.get("sha256"), str) or not HEX.fullmatch(entry["sha256"])):
            raise ValueError("Invalid planned artifact")
        if "local" in entry:
            if entry["local"] != name:
                raise ValueError("Local artifact must use the exact reviewed relative path")
        else:
            kind = "wheel" if name.startswith("wheels/") else "notice" if name.startswith("notices/") else ""
            if not approved_download(entry["url"], kind):
                raise ValueError("Unapproved planned artifact URL")
            if kind == "wheel" and urlsplit(entry["url"]).path.rsplit("/", 1)[-1] != name.split("/")[-1]:
                raise ValueError("Wheel filename mismatch")
    output = Path(output).absolute()
    if output.exists() or output.is_symlink() or output.parent.resolve(strict=True) != output.parent:
        raise ValueError("Expected fresh bundle directory")
    if output == root:
        raise ValueError("Bundle must be separate from input plan")
    with tempfile.TemporaryDirectory(prefix=".guardian-fetch-", dir=output.parent) as temp:
        temp = Path(temp).resolve()
        stage = temp / "bundle"
        stage.mkdir()
        total = 0
        for name, entry in sorted(files.items()):
            path = stage / PurePosixPath(name)
            path.parent.mkdir(parents=True, exist_ok=True)
            if "local" in entry:
                data = read_file(root / PurePosixPath(name), root, LIMIT-total)
                if digest(data) != entry["sha256"]:
                    raise ValueError("Local artifact checksum mismatch")
                path.write_bytes(data)
                total += len(data)
            else:
                total += fetch_pinned(entry["url"], entry["sha256"], path,
                                      "wheel" if name.startswith("wheels/") else "notice", limit=LIMIT-total)
            if name.startswith("wheels/") and review_wheel(path) != entry["sha256"]:
                raise ValueError("Wheel review mismatch")
        cargo = any(name.startswith("rust-deps/") for name in files)
        if cargo:
            if not {"rust-deps/Cargo.toml", "rust-deps/Cargo.lock"} <= files.keys():
                raise ValueError("Incomplete pinned Cargo inputs")
            lock = tomllib.loads(read_file(stage / "rust-deps/Cargo.lock", stage, 512*1024).decode("utf8"))
            packages = lock.get("package", [])
            if not isinstance(packages, list) or len(packages) > 10000:
                raise ValueError("Invalid locked packages")
            (stage / "rust-deps/vendor").mkdir()
            for package in packages:
                if not isinstance(package, dict):
                    raise ValueError("Invalid locked package")
                if "source" not in package:
                    continue
                name, version, checksum = (package.get(k) for k in ("name", "version", "checksum"))
                if (package.get("source") != "registry+https://github.com/rust-lang/crates.io-index"
                        or not isinstance(name, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,100}", name)
                        or not isinstance(version, str) or not re.fullmatch(r"\d+\.\d+\.\d+(?:[-+][A-Za-z0-9.+-]+)?", version)
                        or not isinstance(checksum, str) or not HEX.fullmatch(checksum)):
                    raise ValueError("Unsupported locked package")
                archive = temp / "crate.download"
                url = "https://static.crates.io/crates/" + name + "/" + name + "-" + version + ".crate"
                size = fetch_pinned(url, checksum, archive, "crate", limit=LIMIT-total)
                total += unpack_crate(archive, stage, package, limit=LIMIT-total-size)
                archive.unlink()
            cargo_digest(stage)
        inventory = {}
        folded = set()
        for path in sorted(stage.rglob("*")):
            if path.is_file():
                name = path.relative_to(stage).as_posix()
                if not valid_name(name) or name.casefold() in folded:
                    raise ValueError("Invalid acquired artifact inventory")
                folded.add(name.casefold())
                inventory[name] = digest(read_file(path, stage, LIMIT))
        if not inventory or len(inventory) > 100000:
            raise ValueError("Acquired inventory limit")
        manifest = json.dumps({"version": 1, "base": spec["base"], "files": inventory},
                              sort_keys=True, separators=(",", ":")).encode("utf8")
        (stage / "bundle.json").write_bytes(manifest)
        if output.exists() or output.is_symlink():
            raise ValueError("Bundle already exists")
        stage.rename(output)
    return digest(manifest)


def verify_vendor(root, locked, *, progress=None):
    """Match every vendored crate and file to the reviewed lock inventory.

    This verifies consistency, not provenance of a maliciously repackaged
    crate. The independent bundle manifest pin remains mandatory.
    """
    vendor = root / "rust-deps/vendor"
    expected = {}
    for package in locked:
        if "source" not in package:
            continue
        key = (package.get("name"), package.get("version"))
        if not all(isinstance(v, str) and v for v in key) or key in expected:
            raise ValueError("Ambiguous locked registry package")
        expected[key] = package["checksum"]
    seen = set()
    if vendor.resolve(strict=True) != vendor or not vendor.is_dir():
        raise ValueError("Invalid vendor directory")
    for crate in vendor.iterdir():
        if crate.resolve(strict=True) != crate or not crate.is_dir():
            raise ValueError("Unexpected vendor entry")
        manifest = tomllib.loads(read_file(crate / "Cargo.toml", root, 512*1024).decode("utf8"))
        package = manifest.get("package", {})
        key = (package.get("name"), package.get("version"))
        if not all(isinstance(v, str) for v in key) or key not in expected or key in seen:
            raise ValueError("Unexpected or duplicate vendored crate")
        checksum = json.loads(read_file(crate / ".cargo-checksum.json", root, 8*1024*1024))
        if (not isinstance(checksum, dict) or checksum.get("package") != expected[key]
                or not isinstance(checksum.get("files"), dict)):
            raise ValueError("Vendor package checksum mismatch")
        listed = checksum["files"]
        actual = {}
        for path in crate.rglob("*"):
            if path.resolve(strict=True) != path:
                raise ValueError("Redirected vendor entry")
            if path.is_dir():
                continue
            name = path.relative_to(crate).as_posix()
            if name != ".cargo-checksum.json":
                actual[name] = path
        if actual.keys() != listed.keys():
            raise ValueError("Vendor file inventory mismatch")
        for name, path in actual.items():
            if not isinstance(listed[name], str) or digest(read_file(path, root, LIMIT)) != listed[name]:
                raise ValueError("Vendor file checksum mismatch")
        seen.add(key)
        if progress is not None:
            progress(f"Verified vendored crates {len(seen)}/{len(expected)}")
    if seen != expected.keys():
        raise ValueError("Missing locked registry crate")


def cargo_digest(root, *, progress=None):
    manifest = read_file(root / "rust-deps/Cargo.toml", root, 64*1024)
    lock = read_file(root / "rust-deps/Cargo.lock", root, 512*1024)
    data = tomllib.loads(manifest.decode("utf8"))
    package = data.get("package", {})
    if (set(data) - {"package", "lib", "dependencies", "features"}
            or package.get("build") is not False or package.get("edition") != "2021"
            or package.get("autobins") is not False
            or set(data.get("lib", {})) - {"path", "name"}
            or data.get("lib", {}).get("path", "src/lib.rs") != "src/lib.rs"):
        raise ValueError("Expected fixed library-only Cargo manifest")
    for dep in data.get("dependencies", {}).values():
        if isinstance(dep, str):
            version = dep
        elif isinstance(dep, dict) and not set(dep) - {"version", "features", "default-features", "optional", "package"}:
            version = dep.get("version")
        else:
            raise ValueError("Unapproved dependency source")
        if not isinstance(version, str) or not re.fullmatch(r"=\d+\.\d+\.\d+(?:-[A-Za-z0-9.-]+)?", version):
            raise ValueError("Direct dependency must be exact-pinned")
    locked = tomllib.loads(lock.decode("utf8")).get("package", [])
    roots = [p for p in locked if "source" not in p]
    if len(roots) != 1 or roots[0].get("name") != package.get("name") or roots[0].get("version") != package.get("version"):
        raise ValueError("Unexpected lock root/path dependency")
    for dep in locked:
        if "source" in dep and (dep["source"] != "registry+https://github.com/rust-lang/crates.io-index"
                or not HEX.fullmatch(str(dep.get("checksum", "")))):
            raise ValueError("Non-registry or unpinned Cargo dependency")
    verify_vendor(root, locked, progress=progress)
    return digest(len(manifest).to_bytes(8, "big") + manifest + lock)


def context_digest(root):
    """Bind both downloaded bytes and generated build instructions."""
    root = Path(root)
    if root.resolve(strict=True) != root or not root.is_dir():
        raise ValueError("Redirected build context")
    inventory = {}
    seen = set()
    total = 0
    for path in sorted(root.rglob("*")):
        if path.resolve(strict=True) != path or path.is_symlink():
            raise ValueError("Redirected context entry")
        if path.is_dir():
            continue
        name = path.relative_to(root).as_posix()
        if name == "preparation.json":
            continue
        if name.casefold() in seen or len(seen) >= 100010:
            raise ValueError("Invalid context inventory")
        seen.add(name.casefold())
        data = read_file(path, root, LIMIT + 16*1024*1024-total)
        total += len(data)
        inventory[name] = digest(data)
    return digest(json.dumps(inventory, sort_keys=True, separators=(",", ":")).encode("utf8"))


def verify_prepared_context(root, preparation):
    if not isinstance(preparation, dict) or not isinstance(preparation.get("context_sha256"), str):
        raise ValueError("Missing in-process context pin")
    saved = unique_json(read_file(root / "preparation.json", root, 64*1024))
    if saved != preparation or context_digest(root) != preparation["context_sha256"]:
        raise ValueError("Prepared context changed")


def linux_harness_bytes(raw):
    """A Windows Git checkout may contain CRLF; Linux shebangs require LF."""
    normalized = raw.replace(b"\r\n", b"\n")
    if (b"\r" in normalized or not normalized.startswith(b"#!/usr/local/bin/python3 -I\n")):
        raise ValueError("Invalid Guardian Linux harness")
    return normalized


def cargo_toolchain_steps():
    """Normalize only fixed paths inside the reviewed immutable Linux base.

    Use the real pinned toolchain binaries, not rustup proxies that depend on
    mutable HOME/CARGO_HOME or could try to install a toolchain.
    """
    toolchain = "/usr/local/rustup/toolchains/1.85.1-x86_64-unknown-linux-gnu/bin"
    steps = []
    for name, source in (("python3", "/usr/bin/python3"),
                         ("rustc", toolchain + "/rustc"),
                         ("cargo", toolchain + "/cargo")):
        target = "/usr/local/bin/" + name
        steps.append(f"RUN set -eu; if ! test -x {target}; then "
                     f"test -x {source}; ln -s {source} {target}; fi")
    steps.append("RUN /usr/local/bin/python3 -I --version "
                 "&& /usr/local/bin/rustc --version | grep -E '^rustc 1[.]85[.]1 ' "
                 "&& /usr/local/bin/cargo --version | grep -E '^cargo 1[.]85[.]1 '")
    return steps


def prepare_context(bundle, manifest_sha256, output, *, precompile_cargo=False, progress=None):
    def notify(message):
        if progress is not None:
            progress(message)
    notify("Checking pinned bundle manifest")
    if not isinstance(manifest_sha256, str) or not HEX.fullmatch(manifest_sha256):
        raise ValueError("Explicit manifest SHA-256 required")
    bundle = Path(bundle).absolute()
    if bundle.resolve(strict=True) != bundle:
        raise ValueError("Redirected bundle")
    raw = read_file(bundle / "bundle.json", bundle, 8*1024*1024)
    if digest(raw) != manifest_sha256:
        raise ValueError("Bundle manifest mismatch")
    def unique(pairs):
        data = {}
        for k, v in pairs:
            if k in data:
                raise ValueError("Duplicate manifest key")
            data[k] = v
        return data
    spec = json.loads(raw, object_pairs_hook=unique)
    if (not isinstance(spec, dict) or set(spec) != {"version", "base", "files"}
            or spec["version"] != 1 or not isinstance(spec["base"], str)
            or not BASE.fullmatch(spec["base"]) or not isinstance(spec["files"], dict)):
        raise ValueError("Invalid bundle manifest")
    files = spec["files"]
    if (not files or len(files) > 100000
            or any(not valid_name(k) or not isinstance(v, str) or not HEX.fullmatch(v) for k, v in files.items())
            or len({k.casefold() for k in files}) != len(files)
            or not any(k.startswith("notices/") for k in files)):
        raise ValueError("Invalid or unlicensed bundle inventory")
    wheel_names = sorted(k for k in files if k.startswith("wheels/"))
    has_cargo = any(k.startswith("rust-deps/") for k in files)
    if has_cargo and (not {"rust-deps/Cargo.toml", "rust-deps/Cargo.lock"} <= files.keys()
                      or not any(k.startswith("rust-deps/vendor/") for k in files)):
        raise ValueError("Incomplete Cargo profile")
    if precompile_cargo and not has_cargo:
        raise ValueError("Precompilation requires a Cargo profile")
    if not (wheel_names or "bin/depyler" in files or has_cargo):
        raise ValueError("No tool/dependency payload")
    output = Path(output).absolute()
    if output.exists() or output.is_symlink() or output.parent.resolve(strict=True) != output.parent:
        raise ValueError("Expected a fresh output directory")
    if output.is_relative_to(bundle):
        raise ValueError("Output must be separate from reviewed bundle")
    with tempfile.TemporaryDirectory(prefix=".guardian-context-", dir=output.parent) as tmp:
        stage = Path(tmp).resolve() / "context"
        stage.mkdir()
        total = 0
        for index, (name, expected) in enumerate(sorted(files.items()), 1):
            source = bundle / PurePosixPath(name)
            data = read_file(source, bundle, LIMIT-total)
            if digest(data) != expected:
                raise ValueError("Dependency digest mismatch: " + name)
            total += len(data)
            target = stage / PurePosixPath(name)
            target.parent.mkdir(parents=True, exist_ok=True)
            with target.open("xb") as stream:
                stream.write(data)
            if name in wheel_names and review_wheel(target) != expected:
                raise ValueError("Wheel review mismatch")
            if index == len(files) or index % 100 == 0:
                notify(f"Verified and copied {index}/{len(files)} files")
        notify("Checking vendor inventory, lock and file digests")
        profile = cargo_digest(stage, progress=notify) if has_cargo else None
        notify("Preparing fixed Docker context")
        harness = Path(__file__).with_name("guardian_sandbox") / "guardian_harness.py"
        (stage / "guardian_harness.py").write_bytes(linux_harness_bytes(harness.read_bytes()))
        (stage / "bundle.json").write_bytes(raw)
        docker = ["FROM " + spec["base"], "USER 0:0",
                  "COPY guardian_harness.py /opt/blackchpok/guardian_harness.py",
                  "COPY notices/ /opt/blackchpok/dependency-notices/",
                  "COPY bundle.json /opt/blackchpok/dependency-bundle.json",
                  "RUN chmod 0555 /opt/blackchpok/guardian_harness.py"]
        if has_cargo:
            docker.extend(cargo_toolchain_steps())
        if wheel_names:
            lock = "\n".join("/opt/blackchpok/wheels/" + PurePosixPath(name).name
                             + " --hash=sha256:" + files[name] for name in wheel_names) + "\n"
            (stage / "wheel-lock.txt").write_text(lock, encoding="ascii")
            docker.extend(["COPY wheels/ /opt/blackchpok/wheels/",
                           "COPY wheel-lock.txt /opt/blackchpok/wheel-lock.txt",
                           "RUN /usr/local/bin/python3 -I -m pip --isolated install --no-index --no-deps --require-hashes --disable-pip-version-check -r /opt/blackchpok/wheel-lock.txt",
                           "RUN /usr/local/bin/python3 -I -m pip --isolated check"])
        if "bin/depyler" in files:
            docker.extend(["COPY bin/depyler /usr/local/bin/depyler", "RUN chmod 0555 /usr/local/bin/depyler"])
        if has_cargo:
            docker.append("COPY rust-deps/ /opt/blackchpok/rust-deps/")
        if precompile_cargo:
            docker.extend(["RUN mkdir /opt/blackchpok/rust-deps/precompiled && chown 65534:65534 /opt/blackchpok/rust-deps/precompiled",
                           "USER 65534:65534",
                           "RUN /usr/local/bin/python3 -I /opt/blackchpok/guardian_harness.py --prepare-cargo",
                           "USER 0:0",
                           "RUN chown -R 0:0 /opt/blackchpok/rust-deps/precompiled && chmod -R a-w /opt/blackchpok/rust-deps/precompiled"])
        docker.extend(["USER 65534:65534", 'ENTRYPOINT ["/opt/blackchpok/guardian_harness.py"]'])
        (stage / "Dockerfile").write_text("\n".join(docker)+"\n", encoding="ascii")
        receipt = {"manifest_sha256": manifest_sha256, "cargo_profile": profile,
                   "wheels": len(wheel_names), "depyler": "bin/depyler" in files,
                   "py2many": any(PurePosixPath(name).name.lower().startswith("py2many-") for name in wheel_names),
                   "machine_suggestions": True,
                   "state": "prepared-not-built-not-approved"}
        if precompile_cargo:
            receipt["precompiled_cargo"] = True
            dependencies = tomllib.loads((stage / "rust-deps/Cargo.toml").read_text(encoding="utf8")).get("dependencies", {})
            names = sorted(name.replace("-", "_") for name in dependencies)
            if (not names or len(names) > 128 or len(set(names)) != len(names)
                    or any(not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", name) for name in names)):
                raise ValueError("Invalid smoke dependency inventory")
            receipt["precompiled_externs"] = names
        notify("Hashing complete generated context")
        receipt["context_sha256"] = context_digest(stage)
        (stage / "preparation.json").write_text(json.dumps(receipt, indent=2)+"\n", encoding="utf8")
        if output.exists() or output.is_symlink():
            raise ValueError("Output already exists")
        stage.rename(output)
    notify("Context prepared; no approval changed")
    return receipt


def docker_command(executable):
    """Use the same local-only daemon and environment boundary as Guardian."""
    executable = Path(executable)
    if not executable.is_absolute() or executable.resolve(strict=True) != executable or not executable.is_file():
        raise ValueError("Expected trusted absolute Docker executable")
    endpoint = ("npipe:////./pipe/dockerDesktopLinuxEngine" if sys.platform == "win32"
                else "unix:///var/run/docker.sock")
    env = {key: os.environ[key] for key in (
        "PATH", "SYSTEMROOT", "WINDIR", "TEMP", "TMP", "HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA")
        if key in os.environ}
    env["DOCKER_CONFIG"] = str(executable.parent / "blackchpok-empty-docker-config")
    return [str(executable), "--host", endpoint], endpoint, env


def smoke_image(executable, image, preparation):
    """Real synthetic calls only, through the existing confined backend.

    A successful smoke is not permission to activate the image.
    """
    import base64
    from blackchpok_ide.codemesh_sandbox import (DockerSandbox, SandboxProfile, BackendReleaseUncertain,
                                               SandboxPreflightDenied)
    from .rust_migration_nightly import bounded_expression_comparison, draft_review, machine_repair_parts
    from blackchpok_ide.guardian_sandbox import rust_machine_suggestions, rust_diagnostic_locations

    if not isinstance(image, str) or not re.fullmatch(r"sha256:[a-f0-9]{64}", image):
        raise ValueError("Expected immutable local image ID")
    prefix, endpoint, _ = docker_command(executable)
    backend = DockerSandbox(prefix[0], endpoint, SandboxProfile(
        image=image, entrypoint="/opt/blackchpok/guardian_harness.py",
        memory_mib=256, timeout_seconds=60, output_bytes=65536), approved=True)
    diagnostics = []
    def call(payload):
        result = backend.run(json.dumps(payload, ensure_ascii=False).encode("utf8"), lambda: False)
        entry = {"protocol": payload["protocol"], "sandbox_status": result.status}
        diagnostics.append(entry)
        if result.status != "completed":
            return None
        try:
            value = json.loads(result.body)
            if type(value) is not dict:
                entry["receipt"] = "invalid"
                return None
            state = value.get("state")
            if state in ("compiled", "failed", "blocked"):
                entry["compiler_state"] = state
            codes = value.get("codes")
            if isinstance(codes, list):
                entry["codes"] = [code for code in codes[:32] if isinstance(code, str)
                                  and re.fullmatch(r"E[0-9]{4}", code)]
            return value
        except (ValueError, UnicodeError, RecursionError):
            entry["receipt"] = "invalid"
            return None

    def exact_response(value, payload, state):
        return bool(value and value.get("protocol") == payload["protocol"]
                    and value.get("sha256") == digest(payload["source"].encode("utf8"))
                    and value.get("compiler") == "1.85.1" and value.get("state") == state
                    and ("profile" not in payload or value.get("profile") == payload["profile"]))

    def compiled(payload):
        value = call(payload)
        return exact_response(value, payload, "compiled") and value.get("codes") == []

    def metadata(code):
        return compiled({"protocol": "rust-metadata-v1", "source": code})

    def machine_smoke(protocol, profile=None):
        # Known invalid immutable binding. No model or private input. Verify
        # that the compiler returns a complete exact-file MachineApplicable
        # group, then apply only the expected synthetic fix and recompile.
        broken = "pub fn fixture() -> i32 { let x = 1; x = 2; x }"
        expected = broken.replace("let x", "let mut x", 1)
        payload = {"protocol": protocol, "source": broken}
        if profile is not None:
            payload["profile"] = profile
        value = call(payload)
        if (not exact_response(value, payload, "failed")
                or not isinstance(value.get("codes"), list) or "E0384" not in value["codes"]
                or not any(loc["code"] == "E0384" for loc in rust_diagnostic_locations(value.get("locations")))):
            return False
        groups = rust_machine_suggestions(value.get("suggestions"), broken.encode("utf8"))
        for group in groups:
            if machine_repair_parts([broken], group) == [expected]:
                return compiled(dict(payload, source=expected))
        return False

    report = {"image": image, "manifest_sha256": preparation["manifest_sha256"],
              "cargo_profile": preparation.get("cargo_profile"), "checks": {},
              "diagnostics": diagnostics, "state": "smoke-failed-not-approved"}
    checks = report["checks"]
    try:
        checks["metadata"] = metadata("pub fn fixture(x: i64) -> i64 { x + 1 }")
        if not checks["metadata"]:
            return report
        if preparation.get("machine_suggestions") is True:
            checks["machine_metadata"] = machine_smoke("rust-metadata-v1")
            if not checks["machine_metadata"]:
                return report
        source = "def fixture(x: int) -> int:\n    return x + 1\n"
        for engine in ("py2many", "depyler"):
            if not preparation.get(engine):
                continue
            checks[engine] = False
            data = call({"protocol": "python-rust-transpile-v1", "engine": engine, "source": source})
            if (not data or data.get("protocol") != "python-rust-transpile-v1"
                    or data.get("engine") != engine or data.get("source_sha256") != digest(source.encode("utf8"))
                    or not isinstance(data.get("rust_b64"), str) or len(data["rust_b64"]) > 16000):
                continue
            try:
                code = base64.b64decode(data["rust_b64"], validate=True).decode("utf8")
            except (ValueError, UnicodeError):
                continue
            code, findings, _ = draft_review(source, code)
            checks[engine] = bool(not findings and bounded_expression_comparison(source, code)["state"] == "passed"
                                  and metadata(code))
        profile = preparation.get("cargo_profile")
        if profile:
            code = "pub fn fixture(x: i64) -> i64 { x + 1 }"
            if preparation.get("precompiled_cargo"):
                names = preparation.get("precompiled_externs")
                if (not isinstance(names, list) or not 1 <= len(names) <= 128
                        or any(not isinstance(name, str) or not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", name)
                               for name in names)):
                    raise ValueError("Invalid precompiled smoke inventory")
                code = "\n".join("extern crate " + name + ";" for name in names) + "\n" + code
            checks["cargo"] = compiled({"protocol": "rust-cargo-check-v1", "source": code, "profile": profile})
            if (checks["cargo"] and preparation.get("precompiled_cargo")
                    and preparation.get("machine_suggestions") is True):
                checks["machine_cargo"] = machine_smoke("rust-cargo-check-v1", profile)
        if all(checks.values()):
            report["state"] = "smoke-passed-not-approved"
    except BackendReleaseUncertain:
        report["state"] = "cleanup-uncertain-not-approved"
    except SandboxPreflightDenied as exc:
        report["state"] = "sandbox-unavailable-not-approved"
        report["preflight_code"] = exc.code
    except (OSError, ValueError, RuntimeError):
        report["state"] = "sandbox-unavailable-not-approved"
    return report


def build_prepared_image(executable, context, preparation):
    """Build only the freshly prepared reviewed context; never change approvals.

    Local base presence is checked before build. --network=none controls build
    steps, not the daemon itself; the operator owns daemon/network trust.
    """
    prefix, _, env = docker_command(executable)
    context = Path(context).absolute()
    verify_prepared_context(context, preparation)
    spec = unique_json(read_file(context / "bundle.json", context, 8*1024*1024))
    if digest((context / "bundle.json").read_bytes()) != preparation["manifest_sha256"]:
        raise ValueError("Prepared manifest changed")
    base = spec["base"]
    if not BASE.fullmatch(base):
        raise ValueError("Invalid prepared base")
    def inspect(reference):
        result = subprocess.run(prefix + ["image", "inspect", reference], env=env,
                                stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                timeout=15, check=True)
        rows = json.loads(result.stdout)
        if type(rows) is not list or len(rows) != 1 or type(rows[0]) is not dict:
            raise ValueError("Invalid image inspection")
        return rows[0]
    base_info = inspect(base)
    config = base_info.get("Config") or {}
    if (base not in (base_info.get("RepoDigests") or []) or base_info.get("Os") != "linux"
            or config.get("OnBuild") or config.get("Volumes")):
        raise ValueError("Local base identity or configuration rejected")
    # No user-controlled Dockerfile flags, tags, mounts or build arguments.
    with tempfile.TemporaryDirectory(prefix=".guardian-build-", dir=context.parent) as tmp:
        iid = Path(tmp) / "image-id"
        verify_prepared_context(context, preparation)
        subprocess.run(prefix + ["build", "--network=none", "--pull=false", "--force-rm",
                                 "--iidfile", str(iid), str(context)], env=env, stdin=subprocess.DEVNULL,
                       timeout=900, check=True)
        image = iid.read_text(encoding="ascii").strip()
    verify_prepared_context(context, preparation)
    if not re.fullmatch(r"sha256:[a-f0-9]{64}", image) or inspect(image).get("Id") != image:
        raise ValueError("Built image identity mismatch")
    return smoke_image(executable, image, preparation)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", type=Path, required=True)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--manifest-sha256", help="existing reviewed bundle pin")
    source.add_argument("--fetch-plan", type=Path, help="reviewed pinned acquisition plan")
    parser.add_argument("--plan-sha256", help="independently reviewed acquisition plan pin")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--docker", type=Path, help="explicit trusted local Docker executable; build and smoke")
    parser.add_argument("--precompile-cargo", action="store_true",
                        help="prepare a fixed offline dependency-only build for independently reviewed crates")
    args = parser.parse_args(argv)
    if args.fetch_plan is not None:
        if not args.plan_sha256:
            parser.error("--fetch-plan requires --plan-sha256")
        pin = acquire_bundle(args.fetch_plan, args.plan_sha256, args.bundle)
    else:
        if args.plan_sha256:
            parser.error("--plan-sha256 requires --fetch-plan")
        pin = args.manifest_sha256
    preparation = prepare_context(args.bundle, pin, args.output,
                                  precompile_cargo=args.precompile_cargo,
                                  progress=lambda message: print("[Provision] " + message, file=sys.stderr, flush=True))
    if args.docker is None:
        print(json.dumps(preparation, indent=2))
        return 0
    try:
        print("[Provision] Building pinned context and running confined smoke checks", file=sys.stderr, flush=True)
        result = build_prepared_image(args.docker, args.output, preparation)
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as exc:
        result = {"state": "build-failed-not-approved", "manifest_sha256": preparation["manifest_sha256"],
                  "error_type": type(exc).__name__}
    with (args.output / "build-smoke.json").open("x", encoding="utf8") as stream:
        json.dump(result, stream, indent=2)
        stream.write("\n")
    print(json.dumps(result, indent=2))
    return 0 if result["state"] == "smoke-passed-not-approved" else 1


if __name__ == "__main__":
    raise SystemExit(main())
