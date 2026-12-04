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
                    # Lanczos can leave a few low-alpha pixels near a corner.
                    self.assertEqual(image.getchannel("A").getextrema()[0], 0)
                    self.assertGreater(image.getchannel("A").getextrema()[1], 100)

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


class IconWidgetTests(unittest.TestCase):
    def test_icons_belong_to_the_explicit_widget_interpreter(self):
        import tkinter as tk
        from blackchpok_ide import icons, widgets
        try:
            first = tk.Tk()
        except tk.TclError as exc:
            self.skipTest(f"Tk display unavailable: {exc}")
        self.addCleanup(first.destroy)
        first.withdraw()
        second = tk.Tk()
        self.addCleanup(second.destroy)
        second.withdraw()
        a = icons.get_icon("plus", master=first)
        b = icons.get_icon("plus", master=second)
        self.assertIsNot(a, b)
        self.assertIn(str(a), first.tk.splitlist(first.tk.call("image", "names")))
        self.assertIn(str(b), second.tk.splitlist(second.tk.call("image", "names")))
        button = widgets.IconButton(second, "＋", lambda: None)
        self.assertIn(str(button.cget("image")),
                      second.tk.splitlist(second.tk.call("image", "names")))

    def test_semantic_icon_hover_keeps_updated_text_and_callback(self):
        import tkinter as tk
        from unittest.mock import Mock
        from blackchpok_ide import widgets, icons
        try:
            root = tk.Tk()
        except tk.TclError as exc:
            self.skipTest(f"Tk display unavailable: {exc}")
        self.addCleanup(root.destroy)
        self.addCleanup(icons.clear_cache)
        root.withdraw()
        action = Mock()
        button = widgets.HoverLabel(root, text="Old", icon="models", command=action,
                                    fg="#A5AFBC", hover_fg="#FFFFFF",
                                    active_bg="#29463F", active_fg="#83DFC7")
        initial_image = str(button.cget("image"))
        button.configure(text="New model")
        button._on_enter()
        self.assertNotEqual(initial_image, str(button.cget("image")))
        self.assertEqual(button.cget("text"), "New model")
        button._on_release()
        action.assert_called_once()
        button.set_active(True)
        self.assertEqual(button.cget("text"), "New model")
        self.assertEqual(button.cget("foreground"), "#83DFC7")


if __name__ == "__main__":
    unittest.main()
