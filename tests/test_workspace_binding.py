"""Regression: reopening the IDE must not transplant a chat to another project."""
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

from blackchpok_ide.chat_store import ChatStore
from blackchpok_ide.workspace_binding import (
    select_workspace_chat, startup_workspace, workspace_matches)


class WorkspaceBindingTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        # Windows CI can expose TEMP via its 8.3 alias (RUNNER~1).
        # Compare canonical paths, as startup_workspace deliberately resolves them.
        self.root = Path(tmp.name).resolve()
        self.a = self.root / "Проєкт A"
        self.b = self.root / "Проєкт B"
        self.install = self.root / "IDE"
        for path in (self.a, self.b, self.install):
            path.mkdir()
        self.store = ChatStore(self.root / "chats.json")
        self.store.save = Mock()

    def test_explicit_profile_isolates_shared_memory_from_portable_data(self):
        from blackchpok_ide.config import shared_memory_dir
        with patch.dict("os.environ", {"BLACKCHPOK_HOME": str(self.a)}):
            self.assertEqual(shared_memory_dir(), self.a)
        with patch.dict("os.environ", {"BLACKCHPOK_HOME": ""}), patch(
                "blackchpok_ide.config.resource_dir", return_value=self.install):
            self.assertEqual(shared_memory_dir(), self.install / "userdata")

    def test_no_argument_restores_active_project_not_stale_setting(self):
        self.assertEqual(startup_workspace(saved=self.b, chosen=True,
                         active_binding=self.a, installation=self.install), self.a)

    def test_missing_active_project_never_falls_back(self):
        self.assertIsNone(startup_workspace(saved=self.b, chosen=True,
                          active_binding=self.root / "missing",
                          installation=self.install))

    def test_first_start_never_creates_fallback(self):
        self.assertIsNone(startup_workspace(saved=self.b, chosen=False))
        self.assertFalse((self.root / "BlackChpokProjects").exists())

    def test_explicit_project_wins_but_invalid_is_rejected(self):
        self.assertEqual(startup_workspace(explicit=self.b, active_binding=self.a), self.b)
        with self.assertRaises(ValueError):
            startup_workspace(explicit=self.root / "missing", saved=self.a, chosen=True)
        with self.assertRaises(ValueError):
            startup_workspace(explicit=self.install, installation=self.install)

    def test_saved_workspace_without_active_chat(self):
        self.assertEqual(startup_workspace(saved=self.a, chosen=True), self.a)
        self.assertIsNone(startup_workspace(saved=self.install, chosen=True,
                          installation=self.install))

    def test_switching_project_selects_its_chat_without_mutation(self):
        b = self.store.create(title="B", workspace=str(self.b))
        a = self.store.create(title="A", workspace=str(self.a))
        self.assertEqual(select_workspace_chat(self.store, self.b).id, b.id)
        self.assertEqual(a.workspace, str(self.a))
        self.assertEqual(b.workspace, str(self.b))
        self.assertEqual(self.store.active_id, b.id)

    def test_new_workspace_uses_draft_not_foreign_history(self):
        a = self.store.create(title="A", workspace=str(self.a))
        self.assertIsNone(select_workspace_chat(self.store, self.b))
        self.assertEqual(self.store.active_id, "")
        self.assertEqual(a.workspace, str(self.a))

    def test_runtime_identity_checks_every_participant(self):
        self.assertTrue(workspace_matches(self.a, self.a, self.a, self.a, self.a))
        self.assertFalse(workspace_matches(self.a, self.a, self.b, self.a))
        self.assertFalse(workspace_matches(self.a, self.a, ""))
        self.assertFalse(workspace_matches("", self.a))
        self.assertFalse(workspace_matches(self.root / "missing", self.root / "missing"))


if __name__ == "__main__":
    unittest.main()
