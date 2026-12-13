"""Embedded, read-only views of worker-supplied project file evidence.

This widget never reads files, hashes, runs tools or accepts a task. Its host
revalidates the selected artifact and fences asynchronous replies to the chat
and attempt that requested them. Drafts are proposals, never saved files.
"""
from __future__ import annotations

from itertools import islice
import tkinter as tk
from tkinter import ttk

from . import i18n, theme
from .project_results import FileArtifact, MAX_FILES

MAX_VISIBLE_FILES = 64
MAX_TEXT_BYTES = 128 * 1024
MAX_HIGHLIGHT_LINES = 600
_STATES = frozenset(("current", "stale", "missing", "unavailable"))
_ORIGINS = frozenset(("changed", "restored", "deleted", "unconfirmed"))
_CHECKS = frozenset(("passed", "failed", "unavailable", "not_checked"))
_TASK_STATES = {
    "очікує": "waiting", "pending": "waiting", "waiting": "waiting",
    "аналіз": "analyzing", "analyzing": "analyzing",
    "виконується": "running", "running": "running",
    "перевірка": "checking", "verifying": "checking", "checking": "checking",
    "готово": "done", "done": "done", "помилка": "failed", "failed": "failed",
    "пауза": "paused", "paused": "paused", "interrupted": "interrupted",
    "скасовано": "canceled", "cancelled": "canceled", "canceled": "canceled",
}


def bounded_text(value: str, limit: int = MAX_TEXT_BYTES) -> tuple[str, bool]:
    """Limit display allocation by UTF-8 bytes, including non-ASCII drafts."""
    if not isinstance(value, str):
        raise TypeError("Expected text supplied by the host")
    prefix = value[:limit]
    encoded = prefix.encode("utf-8", errors="replace")
    truncated = len(value) > len(prefix) or len(encoded) > limit
    return encoded[:limit].decode("utf-8", errors="ignore"), truncated


class ProjectResultsView(tk.Frame):
    """One bounded file list and inspector, hosted in the existing workspace.

    ``on_action(artifact, action)`` receives ``open``, ``diff`` or ``preview``.
    A stale row may request inspection, but only the host can authorize the
    action after checking current state. ``show_diff`` accepts prepared text;
    expensive comparisons, just like file IO, belong to the host worker.
    """

    def __init__(self, master, *, on_action=None, on_refresh=None):
        super().__init__(master, bg=theme.BG_CARD, bd=0)
        self.on_action = on_action
        self.on_refresh = on_refresh
        self._artifacts: tuple[FileArtifact, ...] = ()
        self._page = 0
        self._overflow = False
        self._backend_truncated = False
        self._selected_path = ""
        self._task_status = ""
        self._busy = False
        self._content = None
        self._content_signature = None
        self._status_source = ""
        self._status_key = ""
        self._status_values = {}
        self._title = tk.StringVar(master=self)
        self._count = tk.StringVar(master=self)
        self._outcome = tk.StringVar(master=self)
        self._provenance = tk.StringVar(master=self)
        self._status = tk.StringVar(master=self)
        self._content_title = tk.StringVar(master=self)
        self.columnconfigure(0, weight=1)
        self.rowconfigure(6, weight=1)

        head = tk.Frame(self, bg=theme.BG_CARD)
        head.grid(row=0, column=0, sticky="ew", padx=6, pady=(4, 2))
        head.columnconfigure(0, weight=1)
        tk.Label(head, textvariable=self._title, bg=theme.BG_CARD,
                 fg=theme.FG_BRIGHT, font=theme.font(9, "bold"), anchor="w").grid(
                     row=0, column=0, sticky="w")
        self.refresh_button = ttk.Button(head, command=self._refresh_requested)
        self.refresh_button.grid(row=0, column=1, sticky="e")
        self._summary_label = tk.Label(self, textvariable=self._count, width=1,
            bg=theme.BG_CARD, fg=theme.FG_DIM, font=theme.font(8), anchor="w", justify="left")
        self._summary_label.grid(row=1, column=0, sticky="ew", padx=6)
        self._outcome_label = tk.Label(self, textvariable=self._outcome, width=1,
            bg=theme.BG_CARD, fg=theme.FG_DIM, font=theme.font(8), anchor="w", justify="left")
        self._outcome_label.grid(row=2, column=0, sticky="ew", padx=6, pady=(0, 3))

        listing = tk.Frame(self, bg=theme.BG_CARD)
        listing.grid(row=3, column=0, sticky="ew", padx=6)
        listing.columnconfigure(0, weight=1)
        self.file_list = ttk.Treeview(listing, columns=("status",), show="tree headings",
                                     selectmode="browse", height=3, takefocus=True)
        self.file_list.column("#0", width=240, minwidth=100, stretch=True)
        self.file_list.column("status", width=150, minwidth=90, stretch=False)
        self.file_list.grid(row=0, column=0, sticky="nsew")
        list_scroll = ttk.Scrollbar(listing, orient="vertical", command=self.file_list.yview)
        list_scroll.grid(row=0, column=1, sticky="ns")
        self.file_list.configure(yscrollcommand=list_scroll.set)
        self.file_list.bind("<<TreeviewSelect>>", self._select_file, add="+")
        self.file_list.bind("<Return>", lambda event: self._request("preview"))
        self.file_list.bind("<Double-1>", lambda event: self._request("preview"))
        navigation = tk.Frame(listing, bg=theme.BG_CARD)
        navigation.grid(row=1, column=0, columnspan=2, sticky="ew")
        self.previous_button = ttk.Button(navigation, command=lambda: self._move_page(-1))
        self.next_button = ttk.Button(navigation, command=lambda: self._move_page(1))
        self.previous_button.pack(side="left", padx=(0, 4))
        self.next_button.pack(side="left")
        self.previous_button.bind("<Return>", lambda event: self._move_page(-1))
        self.next_button.bind("<Return>", lambda event: self._move_page(1))

        self._provenance_label = tk.Label(self, textvariable=self._provenance, width=1,
            bg=theme.BG_CARD, fg=theme.FG_DIM, font=theme.font(8), anchor="w", justify="left")
        self._provenance_label.grid(row=4, column=0, sticky="ew", padx=6, pady=3)
        actions = tk.Frame(self, bg=theme.BG_CARD)
        actions.grid(row=5, column=0, sticky="ew", padx=6, pady=(0, 3))
        self.buttons = {}
        for column, action in enumerate(("open", "diff", "preview")):
            button = ttk.Button(actions, command=lambda item=action: self._request(item))
            button.grid(row=0, column=column, padx=(0, 4), sticky="w")
            button.bind("<Return>", lambda event, item=action: self._request(item))
            self.buttons[action] = button
        self.refresh_button.bind("<Return>", lambda event: self._refresh_key())

        detail = tk.Frame(self, bg=theme.BG_CARD)
        detail.grid(row=6, column=0, sticky="nsew", padx=6, pady=(0, 4))
        detail.columnconfigure(0, weight=1)
        detail.rowconfigure(2, weight=1)
        self._status_label = tk.Label(detail, textvariable=self._status, width=1,
            bg=theme.BG_CARD, fg=theme.WARN, font=theme.font(8), anchor="w", justify="left")
        self._status_label.grid(row=0, column=0, columnspan=2, sticky="ew")
        self._content_label = tk.Label(detail, textvariable=self._content_title, width=1,
            bg=theme.BG_CARD, fg=theme.FG_BRIGHT, font=theme.font(8, "bold"), anchor="w", justify="left")
        self._content_label.grid(row=1, column=0, columnspan=2, sticky="ew", pady=(2, 3))
        self.content = tk.Text(detail, height=6, width=1, wrap="none", state="disabled",
            bg=theme.BG_EDITOR, fg=theme.FG, insertbackground=theme.FG,
            selectbackground=theme.ACCENT, font=("TkFixedFont", 9), takefocus=True,
            relief="flat", padx=6, pady=4, undo=False, exportselection=False)
        self.content.grid(row=2, column=0, sticky="nsew")
        text_scroll = ttk.Scrollbar(detail, orient="vertical", command=self.content.yview)
        text_scroll.grid(row=2, column=1, sticky="ns")
        xscroll = ttk.Scrollbar(detail, orient="horizontal", command=self.content.xview)
        xscroll.grid(row=3, column=0, sticky="ew")
        self.content.configure(yscrollcommand=text_scroll.set, xscrollcommand=xscroll.set)
        self.content.tag_configure("added", foreground=theme.SUCCESS)
        self.content.tag_configure("removed", foreground=theme.ERROR)
        self.content.tag_configure("hint", foreground=theme.FG_DIM)
        self.content.bind("<Tab>", self._focus_next)
        self.content.bind("<Shift-Tab>", self._focus_previous)
        # Windows Tk rejects the X11 keysym during window construction.
        if self.tk.call("tk", "windowingsystem") == "x11":
            self.content.bind("<ISO_Left_Tab>", self._focus_previous)
        self.bind("<Configure>", self._resize, add="+")
        self.bind("<Destroy>", self._destroyed, add="+")
        self._language_root = self.winfo_toplevel()
        self._language_binding = self._language_root.bind(
            i18n.LANGUAGE_CHANGED, self._language_changed, add="+")
        self._paint()

    @property
    def selected_artifact(self):
        return next((item for item in self._artifacts if item.path == self._selected_path), None)

    def _index_of(self, path):
        return next((index for index, item in enumerate(self._artifacts)
                     if item.path == path), None)

    def _page_bounds(self):
        start = self._page * MAX_VISIBLE_FILES
        return start, min(start + MAX_VISIBLE_FILES, len(self._artifacts))

    def _choose_index(self, index):
        path = self._artifacts[index].path
        if path != self._selected_path:
            self._selected_path = path
            self._content = None
            self._reset_status()
        page = index // MAX_VISIBLE_FILES
        if page != self._page:
            self._page = page
            self._paint()
        else:
            iid = f"file{index}"
            if self.file_list.selection() != (iid,):
                self.file_list.selection_set(iid)
            self.file_list.focus(iid)
            self.file_list.see(iid)
            self._paint_selection()
            self._paint_content()
            self._paint_status()

    def select_path(self, path):
        """Select an exact retained result, including on another page."""
        if self._busy:
            return False
        index = self._index_of(path)
        if index is None:
            return False
        self._choose_index(index)
        return True

    def _move_page(self, delta):
        start = (self._page + delta) * MAX_VISIBLE_FILES
        if not self._busy and 0 <= start < len(self._artifacts):
            self._choose_index(start)
        return "break"

    def set_results(self, artifacts, *, task_status="", truncated=False):
        previous = self.selected_artifact
        items = tuple(islice(iter(artifacts), MAX_FILES + 1))
        if any(not isinstance(item, FileArtifact) for item in items):
            raise TypeError("Expected immutable FileArtifact instances")
        self._overflow = len(items) > MAX_FILES
        self._backend_truncated = truncated is True
        self._artifacts = items[:MAX_FILES]
        self._task_status = str(task_status or "")
        index = self._index_of(self._selected_path)
        if index is None:
            self._selected_path = self._artifacts[0].path if self._artifacts else ""
            index = 0
        self._page = index // MAX_VISIBLE_FILES
        if previous != self.selected_artifact:
            self._reset_status()
            if self._content is not None and self._content[2] != "draft":
                self._content = None
        self._paint()

    def show_snapshot(self, artifacts, *, outcome="", truncated=False):
        self.set_results(artifacts, task_status=outcome, truncated=truncated)

    def show_text(self, text, *, title=""):
        self.show_content(title, text, kind="file")

    def show_diff(self, path, diff_text):
        self.show_content(path, diff_text, kind="diff")

    def show_draft(self, path, content):
        self.show_content(path, content, kind="draft")

    def show_content(self, title, text, *, kind="file"):
        if kind not in {"file", "diff", "draft"}:
            raise ValueError("Unsupported embedded content kind")
        body, truncated = bounded_text(text)
        title, _ = bounded_text(str(title or ""), 2048)
        self._content = (title, body, kind, truncated)
        self._reset_status()
        self._paint_content()
        self._paint_status()

    def clear_draft(self):
        if self._content is not None and self._content[2] == "draft":
            self._content = None
            self._paint_content()

    def show_status(self, message="", *, clear_content=False, message_id="", **values):
        self._status_source, _ = bounded_text(str(message or ""), 8192)
        self._status_key = str(message_id or "")
        self._status_values = dict(values)
        if clear_content and self._content is not None:
            self._content = None
            self._paint_content()
        self._paint_status()

    def set_busy(self, busy):
        self._busy = bool(busy)
        self._paint_buttons()
        self._paint_status()

    def clear(self):
        self._artifacts = ()
        self._page = 0
        self._overflow = False
        self._backend_truncated = False
        self._selected_path = self._task_status = ""
        self._reset_status()
        self._content = None
        self._busy = False
        self._paint()

    def _request(self, action):
        artifact = self.selected_artifact
        if self._busy or self.on_action is None or artifact is None:
            return "break"
        if artifact.state != "present" or artifact.status not in {"current", "stale"}:
            self.show_status(i18n.tr("result.action_unavailable"), clear_content=True)
            return "break"
        if action == "diff" and not self._has_diff(artifact):
            self.show_status(i18n.tr("result.diff_unavailable"), clear_content=True)
            return "break"
        self.on_action(artifact, action)
        return "break"

    def _refresh_requested(self):
        if self.on_refresh is not None and not self._busy:
            self.on_refresh()

    def _refresh_key(self):
        self._refresh_requested()
        return "break"

    def _select_file(self, event=None):
        selection = self.file_list.selection()
        if not selection:
            return
        if self._busy:
            # A queued Tk selection event must not retarget an in-flight reply.
            index = self._index_of(self._selected_path)
            if index is not None:
                iid = f"file{index}"
                if self.file_list.exists(iid) and selection != (iid,):
                    self.file_list.selection_set(iid)
                    self.file_list.focus(iid)
            return
        index = int(selection[0][4:])
        start, end = self._page_bounds()
        if start <= index < end:
            self._choose_index(index)

    def _paint(self):
        self._title.set(i18n.tr("result.title"))
        self.refresh_button.configure(text=i18n.tr("result.refresh"))
        self.file_list.heading("#0", text=i18n.tr("result.file"))
        self.file_list.heading("status", text=i18n.tr("result.freshness"))
        start, end = self._page_bounds()
        count = (i18n.tr("result.file_range", first=start + 1, last=end,
                         total=len(self._artifacts))
                 if len(self._artifacts) > MAX_VISIBLE_FILES else
                 i18n.tr("result.count", count=len(self._artifacts)))
        if self._overflow:
            count += "\n" + i18n.tr("result.truncated_files", count=MAX_FILES)
        if self._backend_truncated:
            count += "\n" + i18n.tr("result.latest_retained")
        self._count.set(count)
        if self._task_status:
            state = _TASK_STATES.get(self._task_status)
            label = (i18n.tr("studio.status." + state) if state else
                     i18n.tr("result.outcome." + self._task_status)
                     if self._task_status in {"replied", "result_ready", "partial", "blocked", "needs_input", "degraded"}
                     else i18n.tr("studio.status.unknown"))
            self._outcome.set(i18n.tr("result.task_status", status=label))
        else:
            self._outcome.set(i18n.tr("result.acceptance_separate"))
        children = self.file_list.get_children()
        if children:
            self.file_list.delete(*children)
        for index in range(start, end):
            artifact = self._artifacts[index]
            state = artifact.status if artifact.status in _STATES else "unavailable"
            self.file_list.insert("", "end", iid=f"file{index}", text=artifact.path,
                                  values=(i18n.tr("result.state." + state),))
            if artifact.path == self._selected_path:
                self.file_list.selection_set(f"file{index}")
                self.file_list.focus(f"file{index}")
                self.file_list.see(f"file{index}")
        self._paint_selection()
        self._paint_content()
        self._paint_status()

    def _paint_selection(self):
        artifact = self.selected_artifact
        if artifact is None:
            self._provenance.set(i18n.tr("result.empty"))
        else:
            origin = artifact.origin if artifact.origin in _ORIGINS else "unconfirmed"
            check = artifact.source_check if artifact.source_check in _CHECKS else "unavailable"
            state = artifact.status if artifact.status in _STATES else "unavailable"
            detail = "deleted" if state == "current" and artifact.state == "missing" else state
            self._provenance.set("\n".join((
                i18n.tr("result.path", path=artifact.path),
                i18n.tr("result.provenance", origin=i18n.tr("result.origin." + origin)),
                i18n.tr("result.source_check", status=i18n.tr("result.check." + check)),
                i18n.tr("result.detail." + detail),
            )))
        self._paint_buttons()

    def _paint_buttons(self):
        # Keep the request's provenance selected until its worker responds.
        # Chat/turn changes can still clear the whole view immediately.
        self.file_list.configure(selectmode="none" if self._busy else "browse")
        artifact = self.selected_artifact
        available = (not self._busy and self.on_action is not None and artifact is not None
                     and artifact.state == "present" and artifact.status in {"current", "stale"})
        for action, button in self.buttons.items():
            allowed = available and (action != "diff" or self._has_diff(artifact))
            button.configure(text=i18n.tr("result.action." + action),
                             state="normal" if allowed else "disabled")
        self.refresh_button.configure(state="normal" if self.on_refresh is not None and not self._busy else "disabled")
        start, end = self._page_bounds()
        self.previous_button.configure(text=i18n.tr("result.previous_files"),
            state="normal" if not self._busy and start > 0 else "disabled")
        self.next_button.configure(text=i18n.tr("result.next_files"),
            state="normal" if not self._busy and end < len(self._artifacts) else "disabled")

    @staticmethod
    def _has_diff(artifact):
        return artifact.before_state == "missing" or (
            artifact.before_state == "present" and bool(artifact.before_sha256))

    def _paint_status(self):
        if self._busy:
            message = i18n.tr("result.checking")
        elif self._status_key:
            message = i18n.tr(self._status_key, **self._status_values)
        else:
            message = i18n.translate_text(self._status_source)
        self._status.set(bounded_text(message, 8192)[0])

    def _reset_status(self):
        self._status_source = self._status_key = ""
        self._status_values = {}

    def _paint_content(self):
        signature = (self._content, i18n.get_lang())
        if signature == self._content_signature:
            return
        self._content_signature = signature
        position = self.content.yview()
        self.content.configure(state="normal")
        self.content.delete("1.0", "end")
        if self._content is None:
            self._content_title.set(i18n.tr("result.inspector"))
            self.content.insert("end", i18n.tr("result.select_hint"), "hint")
        else:
            title, body, kind, truncated = self._content
            self._content_title.set(i18n.tr("result.content." + kind, path=title))
            if kind == "draft":
                self.content.insert("end", i18n.tr("result.draft_note") + "\n\n", "hint")
            self.content.insert("end", body)
            if kind == "diff":
                # One bounded insert; never thousands of per-line Tk writes.
                for number, line in enumerate(islice(body.splitlines(), MAX_HIGHLIGHT_LINES), 1):
                    tag = "added" if line.startswith("+") and not line.startswith("+++") else (
                          "removed" if line.startswith("-") and not line.startswith("---") else "")
                    if tag:
                        self.content.tag_add(tag, f"{number}.0", f"{number}.end")
            if truncated:
                self.content.insert("end", "\n\n" + i18n.tr("result.truncated_text", count=MAX_TEXT_BYTES), "hint")
        self.content.configure(state="disabled")
        if self._content is not None and self._content[2] == "draft" and position[1] >= 0.99:
            self.content.see("end")
        else:
            self.content.yview_moveto(position[0])

    def _resize(self, event):
        if event.widget is self:
            width = max(80, event.width - 18)
            for label in (self._summary_label, self._outcome_label, self._provenance_label,
                          self._status_label, self._content_label):
                label.configure(wraplength=width)

    def _language_changed(self, event=None):
        self._paint()

    def _destroyed(self, event):
        if event.widget is self and self._language_binding:
            try:
                self._language_root.unbind(i18n.LANGUAGE_CHANGED, self._language_binding)
            except tk.TclError:
                pass
            finally:
                self._language_binding = None

    @staticmethod
    def _focus_next(event):
        event.widget.tk_focusNext().focus_set()
        return "break"

    @staticmethod
    def _focus_previous(event):
        event.widget.tk_focusPrev().focus_set()
        return "break"
