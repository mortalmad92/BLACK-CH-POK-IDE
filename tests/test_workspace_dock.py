"""Exercise the actual dock controller with real Tk geometry, no model/server."""
import tkinter as tk
from tkinter import ttk
import unittest
from types import SimpleNamespace
from unittest.mock import Mock

from blackchpok_ide.main_window import BlackChpokIDE


class WorkspaceDockTests(unittest.TestCase):
    def setUp(self):
        try:
            self.root = tk.Tk()
        except tk.TclError as exc:
            self.skipTest(f"Tk display unavailable: {exc}")
        self.addCleanup(self.root.destroy)
        self.root.withdraw()
        area = tk.Frame(self.root)
        area.pack(fill="both", expand=True)
        area.rowconfigure(1, weight=1)
        area.columnconfigure(0, weight=1)
        split = ttk.PanedWindow(area, orient="horizontal")
        split.grid(row=1, column=0, sticky="nsew")
        sash = tk.Frame(area, height=6)
        sash.grid(row=2, column=0, sticky="ew")
        sash.grid_remove()
        tabs = ttk.Notebook(area)
        page = tk.Frame(tabs)
        tabs.add(page, text="Terminal")
        self.ui = SimpleNamespace(main_area=area, h_split=split,
                                  bottom_sash=sash, bottom_tabs=tabs,
                                  _dock_maximized=False, _bottom_shown=False,
                                  _bottom_height=220, _sash_after=Mock(),
                                  _highlight_workspace=Mock())
        self.ui._place_bottom = lambda show: BlackChpokIDE._place_bottom(self.ui, show)
        self.ui._set_dock_maximized = lambda enabled: BlackChpokIDE._set_dock_maximized(self.ui, enabled)
        self.page = page

    def test_shared_dock_and_maximize_restore_keep_same_page(self):
        ui = self.ui
        ui._place_bottom(True)
        self.assertEqual(int(ui.bottom_tabs.grid_info()["row"]), 3)
        ui._set_dock_maximized(True)
        self.assertEqual(ui.h_split.winfo_manager(), "")
        self.assertEqual(ui.main_area.grid_rowconfigure(3)["weight"], 1)
        self.assertEqual(ui.bottom_tabs.tabs(), (str(self.page),))
        ui._set_dock_maximized(False)
        self.assertEqual(ui.h_split.winfo_manager(), "grid")
        self.assertEqual(ui.main_area.grid_rowconfigure(1)["weight"], 1)
        self.assertEqual(ui.bottom_tabs.tabs(), (str(self.page),))

    def test_hide_maximized_dock_restores_workspace(self):
        ui = self.ui
        ui._set_dock_maximized(True)
        ui._place_bottom(False)
        self.assertFalse(ui._dock_maximized)
        self.assertFalse(ui._bottom_shown)
        self.assertEqual(ui.h_split.winfo_manager(), "grid")
        self.assertEqual(ui.bottom_tabs.winfo_manager(), "")


if __name__ == "__main__":
    unittest.main()
