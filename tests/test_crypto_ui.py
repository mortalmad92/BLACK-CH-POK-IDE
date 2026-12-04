"""Presentation-only contracts; no node, wallet or network is created."""
import unittest
from unittest.mock import Mock
from blackchpok_ide import crypto_ui, theme


class CryptoUITests(unittest.TestCase):
    def test_striping_preserves_semantic_tags(self):
        tags = {"a": ("sender", "tx_in"), "b": ("recipient", "tx_out", "crypto_even")}
        tree = Mock()
        tree.get_children.return_value = ("a", "b")
        def item(iid, option=None, **kw):
            if kw:
                tags[iid] = kw["tags"]
            return tags[iid]
        tree.item.side_effect = item
        crypto_ui.stripe_rows(tree)
        crypto_ui.stripe_rows(tree)
        self.assertEqual(tags["a"], ("sender", "tx_in", "crypto_even"))
        self.assertEqual(tags["b"], ("recipient", "tx_out", "crypto_odd"))

    def test_header_cards_and_table_construct_without_wallet(self):
        import tkinter as tk
        from tkinter import ttk
        try:
            root = tk.Tk()
        except tk.TclError as exc:
            self.skipTest(f"Tk display unavailable: {exc}")
        self.addCleanup(root.destroy)
        root.withdraw()
        old = theme.current_mode()
        self.addCleanup(theme.set_mode, old)
        for mode in ("dark", "light"):
            theme.set_mode(mode)
            host = tk.Frame(root)
            labels, right = crypto_ui.window_header(host, "Network", "Telemetry", "network")
            badge = crypto_ui.status_pill(right, "OFFLINE")
            card, value = crypto_ui.metric_card(host, title="Height", value="3", icon="database")
            value.configure(text="4")
            self.assertEqual(value.cget("text"), "4")
            self.assertEqual(card.cget("background"), theme.BG_CARD)
            self.assertEqual(badge.cget("foreground"), theme.FG_DIM)
            self.assertTrue(labels.winfo_exists())
            tree = ttk.Treeview(host, columns=("value",))
            crypto_ui.configure_table(tree)
            tree.insert("", "end", values=("1",), tags=("tx_in",))
            crypto_ui.stripe_rows(tree)
            self.assertEqual(tree.cget("style"), "Crypto.Treeview")
            host.destroy()


if __name__ == "__main__":
    unittest.main()
