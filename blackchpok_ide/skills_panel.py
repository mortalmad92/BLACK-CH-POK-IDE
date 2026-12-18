"""Панель «Скіли»: перелік інструкцій агента з теки .agents/skills.

Скіл можна ввімкнути (його інструкція потрапить у системний промпт),
поставити як задачу в чергу або надіслати в чат одним натисканням.
"""

from __future__ import annotations

import tkinter as tk
from pathlib import Path
from typing import Callable, Optional

from . import skills as skills_module, theme, widgets, i18n
from . import guardian_quarantine
from .config import app_data_dir


class SkillsPanel(tk.Frame):
    """Список скілів робочої теки."""

    def __init__(
        self,
        master: tk.Misc,
        fonts: theme.Theme,
        book: skills_module.SkillBook,
        *,
        on_status: Optional[Callable[[str], None]] = None,
        on_use: Optional[Callable[[skills_module.Skill], None]] = None,
        on_queue: Optional[Callable[[skills_module.Skill], None]] = None,
        on_open_file: Optional[Callable[[Path], None]] = None,
    ) -> None:
        super().__init__(master, bg=theme.BG_ALT, bd=0, highlightthickness=0)
        self.fonts = fonts
        self.book = book
        self.on_status = on_status
        self.on_use = on_use
        self.on_queue = on_queue
        self.on_open_file = on_open_file
        self._npm_audit_running = False
        self._build()
        # Відкладений перший refresh: читання теки скілів — це файловий
        # обхід, і в конструкторі він додає час до запуску вікна. Панель
        # усе одно не видно, поки користувач не перемкне розділ.
        self.after(0, self.refresh)

    # ── побудова ───────────────────────────────────────────────────────────
    def _build(self) -> None:
        self.columnconfigure(0, weight=1)
        self.rowconfigure(2, weight=1)

        head = tk.Frame(self, bg=theme.BG_ALT)
        head.grid(row=0, column=0, sticky="ew", padx=(12, 8), pady=(10, 2))
        head.columnconfigure(1, weight=1)

        tk.Label(head, text="СКІЛИ АГЕНТА", bg=theme.BG_ALT, fg=theme.FG_FAINT,
                 font=theme.font(8, "bold")).grid(row=0, column=0, sticky="w")
        self.count_label = tk.Label(head, text="", bg=theme.BG_ALT, fg=theme.FG_FAINT,
                                    font=theme.font(8), anchor="e")
        self.count_label.grid(row=0, column=1, sticky="e")

        actions = tk.Frame(self, bg=theme.BG_ALT)
        actions.grid(row=1, column=0, sticky="ew", padx=(8, 4), pady=(2, 6))
        widgets.Chip(actions, "＋ Новий скіл", self.create, font=theme.font(8)).pack(
            side="left", padx=(0, 4))
        widgets.Chip(actions, "⟳ Оновити", self.reload, font=theme.font(8)).pack(side="left")

        self.scroll = widgets.ScrollFrame(self, bg=theme.BG_ALT)
        self.scroll.grid(row=2, column=0, sticky="nsew", padx=(8, 4), pady=(0, 6))
        self.list_host = self.scroll.inner

        self.hint = tk.Label(
            self, text="Скіл — це тека .agents/skills/<назва>/SKILL.md з інструкцією для агента.",
            bg=theme.BG_ALT, fg=theme.FG_FAINT, font=theme.font(8), justify="left",
            wraplength=260,
        )
        self.hint.grid(row=3, column=0, sticky="ew", padx=(12, 8), pady=(0, 10))
        widgets.Chip(actions, i18n.tr("guardian.import_zip"), self._import_skill_zip,
                     font=theme.font(8)).pack(side="left", padx=(4, 0))
        widgets.Chip(self, i18n.tr("guardian.center"), self._show_guardian_center,
                     font=theme.font(8)).grid(row=7, column=0, sticky="w", padx=12, pady=(0, 8))
        widgets.Chip(self, i18n.tr("guardian.npm_audit"), self._audit_npm,
                     font=theme.font(8)).grid(row=4, column=0, sticky="w", padx=12, pady=(0, 8))
        widgets.Chip(self, i18n.tr("guardian.npm_installed_audit"),
                     lambda: self._audit_npm(verify_installed=True),
                     font=theme.font(8)).grid(row=5, column=0, sticky="w", padx=12, pady=(0, 8))
        widgets.Chip(self, i18n.tr("guardian.npm_install"),
                     lambda: self._audit_npm(install=True),
                     font=theme.font(8)).grid(row=6, column=0, sticky="w", padx=12, pady=(0, 8))

    # ── дії ────────────────────────────────────────────────────────────────
    def _import_skill_zip(self) -> None:
        from tkinter import filedialog, messagebox
        from .guardian_skill_import import import_zip
        from .guardian_launch import record_block
        import zipfile
        source = filedialog.askopenfilename(parent=self, title=i18n.tr("guardian.import_zip"),
                                            filetypes=[("ZIP", "*.zip")])
        if not source:
            return
        if not messagebox.askyesno("Guardian", i18n.tr("guardian.import_confirm"), parent=self):
            return
        try:
            import_zip(self.book.root, Path(source))
        except (OSError, ValueError, RuntimeError, zipfile.BadZipFile, NotImplementedError):
            record_block("skill-import", ("skill-import-blocked",))
            messagebox.showwarning("Guardian", i18n.tr("guardian.import_blocked"), parent=self)
        else:
            self.book.reload()
            self.refresh()
            self._notify(i18n.tr("guardian.import_done"))

    def _show_guardian_center(self) -> None:
        from datetime import datetime
        from .guardian_launch import recent_blocks
        dialog = tk.Toplevel(self)
        dialog.title(i18n.tr("guardian.center"))
        dialog.transient(self.winfo_toplevel())
        dialog.geometry("650x440")
        tk.Label(dialog, text=i18n.tr("guardian.center_notice"), wraplength=600,
                 justify="left").pack(fill="x", padx=12, pady=8)
        area = tk.Text(dialog, wrap="word")
        area.pack(fill="both", expand=True, padx=12, pady=8)

        def refresh():
            area.configure(state="normal")
            area.delete("1.0", "end")
            events = recent_blocks()
            if not events:
                area.insert("end", i18n.tr("guardian.center_empty"))
            for timestamp, surface, findings in reversed(events):
                area.insert("end", datetime.fromtimestamp(timestamp).isoformat(timespec="seconds")
                            + " | " + surface + " | " + ", ".join(findings) + "\n")
            area.configure(state="disabled")

        tk.Button(dialog, text=i18n.tr("guardian.center_refresh"), command=refresh).pack(pady=8)
        refresh()

    def _audit_npm(self, *, verify_installed: bool = False, install: bool = False) -> None:
        from tkinter import messagebox
        from queue import Empty, Queue
        from threading import Thread
        from . import guardian_npm_artifacts
        if self._npm_audit_running:
            return
        root = self.book.root.resolve()
        confirm = ("guardian.npm_install_confirm" if install else
                   "guardian.npm_installed_confirm" if verify_installed else "guardian.npm_audit_confirm")
        if not messagebox.askyesno("Guardian", i18n.tr(confirm), parent=self):
            return
        self._npm_audit_running = True
        results = Queue(maxsize=1)
        self._notify(i18n.tr("guardian.npm_install_running" if install else "guardian.npm_audit_running"))

        def worker():
            try:
                if install:
                    from .guardian_npm_install import install as install_locked
                    result = install_locked(root)
                else:
                    result = guardian_npm_artifacts.audit(root, verify_installed=verify_installed)
            except Exception:
                result = guardian_npm_artifacts.AuditResult(False, 0, 0, "npm-audit-unavailable")
            results.put_nowait(result)

        def poll():
            try:
                result = results.get_nowait()
            except Empty:
                self.after(250, poll)
                return
            self._npm_audit_running = False
            if self.book.root.resolve() != root:
                self._notify(i18n.tr("guardian.npm_audit_stale"))
                return
            key = ("guardian.npm_install_done" if install else
                   "guardian.npm_installed_done" if verify_installed else "guardian.npm_audit_done") if result.ok else "guardian.npm_audit_blocked"
            self._notify(i18n.tr(key, checked=result.checked, total=result.total, reason=result.reason))

        Thread(target=worker, daemon=True, name="guardian-npm-audit").start()
        self.after(250, poll)

    def reload(self) -> None:
        self.book.reload()
        self.refresh()
        self._notify(f"Скілів знайдено: {len(self.book.skills)}")

    def create(self) -> None:
        from tkinter import simpledialog

        name = simpledialog.askstring("Новий скіл", "Назва скіла (латиницею або українською):",
                                      parent=self)
        if not name:
            return
        description = simpledialog.askstring("Новий скіл", "Коли застосовувати (коротко):",
                                            parent=self) or ""
        try:
            path = skills_module.create_skill(self.book.root, name, description)
        except OSError as exc:
            self._notify(f"Не вдалось створити скіл: {exc}")
            return
        self.book.reload()
        self.refresh()
        self._notify(f"Створено скіл: {path.parent.name}")
        if self.on_open_file:
            self.on_open_file(path)

    def _review(self, skill: skills_module.Skill) -> bool:
        fresh = self.book.get(skill.name)
        if fresh is None or fresh.digest != skill.digest or fresh.path != skill.path:
            self._notify(i18n.tr("guardian.skill_changed"))
            self.refresh()
            return False
        if self.book.is_approved(fresh):
            return True
        # Display the exact scanned document. No model or workspace setting
        # can accept this dialog; changing the file invalidates the decision.
        dialog = tk.Toplevel(self)
        dialog.title(i18n.tr("guardian.review_title"))
        dialog.transient(self.winfo_toplevel())
        dialog.geometry("760x560")
        tk.Label(dialog, text=i18n.tr("guardian.review_notice"),
                 wraplength=700, justify="left").pack(fill="x", padx=12, pady=8)
        tk.Label(dialog, text="SHA-256: " + fresh.digest).pack(fill="x", padx=12)
        inspection_only = fresh.protection == "native-inspection-only"
        if inspection_only:
            tk.Label(dialog, text="Guardian Native · native scan unavailable / власний сканер недоступний. "
                     "Optional local text reference only; no file or tool effects. / Лише локальна текстова довідка, без файлових дій та запуску інструментів.",
                     wraplength=700, justify="left").pack(fill="x", padx=12, pady=4)
        area = tk.Frame(dialog)
        area.pack(fill="both", expand=True, padx=12, pady=8)
        scroll = tk.Scrollbar(area)
        scroll.pack(side="right", fill="y")
        preview = tk.Text(area, wrap="word", yscrollcommand=scroll.set)
        preview.pack(side="left", fill="both", expand=True)
        scroll.configure(command=preview.yview)
        preview.insert("1.0", fresh.review_text)
        preview.configure(state="disabled")
        accepted = {"value": False}

        def approve():
            accepted["value"] = (self.book.approve_native_reference(fresh) if inspection_only
                                 else self.book.approve_reviewed(fresh))
            dialog.destroy()

        actions = tk.Frame(dialog)
        actions.pack(fill="x", padx=12, pady=8)
        if inspection_only:
            tk.Button(actions, text="Local text only / Локальна довідка", command=approve).pack(side="right")
        else:
            tk.Button(actions, text=i18n.tr("guardian.approve_session"), command=approve).pack(side="right")
        tk.Button(actions, text=i18n.tr("guardian.reject"), command=dialog.destroy).pack(side="right", padx=8)
        dialog.protocol("WM_DELETE_WINDOW", dialog.destroy)
        dialog.bind("<Escape>", lambda _event: dialog.destroy())
        dialog.grab_set()
        self.wait_window(dialog)
        self.refresh()
        if not accepted["value"]:
            self._notify(i18n.tr("guardian.skill_not_approved"))
        return accepted["value"]

    def _invoke_reviewed(self, skill: skills_module.Skill, callback) -> None:
        if callback and self._review(skill):
            fresh = self.book.get_approved(skill.name)
            if fresh is not None and fresh.digest == skill.digest and fresh.path == skill.path:
                callback(fresh)

    def _toggle(self, skill: skills_module.Skill) -> None:
        fresh = self.book.get(skill.name)
        if fresh is None:
            self.refresh()
            return
        if self.book.is_approved(fresh):
            self.book.toggle(fresh.name, False)
        else:
            self._review(skill)
        self.refresh()

    def _notify(self, text: str) -> None:
        if self.on_status:
            self.on_status(text)

    def _skill_menu(self, skill: skills_module.Skill, event) -> None:
        items: list[tuple[str, Optional[Callable[[], None]]]] = [
            ("Надіслати в чат", lambda: self._invoke_reviewed(skill, self.on_use)),
            ("Додати в чергу", lambda: self._invoke_reviewed(skill, self.on_queue)),
            ("", None),
            ("Увімкнути/вимкнути", lambda: self._toggle(skill)),
            ("Відкрити SKILL.md", lambda: self.on_open_file and skill.path and self.on_open_file(skill.path)),
            ("Відкрити теку", lambda: self._open_folder(skill)),
        ]
        widgets.context_menu(self, items, event)

    def _open_folder(self, skill: skills_module.Skill) -> None:
        if not skill.path:
            return
        import subprocess

        try:
            subprocess.Popen(["explorer", "/select,", str(skill.path)])
        except OSError as exc:
            self._notify(f"Не вдалось відкрити теку: {exc}")

    # ── малювання ──────────────────────────────────────────────────────────
    def refresh(self) -> None:
        for child in self.list_host.winfo_children():
            child.destroy()
        skills = self.book.skills
        active = len([s for s in skills if s.enabled])
        self.count_label.configure(text=f"{len(skills)} · увімкнено {active}")
        if self.book.blocked:
            tk.Label(self.list_host, text=i18n.tr("guardian.blocked_bundles", count=len(self.book.blocked)),
                     bg=theme.BG_ALT, fg=theme.FG_DIM, wraplength=250,
                     justify="left").pack(anchor="w", padx=6, pady=6)
            for entry in self.book.blocked:
                card = tk.Frame(self.list_host, bg=theme.BG_CARD)
                card.pack(fill="x", padx=2, pady=2)
                tk.Label(card, text=str(entry.parent), bg=theme.BG_CARD, fg=theme.FG,
                         wraplength=250, justify="left").pack(anchor="w", padx=6, pady=2)
                widgets.Chip(card, i18n.tr("guardian.quarantine_action"),
                             lambda path=entry: self._relocate_blocked(path),
                             font=theme.font(8)).pack(anchor="w", padx=6, pady=2)
        if not skills:
            tk.Label(self.list_host, text="Скілів не знайдено.", bg=theme.BG_ALT, fg=theme.FG_FAINT,
                     font=theme.font(9)).pack(anchor="w", padx=6, pady=10)
            return
        for skill in skills:
            self._skill_card(skill)

    def _relocate_blocked(self, entry: Path) -> None:
        from tkinter import messagebox
        if not messagebox.askyesno(i18n.tr("guardian.quarantine_title"),
                                   i18n.tr("guardian.quarantine_confirm", path=str(entry.parent)),
                                   parent=self):
            return
        try:
            record = guardian_quarantine.relocate_blocked(self.book.root, entry, profile=app_data_dir())
        except (OSError, ValueError, RuntimeError):
            self._notify(i18n.tr("guardian.quarantine_failed"))
        else:
            self._notify(i18n.tr("guardian.quarantine_saved", path=str(record)))
        self.book.reload()
        self.refresh()

    def _skill_card(self, skill: skills_module.Skill) -> None:
        card = tk.Frame(self.list_host, bg=theme.BG_CARD, bd=0, highlightthickness=1,
                        highlightbackground=theme.ACCENT_SOFT if skill.enabled else theme.BORDER)
        card.pack(fill="x", padx=2, pady=(0, 4))
        card.columnconfigure(1, weight=1)

        mark = tk.Label(card, text="✓" if skill.enabled else "○", bg=theme.BG_CARD,
                        fg=theme.SUCCESS if skill.enabled else theme.FG_FAINT,
                        font=theme.font(10), cursor="hand2")
        mark.grid(row=0, column=0, padx=(8, 6), pady=(6, 0), sticky="n")
        mark.bind("<Button-1>", lambda _e: self._toggle(skill))

        title = tk.Label(card, text=skill.name, bg=theme.BG_CARD,
                         fg=theme.FG_BRIGHT if skill.enabled else theme.FG,
                         font=theme.font(9, "bold"), anchor="w")
        title.grid(row=0, column=1, sticky="ew", pady=(6, 0))

        description = tk.Label(card, text=skill.preview(180), bg=theme.BG_CARD, fg=theme.FG_DIM,
                               font=theme.font(8), justify="left", anchor="w", wraplength=250)
        description.grid(row=1, column=1, sticky="ew", pady=(1, 2))

        buttons = tk.Frame(card, bg=theme.BG_CARD)
        buttons.grid(row=2, column=1, sticky="w", pady=(0, 6))
        widgets.Chip(buttons, "У чат", lambda: self._invoke_reviewed(skill, self.on_use),
                     font=theme.font(8)).pack(side="left", padx=(0, 4))
        widgets.Chip(buttons, "У чергу", lambda: self._invoke_reviewed(skill, self.on_queue),
                     font=theme.font(8)).pack(side="left")

        for widget in (card, title, description):
            widget.bind("<Button-3>", lambda e, s=skill: self._skill_menu(s, e))
            widget.bind("<Double-1>", lambda _e, s=skill: self._invoke_reviewed(s, self.on_use))
