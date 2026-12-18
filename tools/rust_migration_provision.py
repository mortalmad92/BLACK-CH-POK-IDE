"""Prepare an offline image context from an explicitly reviewed bundle.

No downloads, host execution of dependencies, Docker startup or auto approval.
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


def verify_vendor(root, locked):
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
    if seen != expected.keys():
        raise ValueError("Missing locked registry crate")


def cargo_digest(root):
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
    verify_vendor(root, locked)
    return digest(len(manifest).to_bytes(8, "big") + manifest + lock)


def prepare_context(bundle, manifest_sha256, output):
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
        for name, expected in sorted(files.items()):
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
        profile = cargo_digest(stage) if has_cargo else None
        harness = Path(__file__).with_name("guardian_sandbox") / "guardian_harness.py"
        shutil.copyfile(harness, stage / "guardian_harness.py")
        (stage / "bundle.json").write_bytes(raw)
        docker = ["FROM " + spec["base"], "USER 0:0",
                  "COPY guardian_harness.py /opt/blackchpok/guardian_harness.py",
                  "COPY notices/ /opt/blackchpok/dependency-notices/",
                  "COPY bundle.json /opt/blackchpok/dependency-bundle.json",
                  "RUN chmod 0555 /opt/blackchpok/guardian_harness.py"]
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
        docker.extend(["USER 65534:65534", 'ENTRYPOINT ["/opt/blackchpok/guardian_harness.py"]'])
        (stage / "Dockerfile").write_text("\n".join(docker)+"\n", encoding="ascii")
        receipt = {"manifest_sha256": manifest_sha256, "cargo_profile": profile,
                   "wheels": len(wheel_names), "depyler": "bin/depyler" in files,
                   "py2many": any(PurePosixPath(name).name.lower().startswith("py2many-") for name in wheel_names),
                   "state": "prepared-not-built-not-approved"}
        (stage / "preparation.json").write_text(json.dumps(receipt, indent=2)+"\n", encoding="utf8")
        if output.exists() or output.is_symlink():
            raise ValueError("Output already exists")
        stage.rename(output)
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
    from blackchpok_ide.codemesh_sandbox import DockerSandbox, SandboxProfile, BackendReleaseUncertain
    from .rust_migration_nightly import bounded_expression_comparison, draft_review

    if not isinstance(image, str) or not re.fullmatch(r"sha256:[a-f0-9]{64}", image):
        raise ValueError("Expected immutable local image ID")
    prefix, endpoint, _ = docker_command(executable)
    backend = DockerSandbox(prefix[0], endpoint, SandboxProfile(
        image=image, entrypoint="/opt/blackchpok/guardian_harness.py",
        memory_mib=256, timeout_seconds=60, output_bytes=65536), approved=True)
    def call(payload):
        result = backend.run(json.dumps(payload, ensure_ascii=False).encode("utf8"), lambda: False)
        if result.status != "completed":
            return None
        try:
            value = json.loads(result.body)
            return value if type(value) is dict else None
        except (ValueError, UnicodeError, RecursionError):
            return None

    def metadata(code):
        value = call({"protocol": "rust-metadata-v1", "source": code})
        return bool(value and value.get("protocol") == "rust-metadata-v1"
                    and value.get("sha256") == digest(code.encode("utf8"))
                    and value.get("compiler") == "1.85.1" and value.get("state") == "compiled"
                    and value.get("codes") == [])

    report = {"image": image, "manifest_sha256": preparation["manifest_sha256"],
              "cargo_profile": preparation.get("cargo_profile"), "checks": {},
              "state": "smoke-failed-not-approved"}
    checks = report["checks"]
    try:
        checks["metadata"] = metadata("pub fn fixture(x: i64) -> i64 { x + 1 }")
        if not checks["metadata"]:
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
            value = call({"protocol": "rust-cargo-check-v1", "source": code, "profile": profile})
            checks["cargo"] = bool(value and value.get("protocol") == "rust-cargo-check-v1"
                                   and value.get("sha256") == digest(code.encode("utf8"))
                                   and value.get("profile") == profile and value.get("compiler") == "1.85.1"
                                   and value.get("state") == "compiled" and value.get("codes") == [])
        if all(checks.values()):
            report["state"] = "smoke-passed-not-approved"
    except BackendReleaseUncertain:
        report["state"] = "cleanup-uncertain-not-approved"
    except (OSError, ValueError, RuntimeError):
        report["state"] = "sandbox-unavailable-not-approved"
    return report


def build_prepared_image(executable, context, preparation):
    """Build only the freshly prepared reviewed context; never change approvals.

    Local base presence is checked before build. --network=none controls build
    steps, not the daemon itself; the operator owns daemon/network trust.
    """
    prefix, _, env = docker_command(executable)
    context = Path(context).resolve(strict=True)
    spec = json.loads((context / "bundle.json").read_bytes())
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
        subprocess.run(prefix + ["build", "--network=none", "--pull=false", "--force-rm",
                                 "--iidfile", str(iid), str(context)], env=env, stdin=subprocess.DEVNULL,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=900, check=True)
        image = iid.read_text(encoding="ascii").strip()
    if not re.fullmatch(r"sha256:[a-f0-9]{64}", image) or inspect(image).get("Id") != image:
        raise ValueError("Built image identity mismatch")
    return smoke_image(executable, image, preparation)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", type=Path, required=True)
    parser.add_argument("--manifest-sha256", required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--docker", type=Path, help="explicit trusted local Docker executable; build and smoke")
    args = parser.parse_args(argv)
    preparation = prepare_context(args.bundle, args.manifest_sha256, args.output)
    if args.docker is None:
        print(json.dumps(preparation, indent=2))
        return 0
    try:
        result = build_prepared_image(args.docker, args.output, preparation)
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError):
        result = {"state": "build-failed-not-approved", "manifest_sha256": preparation["manifest_sha256"]}
    with (args.output / "build-smoke.json").open("x", encoding="utf8") as stream:
        json.dump(result, stream, indent=2)
        stream.write("\n")
    print(json.dumps(result, indent=2))
    return 0 if result["state"] == "smoke-passed-not-approved" else 1


if __name__ == "__main__":
    raise SystemExit(main())
