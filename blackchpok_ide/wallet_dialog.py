"""Clean 2026 Personal Account & CHPOK Wallet Cabinet with Live Google Drive Sync."""

from __future__ import annotations

import json
import re
import time

def format_chpok_amount(val: float) -> str:
    """Formats $CHPOK with 1k/10k/1M suffixes for large amounts and full precision up to 8 decimals for micro-amounts (0.0000001)."""
    try:
        v = float(val)
    except Exception:
        return "0.0000"
    av = abs(v)
    if av == 0.0:
        return "0.0000"
    if av >= 1_000_000_000:
        s = f"{v / 1_000_000_000:.2f}".rstrip("0").rstrip(".")
        return f"{s}B"
    if av >= 1_000_000:
        s = f"{v / 1_000_000:.2f}".rstrip("0").rstrip(".")
        return f"{s}M"
    if av >= 1_000:
        s = f"{v / 1_000:.2f}".rstrip("0").rstrip(".")
        return f"{s}k"
    if av >= 1.0:
        return f"{v:,.4f}".replace(",", " ")
    # ???? ???? ???? 0.0000001 ??? 0.0000034 ????????? ???????? ??? ????????? ? ????
    s_small = f"{v:.8f}".rstrip("0").rstrip(".")
    return s_small if s_small not in ("", "-0") else "0.0000"


def _center_toplevel_on_screen(win, w: int, h: int) -> None:
    try:
        win.update_idletasks()
        sw = win.winfo_screenwidth()
        sh = win.winfo_screenheight()
        x = max(0, (sw - w) // 2)
        y = max(0, (sh - h) // 2)
        win.geometry(f"{w}x{h}+{x}+{y}")
    except Exception:
        pass

import threading
from queue import Queue, Empty
from pathlib import Path
import os
import tkinter as tk
from tkinter import filedialog, messagebox, simpledialog, ttk
from . import dht_diagnostic, i18n, swarm_mesh, theme, crypto_ui, widgets



_CAB_TR = {
    "Publish Swarm Seed to GitHub": "\u041e\u043f\u0443\u0431\u043b\u0456\u043a\u0443\u0432\u0430\u0442\u0438 \u0432\u0443\u0437\u043b\u0438 \u043d\u0430 GitHub",
    "Save & Broadcast to Network": "\u0417\u0431\u0435\u0440\u0435\u0433\u0442\u0438 \u0442\u0430 \u0440\u043e\u0437\u0456\u0441\u043b\u0430\u0442\u0438 \u0432 \u043c\u0435\u0440\u0435\u0436\u0443",
    "Reward / 1k tok:": "\u0412\u0438\u043d\u0430\u0433\u043e\u0440\u043e\u0434\u0430 / 1k \u0442\u043e\u043a.:",
    "Token Burn %:": "\u0421\u043f\u0430\u043b\u044e\u0432\u0430\u043d\u043d\u044f \u0442\u043e\u043a\u0435\u043d\u0456\u0432 %:",
    "Owner Treasury %:": "\u0421\u043a\u0430\u0440\u0431\u043d\u0438\u0446\u044f \u0432\u043b\u0430\u0441\u043d\u0438\u043a\u0430 %:",
    "Worker GPU %:": "\u0427\u0430\u0441\u0442\u043a\u0430 GPU \u0432\u043e\u0440\u043a\u0435\u0440\u0430 %:",
    "BlackChpok Wallet": "\u0413\u0430\u043c\u0430\u043d\u0435\u0446\u044c BlackChpok",
    "Automatic Key Sync & Sovereign Login via Google Drive": "\u0410\u0432\u0442\u043e\u0441\u0438\u043d\u0445\u0440\u043e\u043d\u0456\u0437\u0430\u0446\u0456\u044f \u043a\u043b\u044e\u0447\u0456\u0432 \u0442\u0430 \u0432\u0445\u0456\u0434 \u0447\u0435\u0440\u0435\u0437 Google Drive",
    "Sign in with Google Drive": "\u0423\u0432\u0456\u0439\u0442\u0438 \u0447\u0435\u0440\u0435\u0437 Google Drive",
    "Google Drive Synced (Live)": "Google Drive \u0441\u0438\u043d\u0445\u0440\u043e\u043d\u0456\u0437\u043e\u0432\u0430\u043d\u043e (Live)",
    "Google Drive Offline": "Google Drive \u043d\u0435 \u0432 \u043c\u0435\u0440\u0435\u0436\u0456",
    "Sign in to Google Drive on your PC first so your keys can sync automatically.": "\u0421\u043f\u043e\u0447\u0430\u0442\u043a\u0443 \u0443\u0432\u0456\u0439\u0434\u0456\u0442\u044c \u0443 Google Drive \u043d\u0430 \u041f\u041a, \u0449\u043e\u0431 \u0432\u0430\u0448\u0456 \u043a\u043b\u044e\u0447\u0456 \u0441\u0438\u043d\u0445\u0440\u043e\u043d\u0456\u0437\u0443\u0432\u0430\u043b\u0438\u0441\u044f \u0430\u0432\u0442\u043e\u043c\u0430\u0442\u0438\u0447\u043d\u043e.",
    "Wallet & Key": "\u0413\u0430\u043c\u0430\u043d\u0435\u0446\u044c \u0456 \u043a\u043b\u044e\u0447",
    "GPU Swarm Network": "GPU-\u043c\u0435\u0440\u0435\u0436\u0430 Swarm",
    "Owner Governance": "\u041a\u0435\u0440\u0443\u0432\u0430\u043d\u043d\u044f \u0432\u043b\u0430\u0441\u043d\u0438\u043a\u0430",
    "Your Wallet Address:": "\u0410\u0434\u0440\u0435\u0441\u0430 \u0432\u0430\u0448\u043e\u0433\u043e \u0433\u0430\u043c\u0430\u043d\u0446\u044f:",
    "Copy": "\u041a\u043e\u043f\u0456\u044e\u0432\u0430\u0442\u0438",
    "Key Folder": "\u0422\u0435\u043a\u0430 \u043a\u043b\u044e\u0447\u0456\u0432",
    "Send CHPOK Tokens:": "\u041d\u0430\u0434\u0456\u0441\u043b\u0430\u0442\u0438 \u0442\u043e\u043a\u0435\u043d\u0438 CHPOK:",
    "Amount (CHPOK):": "\u0421\u0443\u043c\u0430 (CHPOK):",
    "Send CHPOK": "\u041d\u0430\u0434\u0456\u0441\u043b\u0430\u0442\u0438 CHPOK",
    "Connect Peer (IP:Port):": "\u041f\u0456\u0434\u043a\u043b\u044e\u0447\u0438\u0442\u0438 \u043f\u0456\u0440 (IP:\u041f\u043e\u0440\u0442):",
    "Connect": "\u041f\u0456\u0434\u043a\u043b\u044e\u0447\u0438\u0442\u0438",
    "Save Percentages": "\u0417\u0431\u0435\u0440\u0435\u0433\u0442\u0438 \u0432\u0456\u0434\u0441\u043e\u0442\u043a\u0438",
    "Mint To:": "\u0412\u0438\u043f\u0443\u0441\u0442\u0438\u0442\u0438 \u043d\u0430:",
        "Explorer": "\u041e\u0433\u043b\u044f\u0434\u0430\u0447 \u043c\u0435\u0440\u0435\u0436\u0456",
    "Network Rate:": "\u0421\u0442\u0430\u0432\u043a\u0430 \u043c\u0435\u0440\u0435\u0436\u0456:",
    "Search hash / block / type:": "\u041f\u043e\u0448\u0443\u043a (\u0445\u0435\u0448 / \u0431\u043b\u043e\u043a / \u0442\u0438\u043f):",
    "Operation": "\u041e\u043f\u0435\u0440\u0430\u0446\u0456\u044f",
    "Details / Reason": "\u0414\u0435\u0442\u0430\u043b\u0456 / \u041f\u0440\u0438\u0447\u0438\u043d\u0430",
    "Amount CHPOK": "\u0421\u0443\u043c\u0430 CHPOK",
    "Block SHA-256 Hash": "SHA-256 \u0425\u0435\u0448 \u0431\u043b\u043e\u043a\u0443",
    "GPU Reward": "\u0412\u0438\u043d\u0430\u0433\u043e\u0440\u043e\u0434\u0430 GPU",
    "Owner Mint": "\u041a\u0430\u0440\u0431\u0443\u0432\u0430\u043d\u043d\u044f \u0432\u043b\u0430\u0441\u043d\u0438\u043a\u0430",
    "Genesis Reserve": "Genesis-\u0440\u0435\u0437\u0435\u0440\u0432",
    "P2P Transfer": "P2P-\u043f\u0435\u0440\u0435\u043a\u0430\u0437",
    "Initial network reserve": "\u041f\u043e\u0447\u0430\u0442\u043a\u043e\u0432\u0438\u0439 \u0440\u0435\u0437\u0435\u0440\u0432 \u043c\u0435\u0440\u0435\u0436\u0456",
    "Mint CHPOK": "\u0412\u0438\u043f\u0443\u0441\u0442\u0438\u0442\u0438 CHPOK",
}


def _t(en_text: str) -> str:
    cur_lang = getattr(i18n, "_CURRENT_LANG", None) or (i18n.get_lang() if hasattr(i18n, "get_lang") else "uk")
    if str(cur_lang).lower().startswith("uk"):
        for en, uk in _CAB_TR.items():
            if en in en_text:
                en_text = en_text.replace(en, uk)
    return en_text



def ask_owner_credentials(parent, title: str, *, fixed=None):
    """One form for a trusted checkpoint and an independent recovery phrase."""
    from . import owner_checkpoint_card as card
    remembered = fixed or getattr(parent, "_last_owner_backup_checkpoint", None)

    class CredentialsDialog(simpledialog.Dialog):
        def body(self, master):
            master.configure(bg=theme.BG)
            self.revision = tk.StringVar(master=self, value=remembered[0] if remembered else "")
            self.digest = tk.StringVar(master=self, value=remembered[1] if remembered else "")
            self.phrase = tk.StringVar(master=self)
            tk.Label(master, text="Захищена версія OWNER", bg=theme.BG, fg=theme.FG,
                     font=("Segoe UI", 14, "bold")).pack(anchor="w", pady=5)
            tk.Label(master, text="Використовуйте контрольний TXT із незалежної копії. "
                     "Не вибираємо довільну останню версію з Google Drive.",
                     bg=theme.BG, fg=theme.FG_DIM, wraplength=550,
                     justify="left").pack(anchor="w", pady=5)
            if fixed is None:
                tk.Button(master, text="Відкрити контрольний TXT", command=self.import_card,
                          padx=10, pady=5).pack(anchor="w", pady=5)
            for label, var in (("Версія OWNER", self.revision), ("SHA-256 контрольна сума", self.digest),
                               ("Фраза відновлення OWNER", self.phrase)):
                tk.Label(master, text=label, bg=theme.BG, fg=theme.FG).pack(anchor="w")
                secret = var is self.phrase
                entry = tk.Entry(master, textvariable=var, width=68, show="*" if secret else "",
                                 font=("Consolas", 10))
                entry.pack(fill="x", pady=(2, 8))
                if fixed is not None and not secret:
                    entry.configure(state="readonly")
                if secret:
                    self.phrase_entry = entry
            tk.Button(master, text="Відкрити TXT з 24 словами OWNER", command=self.import_phrase,
                      padx=10, pady=5).pack(anchor="w")
            self.status = tk.Label(master, text="", bg=theme.BG, fg=theme.ERROR,
                                   wraplength=550, justify="left")
            self.status.pack(anchor="w", pady=5)
            return self.phrase_entry

        def import_card(self):
            filename = filedialog.askopenfilename(parent=self, title="Контрольний TXT OWNER",
                                                filetypes=[("TXT", "*.txt")])
            if filename:
                try:
                    revision, digest = card.load_card(Path(filename))
                    self.revision.set(revision)
                    self.digest.set(digest)
                    self.status.configure(text="Контрольні дані завантажено.", fg=theme.ACCENT)
                except (OSError, ValueError):
                    self.revision.set("")
                    self.digest.set("")
                    self.status.configure(text="Неправильний контрольний файл OWNER.", fg=theme.ERROR)

        def import_phrase(self):
            filename = filedialog.askopenfilename(parent=self, title="Фраза відновлення OWNER",
                                                filetypes=[("TXT", "*.txt")])
            if filename:
                try:
                    self.phrase.set(card.load_owner_phrase(Path(filename), user_selected=True))
                    self.status.configure(text="24 слова OWNER завантажено.", fg=theme.ACCENT)
                except (OSError, ValueError):
                    self.phrase.set("")
                    self.status.configure(text="Не вдалося прочитати пронумеровані 24 слова OWNER.",
                                          fg=theme.ERROR)

        def validate(self):
            try:
                pair = card.validate_pair(self.revision.get(), self.digest.get())
                if fixed is not None and pair != tuple(fixed):
                    raise ValueError("Fixed checkpoint changed.")
                if not self.phrase.get():
                    raise ValueError("Recovery phrase required.")
                return True
            except (TypeError, ValueError):
                self.status.configure(text="Перевірте версію, контрольну суму та фразу.", fg=theme.ERROR)
                return False

        def apply(self):
            self.result = (*card.validate_pair(self.revision.get(), self.digest.get()), self.phrase.get())

        def destroy(self):
            if hasattr(self, "phrase"):
                self.phrase.set("")
            super().destroy()

    return CredentialsDialog(parent, title=title).result


def offer_owner_checkpoint_export(parent, revision: str, digest: str) -> None:
    from . import owner_checkpoint_card as card
    title = "BlackChpok · Контрольний файл OWNER"
    pair = card.validate_pair(revision, digest)
    parent._last_owner_backup_checkpoint = pair
    if not messagebox.askyesno(title, "Зберегти контрольний TXT OWNER? "
            "Файл не містить фрази або приватного ключа. Зберігайте окремо від Google Drive.",
            parent=parent):
        return
    filename = filedialog.asksaveasfilename(parent=parent, title=title, defaultextension=".txt",
        filetypes=[("TXT", "*.txt")], initialfile=f"BlackChpok-OWNER-{revision}-checkpoint.txt",
        initialdir=str(Path.home()))
    if filename:
        try:
            card.save_card(Path(filename), *pair)
        except (OSError, ValueError):
            messagebox.showwarning(title, "Файл не збережено. Наявні файли не перезаписуються.",
                                   parent=parent)


def ask_history_recovery_phrase(parent, title: str, *, role: str = "HISTORY") -> str | None:
    """Explicit role-specific recovery TXT import; manual legacy input remains available."""
    if role not in ("HISTORY", "NEW_MEMBER", "MEMBER", "OWNER"):
        raise ValueError("Unknown recovery role.")
    from .owner_checkpoint_card import load_recovery_phrase
    class HistoryDialog(simpledialog.Dialog):
        def body(self, master):
            self.phrase = tk.StringVar(master=self)
            tk.Label(master, text=f"Фраза відновлення · {role}",
                     font=("Segoe UI", 12, "bold")).pack(anchor="w", pady=5)
            tk.Button(master, text=f"Відкрити TXT з 24 словами {role}",
                      command=self.import_file, padx=10, pady=5).pack(anchor="w", pady=5)
            entry = tk.Entry(master, textvariable=self.phrase, show="*", width=60)
            entry.pack(fill="x", pady=5)
            self.status = tk.Label(master, text="", wraplength=420)
            self.status.pack(anchor="w")
            return entry

        def import_file(self):
            filename = filedialog.askopenfilename(parent=self, title=title, filetypes=[("TXT", "*.txt")])
            if filename:
                try:
                    self.phrase.set(load_recovery_phrase(Path(filename), role, user_selected=True))
                    self.status.configure(text=f"24 слова {role} завантажено.")
                except (OSError, ValueError):
                    self.phrase.set("")
                    self.status.configure(text=f"Неправильний файл {role}.")

        def validate(self):
            phrase = self.phrase.get()
            # Keep the original manual-input contracts; authenticated recovery
            # still validates the credential in the existing backend.
            valid = (16 <= len(phrase) <= 1024 if role in ("HISTORY", "NEW_MEMBER")
                     else bool(phrase))
            if not valid:
                self.status.configure(text="Потрібна чинна фраза відновлення.")
                return False
            return True

        def apply(self):
            self.result = self.phrase.get()

        def destroy(self):
            if hasattr(self, "phrase"):
                self.phrase.set("")
            super().destroy()

    return HistoryDialog(parent, title=title).result


def ask_generated_recovery_phrase(parent: tk.Misc, role: str) -> str | None:
    """Display a one-time local backup phrase and verify full transcription."""
    from . import recovery_phrase
    if role not in ("MEMBER", "OWNER", "HISTORY", "NEW_MEMBER"):
        raise ValueError("Unknown recovery role.")
    title = f"BlackChpok · Фраза відновлення {role}"
    phrase = recovery_phrase.generate()

    class PhraseDialog(simpledialog.Dialog):
        def body(self, master):
            self.saved = tk.BooleanVar(master=self, value=False)
            tk.Label(master, text=f"24 слова · {role}", font=("Segoe UI", 14, "bold"),
                     pady=8).pack(anchor="w")
            tk.Label(master, text="Запишіть усі слова в правильному порядку. "
                     "Це фраза шифрування резервної копії, а не новий ключ гаманця. "
                     "Не показуйте її нікому.", wraplength=480, justify="left").pack(anchor="w", pady=(0, 10))
            words = tk.Frame(master)
            words.pack(fill="x", pady=4)
            for index, word in enumerate(phrase.split()):
                tk.Label(words, text=f"{index+1:02d}. {word}", font=("Consolas", 11),
                         anchor="w", width=16, padx=3, pady=4).grid(
                             row=index // 3, column=index % 3, sticky="w")
            actions = tk.Frame(master)
            actions.pack(fill="x", pady=10)
            tk.Button(actions, text="Копіювати", command=self.copy_phrase,
                      padx=12, pady=5).pack(side="left")
            tk.Button(actions, text="Зберегти у TXT", command=self.save_phrase,
                      padx=12, pady=5).pack(side="left", padx=8)
            self.status = tk.Label(master, text="", wraplength=480, justify="left")
            self.status.pack(anchor="w")
            tk.Checkbutton(master, text="Я зберіг(ла) всі 24 слова у безпечному місці",
                           variable=self.saved).pack(anchor="w", pady=8)
            return None

        def copy_phrase(self):
            if not messagebox.askyesno(title,
                    "Буфер обміну може бути доступний іншим програмам та історії Windows. "
                    "Скопіювати фразу?", parent=self):
                return
            try:
                self.clipboard_clear()
                self.clipboard_append(phrase)
                self.status.configure(text="Скопійовано. Очистіть буфер обміну та його історію після використання.")
            except tk.TclError:
                self.status.configure(text="Не вдалося скопіювати фразу.")

        def save_phrase(self):
            if not messagebox.askyesno(title,
                    "TXT міститиме незашифровану фразу. Зберігайте лише на приватному носії, "
                    "не в Google Drive, OneDrive або спільній папці. Продовжити?", parent=self):
                return
            filename = filedialog.asksaveasfilename(parent=self, title="Зберегти фразу відновлення",
                defaultextension=".txt", filetypes=[("Текстовий файл", "*.txt")],
                initialfile=f"BlackChpok-{role}-recovery.txt", initialdir=str(Path.home()))
            if not filename:
                return
            try:
                recovery_phrase.save_text(Path(filename), phrase, role=role)
            except (OSError, ValueError):
                self.status.configure(text="Не вдалося зберегти. Виберіть новий файл; наявні файли не перезаписуються.")
                return
            self.status.configure(text="TXT збережено. Захистіть файл від стороннього доступу.")

        def validate(self):
            if not self.saved.get():
                self.status.configure(text="Підтвердьте, що зберегли усі слова.")
                return False
            return True

        def apply(self):
            self.result = True

    if PhraseDialog(parent, title=title).result is not True:
        return None
    return phrase if confirm_recovery_word_order(parent, phrase, role) else None


def confirm_recovery_word_order(parent: tk.Misc, phrase: str, role: str) -> bool:
    """Confirm the original order with shuffled word buttons; no text entry."""
    from .recovery_phrase import WordOrderConfirmation
    state = WordOrderConfirmation(phrase)

    class ConfirmDialog(simpledialog.Dialog):
        def body(self, master):
            master.configure(bg=theme.BG)
            self.slots = []
            self.word_buttons = []
            tk.Label(master, text=f"Підтвердження 24 слів · {role}",
                     bg=theme.BG, fg=theme.FG, font=("Segoe UI", 14, "bold"),
                     pady=6).pack(anchor="w")
            tk.Label(master, text="Вибирайте слова за номерами зі збереженої копії. "
                     "Почніть з №1 і завершіть №24.",
                     bg=theme.BG, fg=theme.FG_DIM, wraplength=510,
                     justify="left").pack(anchor="w", pady=(0, 8))
            slots = tk.Frame(master, bg=theme.BG)
            slots.pack(fill="x")
            for i in range(24):
                label = tk.Label(slots, text="", width=15, anchor="w",
                                 font=("Consolas", 10), padx=5, pady=3)
                label.grid(row=i // 4, column=i % 4, padx=2, pady=2, sticky="ew")
                self.slots.append(label)
            self.progress = tk.Label(master, bg=theme.BG, fg=theme.ACCENT,
                                     font=("Segoe UI", 10, "bold"))
            self.progress.pack(anchor="w", pady=(8, 3))
            choices = tk.Frame(master, bg=theme.BG)
            choices.pack(fill="x")
            for i, word in enumerate(state.choices):
                button = tk.Button(choices, text=word, width=12, pady=4,
                    font=("Segoe UI", 10), bg=theme.BG_INPUT, fg=theme.FG,
                    activebackground=theme.BTN_BG, activeforeground=theme.BTN_FG,
                    relief="flat", cursor="hand2",
                    command=lambda index=i: self.choose(index))
                button.grid(row=i // 4, column=i % 4, padx=3, pady=3, sticky="ew")
                self.word_buttons.append(button)
            self.status = tk.Label(master, text="", bg=theme.BG, fg=theme.ERROR,
                                   wraplength=510, justify="left")
            self.status.pack(anchor="w", pady=(5, 0))
            actions = tk.Frame(master, bg=theme.BG)
            actions.pack(fill="x", pady=5)
            self.undo_button = tk.Button(actions, text="← Видалити останнє",
                command=self.undo, bg=theme.BG_INPUT, fg=theme.FG, relief="flat", padx=6)
            self.undo_button.pack(side="left")
            self.clear_button = tk.Button(actions, text="Очистити все",
                command=self.clear, bg=theme.BG_INPUT, fg=theme.FG, relief="flat", padx=6)
            self.clear_button.pack(side="left", padx=6)
            self.refresh()
            return None

        def buttonbox(self):
            bar = tk.Frame(self, bg=theme.BG)
            bar.pack(fill="x", padx=10, pady=(0, 10))
            self.confirm_button = tk.Button(bar, text="Підтвердити", command=self.ok,
                bg=theme.BTN_BG, fg=theme.BTN_FG, relief="flat", padx=14, pady=6)
            self.confirm_button.pack(side="right")
            tk.Button(bar, text="Скасувати", command=self.cancel, padx=12, pady=6,
                bg=theme.BG_INPUT, fg=theme.FG, relief="flat").pack(side="right", padx=6)
            self.bind("<Escape>", self.cancel)
            self.refresh()

        def refresh(self):
            selected = state.selected
            for i, label in enumerate(self.slots):
                text = state.choices[selected[i]] if i < len(selected) else "—"
                label.configure(text=f"{i+1:02d}. {text}",
                    bg=theme.BG_INPUT if i != len(selected) else theme.BTN_BG,
                    fg=theme.FG if i != len(selected) else theme.BTN_FG)
            for i, button in enumerate(self.word_buttons):
                button.configure(state="disabled" if i in selected else "normal")
            self.progress.configure(text=f"Підтверджено: {len(selected)} / 24")
            edit_state = "normal" if selected else "disabled"
            self.undo_button.configure(state=edit_state)
            self.clear_button.configure(state=edit_state)
            if hasattr(self, "confirm_button"):
                self.confirm_button.configure(state="normal" if state.complete else "disabled")

        def choose(self, index):
            if state.choose(index):
                self.status.configure(text=("Усі 24 слова підтверджено." if state.complete else ""),
                                      fg=theme.ACCENT)
                self.refresh()
            else:
                self.status.configure(text=f"Неправильне слово для позиції {len(state.selected)+1}. "
                                           "Перевірте збережений список.", fg=theme.ERROR)

        def undo(self):
            state.undo()
            self.status.configure(text="")
            self.refresh()

        def clear(self):
            state.clear()
            self.status.configure(text="")
            self.refresh()

        def validate(self):
            return state.complete

        def apply(self):
            self.result = state.complete

    return ConfirmDialog(parent, title=f"BlackChpok · Перевірка {role}").result is True


def ask_2fa_numpad_dialog(parent: tk.Misc, chain: Any, title: str, subtitle: str,
                          *, modal: bool = True) -> str:
    """Modal for vault PIN and Authenticator code with explicit keypad field selection."""
    try:
        state = chain.authenticator_dialog_state()
    except Exception:
        messagebox.showwarning(title, "Не вдалося перевірити сховище гаманця.", parent=parent)
        return ""
    if state not in ("READY", "PIN_REQUIRED", "PHRASE_REQUIRED"):
        messagebox.showwarning(title, "Секрет Google Authenticator недоступний. Потрібне відновлення.", parent=parent)
        return ""
    if state == "PHRASE_REQUIRED":
        phrase = simpledialog.askstring(title, "Фраза захисту Google Authenticator:",
                                         show="*", parent=parent)
        if not phrase:
            return ""
        try:
            if not chain.unlock_2fa_with_pin(phrase):
                messagebox.showwarning(title, "Не вдалося відкрити захист Authenticator.", parent=parent)
                return ""
        finally:
            phrase = None
    need_pin = state == "PIN_REQUIRED"

    dlg = tk.Toplevel(parent)
    dlg.title(title)
    dlg.configure(bg=theme.BG)
    _dw, _dh = 390, (600 if need_pin else 510)
    dlg.update_idletasks()
    _dx = max(0, (dlg.winfo_screenwidth() - _dw) // 2)
    _dy = max(0, (dlg.winfo_screenheight() - _dh) // 2)
    dlg.geometry(f"{_dw}x{_dh}+{_dx}+{_dy}")
    dlg.resizable(False, False)
    dlg.transient(parent)
    if modal:
        dlg.grab_set()

    res_code = {"val": ""}
    pin_v = tk.StringVar(master=dlg)
    code_v = tk.StringVar(master=dlg)
    active_var = pin_v if need_pin else code_v

    tk.Label(dlg, text="\U0001f6e1  " + title, bg=theme.BG_ALT, fg=theme.ACCENT, font=("Segoe UI", 11, "bold"), pady=10).pack(fill="x")
    tk.Label(dlg, text=subtitle, bg=theme.BG, fg=theme.FG, font=("Segoe UI", 9), wraplength=320, justify="center").pack(pady=(10, 8), padx=14)

    entries_box = tk.Frame(dlg, bg=theme.BG)
    entries_box.pack(fill="x", padx=24)

    def _select_field(v_obj: tk.StringVar):
        nonlocal active_var
        active_var = v_obj
        if e_pin is not None:
            e_pin.configure(highlightbackground=theme.ACCENT if v_obj is pin_v else theme.BORDER_SOFT)
        e_code.configure(highlightbackground=theme.ACCENT if v_obj is code_v else theme.BORDER_SOFT)

    def _focus_code(_event=None):
        _select_field(code_v)
        e_code.focus_set()
        return "break"

    e_pin = None
    if need_pin:
        tk.Label(entries_box, text="1. PIN-\u043a\u043e\u0434 \u0441\u0435\u0439\u0444\u0443 (\u0437 \u0433\u043e\u043b\u043e\u0432\u0438):", bg=theme.BG, fg=theme.FG_DIM, font=("Segoe UI", 8, "bold")).pack(anchor="w")
        e_pin = tk.Entry(entries_box, textvariable=pin_v, show="\u2022", bg=theme.BG_CARD, fg=theme.WARN, insertbackground=theme.WARN, font=("Consolas", 13, "bold"), relief="flat", highlightbackground=theme.BORDER_SOFT, highlightthickness=1, justify="center")
        e_pin.pack(fill="x", pady=(2, 6), ipady=4)

    tk.Label(entries_box, text=("2. " if need_pin else "") + "6-\u0437\u043d\u0430\u0447\u043d\u0438\u0439 \u043a\u043e\u0434 Google Authenticator:", bg=theme.BG, fg=theme.FG_DIM, font=("Segoe UI", 8, "bold")).pack(anchor="w")
    e_code = tk.Entry(entries_box, textvariable=code_v, bg=theme.BG_CARD, fg=theme.ACCENT, insertbackground=theme.ACCENT, font=("Consolas", 14, "bold"), relief="flat", highlightbackground=theme.ACCENT, highlightthickness=1, justify="center")
    e_code.pack(fill="x", pady=(2, 8), ipady=5)

    # Both physical typing and keypad input share the same code length limit.
    code_validator = (dlg.register(lambda value: re.fullmatch(r"[0-9]{0,6}", value) is not None), "%P")
    e_code.configure(validate="key", validatecommand=code_validator)
    if e_pin is not None:
        e_pin.bind("<FocusIn>", lambda _e: _select_field(pin_v))
        e_pin.bind("<Button-1>", lambda _e: _select_field(pin_v))
        e_pin.bind("<Return>", _focus_code)
        e_pin.focus_set()
    else:
        e_code.focus_set()
    e_code.bind("<FocusIn>", lambda _e: _select_field(code_v))
    e_code.bind("<Button-1>", lambda _e: _select_field(code_v))
    _select_field(active_var)
    if need_pin:
        tk.Button(entries_box, text="Далі: Google Authenticator →", command=_focus_code,
                  bg=theme.BG_INPUT, fg=theme.FG, relief="flat", cursor="hand2",
                  font=("Segoe UI", 9), takefocus=False).pack(anchor="e", pady=(0, 5))
        tk.Label(entries_box, text="Введіть весь PIN, потім натисніть «Далі» або друге поле.",
                 bg=theme.BG, fg=theme.FG_DIM, font=("Segoe UI", 8),
                 wraplength=330, justify="left").pack(anchor="w")

    err_lbl = tk.Label(dlg, text="", bg=theme.BG, fg=theme.ERROR, font=("Segoe UI", 8, "bold"))
    err_lbl.pack()

    # On-screen numeric keypad (not an isolation boundary against malware).
    pad = tk.Frame(dlg, bg=theme.BG)
    pad.pack(pady=6)
    for c_i in range(3):
        pad.columnconfigure(c_i, weight=1)

    def _press_digit(d_ch: str):
        cur = active_var.get()
        if d_ch == "CLR":
            active_var.set("")
        elif d_ch == "DEL":
            active_var.set(cur[:-1])
        elif d_ch in "0123456789" and len(d_ch) == 1:
            # PIN length is not known to the dialog. Never change fields or
            # truncate legacy PINs at an arbitrary number of digits.
            if active_var is pin_v or len(cur) < 6:
                active_var.set(cur + d_ch)

    keys_grid = [
        ("1", "2", "3"),
        ("4", "5", "6"),
        ("7", "8", "9"),
        ("CLR", "0", "DEL"),
    ]
    for r_i, row_k in enumerate(keys_grid):
        for c_i, k_txt in enumerate(row_k):
            lbl_k = "\u041e\u0447\u0438\u0441\u0442." if k_txt == "CLR" else ("\u232b" if k_txt == "DEL" else k_txt)
            bg_k = theme.BG_INPUT if k_txt not in ("CLR", "DEL") else theme.BG_HOVER
            tk.Button(
                pad, text=lbl_k, width=8, height=1, command=lambda ch_v=k_txt: _press_digit(ch_v),
                bg=bg_k, fg=theme.FG_BRIGHT, activebackground=theme.BTN_BG, activeforeground=theme.BTN_FG,
                takefocus=False,
                font=("Consolas", 11, "bold"), relief="flat", pady=6, cursor="hand2",
            ).grid(row=r_i, column=c_i, padx=4, pady=3)

    def _submit(_ev=None):
        c_clean = code_v.get().strip()
        if not re.fullmatch(r"[0-9]{6}", c_clean):
            err_lbl.configure(text="Введіть усі 6 цифр Google Authenticator.")
            _focus_code()
            return "break"
        if need_pin and not pin_v.get().strip():
            err_lbl.configure(text="Введіть PIN-код сейфу.")
            _select_field(pin_v)
            e_pin.focus_set()
            return "break"
        if need_pin:
            if not chain.unlock_2fa_with_pin(pin_v.get().strip()):
                err_lbl.configure(text="\u274c \u041d\u0435\u0432\u0456\u0440\u043d\u0438\u0439 PIN-\u043a\u043e\u0434 \u0441\u0435\u0439\u0444\u0443!")
                return
        try:
            if chain.verify_authenticator_login(c_clean) is not True:
                raise PermissionError("Authenticator verification failed.")
        except Exception:
            err_lbl.configure(text="Не вдалося підтвердити код або доступ до гаманця.")
            return
        res_code["val"] = c_clean
        dlg.destroy()

    tk.Button(
        pad,
        text="\u21b5  Enter (\u0423\u0432\u0456\u0439\u0442\u0438)",
        command=_submit,
        bg=theme.BTN_BG,
        fg=theme.BTN_FG,
        activebackground=theme.BTN_HOVER,
        activeforeground=theme.BTN_FG,
        font=("Segoe UI", 11, "bold"),
        relief="flat",
        pady=8,
        cursor="hand2",
    ).grid(row=4, column=0, columnspan=3, sticky="ew", padx=4, pady=(8, 4))
    tk.Button(
        pad,
        text="\u0421\u043a\u0430\u0441\u0443\u0432\u0430\u0442\u0438",
        command=dlg.destroy,
        bg=theme.BG_INPUT,
        fg=theme.FG_DIM,
        font=("Segoe UI", 9, "bold"),
        relief="flat",
        pady=5,
        cursor="hand2",
    ).grid(row=5, column=0, columnspan=3, sticky="ew", padx=4, pady=(2, 4))
    dlg.bind("<Return>", _submit)
    dlg.bind("<Escape>", lambda _e: dlg.destroy())
    dlg.wait_window()
    return res_code["val"]


def authorize_wallet_window(parent, chain, title: str, *, skip_cabinet_lock: bool = False) -> bool:
    """Require fresh 2FA on first entry and reject unavailable bound secrets.

    A cached cabinet confirmation is scoped to the current wallet address,
    expires according to preferences, and is never accepted in encrypted
    startup mode (where a fresh prompt is required for each window).
    """
    try:
        commitment = chain.get_onchain_2fa_commitment()
        bound = bool(chain.is_2fa_confirmed() or commitment)
        identity = chain.address
        if skip_cabinet_lock is True:
            # Read access only, not an authentication event. Never leave a
            # cached confirmation usable by another window after opting out.
            parent._chpok_2fa_verified_until = 0.0
            return True
        if not bound:
            return True
        if not chain.has_recoverable_2fa_secret():
            messagebox.showwarning(title, "Прив'язаний Google Authenticator недоступний. Вхід заблоковано.", parent=parent)
            return False
        mins = int(chain.get_2fa_settings().get("auto_lock_minutes", 2))
        encrypted = getattr(chain, "_encrypted_wallet_mode", False) is True
        if (not encrypted and mins in (1, 2, 3)
                and getattr(parent, "_chpok_2fa_verified_address", None) == identity
                and getattr(parent, "_chpok_2fa_verified_chain", None) is chain
                and getattr(parent, "_chpok_2fa_verified_binding", None) == commitment
                and time.monotonic() < float(getattr(parent, "_chpok_2fa_verified_until", 0.0))):
            return True
        code = ask_2fa_numpad_dialog(parent, chain, title, "Підтвердьте вхід через Google Authenticator.", modal=False)
        if not isinstance(code, str) or not re.fullmatch(r"[0-9]{6}", code):
            return False
        if chain.address != identity or chain.get_onchain_2fa_commitment() != commitment:
            return False
        parent._chpok_2fa_verified_address = identity
        parent._chpok_2fa_verified_chain = chain
        parent._chpok_2fa_verified_binding = commitment
        parent._chpok_2fa_verified_until = time.monotonic() + (mins * 60 if mins in (1, 2, 3) else 0)
        return True
    except Exception:
        messagebox.showwarning(title, "Вхід не підтверджено. Перевірте стан гаманця.", parent=parent)
        return False


def offer_configured_wallet_repair(parent) -> bool:
    """Offer explicit ciphertext-only repair after a failed configured startup."""
    from . import device_key_store as device
    local = swarm_mesh.default_chain_dir()
    title = "BlackChpok · Відновлення гаманця"
    try:
        if device.load_startup_selection(local) is None:
            return False
        cloud = swarm_mesh.find_desktop_gdrive_vault()
        if cloud is None:
            messagebox.showwarning(title, "Підключіть синхронізоване сховище. Не видаляйте ключі.", parent=parent)
            return True
        if messagebox.askyesno(title,
                "Відновити лише відсутні файли довіреної зашифрованої версії? "
                "Конфліктні копії не перезаписуються. Після відновлення перезапустіть IDE.",
                parent=parent):
            device.repair_configured_wallet(local, cloud, consent=True)
            policy = device.load_startup_policy(local)
            if policy is not None and policy[1] is not None:
                from .encrypted_owner_storage import EncryptedOwnerSigner
                revision, digest, cipher = policy[1]
                try:
                    signer = EncryptedOwnerSigner(revision, digest, local, cloud, consent=True)
                    if signer.ciphertext_digest() != cipher:
                        raise PermissionError("Owner ciphertext changed.")
                except Exception:
                    phrase = ask_history_recovery_phrase(parent, title, role="OWNER")
                    if not phrase:
                        return True
                    try:
                        device.repair_configured_owner(local, cloud, phrase, consent=True)
                    finally:
                        phrase = None
            messagebox.showinfo(title, "Зашифровані копії перевірено. Перезапустіть IDE.", parent=parent)
        return True
    except Exception:
        messagebox.showwarning(title, "Відновлення не підтверджено. Збережіть усі наявні копії.", parent=parent)
        return True


def _qr_layout(module_count: int, *, preferred_pixels: int = 180) -> tuple[int, int]:
    """Integer module size; keep the four-module quiet zone in the matrix."""
    if type(module_count) is not int or not 21 <= module_count <= 185:
        raise ValueError("Invalid QR matrix size")
    cell = max(3, preferred_pixels // module_count)
    return cell, cell * module_count


def _start_vault_job(window, operation, callback):
    """One job per window; worker never touches Tk. Ignore results after close."""
    if getattr(window, "_vault_job", None) is not None:
        return False
    results = Queue(maxsize=1)
    window._vault_job = results

    def worker():
        try:
            value = operation()
            results.put((True, value))
        except Exception:
            results.put((False, None))

    def poll():
        if not getattr(window, "_alive", False):
            return
        try:
            ok, value = results.get_nowait()
        except Empty:
            window.after(100, poll)
            return
        window._vault_job = None
        callback(ok, value)

    threading.Thread(target=worker, daemon=True, name="WalletVaultIO").start()
    window.after(100, poll)
    return True


class WalletCabinetDialog(tk.Toplevel):
    def __init__(self, master: tk.Misc, node: swarm_mesh.GlobalNeuroMeshNode | None = None,
                 *, read_only: bool = False) -> None:
        super().__init__(master)
        self._service_read_only = read_only is True
        self.withdraw()
        if node is None and getattr(master, "_chain_session_unavailable", False) is True:
            messagebox.showwarning("BlackChpok Chain", "Локальний вузол недоступний; інший процес може володіти реєстром.", parent=master)
            self.destroy()
            return
        try:
            self.node = node or getattr(master, "swarm_node", None) or swarm_mesh.GlobalNeuroMeshNode()
        except Exception:
            if not offer_configured_wallet_repair(master):
                messagebox.showwarning("BlackChpok Wallet",
                    "Не вдалося підготувати гаманець. Перевірте Google Drive і копії ключів; нічого не видаляйте.", parent=master)
            self.destroy()
            return
        self.title("BlackChpok 3.1.0  CHPOK Wallet & Account")
        self.configure(bg=theme.BG)
        self.minsize(960, 640)
        self.resizable(True, True)
        self._alive = True
        self._state_file = self.node.chain.wallet_path.with_name("wallet_window_state.json")
        self._cabinet_lock_disabled = False
        self._cabinet_entry_bypassed = False
        self._restore_window_geometry()
        self.protocol("WM_DELETE_WINDOW", self._on_close)
        self.bind("<Escape>", lambda _e: self._on_close())
        self.bind("<F11>", self._toggle_maximize)
        self.bind("<Configure>", self._on_window_configure)
        try:
            theme.apply_modern_ttk_2026(self)
        except Exception:
            pass
        self._vault_owner_status = "UNVERIFIED"
        self._wallet_authorized = False
        self._owner_window = None
        self.master._wallet_cabinet_win = self
        self._login_identity = self.node.chain.address
        _start_vault_job(self, self.node.chain.prepare_wallet_cabinet, self._finish_login)

    def _retry_drive_login(self):
        """Repeat the existing synchronized login, never open a second wallet."""
        if not self._alive or self._wallet_authorized:
            return
        if self.node.chain.address != self._login_identity:
            self._finish_login(False, None)
            return
        if not _start_vault_job(self, self.node.chain.prepare_wallet_cabinet, self._finish_login):
            self.after(250, self._retry_drive_login)

    def _wait_for_drive_login(self):
        """Bounded, cancellable retries for a temporarily unavailable Drive."""
        attempts = getattr(self, "_drive_login_attempts", 0)
        delays = (2000, 4000, 8000)
        if attempts >= len(delays):
            return False
        self._drive_login_attempts = attempts + 1
        if getattr(self, "_drive_login_frame", None) is None:
            frame = tk.Frame(self, bg=theme.BG, padx=24, pady=24)
            self._drive_login_frame = frame
            frame.pack(fill="both", expand=True)
            tk.Label(frame, text="Google Drive · Автоматична синхронізація / Automatic sync",
                     bg=theme.BG, fg=theme.FG, font=("Segoe UI", 14, "bold")).pack(anchor="w")
            self._drive_login_status = tk.Label(frame, bg=theme.BG, fg=theme.FG_DIM)
            self._drive_login_status.pack(anchor="w", pady=12)
            tk.Button(frame, text="Скасувати / Cancel", command=self._on_close).pack(anchor="e")
            self.deiconify()
        self._drive_login_status.configure(
            text=f"Очікування Google Drive / Waiting for Google Drive ({attempts + 1}/{len(delays)})")
        self.after(delays[attempts], self._retry_drive_login)
        return True

    def _finish_login(self, ok, sync):
        if not getattr(self, "_alive", False):
            return
        master = self.master
        if not ok or not isinstance(sync, dict) or self.node.chain.address != self._login_identity:
            if getattr(self, "_alive", False):
                messagebox.showwarning("BlackChpok Wallet",
                    "Не вдалося перевірити гаманець / Wallet verification failed. Keep your keys.",
                    parent=master)
                self._on_close()
            return
        self._vault_owner_status = sync.get("owner", "ABSENT")
        if not sync.get("connected") or sync.get("wallet") != "SYNCED":
            code = sync.get("wallet", "DRIVE_OFFLINE")
            # Only transient provider disconnection is retried; conflicts and
            # invalid credentials remain fail-closed.
            if (sync.get("connected") is False and code == "DRIVE_OFFLINE"
                    and self._wait_for_drive_login()):
                return
            messagebox.showwarning("BlackChpok Wallet",
                f"Для входу потрібен підключений Google Drive Desktop та однакові дійсні копії гаманця. Статус: {code}. Ключі не видаляйте.", parent=master)
            self._on_close()
            return
        if getattr(self, "_drive_login_frame", None) is not None:
            self._drive_login_frame.destroy()
            self._drive_login_frame = None
        self._drive_login_attempts = 0
        if sync.get("wallet_local_changed"):
            master._chpok_2fa_verified_until = 0.0
        try:
            self.node.chain.ensure_user_identity_key()
            # A personal display preference must not skip owner entry checks.
            read_only = getattr(self, "_service_read_only", False)
            skip_entry = (not read_only and self._cabinet_lock_disabled is True
                          and self._vault_owner_status == "ABSENT")
            if read_only:
                self.deiconify()  # authentication dialog must have a visible parent
            authorized = authorize_wallet_window(self if read_only else master, self.node.chain,
                                                 "BlackChpok On-Chain 2FA", skip_cabinet_lock=skip_entry)
            self._cabinet_entry_bypassed = skip_entry
        except Exception:
            authorized = False
        if not self._alive or not authorized or self.node.chain.address != self._login_identity:
            if self._alive:
                self._on_close()
            return
        self._wallet_authorized = True
        try:
            self.master._wallet_logged_in = True
        except Exception:
            pass
        if getattr(self, "_service_read_only", False):
            self._build_service_read_only()
            self.after(1500, self._poll_service_identity)
        else:
            self._build()
            self.after(150, self._poll_gdrive_live)
        try:
            if not getattr(self, "_service_read_only", False):
                self.transient(master)
            self.deiconify()
            self.lift()
            self.focus_force()
            self.after(40, lambda: (self.deiconify(), self.lift(), self.focus_force()) if getattr(self, "_alive", False) else None)
        except Exception:
            pass

    def _build_service_read_only(self):
        """Authenticated account view in the chain owner; no signing controls."""
        chain = self.node.chain
        self.title("BlackChpok · Wallet / Гаманець")
        frame = tk.Frame(self, bg=theme.BG, padx=24, pady=24)
        frame.pack(fill="both", expand=True)
        title = "Гаманець · лише перегляд / Wallet · read only"
        tk.Label(frame, text=title, bg=theme.BG, fg=theme.ACCENT,
                 font=theme.font(16, "bold")).pack(anchor="w")
        self._service_summary = tk.Label(frame, bg=theme.BG, fg=theme.FG,
                                         justify="left", anchor="w", font=theme.font(11))
        self._service_summary.pack(fill="x", pady=18)
        self._refresh_service_summary()
        tk.Button(frame, text="Копіювати адресу / Copy address",
                  command=lambda: (self.clipboard_clear(), self.clipboard_append(chain.address))).pack(anchor="w")
        if self._vault_owner_status == "SYNCED" and not self._owner_access_allowed():
            tk.Button(frame, text="Підтвердити ключ власника / Verify owner key",
                      command=self._unlock_encrypted_owner).pack(anchor="w", pady=8)
        tk.Button(frame, text="Закрити / Close", command=self._on_close).pack(anchor="e", pady=14)

    def _refresh_service_summary(self):
        # Separate owner proof, not the wallet address or sync status alone.
        chain = self.node.chain
        role = ("Owner key verified / Ключ власника підтверджено" if self._owner_access_allowed() else
                "Owner management not authorized / Керування власника не авторизовано")
        self._service_summary.configure(text=(
            f"{chain.address}\nGoogle Drive: SYNCED\n{role}\n"
            f"Local balance / Локальний баланс: {chain.balance(chain.address):.8f} CHPOK\n\n"
            "Мережеві перекази, емісія та налаштування власника ще не активовані.\n"
            "Transfers, minting and owner controls are not enabled."))

    def _poll_service_identity(self):
        if not self._alive:
            return
        chain = self.node.chain
        def done(ok, sync):
            if not self._alive:
                return
            if (not ok or not isinstance(sync, dict) or sync.get("connected") is not True
                    or sync.get("wallet") != "SYNCED" or chain.address != self._login_identity
                    or sync.get("owner", "ABSENT") != self._vault_owner_status):
                self._on_close()
                return
            self._refresh_service_summary()
            self.after(5000, self._poll_service_identity)
        if not _start_vault_job(self, chain.sync_wallet_storage, done):
            self.after(500, self._poll_service_identity)

    def _restore_window_geometry(self) -> None:
        default_geom = "1180x760"
        if self._state_file.is_file():
            try:
                st = json.loads(self._state_file.read_text(encoding="utf-8"))
                self._cabinet_lock_disabled = (st.get("wallet_address") == self.node.chain.address
                                               and st.get("cabinet_lock_disabled") is True)
                geom = str(st.get("geometry") or default_geom)
                self.geometry(geom)
                if st.get("zoomed"):
                    self.after(50, lambda: self.state("zoomed"))
                return
            except Exception:
                pass
        self.geometry(default_geom)

    def _save_window_geometry(self) -> bool:
        try:
            is_zoomed = (self.state() == "zoomed")
            data = {"zoomed": is_zoomed, "wallet_address": self.node.chain.address,
                    "cabinet_lock_disabled": getattr(self, "_cabinet_lock_disabled", False) is True}
            if not is_zoomed:
                data["geometry"] = self.geometry()
            elif self._state_file.is_file():
                prev = json.loads(self._state_file.read_text(encoding="utf-8"))
                data["geometry"] = prev.get("geometry", "1180x760")
            else:
                data["geometry"] = "1180x760"
            from .config import write_json_atomic
            write_json_atomic(self._state_file, data)
            return True
        except Exception:
            return False

    def _on_window_configure(self, event: tk.Event) -> None:
        if event.widget is self and getattr(self, "_alive", False):
            if getattr(self, "_save_job", None) is not None:
                try:
                    self.after_cancel(self._save_job)
                except Exception:
                    pass
            self._save_job = self.after(400, self._save_window_geometry)

    def _toggle_maximize(self, _ev=None) -> None:
        try:
            self.state("normal" if self.state() == "zoomed" else "zoomed")
            self._save_window_geometry()
        except Exception:
            pass

    def _on_close(self) -> None:
        self._save_window_geometry()
        self._encrypted_owner_session = None
        self._wallet_authorized = False
        self._alive = False
        self.master._wallet_logged_in = False
        self.master._chpok_2fa_verified_until = 0.0
        owner = getattr(self, "_owner_window", None)
        if owner is not None:
            owner.destroy()
            self._owner_window = None
        try:
            if getattr(self.master, "_wallet_cabinet_win", None) is self:
                self.master._wallet_cabinet_win = None
        except Exception:
            pass
        self.destroy()

    # ?????????? ?? ????? ???????? v3.0
    def _show_copyable_sim_dialog(self, title: str, body: str, is_error: bool = False) -> None:
        dlg = tk.Toplevel(self)
        dlg.title(title)
        dlg.configure(bg=theme.BG)
        dlg.geometry("580x420")
        dlg.minsize(480, 320)
        dlg.transient(self)
        dlg.grab_set()
        hdr_fg = theme.ERROR if is_error else theme.SUCCESS
        tk.Label(dlg, text=title, bg=theme.BG, fg=hdr_fg, font=("Segoe UI", 10, "bold"), anchor="w").pack(side="top", fill="x", padx=14, pady=(12, 6))
        foot = tk.Frame(dlg, bg=theme.BG)
        foot.pack(side="bottom", fill="x", padx=14, pady=(6, 12))
        st_l = tk.Label(foot, text="", bg=theme.BG, fg=theme.SUCCESS, font=("Segoe UI", 8, "bold"))
        st_l.pack(side="left")
        def _copy_all():
            try:
                dlg.clipboard_clear()
                dlg.clipboard_append(body)
                dlg.update()
                st_l.configure(text="\u2713 \u0421\u043a\u043e\u043f\u0456\u0439\u043e\u0432\u0430\u043d\u043e \u0432 \u0431\u0443\u0444\u0435\u0440!")
            except Exception as _ce:
                st_l.configure(text=str(_ce))
        tk.Button(foot, text="\U0001f4cb \u041a\u043e\u043f\u0456\u044e\u0432\u0430\u0442\u0438", command=_copy_all, bg=theme.BTN_BG, fg=theme.BTN_FG, relief="flat", font=("Segoe UI", 9, "bold"), padx=14, pady=6, cursor="hand2").pack(side="right", padx=(6, 0))
        tk.Button(foot, text="\u0417\u0430\u043a\u0440\u0438\u0442\u0438", command=dlg.destroy, bg=theme.BG_INPUT, fg=theme.FG, relief="flat", font=("Segoe UI", 9), padx=12, pady=6, cursor="hand2").pack(side="right")
        box = tk.Text(dlg, bg=theme.BG_CARD, fg=theme.FG, font=("Consolas", 9), relief="flat", wrap="word", padx=10, pady=8, highlightthickness=1, highlightbackground=theme.BG_INPUT)
        box.pack(side="top", fill="both", expand=True, padx=14, pady=(0, 4))
        box.insert("1.0", body)
        box.configure(state="disabled")

    def _owner_access_allowed(self) -> bool:
        try:
            if getattr(self, "_wallet_authorized", False) is not True:
                return False
            if getattr(self, "_vault_owner_status", "UNVERIFIED") != "SYNCED":
                return False
            if self.node.chain.address != getattr(self, "_login_identity", None):
                return False
            session = getattr(self, "_encrypted_owner_session", None)
            if session is not None:
                return self.node.chain.encrypted_owner_session_valid(session) is True
            # A later cloud sync may discover an owner key. Do not promote a
            # cabinet that deliberately skipped authentication; reopen or
            # explicitly prove the encrypted owner session first.
            if getattr(self, "_cabinet_entry_bypassed", False) is True:
                return False
            return self.node.chain.is_owner() is True
        except Exception:
            return False

    def _unlock_encrypted_owner(self) -> None:
        """Explicit owner login, available only when encrypted owner data exists."""
        title = "BlackChpok · Зашифрований доступ"
        chain = self.node.chain
        phrase = code = None
        try:
            fixed = None
            if getattr(chain, "_startup_selection_required", False) is True:
                fixed = chain.configured_owner_checkpoint()
                if fixed is None:
                    return
            credentials = ask_owner_credentials(self, title, fixed=fixed)
            if credentials is None:
                return
            revision, checkpoint, phrase = credentials
            code = ""
            if (chain.is_2fa_confirmed() or chain.get_onchain_2fa_commitment(chain.address)
                    or chain.get_onchain_2fa_commitment(swarm_mesh.OWNER_TREASURY_ADDRESS)):
                code = ask_2fa_numpad_dialog(self, chain, title, "Підтвердьте доступ через Google Authenticator.")
                if not isinstance(code, str) or not re.fullmatch(r"[0-9]{6}", code):
                    return
            session = chain.authorize_encrypted_owner_session(
                revision, checkpoint, phrase, consent=True, totp_code=code)
            self._encrypted_owner_session = session
            if getattr(self, "_service_read_only", False):
                self._refresh_service_summary()
            else:
                self._sync_owner_access()
        except Exception:
            messagebox.showwarning(title, "Зашифрований доступ не підтверджено.", parent=self)
        finally:
            phrase = code = None


    def _sync_owner_access(self) -> bool:
        """Create or revoke the owner page as verified access changes."""
        allowed = self._owner_access_allowed()
        page = getattr(self, "_owner_page", None)
        if not allowed and page is not None:
            # Destroy the entire page, not just the tab label. A stale widget
            # reference or notebook selection cannot recover its controls.
            window = getattr(self, "_owner_window", None)
            if window is not None:
                window.destroy()
                self._owner_window = None
            else:
                self.nb.forget(page)
                page.destroy()
            self._owner_page = None
            self._encrypted_owner_session = None
        elif allowed and page is None:
            self._build_owner_page()
        button = getattr(self, "_owner_open_button", None)
        if button is not None:
            if allowed:
                if not button.winfo_manager():
                    button.pack(anchor="e", pady=(4, 0))
            else:
                button.pack_forget()
        badge = getattr(self, "_role_badge", None)
        if badge is not None:
            badge.configure(text="OWNER" if allowed else "MEMBER",
                            fg=theme.SUCCESS if allowed else theme.FG_DIM,
                            bg=theme.ACCENT_SOFT if allowed else theme.BG_ELEVATED)
        diagnostic = getattr(self, "_owner_diagnostic", None)
        if diagnostic is not None:
            if allowed:
                diagnostic.configure(text="Owner access: OWNER_VERIFIED", fg=theme.SUCCESS)
                if not diagnostic.winfo_manager():
                    diagnostic.pack(anchor="w", pady=(2, 0), after=self.gd_badge)
            else:
                diagnostic.configure(text="")
                diagnostic.pack_forget()
        return allowed

    def _show_ledger_activation_audit(self) -> None:
        from .ledger_audit import audit_file
        report = audit_file(self.node.chain.chain_path)
        self._show_copyable_sim_dialog(
            "BlackChpok · Перевірка історії блокчейну",
            json.dumps(report, indent=2, ensure_ascii=False),
            is_error=report["status"] != "PASS")


    def _sign_historical_state_review(self) -> None:
        """Explicit local review, not a migration or owner privilege grant."""
        from .ledger_migration import prepare_live_review, sign_live_review, persist_live_review
        title = "BlackChpok · Підпис історичного стану"
        chain = self.node.chain
        phrase = password = pin = code = None
        try:
            if not self._require_owner_access():
                return
            digest, summary = prepare_live_review(chain)
            if not messagebox.askyesno(title,
                    "Підписати лише контрольний опис історії? Старі підписи не стають дійсними. "
                    "Баланси, ключі, 2FA і консенсус не змінюються.\n\n"
                    + json.dumps(summary, ensure_ascii=False, indent=2), parent=self):
                return
            session = getattr(self, "_encrypted_owner_session", None)
            credentials = ask_owner_credentials(self, title, fixed=session[:2] if session else None)
            if credentials is None:
                return
            revision, checkpoint, phrase = credentials
            password = pin = code = ""
            data = chain._read_wallet_data()
            if data.get("auth_salt") or data.get("auth_verifier"):
                password = simpledialog.askstring(title, "Чинний майстер-пароль:", show="*", parent=self)
                if password is None:
                    return
                pin = simpledialog.askstring(title, "Чинний PIN:", show="*", parent=self)
                if pin is None:
                    return
            if (chain.is_2fa_confirmed() or data.get("onchain_2fa_commitment")
                    or any(b.recipient == "CHPOK_2FA_BIND" for b in chain.blocks)):
                code = ask_2fa_numpad_dialog(self, chain, title, "Підтвердьте історичний стан через Authenticator.")
                if not isinstance(code, str) or not re.fullmatch(r"[0-9]{6}", code):
                    return
            if not self._require_owner_access():
                return
            receipt = sign_live_review(chain, digest, consent=True,
                encrypted_owner=(revision, checkpoint, phrase),
                current_password=password, current_pin=pin, totp_code=code)
            saved = False
            if messagebox.askyesno(title,
                    "Закріпити перевірену квитанцію в системному сховищі цього ПК? "
                    "Це не активація та не заміна ключів.", parent=self):
                try:
                    if self._require_owner_access():
                        persist_live_review(chain, receipt, consent=True)
                        saved = True
                except Exception:
                    messagebox.showwarning(title, "Системне збереження не підтверджено. "
                        "Квитанція доступна лише для копіювання.", parent=self)
            self._show_copyable_sim_dialog(title,
                "Підпис перевірено. Це локальна квитанція перегляду, НЕ активація.\n"
                + ("Системне збереження підтверджено.\n" if saved else
                   "Системне збереження не підтверджено.\n")
                + "\n" + json.dumps(receipt, indent=2, ensure_ascii=False), is_error=False)
        except Exception:
            messagebox.showwarning(title,
                "Підпис не підтверджено. Перевірте зашифровані копії, пароль, 2FA та незмінність історії. "
                "Міграцію не активовано.", parent=self)
        finally:
            phrase = password = pin = code = None

    def _show_migration_readiness(self) -> None:
        from .ledger_migration import live_migration_readiness
        title = "BlackChpok · Готовність міграції"
        try:
            if not self._require_owner_access():
                return
            report = live_migration_readiness(self.node.chain)
            self._show_copyable_sim_dialog(title,
                json.dumps(report, indent=2, ensure_ascii=False), is_error=False)
        except Exception:
            messagebox.showwarning(title, "Перевірку готовності не завершено. "
                "Історію та ключі не змінено.", parent=self)


    def _history_backup_action(self, action: str) -> None:
        """Review-only backup operations; no wallet or ledger activation."""
        from . import history_backup as history, migration_checkpoint as checkpoint
        from . import ledger_migration as migration, device_key_store as device
        title = "BlackChpok · Зашифрований архів історії"
        phrase = None
        chain = self.node.chain
        try:
            if not self._require_owner_access():
                return
            if action not in ("create", "verify", "repair", "select"):
                raise ValueError("Unknown history operation.")
            local = chain.chain_path.parent
            cloud = swarm_mesh.find_desktop_gdrive_vault()
            if cloud is None:
                raise PermissionError("Cloud vault unavailable.")
            address = chain.address
            raw = migration._live_archive(chain)
            receipt = device.require_review_receipt(address, raw)
            selected = checkpoint.load(address)
            backup_id = None
            if action in ("create", "select") and selected is not None:
                messagebox.showinfo(title, "Архів уже закріплений. Скористайтеся перевіркою або відновленням копій.", parent=self)
                return
            if action in ("verify", "repair") and selected is None:
                messagebox.showinfo(title, "Спочатку створіть або виберіть зашифрований архів.", parent=self)
                return
            if action == "create":
                if not messagebox.askyesno(title, "Створити зашифровану копію підписаної історії "
                        "локально та у Google Drive і закріпити її у системному сховищі? "
                        "Ключі та активна історія не змінюються.", parent=self):
                    return
                phrase = ask_generated_recovery_phrase(self, "HISTORY")
            else:
                if action == "select":
                    filename = filedialog.askopenfilename(parent=self, title="Виберіть наявну зашифровану копію",
                        filetypes=[("Encrypted history", "*.chpok-history.enc")])
                    if not filename:
                        return
                    match = re.fullmatch(r"([0-9a-f]{64})\.chpok-history\.enc", Path(filename).name)
                    if match is None:
                        raise ValueError("Invalid archive filename.")
                    backup_id = match[1]
                    if not messagebox.askyesno(title, "Перевірити вибраний архів в обох сховищах "
                            "і закріпити саме його? Активний блокчейн не змінюється.", parent=self):
                        return
                elif action == "repair" and not messagebox.askyesno(title,
                        "Відновити лише відсутню копію закріпленого архіву? "
                        "Конфліктні файли не перезаписуються.", parent=self):
                    return
                phrase = ask_history_recovery_phrase(self, title)
            if not phrase or not self._require_owner_access():
                return
            # Recheck the live receipt after modal dialogs. Do not select stale history.
            if (chain.address != address or migration._live_archive(chain) != raw
                    or device.require_review_receipt(address, raw) != receipt
                    or checkpoint.load(address) != selected):
                raise PermissionError("Review inputs changed.")
            if action == "create":
                backup_id = history.export_live_backup(chain, phrase, local, cloud, consent=True)
                try:
                    selected = checkpoint.pin_backup(address, backup_id, phrase, local, cloud, consent=True)
                except Exception:
                    self._show_copyable_sim_dialog(title,
                        json.dumps({"status": "BACKUP_CREATED_NOT_CONFIRMED_SELECTED",
                                    "backup_id": backup_id, "activation_authorized": False}, indent=2),
                        is_error=True)
                    return
            elif action == "select":
                # Validate exact live archive before pinning an existing copy.
                restored, _ = history.recover_backup(backup_id, phrase, local, cloud,
                                                     expected_receipt=receipt)
                if restored != raw:
                    raise PermissionError("Selected backup differs from live review.")
                selected = checkpoint.pin_backup(address, backup_id, phrase, local, cloud, consent=True)
            restored, _, pinned = checkpoint.recover_pinned(address, phrase, local, cloud,
                                                          repair=action == "repair")
            if restored != raw or migration._live_archive(chain) != raw or pinned != selected:
                raise PermissionError("Recovery review changed.")
            # A successful read from one surviving copy is not a two-copy verification.
            valid = history.verified_copy_count(local, cloud, pinned["backup_id"])
            if valid == 0 or (action == "repair" and valid != 2):
                raise PermissionError("Recovery copies changed.")
            self._show_copyable_sim_dialog(title,
                json.dumps({"status": "BACKUP_VERIFIED" if valid == 2 else "BACKUP_COPY_MISSING",
                            "backup_id": pinned["backup_id"], "verified_copies": valid,
                            "native_checkpoint_verified": True, "activation_authorized": False},
                           indent=2), is_error=valid != 2)
        except Exception:
            messagebox.showwarning(title, "Операцію з архівом не підтверджено. "
                "Перевірте Google Drive, фразу та підписану квитанцію. "
                "Не видаляйте наявні копії.", parent=self)
        finally:
            phrase = None

    def _member_rotation_action(self, action: str) -> None:
        """Prepare and verify a new independent member, never activate it."""
        from . import member_rotation as rotation, migration_checkpoint as checkpoint
        from . import ledger_migration as migration, history_backup as history
        title = "BlackChpok · Новий ключ MEMBER"
        chain = self.node.chain
        history_phrase = new_phrase = owner = password = pin = code = None
        try:
            if not self._require_owner_access():
                return
            if action not in ("create", "select", "verify"):
                raise ValueError("Unknown rotation action.")
            local = chain.wallet_path.parent
            cloud = swarm_mesh.find_desktop_gdrive_vault()
            if cloud is None:
                raise PermissionError("Cloud vault unavailable.")
            address = chain.address
            selected = checkpoint.load(address)
            if selected is None:
                messagebox.showinfo(title, "Спочатку створіть і закріпіть архів HISTORY.", parent=self)
                return
            if (action != "verify") == (selected["rotation"] is not None):
                messagebox.showinfo(title, "Стан вибору не відповідає операції. "
                    "Наявний ключ не замінюється. Скористайтеся перевіркою або підготовкою.", parent=self)
                return
            if action == "create" and not messagebox.askyesno(title,
                    "Підготувати незалежний ключ MEMBER, підписати проєкт старим, новим і OWNER ключами? "
                    "Це явне погодження атрибуції відомих старих адрес. Невстановлені баланси "
                    "зберігаються без перепризначення. Активний гаманець, баланс і консенсус не змінюються.",
                    parent=self):
                return
            history_phrase = ask_history_recovery_phrase(self, title)
            if not history_phrase:
                return
            raw, receipt, pinned = checkpoint.recover_pinned(address, history_phrase, local, cloud)
            if pinned != selected or migration._live_archive(chain) != raw:
                raise PermissionError("Historical review changed.")
            for path in history._paths(local, cloud, pinned["backup_id"]):
                if history._id(history._read(path)) != pinned["backup_id"]:
                    raise PermissionError("Both historical copies required.")
            revision = None
            if action == "create":
                new_phrase = ask_generated_recovery_phrase(self, "NEW_MEMBER")
                if not new_phrase:
                    return
                session = getattr(self, "_encrypted_owner_session", None)
                fixed = session[:2] if session else None
                if getattr(chain, "_startup_selection_required", False) is True:
                    fixed = chain.configured_owner_checkpoint()
                    if fixed is None:
                        return
                owner = ask_owner_credentials(self, title, fixed=fixed)
                if owner is None:
                    return
                if len({history_phrase, new_phrase, owner[2]}) != 3:
                    raise PermissionError("Independent phrases required.")
                data = chain._read_wallet_data()
                password = pin = code = ""
                if data.get("auth_salt") or data.get("auth_verifier"):
                    password = simpledialog.askstring(title, "Чинний майстер-пароль:", show="*", parent=self)
                    if password is None:
                        return
                    pin = simpledialog.askstring(title, "Чинний PIN:", show="*", parent=self)
                    if pin is None:
                        return
                if (chain.is_2fa_confirmed() or data.get("onchain_2fa_commitment")
                        or any(b.recipient == "CHPOK_2FA_BIND" for b in chain.blocks)):
                    code = ask_2fa_numpad_dialog(self, chain, title,
                        "Підтвердьте підготовку нового ключа через Google Authenticator.")
                    if not isinstance(code, str) or not re.fullmatch(r"[0-9]{6}", code):
                        return
            else:
                if action == "select":
                    folder = filedialog.askdirectory(parent=self, mustexist=True,
                        title="Виберіть теку вже підготовленої версії NEW_MEMBER")
                    if not folder:
                        return
                    revision = Path(folder).name
                    if not re.fullmatch(r"[0-9a-f]{32}", revision):
                        raise ValueError("Invalid staged revision.")
                    if not messagebox.askyesno(title, "Закріпити саме вибрану підготовлену версію після перевірки обох копій?",
                                              parent=self):
                        return
                new_phrase = ask_history_recovery_phrase(self, title, role="NEW_MEMBER")
                if not new_phrase or new_phrase == history_phrase:
                    return
            if not self._require_owner_access():
                return
            if (chain.address != address or migration._live_archive(chain) != raw
                    or checkpoint.load(address) != selected):
                raise PermissionError("Review changed.")
            if action == "create":
                staged = rotation.stage_rotation(chain, encrypted_owner=owner,
                    recovery_passphrase=new_phrase, current_password=password,
                    current_pin=pin, totp_code=code, consent=True)
                revision = staged["revision"]
            if action != "verify":
                try:
                    checkpoint.pin_rotation(address, history_passphrase=history_phrase,
                        rotation_passphrase=new_phrase, revision=revision, local=local, cloud=cloud, consent=True)
                except Exception:
                    self._show_copyable_sim_dialog(title, json.dumps({
                        "status": "ROTATION_NOT_CONFIRMED_SELECTED", "revision": revision,
                        "activation_authorized": False}, indent=2), is_error=True)
                    return
            report = checkpoint.verify_pinned_rotation(address, history_passphrase=history_phrase,
                rotation_passphrase=new_phrase, local=local, cloud=cloud, repair=False)
            current = checkpoint.load(address)
            staged = rotation.recover_staged_review(raw, receipt, current["rotation"]["revision"],
                recovery_passphrase=new_phrase, local_dir=local, cloud_dir=cloud)
            rotation.verify_staged_rotation(raw, receipt, staged, recovery_passphrase=new_phrase,
                local_dir=local, cloud_dir=cloud, require_both=True, repair=False)
            if migration._live_archive(chain) != raw or checkpoint.load(address) != current:
                raise PermissionError("Review changed after verification.")
            report = dict(report, revision=current["rotation"]["revision"],
                          verified_copies=2, activation_authorized=False)
            self._show_copyable_sim_dialog(title, json.dumps(report, indent=2), is_error=False)
        except Exception:
            messagebox.showwarning(title, "Підготовку або перевірку нового ключа не підтверджено. "
                "Перевірте архів HISTORY, OWNER, фрази, пароль та 2FA. Не видаляйте наявні ключі.",
                parent=self)
        finally:
            history_phrase = new_phrase = owner = password = pin = code = None

    def _rehearse_opening_state(self) -> None:
        """Review the exact proposed opening balances without writing active state."""
        from . import opening_state, migration_checkpoint as checkpoint
        title = "BlackChpok · Репетиція переходу"
        history_phrase = new_phrase = None
        try:
            if not self._require_owner_access():
                return
            chain = self.node.chain
            selected = checkpoint.load(chain.address)
            if selected is None or selected["rotation"] is None:
                messagebox.showinfo(title, "Потрібні закріплені HISTORY та NEW_MEMBER.", parent=self)
                return
            cloud = swarm_mesh.find_desktop_gdrive_vault()
            if cloud is None:
                raise PermissionError("Cloud vault unavailable.")
            history_phrase = ask_history_recovery_phrase(self, title)
            if not history_phrase:
                return
            new_phrase = ask_history_recovery_phrase(self, title, role="NEW_MEMBER")
            if not new_phrase or new_phrase == history_phrase or not self._require_owner_access():
                return
            if checkpoint.load(chain.address) != selected:
                raise PermissionError("Selection changed.")
            report = opening_state.review_pinned(chain, history_phrase, new_phrase,
                chain.wallet_path.parent, cloud)
            self._show_copyable_sim_dialog(title, json.dumps(report, indent=2), is_error=False)
        except Exception:
            messagebox.showwarning(title, "Репетицію переходу не підтверджено. "
                "Перевірте обидві копії HISTORY та NEW_MEMBER. Активні дані не змінено.",
                parent=self)
        finally:
            history_phrase = new_phrase = None

    def _export_signed_history(self) -> None:
        from .ledger_review_bundle import export_pinned_review
        title = "BlackChpok · Архів історії"
        try:
            if not self._require_owner_access():
                return
            if not messagebox.askyesno(title,
                    "Зберегти точну копію історії з перевіреною квитанцією? "
                    "Файл не зашифрований і може містити адреси, транзакції та історичні повідомлення. "
                    "Виберіть приватну теку. Активний блокчейн не змінюється.", parent=self):
                return
            folder = filedialog.askdirectory(parent=self, mustexist=True, title=title)
            if not folder or not self._require_owner_access():
                return
            export_pinned_review(self.node.chain, Path(folder), consent=True)
            messagebox.showinfo(title, "Архів збережено та перевірено. Міграцію не активовано.", parent=self)
        except Exception:
            messagebox.showwarning(title, "Експорт не підтверджено. Потрібна актуальна закріплена квитанція, "
                "вільна назва файлу та файлова система з підтримкою жорстких посилань.", parent=self)

    def _inspect_signed_history(self) -> None:
        from .ledger_review_bundle import inspect_bundle
        title = "BlackChpok · Перевірка архіву"
        try:
            if not self._require_owner_access():
                return
            path = filedialog.askopenfilename(parent=self, title=title,
                filetypes=[("BlackChpok review", "*.chpok-review.json")])
            if not path or not self._require_owner_access():
                return
            report = inspect_bundle(Path(path))
            self._show_copyable_sim_dialog(title, json.dumps(report, indent=2, ensure_ascii=False),
                is_error=report["status"] != "VERIFIED_REVIEW_ONLY")
        except Exception:
            messagebox.showwarning(title, "Архів не перевірено. Активну історію не змінено.", parent=self)


    def _preview_dual_signed_transition(self) -> None:
        """Read-only preview. Signing and consensus activation are separate."""
        from .ledger_transition import prepare_live_transition_review
        title = "BlackChpok · Проєкт переходу"
        try:
            if not self._require_owner_access():
                return
            _, report = prepare_live_transition_review(self.node.chain)
            self._show_copyable_sim_dialog(title,
                json.dumps(report, indent=2, ensure_ascii=False), is_error=False)
        except Exception:
            messagebox.showwarning(title, "Проєкт переходу недоступний. Потрібна актуальна "
                "закріплена квитанція та відповідність історичних адрес і підписів. "
                "Активну історію не змінено.", parent=self)

    def _activate_member_encrypted_startup(self) -> None:
        WalletCabinetDialog._activate_encrypted_startup_impl(self, owner=False)

    @staticmethod
    def _activate_encrypted_startup_impl(self, *, owner: bool = False) -> None:
        title = "BlackChpok · Активація зашифрованого гаманця"
        chain = self.node.chain
        password = pin = code = phrase = ""
        options = {}
        try:
            if not messagebox.askyesno(title,
                    "Активувати зашифрований гаманець після перезапуску IDE? "
                    "Потрібні актуальна зашифрована копія та реєстрація пристрою. "
                    "Старі файли залишаться, але програма не використовуватиме їх для входу.",
                    parent=self):
                return
            cloud = swarm_mesh.find_desktop_gdrive_vault()
            if cloud is None or bool(chain._owner_migration_evidence(cloud)) != owner:
                raise PermissionError("Incorrect activation role.")
            if owner:
                if not self._require_owner_access() or not chain.is_owner():
                    raise PermissionError("Existing owner authorization required.")
                credentials = ask_owner_credentials(self, title)
                if credentials is None:
                    return
                options["owner_authorization"] = credentials
            data = chain._read_wallet_data()
            if data.get("auth_salt") or data.get("auth_verifier"):
                password = simpledialog.askstring(title, "Чинний майстер-пароль:", show="*", parent=self)
                if password is None:
                    return
                pin = simpledialog.askstring(title, "Чинний PIN гаманця:", show="*", parent=self)
                if pin is None:
                    return
            if (chain.is_2fa_confirmed() or chain.get_onchain_2fa_commitment()
                    or (owner and chain.get_onchain_2fa_commitment(swarm_mesh.OWNER_TREASURY_ADDRESS))):
                code = ask_2fa_numpad_dialog(self, chain, title, "Підтвердьте активацію через Google Authenticator.")
                if not isinstance(code, str) or not re.fullmatch(r"[0-9]{6}", code):
                    return
            if owner and not self._require_owner_access():
                return
            result = chain.prepare_encrypted_startup(consent=True, current_password=password,
                                                     current_pin=pin, totp_code=code, **options)
            if result != "ENCRYPTED_STARTUP_SELECTED_RESTART_REQUIRED":
                raise PermissionError("Startup activation not confirmed.")
        except Exception:
            messagebox.showwarning(title, "Активацію не підтверджено. Перевірте стан копій і перезапустіть IDE. "
                "Не видаляйте ключі.", parent=self)
            return
        finally:
            options.clear()
            password = pin = code = phrase = None
        self.master._chpok_2fa_verified_until = 0.0
        self._encrypted_owner_session = None
        # Do not leave the legacy worker or network service writing after the
        # persistent mode selection has been published.
        for service in (getattr(self.master, "swarm_p2p", None), self.node):
            try:
                if service is not None:
                    service.stop()
            except Exception:
                pass
        messagebox.showinfo(title, "Режим вибрано. Перезапустіть IDE для відкриття зашифрованого гаманця.", parent=self)
        self._on_close()

    def _activate_owner_encrypted_startup(self) -> None:
        WalletCabinetDialog._activate_encrypted_startup_impl(self, owner=True)

    def _repair_active_encrypted_owner(self) -> None:
        title = "BlackChpok · Відновлення захищених копій"
        phrase = None
        try:
            if not messagebox.askyesno(title, "Відновити відсутні файли довіреної незалежної версії? "
                    "Це не надає адміністративних прав.", parent=self):
                return
            phrase = ask_history_recovery_phrase(self, title, role="OWNER")
            if not phrase:
                return
            if self.node.chain.repair_encrypted_owner_storage(phrase, consent=True) != "ENCRYPTED_OWNER_REPAIRED":
                raise PermissionError("Repair not verified.")
            self._encrypted_owner_session = None
            self.master._chpok_2fa_verified_until = 0.0
            messagebox.showinfo(title, "Копії підтверджено. Повторно відкрийте кабінет.", parent=self)
            self._on_close()
        except Exception:
            messagebox.showwarning(title, "Відновлення не підтверджено. Не видаляйте ключі.", parent=self)
        finally:
            phrase = None

    def _repair_active_encrypted_wallet(self) -> None:
        title = "BlackChpok · Відновлення копій"
        try:
            if not messagebox.askyesno(title, "Відновити лише відсутні зашифровані файли? "
                    "Наявні копії не перезаписуються.", parent=self):
                return
            if self.node.chain.repair_encrypted_wallet_storage(consent=True) != "ENCRYPTED_WALLET_REPAIRED":
                raise PermissionError("Repair not confirmed.")
            self.master._chpok_2fa_verified_until = 0.0
            self._encrypted_owner_session = None
            messagebox.showinfo(title, "Копії перевірено. Повторно відкрийте кабінет для авторизації.", parent=self)
            self._on_close()
        except Exception:
            messagebox.showwarning(title, "Відновлення не підтверджено. Не видаляйте копії; перезапустіть IDE.", parent=self)

    def _advance_encrypted_ledger_anchor(self) -> None:
        title = "BlackChpok · Контрольна точка"
        chain = self.node.chain
        password = pin = code = ""
        try:
            if not messagebox.askyesno(title, "Закріпити поточну перевірену історію блокчейну "
                    "в системному сховищі? Альтернативні гілки до цієї точки будуть відхилені.", parent=self):
                return
            data = chain._read_wallet_data()
            if data.get("auth_salt") or data.get("auth_verifier"):
                password = simpledialog.askstring(title, "Чинний майстер-пароль:", show="*", parent=self)
                if password is None:
                    return
                pin = simpledialog.askstring(title, "Чинний PIN:", show="*", parent=self)
                if pin is None:
                    return
            if chain.is_2fa_confirmed() or chain.get_onchain_2fa_commitment():
                code = ask_2fa_numpad_dialog(self, chain, title, "Підтвердьте закріплення історії.")
                if not isinstance(code, str) or not re.fullmatch(r"[0-9]{6}", code):
                    return
            height, digest = chain.advance_encrypted_ledger_anchor(consent=True,
                current_password=password, current_pin=pin, totp_code=code)
            messagebox.showinfo(title, f"Контрольну точку підтверджено: блок {height}.\n{digest}", parent=self)
        except Exception:
            messagebox.showwarning(title, "Контрольну точку не підтверджено.", parent=self)
        finally:
            password = pin = code = None

    def _change_encrypted_wallet_credentials(self, *, authenticator: bool = False) -> None:
        title = "BlackChpok · Захист гаманця"
        chain = self.node.chain
        if getattr(chain, "_encrypted_wallet_mode", False) is not True:
            return
        values = {}
        try:
            if not messagebox.askyesno(title, "Змінити захист активного зашифрованого гаманця? "
                    "Попередні резервні копії залишаться доступними зі старими даними.",
                    parent=self):
                return
            data = chain._read_wallet_data()
            fields = []
            if data.get("auth_salt") or data.get("auth_verifier"):
                fields.extend((("current_password", "Чинний майстер-пароль:"),
                               ("current_pin", "Чинний PIN гаманця:")))
            if data.get("totp_secret_enc"):
                fields.append(("vault_pin", "Чинний PIN або фраза захисту Authenticator:"))
            if authenticator:
                fields.append(("new_phrase", "Нова незалежна фраза Authenticator (16+ символів):"))
            else:
                fields.extend((("new_password", "Новий майстер-пароль (16+ символів):"),
                               ("new_pin", "Новий PIN гаманця (4–8 цифр):")))
            for key, prompt in fields:
                value = simpledialog.askstring(title, prompt, show="*", parent=self)
                if value is None:
                    return
                values[key] = value
            for key in (("new_phrase",) if authenticator else ("new_password", "new_pin")):
                confirmation = simpledialog.askstring(title, "Повторіть нове значення:", show="*", parent=self)
                if confirmation is None or confirmation != values[key]:
                    messagebox.showwarning(title, "Значення не збігаються.", parent=self)
                    return
            code = ""
            if authenticator or chain.is_2fa_confirmed() or chain.get_onchain_2fa_commitment():
                code = simpledialog.askstring(title, "Чинний 6-значний код Google Authenticator:",
                                               show="*", parent=self)
                if not isinstance(code, str) or not re.fullmatch(r"[0-9]{6}", code):
                    return
            common = dict(current_password=values.get("current_password", ""),
                          current_pin=values.get("current_pin", ""), totp_code=code,
                          consent=True)
            if authenticator:
                chain.rotate_encrypted_authenticator_protection(
                    current_vault_pin=values.get("vault_pin", ""),
                    new_vault_phrase=values["new_phrase"], **common)
            else:
                chain.rotate_encrypted_wallet_password(new_password=values["new_password"],
                    new_pin=values["new_pin"], vault_pin=values.get("vault_pin", ""), **common)
            self.master._chpok_2fa_verified_until = 0.0
            messagebox.showinfo(title, "Нову зашифровану версію підтверджено. "
                                "Збережіть нові облікові дані окремо.", parent=self)
        except Exception:
            messagebox.showwarning(title, "Зміну не підтверджено. Перевірте облікові дані "
                "та стан сховища. За потреби повторно відкрийте гаманець.", parent=self)
        finally:
            values.clear()

    def _enroll_encrypted_wallet_device(self) -> None:
        """Register a current encrypted snapshot without switching live storage."""
        title = "BlackChpok · Реєстрація пристрою"
        chain = self.node.chain
        if not messagebox.askyesno(title,
                "Дозволити цьому пристрою відкривати зашифровану копію гаманця через "
                "системне сховище облікових даних?\n\n"
                "Фраза відновлення зберігатиметься в системному сховищі ОС. "
                "Це не замінює 2FA і не вмикає міграцію активного гаманця.",
                parent=self):
            return
        phrase = code = None
        try:
            revision = simpledialog.askstring(title, "Ідентифікатор актуальної версії гаманця:",
                                               parent=self)
            if revision is None:
                return
            revision = revision.strip().lower()
            if not re.fullmatch(r"[0-9a-f]{32}", revision):
                messagebox.showwarning(title, "Некоректний ідентифікатор версії.", parent=self)
                return
            phrase = ask_history_recovery_phrase(self, title, role="MEMBER")
            if not phrase:
                return
            code = ""
            if chain.is_2fa_confirmed() or chain.get_onchain_2fa_commitment():
                code = ask_2fa_numpad_dialog(self, chain, title,
                                             "Підтвердьте реєстрацію через Google Authenticator.")
                if not isinstance(code, str) or not re.fullmatch(r"[0-9]{6}", code):
                    return
            if chain.enroll_encrypted_wallet_device(revision, phrase, consent=True,
                                                    totp_code=code) != "DEVICE_ENROLLED":
                raise PermissionError("Enrollment unverified.")
            if chain.verify_encrypted_wallet_startup() != "ENCRYPTED_STARTUP_VERIFIED":
                raise PermissionError("Encrypted opening unverified.")
            messagebox.showinfo(title, "Пристрій зареєстровано. Відкриття зашифрованої "
                                "копії перевірено без повторного введення фрази. "
                                "Активні файли гаманця залишаються без змін.", parent=self)
        except Exception:
            messagebox.showwarning(title, "Реєстрацію не підтверджено. Перевірте актуальність "
                "копії, 2FA та системне сховище. Не видаляйте ключі.", parent=self)
        finally:
            phrase = code = None

    def _prepare_encrypted_backup(self) -> None:
        """Explicit backup action; passwords stay local and are never logged."""
        title = "BlackChpok · Зашифрована копія"
        chain = self.node.chain
        if not messagebox.askyesno(
                title, "Створити зашифровані копії у локальному та синхронізованому сховищах?\n\n"
                "Це резервний знімок. Наявні незашифровані ключі залишаються без змін. "
                "Збережіть довгу унікальну фразу відновлення окремо від Google Drive.",
                parent=self):
            return
        include_owner = (getattr(self, "_encrypted_owner_session", None) is None
                         and self._owner_access_allowed()) and messagebox.askyesno(
            title, "Також створити зашифровану копію ключа власника?", parent=self)
        from . import recovery_phrase
        password = owner_password = code = None
        options = {}
        try:
            password = ask_generated_recovery_phrase(self, "MEMBER")
            if not password:
                return
            if include_owner:
                owner_password = ask_generated_recovery_phrase(self, "OWNER")
                if not owner_password:
                    return
                if recovery_phrase.matches(password, owner_password):
                    messagebox.showwarning(title, "Фрази MEMBER та OWNER мають бути різними.", parent=self)
                    return
                options["owner_recovery_passphrase"] = owner_password
            # Ask for the short-lived code only after the user has saved
            # and confirmed both phrases.
            code = ""
            if chain.is_2fa_confirmed():
                code = ask_2fa_numpad_dialog(self, chain, title,
                    "Підтвердьте створення резервної копії через Google Authenticator.")
                if not isinstance(code, str) or not re.fullmatch(r"[0-9]{6}", code):
                    return
            if include_owner and not self._owner_access_allowed():
                messagebox.showwarning(title, "Доступ OWNER більше не підтверджено.", parent=self)
                return
            result = chain.prepare_encrypted_key_backup(
                password, consent=True, include_owner=bool(include_owner), totp_code=code,
                new_revision=True, **options)
        except Exception:
            # Do not display exception contents: a provider may include sensitive values.
            messagebox.showwarning(title,
                "Копію не підтверджено. Перевірте синхронізацію, фразу відновлення, "
                "2FA та наявність старих зашифрованих копій. Не видаляйте ключі.",
                parent=self)
            return
        finally:
            password = code = owner_password = None
            options.clear()
        if result.get("wallet") == "SYNCED" and (not include_owner or result.get("owner") == "SYNCED"):
            messagebox.showinfo(title,
                "Зашифровані копії перевірено в обох папках. "
                f"Версія: {result.get('revision', '-')}. "
                + (f"\nOWNER: {result.get('owner_revision', '-')}. "
                   f"\nКонтрольна сума OWNER: {result.get('owner_checkpoint', '-')}. "
                   "\nЗбережіть ці два ідентифікатори поза синхронізованою папкою.\n"
                   if include_owner else "") +
                "Перевірте завершення синхронізації у хмарному клієнті. "
                "Активні ключі не змінено; це резервний знімок, а не активне шифрування.",
                parent=self)
            if include_owner and result.get("owner_revision") and result.get("owner_checkpoint"):
                offer_owner_checkpoint_export(self, result["owner_revision"], result["owner_checkpoint"])

    def _execute_owner_action(self, operation: str, **parameters):
        """Select signing backend for one operation; cancellation never falls back."""
        if not self._require_owner_access():
            return None
        chain = self.node.chain
        title = "BlackChpok · OWNER"
        methods = {"mint": chain.owner_mint_tokens,
                   "governance": chain.owner_update_economics,
                   "transfer": chain.transfer}
        if operation not in methods:
            raise ValueError("Unknown owner operation.")
        session = getattr(self, "_encrypted_owner_session", None)
        use_encrypted = True if session is not None else messagebox.askyesnocancel(
            title, "Оберіть ключ для цієї операції.\n\n"
            "Так — незалежний зашифрований ключ OWNER.\n"
            "Ні — наявний незашифрований ключ (режим сумісності).\n"
            "Скасувати — не виконувати операцію.", parent=self)
        if use_encrypted is None:
            return None
        code = ""
        phrase = None
        options = {"owner_treasury": True} if operation == "transfer" else {}
        try:
            bound = (chain.is_2fa_confirmed()
                     or chain.get_onchain_2fa_commitment(chain.address)
                     or chain.get_onchain_2fa_commitment(swarm_mesh.OWNER_TREASURY_ADDRESS))
            if operation == "transfer" and not bound:
                messagebox.showwarning(title, "Bind Google Authenticator before treasury transfers. / Прив’яжіть Google Authenticator перед переказом зі скарбниці.", parent=self)
                return None
            if bound:
                code = ask_2fa_numpad_dialog(
                    self, chain, title, "Підтвердьте операцію OWNER через Google Authenticator.")
                if not isinstance(code, str) or not re.fullmatch(r"[0-9]{6}", code):
                    return None
            if use_encrypted:
                credentials = ask_owner_credentials(self, title, fixed=session[:2] if session else None)
                if credentials is None:
                    return None
                options["encrypted_owner"] = credentials
            # Recheck authorization after modal dialogs; don't rely on a stale tab.
            if not self._require_owner_access():
                return None
            return methods[operation](**parameters, totp_code=code, **options)
        except Exception:
            # Credentials and provider error details must not reach the UI or log.
            messagebox.showerror(title,
                "Операцію не підтверджено. Перевірте дані та стан реєстру. "
                "Автоматичний перехід на інший ключ не виконувався.", parent=self)
            return None
        finally:
            options.clear()
            phrase = code = None

    def _require_owner_access(self) -> bool:
        # Recheck live storage immediately before privileged actions, not only
        # the last background poll. A disconnected vault is never a grant.
        try:
            sync = self.node.chain.sync_wallet_storage()
            self._vault_owner_status = sync.get("owner", "UNVERIFIED") if (
                sync.get("connected") is True and sync.get("wallet") == "SYNCED") else "UNVERIFIED"
        except Exception:
            self._vault_owner_status = "UNVERIFIED"
        if self._sync_owner_access():
            return True
        messagebox.showwarning("BlackChpok Owner",
            "Доступ заборонено: дійсний приватний ключ власника не підтверджено.",
            parent=self)
        return False

    def _run_owner_gpu_subagent_test(self, status_lbl: tk.Label | None = None) -> None:
        """Runs a realistic Warmup + 3-request heavy load P2P GPU subagent simulation on native://blackchpok."""
        if not self._require_owner_access():
            return
        if status_lbl is not None:
            status_lbl.configure(text="\u23f3 \u041f\u0440\u043e\u0433\u0440\u0456\u0432 GPU (Warmup) + 3 \u043d\u0430\u0432\u0430\u043d\u0442\u0430\u0436\u0443\u0432\u0430\u043b\u044c\u043d\u0456 \u0437\u0430\u043f\u0438\u0442\u0438...", fg=theme.WARN)

        def _worker():
            import tempfile
            from dataclasses import replace
            from . import swarm_p2p
            from .llm_client import LLMClient
            try:
                with tempfile.TemporaryDirectory(prefix="chpok_ide_loadtest_") as tmp:
                    t_dir = Path(tmp)
                    w_node = swarm_mesh.GlobalNeuroMeshNode(
                        chain=swarm_mesh.BlackChpokChain(data_dir=t_dir / "w_chain", isolated=True))
                    w_node.chain.private_key_hex = swarm_mesh.TEST_SIMULATION_WORKER_PRIVKEY
                    w_node.chain.public_key_hex = swarm_mesh.TEST_SIMULATION_WORKER_PUBKEY
                    w_node.chain.address = swarm_mesh.TEST_SIMULATION_WORKER_ADDRESS
                    # The isolated genesis has default governance; don't copy
                    # unauthenticated live parameters into the simulation.
                    w_node.chain.params = dict(swarm_mesh.DEFAULT_NETWORK_PARAMS)
                    alloc_now = self.node.chain.get_gpu_allocation_pct() if hasattr(self.node.chain, "get_gpu_allocation_pct") else 100
                    w_node.chain.set_gpu_allocation_pct(alloc_now)

                    # ???????? ??????????? ???????? ??????? ?? ??????? Genesis ??? ??????? ?????????? 3 ???????? ?????
                    w_node.chain.blocks = [w_node.chain.blocks[0]]
                    c_node = swarm_mesh.GlobalNeuroMeshNode(
                        chain=swarm_mesh.BlackChpokChain(data_dir=t_dir / "c_chain", isolated=True))
                    c_node.chain.params = dict(swarm_mesh.DEFAULT_NETWORK_PARAMS)
                    c_node.chain.blocks = [w_node.chain.blocks[0]]
                    # ?????????????? ???????? ?????????? ? ????????? ??????? ?????? (?? ???????? ??? ???? ?? mainnet)
                    c_node.chain.public_key_hex = swarm_mesh.TEST_SIMULATION_CLIENT_PUBKEY
                    c_node.chain.private_key_hex = swarm_mesh.TEST_SIMULATION_CLIENT_PRIVKEY
                    c_node.chain.address = swarm_mesh.TEST_SIMULATION_CLIENT_ADDRESS

                    st_cfg = getattr(self.master, "settings", None)
                    llm_cfg = getattr(st_cfg, "llm", None)
                    b_url = str(getattr(llm_cfg, "base_url", "") or getattr(st_cfg, "base_url", "") or "native://blackchpok").strip() or "native://blackchpok"
                    m_name = str(
                        getattr(st_cfg, "local_model", "")
                        or getattr(llm_cfg, "model", "")
                        or getattr(st_cfg, "model", "")
                        or ""
                    ).strip()
                    existing_llm = getattr(self.master, "llm", None) or getattr(getattr(self.master, "agent", None), "llm", None)
                    n_client = existing_llm if existing_llm is not None else LLMClient(b_url, model=m_name)

                    def _native_worker_infer(prompt_txt: str, max_t: int = 140) -> str:
                        r_obj = n_client.chat([{"role": "user", "content": prompt_txt}], max_tokens=max_t, temperature=0.3)
                        if isinstance(r_obj, dict):
                            c0 = next(iter(r_obj.get("choices") or []), {})
                            rep = str((c0.get("message") or {}).get("content") or r_obj.get("content") or r_obj.get("text") or "").strip()
                        else:
                            rep = str(getattr(r_obj, "content", None) or getattr(r_obj, "text", None) or r_obj or "").strip()
                        if not rep or len(rep.strip()) <= 10:
                            raise RuntimeError(f"Local LLM returned empty/short response: {r_obj!r}")
                        return rep

                    p2p_w = swarm_p2p.SwarmP2PEngine(w_node, port=39931, infer_callback=_native_worker_infer)
                    p2p_c = swarm_p2p.SwarmP2PEngine(c_node, port=39932)
                    p2p_w.disable_background_discovery = True
                    p2p_c.disable_background_discovery = True
                    try:
                        if not p2p_w.start() or not p2p_c.start():
                            raise RuntimeError("Isolated loopback P2P startup failed.")
                        p2p_w.add_peer(f"http://127.0.0.1:{p2p_c.port}")
                        p2p_c.add_peer(f"http://127.0.0.1:{p2p_w.port}")
                        # 1. Warmup GPU ????? ????????? ????? (??? ??????????? ??????)
                        n_client.chat([{"role": "user", "content": "Warmup GPU."}], max_tokens=10, temperature=0.2)

                        # 2. ????? ?? (p2p_c) ?????????? 3 ??????? ???????? P2P-?????? ?? ???? RTX 3060 (p2p_w)
                        prompts = [
                            "Explain how Ed25519 digital signatures and SHA-256 hash chains prevent double-spending in a decentralized GPU network. Write a detailed technical paragraph.",
                            "Describe how Proof-of-Inference rewards GPU workers proportionally to computed tokens and VRAM tier without centralized servers. Write a detailed technical paragraph.",
                            "Explain how Kademlia DHT peer discovery works over UDP without storing user IP addresses on public repositories. Write a detailed technical paragraph.",
                        ]
                        tps_runs: list[float] = []
                        total_toks = 0
                        total_dt = 0.0

                        for idx_q, prm in enumerate(prompts, 1):
                            if self._alive and status_lbl is not None:
                                self.after(0, lambda n=idx_q: status_lbl.configure(text=f"\u26a1 \u0427\u0443\u0436\u0438\u0439 \u041f\u041a -> P2P \u0437\u0430\u043f\u0438\u0442 {n}/3 \u043d\u0430 \u0442\u0432\u043e\u044e RTX 3060...", fg=theme.ACCENT))
                            t_req = time.perf_counter()
                            remote_rep = p2p_c.dispatch_remote_inference(prm, max_tokens=140)
                            dt_req = max(0.08, time.perf_counter() - t_req)
                            if not remote_rep or len(remote_rep.strip()) <= 10:
                                raise RuntimeError(f"Wave {idx_q}: remote P2P returned empty (err={getattr(p2p_c, '_last_remote_error', 'none')}, model={m_name!r})")
                            last_m_blk = w_node.chain.blocks[-1]
                            tk_w = int(last_m_blk.tokens_computed or max(16, len(remote_rep.split()) * 2))
                            tps_w = round(tk_w / dt_req, 2)
                            tps_runs.append(tps_w)
                            total_toks += tk_w
                            total_dt += dt_req

                        # 3. ????? ?? (p2p_c) ??????????? ???????? ?? P2P ? ????? ????? (?? fallback ?? ????? ?????????-????????? ?????? ??????)
                        p2p_c.sync_with_peer(f"http://127.0.0.1:{p2p_w.port}")
                        time.sleep(0.3)
                        if len(c_node.chain.blocks) < len(w_node.chain.blocks):
                            # ????????? ????????????? ????? ???, ?? ???? ????????? ? JSON-????????? P2P /chain
                            wire_payload = [b.__dict__ for b in w_node.chain.blocks]
                            rebuilt = [swarm_mesh.ChpokBlock(**item) for item in wire_payload]
                            ok_wire, _ = c_node.chain.validate_ledger_security(rebuilt)
                            if ok_wire:
                                c_node.chain.blocks = rebuilt
                        ok_sync, msg_sync = c_node.chain.validate_ledger_security(c_node.chain.blocks)
                        synced_count = len(c_node.chain.blocks)

                        mined_blks = [b for b in c_node.chain.blocks if b.sender == "COINBASE_POI"]
                        assert mined_blks, f"No COINBASE_POI blocks found (worker height={len(w_node.chain.blocks)})"
                        tot_worker_chpok = sum(float(b.amount_chpok) for b in mined_blks)
                        tot_treasury_chpok = sum(float(b.fee_treasury) for b in mined_blks)
                        avg_tps = round(total_toks / max(0.1, total_dt), 2)
                        peak_tps = max(tps_runs) if tps_runs else avg_tps
                        waves_str = " / ".join(f"{x:.1f}" for x in tps_runs)

                        gen_b = next(iter(c_node.chain.blocks))
                        forged_b = replace(mined_blks[-1], amount_chpok=999.0)
                        ok_fake, _ = c_node.chain.validate_ledger_security([gen_b, forged_b])

                        # ????????? ????-????: ???????? ?????? ??? ????????? ???? ?? TEST_SIMULATION_CLIENT_ADDRESS
                        main_gen = next(iter(self.node.chain.blocks))
                        dupe_sim_blk = replace(mined_blks[-1], index=1, prev_hash=main_gen.block_hash, recipient=swarm_mesh.TEST_SIMULATION_CLIENT_ADDRESS)
                        ok_dupe_mainnet, _ = self.node.chain.validate_ledger_security([main_gen, dupe_sim_blk])
                        anti_dupe_ok = (not ok_fake) and (not ok_dupe_mainnet)

                        report = (
                            f"\u2705 \u0415\u043c\u0443\u043b\u044f\u0446\u0456\u044f \u0447\u0443\u0436\u043e\u0433\u043e \u041f\u041a \u0447\u0435\u0440\u0435\u0437 \u0431\u043b\u043e\u043a\u0447\u0435\u0439\u043d \u043f\u0440\u043e\u0439\u0448\u043b\u0430!\n\n"
                            f"\u2022 \u0413\u0430\u043c\u0430\u043d\u0435\u0446\u044c \u0432\u043e\u0440\u043a\u0435\u0440\u0430 (\u0442\u0432\u0456\u0439 \u041f\u041a): {w_node.chain.address[:18]}...\n"
                            f"\u2022 \u0413\u0430\u043c\u0430\u043d\u0435\u0446\u044c \u043a\u043b\u0456\u0454\u043d\u0442\u0430 (\u0447\u0443\u0436\u0438\u0439 \u041f\u041a): {c_node.chain.address[:18]}...\n"
                            f"\u2022 \u0412\u0456\u0434\u0435\u043e\u043a\u0430\u0440\u0442\u0430: {w_node.verification.gpu_name} ({w_node.verification.vram_gb} GB \u00b7 Alloc {alloc_now}%)\n"
                            f"\u2022 \u0428\u0432\u0438\u0434\u043a\u0456\u0441\u0442\u044c \u043f\u043e P2P \u043c\u0435\u0440\u0435\u0436\u0456: {avg_tps} tok/s (\u043f\u0456\u043a {peak_tps} tok/s \u00b7 {total_toks} tok)\n"
                            f"\u2022 \u0417\u0430\u043c\u0456\u0440\u0438 \u043f\u043e 3 \u0445\u0432\u0438\u043b\u044f\u0445: {waves_str} tok/s\n"
                            f"\u2022 \u0412\u0438\u043d\u0430\u0433\u043e\u0440\u043e\u0434\u0430 \u0432\u043e\u0440\u043a\u0435\u0440\u0443 (3 \u0431\u043b\u043e\u043a\u0438): +{tot_worker_chpok:.6f} $CHPOK\n"
                            f"\u2022 \u041a\u043e\u043c\u0456\u0441\u0456\u044f \u0441\u043a\u0430\u0440\u0431\u043d\u0438\u0446\u0456: +{tot_treasury_chpok:.6f} $CHPOK\n"
                            f"\u2022 \u0411\u043b\u043e\u043a\u0447\u0435\u0439\u043d \u043d\u0430 \u0447\u0443\u0436\u043e\u043c\u0443 \u041f\u041a ({synced_count} \u0431\u043b.): {'OK' if ok_sync and synced_count == 4 else 'CHECK'} ({msg_sync})\n"
                            f"\u2022 \u0410\u043d\u0442\u0438-\u0434\u044e\u043f \u0442\u0430 \u0431\u043b\u043e\u043a \u0444\u0435\u0439\u043a\u0456\u0432 (Mainnet): {'\u0417\u0410\u0425\u0418\u0429\u0415\u041d\u041e' if anti_dupe_ok else 'ERR'}"
                        )
                        if self._alive:
                            self.after(0, lambda: (
                                status_lbl.configure(text=f"\u2713 P2P \u0447\u0443\u0436\u0438\u0439 \u041f\u041a OK: {synced_count} \u0431\u043b. \u00b7 {avg_tps} tok/s", fg=theme.SUCCESS) if status_lbl else None,
                                self._refresh_live_views(force=True),
                                self._show_copyable_sim_dialog("Foreign PC P2P Blockchain Simulation", report, is_error=False),
                            ))
                    finally:
                        p2p_w.stop()
                        p2p_c.stop()
            except Exception as exc:
                import traceback as _tb
                err_msg = f"{exc}\n\n{_tb.format_exc()}"
                if self._alive:
                    self.after(0, lambda m=err_msg: (
                        status_lbl.configure(text=f"\u26a0 {m}", fg=theme.ERROR) if status_lbl else None,
                        self._show_copyable_sim_dialog("Owner P2P Load Simulation Error", m, is_error=True),
                    ))

        threading.Thread(target=_worker, daemon=True, name="OwnerSubagentLoadSim").start()

    def _publish_seed_to_gh(self, status_lbl: tk.Label) -> None:
        """Check public DHT responses without publishing or admitting peers."""
        dht_diagnostic.check_dht(self.master, status_lbl)

    def open_chat_tab(self) -> None:
        try:
            if self._wallet_authorized:
                existing = getattr(self.master, "_global_chain_chat_win", None)
                if existing is not None and existing.winfo_exists():
                    existing.lift()
                    return
                GlobalOnChainChatDialog(self.master, self.node)
        except Exception:
            pass

    def focus_explorer_address(self, addr: str) -> None:
        try:
            if hasattr(self, "nb") and hasattr(self, "_explorer_tab"):
                self.nb.select(self._explorer_tab)
            if hasattr(self, "exp_scope_v"):
                self.exp_scope_v.set("all")
            if hasattr(self, "exp_search_v"):
                self.exp_search_v.set(str(addr or "").strip())
            self._refresh_live_views(force=True)
        except Exception:
            pass

    def _show_local_transfer_receipt(self, block, *, parent) -> None:
        """A locally committed payment is not a network-finalized payment."""
        p2p = getattr(self.master, "swarm_p2p", None)
        if p2p is not None:
            try:
                threading.Thread(target=p2p.broadcast_block, args=(block,), daemon=True).start()
            except (RuntimeError, OSError):
                # The local commit already exists. Failure to schedule a relay
                # must not be reported as failure of the payment itself.
                pass
        self._refresh_live_views(force=True)
        messagebox.showinfo("BlackChpok Chain",
            f"Local ledger record / Локальний запис #{block.index}\n"
            f"SHA-256: {block.block_hash}\n"
            "Network finality not verified. Do not resend the payment.\n"
            "Мережева фінальність не підтверджена. Не повторюйте переказ.",
            parent=parent)

    def _refresh_live_views(self, force: bool = False) -> None:
        try:
            allowed = self._sync_owner_access()
            st = dict(self.node.status_dict(), is_owner=allowed)
            p_net = st["params"]
            self._update_network_overview(st)
            treasury_label = getattr(self, "_treasury_balance_label", None)
            if allowed and treasury_label is not None and treasury_label.winfo_exists():
                treasury_label.configure(text=f"Local treasury / Локальна скарбниця: {self.node.chain.balance(swarm_mesh.OWNER_TREASURY_ADDRESS):.8f} CHPOK")
            if hasattr(self, "bal_lbl"):
                self.bal_lbl.configure(text=self._render_balance_text(self.node.chain.balance(self.node.chain.address)))
            if hasattr(self, "rate_badge"):
                self.rate_badge.configure(text=f"{_t('Network Rate:')} {p_net['reward_per_1k_tokens']:.2f} CHPOK / 1k tok  (GPU: {p_net['worker_share_pct']:.1f}%)")
            if hasattr(self, "exp_tree"):
                q = self.exp_search_v.get().strip().lower() if hasattr(self, "exp_search_v") else ""
                scope = self.exp_scope_v.get() if hasattr(self, "exp_scope_v") else "mine"
                my_addrs = {self.node.chain.address}
                blocks = self.node.chain.blocks
                page_lim = int(getattr(self, "_exp_page_limit", 250))
                cache_sig = (len(blocks), blocks[-1].block_hash if blocks else "", q, scope, page_lim, self.node.chain.address)
                if force or getattr(self, "_last_exp_sig", None) != cache_sig:
                    self._last_exp_sig = cache_sig
                    if hasattr(self, "_exp_height_label"):
                        self._exp_height_label.configure(text=f"{len(blocks)} blocks / блоків")
                    if hasattr(self, "_exp_supply_label"):
                        self._exp_supply_label.configure(text=f"{self.node.chain.total_minted_supply():,.2f} / 21M CHPOK")
                    _old_kids = self.exp_tree.get_children()
                    if _old_kids:
                        self.exp_tree.delete(*_old_kids)
                    in_sum, out_sum, shown_cnt = 0.0, 0.0, 0
                    # ???? ? ????????? ????? - ??????? ?? ?????? ????????; ?????? ?????? ?????? ????? ???????? page_lim ??????
                    scan_iter = reversed(blocks) if q else reversed(blocks[-page_lim:])
                    for b in scan_iter:
                        if shown_cnt >= page_lim:
                            break
                        is_mine = (b.sender in my_addrs) or (b.recipient in my_addrs)
                        if scope == "mine" and not is_mine:
                            continue
                        sig_s = str(getattr(b, "signature", "") or "")
                        sig_tag = "Ed25519" if sig_s.startswith("ed25519:") else ("OwnerKey" if sig_s.startswith("owner_") else "Genesis")
                        if b.sender == "COINBASE_POI":
                            op_lbl = f"⛏ {_t('GPU Reward')} [{sig_tag}]"
                            rsn = f"{b.tokens_computed} tok ({b.gpu_fingerprint[:8]}) -> {b.recipient[:12]}.."
                            amt_s = f"+{b.amount_chpok:.4f}"
                            if b.recipient in my_addrs:
                                in_sum += float(b.amount_chpok)
                        elif b.recipient == "CHPOK_GOVERNANCE":
                            op_lbl = f"\u265a Governance [{sig_tag}]"
                            rsn = str(b.gpu_fingerprint or "GOV").replace("GOV:", "")
                            amt_s = "0.0000"
                        elif b.sender == "OWNER_MINT":
                            op_lbl = f"👑 {_t('Owner Mint')} [{sig_tag}]"
                            rsn = f"-> {b.recipient[:18]}..."
                            amt_s = f"+{b.amount_chpok:.4f}"
                            if b.recipient in my_addrs:
                                in_sum += float(b.amount_chpok)
                        elif b.sender == "GENESIS":
                            op_lbl = f"🌐 {_t('Genesis Reserve')}"
                            rsn = _t("Initial network reserve")
                            amt_s = f"+{b.amount_chpok:.4f}"
                            if b.recipient in my_addrs:
                                in_sum += float(b.amount_chpok)
                        elif b.sender in my_addrs:
                            op_lbl = f"⬆ {_t('Sent')} [{sig_tag}]"
                            rsn = f"-> {b.recipient[:18]}.."
                            amt_s = f"-{b.amount_chpok:.4f}"
                            out_sum += float(b.amount_chpok)
                        elif b.recipient in my_addrs:
                            op_lbl = f"⬇ {_t('Received')} [{sig_tag}]"
                            rsn = f"від {b.sender[:18]}.."
                            amt_s = f"+{b.amount_chpok:.4f}"
                            in_sum += float(b.amount_chpok)
                        else:
                            op_lbl = f"⇄ {_t('P2P Transfer')} [{sig_tag}]"
                            rsn = f"{b.sender[:10]}.. -> {b.recipient[:10]}.."
                            amt_s = f"{b.amount_chpok:.4f}"
                        import datetime as _dt_exp
                        try:
                            dt_str = _dt_exp.datetime.fromtimestamp(float(b.timestamp)).strftime("%d.%m.%Y %H:%M:%S")
                        except Exception:
                            dt_str = "-"
                        s_short = b.sender if len(str(b.sender)) <= 20 else f"{b.sender[:10]}..{b.sender[-6:]}"
                        r_short = b.recipient if len(str(b.recipient)) <= 20 else f"{b.recipient[:10]}..{b.recipient[-6:]}"
                        if q and q not in f"{b.index} {dt_str} {op_lbl} {b.sender} {b.recipient} {rsn} {amt_s} {b.block_hash}".lower():
                            continue
                        shown_cnt += 1
                        _row_tag = "tx_out" if (str(amt_s).startswith("-") and float(b.amount_chpok) > 0) else ("tx_in" if str(amt_s).startswith("+") else "tx_sys")
                        self.exp_tree.insert("", "end", values=(b.index, dt_str, op_lbl, s_short, r_short, amt_s, b.block_hash), tags=(str(b.sender), str(b.recipient), str(rsn), _row_tag))
                    if hasattr(self, "_apply_exp_sort"):
                        try:
                            self._apply_exp_sort(keep_dir=True)
                            crypto_ui.stripe_rows(self.exp_tree)
                            kids = self.exp_tree.get_children("")
                            if kids and not self.exp_tree.selection():
                                self.exp_tree.selection_set(kids)
                                self.exp_tree.event_generate("<<TreeviewSelect>>")
                        except Exception:
                            pass
                    if hasattr(self, "exp_summary_lbl"):
                        self.exp_summary_lbl.configure(
                            text=f"Показано: {shown_cnt}  |  Вхід/Майнінг: +{in_sum:.4f} $CHPOK  |  Вихід: -{out_sum:.4f} $CHPOK"
                        )
            if hasattr(self, "chat_feed_txt"):
                fee_now, mult_now, burst_now = self.node.chain.get_chat_fee_quote()
                if hasattr(self, "chat_fee_banner"):
                    if mult_now > 1:
                        self.chat_fee_banner.configure(
                            text=f"⚠ АНТИСПАМ (тариф збільшено x{mult_now}): {fee_now:.8f} $CHPOK (штрафи йдуть власнику · скидання через 60с)",
                            bg=theme.BG_ELEVATED, fg=theme.WARN,
                        )
                    else:
                        self.chat_fee_banner.configure(
                            text=f"✓ Тариф повідомлення: {fee_now:.8f} $CHPOK (x1 базовий · при спамі >3/хв тариф зростає x2, x4, x8...)",
                            bg=theme.DIFF_ADD_BG, fg=theme.SUCCESS,
                        )
                chat_blks = [b for b in self.node.chain.blocks if b.recipient == "CHPOK_GLOBAL_CHAT"]
                c_sig = (len(chat_blks), chat_blks[-1].block_hash if chat_blks else "")
                if force or getattr(self, "_last_chat_sig", None) != c_sig:
                    self._last_chat_sig = c_sig
                    self.chat_feed_txt.configure(state="normal")
                    self.chat_feed_txt.delete("1.0", "end")
                    if not chat_blks:
                        self.chat_feed_txt.insert("end", "\U0001f4ac \u0413\u043b\u043e\u0431\u0430\u043b\u044c\u043d\u0438\u0439 on-chain \u0447\u0430\u0442 BlackChpok Chain ($CHPOK) \u0433\u043e\u0442\u043e\u0432\u0438\u0439!\n\u041d\u0430\u043f\u0438\u0448\u0456\u0442\u044c \u043f\u0435\u0440\u0448\u0435 \u043f\u043e\u0432\u0456\u0434\u043e\u043c\u043b\u0435\u043d\u043d\u044f \u2014 \u0432\u043e\u043d\u043e \u043f\u0456\u0434\u043f\u0438\u0448\u0435\u0442\u044c\u0441\u044f Ed25519 \u0456 \u0440\u043e\u0437\u0456\u0439\u0434\u0435\u0442\u044c\u0441\u044f \u043f\u043e P2P-\u043c\u0435\u0440\u0435\u0436\u0456.\n")
                    else:
                        import datetime as _dt
                        for b in chat_blks[-150:]:
                            ts_s = _dt.datetime.fromtimestamp(float(b.timestamp)).strftime("%H:%M:%S")
                            role_s = "\U0001f451 OWNER" if b.sender == swarm_mesh.OWNER_TREASURY_ADDRESS else f"{b.sender[:10]}..{b.sender[-6:]}"
                            msg_body = str(b.gpu_fingerprint or "")
                            if msg_body.startswith("CHAT:"):
                                msg_body = msg_body[5:]
                            self.chat_feed_txt.insert("end", f"[{ts_s}] {role_s}  ({b.fee_treasury:.7f} $CHPOK):\n  {msg_body}\n\n")
                    self.chat_feed_txt.see("end")
                    self.chat_feed_txt.configure(state="disabled")
        except Exception:
            pass

    def _run_live_header_save_sync(self, action_fn=None) -> None:
        """Run UI callbacks on Tk; synchronize storage asynchronously."""
        if not self._alive or getattr(self, "_gd_anim_active", False):
            return
        self._gd_anim_active = True
        try:
            if callable(action_fn):
                action_fn()
        except Exception:
            self.gd_badge.configure(text="Save failed / Помилка збереження", fg=theme.ERROR)
            self._gd_anim_active = False
            return
        self.gd_badge.configure(text="Google Drive · Checking…", fg=theme.ACCENT)

        def done(ok, result):
            self._gd_anim_active = False
            if not self._alive:
                return
            synced = (ok and isinstance(result, dict) and result.get("connected") is True
                      and result.get("wallet") == "SYNCED")
            self._vault_owner_status = result.get("owner", "UNVERIFIED") if synced else "UNVERIFIED"
            self.gd_badge.configure(text="Google Drive · Synced" if synced else "Google Drive · Not verified",
                                    fg=theme.SUCCESS if synced else theme.WARN)
            self._sync_owner_access()

        def start():
            if self._alive and not _start_vault_job(self, self.node.chain.sync_wallet_storage, done):
                self.after(200, start)

        start()

    def _poll_gdrive_live(self) -> None:
        if not self._alive:
            return
        if getattr(self, "_gd_anim_active", False):
            self.after(1000, self._poll_gdrive_live)
            return
        if not _start_vault_job(self, self.node.chain.sync_wallet_storage, self._finish_vault_poll):
            self.after(1000, self._poll_gdrive_live)

    def _finish_vault_poll(self, ok, result):
        if not self._alive:
            return
        synced = (ok and isinstance(result, dict) and result.get("connected") is True
                  and result.get("wallet") == "SYNCED" and self.node.chain.address == self._login_identity)
        self._vault_owner_status = result.get("owner", "UNVERIFIED") if synced else "UNVERIFIED"
        self.gd_badge.configure(text="Google Drive · Synced" if synced else "Google Drive · Not verified",
                                fg=theme.SUCCESS if synced else theme.WARN)
        if not synced:
            self._encrypted_owner_session = None
            self._wallet_authorized = False
            self._on_close()
            return
        self._refresh_live_views()
        if self._alive:
            self.after(3000, self._poll_gdrive_live)

    def _render_balance_text(self, val: float) -> str:
        self._last_bal_val = float(val)
        if getattr(self, "_bal_exact_mode", False):
            return f"{self._last_bal_val:,.8f}".replace(",", " ") + " CHPOK"
        return f"{format_chpok_amount(self._last_bal_val)} CHPOK"

    def _toggle_balance_precision(self, _ev=None) -> None:
        self._bal_exact_mode = not getattr(self, "_bal_exact_mode", False)
        try:
            self.bal_lbl.configure(text=self._render_balance_text(getattr(self, "_last_bal_val", 0.0)))
        except Exception:
            pass

    @staticmethod
    def _overview_metrics(st: dict) -> dict:
        """Only public status fields; never display keys, PINs or TOTP secrets."""
        return {
            "blocks": str(st.get("chain_height", "—")),
            "valid": "Перевірено" if st.get("chain_valid") is True else (
                "Не пройдено" if st.get("chain_valid") is False else "Невідомо"),
            "supply": format_chpok_amount(st["total_supply"]) if "total_supply" in st else "—",
            "worker": "Активний" if st.get("running") else (
                "Призупинено" if st.get("paused_for_user") else "Неактивний"),
            "gpu": str(st.get("gpu") or "Не визначено"),
            "role": "Власник" if st.get("is_owner") else "Учасник",
        }

    def _build_network_overview(self, host, st, links) -> None:
        tk.Label(host, text="BlackChpok Chain", bg=theme.BG, fg=theme.FG_BRIGHT,
                 font=theme.font(16, "bold")).pack(anchor="w", padx=18, pady=(18, 2))
        tk.Label(host, text="Локальний стан мережі · показники з поточного вузла",
                 bg=theme.BG, fg=theme.FG_DIM, font=theme.font(10)).pack(anchor="w", padx=18)
        cards = tk.Frame(host, bg=theme.BG)
        cards.pack(fill="x", padx=14, pady=16)
        self._network_values = {}
        for i, (key, title) in enumerate((
            ("blocks", "Блоків"), ("valid", "Валідність ланцюга"),
            ("supply", "Пропозиція CHPOK"), ("worker", "GPU-вузол"),
            ("gpu", "Відеокарта"), ("role", "Роль облікового запису"),
        )):
            col = i % 3
            cards.columnconfigure(col, weight=1, uniform="network")
            tile = tk.Frame(cards, bg=theme.BG_ELEVATED, highlightthickness=1,
                            highlightbackground=theme.BORDER)
            tile.grid(row=i // 3, column=col, sticky="nsew", padx=4, pady=4)
            tk.Label(tile, text=title, bg=theme.BG_ELEVATED, fg=theme.FG_DIM,
                     font=theme.font(9)).pack(anchor="w", padx=12, pady=(10, 2))
            value = tk.Label(tile, bg=theme.BG_ELEVATED, fg=theme.FG_BRIGHT,
                             font=theme.font(12, "bold"), wraplength=220, justify="left")
            value.pack(anchor="w", padx=12, pady=(0, 12))
            self._network_values[key] = value
        nav = tk.Frame(host, bg=theme.BG)
        nav.pack(fill="x", padx=18, pady=(0, 10))
        for label, tab in links:
            ttk.Button(nav, text=label, command=lambda page=tab: self.nb.select(page)).pack(
                side="left", padx=(0, 8))
        self._update_network_overview(st)

    def _update_network_overview(self, st: dict) -> None:
        values = getattr(self, "_network_values", {})
        if not values:
            return
        for key, value in self._overview_metrics(st).items():
            values[key].configure(text=value)

    def _build(self) -> None:
        self._owner_page = None
        st = dict(self.node.status_dict(), is_owner=self._owner_access_allowed())
        chain_dir = self.node.chain.wallet_path.parent
        p_net = st["params"]

        left_h, hero = crypto_ui.window_header(
            self, _t("BlackChpok Account"), "BlackChpok Chain / Wallet & Ledger", "wallet")
        role = crypto_ui.status_pill(hero, "OWNER" if st["is_owner"] else "MEMBER",
                                    kind="success" if st["is_owner"] else "neutral")
        self._role_badge = role
        role.pack(side="top", anchor="e", pady=(0, 4))
        self._owner_open_button = tk.Button(hero, text="OWNER · Керування", command=self._open_owner_window,
                                            bg=theme.BTN_BG, fg=theme.BTN_FG, relief="flat")
        tk.Button(hero, text="Чат мережі / Network chat", command=self.open_chat_tab,
                  bg=theme.BG_INPUT, fg=theme.FG, relief="flat").pack(anchor="e", pady=(4, 0))
        tk.Button(hero, text="AI Chat", command=lambda: (self.master.show_chat(True), self.master.lift()),
                  bg=theme.BG_INPUT, fg=theme.FG, relief="flat").pack(anchor="e", pady=(4, 0))
        self.gd_badge = tk.Label(left_h, text="● Checking Google Drive...", bg=theme.BG_ALT,
                                 fg=theme.FG_DIM, font=theme.font(9))
        self.gd_badge.pack(anchor="w", pady=(4, 0))
        self._owner_diagnostic = tk.Label(left_h, text="", bg=theme.BG_ALT,
                                         fg=theme.FG_DIM, font=theme.font(8))
        if st["is_owner"]:
            self._owner_diagnostic.pack(anchor="w", pady=(2, 0))
        rate_str = f"{_t('Network Rate:')} {p_net['reward_per_1k_tokens']:.2f} CHPOK / 1k tok  (GPU: {p_net['worker_share_pct']:.1f}%)"
        self.rate_badge = tk.Label(left_h, text=rate_str, bg=theme.BG_ALT,
                                   fg=theme.ACCENT, font=theme.font(9))
        self.rate_badge.pack(anchor="w", pady=(2, 0))

        self._bal_exact_mode = False
        self._last_bal_val = float(self.node.chain.balance(self.node.chain.address))
        self.bal_lbl = tk.Label(hero, text=f"{format_chpok_amount(self._last_bal_val)} CHPOK", bg=theme.ACCENT_SOFT, fg=theme.ACCENT, font=theme.font(12, "bold"), padx=14, pady=6, cursor="hand2")
        self.bal_lbl.pack(anchor="e", pady=(0, 2))
        self.bal_lbl.bind("<Button-1>", self._toggle_balance_precision)
        tk.Label(hero, text="Local ledger · not finalized / Локальний реєстр · без фінальності",
                 bg=theme.BG_ALT, fg=theme.WARN, font=theme.font(8)).pack(anchor="e")

        nb = ttk.Notebook(self)
        self.nb = nb
        nb.pack(fill="both", expand=True, padx=16, pady=(2, 12))
        overview_page = crypto_ui.ScrollablePage(nb)
        overview = overview_page.inner
        nb.add(overview_page, text="   Огляд мережі   ")
        for _idx in range(1, 6):
            self.bind(f"<Control-Key-{_idx}>", lambda _e, i=_idx - 1: nb.select(i) if i < nb.index("end") else None)
        wallet_page = crypto_ui.ScrollablePage(nb)
        t_wal = wallet_page.inner
        t_exp = tk.Frame(nb, bg=theme.BG)
        gpu_page = crypto_ui.ScrollablePage(nb)
        t_gpu = gpu_page.inner
        nb.add(wallet_page, text="   " + _t("Wallet & Key") + "   ")
        nb.add(t_exp, text="   " + _t("Explorer") + "   ")
        nb.add(gpu_page, text="   " + _t("GPU Swarm Network") + "   ")

        self._explorer_tab = t_exp
        self._build_network_overview(overview, st, (
            ("Гаманець і ключі", wallet_page),
            ("Оглядач блоків", t_exp),
            ("GPU-мережа", gpu_page),
        ))

        #  Tab 1: Wallet & Real P2P Transfers (Modern 2-Column Web3 Layout)
        t_wal.configure(bg=theme.BG)
        tk.Label(t_wal,text="AI settlement / AI-розрахунки: not activated / не активовані",
                 bg=theme.BG,fg=theme.WARN,font=theme.font(9,"bold"),anchor="w").pack(fill="x",padx=14,pady=(8,0))
        tk.Label(t_wal,text="Available / Доступно: —   Reserved / Резерв: —   Pending / Очікує: —\n"
                 "AI spent / Витрачено: —   AI earned / Зароблено: —   Refunded / Повернено: —",
                 bg=theme.BG,fg=theme.FG_DIM,font=theme.font(8),justify="left",anchor="w",
                 wraplength=540).pack(fill="x",padx=14,pady=(2,4))
        w_cols = tk.Frame(t_wal, bg=theme.BG)
        w_cols.pack(fill="both", expand=True, padx=14, pady=12)
        w_cols.columnconfigure(0, weight=1, uniform="wcol")
        w_cols.columnconfigure(1, weight=1, uniform="wcol")

        # ???? ??????: ??? Ed25519 ????????
        c_addr = tk.Frame(w_cols, bg=theme.BG_CARD, highlightbackground=theme.BORDER, highlightthickness=1)
        c_addr.grid(row=0, column=0, sticky="nsew", padx=5)
        tk.Frame(c_addr, bg=theme.ACCENT, height=3).pack(fill="x")
        tk.Label(c_addr, text="\u26bf \u041c\u0456\u0439 Ed25519 \u0433\u0430\u043c\u0430\u043d\u0435\u0446\u044c BlackChpok Chain", bg=theme.BG_CARD, fg=theme.FG_BRIGHT, font=("Segoe UI", 10, "bold")).pack(anchor="w", padx=14, pady=(12, 4))
        tk.Label(c_addr, text="\u041f\u0443\u0431\u043b\u0456\u0447\u043d\u0430 \u0430\u0434\u0440\u0435\u0441\u0430 \u0434\u043b\u044f \u043e\u0442\u0440\u0438\u043c\u0430\u043d\u043d\u044f $CHPOK \u0442\u0430 P2P-\u0432\u0438\u043d\u0430\u0433\u043e\u0440\u043e\u0434:", bg=theme.BG_CARD, fg=theme.FG_DIM, font=("Segoe UI", 8)).pack(anchor="w", padx=14, pady=(0, 8))

        addr_box = tk.Frame(c_addr, bg=theme.BG_ALT, highlightbackground=theme.BG_INPUT, highlightthickness=1)
        addr_box.pack(fill="x", padx=14, pady=(0, 10))
        tk.Entry(addr_box, textvariable=tk.StringVar(value=st["wallet"]), state="readonly", readonlybackground=theme.BG_ALT, fg=theme.ACCENT, bd=0, font=("Consolas", 9, "bold")).pack(fill="x", padx=10, pady=8)

        btn_w_row = tk.Frame(c_addr, bg=theme.BG_CARD)
        btn_w_row.pack(fill="x", padx=14, pady=(0, 12))
        tk.Button(
            btn_w_row, text="\u2398 \u041a\u043e\u043f\u0456\u044e\u0432\u0430\u0442\u0438 \u0430\u0434\u0440\u0435\u0441\u0443",
            command=lambda: (self.clipboard_clear(), self.clipboard_append(st["wallet"]), messagebox.showinfo("BlackChpok Chain", "\u0410\u0434\u0440\u0435\u0441\u0443 \u0433\u0430\u043c\u0430\u043d\u0446\u044f \u0441\u043a\u043e\u043f\u0456\u0439\u043e\u0432\u0430\u043d\u043e.", parent=self)),
            bg=theme.BG_INPUT, fg=theme.ACCENT, activebackground=theme.BORDER_SOFT, font=("Segoe UI", 9, "bold"), relief="flat", padx=12, pady=7, cursor="hand2",
        ).pack(side="left", fill="x", expand=True, padx=(0, 5))
        # Never expose the shared owner/member key directory as a member action.

        tk.Frame(c_addr, bg=theme.BORDER, height=1).pack(fill="x", padx=14, pady=4)
        sec_badge = tk.Frame(c_addr, bg=theme.BG_ALT, highlightbackground=theme.BG_INPUT, highlightthickness=1)
        sec_badge.pack(fill="both", expand=True, padx=14, pady=(6, 12))
        tk.Label(sec_badge, text="\U0001f6e1 Google Authenticator (On-Chain 2FA \u0437\u0430\u0445\u0438\u0441\u0442 \u0432\u0438\u0432\u043e\u0434\u0443)", bg=theme.BG_ALT, fg=theme.ACCENT, font=("Segoe UI", 9, "bold")).pack(anchor="w", padx=10, pady=(8, 4))

        qr_holder = tk.Frame(sec_badge, bg=theme.BG_ALT)
        qr_holder.pack(fill="both", expand=True, padx=10, pady=(0, 8))

        def _render_2fa_box():
            for w_ch in qr_holder.winfo_children():
                w_ch.destroy()
            if self.node.chain.is_2fa_confirmed() or self.node.chain.get_onchain_2fa_commitment():
                tk.Label(qr_holder, text="\u2705 On-Chain 2FA ACTIVE (\u0421\u0435\u043a\u0440\u0435\u0442 \u0441\u0442\u0435\u0440\u0442\u043e \u0437 \u0434\u0438\u0441\u043a\u0430 \u00b7 AES-256-GCM)", bg=theme.DIFF_ADD_BG, fg=theme.SUCCESS, font=("Segoe UI", 8, "bold"), justify="left", wraplength=330, padx=8, pady=5).pack(fill="x", pady=(0, 6))
                tk.Label(qr_holder, text=_t("Transfers always require a fresh authenticator code. / Перекази завжди потребують коду Authenticator."),
                         bg=theme.BG_ALT, fg=theme.FG, wraplength=330, justify="left").pack(anchor="w", pady=3)
                unlocked_v = tk.BooleanVar(value=self._cabinet_lock_disabled)

                def _set_device_lock():
                    old = self._cabinet_lock_disabled
                    requested = unlocked_v.get() is True
                    if requested and not old:
                        if not messagebox.askyesno("Wallet", "Open cabinet without a login code on this device? Transfers still require 2FA. / Відкривати кабінет на цьому ПК без коду входу? Перекази все одно захищені 2FA.", parent=self):
                            unlocked_v.set(old)
                            return
                        code = ask_2fa_numpad_dialog(self, self.node.chain, "Wallet", "Confirm local access preference / Підтвердьте налаштування доступу")
                        try:
                            if self.node.chain.verify_authenticator_login(code) is not True:
                                raise PermissionError("Authentication required")
                        except Exception:
                            unlocked_v.set(old)
                            return
                    if not self._alive or self.node.chain.address != self._login_identity:
                        unlocked_v.set(old)
                        return
                    self._cabinet_lock_disabled = requested
                    if not self._save_window_geometry():
                        self._cabinet_lock_disabled = old
                        unlocked_v.set(old)
                        messagebox.showwarning("Wallet", "Local setting not saved / Налаштування не збережено", parent=self)
                    self.master._chpok_2fa_verified_until = 0.0

                tk.Checkbutton(qr_holder, text="Open cabinet without login code on this PC / Без коду входу на цьому ПК",
                               variable=unlocked_v, command=_set_device_lock, bg=theme.BG_ALT,
                               fg=theme.FG, wraplength=330, justify="left").pack(anchor="w", pady=4)
                cur_cfg = self.node.chain.get_2fa_settings()
                lock_v = tk.IntVar(value=int(cur_cfg.get("auto_lock_minutes", 2)))
                chat2fa_v = tk.BooleanVar(value=bool(cur_cfg.get("chat_require_2fa", False)))

                r_tm = tk.Frame(qr_holder, bg=theme.BG_ALT)
                r_tm.pack(fill="x", pady=(0, 4))
                tk.Label(r_tm, text="\u23f1 \u0410\u0432\u0442\u043e\u0432\u0438\u0445\u0456\u0434:", bg=theme.BG_ALT, fg=theme.FG, font=("Segoe UI", 8, "bold")).pack(side="left", padx=(0, 4))
                for m_opt, m_lbl in ((1, "1 \u0445\u0432"), (2, "2 \u0445\u0432"), (3, "3 \u0445\u0432"), (0, "\u0412\u0438\u043c\u043a\u043d\u0435\u043d\u043e")):
                    tk.Radiobutton(r_tm, text=m_lbl, variable=lock_v, value=m_opt, bg=theme.BG_ALT, fg=theme.ACCENT, selectcolor=theme.BG_CARD, activebackground=theme.BG_ALT, activeforeground=theme.ACCENT, font=("Segoe UI", 8)).pack(side="left", padx=2)

                tk.Checkbutton(qr_holder, text="\U0001f4ac \u0412\u0438\u043c\u0430\u0433\u0430\u0442\u0438 2FA-\u043a\u043e\u0434 \u0434\u043b\u044f \u0432\u0456\u0434\u043f\u0440\u0430\u0432\u043a\u0438 \u043f\u043e\u0432\u0456\u0434\u043e\u043c\u043b\u0435\u043d\u044c \u0443 \u0447\u0430\u0442", variable=chat2fa_v, bg=theme.BG_ALT, fg=theme.FG, selectcolor=theme.BG_CARD, activebackground=theme.BG_ALT, activeforeground=theme.ACCENT, font=("Segoe UI", 8)).pack(anchor="w", pady=(0, 4))

                def _save_sec_prefs():
                    saved = self.node.chain.save_2fa_settings(auto_lock_minutes=lock_v.get(), chat_require_2fa=chat2fa_v.get())
                    # Saving preferences is not a new authentication event.
                    self.master._chpok_2fa_verified_until = 0.0
                    self._run_live_header_save_sync()

                tk.Button(qr_holder, text="\U0001f4be \u0417\u0431\u0435\u0440\u0435\u0433\u0442\u0438 \u043d\u0430\u043b\u0430\u0448\u0442\u0443\u0432\u0430\u043d\u043d\u044f 2FA", command=_save_sec_prefs, bg=theme.BG_INPUT, fg=theme.ACCENT, relief="flat", font=("Segoe UI", 8, "bold"), padx=10, pady=4, cursor="hand2").pack(anchor="w")
                return

            row_qr = tk.Frame(qr_holder, bg=theme.BG_ALT)
            row_qr.pack(fill="x")
            cv = tk.Canvas(row_qr, width=180, height=180, bg="#ffffff", highlightthickness=0)
            cv.pack(side="left", padx=(0, 10))
            try:
                import qrcode as _qr
                q_obj = _qr.QRCode(border=4, box_size=3)
                q_obj.add_data(self.node.chain.totp_uri())
                q_obj.make(fit=True)
                mat = q_obj.get_matrix()
                cell, pixels = _qr_layout(len(mat))
                cv.configure(width=pixels, height=pixels)
                off = 0
                for r_i, row_m in enumerate(mat):
                    for c_i, val_m in enumerate(row_m):
                        if val_m:
                            cv.create_rectangle(off + c_i * cell, off + r_i * cell, off + (c_i + 1) * cell, off + (r_i + 1) * cell, fill="#000000", outline="")
            except Exception:
                cv.destroy()
                tk.Label(row_qr, text="QR unavailable / QR недоступний",
                         bg=theme.BG_ALT, fg=theme.WARN).pack(anchor="w")
                return

            r_ctrl = tk.Frame(row_qr, bg=theme.BG_ALT)
            r_ctrl.pack(side="left", fill="both", expand=True)
            tk.Label(r_ctrl, text="1. PIN \u0441\u0435\u0439\u0444\u0443 + \u043f\u0456\u0434\u0442\u0432\u0435\u0440\u0434\u0436\u0435\u043d\u043d\u044f (4-8 \u0446\u0438\u0444\u0440):", bg=theme.BG_ALT, fg=theme.WARN, font=("Segoe UI", 8, "bold")).pack(anchor="w")
            pin_row = tk.Frame(r_ctrl, bg=theme.BG_ALT)
            pin_row.pack(fill="x", pady=(2, 4))
            pin_bind_v = tk.StringVar()
            pin_confirm_v = tk.StringVar()
            e_p1 = tk.Entry(pin_row, textvariable=pin_bind_v, show="\u2022", width=9, bg=theme.BG_CARD, fg=theme.WARN, insertbackground=theme.WARN, font=("Consolas", 9, "bold"), relief="flat", highlightbackground=theme.BORDER_SOFT, highlightthickness=1, justify="center")
            e_p1.pack(side="left", padx=(0, 5), ipady=2)
            e_p2 = tk.Entry(pin_row, textvariable=pin_confirm_v, show="\u2022", width=9, bg=theme.BG_CARD, fg=theme.WARN, insertbackground=theme.WARN, font=("Consolas", 9, "bold"), relief="flat", highlightbackground=theme.BORDER_SOFT, highlightthickness=1, justify="center")
            e_p2.pack(side="left", padx=(0, 6), ipady=2)
            pin_match_lbl = tk.Label(pin_row, text="", bg=theme.BG_ALT, fg=theme.FG_DIM, font=("Segoe UI", 8, "bold"))
            pin_match_lbl.pack(side="left")

            def _check_pin_match(*_args):
                p1 = pin_bind_v.get().strip()
                p2 = pin_confirm_v.get().strip()
                if not p1 and not p2:
                    pin_match_lbl.configure(text="", fg=theme.FG_DIM)
                    e_p1.configure(highlightbackground=theme.BORDER_SOFT)
                    e_p2.configure(highlightbackground=theme.BORDER_SOFT)
                elif len(p1) < 4 or not p1.isdigit():
                    pin_match_lbl.configure(text="4-8 \u0446\u0438\u0444\u0440", fg=theme.WARN)
                    e_p1.configure(highlightbackground=theme.WARN)
                    e_p2.configure(highlightbackground=theme.BORDER_SOFT)
                elif p1 == p2:
                    pin_match_lbl.configure(text="OK \u00b7 PIN \u0437\u0431\u0456\u0433\u0430\u0454\u0442\u044c\u0441\u044f", fg=theme.SUCCESS)
                    e_p1.configure(highlightbackground=theme.SUCCESS)
                    e_p2.configure(highlightbackground=theme.SUCCESS)
                else:
                    pin_match_lbl.configure(text="\u2717 \u041d\u0435 \u0437\u0431\u0456\u0433\u0430\u0454\u0442\u044c\u0441\u044f", fg=theme.ERROR)
                    e_p1.configure(highlightbackground=theme.BORDER_SOFT)
                    e_p2.configure(highlightbackground=theme.ERROR)

            pin_bind_v.trace_add("write", _check_pin_match)
            pin_confirm_v.trace_add("write", _check_pin_match)

            tk.Label(r_ctrl, text="2. 6-\u0437\u043d\u0430\u0447\u043d\u0438\u0439 \u043a\u043e\u0434 Google Authenticator:", bg=theme.BG_ALT, fg=theme.FG, font=("Segoe UI", 8)).pack(anchor="w")
            code_row = tk.Frame(r_ctrl, bg=theme.BG_ALT)
            code_row.pack(fill="x", pady=(2, 0))
            c2fa_v = tk.StringVar()
            tk.Entry(code_row, textvariable=c2fa_v, width=9, bg=theme.BG_CARD, fg=theme.ACCENT, insertbackground=theme.ACCENT, font=("Consolas", 10, "bold"), relief="flat", highlightbackground=theme.BORDER_SOFT, highlightthickness=1, justify="center").pack(side="left", padx=(0, 6), ipady=3)

            def _bind_2fa():
                p_txt = pin_bind_v.get().strip()
                p_conf = pin_confirm_v.get().strip()
                if len(p_txt) < 4 or len(p_txt) > 8 or not p_txt.isdigit():
                    messagebox.showwarning("BlackChpok 2FA", "\u0417\u0430\u0434\u0430\u0439\u0442\u0435 PIN \u0441\u0435\u0439\u0444\u0443 (4-8 \u0446\u0438\u0444\u0440)!", parent=self)
                    return
                if p_txt != p_conf:
                    messagebox.showerror("BlackChpok 2FA", "\u274c PIN-\u043a\u043e\u0434\u0438 \u043d\u0435 \u0437\u0431\u0456\u0433\u0430\u044e\u0442\u044c\u0441\u044f! \u041f\u0435\u0440\u0435\u0432\u0456\u0440\u0442\u0435 \u043e\u0431\u0438\u0434\u0432\u0430 \u043f\u043e\u043b\u044f.", parent=self)
                    return
                if not self._alive or not self._wallet_authorized or self.node.chain.address != self._login_identity:
                    return
                if self.node.chain.confirm_2fa_binding(c2fa_v.get(), vault_pin=p_txt):
                    self.master._chpok_2fa_verified_until = 0.0
                    pin_bind_v.set("")
                    pin_confirm_v.set("")
                    c2fa_v.set("")
                    p2p = getattr(self.master, "swarm_p2p", None)
                    if p2p is not None and self.node.chain.blocks:
                        threading.Thread(target=p2p.broadcast_block, args=(self.node.chain.blocks[-1],), daemon=True).start()
                    _render_2fa_box()
                    self._run_live_header_save_sync()
                    messagebox.showinfo("BlackChpok On-Chain 2FA", "\u2705 2FA \u043f\u0440\u0438\u0432'\u044f\u0437\u0430\u043d\u043e, \u0430 \u0432\u0456\u0434\u043a\u0440\u0438\u0442\u0438\u0439 \u0441\u0435\u043a\u0440\u0435\u0442 \u0441\u0442\u0435\u0440\u0442\u043e \u0437 \u0434\u0438\u0441\u043a\u0430!", parent=self)
                else:
                    messagebox.showerror("BlackChpok On-Chain 2FA", "\u274c \u041d\u0435\u0432\u0456\u0440\u043d\u0438\u0439 6-\u0437\u043d\u0430\u0447\u043d\u0438\u0439 \u043a\u043e\u0434 Google Authenticator.", parent=self)

            tk.Button(code_row, text="\u2713 \u041f\u0440\u0438\u0432'\u044f\u0437\u0430\u0442\u0438", command=_bind_2fa, bg=theme.BTN_BG, fg=theme.BTN_FG, relief="flat", font=("Segoe UI", 8, "bold"), padx=8, pady=3, cursor="hand2").pack(side="left")

        _render_2fa_box()
        backup_card = tk.Frame(c_addr, bg=theme.BG_ALT, highlightbackground=theme.BG_INPUT,
                               highlightthickness=1)
        backup_card.pack(fill="x", padx=14, pady=(0, 12))
        tk.Label(backup_card, text="Зашифровані резервні копії",
                 bg=theme.BG_ALT, fg=theme.FG_BRIGHT, font=theme.font(10, "bold")).pack(anchor="w", padx=10, pady=(8, 3))
        encrypted_mode = getattr(self.node.chain, "_encrypted_wallet_mode", False) is True
        tk.Label(backup_card, text=("AES-256-GCM · Argon2id\nАктивний зашифрований режим; старі копії збережено."
                                   if encrypted_mode else
                                   "AES-256-GCM · Argon2id\nРезервний знімок; активні ключі ще не зашифровані."),
                 bg=theme.BG_ALT, fg=theme.FG_DIM, justify="left", wraplength=320,
                 font=theme.font(8)).pack(anchor="w", padx=10, pady=(0, 5))
        tk.Button(backup_card, text="Перевірити сумісність історії блокчейну",
                  command=self._show_ledger_activation_audit, bg=theme.BG_INPUT,
                  fg=theme.FG, relief="flat", font=theme.font(9),
                  padx=10, pady=6, cursor="hand2").pack(anchor="w", padx=10, pady=(0, 10))
        if not encrypted_mode:
            tk.Button(backup_card, text="Створити нову версію копій",
                      command=self._prepare_encrypted_backup, bg=theme.BTN_BG,
                      fg=theme.BTN_FG, relief="flat", font=theme.font(9, "bold"),
                      padx=10, pady=6, cursor="hand2").pack(anchor="w", padx=10, pady=(0, 10))
            tk.Button(backup_card, text="Зареєструвати цей пристрій",
                      command=self._enroll_encrypted_wallet_device, bg=theme.BG_INPUT,
                      fg=theme.FG, relief="flat", font=theme.font(9),
                      padx=10, pady=6, cursor="hand2").pack(anchor="w", padx=10, pady=(0, 10))
            cloud = swarm_mesh.find_desktop_gdrive_vault()
            if cloud is not None and not self.node.chain._owner_migration_evidence(cloud):
                tk.Button(backup_card, text="Активувати зашифрований гаманець",
                          command=self._activate_member_encrypted_startup, bg=theme.BG_INPUT,
                          fg=theme.FG, relief="flat", font=theme.font(9),
                          padx=10, pady=6, cursor="hand2").pack(anchor="w", padx=10, pady=(0, 10))
            elif cloud is not None and self._owner_access_allowed() and self.node.chain.is_owner():
                tk.Button(backup_card, text="Активувати зашифровані MEMBER та OWNER",
                          command=self._activate_owner_encrypted_startup, bg=theme.BG_INPUT,
                          fg=theme.FG, relief="flat", font=theme.font(9),
                          padx=10, pady=6, cursor="hand2").pack(anchor="w", padx=10, pady=(0, 10))
        else:
            tk.Button(backup_card, text="Відновити відсутні зашифровані копії",
                      command=self._repair_active_encrypted_wallet, bg=theme.BG_INPUT,
                      fg=theme.FG, relief="flat", font=theme.font(9),
                      padx=10, pady=6, cursor="hand2").pack(anchor="w", padx=10, pady=(0, 6))
            if getattr(self.node.chain, "_startup_selection_required", False) is True:
                if getattr(self.node.chain, "_configured_owner_pin", None) is not None:
                    tk.Button(backup_card, text="Відновити незалежну захищену копію",
                              command=self._repair_active_encrypted_owner, bg=theme.BG_INPUT,
                              fg=theme.FG, relief="flat", font=theme.font(9),
                              padx=10, pady=6, cursor="hand2").pack(anchor="w", padx=10, pady=(0, 6))
                tk.Button(backup_card, text="Закріпити контрольну точку блокчейну",
                          command=self._advance_encrypted_ledger_anchor, bg=theme.BG_INPUT,
                          fg=theme.FG, relief="flat", font=theme.font(9),
                          padx=10, pady=6, cursor="hand2").pack(anchor="w", padx=10, pady=(0, 6))
            tk.Button(backup_card, text="Змінити пароль та PIN гаманця",
                      command=self._change_encrypted_wallet_credentials,
                      bg=theme.BG_INPUT, fg=theme.FG, relief="flat",
                      font=theme.font(9), padx=10, pady=6, cursor="hand2").pack(
                          anchor="w", padx=10, pady=(0, 6))
            if self.node.chain.is_2fa_confirmed():
                tk.Button(backup_card, text="Змінити фразу захисту Authenticator",
                          command=lambda: self._change_encrypted_wallet_credentials(authenticator=True),
                          bg=theme.BG_INPUT, fg=theme.FG, relief="flat",
                          font=theme.font(9), padx=10, pady=6, cursor="hand2").pack(
                              anchor="w", padx=10, pady=(0, 6))

        # Do not expose privileged controls merely because backup files exist.
        if (getattr(self.node.chain, "_configured_owner_pin", None) is not None
                or self._owner_access_allowed()):
            tk.Button(backup_card, text="Відкрити зашифрований доступ",
                      command=self._unlock_encrypted_owner, bg=theme.BG_INPUT,
                      fg=theme.FG, relief="flat", font=theme.font(9),
                      padx=10, pady=6, cursor="hand2").pack(anchor="w", padx=10, pady=(0, 10))

        # ????? ??????: ??????? ??????? CHPOK
        c_tx = tk.Frame(w_cols, bg=theme.BG_CARD, highlightbackground=theme.BORDER, highlightthickness=1)
        c_tx.grid(row=0, column=1, sticky="nsew", padx=5)
        tk.Frame(c_tx, bg=theme.SUCCESS, height=3).pack(fill="x")
        tk.Label(c_tx, text="\u21c4 \u041d\u0430\u0434\u0456\u0441\u043b\u0430\u0442\u0438 \u0442\u043e\u043a\u0435\u043d\u0438 $CHPOK (P2P)", bg=theme.BG_CARD, fg=theme.FG_BRIGHT, font=("Segoe UI", 10, "bold")).pack(anchor="w", padx=14, pady=(12, 6))

        r_peers_sel = tk.Frame(c_tx, bg=theme.BG_CARD)
        r_peers_sel.pack(fill="x", padx=14, pady=(0, 6))
        tk.Label(r_peers_sel, text="\u0412\u0443\u0437\u043e\u043b \u043e\u043d\u043b\u0430\u0439\u043d:", bg=theme.BG_CARD, fg=theme.FG_DIM, font=("Segoe UI", 8)).pack(side="left")
        rcp_v, amt_v = tk.StringVar(), tk.StringVar(value="1.0")
        peer_combo = ttk.Combobox(r_peers_sel, state="readonly", width=28)
        peer_combo.pack(side="left", fill="x", expand=True, padx=6)

        def _refresh_online_peers():
            # Discovery metadata is advisory, not an authenticated payment
            # destination. Do not fetch arbitrary peer URLs on the Tk thread.
            p2p = getattr(self.master, "swarm_p2p", None)
            opts = set()
            if p2p is not None:
                for row in list(getattr(p2p, "peers", {}).values()):
                    if not isinstance(row, dict):
                        continue
                    address = row.get("wallet")
                    if (isinstance(address, str) and re.fullmatch(r"chpok1[0-9a-f]{38}", address)
                            and address != self.node.chain.address):
                        opts.add(address)
            peer_combo["values"] = sorted(opts) if opts else ["No advertised addresses / Немає адрес"]

        def _on_peer_pick(_ev=None):
            val = peer_combo.get()
            if re.fullmatch(r"chpok1[0-9a-f]{38}", val):
                rcp_v.set(val)

        peer_combo.bind("<<ComboboxSelected>>", _on_peer_pick)
        tk.Button(r_peers_sel, text="\u21bb", command=_refresh_online_peers, bg=theme.BG_INPUT, fg=theme.ACCENT, relief="flat", font=("Segoe UI", 9, "bold"), padx=8, pady=2, cursor="hand2").pack(side="left")
        _refresh_online_peers()

        r_rcp_in = tk.Frame(c_tx, bg=theme.BG_CARD)
        r_rcp_in.pack(fill="x", padx=14, pady=(2, 2))
        tk.Label(r_rcp_in, text="\u0410\u0434\u0440\u0435\u0441\u0430 \u043e\u0442\u0440\u0438\u043c\u0443\u0432\u0430\u0447\u0430 (chpok1...):", bg=theme.BG_CARD, fg=theme.FG, font=("Segoe UI", 8)).pack(side="left")
        tk.Button(r_rcp_in, text="\u0412\u0441\u0442\u0430\u0432\u0438\u0442\u0438", command=lambda: rcp_v.set(self.clipboard_get().strip()), bg=theme.BG_INPUT, fg=theme.FG, relief="flat", font=("Segoe UI", 8), padx=8, pady=1, cursor="hand2").pack(side="right")

        tk.Entry(c_tx, textvariable=rcp_v, bg=theme.BG_ALT, fg=theme.FG_BRIGHT, insertbackground=theme.ACCENT, font=("Consolas", 9, "bold"), relief="flat", highlightbackground=theme.BORDER_SOFT, highlightthickness=1).pack(fill="x", padx=14, pady=(2, 8), ipady=5)

        r_tx = tk.Frame(c_tx, bg=theme.BG_CARD)
        r_tx.pack(fill="x", padx=14, pady=(0, 8))
        tk.Label(r_tx, text="\u0421\u0443\u043c\u0430:", bg=theme.BG_CARD, fg=theme.FG, font=("Segoe UI", 9)).pack(side="left")
        tk.Entry(r_tx, textvariable=amt_v, width=11, bg=theme.BG_ALT, fg=theme.FG_BRIGHT, insertbackground=theme.ACCENT, font=("Consolas", 10, "bold"), relief="flat", highlightbackground=theme.BORDER_SOFT, highlightthickness=1).pack(side="left", padx=8, ipady=3)
        for _q in ("10", "50", "100", "500"):
            tk.Button(r_tx, text=_q, command=lambda v=_q: amt_v.set(v), bg=theme.BG_INPUT, fg=theme.FG, relief="flat", font=("Consolas", 8, "bold"), padx=7, pady=3, cursor="hand2").pack(side="left", padx=2)

        def _send():
            try:
                chain = self.node.chain
                if not self._wallet_authorized or chain.address != self._login_identity:
                    raise PermissionError("Wallet session is not verified")
                if not (chain.is_2fa_confirmed() or chain.get_onchain_2fa_commitment()):
                    messagebox.showwarning("BlackChpok Wallet", "Bind Google Authenticator in Security first. / Спочатку прив’яжіть Google Authenticator у налаштуваннях безпеки.", parent=self)
                    return
                recipient = rcp_v.get().strip()
                amount = float(amt_v.get())
                import math
                if (recipient != swarm_mesh.OWNER_TREASURY_ADDRESS
                        and not re.fullmatch(r"chpok1[0-9a-f]{38}", recipient)):
                    raise ValueError("Invalid recipient address / Некоректна адреса отримувача")
                if not math.isfinite(amount) or round(amount, 6) <= 0:
                    raise ValueError("Invalid amount / Некоректна сума")
                if not messagebox.askyesno("BlackChpok Chain",
                    f"Send {round(amount, 6):.6f} CHPOK to / Переказ на:\n{recipient}\n"
                    "Verify the address independently. Fees are additional. / Перевірте адресу незалежно. Комісії додатково.",
                    parent=self):
                    return
                t_code = ask_2fa_numpad_dialog(self, chain,
                    "BlackChpok On-Chain 2FA", "Підтвердьте переказ $CHPOK:")
                if not isinstance(t_code, str) or not re.fullmatch(r"[0-9]{6}", t_code):
                    return
                if not self._alive or not self._wallet_authorized or chain.address != self._login_identity:
                    return
                blk = chain.transfer(recipient=recipient, amount=amount, totp_code=t_code)
            except Exception as exc:
                messagebox.showerror("BlackChpok Chain", str(exc), parent=self)
                return
            # A local commit must not be presented as distributed finality.
            # Never block Tk on sequential peer timeouts or invite a second
            # payment when publication of the first is still unresolved.
            rcp_v.set("")
            amt_v.set("")
            self._show_local_transfer_receipt(blk, parent=self)

        tk.Button(c_tx, text="\u27a4 \u041d\u0430\u0434\u0456\u0441\u043b\u0430\u0442\u0438 $CHPOK", command=_send, bg=theme.BTN_BG, fg=theme.BTN_FG, activebackground=theme.BTN_HOVER, font=("Segoe UI", 9, "bold"), relief="flat", padx=14, pady=8, cursor="hand2").pack(fill="x", padx=14, pady=(6, 14))

        #  Tab Explorer: Real-Time Blockchain Explorer (Modern Web3 Cards + Table)
        t_exp.configure(bg=theme.BG)
        exp_kpi = tk.Frame(t_exp, bg=theme.BG)
        exp_kpi.pack(fill="x", padx=14, pady=(12, 8))
        for _ci in range(3):
            exp_kpi.columnconfigure(_ci, weight=1, uniform="ekpi")

        def _exp_card(col: int, title: str, val: str, accent: str) -> tk.Label:
            card, label = crypto_ui.metric_card(exp_kpi, title=title, value=val, accent=accent)
            card.grid(row=0, column=col, sticky="nsew", padx=5)
            return label


        self._exp_height_label = _exp_card(0, "LOCAL LEDGER HEIGHT", f"{len(self.node.chain.blocks)} \u0431\u043b\u043e\u043a\u0456\u0432", theme.ACCENT)
        self._exp_supply_label = _exp_card(1, "LOCAL MINTED SUPPLY", f"{self.node.chain.total_minted_supply():,.2f} / 21M $CHPOK", theme.SUCCESS)
        _exp_card(2, "LOCAL SIGNATURES / ЛОКАЛЬНІ ПІДПИСИ", "Ed25519 + SHA-256", theme.PURPLE)
        tk.Label(t_exp, text="Network finality not verified / Мережева фінальність не підтверджена",
                 bg=theme.BG, fg=theme.WARN).pack(anchor="w", padx=19, pady=(0, 6))

        c_exp = tk.Frame(t_exp, bg=theme.BG_CARD, highlightbackground=theme.BORDER, highlightthickness=1)
        c_exp.pack(fill="both", expand=True, padx=19, pady=(0, 12))

        r_srch = tk.Frame(c_exp, bg=theme.BG_CARD)
        r_srch.pack(fill="x", padx=12, pady=(10, 8))
        tk.Label(r_srch, text="\U0001f50d \u041f\u043e\u0448\u0443\u043a (\u0445\u0435\u0448 / \u0431\u043b\u043e\u043a / \u0442\u0438\u043f):", bg=theme.BG_CARD, fg=theme.FG, font=("Segoe UI", 9, "bold")).pack(side="left")
        self.exp_scope_v = tk.StringVar(value="mine")
        tk.Radiobutton(r_srch, text="👤 Мої транзакції", variable=self.exp_scope_v, value="mine", command=lambda: self._refresh_live_views(force=True), bg=theme.BG_CARD, fg=theme.ACCENT, selectcolor=theme.BG_ALT, activebackground=theme.BG_CARD, activeforeground=theme.ACCENT, font=("Segoe UI", 9, "bold")).pack(side="left", padx=(0, 8))
        tk.Radiobutton(r_srch, text="🌐 Всі блоки", variable=self.exp_scope_v, value="all", command=lambda: self._refresh_live_views(force=True), bg=theme.BG_CARD, fg=theme.FG_DIM, selectcolor=theme.BG_ALT, activebackground=theme.BG_CARD, activeforeground=theme.FG, font=("Segoe UI", 9)).pack(side="left", padx=(0, 12))
        self.exp_search_v = tk.StringVar()
        srch_ent = tk.Entry(r_srch, textvariable=self.exp_search_v, bg=theme.BG_ALT, fg=theme.FG_BRIGHT, insertbackground=theme.ACCENT, font=("Consolas", 9), relief="flat", highlightbackground=theme.BORDER_SOFT, highlightthickness=1)
        srch_ent.pack(side="left", fill="x", expand=True, padx=(8, 6), ipady=4)
        widgets.attach_edit_actions(srch_ent)
        tk.Button(r_srch, text="\u2715", command=lambda: (self.exp_search_v.set(""), self._refresh_live_views(force=True)), bg=theme.BG_INPUT, fg=theme.FG_DIM, relief="flat", padx=8, pady=2, cursor="hand2").pack(side="left")
        self.exp_autoscroll_v = tk.BooleanVar(value=True)
        tk.Checkbutton(r_srch, text="\u0410\u0432\u0442\u043e\u043f\u0440\u043e\u043a\u0440\u0443\u0442\u043a\u0430", variable=self.exp_autoscroll_v, bg=theme.BG_CARD, fg=theme.ACCENT, selectcolor=theme.BG_ALT, activebackground=theme.BG_CARD, activeforeground=theme.ACCENT, font=("Segoe UI", 8, "bold")).pack(side="left", padx=(8, 4))

        def _copy_exp_addr():
            sel = self.exp_tree.selection()
            if not sel:
                return
            vals = self.exp_tree.item(sel[0], "values")
            tags = self.exp_tree.item(sel[0], "tags")
            sender, recipient = crypto_ui.ledger_addresses(vals, tags)
            address = next((v for v in (sender, recipient) if v.startswith("chpok1")), "")
            if address:
                self.clipboard_clear()
                self.clipboard_append(address)
                if hasattr(self, "exp_summary_lbl"):
                    self.exp_summary_lbl.configure(text=f"\U0001f4cb \u0410\u0434\u0440\u0435\u0441\u0443 \u0441\u043a\u043e\u043f\u0456\u0439\u043e\u0432\u0430\u043d\u043e: {address}")

        tk.Button(r_srch, text="\U0001f4cb \u0410\u0434\u0440\u0435\u0441\u0443", command=_copy_exp_addr, bg=theme.BG_INPUT, fg=theme.ACCENT, relief="flat", font=("Segoe UI", 8, "bold"), padx=8, pady=3, cursor="hand2").pack(side="left", padx=(4, 0))
        self._exp_search_job = None
        def _debounced_exp_search(*_a):
            if getattr(self, "_exp_search_job", None) is not None:
                try:
                    self.after_cancel(self._exp_search_job)
                except Exception:
                    pass
            self._exp_search_job = self.after(180, lambda: self._refresh_live_views(force=True))
        self.exp_search_v.trace_add("write", _debounced_exp_search)

        split_exp = tk.Frame(c_exp, bg=theme.BG_CARD)
        split_exp.pack(fill="both", expand=True, padx=12, pady=(0, 6))
        split_exp.columnconfigure(0, weight=3)
        split_exp.columnconfigure(1, weight=2, minsize=340)
        split_exp.rowconfigure(0, weight=1)

        tree_wrap = tk.Frame(split_exp, bg=theme.BG_ALT, highlightbackground=theme.BG_INPUT, highlightthickness=1)
        tree_wrap.grid(row=0, column=0, sticky="nsew", padx=(0, 8))

        cols = ("idx", "time", "type", "sender", "recipient", "amount", "hash")
        self.exp_tree = ttk.Treeview(tree_wrap, columns=cols, show="headings", height=11)
        crypto_ui.configure_table(self.exp_tree)
        ysb = ttk.Scrollbar(tree_wrap, orient="vertical", command=self.exp_tree.yview)
        xsb = ttk.Scrollbar(tree_wrap, orient="horizontal", command=self.exp_tree.xview)
        self.exp_tree.configure(yscrollcommand=ysb.set, xscrollcommand=xsb.set)

        self.exp_tree.tag_configure("tx_in", foreground=theme.SUCCESS)
        self.exp_tree.tag_configure("tx_out", foreground=theme.ERROR)
        self.exp_tree.tag_configure("tx_sys", foreground=theme.ACCENT)

        _col_titles = {
            "idx": "#",
            "time": "\u0414\u0430\u0442\u0430 \u0456 \u0447\u0430\u0441",
            "type": "\u041e\u043f\u0435\u0440\u0430\u0446\u0456\u044f",
            "sender": "\u0412\u0456\u0434 \u043a\u043e\u0433\u043e",
            "recipient": "\u041a\u043e\u043c\u0443",
            "amount": "\u0421\u0443\u043c\u0430 $CHPOK",
            "hash": "SHA-256 \u0425\u0435\u0448",
        }
        self._exp_sort = {"col": "idx", "desc": True}

        def _apply_exp_sort(c_id: str | None = None, keep_dir: bool = False):
            if c_id is not None:
                if self._exp_sort["col"] == c_id and not keep_dir:
                    self._exp_sort["desc"] = not self._exp_sort["desc"]
                elif not keep_dir:
                    self._exp_sort["col"] = c_id
                    self._exp_sort["desc"] = True
            active_c = self._exp_sort["col"]
            desc = self._exp_sort["desc"]
            for cid_k, base_lbl in _col_titles.items():
                arrow = (" \u25bc" if desc else " \u25b2") if cid_k == active_c else ""
                self.exp_tree.heading(cid_k, text=base_lbl + arrow)
            items = [(self.exp_tree.set(k, active_c), k) for k in self.exp_tree.get_children("")]
            def _key_fn(pair):
                raw_s = str(pair[0]).strip()
                if active_c == "time":
                    try:
                        d_part, t_part = raw_s.split(" ")
                        dd, mm, yyyy = d_part.split(".")
                        return (0, f"{yyyy}-{mm}-{dd} {t_part}")
                    except Exception:
                        return (1, raw_s)
                v = raw_s.replace("+", "").replace("$CHPOK", "").replace(" ", "").strip()
                try:
                    return (0, float(v))
                except Exception:
                    return (1, raw_s.lower())
            items.sort(key=_key_fn, reverse=desc)
            for idx_pos, (_val, k) in enumerate(items):
                self.exp_tree.move(k, "", idx_pos)

        self._apply_exp_sort = _apply_exp_sort
        for _cid in cols:
            self.exp_tree.heading(_cid, text=_col_titles[_cid], command=lambda c=_cid: _apply_exp_sort(c, False))
        self.exp_tree.column("idx", width=44, minwidth=38, anchor="center", stretch=False)
        self.exp_tree.column("time", width=132, minwidth=120, anchor="center", stretch=False)
        self.exp_tree.column("type", width=155, minwidth=125, anchor="w", stretch=False)
        self.exp_tree.column("sender", width=165, minwidth=120, anchor="w", stretch=False)
        self.exp_tree.column("recipient", width=165, minwidth=120, anchor="w", stretch=False)
        self.exp_tree.column("amount", width=110, minwidth=90, anchor="e", stretch=False)
        self.exp_tree.column("hash", width=180, minwidth=110, anchor="w", stretch=True)

        ysb.pack(side="right", fill="y")
        xsb.pack(side="bottom", fill="x")
        self.exp_tree.pack(side="left", fill="both", expand=True)

        insp_card = tk.Frame(split_exp, bg=theme.BG_ALT, highlightbackground=theme.BG_INPUT, highlightthickness=1)
        insp_card.grid(row=0, column=1, sticky="nsew")
        tk.Frame(insp_card, bg=theme.ACCENT, height=3).pack(fill="x")

        insp_hdr = tk.Frame(insp_card, bg=theme.BG_ALT)
        insp_hdr.pack(fill="x", padx=12, pady=(10, 4))
        self.insp_title_lbl = tk.Label(insp_hdr, text="\U0001f50e \u041a\u0430\u0440\u0442\u043a\u0430 \u0431\u043b\u043e\u043a\u0443", bg=theme.BG_ALT, fg=theme.FG_BRIGHT, font=("Segoe UI", 10, "bold"))
        self.insp_title_lbl.pack(side="left")
        self.insp_badge_lbl = tk.Label(insp_hdr, text="Оберіть блок", bg=theme.BG_INPUT, fg=theme.FG_DIM, font=("Segoe UI", 7, "bold"), padx=6, pady=2)
        self.insp_badge_lbl.pack(side="right")

        self.insp_meta_lbl = tk.Label(insp_card, text="\u041e\u0431\u0435\u0440\u0456\u0442\u044c \u0440\u044f\u0434\u043e\u043a \u0443 \u0442\u0430\u0431\u043b\u0438\u0446\u0456 \u0437\u043b\u0456\u0432\u0430", bg=theme.BG_ALT, fg=theme.FG_DIM, font=("Segoe UI", 8), anchor="w", justify="left")
        self.insp_meta_lbl.pack(fill="x", padx=12, pady=(0, 6))

        def _make_copy_field(parent_f: tk.Frame, title_t: str, val_fg: str):
            box = tk.Frame(parent_f, bg=theme.BG_CARD, highlightbackground=theme.BORDER, highlightthickness=1)
            box.pack(fill="x", padx=12, pady=3)
            top_r = tk.Frame(box, bg=theme.BG_CARD)
            top_r.pack(fill="x", padx=8, pady=(4, 1))
            tk.Label(top_r, text=title_t, bg=theme.BG_CARD, fg=theme.FG_DIM, font=("Segoe UI", 8, "bold")).pack(side="left")
            var_s = tk.StringVar(value="-")
            btn_c = tk.Button(
                top_r, text="\u2398 \u041a\u043e\u043f\u0456\u044e\u0432\u0430\u0442\u0438",
                bg=theme.BG_INPUT, fg=theme.ACCENT, activebackground=theme.BORDER_SOFT, activeforeground=theme.BTN_FG,
                relief="flat", font=("Segoe UI", 7, "bold"), padx=7, pady=1, cursor="hand2"
            )
            def _do_cp():
                v_now = var_s.get().strip()
                if not v_now or v_now == "-":
                    return
                self.clipboard_clear()
                self.clipboard_append(v_now)
                btn_c.configure(text="\u2713 \u0421\u043a\u043e\u043f\u0456\u0439\u043e\u0432\u0430\u043d\u043e", fg=theme.SUCCESS)
                self.after(1400, lambda: btn_c.configure(text="\u2398 \u041a\u043e\u043f\u0456\u044e\u0432\u0430\u0442\u0438", fg=theme.ACCENT) if btn_c.winfo_exists() else None)
            btn_c.configure(command=_do_cp)
            btn_c.pack(side="right")
            ent = tk.Entry(box, textvariable=var_s, state="readonly", readonlybackground=theme.BG_CARD, fg=val_fg, bd=0, font=("Consolas", 8, "bold"))
            ent.pack(fill="x", padx=8, pady=(0, 5))
            return var_s

        self._insp_sender_v = _make_copy_field(insp_card, "\u0412\u0456\u0434 \u043a\u043e\u0433\u043e (Sender):", theme.WARN)
        self._insp_recip_v = _make_copy_field(insp_card, "\u041a\u043e\u043c\u0443 (Recipient):", theme.PURPLE)
        self._insp_hash_v = _make_copy_field(insp_card, "SHA-256 \u0425\u0435\u0448 \u0431\u043b\u043e\u043a\u0443:", theme.ACCENT)
        self._insp_reason_v = _make_copy_field(insp_card, "\u0414\u0435\u0442\u0430\u043b\u0456 / Payload:", theme.FG)

        def _on_select_tx(_ev=None):
            sel = self.exp_tree.selection()
            if not sel:
                return
            row_id = sel[0]
            vals = self.exp_tree.item(row_id, "values")
            tags = self.exp_tree.item(row_id, "tags")
            if not vals or len(vals) < 7:
                return
            self.insp_title_lbl.configure(text=f"\U0001f50e \u0411\u043b\u043e\u043a #{vals[0]}")
            self.insp_badge_lbl.configure(text="Дані блоку", bg=theme.BG_INPUT, fg=theme.FG_DIM)
            self.insp_meta_lbl.configure(text=f"{vals[1]}  \u00b7  {vals[2]}  \u00b7  {vals[5]} $CHPOK")
            sender, recipient = crypto_ui.ledger_addresses(vals, tags)
            self._insp_sender_v.set(sender or "-")
            self._insp_recip_v.set(recipient or "-")
            self._insp_hash_v.set(str(vals[6]))
            rsn_t = str(tags[2]) if isinstance(tags, (list, tuple)) and len(tags) >= 3 else "-"
            self._insp_reason_v.set(rsn_t or "-")

        self.exp_tree.bind("<<TreeviewSelect>>", _on_select_tx)

        self.exp_summary_lbl = tk.Label(c_exp, text="", bg=theme.BG_ALT, fg=theme.SUCCESS, font=("Consolas", 9, "bold"), anchor="w", padx=12, pady=4)
        self.exp_summary_lbl.pack(fill="x", padx=12, pady=(0, 4))
        exp_foot = tk.Frame(c_exp, bg=theme.BG_CARD)
        exp_foot.pack(fill="x", padx=12, pady=(2, 10))
        tk.Label(exp_foot, text="\u2139 \u041a\u043b\u0456\u043a\u043d\u0456\u0442\u044c \u043f\u043e \u0440\u044f\u0434\u043a\u0443 \u0434\u043b\u044f \u043f\u0435\u0440\u0435\u0433\u043b\u044f\u0434\u0443 \u043f\u043e\u0432\u043d\u0438\u0445 \u0430\u0434\u0440\u0435\u0441 \u0456 \u043a\u043e\u043f\u0456\u044e\u0432\u0430\u043d\u043d\u044f \u0441\u043f\u0440\u0430\u0432\u0430", bg=theme.BG_CARD, fg=theme.FG_FAINT, font=("Segoe UI", 8)).pack(side="left")
        def _load_more_exp():
            self._exp_page_limit = int(getattr(self, "_exp_page_limit", 250)) + 250
            self._refresh_live_views(force=True)
        tk.Button(exp_foot, text="\u21bb \u041e\u043d\u043e\u0432\u0438\u0442\u0438", command=lambda: self._refresh_live_views(force=True), bg=theme.BG_INPUT, fg=theme.FG, relief="flat", font=("Segoe UI", 8, "bold"), padx=10, pady=4, cursor="hand2").pack(side="right")
        tk.Button(exp_foot, text="+250 \u0449\u0435", command=_load_more_exp, bg=theme.BG_INPUT, fg=theme.ACCENT, relief="flat", font=("Segoe UI", 8, "bold"), padx=9, pady=4, cursor="hand2").pack(side="right", padx=(0, 6))

        #  Tab 2: GPU Swarm Network (Modern 3-Card Hardware & P2P Telemetry Dashboard)
        t_gpu.configure(bg=theme.BG)
        g_kpi = tk.Frame(t_gpu, bg=theme.BG)
        g_kpi.pack(fill="x", padx=14, pady=(12, 8))
        for _gi in range(3):
            g_kpi.columnconfigure(_gi, weight=1, uniform="gkpi")

        def _gpu_card(col: int, title: str, val: str, sub: str, accent: str) -> None:
            card, label = crypto_ui.metric_card(g_kpi, title=title, value=val, subtitle=sub, accent=accent)
            card.grid(row=0, column=col, sticky="nsew", padx=5)


        p2p = getattr(self.master, "swarm_p2p", None)
        peers_n = len(getattr(p2p, "peers", {})) if p2p is not None else 0
        vram_val = float(st.get("vram_gb") or 12.0)
        med_g = swarm_mesh.GLOBAL_TPS_TELEMETRY.median_tps(vram_val)
        lim_g = swarm_mesh.GLOBAL_TPS_TELEMETRY.dynamic_max_tps(vram_val)
        tps_g_txt = f"{med_g:.1f} tok/s" if med_g is not None else "\u041e\u0447\u0456\u043a\u0443\u0432\u0430\u043d\u043d\u044f \u0437\u0430\u043c\u0456\u0440\u0456\u0432"

        _gpu_card(0, "VERIFIED GPU NODE", f"{st['gpu']}", f"{st['vram_gb']} GB VRAM  {str(st['backend']).upper()}  {'ACTIVE' if st['eligible'] else st['reason']}", theme.SUCCESS)
        _gpu_card(1, "ADAPTIVE GPU TELEMETRY", tps_g_txt, f"\u0410\u043d\u0442\u0438-\u0447\u0456\u0442 \u043b\u0456\u043c\u0456\u0442: {lim_g:.0f} tok/s ({swarm_mesh.gpu_vram_tier(vram_val)})", theme.ACCENT)
        _gpu_card(2, i18n.tr("dht.network"), i18n.tr("dht.known", count=peers_n),
                  i18n.tr("dht.public"), theme.PURPLE)

        gpu_cols = tk.Frame(t_gpu, bg=theme.BG)
        gpu_cols.pack(fill="both", expand=True, padx=14, pady=(0, 12))
        gpu_cols.columnconfigure(0, weight=1, uniform="gcol")
        gpu_cols.columnconfigure(1, weight=1, uniform="gcol")
        gpu_cols.rowconfigure(0, weight=1)

        # ???? ??????: ?????????? ????? ?? Proof-of-Inference
        c_gpu = tk.Frame(gpu_cols, bg=theme.BG_CARD, highlightbackground=theme.BORDER, highlightthickness=1)
        c_gpu.grid(row=0, column=0, sticky="nsew", padx=(5, 6))
        tk.Frame(c_gpu, bg=theme.SUCCESS, height=3).pack(fill="x")

        hdr_l = tk.Frame(c_gpu, bg=theme.BG_CARD)
        hdr_l.pack(fill="x", padx=14, pady=(12, 8))
        tk.Label(hdr_l, text="\u2699 \u0422\u0435\u043b\u0435\u043c\u0435\u0442\u0440\u0456\u044f \u0432\u0443\u0437\u043b\u0430 \u0442\u0430 Proof-of-Inference", bg=theme.BG_CARD, fg=theme.FG_BRIGHT, font=("Segoe UI", 10, "bold")).pack(side="left")
        tk.Label(
            hdr_l,
            text=("\u0410\u041a\u0422\u0418\u0412\u041d\u0418\u0419" if st["eligible"] else "\u041e\u0427\u0406\u041a\u0423\u0412\u0410\u041d\u041d\u042f"),
            bg=(theme.DIFF_ADD_BG if st["eligible"] else theme.BG_ELEVATED),
            fg=(theme.SUCCESS if st["eligible"] else theme.WARN),
            font=("Segoe UI", 7, "bold"), padx=7, pady=2,
        ).pack(side="right")

        def _spec_row(parent_w: tk.Frame, k_txt: str, v_txt: str, v_fg: str = theme.FG_BRIGHT) -> None:
            r = tk.Frame(parent_w, bg=theme.BG_ALT, highlightbackground=theme.BG_INPUT, highlightthickness=1)
            r.pack(fill="x", padx=14, pady=3)
            tk.Label(r, text=k_txt, bg=theme.BG_ALT, fg=theme.FG_DIM, font=("Segoe UI", 8)).pack(side="left", padx=10, pady=6)
            tk.Label(r, text=v_txt, bg=theme.BG_ALT, fg=v_fg, font=("Consolas", 8, "bold")).pack(side="right", padx=10, pady=6)

        _spec_row(c_gpu, "\u041e\u0431\u0447\u0438\u0441\u043b\u044e\u0432\u0430\u043b\u044c\u043d\u0438\u0439 \u0440\u0443\u0448\u0456\u0439:", f"{st['gpu']} ({st['vram_gb']} GB \u00b7 {str(st['backend']).upper()})", theme.SUCCESS)
        _spec_row(c_gpu, "\u0412\u0438\u0441\u043e\u0442\u0430 \u0431\u043b\u043e\u043a\u0447\u0435\u0439\u043d-\u0440\u0435\u0454\u0441\u0442\u0440\u0443:", f"{st['chain_height']} \u0431\u043b\u043e\u043a\u0456\u0432 (Ed25519 + SHA-256)", theme.ACCENT)
        _spec_row(c_gpu, "\u0417\u0430\u0433\u0430\u043b\u044c\u043d\u0430 \u0435\u043c\u0456\u0441\u0456\u044f $CHPOK:", f"{self.node.chain.total_minted_supply():,.2f} / 21,000,000.00", theme.WARN)
        _spec_row(c_gpu, "\u0420\u043e\u0437\u043f\u043e\u0434\u0456\u043b \u0432\u0438\u043d\u0430\u0433\u043e\u0440\u043e\u0434\u0438:", f"GPU Worker: {p_net['worker_share_pct']:.1f}%  |  Owner: {100.0 - float(p_net['worker_share_pct']):.1f}%", theme.PURPLE)

        # ????????????? ????????? ????????? ?????????? GPU (%) ?? ????? ??????????? ?????? ??????????
        alloc_box = tk.Frame(c_gpu, bg=theme.BG_ALT, highlightbackground=theme.BORDER_SOFT, highlightthickness=1)
        alloc_box.pack(fill="x", padx=14, pady=(8, 4))

        alloc_top = tk.Frame(alloc_box, bg=theme.BG_ALT)
        alloc_top.pack(fill="x", padx=10, pady=(8, 2))
        tk.Label(alloc_top, text="\u2699 \u0412\u0438\u0434\u0456\u043b\u0435\u043d\u0430 \u043f\u043e\u0442\u0443\u0436\u043d\u0456\u0441\u0442\u044c GPU \u0434\u043b\u044f \u043c\u0435\u0440\u0435\u0436\u0456:", bg=theme.BG_ALT, fg=theme.FG_BRIGHT, font=("Segoe UI", 8, "bold")).pack(side="left")

        init_pct = self.node.chain.get_gpu_allocation_pct() if hasattr(self.node.chain, "get_gpu_allocation_pct") else 100
        self.node.gpu_allocation_pct = init_pct
        alloc_pct_var = tk.IntVar(value=init_pct)

        alloc_val_lbl = tk.Label(alloc_top, text=f"{init_pct}%", bg=theme.DIFF_ADD_BG, fg=theme.SUCCESS, font=("Consolas", 9, "bold"), padx=8, pady=1)
        alloc_val_lbl.pack(side="right")

        alloc_rate_lbl = tk.Label(alloc_box, text="", bg=theme.BG_ALT, fg=theme.ACCENT, font=("Consolas", 8, "bold"), anchor="w")
        alloc_rate_lbl.pack(fill="x", padx=10, pady=(2, 4))

        def _recalc_gpu_alloc(raw_v=None, save_now: bool = False) -> None:
            try:
                pct = int(round(float(raw_v if raw_v is not None else alloc_pct_var.get()) / 5.0) * 5)
            except Exception:
                pct = 100
            pct = max(10, min(100, pct))
            alloc_pct_var.set(pct)
            self.node.gpu_allocation_pct = pct

            w_share = float(p_net.get("worker_share_pct", 90.0)) / 100.0
            if hasattr(self.node.chain, "compute_longterm_poi_rate"):
                t_info = self.node.chain.compute_longterm_poi_rate(gpu_alloc_pct=pct)
                gross_r = float(t_info["effective_rate"])
                net_worker_r = gross_r * w_share
                ep_num = int(t_info["epoch"])
                d_chpok = float(t_info["chpok_24h"])
                f_mult = float(t_info["fatigue_mult"])
            else:
                gross_r = float(p_net.get("reward_per_1k_tokens", 0.50)) * 0.08 * (pct / 100.0)
                net_worker_r = gross_r * w_share
                ep_num, d_chpok, f_mult = 0, 0.0, 1.0

            eff_vram = vram_val * (pct / 100.0)
            badge_fg = theme.SUCCESS if eff_vram >= 6.0 else theme.ERROR
            badge_bg = theme.DIFF_ADD_BG if eff_vram >= 6.0 else theme.DIFF_DEL_BG
            alloc_val_lbl.configure(text=f"{pct}% ({eff_vram:.1f} GB)", fg=badge_fg, bg=badge_bg)

            if eff_vram < 6.0:
                alloc_rate_lbl.configure(
                    text=f"\u26d4 \u041c\u0430\u0439\u043d\u0456\u043d\u0433 \u0437\u0430\u0431\u043b\u043e\u043a\u043e\u0432\u0430\u043d\u043e: {eff_vram:.1f} GB < 6.0 GB VRAM (\u0437\u0431\u0456\u043b\u044c\u0448\u0442\u0435 % GPU)",
                    fg=theme.ERROR,
                )
            else:
                fat_s = f" \u00b7 \u043a\u043e\u0435\u0444. \u0432\u0442\u043e\u043c\u0438 x{f_mult:.2f}" if f_mult < 1.0 else ""
                alloc_rate_lbl.configure(
                    text=f"\u0427\u0438\u0441\u0442\u0430 \u0432\u0438\u043f\u043b\u0430\u0442\u0430: {net_worker_r:.5f} $CHPOK / 1k tok  (Epoch #{ep_num} \u00b7 24h: {d_chpok:.2f}/8.00{fat_s})",
                    fg=theme.ACCENT,
                )
            if save_now and hasattr(self.node.chain, "set_gpu_allocation_pct"):
                self.node.chain.set_gpu_allocation_pct(pct)

        gpu_scale = tk.Scale(
            alloc_box,
            from_=10,
            to=100,
            resolution=5,
            orient="horizontal",
            variable=alloc_pct_var,
            showvalue=False,
            bg=theme.BG_ALT,
            fg=theme.ACCENT,
            troughcolor=theme.BG_INPUT,
            activebackground=theme.ACCENT,
            highlightthickness=0,
            bd=0,
            sliderrelief="flat",
            length=320,
            command=lambda v: _recalc_gpu_alloc(v, save_now=False),
        )
        gpu_scale.pack(fill="x", padx=10, pady=(2, 4))
        gpu_scale.bind("<ButtonRelease-1>", lambda _e: _recalc_gpu_alloc(save_now=True))

        presets_r = tk.Frame(alloc_box, bg=theme.BG_ALT)
        presets_r.pack(fill="x", padx=10, pady=(0, 8))
        tk.Label(presets_r, text="\u0428\u0432\u0438\u0434\u043a\u0438\u0439 \u0432\u0438\u0431\u0456\u0440:", bg=theme.BG_ALT, fg=theme.FG_FAINT, font=("Segoe UI", 7)).pack(side="left", padx=(0, 6))
        for p_preset in (25, 50, 75, 100):
            tk.Button(
                presets_r,
                text=f"{p_preset}%",
                command=lambda pv=p_preset: _recalc_gpu_alloc(pv, save_now=True),
                bg=theme.BG_INPUT, fg=theme.FG, activebackground=theme.BTN_BG, activeforeground=theme.BTN_FG,
                relief="flat", font=("Consolas", 7, "bold"), padx=7, pady=1, cursor="hand2",
            ).pack(side="left", padx=2)

        _recalc_gpu_alloc(init_pct, save_now=False)

        gpu_dht_lbl = tk.Label(
            c_gpu,
            text=i18n.tr("dht.notice"),
            bg=theme.BG_ALT, fg=theme.ACCENT, font=("Segoe UI", 8, "bold"), padx=10, pady=7, anchor="w", justify="left", wraplength=480,
        )
        gpu_dht_lbl.pack(fill="x", padx=14, pady=(10, 8))

        tk.Button(
            c_gpu,
            text=i18n.tr("dht.check"),
            command=lambda: self._publish_seed_to_gh(gpu_dht_lbl),
            bg=theme.BTN_BG, fg=theme.BTN_FG, activebackground=theme.BTN_HOVER, font=("Segoe UI", 9, "bold"), relief="flat", padx=14, pady=8, cursor="hand2",
        ).pack(fill="x", padx=14, pady=(2, 14))

        c_peers = tk.Frame(gpu_cols, bg=theme.BG_CARD, highlightbackground=theme.BORDER, highlightthickness=1)
        c_peers.grid(row=0, column=1, sticky="nsew", padx=(6, 5))
        tk.Frame(c_peers, bg=theme.PURPLE, height=3).pack(fill="x")

        hdr_r = tk.Frame(c_peers, bg=theme.BG_CARD)
        hdr_r.pack(fill="x", padx=14, pady=(12, 8))
        tk.Label(hdr_r, text=i18n.tr("dht.network"), bg=theme.BG_CARD, fg=theme.FG_BRIGHT, font=("Segoe UI", 10, "bold")).pack(side="left")
        tk.Label(
            hdr_r,
            text=i18n.tr("dht.known", count=peers_n),
            bg=(theme.DIFF_ADD_BG if peers_n > 0 else theme.BG_INPUT),
            fg=(theme.SUCCESS if peers_n > 0 else theme.PURPLE),
            font=("Segoe UI", 7, "bold"), padx=7, pady=2,
        ).pack(side="right")

        _spec_row(c_peers, i18n.tr("dht.protocol"), "Mainline DHT (BEP-5 Kademlia UDP)", theme.PURPLE)
        _spec_row(c_peers, "\u041f\u0440\u043e\u0445\u043e\u0434\u0436\u0435\u043d\u043d\u044f NAT / Firewall:", "STUN + UPnP + UDP Hole Punching", theme.ACCENT)

        peers_box = tk.Frame(c_peers, bg=theme.BG_ALT, highlightbackground=theme.BG_INPUT, highlightthickness=1)
        peers_box.pack(fill="both", expand=True, padx=14, pady=(6, 8))
        tk.Label(peers_box, text=i18n.tr("dht.peers"), bg=theme.BG_ALT, fg=theme.FG_DIM, font=("Segoe UI", 8, "bold")).pack(anchor="w", padx=10, pady=(6, 4))

        peers_txt = tk.Text(peers_box, height=5, bg=theme.BG, fg=theme.FG, bd=0, font=("Consolas", 8), padx=8, pady=6)
        peers_txt.pack(fill="both", expand=True, padx=8, pady=(0, 8))
        peers_dict = getattr(p2p, "peers", {}) if p2p is not None else {}
        if not peers_dict:
            peers_txt.insert("end", i18n.tr("dht.empty"))
        else:
            for p_url, p_meta in list(peers_dict.items())[:25]:
                src_s = p_meta.get("source", "—") if isinstance(p_meta, dict) else "—"
                peers_txt.insert("end", f"• {p_url}  [{src_s}]\n")
        peers_txt.configure(state="disabled")

        btn_cp_node = tk.Button(
            c_peers,
            text="\u2398 \u041a\u043e\u043f\u0456\u044e\u0432\u0430\u0442\u0438 \u0430\u0434\u0440\u0435\u0441\u0443 \u0432\u0443\u0437\u043b\u0430 ($CHPOK)",
            bg=theme.BG_INPUT, fg=theme.PURPLE, activebackground=theme.BORDER_SOFT, activeforeground=theme.BTN_FG,
            font=("Segoe UI", 8, "bold"), relief="flat", padx=12, pady=7, cursor="hand2",
        )
        def _cp_node_w():
            self.clipboard_clear()
            self.clipboard_append(st["wallet"])
            btn_cp_node.configure(text="\u2713 \u0410\u0434\u0440\u0435\u0441\u0443 \u0432\u0443\u0437\u043b\u0430 \u0441\u043a\u043e\u043f\u0456\u0439\u043e\u0432\u0430\u043d\u043e!", fg=theme.SUCCESS)
            self.after(1500, lambda: btn_cp_node.configure(text="\u2398 \u041a\u043e\u043f\u0456\u044e\u0432\u0430\u0442\u0438 \u0430\u0434\u0440\u0435\u0441\u0443 \u0432\u0443\u0437\u043b\u0430 ($CHPOK)", fg=theme.PURPLE) if btn_cp_node.winfo_exists() else None)
        btn_cp_node.configure(command=_cp_node_w)
        btn_cp_node.pack(fill="x", padx=14, pady=(0, 14))

        # Enforce on navigation as well as on every live refresh. A removed
        # key revokes access even if the user has left the cabinet open.
        nb.bind("<<NotebookTabChanged>>", lambda _e: self._sync_owner_access(), add="+")
        self._sync_owner_access()


    def _open_owner_window(self):
        if not self._require_owner_access():
            return
        window = getattr(self, "_owner_window", None)
        if window is not None:
            window.deiconify()
            window.lift()

    def _build_owner_page(self) -> None:
        """Separate modeless owner cabinet, never a member notebook tab."""
        if not self._owner_access_allowed() or self._owner_page is not None:
            return
        window = tk.Toplevel(self)
        self._owner_window = window
        window.withdraw()
        window.title("BlackChpok · OWNER")
        window.geometry("1050x740")
        window.minsize(800, 540)
        window.protocol("WM_DELETE_WINDOW", window.withdraw)
        nb = ttk.Notebook(window)
        nb.pack(fill="both", expand=True)
        owner_page = crypto_ui.ScrollablePage(nb)
        self._owner_page = owner_page
        tab_owner = owner_page.inner
        nb.add(owner_page, text="  \u265a \u041a\u0435\u0440\u0443\u0432\u0430\u043d\u043d\u044f \u0432\u043b\u0430\u0441\u043d\u0438\u043a\u0430  ")

        tk.Button(tab_owner, text="Підписати контрольний опис історії (без активації)",
                  command=self._sign_historical_state_review, bg=theme.BG_INPUT,
                  fg=theme.FG, relief="flat", font=theme.font(9),
                  padx=10, pady=6, cursor="hand2").pack(anchor="w", padx=14, pady=(10, 0))

        tk.Button(tab_owner, text="Перевірити готовність міграції",
                  command=self._show_migration_readiness, bg=theme.BG_INPUT,
                  fg=theme.FG, relief="flat", font=theme.font(9),
                  padx=10, pady=6, cursor="hand2").pack(anchor="w", padx=14, pady=(5, 0))

        treasury_box = tk.LabelFrame(tab_owner, text="Treasury transfer / Переказ зі скарбниці",
                                    bg=theme.BG, fg=theme.FG, padx=10, pady=8)
        treasury_box.pack(fill="x", padx=14, pady=6)
        self._treasury_balance_label = tk.Label(treasury_box, text=f"Local treasury / Локальна скарбниця: {self.node.chain.balance(swarm_mesh.OWNER_TREASURY_ADDRESS):.8f} CHPOK", bg=theme.BG, fg=theme.WARN)
        self._treasury_balance_label.pack(anchor="w")
        treasury_recipient = tk.StringVar(master=window)
        treasury_amount = tk.StringVar(master=window)
        tk.Entry(treasury_box, textvariable=treasury_recipient, width=48).pack(anchor="w", pady=2)
        tk.Entry(treasury_box, textvariable=treasury_amount, width=16).pack(anchor="w", pady=2)

        def send_treasury():
            if not self._require_owner_access():
                return
            try:
                recipient = treasury_recipient.get().strip()
                amount = float(treasury_amount.get())
                if not messagebox.askyesno("OWNER", f"Transfer {amount} CHPOK from treasury to {recipient}?",
                                           parent=window):
                    return
                block = self._execute_owner_action("transfer", recipient=recipient, amount=amount)
            except Exception:
                messagebox.showwarning("OWNER", "Treasury transfer not confirmed.", parent=window)
                return
            if block is not None:
                treasury_recipient.set("")
                treasury_amount.set("")
                self._show_local_transfer_receipt(block, parent=window)

        tk.Button(treasury_box, text="Transfer from treasury / Переказ зі скарбниці",
                  command=send_treasury, bg=theme.BG_INPUT, fg=theme.FG).pack(anchor="w", pady=4)

        pq_box = tk.LabelFrame(tab_owner, text="Post-quantum migration / Постквантовий захист",
                               bg=theme.BG, fg=theme.FG, padx=10, pady=8)
        pq_box.pack(fill="x", padx=14, pady=6)
        from . import pq_migration
        pq_status = tk.Label(pq_box, text="REVIEW ONLY · Network migration pending",
                             bg=theme.BG, fg=theme.WARN, anchor="w", justify="left")
        pq_status.pack(fill="x")
        pq_inventory = tk.Label(pq_box,
            text="\n".join(row["surface"] + " · MIGRATION_PENDING"
                           for row in pq_migration.migration_inventory()),
            bg=theme.BG, fg=theme.FG, justify="left", anchor="w")
        pq_inventory.pack(fill="x", pady=4)

        def probe_pq():
            if not self._require_owner_access():
                return
            pq_button.configure(state="disabled")
            def finished(ok, result):
                if not self._owner_access_allowed() or not pq_box.winfo_exists():
                    return
                pq_button.configure(state="normal")
                status = result.get("status", "UNAVAILABLE") if ok and isinstance(result, dict) else "UNAVAILABLE"
                pq_status.configure(text=status + " · TLS/production NOT VERIFIED", fg=theme.WARN)
            if not _start_vault_job(self, pq_migration.probe, finished):
                pq_button.configure(state="normal")

        pq_button = tk.Button(pq_box, text="Перевірити криптобібліотеку / Check crypto backend",
                              command=probe_pq, bg=theme.BG_INPUT, fg=theme.FG, relief="flat")
        pq_button.pack(anchor="w", pady=4)

        encrypted_history = tk.Frame(tab_owner, bg=theme.BG)
        encrypted_history.pack(fill="x", padx=14, pady=(8, 0))
        tk.Label(encrypted_history, text="Захищений архів історії · HISTORY",
                 bg=theme.BG, fg=theme.FG, font=theme.font(10, "bold")).pack(anchor="w")
        for label, action in (
                ("Створити зашифрований архів", "create"),
                ("Вибрати вже створений архів", "select"),
                ("Перевірити зашифрований архів", "verify"),
                ("Відновити відсутню копію архіву", "repair")):
            tk.Button(encrypted_history, text=label, bg=theme.BG_INPUT, fg=theme.FG,
                      relief="flat", padx=10, pady=5, cursor="hand2",
                      command=lambda mode=action: self._history_backup_action(mode)).pack(anchor="w", pady=2)

        rotation_actions = tk.Frame(tab_owner, bg=theme.BG)
        rotation_actions.pack(fill="x", padx=14, pady=(8, 0))
        tk.Label(rotation_actions, text="Незалежний ключ · NEW_MEMBER (без активації)",
                 bg=theme.BG, fg=theme.FG, font=theme.font(10, "bold")).pack(anchor="w")
        for label, action in (("Підготувати новий ключ MEMBER", "create"),
                              ("Вибрати підготовлену версію MEMBER", "select"),
                              ("Перевірити новий ключ MEMBER", "verify")):
            tk.Button(rotation_actions, text=label, bg=theme.BG_INPUT, fg=theme.FG,
                      relief="flat", padx=10, pady=5, cursor="hand2",
                      command=lambda mode=action: self._member_rotation_action(mode)).pack(anchor="w", pady=2)

        tk.Button(rotation_actions, text="Репетиція перенесення балансів (без активації)",
                  command=self._rehearse_opening_state, bg=theme.BG_INPUT, fg=theme.FG,
                  relief="flat", padx=10, pady=6, cursor="hand2").pack(anchor="w", pady=5)

        history_actions = tk.Frame(tab_owner, bg=theme.BG)
        history_actions.pack(fill="x", padx=14, pady=(5, 0))
        for label, action in (("Експорт підписаного архіву", self._export_signed_history),
                              ("Перевірити архів", self._inspect_signed_history)):
            tk.Button(history_actions, text=label, command=action, bg=theme.BG_INPUT,
                      fg=theme.FG, relief="flat", font=theme.font(9), padx=10, pady=6,
                      cursor="hand2").pack(side="left", padx=(0, 5))

        tk.Button(tab_owner, text="Переглянути проєкт переходу (без активації)",
                  command=self._preview_dual_signed_transition, bg=theme.BG_INPUT,
                  fg=theme.FG, relief="flat", font=theme.font(9),
                  padx=10, pady=6, cursor="hand2").pack(anchor="w", padx=14, pady=(5, 0))

        kpi_row = tk.Frame(tab_owner, bg=theme.BG)
        kpi_row.pack(fill="x", padx=14, pady=(12, 8))
        for col_i in range(4):
            kpi_row.columnconfigure(col_i, weight=1, uniform="kpi")

        supply_now = self.node.chain.total_minted_supply()
        pct_cap = min(100.0, (supply_now / swarm_mesh.MAX_SUPPLY_CHPOK) * 100.0)
        med_tps = swarm_mesh.GLOBAL_TPS_TELEMETRY.median_tps(12.0)
        lim_tps = swarm_mesh.GLOBAL_TPS_TELEMETRY.dynamic_max_tps(12.0)
        tps_disp = f"{med_tps:.1f} tok/s" if med_tps is not None else "\u043e\u0447\u0456\u043a\u0443\u0432\u0430\u043d\u043d\u044f \u0437\u0430\u043c\u0456\u0440\u0456\u0432"

        if hasattr(self.node.chain, "compute_longterm_poi_rate"):
            _lt_kpi = self.node.chain.compute_longterm_poi_rate(gpu_alloc_pct=100)
            _kpi_rate_val = f"{float(_lt_kpi['base_epoch_rate']):.4f} $CHPOK"
            _kpi_rate_sub = f"Epoch #{_lt_kpi['epoch']} (Halving 2M) \u00b7 Cap 8/24h"
        else:
            _kpi_rate_val = f"{self.node.chain.effective_reward_rate()} $CHPOK"
            _kpi_rate_sub = "1k tokens \u00b7 90% / 7% / 3%"

        def _kpi_card(col: int, title: str, value: str, sub: str, accent: str) -> tk.Label:
            card, label = crypto_ui.metric_card(kpi_row, title=title, value=value, subtitle=sub, accent=accent)
            card.grid(row=0, column=col, sticky="nsew", padx=5)
            return label

        _kpi_card(0, "TREASURY RESERVE", f"{self.node.chain.balance(swarm_mesh.OWNER_TREASURY_ADDRESS):,.2f} $CHPOK", "Ed25519 + On-Chain 2FA", theme.ACCENT)
        self._kpi_supply_lbl = _kpi_card(1, "TOTAL SUPPLY / HARD CAP", f"{supply_now:,.0f} / 21M", f"{pct_cap:.2f}% \u0432\u0438\u043f\u0443\u0449\u0435\u043d\u043e (Halving 2.0M)", theme.SUCCESS)
        _kpi_card(2, "LEGACY GPU RATE", _kpi_rate_val, _kpi_rate_sub, theme.WARN)
        _kpi_card(3, i18n.tr("dht.gpu"), tps_disp, i18n.tr("dht.limit", limit=lim_tps), theme.PURPLE)

        proposed = tk.LabelFrame(tab_owner, text="Proposed tokenomics / Проєкт токеноміки",
                                 bg=theme.BG_CARD, fg=theme.FG, padx=10, pady=6)
        proposed.pack(fill="x", padx=19, pady=(0, 8))
        try:
            from decimal import Decimal
            try:
                from light_node.blackchpok_light import economics as light_economics
            except ImportError:
                from blackchpok_light import economics as light_economics
            issued = Decimal(str(supply_now)) * light_economics.MICRO
            if not issued.is_finite() or issued != issued.to_integral_value():
                raise ValueError("Invalid local issuance")
            pools = light_economics.pools(int(issued))
            summary = "\n".join(f"{label}: {Decimal(pools[key]) / light_economics.MICRO:,.6f} CHPOK"
                                for key, label in (("compute", "Compute / Обчислення"),
                                    ("light", "Light Nodes"), ("reserve", "Reserve / Резерв")))
            summary += f"\n{light_economics.YEARS} years / років · local ledger preview / локальна оцінка"
        except (ImportError, ValueError, ArithmeticError):
            summary = "Policy preview unavailable / Перегляд політики недоступний"
        tk.Label(proposed, text=summary, bg=theme.BG_CARD, fg=theme.FG,
                 justify="left", anchor="w").pack(fill="x")
        tk.Label(proposed, text="REVIEW ONLY · Verified compute, storage and seeding settlement pending. / ЛИШЕ ОГЛЯД · Виплати за обчислення, зберігання й роздачу ще не активовані.",
                 bg=theme.BG_CARD, fg=theme.WARN, wraplength=850, justify="left").pack(anchor="w")
        bar_wrap = tk.Frame(tab_owner, bg=theme.BG_CARD, highlightbackground=theme.BORDER, highlightthickness=1)
        bar_wrap.pack(fill="x", padx=19, pady=(0, 10))
        bar_hdr = tk.Frame(bar_wrap, bg=theme.BG_CARD)
        bar_hdr.pack(fill="x", padx=12, pady=(6, 4))
        tk.Label(bar_hdr, text="\u041f\u0440\u043e\u0433\u0440\u0435\u0441 \u0435\u043c\u0456\u0441\u0456\u0457 BlackChpok Chain ($CHPOK)", bg=theme.BG_CARD, fg=theme.FG, font=("Segoe UI", 9, "bold")).pack(side="left")
        tk.Label(bar_hdr, text=f"{supply_now:,.2f} / 21,000,000.00 $CHPOK ({pct_cap:.3f}%)", bg=theme.BG_CARD, fg=theme.SUCCESS, font=("Consolas", 9, "bold")).pack(side="right")
        pb_bg = tk.Frame(bar_wrap, bg=theme.BG_INPUT, height=8)
        pb_bg.pack(fill="x", padx=12, pady=(0, 8))
        pb_fill = tk.Frame(pb_bg, bg=theme.SUCCESS, height=8)
        pb_fill.place(relx=0.0, rely=0.0, relwidth=max(0.015, pct_cap / 100.0), relheight=1.0)

        cols = tk.Frame(tab_owner, bg=theme.BG)
        cols.pack(fill="both", expand=True, padx=14, pady=(0, 12))
        cols.columnconfigure(0, weight=1, uniform="maincol")
        cols.columnconfigure(1, weight=1, uniform="maincol")
        cols.rowconfigure(0, weight=1)

        left_card = tk.Frame(cols, bg=theme.BG_CARD, highlightbackground=theme.BORDER, highlightthickness=1)
        left_card.grid(row=0, column=0, sticky="nsew", padx=5)
        tk.Frame(left_card, bg=theme.BTN_BG, height=3).pack(fill="x")

        l_hdr = tk.Frame(left_card, bg=theme.BG_CARD)
        l_hdr.pack(fill="x", padx=14, pady=(10, 4))
        tk.Label(l_hdr, text="\u2699 \u041f\u0430\u0440\u0430\u043c\u0435\u0442\u0440\u0438 \u0442\u043e\u043a\u0435\u043d\u043e\u043c\u0456\u043a\u0438 \u0442\u0430 \u0440\u043e\u0437\u043f\u043e\u0434\u0456\u043b\u0443", bg=theme.BG_CARD, fg=theme.FG_BRIGHT, font=("Segoe UI", 10, "bold")).pack(side="left")
        sim_years_badge = tk.Label(l_hdr, text="~15+ \u0440\u043e\u043a\u0456\u0432 (1k GPU)", bg=theme.DIFF_ADD_BG, fg=theme.SUCCESS, font=("Consolas", 8, "bold"), padx=7, pady=2)
        sim_years_badge.pack(side="right")

        p = self.node.chain.params
        v_worker = tk.DoubleVar(value=float(p["worker_share_pct"]))
        v_treasury = tk.DoubleVar(value=float(p["treasury_fee_pct"]))
        v_burn = tk.DoubleVar(value=float(p["burn_pct"]))
        v_rate = tk.DoubleVar(value=float(p["reward_per_1k_tokens"]))
        _slider_lbls: dict[str, tuple[tk.Label, str]] = {}

        def _rebalance_owner_sliders(changed_key: str) -> None:
            w = round(v_worker.get(), 1)
            t = round(v_treasury.get(), 1)
            b = round(v_burn.get(), 1)
            if changed_key == "worker":
                rem = max(0.0, round(100.0 - w, 1))
                ratio = t / max(t + b, 0.1)
                t_new = min(30.0, round(rem * ratio, 1))
                b_new = min(20.0, round(rem - t_new, 1))
                w_new = round(100.0 - t_new - b_new, 1)
                v_treasury.set(t_new)
                v_burn.set(b_new)
                v_worker.set(w_new)
            elif changed_key in ("treasury", "burn"):
                w_new = round(100.0 - t - b, 1)
                if w_new < 50.0:
                    w_new = 50.0
                    if changed_key == "treasury":
                        b = round(100.0 - w_new - t, 1)
                        v_burn.set(max(0.0, b))
                    else:
                        t = round(100.0 - w_new - b, 1)
                        v_treasury.set(max(0.0, t))
                v_worker.set(w_new)
            for sk, (slbl, sfmt) in _slider_lbls.items():
                if sk == "worker":
                    slbl.configure(text=sfmt.format(v_worker.get()))
                elif sk == "treasury":
                    slbl.configure(text=sfmt.format(v_treasury.get()))
                elif sk == "burn":
                    slbl.configure(text=sfmt.format(v_burn.get()))

        def _update_tokenomics_sim(*_args) -> None:
            w_pct = float(v_worker.get())
            t_pct = float(v_treasury.get())
            b_pct = float(v_burn.get())
            tot_now = round(w_pct + t_pct + b_pct, 1)
            is_ok = abs(tot_now - 100.0) <= 0.05

            # ?????? ?????? Epoch 0 ?? ????? ??????? ??????? (?? 1k ???????)
            base_ep0 = float(v_rate.get()) * 0.08
            net_1k = base_ep0 * (w_pct / 100.0)

            # ????????? ?????? ??? ?????? ?????? ????????? (??? ???????? ?????????? ~35k tok/????, ????? 8.0 CHPOK/24h)
            rtx3060_day = min(8.0, net_1k * 28.0)   # 8-12 GB (~28k tok/day)
            rtx4070_day = min(8.0, net_1k * 55.0)   # 12-16 GB (~55k tok/day)
            rtx4090_day = min(8.0, net_1k * 120.0)  # 24+ GB (~120k tok/day, capped at 8.0/day)

            # ??????? ??????? ?????????? ??????? ???? (20M $CHPOK ? ????????? ????? 2M)
            rem_pool = max(0.0, 21_000_000.0 - float(self.node.chain.total_minted_supply()))
            # ??????? ?????? ?????? 1 ????????? GPU-????? ?? ???? (? ??????????? 100% ???????????? ?? ??????? ?????)
            avg_node_gross_day = max(0.05, min(8.8, base_ep0 * 45.0))
            yrs_100 = rem_pool / (100.0 * avg_node_gross_day * 365.0)
            yrs_1k = rem_pool / (1000.0 * avg_node_gross_day * 365.0)
            yrs_10k = rem_pool / (10000.0 * avg_node_gross_day * 365.0)

            if not is_ok:
                sim_years_badge.configure(text=f"\u26a0 \u0421\u0443\u043c\u0430: {tot_now:.1f}% (!=100%)", bg=theme.DIFF_DEL_BG, fg=theme.ERROR)
            else:
                sim_years_badge.configure(text=f"\u23f3 ~{yrs_1k:.1f} \u0440. (1k GPU)", bg=theme.DIFF_ADD_BG, fg=theme.SUCCESS)

            if "sim_gpu_lbl" in locals() or "sim_gpu_lbl" in globals():
                pass
            try:
                sim_gpu_lbl.configure(
                    text=f"\U0001f3ae 1k tok: {net_1k:.4f} $CHPOK  |  24h: 3060 ~{rtx3060_day:.2f} \u00b7 4070 ~{rtx4070_day:.2f} \u00b7 4090 ~{rtx4090_day:.2f} (cap 8.0)"
                )
                sim_pool_lbl.configure(
                    text=f"\U0001f4c5 \u0420\u0435\u0437\u0435\u0440\u0432 {rem_pool/1e6:.1f}M:  100 GPU \u2248 {yrs_100:.1f} \u0440.  |  1k GPU \u2248 {yrs_1k:.1f} \u0440.  |  10k GPU \u2248 {yrs_10k:.1f} \u0440."
                )
            except Exception:
                pass

        def _make_slider(parent: tk.Widget, label: str, var: tk.DoubleVar, lo: float, hi: float, res: float, key: str, fmt: str) -> None:
            row = tk.Frame(parent, bg=theme.BG_CARD)
            row.pack(fill="x", padx=14, pady=3)
            top_r = tk.Frame(row, bg=theme.BG_CARD)
            top_r.pack(fill="x")
            tk.Label(top_r, text=label, bg=theme.BG_CARD, fg=theme.FG, font=("Segoe UI", 8, "bold")).pack(side="left")
            val_lbl = tk.Label(top_r, text=fmt.format(var.get()), bg=theme.BG_CARD, fg=theme.ACCENT, font=("Consolas", 9, "bold"))
            val_lbl.pack(side="right")
            _slider_lbls[key] = (val_lbl, fmt)

            def _on_slide(_v: str) -> None:
                if key in ("worker", "treasury", "burn"):
                    _rebalance_owner_sliders(key)
                val_lbl.configure(text=fmt.format(var.get()))
                _update_tokenomics_sim()

            tk.Scale(
                row, from_=lo, to=hi, resolution=res, orient="horizontal",
                variable=var, command=_on_slide, showvalue=False,
                bg=theme.BG_CARD, fg=theme.FG_BRIGHT, troughcolor=theme.BG_INPUT,
                activebackground=theme.ACCENT, highlightthickness=0, bd=0, sliderlength=16,
            ).pack(fill="x", pady=(1, 0))

        _make_slider(left_card, "\u0427\u0430\u0441\u0442\u043a\u0430 GPU \u0432\u043e\u0440\u043a\u0435\u0440\u0430 (%)", v_worker, 50.0, 98.0, 0.5, "worker", "{:.1f}%")
        _make_slider(left_card, "\u0421\u043a\u0430\u0440\u0431\u043d\u0438\u0446\u044f \u0432\u043b\u0430\u0441\u043d\u0438\u043a\u0430 (%)", v_treasury, 0.0, 30.0, 0.5, "treasury", "{:.1f}%")
        _make_slider(left_card, "\u0421\u043f\u0430\u043b\u044e\u0432\u0430\u043d\u043d\u044f \u0442\u043e\u043a\u0435\u043d\u0456\u0432 (%)", v_burn, 0.0, 20.0, 0.5, "burn", "{:.1f}%")
        _make_slider(left_card, "\u041c\u043d\u043e\u0436\u043d\u0438\u043a \u0431\u0430\u0437\u043e\u0432\u043e\u0457 \u0441\u0442\u0430\u0432\u043a\u0438 (Epoch 0 = x0.08)", v_rate, 0.05, 5.0, 0.05, "rate", "{:.2f}")

        v_chat_fee = tk.DoubleVar(value=float(p.get("chat_base_fee_chpok", 0.0000034)))
        _make_slider(left_card, "\U0001f4ac \u0411\u0430\u0437\u043e\u0432\u0438\u0439 \u0442\u0430\u0440\u0438\u0444 \u0447\u0430\u0442\u0443 ($CHPOK)", v_chat_fee, 0.0000010, 0.0001000, 0.0000002, "chat_fee", "{:.7f}")

        sim_box = tk.Frame(left_card, bg=theme.BG_ALT, highlightbackground=theme.BG_INPUT, highlightthickness=1)
        sim_box.pack(fill="x", padx=14, pady=(6, 2))
        sim_gpu_lbl = tk.Label(sim_box, text="", bg=theme.BG_ALT, fg=theme.ACCENT, font=("Consolas", 8, "bold"), anchor="w", justify="left")
        sim_gpu_lbl.pack(fill="x", padx=8, pady=(5, 2))
        sim_pool_lbl = tk.Label(sim_box, text="", bg=theme.BG_ALT, fg=theme.SUCCESS, font=("Consolas", 8), anchor="w", justify="left")
        sim_pool_lbl.pack(fill="x", padx=8, pady=(0, 5))
        _update_tokenomics_sim()

        def _save_and_broadcast() -> None:
            if not self._require_owner_access():
                return
            try:
                cf_val = max(0.0000001, round(float(v_chat_fee.get()), 8))
            except Exception:
                cf_val = 0.0000034
            try:
                new_p = self._execute_owner_action("governance",
                    worker_pct=v_worker.get(), treasury_pct=v_treasury.get(),
                    burn_pct=v_burn.get(), reward_per_1k=v_rate.get(),
                    min_vram=float(self.node.chain.params.get("min_vram_gb", 6.0)),
                    chat_base_fee=cf_val,
                )
                if new_p is None:
                    return
                p2p = getattr(self.master, "swarm_p2p", None)
                if p2p is not None:
                    threading.Thread(target=p2p.broadcast_governance, args=(new_p,), daemon=True).start()
                self._refresh_live_views(force=True)
                messagebox.showinfo("BlackChpok Governance", "Підписані параметри збережено в реєстрі.", parent=self)
            except Exception as exc:
                messagebox.showerror("BlackChpok Governance", str(exc), parent=self)

        tk.Button(
            left_card, text="\U0001f510 \u0417\u0431\u0435\u0440\u0435\u0433\u0442\u0438 \u0442\u0430 \u0440\u043e\u0437\u0456\u0441\u043b\u0430\u0442\u0438 \u0432 \u043c\u0435\u0440\u0435\u0436\u0443 (2FA)",
            command=_save_and_broadcast, bg=theme.BTN_BG, fg=theme.BTN_FG, activebackground=theme.BTN_HOVER,
            font=("Segoe UI", 9, "bold"), relief="flat", padx=14, pady=8, cursor="hand2",
        ).pack(fill="x", padx=14, pady=(8, 12))
        right_card = tk.Frame(cols, bg=theme.BG_CARD, highlightbackground=theme.BORDER, highlightthickness=1)
        right_card.grid(row=0, column=1, sticky="nsew", padx=5)
        tk.Frame(right_card, bg=theme.SUCCESS, height=3).pack(fill="x")

        tk.Label(right_card, text=i18n.tr("dht.public"), bg=theme.BG_CARD, fg=theme.FG_BRIGHT, font=("Segoe UI", 10, "bold")).pack(anchor="w", padx=14, pady=(10, 3))
        dht_stat_lbl = tk.Label(
            right_card,
            text=i18n.tr("dht.notice"),
            bg=theme.BG_CARD, fg=theme.FG_DIM, font=("Segoe UI", 8), wraplength=430, justify="left",
        )
        dht_stat_lbl.pack(anchor="w", padx=14, pady=(0, 6))

        owner_tools_row = tk.Frame(right_card, bg=theme.BG_CARD)
        owner_tools_row.pack(fill="x", padx=14, pady=(0, 10))
        owner_tools_row.columnconfigure(0, weight=1)
        owner_tools_row.columnconfigure(1, weight=1)

        tk.Button(
            owner_tools_row, text=i18n.tr("dht.check"),
            command=lambda: self._publish_seed_to_gh(dht_stat_lbl) if self._require_owner_access() else None,
            bg=theme.BG_INPUT, fg=theme.ACCENT, activebackground=theme.BORDER_SOFT,
            font=("Segoe UI", 8, "bold"), relief="flat", padx=8, pady=6, cursor="hand2",
        ).grid(row=0, column=0, sticky="ew", padx=(0, 4))

        tk.Button(
            owner_tools_row, text="\U0001f9ea \u0422\u0435\u0441\u0442 P2P GPU-\u0441\u0443\u0431\u0430\u0433\u0435\u043d\u0442\u0430",
            command=lambda: self._run_owner_gpu_subagent_test(dht_stat_lbl),
            bg=theme.BG_INPUT, fg=theme.WARN, activebackground=theme.BORDER_SOFT,
            font=("Segoe UI", 8, "bold"), relief="flat", padx=8, pady=6, cursor="hand2",
        ).grid(row=0, column=1, sticky="ew", padx=(4, 0))

        tk.Frame(right_card, bg=theme.BORDER, height=1).pack(fill="x", padx=14, pady=2)

        m_hdr = tk.Frame(right_card, bg=theme.BG_CARD)
        m_hdr.pack(fill="x", padx=14, pady=(8, 4))
        tk.Label(m_hdr, text="\u2726 \u041a\u0430\u0440\u0431\u0443\u0432\u0430\u043d\u043d\u044f $CHPOK (21M Hard Cap)", bg=theme.BG_CARD, fg=theme.FG_BRIGHT, font=("Segoe UI", 10, "bold")).pack(side="left")
        tk.Label(m_hdr, text="MAX 500k / TX", bg=theme.BG_ELEVATED, fg=theme.WARN, font=("Consolas", 7, "bold"), padx=6, pady=2).pack(side="right")

        tk.Label(right_card, text="\u0410\u0434\u0440\u0435\u0441\u0430 \u043e\u0442\u0440\u0438\u043c\u0443\u0432\u0430\u0447\u0430 (\u0437\u0430 \u0437\u0430\u043c\u043e\u0432\u0447\u0443\u0432\u0430\u043d\u043d\u044f\u043c \u0412\u043b\u0430\u0441\u043d\u0438\u043a):", bg=theme.BG_CARD, fg=theme.FG_DIM, font=("Segoe UI", 8)).pack(anchor="w", padx=14)
        rcp_row = tk.Frame(right_card, bg=theme.BG_CARD)
        rcp_row.pack(fill="x", padx=14, pady=(2, 6))
        mint_rcp_v = tk.StringVar(value=self.node.chain.address)
        tk.Entry(
            rcp_row, textvariable=mint_rcp_v, bg=theme.BG_ALT, fg=theme.ACCENT,
            insertbackground=theme.ACCENT, font=("Consolas", 8, "bold"), relief="flat",
            highlightbackground=theme.BORDER_SOFT, highlightthickness=1,
        ).pack(side="left", fill="x", expand=True, ipady=4)

        btn_cp_rcp = tk.Button(
            rcp_row, text="\u2398", width=3, bg=theme.BG_INPUT, fg=theme.FG, relief="flat",
            font=("Segoe UI", 8, "bold"), cursor="hand2",
        )
        def _cp_mint_rcp():
            self.clipboard_clear()
            self.clipboard_append(mint_rcp_v.get().strip())
            btn_cp_rcp.configure(text="\u2713", fg=theme.SUCCESS)
            self.after(1200, lambda: btn_cp_rcp.configure(text="\u2398", fg=theme.FG) if btn_cp_rcp.winfo_exists() else None)
        btn_cp_rcp.configure(command=_cp_mint_rcp)
        btn_cp_rcp.pack(side="right", padx=(5, 0), ipady=2)

        mint_row = tk.Frame(right_card, bg=theme.BG_CARD)
        mint_row.pack(fill="x", padx=14, pady=(0, 8))
        tk.Label(mint_row, text="\u0421\u0443\u043c\u0430:", bg=theme.BG_CARD, fg=theme.FG, font=("Segoe UI", 9, "bold")).pack(side="left", padx=(0, 6))
        mint_var = tk.StringVar(value="1000.0")
        tk.Entry(
            mint_row, textvariable=mint_var, width=12, bg=theme.BG_ALT, fg=theme.FG_BRIGHT,
            insertbackground=theme.ACCENT, font=("Consolas", 10, "bold"), relief="flat",
            highlightbackground=theme.BORDER_SOFT, highlightthickness=1,
        ).pack(side="left", padx=(0, 6), ipady=3)

        for preset in ("1000", "10000", "50000", "100000"):
            tk.Button(
                mint_row, text=f"+{preset}", command=lambda v=preset: mint_var.set(v),
                bg=theme.BG_INPUT, fg=theme.FG, relief="flat", font=("Consolas", 7, "bold"), padx=6, pady=3, cursor="hand2",
            ).pack(side="left", padx=2)

        def _mint_self() -> None:
            if not self._require_owner_access():
                return
            try:
                amt = float(mint_var.get().strip().replace(" ", ""))
            except Exception:
                amt = 0.0
            if amt <= 0:
                messagebox.showwarning("BlackChpok Mint", "\u0412\u0432\u0435\u0434\u0456\u0442\u044c \u043a\u043e\u0440\u0435\u043a\u0442\u043d\u0443 \u0441\u0443\u043c\u0443 $CHPOK.", parent=self)
                return
            try:
                blk = self._execute_owner_action("mint",
                    recipient=mint_rcp_v.get().strip(),
                    amount=amt,
                )
                if blk is None:
                    return
                p2p = getattr(self.master, "swarm_p2p", None)
                if p2p is not None:
                    threading.Thread(target=p2p.broadcast_block, args=(blk,), daemon=True).start()
                self._refresh_live_views(force=True)
                messagebox.showinfo("BlackChpok Chain", f"\u2705 \u0412\u0438\u043f\u0443\u0449\u0435\u043d\u043e {amt:,.2f} $CHPOK (\u0411\u043b\u043e\u043a #{blk.index}) \u0456 \u0440\u043e\u0437\u0456\u0441\u043b\u0430\u043d\u043e \u0432 \u043c\u0435\u0440\u0435\u0436\u0443!", parent=self)
            except Exception as exc:
                messagebox.showerror("BlackChpok Chain", str(exc), parent=self)

        tk.Button(
            right_card, text="\u26cf \u0412\u0438\u043f\u0443\u0441\u0442\u0438\u0442\u0438 $CHPOK (Ed25519 + 2FA)",
            command=_mint_self, bg=theme.BTN_BG, fg=theme.BTN_FG, activebackground=theme.BTN_HOVER,
            font=("Segoe UI", 9, "bold"), relief="flat", padx=14, pady=8, cursor="hand2",
        ).pack(fill="x", padx=14, pady=(2, 12))



class GlobalOnChainChatDialog(tk.Toplevel):
    """Standalone Global Decentralized On-Chain Chat ($CHPOK) with search, auto-scroll & 1-click wallet copy."""

    def __init__(self, master: tk.Misc, node: swarm_mesh.GlobalNeuroMeshNode | None = None,
                 *, read_only: bool = False) -> None:
        super().__init__(master)
        self._service_read_only = read_only is True
        if node is None and getattr(master, "_chain_session_unavailable", False) is True:
            messagebox.showwarning("BlackChpok Chain", "Локальний вузол недоступний; інший процес може володіти реєстром.", parent=master)
            self.destroy()
            return
        self.node = node or getattr(master, "swarm_node", None) or swarm_mesh.GlobalNeuroMeshNode()
        self.title("BlackChpok Chain ($CHPOK) — Global On-Chain Chat")
        self.configure(bg=theme.BG)
        self.geometry("860x660")
        self.minsize(680, 500)
        if not self._service_read_only:
            self.transient(master)
        self._alive = True
        self._last_sig = None
        self._selected_sender = ""
        self.protocol("WM_DELETE_WINDOW", self._on_close)
        self.bind("<Escape>", lambda _e: self._on_close())
        self.withdraw()
        self._login_identity = self.node.chain.address
        self._chat_authorized = False
        self._chat_sync_verified = False
        self.master._global_chain_chat_win = self
        _start_vault_job(self, self.node.chain.sync_wallet_storage, self._finish_chat_login)

    def _finish_chat_login(self, ok, sync):
        if (not ok or not isinstance(sync, dict) or sync.get("connected") is not True
                or sync.get("wallet") != "SYNCED" or self.node.chain.address != self._login_identity):
            if getattr(self, "_alive", False):
                code = sync.get("wallet", "WALLET_SYNC_UNAVAILABLE") if isinstance(sync, dict) else "WALLET_SYNC_UNAVAILABLE"
                messagebox.showwarning("BlackChpok Chat", f"Wallet sync / Синхронізація: {code}. Keep your keys.", parent=self.master)
                self._on_close()
            return
        read_only = getattr(self, "_service_read_only", False)
        if read_only:
            self.deiconify()
        if not authorize_wallet_window(self if read_only else self.master, self.node.chain, "BlackChpok Chat 2FA"):
            self._on_close()
            return
        if not self._alive or self.node.chain.address != self._login_identity:
            return
        self._chat_authorized = True
        self._chat_sync_verified = True
        self.deiconify()
        self._build_ui()
        widgets.remember_window(self, "global_chat")
        self._tick_chat()

    def _on_close(self) -> None:
        self._alive = False
        self._chat_authorized = False
        if getattr(self.master, "_global_chain_chat_win", None) is self:
            self.master._global_chain_chat_win = None
        job = getattr(self, "_chat_poll_job", None)
        if job is not None:
            try:
                self.after_cancel(job)
            except tk.TclError:
                pass
        self.destroy()

    def _build_ui(self) -> None:
        left_h, right_h = crypto_ui.window_header(
            self, "Global On-Chain Chat", "BlackChpok Chain / $CHPOK", "chat")
        self.auth_lbl = tk.Label(left_h, text="● Checking Google Drive key sync...",
                                 bg=theme.BG_ALT, fg=theme.FG_DIM, font=theme.font(9))
        self.auth_lbl.pack(anchor="w", pady=(4, 0))
        self.bal_lbl = crypto_ui.status_pill(right_h, "", kind="success")
        self.bal_lbl.pack(anchor="e")

        self.fee_banner = tk.Label(
            self,
            text="Перевірка актуального тарифу…",
            bg=theme.BG_INPUT, fg=theme.FG_DIM, font=("Segoe UI", 9, "bold"), padx=14, pady=6, anchor="w",
        )
        self.fee_banner.pack(side="top", fill="x", padx=14, pady=(8, 6))

        tools_row = tk.Frame(self, bg=theme.BG)
        tools_row.pack(side="top", fill="x", padx=14, pady=(0, 6))

        tk.Label(tools_row, text="🔍 Пошук:", bg=theme.BG, fg=theme.FG_DIM, font=("Segoe UI", 8, "bold")).pack(side="left", padx=(0, 5))
        self.search_v = tk.StringVar()
        srch_e = tk.Entry(tools_row, textvariable=self.search_v, width=24, bg=theme.BG_CARD, fg=theme.FG_BRIGHT, insertbackground=theme.ACCENT, font=("Segoe UI", 9), relief="flat", highlightbackground=theme.BORDER_SOFT, highlightthickness=1)
        srch_e.pack(side="left", fill="x", expand=True, ipady=4)
        widgets.attach_edit_actions(srch_e)
        tk.Button(tools_row, text="✕", command=lambda: (self.search_v.set(""), self._refresh(force=True)), bg=theme.BG_INPUT, fg=theme.FG_DIM, relief="flat", padx=6, pady=1, cursor="hand2").pack(side="left", padx=(3, 8))
        self.search_v.trace_add("write", lambda *_a: self._refresh(force=True))

        self.autoscroll_v = tk.BooleanVar(value=True)
        tk.Checkbutton(tools_row, text="Автопрокрутка", variable=self.autoscroll_v, bg=theme.BG, fg=theme.ACCENT, selectcolor=theme.BG_CARD, activebackground=theme.BG, activeforeground=theme.ACCENT, font=("Segoe UI", 8, "bold")).pack(side="right", padx=(6, 0))

        def _copy_picked_sender():
            target_w = self._selected_sender or self.node.chain.address
            self.clipboard_clear()
            self.clipboard_append(target_w)
            self.copy_btn.configure(text=f"✓ {target_w[:12]}...", fg=theme.SUCCESS)
            self.after(1800, lambda: self.copy_btn.configure(text="📋 Гаманець", fg=theme.FG) if self.winfo_exists() else None)

        self.copy_btn = tk.Button(tools_row, text="📋 Гаманець", command=_copy_picked_sender, bg=theme.BG_INPUT, fg=theme.FG, relief="flat", font=("Segoe UI", 8, "bold"), padx=8, pady=2, cursor="hand2")
        self.copy_btn.pack(side="right")

        foot = tk.Frame(self, bg=theme.BG_ALT, padx=14, pady=10)
        foot.pack(side="bottom", fill="x")
        self.in_v = tk.StringVar()
        ent = tk.Entry(
            foot, textvariable=self.in_v, bg=theme.BG_CARD, fg=theme.FG_BRIGHT, insertbackground=theme.ACCENT,
            font=("Segoe UI", 10), relief="flat", highlightbackground=theme.BORDER_SOFT, highlightthickness=1,
        )
        ent.pack(side="left", fill="x", expand=True, padx=(0, 8), ipady=7)
        ent.focus_set()
        widgets.attach_edit_actions(ent)

        def _send(_ev=None) -> None:
            if getattr(self, "_service_read_only", False):
                return
            txt = self.in_v.get().strip()
            if not txt:
                return
            try:
                chain = self.node.chain
                if (not self._chat_authorized or not self._chat_sync_verified
                        or chain.address != self._login_identity):
                    raise PermissionError("Chat session is not verified")
                code = ""
                if (chain.is_2fa_confirmed() or chain.get_onchain_2fa_commitment()) and chain.get_2fa_settings().get("chat_require_2fa", False):
                    code = ask_2fa_numpad_dialog(self, chain, "Chat 2FA", "Підтвердьте повідомлення через 2FA:")
                    if not isinstance(code, str) or not re.fullmatch(r"[0-9]{6}", code):
                        return
                if not self._alive or not self._chat_authorized or chain.address != self._login_identity:
                    return
                blk = self.node.chain.post_chat_message(txt, totp_code=code)
                self.in_v.set("")
                p2p_eng = getattr(self.master, "swarm_p2p", None)
                if p2p_eng is not None:
                    threading.Thread(target=p2p_eng.broadcast_block, args=(blk,), daemon=True).start()
                self._refresh(force=True)
            except Exception as exc:
                messagebox.showwarning("BlackChpok Chat ($CHPOK)", str(exc), parent=self)

        if getattr(self, "_service_read_only", False):
            ent.configure(state="disabled")
            tk.Label(foot, text="Лише локальна історія / Local history only",
                     bg=theme.BG_ALT, fg=theme.WARN).pack(side="right")
        else:
            ent.bind("<Return>", _send)
            tk.Button(
                foot, text="↑ Надіслати", command=_send,
                bg=theme.BTN_BG, fg=theme.BTN_FG, activebackground=theme.BTN_HOVER, activeforeground=theme.BTN_FG,
                font=("Segoe UI", 9, "bold"), relief="flat", padx=16, pady=7, cursor="hand2",
            ).pack(side="right")

        box = tk.Frame(self, bg=theme.BG_CARD, highlightbackground=theme.BG_INPUT, highlightthickness=1)
        box.pack(side="top", fill="both", expand=True, padx=14, pady=(0, 8))
        ysb = ttk.Scrollbar(box, orient="vertical")
        self.feed_txt = tk.Text(
            box, bg=theme.BG, fg=theme.FG_BRIGHT, font=("Segoe UI", 10),
            wrap="word", relief="flat", padx=14, pady=12, yscrollcommand=ysb.set, state="disabled",
        )
        ysb.configure(command=self.feed_txt.yview)
        ysb.pack(side="right", fill="y")
        self.feed_txt.pack(side="left", fill="both", expand=True)
        widgets.attach_edit_actions(self.feed_txt, readonly=True)

        self.feed_txt.tag_configure("ts", foreground=theme.FG_FAINT, font=theme.font(9),
                                    spacing1=8)
        self.feed_txt.tag_configure("owner", foreground=theme.WARN, font=("Segoe UI", 9, "bold"))
        self.feed_txt.tag_configure("peer", foreground=theme.ACCENT, font=("Consolas", 9, "bold"))
        self.feed_txt.tag_configure("fee", foreground=theme.FG_DIM, font=("Consolas", 8))
        self.feed_txt.tag_configure("msg", foreground=theme.FG, font=theme.font(11),
                                    lmargin1=12, lmargin2=12, spacing1=4, spacing3=10)
        self.feed_txt.tag_configure("sys", foreground=theme.FG_DIM, font=theme.font(10),
                                    justify="center", spacing1=22, spacing3=12)

    def _refresh(self, force: bool = False) -> None:
        if not self._alive or not self.winfo_exists():
            return
        try:
            ch = self.node.chain
            short_w = f"{ch.address[:12]}..{ch.address[-6:]}"
            if self._chat_sync_verified:
                self.auth_lbl.configure(text=f"\u25cf Google Drive Keys Synced  \u00b7  {short_w}", fg=theme.SUCCESS)
            else:
                self.auth_lbl.configure(text=f"\u25cb Local Identity Key  \u00b7  {short_w}", fg=theme.WARN)
            amount = ch.balance(ch.address) if getattr(self, "_service_read_only", False) else ch.balance()
            self.bal_lbl.configure(text=f"\U0001f48e {amount:,.6f} $CHPOK")
            fee_now, mult_now, _burst = ch.get_chat_fee_quote()
            if mult_now > 1:
                self.fee_banner.configure(
                    text=f"\u26a0 \u0410\u041d\u0422\u0418\u0421\u041f\u0410\u041c (x{mult_now}): {fee_now:.7f} $CHPOK (\u0448\u0442\u0440\u0430\u0444\u0438 \u0439\u0434\u0443\u0442\u044c \u0432\u043b\u0430\u0441\u043d\u0438\u043a\u0443 \u00b7 \u0441\u043a\u0438\u0434\u0430\u043d\u043d\u044f \u0447\u0435\u0440\u0435\u0437 60\u0441)",
                    bg=theme.BG_ELEVATED, fg=theme.WARN,
                )
            else:
                self.fee_banner.configure(
                    text=f"\u2713 \u0422\u0430\u0440\u0438\u0444: {fee_now:.7f} $CHPOK (x1 \u0431\u0430\u0437\u043e\u0432\u0438\u0439 \u00b7 \u043f\u0440\u0438 \u0441\u043f\u0430\u043c\u0456 >3/\u0445\u0432 \u0442\u0430\u0440\u0438\u0444 \u0437\u0440\u043e\u0441\u0442\u0430\u0454 x2, x4, x8...)",
                    bg=theme.DIFF_ADD_BG, fg=theme.SUCCESS,
                )
            q = self.search_v.get().strip().lower()
            chat_blks = [b for b in ch.blocks if b.recipient == "CHPOK_GLOBAL_CHAT"]
            sig = (len(chat_blks), chat_blks[-1].block_hash if chat_blks else "", q)
            if force or self._last_sig != sig:
                self._last_sig = sig
                self.feed_txt.configure(state="normal")
                self.feed_txt.delete("1.0", "end")
                shown = 0
                import datetime as _dt
                for idx_m, b in enumerate(chat_blks[-250:]):
                    msg_body = str(b.gpu_fingerprint or "")
                    if msg_body.startswith("CHAT:"):
                        msg_body = msg_body[5:]
                    if q and q not in f"{b.sender} {msg_body}".lower():
                        continue
                    shown += 1
                    self._selected_sender = b.sender
                    ts_s = _dt.datetime.fromtimestamp(float(b.timestamp)).strftime("%H:%M:%S")
                    is_own = (b.sender == swarm_mesh.OWNER_TREASURY_ADDRESS)
                    role_s = "\U0001f451 OWNER" if is_own else f"{b.sender[:10]}..{b.sender[-6:]}"
                    tag_click = f"snd_{idx_m}"
                    self.feed_txt.tag_configure(tag_click, underline=True)
                    self.feed_txt.tag_bind(tag_click, "<Button-1>", lambda _e, addr_w=b.sender: (self.clipboard_clear(), self.clipboard_append(addr_w), self.copy_btn.configure(text=f"\u2713 {addr_w[:12]}...", fg=theme.SUCCESS)))
                    self.feed_txt.insert("end", f"[{ts_s}] ", "ts")
                    self.feed_txt.insert("end", f"{role_s}", ("owner" if is_own else "peer", tag_click))
                    self.feed_txt.insert("end", f"  \u00b7 {b.fee_treasury:.7f} $CHPOK  [\U0001f4cb]\n", ("fee", tag_click))
                    self.feed_txt.insert("end", f"{msg_body}\n\n", "msg")
                if shown == 0:
                    self.feed_txt.insert("end", "\U0001f4ac \u041f\u043e\u0432\u0456\u0434\u043e\u043c\u043b\u0435\u043d\u044c \u043f\u043e\u043a\u0438 \u043d\u0435\u043c\u0430\u0454 \u0430\u0431\u043e \u043d\u0456\u0447\u043e\u0433\u043e \u043d\u0435 \u0437\u043d\u0430\u0439\u0434\u0435\u043d\u043e \u0437\u0430 \u043f\u043e\u0448\u0443\u043a\u043e\u043c.\n", "sys")
                if self.autoscroll_v.get():
                    self.feed_txt.see("end")
                self.feed_txt.configure(state="disabled")
        except Exception:
            pass

    def _tick_chat(self) -> None:
        if not self._alive:
            return
        self._chat_poll_job = None
        self._refresh(force=False)
        _start_vault_job(self, self.node.chain.sync_wallet_storage, self._finish_chat_poll)
        if self._alive:
            self._chat_poll_job = self.after(1500, self._tick_chat)

    def _finish_chat_poll(self, ok, result):
        if not self._alive:
            return
        self._chat_sync_verified = (ok and isinstance(result, dict)
            and result.get("connected") is True and result.get("wallet") == "SYNCED"
            and self.node.chain.address == self._login_identity)
        if not self._chat_sync_verified:
            self._on_close()

