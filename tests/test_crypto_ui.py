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

    def test_ledger_addresses_use_full_metadata_not_truncated_cells(self):
        sender = "chpok1" + "a" * 48
        recipient = "chpok1" + "b" * 48
        values = (1, "date", "transfer", sender[:10] + "..", recipient[:10] + "..",
                  "1.0", "hash")
        tags = (sender, recipient, "reason", "tx_out", "crypto_even")
        self.assertEqual(crypto_ui.ledger_addresses(values, tags), (sender, recipient))
        self.assertEqual(crypto_ui.ledger_addresses(values, ()), ("", ""))

    def test_wallet_page_keeps_overflow_and_existing_fields_accessible(self):
        import tkinter as tk
        from tkinter import ttk
        try:
            root = tk.Tk()
        except tk.TclError as exc:
            self.skipTest(f"Tk display unavailable: {exc}")
        self.addCleanup(root.destroy)
        root.geometry("680x480")
        notebook = ttk.Notebook(root)
        notebook.pack(fill="both", expand=True)
        page = crypto_ui.ScrollablePage(notebook)
        notebook.add(page, text="Wallet")
        other = ttk.Frame(notebook)
        notebook.add(other, text="Other")
        large = tk.Frame(page.inner, width=1200, height=1200)
        large.pack()
        large.pack_propagate(False)
        entry = tk.Entry(large)
        entry.pack()
        entry.insert(0, "draft")
        root.update()
        page.sync_scrollregion()
        root.update()
        page.canvas.xview_moveto(1)
        page.canvas.yview_moveto(1)
        self.assertAlmostEqual(page.canvas.xview()[1], 1.0)
        self.assertAlmostEqual(page.canvas.yview()[1], 1.0)
        self.assertTrue(page.horizontal.winfo_ismapped())
        self.assertTrue(page.scroll.winfo_ismapped())
        notebook.select(other)
        notebook.select(page)
        root.update()
        self.assertEqual(entry.get(), "draft")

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
