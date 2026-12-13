# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: SEC-01 IDE-06 regression checks for no automatic execution, browser authority, source/dependency/interpreter revisions, permission revocation and shutdown.
# Remaining: Actual native UI approval, real compilers and process teardown need physical tests.
"""Regression checks for the local Polyglot preview execution boundary."""
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
from urllib.request import Request,urlopen
from urllib.error import HTTPError
from urllib.parse import urlsplit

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

    def test_old_capability_cannot_read_new_selection(self):
        old_url=self.server.notify_file_changed(self.root,self.path)
        self.server.clear_selection()
        new_url=self.server.notify_file_changed(self.root,self.path)
        self.assertNotEqual(old_url,new_url)
        with self.assertRaises(HTTPError) as blocked:
            urlopen(old_url+"api/state",timeout=3)
        self.assertEqual(blocked.exception.code,403)
        with urlopen(new_url+"api/state",timeout=3) as response:
            self.assertIn(b"fixture",response.read())

    def test_stale_browser_command_cannot_launch_or_stop_new_selection(self):
        url=self.server.notify_file_changed(self.root,self.path)
        old_generation=self.server.snapshot()["generation"]
        self.server.notify_file_changed(self.root,self.path)
        parts=urlsplit(url)
        headers={"Origin":f"{parts.scheme}://{parts.netloc}"}
        with patch.object(self.server,"execute_current") as run:
            for route in ("run?gui=0&","stop?","toggle_auto?"):
                request=Request(url+"api/"+route+f"generation={old_generation}",
                                data=b"",method="POST",headers=headers)
                with self.assertRaises(HTTPError) as blocked:
                    urlopen(request,timeout=3)
                self.assertEqual(blocked.exception.code,409)
            run.assert_not_called()
        self.assertTrue(self.server.snapshot()["auto_run"])

    def test_selection_revocation_during_source_read_is_rejected(self):
        self.server.notify_file_changed(self.root,self.path)
        generation=self.server._generation
        raw=self.server._raw
        self.server._cancel.clear()
        original=self.server._source
        def revoke(*args):
            result=original(*args)
            self.server.clear_selection()
            return result
        with patch.object(self.server,"_source",side_effect=revoke):
            with self.assertRaises(PermissionError):
                self.server._current(generation,self.root.resolve(),self.path.resolve(),raw)

    def test_inflight_notification_does_not_restore_revoked_selection(self):
        self.server.notify_file_changed(self.root,self.path)
        old_url=self.server.url
        original=self.server._source
        def revoke(*args):
            result=original(*args)
            self.server.clear_selection()
            return result
        with patch.object(self.server,"_source",side_effect=revoke):
            self.assertEqual(self.server.notify_file_changed(self.root,self.path),"")
        self.assertEqual(self.server.snapshot()["code"],"")
        self.assertNotEqual(self.server.url,old_url)

    @patch("blackchpok_ide.endpoint_security.scan_findings",return_value=())
    def test_dependencies_reaudited_after_native_approval(self,platform_scan):
        script=self.root/"main.js"
        script.write_text("console.log('fixture');",encoding="utf-8")
        (self.root/"package.json").write_text("{}",encoding="utf-8")
        self.server.notify_file_changed(self.root,script)
        generation=self.server._generation
        self.server._cancel.clear()
        with patch.object(self.server,"_executable",return_value=sys.executable), \
                patch("blackchpok_ide.polyglot_live.guardian_launch.npm_execution_findings",
                      side_effect=[(),("fixture-dependency-changed",)]) as audit, \
                patch("blackchpok_ide.polyglot_live.guardian_launch.record_block"), \
                patch("blackchpok_ide.guardian_npm.environment_findings",return_value=()), \
                patch.object(self.server,"_run_process") as spawn:
            self.server._run_lock.acquire()
            self.server._execute(generation,self.root.resolve(),script.resolve(),
                                 self.server._raw,lambda *args: True,False,lambda root: True)
            self.assertEqual(audit.call_count,2)
            spawn.assert_not_called()
        self.assertIn("Guardian refused dependencies",self.server.snapshot()["output"])

    @patch("blackchpok_ide.endpoint_security.scan_findings",return_value=())
    def test_changed_interpreter_revision_requires_new_approval(self,platform_scan):
        self.server.notify_file_changed(self.root,self.path)
        self.server._cancel.clear()
        with patch.object(self.server,"_interpreter_revision",side_effect=[(1,),(2,)]), \
                patch("blackchpok_ide.guardian_npm.environment_findings",return_value=()), \
                patch.object(self.server,"_run_process") as spawn:
            self.server._run_lock.acquire()
            self.server._execute(self.server._generation,self.root.resolve(),self.path.resolve(),
                                 self.server._raw,lambda *args: True,False,lambda root: True)
            spawn.assert_not_called()
        self.assertIn("Interpreter changed",self.server.snapshot()["output"])

    def test_authorizer_without_live_permission_callback_cannot_run(self):
        self.server.notify_file_changed(self.root,self.path,authorize=lambda *args: True)
        with patch.object(self.server,"_execute") as execute:
            self.assertFalse(self.server.execute_current())
            execute.assert_not_called()

    @patch("blackchpok_ide.endpoint_security.scan_findings",return_value=())
    def test_permission_revoked_during_second_audit_refuses_launch(self,platform_scan):
        self.server.notify_file_changed(self.root,self.path)
        self.server._cancel.clear()
        active=True
        audits=0
        def audit(*args):
            nonlocal active,audits
            audits+=1
            if audits==2:
                active=False
        with patch.object(self.server,"_audit_dependencies",side_effect=audit), \
                patch("blackchpok_ide.guardian_npm.environment_findings",return_value=()), \
                patch.object(self.server,"_run_process") as spawn:
            self.server._run_lock.acquire()
            self.server._execute(self.server._generation,self.root.resolve(),self.path.resolve(),
                                 self.server._raw,lambda *args: True,False,lambda root: active)
            spawn.assert_not_called()
        self.assertEqual(audits,2)
        self.assertIn("permission revoked",self.server.snapshot()["output"])

    def test_process_gate_checks_live_permission_before_spawn(self):
        self.server.notify_file_changed(self.root,self.path)
        self.server._cancel.clear()
        with patch("blackchpok_ide.polyglot_live.subprocess.Popen") as spawn:
            with self.assertRaises(PermissionError):
                self.server._run_process([sys.executable],self.root,{},permitted=lambda: False)
            spawn.assert_not_called()

    def test_closed_server_cannot_restart_from_late_notification(self):
        self.server.notify_file_changed(self.root,self.path)
        self.server.close()
        self.assertEqual(self.server.ensure_started(),"")
        self.assertEqual(self.server.notify_file_changed(self.root,self.path),"")
        self.assertFalse(self.server.running)
        self.assertFalse(self.server.execute_current())

    def test_preview_accepts_trusted_root_alias_without_following_child_links(self):
        import os
        with tempfile.TemporaryDirectory() as folder:
            parent=Path(folder)
            actual=parent/"actual"
            actual.mkdir()
            script=actual/"main.py"
            script.write_text("print('alias')",encoding="utf-8")
            alias=parent/"alias"
            try:
                alias.symlink_to(actual,target_is_directory=True)
            except (OSError,NotImplementedError):
                if os.name=="nt":
                    self.skipTest("Host does not permit directory symlinks")
                raise
            root,target,raw,code=self.server._source(alias,alias/"main.py")
            self.assertEqual(root,actual.resolve())
            self.assertEqual(target,script.resolve())
            self.assertIn("alias",code)
            child=actual/"linked.py"
            child.symlink_to(script)
            with self.assertRaises(PermissionError):
                self.server._source(alias,alias/"linked.py")


    def test_platform_scanner_unavailable_or_blocking_refuses_before_approval(self):
        from unittest.mock import Mock
        for rule in ("amsi-unavailable","amsi-admin-block","amsi-malware","amsi-suspicious"):
            with self.subTest(rule=rule):
                self.server.notify_file_changed(self.root,self.path)
                self.server._cancel.clear()
                approve=Mock(return_value=True)
                with patch("blackchpok_ide.endpoint_security.scan_findings",return_value=(rule,)) as scan, \
                        patch("blackchpok_ide.polyglot_live.guardian_launch.record_block") as record, \
                        patch.object(self.server,"_executable") as interpreter, \
                        patch.object(self.server,"_run_process") as spawn:
                    self.server._run_lock.acquire()
                    self.server._execute(self.server._generation,self.root.resolve(),self.path.resolve(),
                                         self.server._raw,approve,False,lambda root: True)
                    scan.assert_called_once()
                    record.assert_called_once_with("polyglot-source",(rule,))
                    interpreter.assert_not_called()
                    approve.assert_not_called()
                    spawn.assert_not_called()
                self.assertIn(rule,self.server.snapshot()["output"])

    def test_static_source_gate_not_bypassed_by_clean_platform_scanner(self):
        from unittest.mock import Mock
        self.server.notify_file_changed(self.root,self.path)
        self.server._cancel.clear()
        approve=Mock(return_value=True)
        with patch("blackchpok_ide.skill_security.command_findings",return_value=("fixture-static-block",)), \
                patch("blackchpok_ide.endpoint_security.scan_findings",return_value=()) as scan, \
                patch("blackchpok_ide.polyglot_live.guardian_launch.record_block"), \
                patch.object(self.server,"_run_process") as spawn:
            self.server._run_lock.acquire()
            self.server._execute(self.server._generation,self.root.resolve(),self.path.resolve(),
                                 self.server._raw,approve,False,lambda root: True)
            scan.assert_not_called()
            approve.assert_not_called()
            spawn.assert_not_called()
        self.assertIn("fixture-static-block",self.server.snapshot()["output"])
