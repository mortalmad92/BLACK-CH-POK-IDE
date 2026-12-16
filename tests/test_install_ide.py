"""Offline installer regressions: no pip downloads or native model installs."""
import hashlib
import importlib.util
import io
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
import zipfile
from unittest.mock import patch

spec = importlib.util.spec_from_file_location(
    "install_ide", Path(__file__).resolve().parents[1] / "tools/install_ide.py")
installer = importlib.util.module_from_spec(spec)
spec.loader.exec_module(installer)


class InstallerTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        for name in ("main.py", "requirements.txt"):
            (self.root / name).touch()

    def fake_venv(self):
        venv = self.root / ".venv"
        python = venv / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
        python.parent.mkdir(parents=True)
        python.touch()
        (venv / "pyvenv.cfg").touch()
        return python

    def test_subprocess_forces_utf8_even_in_isolated_mode(self):
        python=self.fake_venv()
        with patch.object(installer.subprocess, "run") as run:
            installer._run(python, "-m", "pip", "check", cwd=self.root)
        run.assert_called_once_with([str(python), "-I", "-X", "utf8", "-m", "pip", "check"],
                                    cwd=self.root, env=None, check=True)

    def test_existing_environment_and_check_only_do_not_install(self):
        python = self.fake_venv()
        with patch.object(installer, "_run") as run:
            installer.install(self.root, check_only=True)
        calls = run.call_args_list
        self.assertTrue(all(c.args[0] == python for c in calls))
        self.assertFalse(any("install" in c.args or "venv" in c.args for c in calls))
        self.assertTrue(any("check" in c.args for c in calls))
        self.assertIn("--selftest", calls[-1].args)
        self.assertNotEqual(calls[-1].kwargs["env"]["BLACKCHPOK_HOME"], str(self.root))

    def test_failed_preflight_does_not_create_venv(self):
        with patch.object(installer, "_run", side_effect=subprocess.CalledProcessError(1, "probe")) as run:
            with self.assertRaises(subprocess.CalledProcessError):
                installer.install(self.root)
        self.assertEqual(run.call_count, 1)
        self.assertFalse((self.root / ".venv").exists())

    def test_incomplete_environment_is_preserved(self):
        (self.root / ".venv").mkdir()
        marker = self.root / ".venv" / "keep"
        marker.write_text("preserve", encoding="utf-8")
        with patch.object(installer, "_run") as run:
            with self.assertRaises(ValueError):
                installer.install(self.root)
        run.assert_not_called()
        self.assertEqual(marker.read_text(encoding="utf-8"), "preserve")

    def test_linked_environment_is_rejected_without_mutation(self):
        outside = self.root / "other"
        outside.mkdir()
        try:
            (self.root / ".venv").symlink_to(outside, target_is_directory=True)
        except OSError:
            self.skipTest("Directory symlink unavailable")
        with patch.object(installer, "_run") as run:
            with self.assertRaises(ValueError):
                installer.install(self.root)
        run.assert_not_called()
        self.assertEqual(list(outside.iterdir()), [])

    def test_dependency_failure_blocks_success_and_selftest(self):
        self.fake_venv()
        with patch.object(installer, "_run",
                          side_effect=[None, subprocess.CalledProcessError(1, "pip")]) as run:
            with self.assertRaises(subprocess.CalledProcessError):
                installer.install(self.root)
        self.assertEqual(run.call_count, 2)
        self.assertIn("--require-virtualenv", run.call_args.args)
        self.assertIn("--only-binary=:all:", run.call_args.args)

    def test_unsupported_os_or_libc_blocked_before_network(self):
        from blackchpok_ide import runtime
        for system, machine, libc in (("FreeBSD", "x86_64", ("", "")),
                                      ("Linux", "x86_64", ("musl", "1.2")),
                                      ("Darwin", "ppc", ("", ""))):
            with self.subTest(system=system, machine=machine, libc=libc), \
                    patch.object(runtime.platform, "system", return_value=system), \
                    patch.object(runtime.platform, "machine", return_value=machine), \
                    patch.object(runtime.platform, "libc_ver", return_value=libc), \
                    patch.object(runtime, "latest_runtime_releases") as releases, \
                    patch.object(runtime.EngineInstall, "_fetch_and_extract") as fetch:
                self.assertEqual(runtime.plan_engine_install(None), ([], []))
                self.assertFalse(runtime.EngineInstall({"name": "wrong.zip"}).run_blocking())
                releases.assert_not_called()
                fetch.assert_not_called()

    def test_supported_posix_assets_are_os_arch_and_backend_specific(self):
        from blackchpok_ide import runtime
        names = ["llama-b1234-bin-ubuntu-x64.tar.gz", "llama-b1234-bin-ubuntu-arm64.tar.gz",
                 "llama-b1234-bin-macos-x64.tar.gz", "llama-b1234-bin-macos-arm64.tar.gz",
                 "llama-b1234-bin-win-cpu-x64.zip"]
        releases = [{"tag": "b1234", "assets": [
            {"name": name, "size": 10,
             "url": "https://github.com/ggml-org/llama.cpp/releases/download/b1234/" + name,
             "digest": "sha256:" + "a" * 64} for name in names]}]
        for system, machine, name, backend in (
                ("Linux", "x86_64", names[0], "cpu"),
                ("Linux", "aarch64", names[1], "cpu"),
                ("Darwin", "x86_64", names[2], "cpu"),
                ("Darwin", "arm64", names[3], "metal")):
            with self.subTest(system=system, machine=machine), \
                    patch.object(runtime.platform, "system", return_value=system), \
                    patch.object(runtime.platform, "machine", return_value=machine), \
                    patch.object(runtime.platform, "libc_ver", return_value=("glibc", "2.39")):
                assets, tried = runtime.plan_engine_install(None, releases=releases)
                self.assertEqual(tried, [backend])
                self.assertEqual(len(assets), 1)
                self.assertEqual(assets[0]["name"], name)
                self.assertEqual(assets[0]["digest"], "sha256:" + "a" * 64)

    def test_posix_mismatched_asset_rejected_before_download(self):
        from blackchpok_ide import runtime
        name = "llama-b1234-bin-macos-arm64.tar.gz"
        asset = {"name": name, "tag": "b1234", "size": 10, "backend": "metal",
                 "url": "https://github.com/ggml-org/llama.cpp/releases/download/b1234/" + name,
                 "digest": "sha256:" + "a" * 64}
        with patch.object(runtime.platform, "system", return_value="Linux"), \
                patch.object(runtime.platform, "machine", return_value="x86_64"), \
                patch.object(runtime, "Download") as download:
            with self.assertRaisesRegex(runtime.EngineError, "does not match"):
                runtime.EngineInstall()._install_posix(asset)
            download.assert_not_called()



class RuntimeArchiveTests(unittest.TestCase):
    def setUp(self):
        from blackchpok_ide import runtime
        self.runtime = runtime
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.destination = self.root / "runtime"
        self.destination.mkdir()
        self.archive = self.root / "fixture.zip"

    def asset(self, payload=b"fixture"):
        name = "llama-b1234-bin-win-cpu-x64.zip"
        return {"name": name, "tag": "b1234", "size": len(payload),
                "url": "https://github.com/ggml-org/llama.cpp/releases/download/b1234/" + name,
                "digest": "sha256:" + hashlib.sha256(payload).hexdigest()}

    def test_unverified_or_nonofficial_asset_never_downloads(self):
        for change in ({"digest": ""}, {"size": 0}, {"url": "https://example.org/runtime.zip"},
                       {"name": "../runtime.zip"}):
            with self.subTest(change=change), patch.object(self.runtime, "Download") as download:
                with self.assertRaises(self.runtime.EngineError):
                    self.runtime.EngineInstall()._fetch_and_extract(dict(self.asset(), **change))
                download.assert_not_called()

    def test_hash_size_and_cancellation_gate(self):
        self.archive.write_bytes(b"fixture")
        _, size, digest = self.runtime._validated_runtime_asset(self.asset())
        verify = self.runtime._verify_runtime_archive
        verify(self.archive, size, digest, lambda: False)
        for length, sha, cancelled in ((size + 1, digest, False), (size, "0" * 64, False),
                                       (size, digest, True)):
            with self.subTest(length=length, sha=sha, cancelled=cancelled):
                with self.assertRaises(self.runtime.EngineError):
                    verify(self.archive, length, sha, lambda: cancelled)

    def test_hash_mismatch_blocks_extraction(self):
        job = self.runtime.EngineInstall()
        def fake_download(url, destination, **kwargs):
            class Fake:
                error = ""
                def run_blocking(self):
                    destination.write_bytes(b"corrupt")
                    return True
            return Fake()
        with patch.object(self.runtime, "Download", side_effect=fake_download), \
                patch.object(job, "_extract") as extract:
            with self.assertRaisesRegex(self.runtime.EngineError, "SHA-256"):
                job._fetch_and_extract(self.asset())
            extract.assert_not_called()

    def test_unsafe_archive_members_reject_entire_archive(self):
        for bad in ("../escape.dll", "C:/bad.dll", "folder\\\\bad.dll",
                    "AUX.dll", "valid.DLL", "valid.dll/child"):
            with self.subTest(bad=bad):
                with zipfile.ZipFile(self.archive, "w") as archive:
                    archive.writestr("valid.dll", b"valid")
                    archive.writestr(bad, b"bad")
                with patch.object(self.runtime, "runtime_dir", return_value=self.destination):
                    with self.assertRaises(self.runtime.EngineError):
                        self.runtime.EngineInstall()._extract(self.archive)
                self.assertEqual(list(self.destination.iterdir()), [])

    def test_windows_stages_bundle_and_preserves_populated_runtime(self):
        asset = dict(self.asset(), backend="cpu")
        runtime = self.runtime
        def extract(_asset, *, target):
            (target / "llama-server.exe").write_bytes(b"candidate")
            return True
        job = runtime.EngineInstall()
        with patch.object(runtime.platform, "system", return_value="Windows"), \
                patch.object(runtime.platform, "machine", return_value="x86_64"), \
                patch.object(runtime, "runtime_dir", return_value=self.destination), \
                patch.object(job, "_fetch_and_extract", side_effect=extract) as download, \
                patch.object(job, "_probe_posix", return_value=True):
            job._install_windows([asset])
            self.assertEqual((self.destination / "llama-server.exe").read_bytes(), b"candidate")
            self.assertEqual((self.destination / "backend.txt").read_text(), "cpu")
            with self.assertRaisesRegex(runtime.EngineError, "Existing runtime preserved"):
                job._install_windows([asset])
            download.assert_called_once()
            self.assertEqual((self.destination / "llama-server.exe").read_bytes(), b"candidate")

    def test_windows_failed_probe_leaves_no_live_files(self):
        asset = dict(self.asset(), backend="cpu")
        runtime = self.runtime
        def extract(_asset, *, target):
            (target / "llama-server.exe").write_bytes(b"candidate")
            return True
        job = runtime.EngineInstall()
        with patch.object(runtime.platform, "system", return_value="Windows"), \
                patch.object(runtime.platform, "machine", return_value="x86_64"), \
                patch.object(runtime, "runtime_dir", return_value=self.destination), \
                patch.object(job, "_fetch_and_extract", side_effect=extract), \
                patch.object(job, "_probe_posix", return_value=False):
            with self.assertRaisesRegex(runtime.EngineError, "compatibility probe"):
                job._install_windows([asset])
        self.assertEqual(list(self.destination.iterdir()), [])

    def test_valid_archive_extracts_and_expansion_limit_blocks(self):
        with zipfile.ZipFile(self.archive, "w") as archive:
            archive.writestr("bin/llama-server.exe", b"fixture")
        with patch.object(self.runtime, "runtime_dir", return_value=self.destination):
            with patch.object(self.runtime, "_MAX_RUNTIME_EXPANDED", 1):
                with self.assertRaises(self.runtime.EngineError):
                    self.runtime.EngineInstall()._extract(self.archive)
            self.assertEqual(list(self.destination.iterdir()), [])
            self.runtime.EngineInstall()._extract(self.archive)
        self.assertEqual((self.destination / "bin/llama-server.exe").read_bytes(), b"fixture")


class VerifiedDownloadTests(unittest.TestCase):
    def test_strict_download_rejects_overrun_bad_origin_and_bad_length(self):
        from blackchpok_ide import model_hub
        class Response(io.BytesIO):
            status = 200
            def __init__(self, payload, headers, url):
                super().__init__(payload)
                self.headers, self.url = headers, url
            def geturl(self):
                return self.url

        allowed = "https://release-assets.githubusercontent.com/fixture"
        with tempfile.TemporaryDirectory() as folder:
            for index, (payload, headers, url, expected) in enumerate((
                    (b"abcdef", {}, allowed, False),
                    (b"abc", {"Content-Length": "3"}, "https://example.org/file", False),
                    (b"abc", {"Content-Length": "5"}, allowed, False),
                    (b"ab", {}, allowed, False),
                    (b"abc", {"Content-Length": "3"}, allowed, True))):
                with self.subTest(index=index):
                    destination = Path(folder) / str(index)
                    response = Response(payload, headers, url)
                    with patch.object(model_hub.urllib.request, "urlopen", return_value=response):
                        task = model_hub.Download("https://github.com/fixture", destination,
                                                  expected_size=3, strict_size=True)
                        self.assertEqual(task.run_blocking(), expected)
                    self.assertEqual(destination.exists(), expected)
                    part = destination.with_suffix(".part")
                    if part.exists():
                        self.assertLessEqual(part.stat().st_size, 3)


if __name__ == "__main__":
    unittest.main()
