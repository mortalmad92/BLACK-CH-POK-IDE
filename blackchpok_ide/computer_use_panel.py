"""User-only grant, status and stop surface for Desktop Control."""
from __future__ import annotations

import threading
import tkinter as tk
from tkinter import ttk, messagebox

from . import i18n, secrets
from .computer_use_windows import choices


class ComputerPanel(tk.Toplevel):
    def __init__(self, host, session):
        super().__init__(host)
        self.host = host
        self.session = session
        self._choices = []
        self._target_label = ""
        self._refreshing = False
        self._closed = False
        self.title(i18n.tr("computer.title"))
        self.geometry("650x460")
        self.attributes("-topmost", True)
        self.protocol("WM_DELETE_WINDOW", self.close)
        self.bind("<Escape>", lambda _event: self.stop())
        ttk.Label(self, text=i18n.tr("computer.intro"), wraplength=600,
                  justify="left").pack(fill="x", padx=12, pady=10)
        self.list = tk.Listbox(self, exportselection=False, height=8)
        self.list.pack(fill="both", expand=True, padx=12)
        row = ttk.Frame(self)
        row.pack(fill="x", padx=12, pady=8)
        self.refresh_button = ttk.Button(row, text=i18n.tr("computer.refresh"), command=self.refresh)
        self.refresh_button.pack(side="left")
        self.grant_button = ttk.Button(row, text=i18n.tr("computer.grant"), command=self.grant)
        self.grant_button.pack(side="left", padx=6)
        ttk.Button(row, text=i18n.tr("computer.stop"), command=self.stop).pack(side="right")
        self.state = ttk.Label(self, wraplength=600)
        self.state.pack(fill="x", padx=12)
        ttk.Label(self, text=i18n.tr("computer.journal")).pack(anchor="w", padx=12, pady=(8,0))
        self.log = tk.Text(self, height=6, state="disabled")
        self.log.pack(fill="x", padx=12, pady=(2,10))
        self._last_log = None
        self._request_id = 0
        ttk.Label(self, text=i18n.tr("computer.task")).pack(anchor="w", padx=12)
        self.task = tk.Text(self, height=4, wrap="word")
        self.task.pack(fill="x", padx=12)
        self.run_button = ttk.Button(self, text=i18n.tr("computer.run"), command=self.run_task)
        self.run_button.pack(anchor="e", padx=12, pady=4)
        self.result = tk.Text(self, height=5, wrap="word", state="disabled")
        self.result.pack(fill="both", expand=True, padx=12, pady=(0, 10))
        self.geometry("720x690")
        self.refresh()
        self.poll()

    def refresh(self):
        if self._refreshing or self.session.status()["state"] != "stopped":
            return
        self._refreshing = True
        def work():
            try:
                items = choices()
            except Exception:
                items = []
            self.host._ui_call(self._show_choices, items)
        threading.Thread(target=work, daemon=True).start()

    def _show_choices(self, items):
        if self._closed:
            return
        self._refreshing = False
        self._choices = items
        self.list.delete(0, "end")
        for choice in items:
            label = secrets.redact(choice.title).replace("\r", " ").replace("\n", " ")
            self.list.insert("end", choice.executable + " | " + label)

    def grant(self):
        if self._closed or self.host._agent_working() or self.host.agent.busy:
            messagebox.showinfo(i18n.tr("computer.title"), i18n.tr("computer.busy"), parent=self)
            return
        selected = self.list.curselection()
        if self._refreshing or not selected:
            messagebox.showinfo(i18n.tr("computer.title"), i18n.tr("computer.select"), parent=self)
            return
        choice = self._choices[selected[0]]
        if not messagebox.askyesno(i18n.tr("computer.review"),
                i18n.tr("computer.grant_prompt") + "\n\n" +
                choice.executable + " | " + secrets.redact(choice.title),
                default=messagebox.NO, icon=messagebox.WARNING, parent=self):
            return
        try:
            lease = self.session.begin_grant()
            self._target_label = choice.executable + " | " + self.session._safe_label(choice.title)
        except Exception:
            messagebox.showwarning(i18n.tr("computer.title"), i18n.tr("computer.unavailable"), parent=self)
            return
        def activate():
            try:
                self.session.activate(lease, choice)
            except Exception:
                self.host._ui_call(self._failed)
        threading.Thread(target=activate, daemon=True).start()

    def _failed(self):
        if not self._closed:
            messagebox.showwarning(i18n.tr("computer.title"), i18n.tr("computer.unavailable"), parent=self)

    def run_task(self):
        if self._closed or self.session.status()["state"] != "active" or self.host.agent.busy:
            return
        text = self.task.get("1.0", "end-1c").strip()
        if not text:
            return
        self._request_id += 1
        request_id = self._request_id
        def notify(kind, message):
            self.host._ui_call(self._show_result, request_id, kind, message)
        if self.host.agent.start_desktop(text, notify):
            self.task.delete("1.0", "end")
            self._show_result(request_id, "status", i18n.tr("computer.turn_active"))
        else:
            self._show_result(request_id, "unconfirmed", i18n.tr("computer.unavailable"))

    def _show_result(self, request_id, kind, message):
        if self._closed or request_id != self._request_id:
            return
        # Plain text only, not Markdown, links, ordinary transcript or activity logs.
        self.result.configure(state="normal")
        self.result.delete("1.0", "end")
        self.result.insert("1.0", str(message)[:2000])
        self.result.configure(state="disabled")

    def stop(self):
        self.session.stop()
        if getattr(self.host.agent, "_desktop_turn", False) and self.host.agent.busy:
            self.host.agent.cancel()

    def poll(self):
        if self._closed:
            return
        status = self.session.status()
        state = status["state"]
        if state == "stopped" and status["busy"]:
            label = i18n.tr("computer.finishing")
        else:
            label = i18n.tr("computer." + state)
        if state == "stopped" and not status["busy"]:
            self._target_label = ""
        if status.get("protection") == "restricted":
            label += "\nGuardian Native restricted · native scan unavailable / власний сканер недоступний"
        if self._target_label:
            label += "\n" + self._target_label
        self.state.configure(text=label)
        agent_busy = self.host.agent.busy or self.host._agent_working()
        can_grant = state == "stopped" and not status["busy"] and not self._refreshing and not agent_busy
        can_run = state == "active" and not status["busy"] and not agent_busy
        self.run_button.configure(state="normal" if can_run else "disabled")
        self.task.configure(state="normal" if can_run else "disabled")
        self.list.configure(state="normal" if can_grant else "disabled")
        self.grant_button.configure(state="normal" if can_grant else "disabled")
        self.refresh_button.configure(state="normal" if can_grant else "disabled")
        rows = self.session.journal()[-16:]
        if rows != self._last_log:
            self.log.configure(state="normal")
            self.log.delete("1.0", "end")
            self.log.insert("1.0", "\n".join(f"{stamp} | {action} | {result}" for stamp, action, result in rows))
            self.log.configure(state="disabled")
            self._last_log = rows
        self.after(200, self.poll)

    def close(self):
        self._closed = True
        self.stop()
        self.destroy()
