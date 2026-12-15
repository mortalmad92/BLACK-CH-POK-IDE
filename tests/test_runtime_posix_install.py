"""Synthetic POSIX release fixtures; no network or executable payloads."""
import io
import os
from pathlib import Path
import tarfile
import tempfile
import unittest
from unittest.mock import patch

from blackchpok_ide import runtime_posix_install as installer


@unittest.skipUnless(os.name == "posix", "POSIX runtime installation fixtures")
class PosixRuntimeInstallTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.archive = self.root / "release.tar.gz"
        self.target = self.root / "runtime"

    def release(self, *, bad=None):
        with tarfile.open(self.archive, "w:gz") as tar:
            server = tarfile.TarInfo("llama-b1234/llama-server")
            server.mode = 0o755
            server.size = 7
            tar.addfile(server, io.BytesIO(b"fixture"))
            lib = tarfile.TarInfo("llama-b1234/libllama.so.1")
            lib.size = 3
            tar.addfile(lib, io.BytesIO(b"lib"))
            alias = tarfile.TarInfo("llama-b1234/libllama.so")
            alias.type = tarfile.SYMTYPE
            alias.linkname = "libllama.so.1"
            tar.addfile(alias)
            if bad is not None:
                tar.addfile(bad)

    def install(self, *, stop=lambda: False, smoke=lambda path: True):
        return installer.install_archive(self.archive, self.target, tag="b1234",
                                         backend="cpu", stop=stop, smoke=smoke)

    def test_fresh_runtime_published_after_probe_and_internal_alias(self):
        self.release()
        def smoke(path):
            self.assertFalse(self.target.exists())
            self.assertEqual(path.read_bytes(), b"fixture")
            self.assertEqual((path.parent / "libllama.so").read_bytes(), b"lib")
            self.assertFalse((path.parent / "libllama.so").is_symlink())
            return True
        result = self.install(smoke=smoke)
        self.assertEqual(result, self.target / "llama-server")
        self.assertEqual((self.target / "version.txt").read_text(), "b1234")
        self.assertEqual((self.target / "backend.txt").read_text(), "cpu")

    def test_probe_failure_cancellation_and_existing_runtime_preserved(self):
        self.release()
        for kwargs in ({"smoke": lambda path: False}, {"stop": lambda: True}):
            with self.subTest(kwargs=kwargs), self.assertRaises(installer.PosixInstallError):
                self.install(**kwargs)
            self.assertFalse(self.target.exists())
        self.target.mkdir()
        keep = self.target / "keep"
        keep.write_bytes(b"existing")
        with self.assertRaises(installer.PosixInstallError):
            self.install()
        self.assertEqual(keep.read_bytes(), b"existing")

    def test_bad_archive_never_published(self):
        bad_link = tarfile.TarInfo("llama-b1234/bad.so")
        bad_link.type = tarfile.SYMTYPE
        bad_link.linkname = "../../outside"
        fifo = tarfile.TarInfo("llama-b1234/fifo")
        fifo.type = tarfile.FIFOTYPE
        for bad in (tarfile.TarInfo("llama-b1234/../escape"), bad_link, fifo,
                    tarfile.TarInfo("llama-b1234/LLAMA-SERVER")):
            with self.subTest(name=bad.name):
                self.release(bad=bad)
                with self.assertRaises(installer.PosixInstallError):
                    self.install()
                self.assertFalse(self.target.exists())
        self.assertFalse((self.root / "escape").exists())

    def test_expansion_and_alias_target_limits(self):
        self.release()
        with patch.object(installer, "MAX_EXPANDED", 1):
            with self.assertRaises(installer.PosixInstallError):
                self.install()
        missing = tarfile.TarInfo("llama-b1234/missing.so")
        missing.type = tarfile.SYMTYPE
        missing.linkname = "nonexistent.so"
        self.release(bad=missing)
        with self.assertRaises(installer.PosixInstallError):
            self.install()
        self.assertFalse(self.target.exists())

    @unittest.skipUnless(os.name == "posix", "POSIX directory rename semantics")
    def test_empty_existing_directory_replaced_but_concurrent_data_preserved(self):
        self.release()
        self.target.mkdir()
        def raced(path):
            (self.target / "keep").write_bytes(b"concurrent")
            return True
        with self.assertRaises(installer.PosixInstallError):
            self.install(smoke=raced)
        self.assertEqual((self.target / "keep").read_bytes(), b"concurrent")
        (self.target / "keep").unlink()
        self.assertTrue(self.install().is_file())


if __name__ == "__main__":
    unittest.main()
