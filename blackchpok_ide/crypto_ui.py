"""Shared presentation components for the BlackChpok network windows.

This module accepts display values and existing widgets only. It never
accesses a wallet, network, authentication state or transaction API.
"""
from __future__ import annotations

import tkinter as tk
from tkinter import ttk
from . import theme, widgets


def window_header(parent, title: str, subtitle: str, icon: str):
    bar = tk.Frame(parent, bg=theme.BG_ALT, padx=18, pady=12)
    bar.pack(fill="x")
    left = tk.Frame(bar, bg=theme.BG_ALT)
    left.pack(side="left", fill="x", expand=True)
    mark = widgets.HoverLabel(left, text="", icon=icon, icon_size=26,
                              bg=theme.BG_ALT, fg=theme.ACCENT, padx=0, pady=0)
    mark.pack(side="left", padx=(0, 12))
    labels = tk.Frame(left, bg=theme.BG_ALT)
    labels.pack(side="left", fill="x", expand=True)
    tk.Label(labels, text=title, bg=theme.BG_ALT, fg=theme.FG_BRIGHT,
             font=theme.font(15, "bold"), anchor="w").pack(fill="x")
    tk.Label(labels, text=subtitle, bg=theme.BG_ALT, fg=theme.FG_DIM,
             font=theme.font(9), anchor="w").pack(fill="x", pady=(3, 0))
    right = tk.Frame(bar, bg=theme.BG_ALT)
    right.pack(side="right")
    tk.Frame(parent, bg=theme.BORDER, height=1).pack(fill="x")
    return labels, right


def metric_card(parent, *, title, value="", subtitle="", accent=None, icon="inspect",
                multiline=False):
    accent = accent or theme.ACCENT
    card = tk.Frame(parent, bg=theme.BG_CARD, highlightbackground=theme.BORDER,
                    highlightthickness=1, padx=14, pady=10)
    header = tk.Frame(card, bg=theme.BG_CARD)
    header.pack(fill="x", pady=(0, 8))
    widgets.HoverLabel(header, text="", icon=icon, icon_size=17, bg=theme.BG_CARD,
                       fg=accent, padx=0, pady=0).pack(side="left", padx=(0, 7))
    tk.Label(header, text=title, bg=theme.BG_CARD, fg=theme.FG_DIM,
             font=theme.font(9, "bold"), anchor="w", justify="left",
             wraplength=260).pack(side="left", fill="x", expand=True)
    label = tk.Label(card, text=value, bg=theme.BG_CARD, fg=theme.FG_BRIGHT,
                     font=theme.font(10 if multiline else 15, "" if multiline else "bold"),
                     justify="left", anchor="w")
    label.pack(fill="x")
    if subtitle:
        tk.Label(card, text=subtitle, bg=theme.BG_CARD, fg=theme.FG_DIM,
                 font=theme.font(9), anchor="w", justify="left",
                 wraplength=260).pack(fill="x", pady=(5, 0))
    return card, label


def status_pill(parent, text, *, kind="neutral"):
    colours = {"neutral": (theme.BG_INPUT, theme.FG_DIM),
               "success": (theme.DIFF_ADD_BG, theme.SUCCESS),
               "warning": (theme.BG_ELEVATED, theme.WARN),
               "error": (theme.DIFF_DEL_BG, theme.ERROR)}
    bg, fg = colours[kind]
    return tk.Label(parent, text=text, bg=bg, fg=fg,
                    font=theme.font(9, "bold"), padx=10, pady=5)


def configure_table(tree):
    """Style only network tables; do not overwrite the IDE's default ttk style."""
    style = ttk.Style(tree)
    style.configure("Crypto.Treeview", background=theme.BG_EDITOR,
                    fieldbackground=theme.BG_EDITOR, foreground=theme.FG,
                    rowheight=32, borderwidth=0, font=theme.font(9))
    style.configure("Crypto.Treeview.Heading", background=theme.BG_ALT,
                    foreground=theme.FG_DIM, relief="flat", padding=(9, 8),
                    font=theme.font(9, "bold"))
    style.map("Crypto.Treeview", background=[("selected", theme.SELECTION)],
              foreground=[("selected", theme.FG_BRIGHT)])
    tree.configure(style="Crypto.Treeview")
    tree.tag_configure("crypto_even", background=theme.BG_EDITOR)
    tree.tag_configure("crypto_odd", background=theme.BG_CARD)


def stripe_rows(tree):
    """Append presentation tags without changing sender/recipient/status tags."""
    for index, iid in enumerate(tree.get_children("")):
        tags = tuple(t for t in tree.item(iid, "tags") if t not in ("crypto_even", "crypto_odd"))
        tree.item(iid, tags=tags + ("crypto_odd" if index % 2 else "crypto_even",))
