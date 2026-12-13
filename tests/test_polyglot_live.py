# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: SEC-01 IDE-06 regression checks for no automatic execution, denied browser authority and source revision changes.
# Remaining: Actual native UI approval, real compilers and process teardown need physical tests.
"""Regression checks for the local Polyglot preview execution boundary."""
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
from urllib.request import Request,urlopen
from urllib.error import HTTPError

from blackchpok_ide.polyglot_live import PolyglotLiveServer


class PolyglotApprovalTests(unittest.TestCase):
    def setUp(self):
        directory=tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root=Path(directory.name)
        self.path=self.root/"main.py"
        self.path.write_text("print('fixture')\n",encoding="utf-8")
        self.server=PolyglotLiveServer()
        self.addCleanup(self.server.close)

    def test_notification_is_preview_only_and_no_host_authority_refuses_run(self):
        with patch("blackchpok_ide.polyglot_live.subprocess.Popen") as spawn:
            url=self.server.notify_file_changed(self.root,self.path)
            self.assertTrue(url)
            self.assertIn("fixture",self.server.snapshot()["code"])
            self.assertFalse(self.server.execute_current())
            spawn.assert_not_called()

    def test_cross_origin_post_is_rejected_without_requesting_native_approval(self):
        def unexpected(*args):
            self.fail("Foreign origin must not request approval")
        url=self.server.notify_file_changed(self.root,self.path,authorize=unexpected)
        with patch.object(self.server,"execute_current") as run:
            request=Request(url+"api/run?gui=0",data=b"",method="POST",
                            headers={"Origin":"https://foreign.invalid"})
            with self.assertRaises(HTTPError) as blocked:
                urlopen(request,timeout=3)
            self.assertEqual(blocked.exception.code,403)
            run.assert_not_called()

    def test_changed_source_requires_new_selection(self):
        self.server.notify_file_changed(self.root,self.path)
        generation=self.server._generation
        old=self.server._raw
        self.server._cancel.clear()
        self.path.write_text("print('changed')\n",encoding="utf-8")
        with self.assertRaises(PermissionError):
            self.server._current(generation,self.root.resolve(),self.path.resolve(),old)
