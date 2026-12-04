"""Outline icons are scalable, transparent and theme-colour aware."""
import unittest
from blackchpok_ide.outline_icons import ICONS, render_icon
from blackchpok_ide.icons import GLYPH_MAP


class OutlineIconTests(unittest.TestCase):
    def test_all_legacy_aliases_have_outline_paths(self):
        self.assertFalse(set(GLYPH_MAP.values()) - set(ICONS))

    def test_all_icons_render_at_common_sizes(self):
        for name in ICONS:
            for size in (12, 16, 22, 32):
                with self.subTest(icon=name, size=size):
                    image = render_icon(name, "#83DFC7", size)
                    self.assertEqual(image.size, (size, size))
                    self.assertEqual(image.mode, "RGBA")
                    self.assertIsNotNone(image.getbbox())
                    self.assertEqual(image.getpixel((0, 0))[3], 0)

    def test_tint_changes_without_changing_alpha(self):
        a = render_icon("chat", "#83DFC7", 22)
        b = render_icon("chat", "#A5AFBC", 22)
        self.assertEqual(a.getchannel("A").tobytes(), b.getchannel("A").tobytes())
        self.assertNotEqual(a.tobytes(), b.tobytes())

    def test_semantic_icons_are_distinct(self):
        names = ("chat", "files", "tasks", "models", "cpu", "wallet", "network",
                 "panel_right", "panel_bottom", "split", "sidebar")
        self.assertEqual(len({render_icon(n, "#FFFFFF", 24).tobytes() for n in names}),
                         len(names))


if __name__ == "__main__":
    unittest.main()
