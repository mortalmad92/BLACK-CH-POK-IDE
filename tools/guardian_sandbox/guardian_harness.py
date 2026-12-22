#!/usr/local/bin/python3 -I
"""Run a reviewed payload INSIDE the separately provisioned Guardian container."""
import base64
import json
import re
import subprocess
import sys
import tempfile
from pathlib import Path

MAX_INPUT = 128 * 1024


def run_snapshot(data):
    """This entry point is executed only inside the approved Linux container."""
    if set(data) != {"protocol", "files", "test_file"}:
        return 2
    files, test = data["files"], data["test_file"]
    if (type(files) is not dict or not 1 <= len(files) <= 32
            or type(test) is not str or test not in files
            or not Path(test).name.startswith("test_")):
        return 2
    total = 0
    seen = set()
    with tempfile.TemporaryDirectory(dir="/tmp") as directory:
        root = Path(directory)
        for name, encoded in files.items():
            if (type(name) is not str or len(name) > 240
                    or re.fullmatch(r"(?:[A-Za-z_][A-Za-z0-9_]*/)*[A-Za-z_][A-Za-z0-9_]*[.]py", name) is None
                    or name.casefold() in seen or type(encoded) is not str):
                return 2
            raw = base64.b64decode(encoded, validate=True)
            total += len(raw)
            if total > 64 * 1024:
                return 2
            seen.add(name.casefold())
            path = root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(raw)
        # Fixed runner; no model-supplied command, flags or environment.
        # Load exactly the selected file, not every matching basename below it.
        # Empty or wholly skipped suites must not produce successful evidence.
        bootstrap = (
            "import importlib.util,os,sys,unittest; "
            "root=os.getcwd(); sys.path.insert(0,root); "
            "path=sys.argv[1]; name=path[:-3].replace('/','.'); "
            "spec=importlib.util.spec_from_file_location(name,os.path.join(root,path)); "
            "module=importlib.util.module_from_spec(spec); sys.modules[name]=module; "
            "spec.loader.exec_module(module); "
            "suite=unittest.defaultTestLoader.loadTestsFromModule(module); "
            "result=unittest.TextTestRunner(verbosity=2).run(suite); "
            "sys.exit(0 if result.testsRun>len(result.skipped) and result.wasSuccessful() else 1)"
        )
        with tempfile.TemporaryFile(dir="/tmp") as output:
            try:
                process = subprocess.run(
                    [sys.executable, "-I", "-B", "-c", bootstrap, test],
                    cwd=root, env={"PATH": "/usr/local/bin:/usr/bin:/bin", "HOME": directory,
                                   "LANG": "C.UTF-8"},
                    stdin=subprocess.DEVNULL, stdout=output, stderr=subprocess.STDOUT,
                    timeout=45, check=False)
                code = process.returncode if 0 <= process.returncode <= 255 else 1
            except subprocess.TimeoutExpired:
                code = 124
            output.seek(0)
            body = output.read(8000).decode("utf-8", errors="replace")
        sys.stdout.write(json.dumps({"protocol": "python-unittest-snapshot-v1",
                                     "exit_code": code, "output": body}, ensure_ascii=False))
        return 0


def machine_suggestions(diagnostic, path, source):
    """Collect complete machine-applicable groups from error diagnostics only."""
    if diagnostic.get("level") != "error":
        return []
    result = []
    for child in [diagnostic] + diagnostic.get("children", [])[:32]:
        if not isinstance(child, dict):
            continue
        spans = [span for span in child.get("spans", []) if isinstance(span, dict)
                 and span.get("suggested_replacement") is not None]
        if not 1 <= len(spans) <= 8:
            continue
        group = []
        for span in spans:
            start, end = span.get("byte_start"), span.get("byte_end")
            replacement = span.get("suggested_replacement")
            if (span.get("suggestion_applicability") != "MachineApplicable"
                    or span.get("file_name") != str(path) or span.get("expansion") is not None
                    or type(start) is not int or type(end) is not int
                    or not 0 <= start <= end <= len(source)
                    or type(replacement) is not str or len(replacement.encode("utf8")) > 256
                    or "\r" in replacement or "\x00" in replacement):
                break
            group.append({"start": start, "end": end, "replacement": replacement})
        if len(group) == len(spans) and group not in result:
            result.append(group)
        if len(result) >= 4:
            break
    return result


def collect_primary_locations(diagnostic, path, locations):
    """Typed local primary spans, shared by std-only and dependency checks."""
    if diagnostic.get("level") != "error":
        return
    code = (diagnostic.get("code") or {}).get("code")
    typed = isinstance(code, str) and re.fullmatch(r"E[0-9]{4}", code)
    for span in diagnostic.get("spans", []):
        if len(locations) >= 16:
            break
        if (not isinstance(span, dict) or span.get("is_primary") is not True
                or span.get("file_name") != str(path)):
            continue
        line_no, column = span.get("line_start"), span.get("column_start")
        if (type(line_no) is int and 1 <= line_no <= 65536
                and type(column) is int and 1 <= column <= 65536):
            entry = {"code": code if typed else "syntax", "line": line_no, "column": column}
            if entry not in locations:
                locations.append(entry)

def run_rust_metadata(data):
    """Fixed dependency-free compiler invocation; no linking or execution."""
    import hashlib
    if set(data) != {"protocol", "source"} or type(data["source"]) is not str:
        return 2
    source = data["source"].encode("utf-8")
    if not source or len(source) > 64 * 1024:
        return 2
    receipt = {"protocol": "rust-metadata-v1", "sha256": hashlib.sha256(source).hexdigest(),
               "compiler": "1.85.1", "state": "blocked", "codes": [], "locations": [], "suggestions": []}
    with tempfile.TemporaryDirectory(dir="/tmp") as directory:
        root = Path(directory)
        path = root / "candidate.rs"
        path.write_bytes(source)
        env = {"PATH": "/usr/local/bin:/usr/bin:/bin", "HOME": directory,
               "LANG": "C.UTF-8", "RUSTUP_AUTO_INSTALL": "0"}
        try:
            version = subprocess.run(["/usr/local/bin/rustc", "--version"], cwd=root,
                                     env=env, capture_output=True, timeout=5, check=False)
            if version.returncode != 0 or not version.stdout.startswith(b"rustc 1.85.1 "):
                raise ValueError("compiler")
            with tempfile.TemporaryFile(dir="/tmp") as output:
                result = subprocess.run(
                    ["/usr/local/bin/rustc", "--edition=2021", "--crate-type=lib",
                     "--emit=metadata", "--error-format=json", "-F", "unsafe_code",
                     "-o", str(root / "candidate.rmeta"), str(path)],
                    cwd=root, env=env, stdin=subprocess.DEVNULL, stdout=output,
                    stderr=subprocess.STDOUT, timeout=40, check=False)
                receipt["state"] = ("compiled" if result.returncode == 0
                                    and (root / "candidate.rmeta").is_file()
                                    else "failed" if result.returncode > 0 else "blocked")
                output.seek(0)
                codes = set()
                for line in output.read(64 * 1024).splitlines():
                    try:
                        diagnostic = json.loads(line)
                        code = (diagnostic.get("code") or {}).get("code")
                        if diagnostic.get("level") != "error":
                            continue
                        typed = isinstance(code, str) and re.fullmatch(r"E[0-9]{4}", code)
                        if typed:
                            codes.add(code)
                        if len(receipt["suggestions"]) < 4:
                            for group in machine_suggestions(diagnostic, path, source):
                                if group not in receipt["suggestions"] and len(receipt["suggestions"]) < 4:
                                    receipt["suggestions"].append(group)
                        collect_primary_locations(diagnostic, path, receipt["locations"])
                    except (ValueError, TypeError, AttributeError):
                        pass
                receipt["codes"] = sorted(codes)[:32]
                if receipt["state"] != "failed" or len(json.dumps(receipt["suggestions"])) > 6000:
                    receipt["suggestions"] = []
        except (OSError, ValueError, subprocess.SubprocessError):
            pass
    sys.stdout.write(json.dumps(receipt))
    return 0


def run_transpiler(data):
    """Use only preinstalled, operator-reviewed conversion tools."""
    import hashlib
    if set(data) != {"protocol", "engine", "source"} or type(data["source"]) is not str:
        return 2
    commands = {"py2many": ["/usr/local/bin/py2many", "--rust", "candidate.py"],
                "depyler": ["/usr/local/bin/depyler", "transpile", "candidate.py"]}
    engine = data["engine"]
    if type(engine) is not str or engine not in commands:
        return 2
    source = data["source"].encode("utf8")
    if not source or len(source) > 16*1024:
        return 2
    with tempfile.TemporaryDirectory(dir="/tmp") as directory:
        root = Path(directory)
        (root / "candidate.py").write_bytes(source)
        env = {"PATH": "/usr/local/bin:/usr/bin:/bin", "HOME": directory,
               "LANG": "C.UTF-8", "RUSTUP_AUTO_INSTALL": "0",
               "CARGO_NET_OFFLINE": "true", "PYTHONNOUSERSITE": "1"}
        try:
            with tempfile.TemporaryFile(dir="/tmp") as output:
                process = subprocess.run(commands[engine], cwd=root, env=env,
                    stdin=subprocess.DEVNULL, stdout=output, stderr=subprocess.STDOUT,
                    timeout=30, check=False)
            target = root / "candidate.rs"
            if process.returncode or target.is_symlink() or not target.is_file():
                return 2
            with target.open("rb") as stream:
                code = stream.read(12*1024+1)
            if not code or len(code) > 12*1024:
                return 2
            code.decode("utf8")
            sys.stdout.write(json.dumps({"protocol": "python-rust-transpile-v1", "engine": engine,
                "source_sha256": hashlib.sha256(source).hexdigest(),
                "rust_b64": base64.b64encode(code).decode("ascii")}))
            return 0
        except (OSError, ValueError, subprocess.SubprocessError):
            return 2


def prepare_cargo_metadata():
    """Image-build only: compile reviewed locked dependencies, never candidate text."""
    import hashlib
    import shutil
    profile = Path("/opt/blackchpok/rust-deps")
    destination = profile / "precompiled"
    manifest = (profile / "Cargo.toml").read_bytes()
    lock = (profile / "Cargo.lock").read_bytes()
    pin = hashlib.sha256(len(manifest).to_bytes(8, "big") + manifest + lock).hexdigest()
    if not destination.is_dir() or any(destination.iterdir()):
        raise ValueError("Expected fresh metadata directory")
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        (root / "Cargo.toml").write_bytes(manifest)
        (root / "Cargo.lock").write_bytes(lock)
        (root / "src").mkdir()
        (root / "src/lib.rs").write_text("pub fn fixture() {}\n", encoding="ascii")
        home = root / "cargo-home"
        home.mkdir()
        (home / "config.toml").write_text(
            '[source.crates-io]\nreplace-with = "reviewed-vendor"\n'
            '[source.reviewed-vendor]\ndirectory = "/opt/blackchpok/rust-deps/vendor"\n'
            '[net]\noffline = true\n', encoding="utf8")
        env = {"PATH": "/usr/local/bin:/usr/bin:/bin", "HOME": directory,
               "CARGO_HOME": str(home), "CARGO_TARGET_DIR": str(root / "target"),
               "RUSTC": "/usr/local/bin/rustc", "LANG": "C.UTF-8",
               "CARGO_NET_OFFLINE": "true", "RUSTUP_AUTO_INSTALL": "0"}
        version = subprocess.check_output(["/usr/local/bin/rustc", "--version"], env=env, cwd=root, timeout=5)
        if not version.startswith(b"rustc 1.85.1 "):
            raise ValueError("Compiler mismatch")
        cargo = ["/usr/local/bin/cargo"]
        host_info = subprocess.check_output(["/usr/local/bin/rustc", "-vV"], env=env, cwd=root, timeout=5)
        if b"host: x86_64-unknown-linux-gnu" not in host_info.splitlines():
            raise ValueError("Precompiled profile requires the reviewed x86_64 Linux target")
        meta = json.loads(subprocess.check_output(cargo + ["metadata", "--locked", "--offline",
            "--format-version", "1", "--filter-platform", "x86_64-unknown-linux-gnu"],
            cwd=root, env=env, timeout=60))
        if any("proc-macro" in target["kind"] for pkg in meta["packages"] for target in pkg["targets"]):
            raise ValueError("Procedural macros not permitted in precompiled profile")
        root_id = meta["resolve"]["root"]
        direct = {dep["name"]: dep["pkg"] for node in meta["resolve"]["nodes"] if node["id"] == root_id
                  for dep in node["deps"]}
        if not direct or len(direct) > 128:
            raise ValueError("Invalid direct dependency inventory")
        messages = subprocess.check_output(cargo + ["check", "--locked", "--offline",
            "--lib", "--jobs", "1", "--message-format=json"], cwd=root, env=env, timeout=600)
        if (root / "Cargo.lock").read_bytes() != lock:
            raise ValueError("Lock changed")
        artifacts = {}
        deps = (root / "target/debug/deps").resolve(strict=True)
        for line in messages.splitlines():
            try:
                row = json.loads(line)
            except ValueError:
                continue
            if row.get("reason") != "compiler-artifact" or row.get("package_id") == root_id:
                continue
            if "proc-macro" in row["target"]["kind"]:
                raise ValueError("Unexpected procedural macro")
            for filename in row["filenames"]:
                path = Path(filename)
                if path.suffix != ".rmeta":
                    continue
                if path.resolve(strict=True) != path or path.parent != deps or not path.is_file():
                    raise ValueError("Invalid metadata artifact")
                if not re.fullmatch(r"lib[A-Za-z0-9_]+-[a-f0-9]+\.rmeta", path.name):
                    raise ValueError("Unexpected metadata name")
                target = destination / path.name
                if not target.exists():
                    shutil.copyfile(path, target)
                artifacts[row["package_id"]] = path.name
        externs = {name: artifacts[pkg] for name, pkg in direct.items()}
        if not externs:
            raise ValueError("No direct dependency metadata")
        (destination / "index.json").write_text(json.dumps({"profile": pin, "externs": externs},
            sort_keys=True), encoding="utf8")
    return 0


def precompiled_cargo_args(directory, pin):
    """Resolve only immutable, image-provisioned metadata; no generated flags."""
    index = json.loads((directory / "index.json").read_text(encoding="utf8"))
    externs = index.get("externs")
    if (index.get("profile") != pin or not isinstance(externs, dict)
            or not 1 <= len(externs) <= 128):
        raise ValueError("Precompiled profile mismatch")
    args = ["-L", "dependency=" + str(directory)]
    for name, filename in sorted(externs.items()):
        if (not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", name)
                or not isinstance(filename, str)
                or not re.fullmatch(r"lib[A-Za-z0-9_]+-[a-f0-9]+\.rmeta", filename)):
            raise ValueError("Invalid precompiled metadata index")
        artifact = directory / filename
        if not artifact.is_file() or artifact.is_symlink():
            raise ValueError("Missing precompiled metadata")
        args.extend(["--extern", name + "=" + str(artifact)])
    return args


def run_precompiled_cargo(source, pin, directory, receipt):
    args = precompiled_cargo_args(directory, pin)
    with tempfile.TemporaryDirectory(dir="/tmp") as temporary:
        root = Path(temporary)
        candidate = root / "candidate.rs"
        candidate.write_bytes(source)
        env = {"PATH": "/usr/local/bin:/usr/bin:/bin", "HOME": temporary,
               "LANG": "C.UTF-8", "RUSTUP_AUTO_INSTALL": "0"}
        version = subprocess.check_output(["/usr/local/bin/rustc", "--version"], cwd=root, env=env, timeout=5)
        if not version.startswith(b"rustc 1.85.1 "):
            raise ValueError("Compiler mismatch")
        with tempfile.TemporaryFile(dir="/tmp") as output:
            result = subprocess.run(["/usr/local/bin/rustc", "--edition=2021", "--crate-type=lib",
                "--emit=metadata", "--error-format=json", "-F", "unsafe_code",
                "-o", str(root / "candidate.rmeta"), *args, str(candidate)], cwd=root, env=env,
                stdin=subprocess.DEVNULL, stdout=output, stderr=subprocess.STDOUT,
                timeout=40, check=False)
            output.seek(0)
            diagnostics = output.read(256*1024)
        codes = set()
        for line in diagnostics.splitlines():
            try:
                row = json.loads(line)
                code = (row.get("code") or {}).get("code")
                if row.get("level") == "error" and isinstance(code, str) and re.fullmatch(r"E[0-9]{4}", code):
                    codes.add(code)
                collect_primary_locations(row, candidate, receipt.setdefault("locations", []))
                groups = receipt.setdefault("suggestions", [])
                if len(groups) < 4:
                    for group in machine_suggestions(row, candidate, source):
                        if group not in groups and len(groups) < 4:
                            groups.append(group)
            except (ValueError, TypeError, AttributeError):
                pass
        receipt["state"] = ("compiled" if result.returncode == 0 and (root / "candidate.rmeta").is_file()
                            else "failed" if result.returncode > 0 else "blocked")
        receipt["codes"] = sorted(codes)[:32]
        if receipt["state"] != "failed" or len(json.dumps(receipt.get("suggestions", []))) > 6000:
            receipt["suggestions"] = []


def run_cargo_check(data):
    import hashlib
    if (set(data) != {"protocol", "source", "profile"} or type(data["source"]) is not str
            or type(data["profile"]) is not str or not re.fullmatch(r"[a-f0-9]{64}", data["profile"])):
        return 2
    source = data["source"].encode("utf8")
    if not source or len(source) > 64*1024:
        return 2
    profile = Path("/opt/blackchpok/rust-deps")
    receipt = {"protocol": "rust-cargo-check-v1", "sha256": hashlib.sha256(source).hexdigest(),
               "profile": data["profile"], "compiler": "1.85.1", "state": "blocked", "codes": []}
    try:
        with (profile / "Cargo.toml").open("rb") as stream:
            manifest = stream.read(64*1024+1)
        with (profile / "Cargo.lock").open("rb") as stream:
            lock = stream.read(512*1024+1)
        digest = hashlib.sha256(len(manifest).to_bytes(8, "big") + manifest + lock).hexdigest()
        if (len(manifest) > 64*1024 or len(lock) > 512*1024 or digest != data["profile"]
                or not (profile / "vendor").is_dir()):
            raise ValueError("profile")
        precompiled = profile / "precompiled"
        if precompiled.is_dir():
            run_precompiled_cargo(source, digest, precompiled, receipt)
            sys.stdout.write(json.dumps(receipt))
            return 0
        with tempfile.TemporaryDirectory(dir="/tmp") as directory:
            root = Path(directory)
            (root / "Cargo.toml").write_bytes(manifest)
            (root / "Cargo.lock").write_bytes(lock)
            (root / "src").mkdir()
            (root / "src/lib.rs").write_bytes(b"#![forbid(unsafe_code)]\n" + source)
            home = root / "cargo-home"
            home.mkdir()
            (home / "config.toml").write_text(
                '[source.crates-io]\nreplace-with = "reviewed-vendor"\n'
                '[source.reviewed-vendor]\ndirectory = "/opt/blackchpok/rust-deps/vendor"\n'
                '[net]\noffline = true\n', encoding="utf8")
            env = {"PATH": "/usr/local/bin:/usr/bin:/bin", "HOME": directory,
                   "CARGO_HOME": str(home), "CARGO_TARGET_DIR": str(root / "target"),
                   "RUSTC": "/usr/local/bin/rustc", "LANG": "C.UTF-8",
                   "CARGO_NET_OFFLINE": "true", "RUSTUP_AUTO_INSTALL": "0"}
            version = subprocess.run(["/usr/local/bin/rustc", "--version"], cwd=root, env=env,
                                     capture_output=True, timeout=5, check=False)
            if version.returncode or not version.stdout.startswith(b"rustc 1.85.1 "):
                raise ValueError("compiler")
            with tempfile.TemporaryFile(dir="/tmp") as output:
                result = subprocess.run(["/usr/local/bin/cargo", "check", "--locked", "--offline",
                    "--lib", "--jobs", "1", "--message-format=json"], cwd=root, env=env,
                    stdin=subprocess.DEVNULL, stdout=output, stderr=subprocess.STDOUT,
                    timeout=45, check=False)
                output.seek(0)
                codes = set()
                for line in output.read(256*1024).splitlines():
                    try:
                        entry = json.loads(line)
                        message = entry.get("message") or {}
                        code = (message.get("code") or {}).get("code")
                        if message.get("level") == "error" and isinstance(code, str) and re.fullmatch(r"E[0-9]{4}", code):
                            codes.add(code)
                    except (ValueError, TypeError, AttributeError):
                        pass
                if (root / "Cargo.lock").read_bytes() == lock:
                    receipt["state"] = "compiled" if result.returncode == 0 else "failed" if codes else "blocked"
                    receipt["codes"] = sorted(codes)[:32]
    except (OSError, ValueError, subprocess.SubprocessError):
        pass
    sys.stdout.write(json.dumps(receipt))
    return 0


def main():
    raw = sys.stdin.buffer.read(MAX_INPUT + 1)
    if len(raw) > MAX_INPUT:
        return 2
    try:
        data = json.loads(raw.decode("utf-8"))
        if type(data) is not dict:
            return 2
        if data.get("protocol") == "python-unittest-snapshot-v1":
            return run_snapshot(data)
        if data.get("protocol") == "rust-metadata-v1":
            return run_rust_metadata(data)
        if data.get("protocol") == "python-rust-transpile-v1":
            return run_transpiler(data)
        if data.get("protocol") == "rust-cargo-check-v1":
            return run_cargo_check(data)
        if set(data) != {"code", "arguments"}:
            return 2
        if type(data["code"]) is not str or type(data["arguments"]) is not dict:
            return 2
        namespace = {"__name__": "custom_tool"}
        exec(compile(data["code"], "<reviewed-tool>", "exec"), namespace)
        func = namespace.get("run")
        if not callable(func):
            return 2
        result = func(**data["arguments"])
        sys.stdout.write(result if isinstance(result, str) else json.dumps(result, ensure_ascii=False))
        return 0
    except Exception:
        return 3


if __name__ == "__main__":
    raise SystemExit(prepare_cargo_metadata() if sys.argv[1:] == ["--prepare-cargo"] else main())
