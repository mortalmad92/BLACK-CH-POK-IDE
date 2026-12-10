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


class OutlineTreeTests(unittest.TestCase):
    def test_wide_tree_stops_consuming_children_at_limit(self):
        import ast
        from unittest.mock import patch
        from blackchpok_ide.ast_index import tree_rows

        tree = ast.Module(body=[ast.Pass() for _ in range(10000)], type_ignores=[])
        original = ast.iter_child_nodes
        consumed = []

        def tracked(node):
            for child in original(node):
                consumed.append(child)
                yield child

        with patch.object(ast, "iter_child_nodes", tracked):
            rows = tree_rows(tree, limit=3)
        self.assertEqual(rows, [(0, "Module", ""), (1, "Pass", ""),
                                (1, "Pass", "")])
        self.assertEqual(len(consumed), 2)

    def test_nested_prefix_and_empty_limits(self):
        import ast
        from blackchpok_ide.ast_index import tree_rows

        tree = ast.parse("if True:\n    pass\npass\n")
        full = tree_rows(tree, limit=100)
        self.assertEqual(full, [(0, "Module", ""), (1, "If", ""),
                                (2, "Constant", ""), (2, "Pass", ""),
                                (1, "Pass", "")])
        for limit in range(-1, len(full) + 2):
            with self.subTest(limit=limit):
                self.assertEqual(tree_rows(tree, limit=limit), full[:max(0, limit)])
        self.assertEqual(tree_rows(None), [])

    def test_root_only_never_enumerates_children(self):
        import ast
        from unittest.mock import patch
        from blackchpok_ide.ast_index import tree_rows

        tree = ast.Module(body=[ast.Pass()], type_ignores=[])
        with patch.object(ast, "iter_child_nodes", side_effect=AssertionError):
            self.assertEqual(tree_rows(tree, limit=1), [(0, "Module", "")])
            self.assertEqual(tree_rows(tree, limit=0), [])


class OutlineCacheTests(unittest.TestCase):
    def setUp(self):
        from blackchpok_ide import ast_index
        self.index = ast_index
        self.index.clear_cache()
        self.addCleanup(self.index.clear_cache)

    def test_hot_entry_survives_eviction(self):
        index = self.index
        for i in range(index._CACHE_LIMIT):
            index._remember(str(i), index.Analysis(digest=str(i)))
        hot = index._cache_get("0")
        index._remember("new", index.Analysis(digest="new"))
        self.assertIs(index._cache_get("0"), hot)
        self.assertIsNone(index._cache_get("1"))
        self.assertEqual(len(index._CACHE), index._CACHE_LIMIT)

    def test_replacing_entry_at_capacity_does_not_evict_other_entry(self):
        index = self.index
        for i in range(index._CACHE_LIMIT):
            index._remember(str(i), index.Analysis(digest=str(i)))
        replacement = index.Analysis(digest="replacement")
        index._remember("5", replacement)
        self.assertIs(index._cache_get("5"), replacement)
        self.assertIsNotNone(index._cache_get("0"))
        self.assertEqual(len(index._CACHE), index._CACHE_LIMIT)

    def test_clear_and_missing_lookup(self):
        index = self.index
        index._remember("one", index.Analysis(digest="one"))
        self.assertIsNone(index._cache_get("missing"))
        index.clear_cache()
        self.assertIsNone(index._cache_get("one"))
        self.assertEqual(len(index._CACHE), 0)

    def test_analyse_refreshes_recency_and_bypass_does_not(self):
        index = self.index
        texts = [f"value = {i}" for i in range(index._CACHE_LIMIT)]
        results = [index.analyse(source) for source in texts]
        self.assertIs(index.analyse(texts[0]), results[0])
        self.assertIsNot(index.analyse(texts[1], use_cache=False), results[1])
        index.analyse("new_value = 999")
        self.assertIs(index.analyse(texts[0]), results[0])
        self.assertIsNot(index.analyse(texts[1]), results[1])


class OutlineCacheWeightTests(unittest.TestCase):
    def setUp(self):
        from blackchpok_ide import ast_index
        self.index = ast_index
        self.index.clear_cache()
        self.addCleanup(self.index.clear_cache)

    def test_weight_budget_evicts_least_recently_used(self):
        from unittest.mock import patch
        index = self.index
        with patch.multiple(index, _CACHE_MAX_SOURCE_CHARS=8,
                            _CACHE_TOTAL_SOURCE_CHARS=10):
            a, b, c = (index.Analysis(digest=k) for k in ("a", "b", "c"))
            index._remember("a", a, source_chars=4)
            index._remember("b", b, source_chars=4)
            self.assertIs(index._cache_get("a"), a)
            index._remember("c", c, source_chars=4)
            self.assertIsNone(index._cache_get("b"))
            self.assertIs(index._cache_get("a"), a)
            self.assertIs(index._cache_get("c"), c)
            self.assertEqual(sum(entry[1] for entry in index._CACHE.values()), 8)

    def test_oversized_entry_does_not_evict_hot_entry(self):
        from unittest.mock import patch
        index = self.index
        with patch.multiple(index, _CACHE_MAX_SOURCE_CHARS=4,
                            _CACHE_TOTAL_SOURCE_CHARS=8):
            a = index.Analysis(digest="a")
            index._remember("a", a, source_chars=4)
            index._remember("large", index.Analysis(digest="large"), source_chars=5)
            self.assertIs(index._cache_get("a"), a)
            self.assertIsNone(index._cache_get("large"))

    def test_replacement_and_clear_accounting(self):
        from unittest.mock import patch
        index = self.index
        with patch.multiple(index, _CACHE_MAX_SOURCE_CHARS=8,
                            _CACHE_TOTAL_SOURCE_CHARS=10):
            index._remember("a", index.Analysis(digest="a"), source_chars=6)
            index._remember("b", index.Analysis(digest="b"), source_chars=4)
            new = index.Analysis(digest="new")
            index._remember("a", new, source_chars=2)
            self.assertIs(index._cache_get("a"), new)
            self.assertIsNotNone(index._cache_get("b"))
            self.assertEqual(sum(entry[1] for entry in index._CACHE.values()), 6)
            index.clear_cache()
            self.assertEqual(sum(entry[1] for entry in index._CACHE.values()), 0)

    def test_entry_limit_still_applies(self):
        index = self.index
        for i in range(index._CACHE_LIMIT + 1):
            index._remember(str(i), index.Analysis(digest=str(i)), source_chars=1)
        self.assertEqual(len(index._CACHE), index._CACHE_LIMIT)
        self.assertIsNone(index._cache_get("0"))

    def test_large_valid_source_is_analyzed_but_not_cached(self):
        from unittest.mock import patch
        index = self.index
        source = "value = 1234567890\n"
        with patch.object(index, "_CACHE_MAX_SOURCE_CHARS", 16):
            result = index.analyse(source)
            self.assertTrue(result.ok)
            self.assertIsNotNone(result.tree)
            self.assertEqual([symbol.name for symbol in result.variables], ["value"])
            self.assertIsNone(index._cache_get(index.digest(source)))
            self.assertIsNot(index.analyse(source), result)

    def test_large_invalid_source_preserves_diagnostics_without_caching(self):
        from unittest.mock import patch
        index = self.index
        source = "value = (\n" + " " * 30
        with patch.object(index, "_CACHE_MAX_SOURCE_CHARS", 16):
            result = index.analyse(source)
            self.assertFalse(result.ok)
            self.assertIsNotNone(result.problem)
            self.assertEqual(result.problem.line, 1)
            self.assertIsNone(index._cache_get(index.digest(source)))
            self.assertIsNot(index.analyse(source), result)


if __name__ == "__main__":
    unittest.main()
