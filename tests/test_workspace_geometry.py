"""Regression tests for geometry used by the actual workspace."""
import unittest

from blackchpok_ide.workspace_geometry import pane_widths, pane_spans, migrate_shell_layout
from blackchpok_ide.layout import Layout


class WorkspaceGeometryTests(unittest.TestCase):
    def test_web_layout_reserves_editor(self):
        roles = ["chat", "editor", "context", "preview"]
        sizes = pane_widths(2400, roles, {"chat": 1600, "context": 360, "preview": 1000})
        self.assertEqual(sum(sizes), 2400)
        self.assertGreaterEqual(sizes[1], 720)
        self.assertLessEqual(sizes[0], 768)
        self.assertGreaterEqual(sizes[3], 380)

    def test_narrow_window_does_not_collapse_visible_panes(self):
        for width in (600, 900, 1200):
            sizes = pane_widths(width, ["chat", "editor", "context", "preview"], {})
            self.assertEqual(sum(sizes), width)
            self.assertTrue(all(v > 0 for v in sizes))

    def test_ultrawide_preview_can_exceed_old_720_limit(self):
        sizes = pane_widths(3000, ["chat", "editor", "preview"],
                            {"chat": 400, "preview": 1100})
        self.assertEqual(sizes, [400, 1500, 1100])

    def test_chat_only_fills_remaining_space(self):
        self.assertEqual(pane_widths(1000, ["chat", "context"], {"context": 200}),
                         [800, 200])

    def test_pane_widths_independent_of_order(self):
        self.assertEqual(pane_widths(1600, ["editor", "chat"], {"chat": 400}),
                         [1200, 400])

    def test_sash_coordinates_when_browser_visible(self):
        self.assertEqual(pane_spans(2000, ["chat", "editor", "context", "preview"],
                                   [400, 1000, 1240]),
                         {"chat": 400, "editor": 600, "context": 240, "preview": 760})

    def test_sash_coordinates_when_chat_hidden(self):
        self.assertEqual(pane_spans(1200, ["editor", "preview"], [700]),
                         {"editor": 700, "preview": 500})

    def test_invalid_sashes_are_not_saved(self):
        self.assertEqual(pane_spans(1200, ["chat", "editor", "preview"], [800, 200]), {})
        self.assertEqual(pane_spans(1200, ["chat", "editor"], []), {})

    def test_shell_migration_limits_oversized_legacy_chat_once(self):
        saved = Layout(values={"chat_split": 1600, "composer_height": 800,
                               "sidebar_width": 500, "preview_width": 1000})
        self.assertTrue(migrate_shell_layout(saved))
        self.assertEqual(saved.get("chat_split"), 480)
        self.assertEqual(saved.get("composer_height"), 240)
        self.assertEqual(saved.get("preview_width"), 1000)
        saved.set("chat_split", 650)
        self.assertFalse(migrate_shell_layout(saved))
        self.assertEqual(saved.get("chat_split"), 650)

    def test_new_shell_keeps_editor_larger_than_chat(self):
        chat, editor, context = pane_widths(
            1800, ["chat", "editor", "context"], {"chat": 1400, "context": 240})
        self.assertGreater(editor, chat)
        self.assertLessEqual(chat, int(1800 * .32))
        self.assertEqual(chat + editor + context, 1800)

    def test_ultrawide_profile_chat_preferences(self):
        from blackchpok_ide.layout_profiles import (
            AI_AGENT, CODE_EDITOR, WEB_DEV, MINIMAL, preferred_chat_width)
        self.assertEqual(preferred_chat_width(CODE_EDITOR, 1000), 440)
        self.assertEqual(preferred_chat_width(CODE_EDITOR, 3000), 720)
        self.assertEqual(preferred_chat_width(AI_AGENT, 3000), 860)
        self.assertEqual(preferred_chat_width(WEB_DEV, 3000), 660)
        self.assertEqual(preferred_chat_width(MINIMAL, 3000), 900)
        for profile in (CODE_EDITOR, AI_AGENT, WEB_DEV):
            roles = ["editor", "chat"] + (["preview"] if profile.preview_visible else [])
            sizes = pane_widths(3000, roles, {"chat": preferred_chat_width(profile, 3000),
                                             "preview": profile.preview_width})
            self.assertGreater(sizes[0], sizes[1])
            self.assertEqual(sum(sizes), 3000)

    def test_single_panel(self):
        self.assertEqual(pane_widths(900, ["editor"], {}), [900])
        self.assertEqual(pane_widths(900, [], {}), [])


if __name__ == "__main__":
    unittest.main()
