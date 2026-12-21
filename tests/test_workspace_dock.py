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
        self.addCleanup(self._destroy_test_root)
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
                                  _studio_shown=False, _focus_mode=False,
                                  _bottom_height=220, _sash_after=Mock(),
                                  _highlight_workspace=Mock())
        self.ui._place_bottom = lambda show: BlackChpokIDE._place_bottom(self.ui, show)
        self.ui._set_dock_maximized = lambda enabled: BlackChpokIDE._set_dock_maximized(self.ui, enabled)
        self.page = page

    def _destroy_test_root(self):
        # Cancel the scheduled Tcl scripts without deleting their Python
        # commands through the wrong widget. Each owner deletes its own
        # registered commands during destroy().
        for job in self.root.tk.splitlist(self.root.tk.call("after", "info")):
            self.root.tk.call("after", "cancel", job)
        self.root.destroy()

    def test_verified_delta_updates_only_clean_editor_and_marks_counts(self):
        from blackchpok_ide import theme
        from blackchpok_ide.editor import CodeEditor
        from blackchpok_ide.file_evidence import editor_delta
        editor = CodeEditor(self.root, theme.Theme(self.root), "fixture.txt")
        before = "old\nkeep\nremove\nlast\n"
        after = "new\nkeep\nlast\nadded\n"
        editor.set_text(before)
        editor.text.mark_set("insert", "2.1")
        delta = editor_delta(before, after)
        self.assertTrue(editor.apply_agent_delta(delta))
        self.assertEqual(editor.get_text(), after)
        self.assertFalse(editor.modified)
        self.assertFalse(editor.text.edit_modified())
        self.assertEqual(editor.text.index("insert"), "2.1")
        self.assertEqual(editor._agent_delta_summary, (2, 2))
        self.assertTrue(editor.text.tag_ranges("agent_patch_hl"))
        self.assertIn("±1", editor.gutter.get("1.0", "end"))
        self.assertIn("−3", editor.gutter.get("1.0", "end"))
        editor.text.insert("end-1c", "local edit")
        dirty = editor.get_text()
        self.assertFalse(editor.apply_agent_delta(editor_delta(after, "other\n")))
        self.assertEqual(editor.get_text(), dirty)

    def test_verified_editor_callback_rejects_replaced_tab(self):
        from pathlib import Path
        from blackchpok_ide.file_evidence import editor_delta
        ticket, old_editor, new_editor = object(), object(), object()
        key = ("workspace", "fixture.py")
        tabs = SimpleNamespace(by_path=Mock(return_value=new_editor),
                               present_verified_delta=Mock())
        host = SimpleNamespace(_editor_delta_latest={key: ticket},
                               _editor_delta_running=1, tabs=tabs,
                               _project_result_scope_current=Mock(return_value=True),
                               _drain_editor_delta_pending=Mock())
        BlackChpokIDE._present_verified_editor_delta(
            host, {}, key, ticket, Path("fixture.py"), old_editor, editor_delta("a", "b"))
        tabs.present_verified_delta.assert_not_called()
        self.assertEqual(host._editor_delta_running, 0)
        host._drain_editor_delta_pending.assert_called_once()

    def test_slow_chat_events_yield_to_tk_and_preserve_fifo(self):
        import queue
        from unittest.mock import patch
        from blackchpok_ide.chat_panel import ChatPanel

        panel = Mock()
        events = queue.Queue()
        for value in (1, 2):
            events.put(value)
        panel.runner.events = events
        with patch("blackchpok_ide.chat_panel.time.monotonic", side_effect=[0, 0.015]):
            ChatPanel._poll_events(panel)
        panel._handle_event.assert_called_once_with(1)
        panel.after.assert_called_once_with(1, panel._poll_events)
        self.assertEqual(events.get_nowait(), 2)

    def test_timer_cleanup_preserves_child_owned_tcl_commands(self):
        child = tk.Toplevel(self.root)
        job = child.after(60000, lambda: self.fail("Unexpected timer execution"))
        script = self.root.tk.splitlist(self.root.tk.call("after", "info", job))[0]
        self.root.tk.call("after", "cancel", job)
        self.assertTrue(self.root.tk.call("info", "commands", script))
        child.destroy()
        self.assertFalse(self.root.tk.call("info", "commands", script))

    def test_startup_layout_callback_uses_real_theme_roles(self):
        ui = self.ui
        ui._apply_sash_positions = Mock()
        BlackChpokIDE._restore_user_panel_layout(ui)
        ui._apply_sash_positions.assert_called_once()

    def test_chat_is_left_after_every_workspace_transition(self):
        ui = self.ui
        for name in ("conversation_host", "centre", "preview_host", "context_host"):
            setattr(ui, name, tk.Frame(ui.h_split))
        ui._browser_focused = False
        ui._chat_shown = ui._preview_shown = ui._context_shown = True
        for with_centre in (True, False, True):
            BlackChpokIDE._reorder_panes(ui, with_centre=with_centre)
            self.assertEqual(ui.h_split.panes()[0], str(ui.conversation_host))
        ui._chat_shown = False
        BlackChpokIDE._reorder_panes(ui, with_centre=True)
        self.assertNotIn(str(ui.conversation_host), ui.h_split.panes())
        ui._chat_shown = True
        BlackChpokIDE._reorder_panes(ui, with_centre=True)
        self.assertEqual(ui.h_split.panes()[0], str(ui.conversation_host))

    def test_live_studio_route_preserves_chat_and_context_without_new_pane(self):
        ui = self.ui
        for name in ("conversation_host", "centre", "preview_host", "context_host"):
            setattr(ui, name, tk.Frame(ui.h_split))
        ui._browser_focused = False
        ui._chat_shown = ui._context_shown = True
        ui._preview_shown = False
        ui._view = "workspace"
        ui.chat = Mock()
        ui._reorder_panes = lambda **kw: BlackChpokIDE._reorder_panes(ui, **kw)
        ui._reorder_panes(with_centre=True)
        original = ui.h_split.panes()
        BlackChpokIDE.open_live_studio(ui)
        self.assertEqual(ui.h_split.panes(), original)
        self.assertFalse(ui._studio_shown)
        self.assertFalse(hasattr(ui, "live_studio"))
        ui.chat._scroll_to_end.assert_called_once_with()

    def test_code_studio_is_read_only_and_chat_scoped(self):
        from blackchpok_ide import theme, i18n
        from blackchpok_ide.live_studio import LiveStudio
        from blackchpok_ide.codemesh_session import MeshSession
        from blackchpok_ide.codemesh_coordinator import MeshCoordinator
        from unittest.mock import patch
        theme.Theme(self.root)
        active = ["a"]
        panel = LiveStudio(self.root, queue=SimpleNamespace(tasks=[], paused=False),
                           chat_id_provider=lambda: active[0], on_close=Mock())
        panel.pack(fill="both", expand=True)
        self.root.deiconify()
        self.root.update()
        session = MeshSession(object.__new__(MeshCoordinator))
        session._publish("pieces_verified", dict(total=3, counts={"verified": 3}))
        panel.attach_session(session, chat_id="a")
        panel._source.set("mixed")
        for lang in ("uk", "en"):
            with patch.object(i18n, "_CURRENT_LANG", lang):
                panel._language_changed()
                panel.refresh()
                self.assertIn("3 / 3", panel._summary.get())
                self.assertIn(i18n.tr("studio.code_verified"), panel._detail.get())
                self.assertEqual(panel._cost.get(), "")
                self.assertEqual(len(panel.canvas.find_all()), 1)
        active[0] = "b"
        panel.refresh()
        self.assertNotIn("3 / 3", panel._summary.get())
        self.assertEqual(panel._source.get(), "local")
        self.assertIsNone(session._thread)

    def test_live_studio_bilingual_and_chat_scoped(self):
        from blackchpok_ide import theme, i18n, queue_engine as q
        from blackchpok_ide.live_studio import LiveStudio
        from blackchpok_ide.codemesh_session import MeshSession
        from blackchpok_ide.codemesh_mixed_coordinator import MixedCoordinator
        from unittest.mock import patch
        theme.Theme(self.root)
        active = ["fixture-a"]
        queue = SimpleNamespace(tasks=[
            q.QueueTask("local fixture", chat_id="fixture-a", status=q.DONE),
            q.QueueTask("other fixture", chat_id="fixture-b", status=q.FAILED),
        ], paused=False)
        panel = LiveStudio(self.root, queue=queue,
            chat_id_provider=lambda: active[0], on_close=Mock())
        panel.pack(fill="both", expand=True)
        self.root.deiconify()
        self.root.update()
        session = MeshSession(object.__new__(MixedCoordinator))
        session._publish("waiting", {
            "studio_nodes": ((1, "image_generate", "leased", 1, ()),),
            "quote_committed_micro": 100,
            "quote_remaining_micro": 200,
        })
        panel.attach_session(session, chat_id="fixture-a")
        with patch.object(i18n, "_CURRENT_LANG", "en"):
            panel._language_changed()
            panel._source.set("mixed")
            panel.refresh()
            self.assertIn("TESTNET", panel._detail.get())
            self.assertEqual(panel._labels["close"].get(), "Collapse")
            labels = [panel.canvas.itemcget(item, "text")
                      for item in panel.canvas.find_all()
                      if panel.canvas.type(item) == "text"]
            self.assertTrue(any("Image generation" in label for label in labels))
            active[0] = "fixture-b"
            panel.refresh()
            self.assertEqual(panel._source.get(), "local")
            self.assertEqual(str(panel._remote.cget("state")), "disabled")
            self.assertNotIn("TESTNET", panel._detail.get())
            self.assertEqual(panel._cost.get(), "")
            self.assertIn("Failed: 1", panel._summary.get())
        with patch.object(i18n, "_CURRENT_LANG", "uk"):
            panel._language_changed()
            self.assertEqual(panel._labels["close"].get(), "Згорнути")
            self.assertIn("Помилки: 1", panel._summary.get())
        panel.destroy()

    def test_live_studio_cached_recovery_survives_retry_and_language_switch(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import patch
        from blackchpok_ide import theme, i18n, queue_engine as q
        from blackchpok_ide.live_studio import LiveStudio

        theme.Theme(self.root)
        with TemporaryDirectory() as temp:
            queue = q.TaskQueue(Path(temp) / "queue.json")
            task = queue.add("private fixture", chat_id="one")
            task.status = q.PAUSED
            task.recovery_required = True
            task.operation_summary = {"status": "available", "pending": 1, "confirmed": 3, "uncertain": 2}
            other = queue.add("other fixture", chat_id="two")
            active = ["one"]
            self.assertTrue(queue.retry(task.id))
            panel = LiveStudio(self.root, queue=queue, chat_id_provider=lambda: active[0], on_close=Mock())
            panel.pack(fill="both", expand=True)
            self.root.deiconify()
            self.root.update()

            def graph_text():
                return "\n".join(panel.canvas.itemcget(item, "text")
                                 for item in panel.canvas.find_all() if panel.canvas.type(item) == "text")

            with patch.object(i18n, "_CURRENT_LANG", "uk"), patch.object(i18n, "_persist_language"):
                i18n.register_window(self.root)
                for lang in ("en", "uk"):
                    i18n.set_lang(lang)
                    self.root.update()
                    with patch("sqlite3.connect", side_effect=AssertionError("UI must not open SQLite")):
                        panel.refresh()
                    text = graph_text()
                    self.assertIn(i18n.tr("operations.recovery_required"), text)
                    self.assertIn(i18n.tr("operations.compact", pending=1, confirmed=3, uncertain=2), text)
                    self.assertEqual(float(panel._progress.cget("value")), 0)
                    self.assertIs(panel.winfo_toplevel(), self.root)
                    rectangles = [panel.canvas.coords(item) for item in panel.canvas.find_all()
                                  if panel.canvas.type(item) == "rectangle"]
                    for item in panel.canvas.find_all():
                        if panel.canvas.type(item) == "text":
                            x1, y1, x2, y2 = panel.canvas.bbox(item)
                            self.assertTrue(any(left <= x1 and top <= y1 and right >= x2 and bottom >= y2
                                                for left, top, right, bottom in rectangles))
                task.operation_summary = {"status": "unavailable", "confirmed": 3}
                panel.refresh()
                self.assertIn(i18n.tr("operations.unavailable"), graph_text())
                self.assertNotIn(i18n.tr("operations.compact", pending=1, confirmed=3, uncertain=2), graph_text())
                active[0] = other.chat_id
                panel.refresh()
                self.assertNotIn(i18n.tr("operations.recovery_required"), graph_text())
                self.assertNotIn(i18n.tr("operations.unavailable"), graph_text())
            panel.destroy()

    def test_live_studio_viewport_is_scoped_to_current_chat(self):
        from blackchpok_ide import theme, queue_engine as q
        from blackchpok_ide.live_studio import LiveStudio
        theme.Theme(self.root)
        active = ["fixture-a"]
        queue = SimpleNamespace(tasks=[
            SimpleNamespace(id=f"{chat}-{i}", chat_id=chat, status=q.DONE,
                            depends_on=[], attempts=1)
            for chat in ("fixture-a", "fixture-b") for i in range(24)
        ], paused=False)
        panel = LiveStudio(self.root, queue=queue,
            chat_id_provider=lambda: active[0], on_close=Mock())
        panel.pack(fill="both", expand=True)
        self.root.geometry("700x420")
        self.root.deiconify()
        self.root.update()
        panel.canvas.yview_moveto(0.8)
        self.assertGreater(panel.canvas.yview()[0], 0)
        before = panel.canvas.yview()[0]
        panel.refresh()
        self.assertEqual(panel.canvas.yview()[0], before)
        active[0] = "fixture-b"  # identical projection, different owner
        panel.refresh()
        self.assertEqual(panel.canvas.yview()[0], 0)
        panel.destroy()

    def test_live_studio_empty_reason_and_owner_failure_are_honest(self):
        from blackchpok_ide import theme, i18n
        from blackchpok_ide.live_studio import LiveStudio
        from blackchpok_ide.live_studio_state import MAX_SCAN
        from unittest.mock import patch
        theme.Theme(self.root)
        owner = Mock(return_value="")
        queue = SimpleNamespace(tasks=[], paused=False)
        panel = LiveStudio(self.root, queue=queue,
            chat_id_provider=owner, on_close=Mock())
        panel.pack(fill="both", expand=True)
        self.root.geometry("700x420")
        self.root.deiconify()
        self.root.update()
        def graph_text():
            items = panel.canvas.find_all()
            self.assertEqual(len(items), 1)
            return panel.canvas.itemcget(items[0], "text")
        for lang in ("uk", "en"):
            with patch.object(i18n, "_CURRENT_LANG", lang):
                owner.return_value = ""
                panel._language_changed()
                self.assertEqual(graph_text(), i18n.tr("studio.session.no_chat"))
                owner.return_value = "fixture-a"
                queue.tasks = []
                panel.refresh()
                self.assertEqual(graph_text(), i18n.tr("studio.empty"))
                queue.tasks = [None] * (MAX_SCAN + 1)
                panel.refresh()
                self.assertEqual(graph_text(), i18n.tr("studio.session.limit"))
                self.assertEqual(panel._summary.get(), i18n.tr("studio.unknown_total"))
        # Simulate an owner lookup failure after a previously available selector.
        panel._remote.configure(state="normal")
        panel._source.set("mixed")
        panel._cost.set("stale fixture")
        owner.side_effect = ValueError("synthetic owner unavailable")
        panel.refresh()
        self.assertEqual(graph_text(), i18n.tr("studio.error_detail"))
        self.assertEqual(panel._cost.get(), "")
        self.assertEqual(str(panel._remote.cget("state")), "disabled")
        self.assertEqual(panel._source.get(), "local")
        owner.side_effect = None
        queue.tasks = []
        panel.refresh()
        self.assertEqual(graph_text(), i18n.tr("studio.empty"))
        panel.destroy()

    def test_live_studio_reports_session_error_and_cancel_confirmation(self):
        from blackchpok_ide import theme, i18n
        from blackchpok_ide.live_studio import LiveStudio
        from blackchpok_ide.codemesh_session import MeshSession
        from blackchpok_ide.codemesh_mixed_coordinator import MixedCoordinator
        from unittest.mock import patch
        theme.Theme(self.root)
        panel = LiveStudio(self.root,
            queue=SimpleNamespace(tasks=[], paused=False),
            chat_id_provider=lambda: "fixture", on_close=Mock())
        panel.pack(fill="both", expand=True)
        self.root.deiconify()
        self.root.update()
        session = MeshSession(object.__new__(MixedCoordinator))
        panel.attach_session(session, chat_id="fixture")
        panel._source.set("mixed")
        for lang in ("uk", "en"):
            with patch.object(i18n, "_CURRENT_LANG", lang):
                session._publish("error")
                panel._language_changed()
                self.assertIn(i18n.tr("studio.session.error"), panel._detail.get())
                self.assertEqual(panel._summary.get(), i18n.tr("studio.unknown_total"))
                self.assertEqual(panel._cost.get(), "")
                session._publish("canceled", {
                    "studio_nodes": ((1, "code", "canceled", 1, ()),),
                    "remote_cancel_unconfirmed": 2,
                })
                panel.refresh()
                self.assertIn(i18n.tr("studio.remote_cancel_count", count=2),
                              panel._detail.get())
                session._publish("canceled", {
                    "studio_nodes": ((1, "code", "canceled", 1, ()),),
                })
                panel.refresh()
                self.assertIn(i18n.tr("studio.remote_cancel_unknown"), panel._detail.get())
        panel.destroy()

    def test_live_studio_projection_failure_keeps_polling_and_recovers(self):
        from blackchpok_ide import theme, i18n
        from blackchpok_ide.live_studio import LiveStudio
        from blackchpok_ide.codemesh_session import MeshSession
        from blackchpok_ide.codemesh_mixed_coordinator import MixedCoordinator
        from unittest.mock import patch
        theme.Theme(self.root)
        owner = Mock(return_value="fixture")
        panel = LiveStudio(self.root,
            queue=SimpleNamespace(tasks=[], paused=False),
            chat_id_provider=owner, on_close=Mock())
        panel.pack(fill="both", expand=True)
        self.root.deiconify()
        self.root.update()
        session = MeshSession(object.__new__(MixedCoordinator))
        session._publish("waiting", {
            "studio_nodes": ((1, "code", "leased", 1, ()),),
            "quote_committed_micro": 100, "quote_remaining_micro": 200,
        })
        panel.attach_session(session, chat_id="fixture")
        panel._source.set("mixed")
        panel.refresh()
        self.assertTrue(panel._cost.get())
        with patch.object(i18n, "_CURRENT_LANG", "en"), \
                patch.object(session, "snapshot", side_effect=RuntimeError("synthetic private failure")), \
                patch.object(panel, "_draw", wraps=panel._draw) as draw:
            panel._schedule()
            self.assertIsNotNone(panel._timer)
            self.assertEqual(panel._summary.get(), i18n.tr("studio.error"))
            self.assertEqual(panel._cost.get(), "")
            self.assertEqual(panel._source.get(), "mixed")
            self.assertEqual(len(panel.canvas.find_all()), 1)
            panel._schedule()
            draw.assert_called_once()
            with patch.object(i18n, "_CURRENT_LANG", "uk"):
                panel._language_changed()
                self.assertEqual(panel._summary.get(), i18n.tr("studio.error"))
                self.assertEqual(draw.call_count, 2)
        panel._schedule()
        self.assertTrue(panel._cost.get())
        self.assertEqual(panel._source.get(), "mixed")
        owner.side_effect = RuntimeError("synthetic owner failure")
        panel._schedule()
        self.assertIsNotNone(panel._timer)
        self.assertEqual(panel._cost.get(), "")
        self.assertEqual(str(panel._remote.cget("state")), "disabled")
        self.assertEqual(panel._source.get(), "local")
        owner.side_effect = None
        panel._schedule()
        self.assertEqual(str(panel._remote.cget("state")), "normal")
        self.assertEqual(panel._summary.get(), i18n.tr("studio.summary",
            label=i18n.tr("studio.status.done"), done=0, total=0, active=0, failed=0))
        panel.destroy()

    def test_preview_presets_use_real_cdp_and_do_not_fake_success(self):
        from blackchpok_ide.live_preview import LivePreviewPanel
        session = Mock()
        session.set_viewport.return_value = True
        session.clear_viewport.return_value = True
        view = SimpleNamespace(debug_port=9222, ensure_cdp=Mock(return_value=session))
        ui = SimpleNamespace(inner=SimpleNamespace(view=view), _note=Mock(),
                             _viewport_mode="desktop", _vp_btns={})
        LivePreviewPanel.set_viewport_mode(ui, "mobile")
        session.set_viewport.assert_called_once_with(390, 844, mobile=False)
        self.assertEqual(ui._viewport_mode, "mobile")
        session.set_viewport.return_value = False
        LivePreviewPanel.set_viewport_mode(ui, "tablet")
        self.assertEqual(ui._viewport_mode, "mobile")
        LivePreviewPanel.set_viewport_mode(ui, "desktop")
        session.clear_viewport.assert_called_once_with()
        self.assertEqual(ui._viewport_mode, "desktop")

    def test_mcp_restart_does_not_report_premature_success(self):
        from blackchpok_ide.mcp_panel import McpPanel
        ui = SimpleNamespace(on_restart=Mock(), _notify=Mock(), refresh=Mock())
        McpPanel.restart(ui)
        ui.on_restart.assert_called_once_with()
        ui._notify.assert_not_called()
        ui.on_restart = None
        McpPanel.restart(ui)
        ui._notify.assert_called_once()

    def test_workspace_mcp_panel_delegates_to_review_controller(self):
        from blackchpok_ide.mcp_panel import McpPanel
        ui = SimpleNamespace(on_restart=Mock(), _notify=Mock(), _loading=False,
                             manager=Mock())
        McpPanel.load_from_workspace(ui)
        ui.on_restart.assert_called_once_with()
        ui.manager.start_all.assert_not_called()
        ui.on_restart = None
        McpPanel.load_from_workspace(ui)
        ui._notify.assert_called_once()

    def test_mcp_catalog_expands_all_tools_and_survives_refresh(self):
        from blackchpok_ide import theme
        from blackchpok_ide.mcp_panel import McpPanel
        from blackchpok_ide.widgets import HoverLabel
        manager = Mock()
        manager.status = {"test-server": "працює"}
        tools = [{"name": f"tool_{i}", "description": ""} for i in range(20)]
        manager.tool_catalog.return_value = tools
        manager.get.return_value = SimpleNamespace(tools=tools)
        restart = Mock()
        panel = McpPanel(self.root, theme.Theme(self.root), manager,
                         lambda: None, on_restart=restart)
        panel.pack(fill="both", expand=True)
        panel.refresh()
        self.root.deiconify()
        self.root.update()
        self.assertIn("20", panel.summary.cget("text"))
        card = panel.host.winfo_children()[0]
        toggle = next(w for w in card.winfo_children() if isinstance(w, HoverLabel))
        self.assertIn("(20)", toggle.cget("text"))
        toggle.invoke()
        self.root.update()
        self.assertIn("test-server", panel._expanded_servers)
        detail = next(w for w in card.winfo_children() if isinstance(w, tk.Frame))
        self.assertEqual(len(detail.winfo_children()), 20)
        self.assertTrue(detail.winfo_ismapped())
        panel.refresh()
        self.root.update()
        card = panel.host.winfo_children()[0]
        detail = next(w for w in card.winfo_children() if isinstance(w, tk.Frame))
        self.assertTrue(detail.winfo_ismapped())
        panel._set_loading(True)
        panel.restart_btn.invoke()
        panel.load_btn.invoke()
        restart.assert_not_called()
        self.assertEqual(str(panel.load_btn.cget("state")), "disabled")
        panel._set_loading(False)
        panel.restart_btn.invoke()
        restart.assert_called_once_with()

    def test_neuromesh_maintenance_and_results_survive_refresh(self):
        from blackchpok_ide import theme, i18n
        from blackchpok_ide.neuromesh_panel import NeuromeshPanel
        from unittest.mock import patch
        locale = patch.object(i18n, "_CURRENT_LANG", "uk")
        locale.start()
        self.addCleanup(locale.stop)
        opened = Mock()
        with patch.object(NeuromeshPanel, "refresh"):
            panel = NeuromeshPanel(self.root, theme.Theme(self.root), lambda: None,
                                   on_open_memory=opened)
        panel.pack(fill="both", expand=True)
        self.root.deiconify()
        self.root.update()
        self.assertFalse(panel.maintenance_host.winfo_ismapped())
        panel.maintenance_btn.invoke()
        self.root.update()
        self.assertTrue(panel.maintenance_host.winfo_ismapped())
        self.assertEqual(len(panel.maintenance_buttons), 7)
        panel.maintenance_btn.invoke()
        self.root.update()
        self.assertFalse(panel.maintenance_host.winfo_ismapped())
        memory = {"id": "memory-id", "kind": "fact", "content": "found", "confidence": 1}
        panel._apply_hits({"hits": [{"memory": memory, "explanation": "match"}]})
        self.root.update()
        self.assertTrue(panel._results_mode)
        panel._apply_status({"recent": [{"id": "recent-id", "content": "recent"}]})
        self.assertIn("1", panel.results_title.cget("text"))
        card = next(w for w in panel.list_host.winfo_children() if isinstance(w, tk.Frame))
        heading = card.winfo_children()[0]
        self.assertIn("ory-id", heading.cget("text"))
        heading.event_generate("<ButtonRelease-1>")
        self.root.update()
        opened.assert_called_once_with("memory-id")
        panel.recent_btn.invoke()
        self.assertFalse(panel._results_mode)
        self.assertEqual(panel.results_title.cget("text"), "Останні спогади")

    def test_neuromesh_restore_requires_local_confirmation_and_same_service(self):
        from queue import Queue
        from unittest.mock import patch
        from blackchpok_ide.neuromesh_panel import NeuromeshPanel
        service = Mock()
        service.restore.return_value = True
        host = SimpleNamespace(service=service, _maintenance_busy=False,
                               _message=Mock(), _queue=Queue(),
                               _launch_maintenance=Mock(side_effect=lambda work, name: work()))
        with patch("blackchpok_ide.neuromesh_panel.filedialog.askopenfilename",
                   return_value="fixture.db"), \
             patch("blackchpok_ide.neuromesh_panel.messagebox.askyesno",
                   return_value=False) as confirm:
            NeuromeshPanel.run_restore(host)
            service.restore.assert_not_called()
            self.assertEqual(confirm.call_args.kwargs["default"], "no")
            confirm.return_value = True
            NeuromeshPanel.run_restore(host)
            service.restore.assert_called_once_with("fixture.db")
        service.restore.reset_mock()
        def change_service(*args, **kwargs):
            host.service = Mock()
            return True
        with patch("blackchpok_ide.neuromesh_panel.filedialog.askopenfilename",
                   return_value="fixture.db"), \
             patch("blackchpok_ide.neuromesh_panel.messagebox.askyesno",
                   side_effect=change_service):
            NeuromeshPanel.run_restore(host)
        service.restore.assert_not_called()

    def test_neuromesh_maintenance_admission_and_completion(self):
        from queue import Queue
        from unittest.mock import patch
        from blackchpok_ide.neuromesh_panel import NeuromeshPanel
        host = SimpleNamespace(_maintenance_busy=False, _message=Mock(),
                               _queue=Queue(), _schedule_pump=Mock())
        task = Mock()
        with patch("blackchpok_ide.neuromesh_panel.threading.Thread") as thread:
            self.assertTrue(NeuromeshPanel._launch_maintenance(host, task, "fixture"))
            self.assertFalse(NeuromeshPanel._launch_maintenance(host, task, "fixture"))
            thread.assert_called_once()
            thread.call_args.kwargs["target"]()
            task.assert_called_once_with()
            self.assertEqual(host._queue.get_nowait(), ("maintenance_done", None))
        self.assertTrue(host._maintenance_busy)

    def test_memory_project_never_falls_back_to_process_directory(self):
        from blackchpok_ide.neuromesh_panel import NeuromeshPanel
        ui = SimpleNamespace(_root_provider=lambda: None)
        self.assertIsNone(NeuromeshPanel._project_root(ui))

    def test_ui_audit_checks_bindings_without_invoking_actions(self):
        from blackchpok_ide import ui_diagnostics
        action = Mock()
        button = tk.Button(self.root, command=action)
        findings = ui_diagnostics.audit_action_bindings(self.root)
        self.assertIn((True, str(button)), findings)
        action.assert_not_called()

    def test_header_menu_text_is_undecorated_and_fully_visible(self):
        from tkinter import font as tkfont
        from unittest.mock import patch
        from blackchpok_ide import header_bar, theme
        self.root.geometry("1920x800")
        on_menu, on_agent, on_model = Mock(), Mock(), Mock()
        fonts = theme.Theme(self.root)
        with patch.object(header_bar.HeaderBar, "_refresh_internet_async"):
            header = header_bar.HeaderBar(
                self.root, fonts, on_command=Mock(), on_menu=on_menu,
                on_palette=Mock(), on_project_menu=Mock(),
                on_model_menu=on_model, on_agent_menu=on_agent,
                on_git_menu=Mock(), on_more_menu=Mock())
            header.pack(fill="x")
            self.root.deiconify()
            self.root.update()
            header._refresh_header_layout()
            self.root.update()
            for key in ("cat_file", "cat_edit", "cat_view", "cat_mode",
                        "agent", "cat_tools", "model", "cat_help", "project"):
                button = header._buttons[key]
                actual = tkfont.Font(root=self.root, font=button.cget("font"))
                self.assertFalse(actual.actual("overstrike"), key)
                self.assertFalse(actual.actual("underline"), key)
                # Tk versions may return either an empty index or -1
                # when no individual character is underlined.
                underline = str(button.cget("underline"))
                self.assertIn(underline, ("", "-1"), key)
                self.assertTrue(button.winfo_viewable(), key)
                self.assertGreaterEqual(button.winfo_height(), actual.metrics("linespace"), key)
                self.assertGreaterEqual(button.winfo_width(), button.winfo_reqwidth(), key)
            header._buttons["cat_file"].invoke()
            header._buttons["agent"].invoke()
            header._buttons["model"].invoke()
            self.root.update()
            on_menu.assert_called_once_with("cat_file", header._buttons["cat_file"])
            on_agent.assert_called_once_with(header._buttons["agent"])
            on_model.assert_called_once_with(header._buttons["model"])

    def test_reference_workspace_toolbar_spans_sidebar_and_editor(self):
        """The toolbar stays independent of the resizable work panes."""
        self.root.geometry("1920x800")
        outer = tk.Frame(self.root)
        outer.pack(fill="both", expand=True)
        outer.columnconfigure(1, weight=1)
        outer.rowconfigure(2, weight=1)
        ui = SimpleNamespace(outer=outer)
        for name in ("show_side", "show_bottom", "open_settings",
                     "toggle_sidebar", "toggle_theme", "font_smaller",
                     "font_bigger", "cycle_ui_scale", "apply_profile",
                     "toggle_browser_focus", "open_model_hub", "toggle_terminal",
                     "open_project_search", "confirm_reset_layout",
                     "toggle_dock_maximized", "toggle_bottom", "toggle_context",
                     "toggle_chat", "toggle_preview"):
            setattr(ui, name, Mock())
        BlackChpokIDE._build_activity_rail(ui, outer)
        split = ttk.PanedWindow(outer, orient="horizontal")
        split.grid(row=2, column=1, sticky="nsew")
        sidebar, editor = tk.Frame(split, width=250), tk.Frame(split)
        split.add(sidebar, weight=0)
        split.add(editor, weight=1)
        BlackChpokIDE._build_workspace_bar(ui)
        self.root.deiconify()
        self.root.update()
        surface = ui.workspace_bar.master
        self.assertIs(surface.master, outer)
        self.assertEqual(int(surface.grid_info()["columnspan"]), 2)
        self.assertEqual(int(surface.grid_info()["row"]), 1)
        self.assertEqual(int(ui.activity_rail.grid_info()["row"]), 2)
        self.assertTrue(ui.nav_head.winfo_viewable())
        for button in ui._workspace_buttons.values():
            self.assertTrue(button.winfo_viewable())
        ui._workspace_buttons["models"].invoke()
        ui._activity_buttons["tasks"].invoke()
        ui.open_model_hub.assert_called_once_with()
        ui.show_bottom.assert_called_once_with("tasks")
        split.forget(sidebar)
        self.root.update()
        self.assertTrue(ui.nav_head.winfo_viewable())
        self.assertEqual(surface.winfo_width(), outer.winfo_width())

    def test_dark_ttk_surfaces_use_palette_instead_of_light_bevels(self):
        from blackchpok_ide import theme
        fonts = theme.Theme(self.root)
        fonts.apply()
        theme.apply_modern_ttk_2026(self.root)
        style = ttk.Style(self.root)
        self.assertEqual(style.lookup("TNotebook.Tab", "lightcolor", ("selected",)), theme.BG_ACTIVE)
        self.assertEqual(style.lookup("Treeview.Heading", "darkcolor"), theme.BG_CARD)
        self.assertEqual(style.lookup("Treeview", "bordercolor"), theme.BORDER)
        self.assertEqual(style.lookup("Vertical.TScrollbar", "troughcolor"), theme.BG_EDITOR)
        self.assertEqual(style.lookup("TEntry", "bordercolor", ("focus",)), theme.ACCENT)

    def test_header_groups_reflow_without_overlap_or_duplicate_controls(self):
        from blackchpok_ide.header_bar import HeaderBar
        from blackchpok_ide import ui_diagnostics
        self.root.deiconify()
        host = tk.Frame(self.root, height=52)
        host.pack(fill="x")
        host.grid_propagate(False)
        host.pack_propagate(False)
        widths = (640, 100, 320, 600)
        groups = tuple(tk.Frame(host, width=w, height=42) for w in widths)
        for i, group in enumerate(groups):
            group.grid(row=0, column=i)
        divider = tk.Frame(host)
        divider.grid(row=0, column=4)
        host._header_groups = groups
        host._header_divider = divider
        host._header_layout_signature = None
        for width in (1020, 1280, 1920, 3440, 1020):
            self.root.geometry(f"{width}x640")
            self.root.update()
            HeaderBar._layout_header(host, host.winfo_width())
            self.root.update()
            self.assertEqual(tuple(host._header_groups), groups)
            self.assertTrue(all(group.winfo_ismapped() for group in groups))
            findings = ui_diagnostics.audit_header_geometry(host)
            self.assertEqual(len(findings), 10)
            self.assertTrue(all(ok for ok, _ in findings), findings)
        # A deliberately overlapping pair must be reported, not ignored.
        groups[1].place(x=groups[0].winfo_x(), y=groups[0].winfo_y())
        self.root.update()
        self.assertTrue(any(not ok and "non-overlap" in detail
                            for ok, detail in ui_diagnostics.audit_header_geometry(host)))

    def test_inline_activity_is_owned_by_message_and_reuses_one_widget(self):
        from blackchpok_ide import theme
        from blackchpok_ide.chat_panel import ChatPanel
        from blackchpok_ide.chat_activity_view import project_activity

        theme.Theme(self.root)
        content = tk.Frame(self.root)
        content.pack(fill="x")
        card = SimpleNamespace(content=content)
        first = project_activity([{"name": "read_file", "ok": None}])
        second = project_activity([{"name": "read_file", "ok": True}])
        ChatPanel._show_inline_activity(None, card, first)
        ribbon = card._inline_activity_ribbon
        self.assertIs(ribbon.master.master, content)
        ChatPanel._show_inline_activity(None, card, second)
        self.assertIs(card._inline_activity_ribbon, ribbon)
        self.assertEqual(len(content.winfo_children()), 1)
        self.assertEqual(ribbon._view, second)
        content.destroy()
        self.assertTrue(ribbon._closed)

    def test_activity_ribbon_preserves_tk_root_lookup_and_language_events(self):
        from unittest.mock import patch
        from blackchpok_ide import i18n, theme
        from blackchpok_ide.chat_activity_ribbon import ActivityRibbon
        from blackchpok_ide.chat_activity_view import project_activity

        theme.Theme(self.root)
        host = tk.Frame(self.root)
        host.pack()
        ribbon = ActivityRibbon(host)
        ribbon.grid()
        self.root.deiconify()
        with patch.object(i18n, "_CURRENT_LANG", "uk"), patch.object(i18n, "_persist_language"):
            i18n.register_window(self.root)
            ribbon.show_view(project_activity([{"name": "write_file", "ok": True,
                                                "source_check": "failed"}]))
            self.root.update()
            self.assertIs(ribbon._root(), self.root)
            self.assertIs(ribbon.nametowidget(str(ribbon.canvas)), ribbon.canvas)
            self.assertIn(ribbon.canvas, ribbon.winfo_children())
            for lang in ("en", "uk"):
                i18n.set_lang(lang)
                self.root.update()
                expected = i18n.tr("activity.summary", total=1, success=1, failed=0, pending=0)
                self.assertEqual(ribbon._summary.get(), expected)
                self.assertIn(i18n.tr("activity.source_checks",ok=0,failed=1,
                                      unavailable=0,unchecked=0), ribbon._outcomes.get())
            binding = ribbon._lang_binding
            ribbon.destroy()
            self.assertIsNone(ribbon._lang_binding)
            self.assertNotIn(binding, self.root.bind(i18n.LANGUAGE_CHANGED) or "")
            i18n.set_lang("en")
            self.root.update()

    def test_language_switch_updates_open_widgets_from_original_captions(self):
        from unittest.mock import patch
        from blackchpok_ide import i18n

        with patch.object(i18n, "_CURRENT_LANG", "uk"), patch.object(i18n, "_persist_language"):
            i18n.register_window(self.root)
            label = tk.Label(self.root, text="Міркування агента")
            dialog = tk.Toplevel(self.root)
            dialog.title("Налаштування · BlackChpok IDE")
            menu = tk.Menu(dialog, tearoff=False)
            menu.add_command(label="Зберегти")
            notebook = ttk.Notebook(dialog)
            page = ttk.Frame(notebook)
            notebook.add(page, text="Результати")
            tree = ttk.Treeview(page, columns=("line",))
            tree.heading("line", text="Рядок")
            raw = tk.Label(dialog)
            raw._ui_preserve_text = True
            raw.configure(text="Чати")

            i18n.set_lang("en")
            self.assertEqual(label.cget("text"), "Agent work log")
            self.assertEqual(dialog.title(), "Settings · BlackChpok IDE")
            self.assertEqual(menu.entrycget(0, "label"), "Save")
            self.assertEqual(notebook.tab(page, "text"), "Results")
            self.assertEqual(tree.heading("line", "text"), "Line")
            self.assertEqual(raw.cget("text"), "Чати")
            self.assertEqual(tk.Label(dialog, text="Файли").cget("text"), "Files")

            i18n.set_lang("uk")
            self.assertEqual(label.cget("text"), "Міркування агента")
            self.assertEqual(dialog.title(), "Налаштування · BlackChpok IDE")
            self.assertEqual(menu.entrycget(0, "label"), "Зберегти")
            self.assertEqual(notebook.tab(page, "text"), "Результати")
            self.assertEqual(tree.heading("line", "text"), "Рядок")

    def test_interface_language_persists_and_migrates_the_legacy_preference(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import patch
        from blackchpok_ide import i18n

        with TemporaryDirectory() as directory:
            home = Path(directory)
            profile = home / "profile"
            legacy = home / ".blackchpok_lang"
            legacy.write_text("en", encoding="utf-8")
            with (patch.object(i18n, "app_data_dir", return_value=profile),
                  patch.object(Path, "home", return_value=home),
                  patch.dict(i18n.os.environ, {"APPDATA": str(home)}),
                  patch.object(i18n, "_CURRENT_LANG", None),
                  patch.object(i18n, "notify_all_windows")):
                self.assertEqual(i18n.get_lang(), "en")
                self.assertEqual((profile / "lang.txt").read_text(encoding="utf-8"), "en\n")
                i18n.set_lang("uk")
                i18n._CURRENT_LANG = None
                self.assertEqual(i18n.get_lang(), "uk")
                self.assertEqual(legacy.read_text(encoding="utf-8"), "en")

    def test_chain_badge_uses_semantic_palette_in_each_theme(self):
        from blackchpok_ide import theme
        from blackchpok_ide.header_bar import HeaderBar

        pill = tk.Frame(self.root)
        badge = SimpleNamespace(
            swarm_pill=pill, swarm_dot_lbl=tk.Label(pill),
            swarm_brand_lbl=tk.Label(pill), swarm_status_lbl=tk.Label(pill))
        previous = theme.current_mode()
        try:
            for mode in ("dark", "light"):
                theme.set_mode(mode)
                for state in ("listening", "connected", "offline"):
                    badge._chain_badge_state = state
                    HeaderBar._paint_chain_badge(badge)
                    self.assertEqual(pill.cget("bg"), theme.ACCENT_SOFT
                                     if state == "connected" else theme.BG_CARD)
                    self.assertEqual(badge.swarm_dot_lbl.cget("fg"), theme.FG_FAINT
                                     if state == "offline" else theme.ACCENT)
                    self.assertEqual(badge.swarm_brand_lbl.cget("fg"), theme.FG_BRIGHT)
        finally:
            theme.set_mode(previous)

    def test_ui_audit_distinguishes_static_icons_and_missing_callbacks(self):
        from blackchpok_ide import widgets, ui_diagnostics
        static = widgets.HoverLabel(self.root, "Decoration")
        broken = widgets.HoverLabel(self.root, "Broken", takefocus=True)
        action = Mock()
        active = widgets.HoverLabel(self.root, "Action", command=action)
        active.configure(state="disabled")
        for control in (static, broken, active):
            control.pack()
        self.root.deiconify()
        self.root.update()
        findings = dict((path, ok) for ok, path in ui_diagnostics.audit_action_bindings(self.root))
        self.assertNotIn(str(static), findings)
        self.assertFalse(findings[str(broken)])
        self.assertTrue(findings[str(active)])
        action.assert_not_called()

    def test_layout_preserves_semantic_selection_and_geometry(self):
        from blackchpok_ide import layout
        from tempfile import TemporaryDirectory
        from pathlib import Path
        with TemporaryDirectory() as folder:
            path = Path(folder) / "layout.json"
            saved = layout.Layout()
            saved.set_text("active_side", "neuromesh")
            saved.set_text("bottom_tab", "terminal")
            saved.set_text("main", "1200x800+110+55")
            saved.set_visible("preview", False)
            saved.set("chat_split", 510)
            layout.save(saved, path)
            restored = layout.load(path)
            self.assertEqual(restored.get_text("active_side"), "neuromesh")
            self.assertEqual(restored.get_text("bottom_tab"), "terminal")
            self.assertEqual(restored.get_text("main"), "1200x800+110+55")
            self.assertFalse(restored.is_visible("preview"))
            self.assertEqual(restored.get("chat_split"), 510)

    def test_window_geometry_is_reachable_after_screen_change(self):
        from blackchpok_ide.layout import safe_geometry
        self.assertEqual(safe_geometry("1200x800+110+55", 3440, 1440),
                         "1200x800+110+55")
        self.assertEqual(safe_geometry("3000x1300+2000+900", 1920, 1080),
                         "1920x1040+0+0")
        self.assertEqual(safe_geometry("broken", 1920, 1080), "")

    def test_workspace_state_uses_stable_tab_names(self):
        from blackchpok_ide import layout
        from unittest.mock import patch
        ui = self.ui
        ui.layout = layout.Layout()
        ui._active_side, ui._view = "mcp", "workspace"
        ui._sidebar_visible = lambda: True
        ui._chat_shown = ui._preview_shown = True
        ui._context_shown = ui._browser_focused = False
        ui._studio_shown = True
        ui.task_center, ui.terminal, ui.project_search, ui.model_hub = (
            Mock(), self.page, Mock(), Mock())
        ui.bottom_tabs.select(self.page)
        with patch("blackchpok_ide.layout.save") as save:
            BlackChpokIDE._remember_workspace_state(ui)
        self.assertEqual(ui.layout.get_text("bottom_tab"), "terminal")
        self.assertEqual(ui.layout.get_text("active_side"), "mcp")
        self.assertTrue(ui.layout.is_visible("preview"))
        self.assertFalse(ui.layout.is_visible("studio"))
        save.assert_called_once_with(ui.layout)

    def test_rounded_card_keeps_native_controls_above_surface(self):
        from blackchpok_ide import theme, widgets
        theme.Theme(self.root)
        # This is a native screen-coordinate hit test, not only a Tk layout
        # test. Use a known visible origin and avoid the unrelated dock fixture
        # consuming space or another desktop window covering the entry.
        for child in self.root.pack_slaves():
            child.pack_forget()
        width = min(800, self.root.winfo_screenwidth() - 80)
        height = min(600, self.root.winfo_screenheight() - 100)
        self.root.geometry(f"{width}x{height}+30+30")
        self.root.attributes("-topmost", True)
        self.root.deiconify()
        self.root.lift()
        host = tk.Frame(self.root, bg=theme.BG)
        host.pack(fill="both", expand=True)
        card = widgets.Card(host, bg=theme.BG_INPUT, radius=14)
        card.pack(fill="x", padx=20, pady=20)
        field = tk.Entry(card.inner)
        field.pack(fill="x", padx=8, pady=8)
        action = Mock()
        button = widgets.HoverLabel(card.inner, "Run", action)
        button.pack()
        self.root.update_idletasks()
        self.root.update()
        self.root.lift()
        self.root.update()
        self.assertTrue(field.winfo_viewable())
        self.assertGreater(field.winfo_width(), 10)
        self.assertGreater(field.winfo_height(), 10)
        self.assertEqual(card.surface.winfo_width(), card.winfo_width())
        self.assertEqual(card.surface.winfo_height(), card.winfo_height())
        shape, = card.surface.find_withtag("surface")
        self.assertEqual(card.surface.type(shape), "polygon")
        self.assertTrue(card.surface.tk.getboolean(card.surface.itemcget(shape, "smooth")))
        def assert_native_hit():
            x = field.winfo_rootx() + field.winfo_width() // 2
            y = field.winfo_rooty() + field.winfo_height() // 2
            self.assertIs(self.root.winfo_containing(x, y), field,
                          f"Entry hit-test failed at ({x}, {y}); root={self.root.geometry()}")
            # Tk lists siblings in stacking order from bottom to top.
            children = card.winfo_children()
            self.assertLess(children.index(card.surface), children.index(card.body))
        assert_native_hit()
        field.insert(0, "draft")
        card.surface.set_surface(theme.BG_INPUT, theme.ACCENT)
        self.root.update()
        self.assertEqual(field.get(), "draft")
        assert_native_hit()
        shape, = card.surface.find_withtag("surface")
        self.assertEqual(card.surface.itemcget(shape, "outline"), theme.ACCENT)
        button.invoke()
        action.assert_called_once_with()
        card.destroy()

    def test_consecutive_model_writes_cannot_save_partial_animation_frames(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import config, theme
        from blackchpok_ide.tabs import EditorTabs

        tabs = EditorTabs(self.root, theme.Theme(self.root), config.Settings())
        with TemporaryDirectory() as folder:
            for name in ("index.html", "styles.css"):
                path = Path(folder) / name
                source = name * 50
                path.write_text(source, encoding="utf-8")
                tabs.show_model_text(path, source, typewrite=True)
            tabs.flush_modified()
            for path in (Path(folder) / "index.html", Path(folder) / "styles.css"):
                self.assertEqual(path.read_text(encoding="utf-8"), path.name * 50)
                self.assertEqual(tabs.by_path(path).get_text(), path.name * 50)

    def test_workspace_dashboard_and_message_cards_use_readable_spacing(self):
        from blackchpok_ide import theme
        from blackchpok_ide.tabs import EditorTabs
        from blackchpok_ide.chat_panel import _MessageCard, ROLE_USER, ROLE_AGENT
        fonts = theme.Theme(self.root)
        self.root.deiconify()
        self.root.geometry("1100x800")
        tabs = EditorTabs(self.root, fonts, SimpleNamespace(),
                          on_new_tab=Mock(), on_open_file=Mock(),
                          on_command_palette=Mock(), on_toggle_sidebar=Mock())
        tabs.pack(fill="both", expand=True)
        self.root.update()
        self.assertEqual(len(tabs.workspace_cards), 4)
        for card in tabs.workspace_cards.values():
            self.assertTrue(card.winfo_viewable())
            self.assertTrue(card.surface.find_withtag("surface"))
            self.assertGreaterEqual(card.winfo_height(), card.winfo_reqheight())
            self.assertLessEqual(card.winfo_rootx() + card.winfo_width(),
                                 tabs.content.winfo_rootx() + tabs.content.winfo_width())
        texts = [str(child.cget("text")) for child in tabs.empty_hint.winfo_children()
                 if isinstance(child, tk.Label)]
        self.assertFalse(any("Ed25519" in text for text in texts))
        for role in (ROLE_USER, ROLE_AGENT):
            card = _MessageCard(self.root, fonts, role, accent=theme.ACCENT)
            action = Mock()
            control = card.add_action("Copy", action, "Копіювати")
            self.assertTrue(control.winfo_exists())
            control.invoke()
            action.assert_called_once_with()
            self.assertIs(card.avatar.master, card)
            self.assertEqual(int(control.cget("pady")), 4)
            self.assertIsInstance(card.avatar, tk.Canvas)
            self.assertGreaterEqual(len(card.avatar.find_all()), 2)

    def test_workspace_cards_dispatch_direct_callbacks_from_every_child(self):
        from blackchpok_ide.tabs import EditorTabs
        from blackchpok_ide import theme
        callbacks = {key: Mock() for key in ("new", "open", "commands", "sidebar")}
        tabs = EditorTabs(self.root, theme.Theme(self.root), SimpleNamespace(),
                          on_new_tab=callbacks["new"], on_open_file=callbacks["open"],
                          on_command_palette=callbacks["commands"],
                          on_toggle_sidebar=callbacks["sidebar"])
        tabs.pack(fill="both", expand=True)
        self.root.geometry("1100x800")
        self.root.deiconify()
        self.root.update()
        for key, card in tabs.workspace_cards.items():
            for widget in (card, *card.winfo_children()):
                callbacks[key].reset_mock()
                widget.event_generate("<Button-1>", x=2, y=2)
                self.root.update()
                callbacks[key].assert_not_called()
                widget.event_generate("<ButtonRelease-1>", x=2, y=2)
                self.root.update()
                callbacks[key].assert_called_once_with()

    def test_palette_open_close_does_not_capture_main_window_input(self):
        from blackchpok_ide import theme, widgets
        from blackchpok_ide.palette import Palette
        self.root.deiconify()
        self.root.update()
        callback = Mock()
        # Use the same event-bound control as the IDE, not the native Button
        # class script that depends on actual OS pointer/Enter state.
        button = widgets.HoverLabel(self.root, "Other action", callback)
        button.place(x=8, y=8)
        self.root.geometry("1000x700")
        self.root.update()
        for count in range(1, 4):
            palette = Palette(self.root, theme.Theme(self.root), "Commands", [
                ("Action", "", Mock())])
            self.root.update()
            self.assertTrue(palette.winfo_viewable())
            self.assertTrue(button.winfo_viewable())
            self.assertIsNone(self.root.grab_current())
            self.assertIsNone(widgets.active_modal())
            button.event_generate("<ButtonPress-1>", x=3, y=3)
            button.event_generate("<ButtonRelease-1>", x=3, y=3)
            self.root.update()
            self.assertEqual(callback.call_count, count)
            palette.destroy()
            self.root.update()
            self.assertIsNone(self.root.grab_current())
            self.assertIsNone(self.root._active_palette)

    def test_palette_action_runs_once_after_close(self):
        from blackchpok_ide import theme
        from blackchpok_ide.palette import Palette
        self.root.deiconify()
        self.root.update()
        seen = []
        palette = Palette(self.root, theme.Theme(self.root), "Commands", [
            ("Action", "", lambda: seen.append(
                (self.root._active_palette, self.root.grab_current())))])
        self.root.update()
        palette._choose()
        self.root.update()
        self.assertEqual(seen, [(None, None)])

    def test_palette_live_filter_and_empty_enter(self):
        from blackchpok_ide import theme, i18n
        from blackchpok_ide.palette import Palette
        from unittest.mock import patch
        locale = patch.object(i18n, "_CURRENT_LANG", "uk")
        locale.start()
        self.addCleanup(locale.stop)
        self.root.deiconify()
        first, second = Mock(), Mock()
        palette = Palette(self.root, theme.Theme(self.root), "Files",
                          [("index.html", "", first), ("script.js", "", second)],
                          action_label="Відкрити")
        palette.entry.insert(0, "missing")
        self.assertTrue(palette.choose_btn.instate(["disabled"]))
        self.assertEqual(palette._choose(), "break")
        self.assertTrue(palette.winfo_exists())
        palette.query_var.set("script")
        self.assertEqual(palette.listbox.size(), 1)
        self.assertEqual(palette.choose_btn.cget("text"), "Відкрити")
        palette._choose()
        self.root.update()
        first.assert_not_called()
        second.assert_called_once_with()

    def test_search_dialog_single_instance_and_invalid_regex(self):
        import re
        from blackchpok_ide import theme
        from blackchpok_ide.palette import SearchDialog
        editor = Mock()
        editor.highlight_all_matches.side_effect = lambda needle, regex, case: (
            len(re.findall(needle, "abc abc")) if regex else 2)
        first = SearchDialog(self.root, theme.Theme(self.root), editor)
        second = SearchDialog(self.root, theme.Theme(self.root), editor)
        self.assertFalse(first.winfo_exists())
        self.assertIs(self.root._active_search_dialog, second)
        second.regex_var.set(True)
        second.find_var.set("[")
        self.assertTrue(second.next_btn.instate(["disabled"]))
        self.assertIn("Помилка", second.info.cget("text"))
        second.find_var.set("abc")
        self.assertFalse(second.next_btn.instate(["disabled"]))
        self.assertIn("2", second.info.cget("text"))
        editor.highlight_all_matches.assert_called_with("abc", regex=True, case=False)
        second.case_var.set(True)
        editor.highlight_all_matches.assert_called_with("abc", regex=True, case=True)
        second.case_var.set(False)
        second.next_btn.invoke()
        editor.search.assert_called_once_with("abc", regex=True, case=False)
        second.find_var.set("[")
        self.assertTrue(second.next_btn.instate(["disabled"]))
        second.regex_var.set(False)
        self.assertFalse(second.next_btn.instate(["disabled"]))
        editor.highlight_all_matches.assert_called_with("[", regex=False, case=False)
        second.find_entry.delete(0, "end")
        self.assertTrue(second.next_btn.instate(["disabled"]))
        self.assertIsNone(self.root.grab_current())
        second.destroy()
        self.assertIsNone(self.root._active_search_dialog)

    def test_replace_one_respects_case_and_regex_groups(self):
        from blackchpok_ide.palette import SearchDialog
        editor = Mock()
        editor.selected_text.return_value = "ABC"
        ui = SimpleNamespace(editor=editor, _search_options=lambda: ("abc", False, True),
                             replace_entry=Mock(), find_next=Mock(), info=Mock())
        ui.replace_entry.get.return_value = "changed"
        SearchDialog.replace_one(ui)
        editor.text.delete.assert_not_called()
        ui._search_options = lambda: ("(A)(BC)", True, True)
        ui.replace_entry.get.return_value = r"\2-\1"
        SearchDialog.replace_one(ui)
        editor.text.delete.assert_called_once_with("sel.first", "sel.last")
        editor.text.insert.assert_called_once_with("insert", "BC-A")

    def test_long_tooltip_stays_inside_right_screen_edge(self):
        from blackchpok_ide import widgets

        label = tk.Label(self.root)
        screen_width = self.root.winfo_screenwidth()
        label.winfo_pointerx = lambda: screen_width - 4
        label.winfo_pointery = lambda: 10
        tip = widgets.Tip(label, "BlackChpok Chain network monitor " * 10)
        tip._show()
        self.root.update_idletasks()
        window = tip._win
        self.assertLessEqual(window.winfo_rootx() + window.winfo_width(), screen_width)
        self.assertGreater(window.winfo_height(), 30)
        tip._hide()

    def test_destroyed_tooltip_cancels_pending_callback(self):
        from blackchpok_ide import widgets
        button = tk.Label(self.root, text="Tip")
        tip = widgets.Tip(button, "Hint", delay=2000)
        tip._schedule()
        job = tip._after
        self.assertIsNotNone(job)
        button.destroy()
        self.assertIsNone(tip._after)
        self.assertNotIn(job, self.root.tk.splitlist(self.root.tk.call("after", "info")))

    def test_hidden_modal_releases_input_without_destroying_other_controls(self):
        from blackchpok_ide import widgets
        self.root.deiconify()
        dialog = tk.Toplevel(self.root)
        child = tk.Label(dialog, text="Child")
        child.pack()
        self.root.update()
        self.assertTrue(widgets.acquire_modal(dialog))
        child.destroy()
        self.root.update()
        self.assertIs(widgets.active_modal(), dialog)
        dialog.withdraw()
        self.root.update()
        self.assertIsNone(widgets.active_modal())
        self.assertIsNone(self.root.grab_current())
        dialog.destroy()

    def test_new_file_reveals_editor_before_creating_tab(self):
        ui = SimpleNamespace(_browser_focused=True, _dock_maximized=False,
                             _view="chat", set_view=Mock(), _hide_welcome=Mock(),
                             tabs=Mock(), set_status=Mock())
        BlackChpokIDE.new_file(ui)
        ui.set_view.assert_called_once_with("workspace")
        ui._hide_welcome.assert_called_once_with()
        ui.tabs.new_file.assert_called_once_with()

    def test_quick_open_without_project_uses_file_dialog(self):
        ui = SimpleNamespace(_close_popovers=Mock(), has_project=lambda: False,
                             open_file_dialog=Mock())
        BlackChpokIDE.quick_open(ui)
        ui.open_file_dialog.assert_called_once_with()

    def test_reference_menus_dispatch_real_registered_actions(self):
        from unittest.mock import patch
        from blackchpok_ide import commands
        ui = SimpleNamespace(show_side=Mock(), run_command=Mock())
        entries = [
            commands.Command("agent.test", "Agent action", "Агент", Mock()),
            commands.Command("chat.test", "Chat action", "Чат", Mock()),
            commands.Command("help.test", "Help action", "Довідка", Mock()),
            commands.Command("help.disabled", "Disabled", "Довідка", Mock(),
                             enabled=lambda: False),
        ]
        with patch.object(commands, "all_commands", return_value=entries):
            agent = BlackChpokIDE._reference_menu_items(ui, "cat_agent")
            help_rows = BlackChpokIDE._reference_menu_items(ui, "cat_help")
        self.assertEqual(len(agent), 2)
        agent[0][1]()
        agent[1][1]()
        self.assertEqual(len(help_rows), 2)
        help_rows[0][1]()
        self.assertIsNone(help_rows[1][1])
        tools = BlackChpokIDE._reference_menu_items(ui, "cat_tools")
        for _, action in tools:
            action()
        for key in ("agent.test", "chat.test", "help.test", "agent.web_tools"):
            ui.run_command.assert_any_call(key)
        for key in ("tools", "mcp", "skills", "rag", "neuromesh"):
            ui.show_side.assert_any_call(key)

    def test_rounded_chat_history_card_keeps_selection_and_actions(self):
        from blackchpok_ide import theme
        from blackchpok_ide.chat_list_panel import _SessionRow, ChatListPanel
        self.root.deiconify()
        self.root.geometry("1000x700")
        chat = SimpleNamespace(id="one", workspace="", title="Перевірка адаптивності списку чатів",
            messages=[], pinned=False, archived=False, status="idle",
            preview=lambda limit: "Довгий попередній перегляд останнього повідомлення",
            age_text="now")
        opened, archived, closed = Mock(), Mock(), Mock()
        host = tk.Frame(self.root, bg=theme.BG_ALT)
        host.pack(fill="x")
        row = _SessionRow(host, chat, active=False, fonts=theme.Theme(self.root),
            on_open=opened, on_menu=Mock(), on_archive=archived, on_close=closed)
        row.pack(fill="x")
        self.root.update()
        self.assertEqual(row.title_label.cget("text"), chat.title)
        host.pack_forget()
        host.place(x=0, y=0, width=205)
        self.root.update()
        self.assertTrue(row.title_label.cget("text").endswith("…"))
        self.assertTrue(row.preview_label.cget("text").endswith("…"))
        self.assertLessEqual(row.actions_host.winfo_x() + row.actions_host.winfo_width(), 205)
        host.place_configure(width=700)
        self.root.update()
        self.assertEqual(row.title_label.cget("text"), chat.title)
        ui = SimpleNamespace(_rows={"one": row})
        ChatListPanel.set_active(ui, "one")
        shape, = row.surface.find_withtag("surface")
        self.assertEqual(row.surface.itemcget(shape, "outline"), theme.ACCENT)
        self.assertEqual(row.surface.itemcget(shape, "fill"), theme.ACCENT_SOFT)
        ChatListPanel.set_active(ui, "other")
        self.assertFalse(row._active)
        self.assertTrue(row.winfo_exists())
        row.title_label.event_generate("<ButtonRelease-1>")
        row.archive_btn.event_generate("<ButtonRelease-1>")
        row.close_btn.event_generate("<ButtonRelease-1>")
        self.root.update()
        opened.assert_called_once_with()
        archived.assert_called_once_with()
        closed.assert_called_once_with()

    def test_chat_search_coalesces_typing_and_cancels_on_clear(self):
        from blackchpok_ide import theme
        from blackchpok_ide.chat_list_panel import ChatListPanel

        panel = ChatListPanel(self.root, theme.Theme(self.root))
        panel.pack(fill="both", expand=True)
        panel._show_search_placeholder(False)
        panel.refresh = Mock()
        for char in "пошук":
            panel.search_entry.insert("end", char)
            panel._on_search()
        panel.refresh.assert_not_called()

        settled = tk.BooleanVar(master=self.root)
        self.root.after(180, settled.set, True)
        self.root.wait_variable(settled)
        self.assertEqual(panel.query, "пошук")
        panel.refresh.assert_called_once_with()

        panel.search_entry.insert("end", "!")
        panel._on_search()
        pending = panel._search_job
        panel._clear_search()
        self.assertIsNone(panel._search_job)
        with self.assertRaises(tk.TclError):
            self.root.tk.call("after", "info", pending)
        self.assertEqual(panel.query, "")
        self.assertEqual(panel.refresh.call_count, 2)

    def test_chat_groups_use_actual_dates_and_pins(self):
        from datetime import datetime, timedelta
        from blackchpok_ide.chat_list_panel import chat_group
        now = datetime(2026, 12, 4, 12)
        for delta, pinned, expected in (
            (0, False, "Сьогодні"), (1, False, "Вчора"),
            (5, False, "Раніше"), (5, True, "Закріплені"),
        ):
            chat = SimpleNamespace(pinned=pinned, updated_at=(now - timedelta(days=delta)).timestamp())
            self.assertEqual(chat_group(chat, now.date()), expected)

    def test_chat_close_declined_does_not_archive(self):
        from blackchpok_ide.chat_list_panel import ChatListPanel
        ui = SimpleNamespace(on_close_chat=Mock(return_value=False),
                             store=Mock(), refresh=Mock())
        chat = SimpleNamespace(id="test", archived=False)
        ChatListPanel._close_chat(ui, chat)
        ui.store.archive.assert_not_called()

    def test_task_progress_uses_completed_stages_and_keeps_current_visible(self):
        from blackchpok_ide import task_plan, theme
        from blackchpok_ide.stage_strip import StageStrip
        host = tk.Frame(self.root)
        host.pack(fill="x")
        strip = StageStrip(host, theme.Theme(self.root))
        strip.grid()
        stages = [task_plan.Stage(text=f"Stage {i}", index=i,
                                 state=task_plan.STAGE_DONE if i < 7 else
                                 task_plan.STAGE_RUNNING if i == 7 else task_plan.STAGE_PENDING)
                  for i in range(1, 11)]
        strip.set_stages(stages)
        self.assertEqual(float(strip.progress["value"]), 60)
        self.assertIn("7/10", strip.title.cget("text"))
        self.assertIn(7, strip._marks)
        strip.update_stage(7, task_plan.STAGE_DONE)
        self.assertEqual(float(strip.progress["value"]), 70)
        strip.destroy()

    def test_stage_strip_tracks_next_step_and_shared_state(self):
        from blackchpok_ide import task_plan, theme
        from blackchpok_ide.stage_strip import StageStrip
        host = tk.Frame(self.root)
        host.pack(fill="x")
        strip = StageStrip(host, theme.Theme(self.root))
        strip.grid()
        strip.set_stages(["First", "Second"])
        self.assertEqual(strip.stages[0].text, "First")
        stages = [task_plan.Stage(text=f"Stage {i}", index=i,
                                  state=task_plan.STAGE_DONE if i < 6 else
                                  task_plan.STAGE_RUNNING if i == 6 else task_plan.STAGE_PENDING)
                  for i in range(1, 11)]
        strip.set_stages(stages)
        stages[5].state = task_plan.STAGE_DONE
        strip.update_stage(6, task_plan.STAGE_DONE)
        self.assertEqual(float(strip.progress["value"]), 60)
        strip.update_stage(10, task_plan.STAGE_RUNNING)
        self.assertIn(10, strip._marks)
        self.assertIn("10/10", strip.title.cget("text"))
        strip.clear()
        self.assertFalse(strip.winfo_manager())
        self.assertIsNone(strip._spin_job)
        strip.destroy()

    def test_compact_task_card_shows_real_progress_and_preserves_plan(self):
        from blackchpok_ide import task_plan, theme
        from blackchpok_ide.stage_strip import StageStrip
        host = tk.Frame(self.root)
        host.pack(fill="x")
        strip = StageStrip(host, theme.Theme(self.root), compact=True)
        strip.grid()
        stages = [
            task_plan.Stage(index=1, text="Read project", state=task_plan.STAGE_DONE),
            task_plan.Stage(index=2, text="Test actual changes", state=task_plan.STAGE_RUNNING),
            task_plan.Stage(index=3, text="Review result", state=task_plan.STAGE_PENDING),
        ]
        strip.set_stages(stages)
        self.assertEqual(strip.current_label.cget("text"), "Test actual changes")
        self.assertEqual(float(strip.progress["value"]), 33)
        self.assertFalse(strip.list_host.winfo_manager())
        strip.detail_btn.invoke()
        self.assertEqual(strip.list_host.winfo_manager(), "grid")
        self.assertEqual(set(strip._marks), {1, 2, 3})
        strip.update_stage(2, task_plan.STAGE_DONE)
        strip.update_stage(3, task_plan.STAGE_RUNNING)
        self.assertEqual(strip.current_label.cget("text"), "Review result")
        self.assertEqual(float(strip.progress["value"]), 67)
        strip.detail_btn.invoke()
        self.assertFalse(strip.list_host.winfo_manager())
        strip.clear()

    def test_reference_navigation_rail_keeps_real_actions_and_full_labels(self):
        from blackchpok_ide import theme
        theme.Theme(self.root)
        host = tk.Frame(self.root)
        host.pack(fill="both", expand=True)
        ui = SimpleNamespace(show_side=Mock(), show_bottom=Mock(), open_settings=Mock())
        BlackChpokIDE._build_activity_rail(ui, host)
        self.root.deiconify()
        self.root.update()
        self.assertEqual(len(ui._activity_buttons), 8)
        for button in ui._activity_buttons.values():
            self.assertEqual(str(button.cget("compound")), "left")
            self.assertGreaterEqual(ui.activity_rail.winfo_width(), button.winfo_reqwidth())
            button.invoke()
        ui.show_bottom.assert_called_once_with("tasks")
        self.assertEqual(ui.show_side.call_count, 7)
        ui.show_side.assert_any_call("chats")
        ui.show_side.assert_any_call("runtime")

    def test_composer_reflow_keeps_every_action_available(self):
        from blackchpok_ide.chat_panel import ChatPanel, QUICK_AGENT_FLAGS, _QuickToggle
        from blackchpok_ide import theme
        host = tk.Frame(self.root)
        host.pack()
        flags_host = tk.Frame(self.root)
        flags_host.pack()
        ui = SimpleNamespace(_composer_tools=host, _paint_model_button=Mock(),
                             _quick_flags={})
        ui._layout_quick_flags = lambda width: ChatPanel._layout_quick_flags(ui, width)
        flag_callbacks = {}
        for key, label, tip in QUICK_AGENT_FLAGS:
            flag_callbacks[key] = Mock()
            control = _QuickToggle(flags_host, label, tip, flag_callbacks[key])
            control.paint(True)
            ui._quick_flags[key] = control
        self.root.update_idletasks()
        names = ("attach_btn", "commands_btn", "queue_btn", "stop_btn",
                 "voice_btn", "image_btn", "send_btn", "model_button", "mode_label")
        callbacks = {}
        from blackchpok_ide import widgets
        for name in names:
            callbacks[name] = Mock()
            setattr(ui, name, widgets.HoverLabel(host, name, callbacks[name]))
        for width in (800, 360, 800):
            ChatPanel._on_composer_resize(ui, SimpleNamespace(width=width))
            for name in names:
                widget = getattr(ui, name)
                self.assertEqual(widget.winfo_manager(), "grid")
                widget.invoke()
            self.assertEqual(int(ui.send_btn.grid_info()["row"]), int(width < 640))
            positions = set()
            for control in ui._quick_flags.values():
                self.assertEqual(control.winfo_manager(), "grid")
                info = control.grid_info()
                positions.add((int(info["row"]), int(info["column"])))
                self.assertEqual(control._invoke(), "break")
            self.assertEqual(len(positions), len(QUICK_AGENT_FLAGS))
            self.assertEqual(ui._quick_flag_rows, 1 + max(row for row, _ in positions))
        for callback in (*callbacks.values(), *flag_callbacks.values()):
            self.assertEqual(callback.call_count, 3)
        # Force a narrow layout independently of platform/font metrics.
        ui._layout_quick_flags(1 + 2 * theme.SPACE_SM)
        self.assertEqual(ui._quick_flag_rows, len(QUICK_AGENT_FLAGS))
        wide = sum(control.winfo_reqwidth() + 6 for control in ui._quick_flags.values()) + 100
        ui._layout_quick_flags(wide)
        self.assertEqual(ui._quick_flag_rows, 1)

    def test_activity_tabs_use_verified_tool_events_and_reset(self):
        from blackchpok_ide.agent import AgentEvent, AgentRunner
        from blackchpok_ide.work_log import ActivityLedger
        ledger = ActivityLedger()
        ledger.record(AgentEvent("tool_call", "write", {"name": "write_file", "call_id": "a"}))
        ledger.record(AgentEvent("tool_call", "command", {"name": "run_command",
            "call_id": "b", "command_text": "python -m unittest"}))
        ledger.record(AgentEvent("tool_result", "error", {"name": "run_command",
            "call_id": "b", "ok": False}))
        ledger.record(AgentEvent("tool_result", "written", {"name": "write_file",
            "call_id": "a", "ok": True, "changed_path": "src/main.py"}))
        ledger.record(AgentEvent("tool_result", "claimed change", {"name": "write_file",
            "call_id": "c", "ok": False, "changed_path": "not_verified.py"}))
        ledger.record(AgentEvent("tool_result", "no evidence", {"name": "write_file",
            "call_id": "d", "ok": True}))
        self.assertEqual([r["path"] for r in ledger.view("files")], ["src/main.py"])
        self.assertEqual(ledger.view("commands")[0]["command"], "python -m unittest")
        self.assertFalse(ledger.view("commands")[0]["ok"])
        self.assertEqual(len(ledger.view("results")), 4)
        self.assertEqual(AgentRunner._activity_command("run_tool", {
            "name": "run_command", "arguments": {"command": "echo test"}}), "echo test")
        self.assertEqual(AgentRunner._activity_command("read_file", {"path": "main.py"}), "")
        ledger.clear()
        for mode in ("files", "commands", "results"):
            self.assertEqual(ledger.view(mode), [])

    def test_activity_result_view_renders_actual_events_and_empty_state(self):
        from blackchpok_ide.agent import AgentEvent
        from blackchpok_ide.chat_panel import ChatPanel
        from blackchpok_ide.work_log import ActivityLedger
        view = tk.Text(self.root, state="disabled")
        ledger = ActivityLedger()
        ledger.record(AgentEvent("tool_result", "actual output", {"name": "write_file",
            "ok": True, "changed_path": "main.py"}))
        ui = SimpleNamespace(_activity_text=view, _activity=ledger, _timeline_mode="files",
                             _open_activity_file=Mock(), _show_full=Mock())
        ChatPanel._render_activity(ui)
        self.assertEqual(view.get("1.0", "end-1c").strip(), "main.py")
        self.assertTrue(view.tag_ranges("activity_0"))
        ui._timeline_mode = "results"
        ChatPanel._render_activity(ui)
        self.assertIn("write_file", view.get("1.0", "end-1c"))
        from blackchpok_ide import i18n
        self.assertIn(i18n.tr("activity.state.success"), view.get("1.0", "end-1c"))
        self.assertIn(i18n.tr("activity.group.files"), view.get("1.0", "end-1c"))
        self.assertTrue(view.tag_ranges("activity_0"))
        ledger.clear()
        ChatPanel._render_activity(ui)
        self.assertFalse(view.tag_ranges("activity_0"))
        self.assertEqual(view.cget("state"), "disabled")

    def test_timeline_size_is_clamped_and_restored(self):
        from blackchpok_ide.chat_panel import ChatPanel
        from blackchpok_ide import layout
        from unittest.mock import patch
        state = layout.Layout()
        ui = SimpleNamespace(_thoughts_text=tk.Text(self.root),
                             _thoughts_canvas=tk.Canvas(self.root),
                             winfo_toplevel=lambda: SimpleNamespace(layout=state))
        ui._set_timeline_size = lambda lines, pixels: ChatPanel._set_timeline_size(ui, lines, pixels)
        ui._save_timeline_size = lambda: ChatPanel._save_timeline_size(ui)
        ui._set_timeline_size(99, 900)
        self.assertEqual(int(ui._thoughts_text.cget("height")), 24)
        self.assertEqual(int(ui._thoughts_canvas.cget("height")), 420)
        with patch("blackchpok_ide.layout.save") as save:
            ui._save_timeline_size()
            save.assert_called_once_with(state)
            ui._set_timeline_size(3, 70)
            ChatPanel._restore_timeline_size(ui)
            self.assertEqual(int(ui._thoughts_text.cget("height")), 24)
            self.assertEqual(int(ui._thoughts_canvas.cget("height")), 420)
            ChatPanel._reset_timeline_size(ui)
            self.assertEqual(state.get("thoughts_lines"), 5)
            self.assertEqual(state.get("thoughts_height"), 130)

    def test_message_action_replaces_old_callback(self):
        from blackchpok_ide import theme
        from blackchpok_ide.chat_panel import _MessageCard, ROLE_AGENT
        card = _MessageCard(self.root, theme.Theme(self.root), ROLE_AGENT)
        first, second = Mock(), Mock()
        action = card.add_action("Action", first)
        self.assertIs(action, card.add_action("Action", second))
        action.invoke()
        first.assert_not_called()
        second.assert_called_once_with()

    def test_tool_catalog_filters_and_retains_separate_drafts(self):
        from blackchpok_ide import theme
        from blackchpok_ide.tools_panel import ToolsPanel
        registry = Mock()
        registry.tool_schemas.return_value = [
            {"function": {"name": "read_file", "parameters": {
                "properties": {"path": {"type": "string"}}, "required": ["path"]}}},
            {"function": {"name": "write_file", "parameters": {
                "properties": {"path": {"type": "string"}, "content": {"type": "string"}},
                "required": ["path", "content"]}}},
            {"function": {"name": "memory_search", "parameters": {
                "properties": {"query": {"type": "string"}}}}},
        ]
        manager = Mock()
        manager.tool_catalog.return_value = [{"full_name": "mcp__test__scan",
                                               "server": "test"}]
        manager.tool_schemas.return_value = [
            {"function": {"name": "mcp__test__scan", "parameters": {
                "properties": {"depth": {"type": "integer"}}, "required": ["depth"]}}}]
        panel = ToolsPanel(self.root, theme.Theme(self.root), registry, mcp_manager=manager)
        self.root.update()
        registry.tool_schemas.assert_not_called()
        panel.pack(fill="both", expand=True)
        self.root.deiconify()
        self.root.update()
        self.assertEqual(len(panel._items), 4)
        panel._toggle("write_file")
        panel._write_field(panel._forms["path"], "a.txt")
        panel._write_field(panel._forms["content"], "first\nsecond\n")
        panel._toggle("read_file")
        self.assertEqual(panel.selected_arguments()["path"], "")
        panel._write_field(panel._forms["path"], "b.txt")
        panel.query_var.set("memory")
        self.assertEqual([i["name"] for i in panel._shown], ["memory_search"])
        panel.query_var.set("")
        panel._toggle("write_file")
        self.assertEqual(panel.selected_arguments(), {"path": "a.txt", "content": "first\nsecond\n"})
        panel.category_var.set("MCP")
        self.assertEqual([i["name"] for i in panel._shown], ["mcp__test__scan"])
        panel._toggle("mcp__test__scan")
        panel._write_field(panel._forms["depth"], "3")
        self.assertEqual(panel._parse_arguments(panel._shown[0], panel.selected_arguments()),
                         {"depth": 3})
        registry.call.assert_not_called()
        manager.call.assert_not_called()

    def test_tool_arguments_validate_types_and_preserve_text(self):
        from blackchpok_ide.tools_panel import ToolsPanel, builtin_tools
        item = builtin_tools([{"function": {"name": "test", "parameters": {
            "properties": {"count": {"type": "integer"}, "raw": {"type": "boolean"},
                           "items": {"type": "array"}, "config": {"type": "object"},
                           "content": {"type": "string"}, "rate": {"type": "number"}},
            "required": ["count"]}}}])[0]
        values = {"count": "2", "raw": "false", "items": "[1,2]", "config": '{"a":1}',
                  "content": "  hello\n", "rate": "0.5"}
        expected = {"count": 2, "raw": False, "items": [1, 2], "config": {"a": 1},
                    "content": "  hello\n", "rate": 0.5}
        self.assertEqual(ToolsPanel._parse_arguments(item, values), expected)
        for key, invalid in (("count", ""), ("raw", "yes"), ("items", "{}"),
                             ("config", "[]"), ("rate", "nan")):
            with self.assertRaises(ValueError):
                ToolsPanel._parse_arguments(item, {**values, key: invalid})

    def test_model_selector_live_filter_and_empty_state(self):
        from blackchpok_ide import providers, theme
        from blackchpok_ide.model_selector import ModelSelector
        picked = Mock()
        settings = SimpleNamespace(llm=SimpleNamespace(model="beta"))
        selector = ModelSelector(self.root, theme.Theme(self.root), settings,
                                 on_pick=picked)
        alpha = providers.ModelEntry("alpha", "ollama", "Ollama", "local", online=True)
        beta = providers.ModelEntry("beta", "ollama", "Ollama", "local", online=True)
        selector.set_entries([alpha, beta])
        self.assertEqual(selector._selectable_rows()[selector._selected].entry, beta)
        selector.search_var.set("missing")
        self.assertFalse(selector._selectable_rows())
        selector.search_var.set("still missing")
        self.assertEqual(len(selector.rows_host.winfo_children()), 1)
        selector.search_var.set("alpha")
        self.assertEqual(len(selector._selectable_rows()), 1)
        self.assertEqual(len(selector.rows_host.winfo_children()), 2)
        selector.choose()
        picked.assert_called_once_with(alpha)
        selector.destroy()

    def test_model_hub_tables_expand_and_have_scrollbars(self):
        from blackchpok_ide import theme
        from blackchpok_ide.model_hub_panel import ModelHubPanel
        parent = ttk.Frame(self.root)
        parent.pack(fill="both", expand=True)
        ui = SimpleNamespace()
        for name in ("download_selected", "_on_select", "show_quants", "open_page",
                     "use_local", "verify_capabilities", "refresh_local", "delete_local",
                     "_open_models_folder"):
            setattr(ui, name, Mock())
        theme.Theme(self.root)
        results = ModelHubPanel._results_tab(ui, parent)
        local = ModelHubPanel._local_tab(ui, parent)
        for frame, tree in ((results, ui.results), (local, ui.local_list)):
            self.assertEqual(int(frame.grid_rowconfigure(0)["weight"]), 1)
            self.assertEqual(int(frame.grid_rowconfigure(1)["weight"]), 0)
            self.assertTrue(tree.cget("xscrollcommand"))
            self.assertTrue(tree.cget("yscrollcommand"))
            self.assertEqual(len([w for w in frame.winfo_children()
                                  if isinstance(w, ttk.Scrollbar)]), 2)

    def test_settings_navigation_preserves_forms_and_tab_identity(self):
        from blackchpok_ide.settings_dialog import SettingsDialog
        from blackchpok_ide import theme
        parent = tk.Frame(self.root)
        parent.pack(fill="both", expand=True)
        theme.Theme(self.root)
        ui = SimpleNamespace()
        names = ("model", "runtime", "editor", "agent", "sections", "mcp",
                 "cloud", "social", "voice")
        entries = {}
        def make_form(master, name):
            form = ttk.Frame(master)
            entry = ttk.Entry(form)
            entry.pack()
            entries[name] = entry
            return form
        for name in names:
            setattr(ui, f"_{name}_tab", lambda master, n=name: make_form(master, n))
        SettingsDialog._build_sections(ui, parent)
        self.root.geometry("820x620")
        self.root.deiconify()
        self.root.update()
        self.assertEqual(len(ui.notebook.tabs()), 9)
        entries["model"].insert(0, "draft value")
        for page in ui._section_pages.values():
            ui._section_buttons[str(page)].invoke()
            self.root.update()
            self.assertEqual(ui.notebook.select(), str(page))
            self.assertTrue(ui._section_buttons[str(page)]._active)
            self.assertEqual(sum(b._active for b in ui._section_buttons.values()), 1)
        ui.notebook.select(0)
        self.root.update()
        self.assertEqual(entries["model"].get(), "draft value")
        self.assertTrue(ui._section_buttons[ui.notebook.select()]._active)
        ui._section_search.set("GPU")
        self.root.update()
        self.assertEqual(ui.notebook.select(), str(ui._section_pages["AI Runtime"]))
        ui._section_search.set("шрифт")
        self.root.update()
        self.assertEqual(ui.notebook.select(), str(ui._section_pages["Редактор"]))
        ui._section_search.set("")
        self.root.update()
        ui.notebook.select(0)
        self.assertEqual(entries["model"].get(), "draft value")

    def test_settings_page_keeps_overflow_reachable(self):
        from blackchpok_ide.settings_dialog import _SettingsPage
        from blackchpok_ide import theme
        theme.Theme(self.root)
        page = _SettingsPage(self.root)
        page.pack(fill="both", expand=True)
        tk.Frame(page.inner, width=1400, height=1400).pack()
        self.root.geometry("720x480")
        self.root.deiconify()
        self.root.update()
        page.sync_scrollregion()
        self.assertGreater(page.inner.winfo_reqheight(), page.canvas.winfo_height())
        self.assertGreater(page.inner.winfo_reqwidth(), page.canvas.winfo_width())
        page.canvas.yview_moveto(1)
        page.canvas.xview_moveto(1)
        self.assertAlmostEqual(page.canvas.yview()[1], 1.0)
        self.assertAlmostEqual(page.canvas.xview()[1], 1.0)
        self.assertTrue(page.scroll.winfo_ismapped())
        self.assertTrue(page.horizontal.winfo_ismapped())

    def test_graphite_palette_is_distinct_and_readable(self):
        from blackchpok_ide import theme
        palette = theme.PALETTES["dark"]
        self.assertEqual(palette["BG_EDITOR"], "#141820")
        self.assertEqual(palette["ACCENT"], "#65E7AC")
        def luminance(color):
            values = [int(color[i:i + 2], 16) / 255 for i in (1, 3, 5)]
            linear = [v / 12.92 if v <= .04045 else ((v + .055) / 1.055) ** 2.4
                      for v in values]
            return sum(v * w for v, w in zip(linear, (.2126, .7152, .0722)))
        for fg, bg in (("FG", "BG"), ("FG_DIM", "BG_ALT"), ("FG_FAINT", "BG_ALT"),
                       ("BTN_FG", "BTN_BG"), ("ACCENT", "ACCENT_SOFT")):
            light, dark = sorted((luminance(palette[fg]), luminance(palette[bg])), reverse=True)
            self.assertGreaterEqual((light + .05) / (dark + .05), 4.5, (fg, bg))

    def test_independent_tool_windows_preserve_widgets_and_chat_geometry(self):
        from blackchpok_ide.tool_windows import ToolWindows
        ui = self.ui
        self.root.geometry("1800x950")
        self.root.deiconify()
        self.root.update()
        manager = ToolWindows(self.root, editor_provider=lambda: ui.h_split,
                              remember=False)
        drafts = {}
        for key in ("hub", "terminal", "tasks", "search"):
            window = manager.create(key)
            field = tk.Entry(window)
            manager.attach(key, field)
            field.insert(0, key + " draft")
            drafts[key] = field
            self.assertEqual(window.state(), "withdrawn")
        self.root.update()
        initial = (ui.h_split.winfo_width(), ui.h_split.winfo_height())
        for key in drafts:
            self.assertIs(manager.show(key), manager.create(key))
        self.root.update()
        self.assertEqual(set(manager.visible_keys()), set(drafts))
        self.assertEqual(len(set(manager.windows.values())), 4)
        self.assertEqual((ui.h_split.winfo_width(), ui.h_split.winfo_height()), initial)
        self.assertIsNone(self.root.grab_current())
        for key, field in drafts.items():
            window = manager.windows[key]
            # Call exactly the native window-close protocol.
            self.root.tk.call(window.protocol("WM_DELETE_WINDOW"))
            self.assertFalse(manager.visible(key))
            self.assertTrue(field.winfo_exists())
            manager.show(key)
            self.assertEqual(field.get(), key + " draft")
            self.assertIs(manager.panels[key], field)
        manager.hide_all()
        self.assertEqual(manager.visible_keys(), [])
        self.assertEqual((ui.h_split.winfo_width(), ui.h_split.winfo_height()), initial)

    def test_tool_window_routing_does_not_touch_legacy_dock(self):
        from blackchpok_ide.tool_windows import ToolWindows
        ui = self.ui
        ui.tool_windows = ToolWindows(self.root, remember=False)
        for key in ("hub", "terminal", "tasks", "search"):
            ui.tool_windows.create(key)
        ui.model_hub = SimpleNamespace(start=Mock())
        ui.terminal = SimpleNamespace(entry=Mock())
        ui.task_center = SimpleNamespace(refresh=Mock())
        ui.project_search = SimpleNamespace(query_entry=Mock())
        ui._active_side = "chats"
        ui._sidebar_visible = Mock(return_value=True)
        ui.show_side = Mock()
        ui.toggle_preview = Mock()
        ui.show_bottom = lambda key: BlackChpokIDE.show_bottom(ui, key)
        for key in ("hub", "tasks", "search", "terminal"):
            ui.show_bottom(key)
        self.assertEqual(set(ui.tool_windows.visible_keys()), {"hub", "tasks", "search", "terminal"})
        ui.model_hub.start.assert_called_once_with()
        ui.task_center.refresh.assert_called_once_with()
        ui.project_search.query_entry.focus_set.assert_called_once_with()
        ui.terminal.entry.focus_set.assert_called_once_with()
        BlackChpokIDE.toggle_terminal(ui)
        self.assertFalse(ui.tool_windows.visible("terminal"))
        self.assertTrue(ui.tool_windows.visible("hub"))
        BlackChpokIDE.toggle_terminal(ui)
        self.assertTrue(ui.tool_windows.visible("terminal"))
        BlackChpokIDE.toggle_bottom(ui, False)
        self.assertEqual(ui.tool_windows.visible_keys(), [])
        BlackChpokIDE.toggle_bottom(ui, True)
        self.assertEqual(ui.tool_windows.visible_keys(), ["terminal"])
        self.assertEqual(ui.h_split.winfo_manager(), "grid")
        self.assertEqual(ui.bottom_tabs.winfo_manager(), "")
        self.assertFalse(ui._dock_maximized)
        self.assertFalse(ui._bottom_shown)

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

    def test_network_overview_does_not_expose_private_status_fields(self):
        from blackchpok_ide.wallet_dialog import WalletCabinetDialog
        metrics = WalletCabinetDialog._overview_metrics({
            "chain_height": 12, "chain_valid": False, "is_owner": False,
            "totp_secret": "private-test-secret", "totp_uri": "private-test-uri",
        })
        self.assertEqual(metrics["blocks"], "12")
        self.assertEqual(metrics["valid"], "Не пройдено")
        self.assertEqual(metrics["role"], "Учасник")
        self.assertNotIn("private-test", str(metrics))

    def test_browser_focus_preserves_all_original_widgets(self):
        ui = self.ui
        for name in ("conversation_host", "centre", "preview_host", "context_host"):
            setattr(ui, name, tk.Frame(ui.h_split))
        ui._chat_shown = ui._preview_shown = ui._context_shown = True
        ui._browser_focused = False
        reorder = lambda: BlackChpokIDE._reorder_panes(ui, with_centre=True)
        reorder()
        original = ui.h_split.panes()
        self.assertEqual(original, tuple(str(getattr(ui, name)) for name in
                         ("conversation_host", "centre", "preview_host", "context_host")))
        ui._browser_focused = True
        reorder()
        self.assertEqual(ui.h_split.panes(), (str(ui.preview_host),))
        ui._browser_focused = False
        reorder()
        self.assertEqual(ui.h_split.panes(), original)
        self.assertTrue(all(ui.h_split.nametowidget(name).winfo_exists() for name in original))

    def test_detailed_tasks_replace_compact_queue(self):
        ui = self.ui
        ui.task_center = tk.Frame(ui.bottom_tabs)
        ui.bottom_tabs.add(ui.task_center, text="Tasks")
        ui.bottom_tabs.select(ui.task_center)
        ui.task_center.refresh = Mock()
        ui.model_hub = object()
        ui.project_search = object()
        ui._active_side = "queue"
        ui._bottom_shown = True
        ui._sidebar_visible = Mock(return_value=True)
        ui.show_side = Mock()
        BlackChpokIDE._activate_bottom_tab(ui)
        ui.show_side.assert_called_once_with("explorer")
        ui.task_center.refresh.assert_called_once()
        ui.show_side.reset_mock()
        ui._bottom_shown = False
        BlackChpokIDE._activate_bottom_tab(ui)
        ui.show_side.assert_not_called()

    def test_direct_dock_restore_replaces_visible_compact_queue(self):
        ui = self.ui
        ui.task_center = tk.Frame(ui.bottom_tabs)
        ui.bottom_tabs.add(ui.task_center, text="Tasks")
        ui.bottom_tabs.select(ui.task_center)
        ui._active_side = "queue"
        ui._sidebar_visible = Mock(return_value=True)
        ui.show_side = Mock()
        ui._place_bottom(True)
        self.assertTrue(ui._bottom_shown)
        ui.show_side.assert_called_once_with("explorer")

    def test_open_terminal_from_hidden_tasks_keeps_compact_queue(self):
        ui = self.ui
        ui.terminal = self.page
        ui.task_center = tk.Frame(ui.bottom_tabs)
        ui.bottom_tabs.add(ui.task_center, text="Tasks")
        ui.bottom_tabs.select(ui.task_center)
        ui._active_side = "queue"
        ui._sidebar_visible = Mock(return_value=True)
        ui.show_side = Mock()
        ui.model_hub = object()
        ui.project_search = object()
        ui._activate_bottom_tab = lambda: BlackChpokIDE._activate_bottom_tab(ui)
        BlackChpokIDE.show_bottom(ui, "terminal")
        self.assertTrue(ui._bottom_shown)
        self.assertEqual(ui.bottom_tabs.select(), str(ui.terminal))
        ui.show_side.assert_not_called()

    def test_terminal_shortcut_targets_terminal_not_last_dock_tab(self):
        ui = self.ui
        ui.terminal = self.page
        other = tk.Frame(ui.bottom_tabs)
        ui.bottom_tabs.add(other, text="Tasks")
        ui.bottom_tabs.select(other)
        ui._bottom_shown = True
        ui.show_bottom = Mock()
        BlackChpokIDE.toggle_terminal(ui)
        ui.show_bottom.assert_called_once_with("terminal")
        ui.bottom_tabs.select(ui.terminal)
        BlackChpokIDE.toggle_terminal(ui)
        self.assertFalse(ui._bottom_shown)

    def test_toggle_bottom_preserves_selected_tab(self):
        ui = self.ui
        other = tk.Frame(ui.bottom_tabs)
        ui.bottom_tabs.add(other, text="Tasks")
        ui.bottom_tabs.select(other)
        ui._activate_bottom_tab = Mock()
        BlackChpokIDE.toggle_bottom(ui, True)
        self.assertEqual(ui.bottom_tabs.select(), str(other))
        BlackChpokIDE.toggle_bottom(ui, False)
        BlackChpokIDE.toggle_bottom(ui, True)
        self.assertEqual(ui.bottom_tabs.select(), str(other))

    def test_task_center_progress_and_detail_scope_match_visible_rows(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide import queue_engine, theme
        from blackchpok_ide.task_center import TaskCenter
        with TemporaryDirectory() as temp:
            queue = queue_engine.TaskQueue(Path(temp) / "queue.json")
            first = queue.add("Read", chat_id="one")
            first.status = queue_engine.DONE
            second = queue.add("Verify", chat_id="one")
            third = queue.add("Other task", chat_id="two")
            third.status = queue_engine.FAILED
            shared = queue.add("Unassigned")
            active = ["one"]
            panel = TaskCenter(self.root, theme.Theme(self.root), queue,
                chat_id_provider=lambda: active[0])
            self.root.deiconify()
            self.root.geometry("1200x800")
            panel.pack(fill="both", expand=True)
            self.root.update()
            self.assertEqual(set(panel._rows), {first.id, second.id})
            self.assertEqual(panel.count_labels["total"].cget("text"), "2")
            self.assertEqual(panel.count_labels["done"].cget("text"), "1")
            self.assertEqual(panel.count_labels["errors"].cget("text"), "0")
            coords = panel.progress.coords(panel._progress_bar)
            self.assertAlmostEqual(coords[2], (panel.progress.winfo_width()-2)/2, delta=1)
            self.assertEqual(panel.progress.itemcget(panel._progress_bar, "fill"), theme.ACCENT)
            panel.select(first.id)
            self.assertIs(panel._selected(), first)
            active[0] = "two"
            panel.refresh()
            self.root.update()
            self.assertEqual(panel.selected_id, "")
            self.assertIsNone(panel._selected())
            self.assertEqual(set(panel._rows), {third.id})
            self.assertEqual(panel.count_labels["errors"].cget("text"), "1")
            active[0] = ""
            panel.refresh()
            self.root.update()
            self.assertEqual(set(panel._rows), {shared.id})
            self.assertEqual(panel.count_labels["total"].cget("text"), "1")
            self.assertEqual(panel.count_labels["errors"].cget("text"), "0")
            panel.destroy()

    def test_task_center_receipt_details_refresh_without_new_history(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import patch
        from blackchpok_ide import queue_engine, theme, i18n
        from blackchpok_ide.task_center import TaskCenter

        with TemporaryDirectory() as temp:
            queue = queue_engine.TaskQueue(Path(temp) / "queue.json")
            task = queue.add("Inspect existing result", chat_id="one")
            task.recovery_required = True
            task.operation_summary = {"status": "available", "pending": 1, "confirmed": 0, "uncertain": 0}
            panel = TaskCenter(self.root, theme.Theme(self.root), queue, chat_id_provider=lambda: "one")
            panel.pack(fill="both", expand=True)
            self.root.deiconify()
            self.root.update()
            panel.select(task.id)

            def detail_text():
                return "\n".join(str(child.cget("text")) for child in panel.detail_body.winfo_children()
                                 if isinstance(child, tk.Label))

            history_length = len(task.history)
            with patch.object(i18n, "_CURRENT_LANG", "uk"), patch.object(i18n, "_persist_language"):
                i18n.register_window(self.root)
                for lang in ("en", "uk"):
                    i18n.set_lang(lang)
                    self.root.update()
                    self.assertIn(i18n.tr("operations.recovery_detail"), detail_text())
                    self.assertIn(i18n.tr("operations.summary", pending=1, confirmed=0, uncertain=0), detail_text())
                task.operation_summary.update(pending=0, confirmed=1)
                with patch("sqlite3.connect", side_effect=AssertionError("UI must not open SQLite")):
                    panel.refresh()
                self.assertIn(i18n.tr("operations.summary", pending=0, confirmed=1, uncertain=0), detail_text())
                self.assertIn(i18n.tr("operations.recorded_note"), detail_text())
                self.assertEqual(len(task.history), history_length)
                self.assertEqual(panel.count_labels["done"].cget("text"), "0")
                task.operation_summary = {"status": "unavailable"}
                panel.refresh()
                self.assertIn(i18n.tr("operations.unavailable"), detail_text())
                self.assertNotIn(i18n.tr("operations.summary", pending=0, confirmed=1, uncertain=0), detail_text())
                binding = panel._language_binding
                panel.destroy()
                self.assertIsNone(panel._language_binding)
                self.assertNotIn(binding, self.root.bind(i18n.LANGUAGE_CHANGED) or "")

    def test_single_pause_resume_control_dispatches_correctly(self):
        from blackchpok_ide.task_center import TaskCenter
        ui = SimpleNamespace(queue=SimpleNamespace(paused=False, progress=Mock(return_value={"paused": 0})),
                             _chat_id=lambda: "chat", _pause=Mock(), _resume=Mock())
        TaskCenter._pause_or_resume(ui)
        ui._pause.assert_called_once()
        ui.queue.paused = True
        TaskCenter._pause_or_resume(ui)
        ui._resume.assert_called_once()
        ui.queue.paused = False
        ui.queue.progress.return_value = {"paused": 1}
        TaskCenter._pause_or_resume(ui)
        self.assertEqual(ui._resume.call_count, 2)

    def test_action_widgets_dispatch_and_respect_disabled_state(self):
        from blackchpok_ide import widgets
        for factory in (widgets.HoverLabel, widgets.Chip, widgets.IconButton):
            action = Mock()
            button = factory(self.root, "Action", action)
            button.invoke()
            action.assert_called_once_with()
            action.reset_mock()
            button._on_key()
            action.assert_called_once_with()
            action.reset_mock()
            button.configure(state="disabled")
            button.invoke()
            button._on_key()
            action.assert_not_called()

    def test_context_menu_keys_do_not_send_chat_or_capture_input(self):
        from blackchpok_ide import widgets, theme
        theme.Theme(self.root)
        self.root.deiconify()
        field = tk.Text(self.root, height=2)
        field.pack()
        sent, chosen, disabled = Mock(), Mock(), Mock()
        field.bind("<Return>", lambda e: (sent(), "break")[1])
        field.focus_force()
        self.root.update()
        original = field.bindtags()
        widgets.context_menu(field, [("Disabled", None), ("", None), ("Choose", chosen)],
                             SimpleNamespace(x_root=20, y_root=20))
        self.root.update()
        self.assertIsNone(self.root.grab_current())
        field.event_generate("<Down>")
        field.event_generate("<Return>")
        self.root.update()
        chosen.assert_called_once_with()
        sent.assert_not_called()
        self.assertEqual(field.bindtags(), original)
        self.assertFalse(widgets.context_menu_open())
        field.event_generate("<Return>")
        sent.assert_called_once_with()

    def test_chat_templates_preserve_draft_and_queue_refresh_does_not_schedule(self):
        from blackchpok_ide.chat_panel import ChatPanel
        field = tk.Text(self.root)
        field.pack()
        field.insert("1.0", "draft")
        ChatPanel._insert_prompt_template(SimpleNamespace(input_box=field), "template")
        self.assertEqual(field.get("1.0", "end-1c"), "draft\n\ntemplate")
        label = tk.Label(self.root)
        ui = SimpleNamespace(_hot_queue=["one"], mode_label=label,
                             winfo_toplevel=lambda: self.root, after=Mock())
        ChatPanel._refresh_queue_badge(ui)
        ChatPanel._refresh_queue_badge(ui)
        ui.after.assert_not_called()
        self.assertIn("1", label.cget("text"))
        ui._refresh_queue_badge = Mock()
        ui.winfo_exists = lambda: True
        ui._tick_queue_badge = Mock()
        ui.after.return_value = "job"
        ChatPanel._tick_queue_badge(ui)
        ui._refresh_queue_badge.assert_called_once_with()
        ui.after.assert_called_once_with(600, ui._tick_queue_badge)
        self.assertEqual(ui._queue_badge_job, "job")

    def test_free_ai_composer_status_is_chat_scoped_and_measured(self):
        from blackchpok_ide.chat_panel import ChatPanel
        from blackchpok_ide import i18n
        label = tk.Label(self.root)
        runner = SimpleNamespace(_project_turn_id="turn", _project_chat_id="chat-a")
        active = ["chat-a"]
        state = {"owner": (id(runner), "turn", "chat-a"), "phase": "active",
                 "endpoint": "https://api.example.com/v1"}
        ui = SimpleNamespace(free_ai_label=label, runner=runner,
                             registry=SimpleNamespace(free_ai_status=state),
                             settings=SimpleNamespace(agent=SimpleNamespace(memory_dream_web=True)),
                             chat_id_provider=lambda: active[0])
        ChatPanel._refresh_free_ai_status(ui)
        self.assertIn(state["endpoint"], label.cget("text"))
        state.update(phase="done", seconds=2.5, tokens_per_second=10.0)
        ChatPanel._refresh_free_ai_status(ui)
        self.assertIn("2.5", label.cget("text"))
        self.assertIn("10.0", label.cget("text"))
        active[0] = "chat-b"
        ChatPanel._refresh_free_ai_status(ui)
        self.assertEqual(label.cget("text"), i18n.tr("chat.free_ai_idle"))
        active[0] = "chat-a"
        ui.settings.agent.memory_dream_web = False
        ChatPanel._refresh_free_ai_status(ui)
        self.assertEqual(label.cget("text"), i18n.tr("chat.free_ai_off"))

    def test_long_context_menu_keeps_last_action_reachable(self):
        from blackchpok_ide import widgets, theme
        theme.Theme(self.root)
        self.root.deiconify()
        field = tk.Entry(self.root)
        field.pack()
        field.focus_force()
        self.root.update()
        actions = [Mock() for _ in range(180)]
        widgets.context_menu(field, [(f"Command {i}", action)
                                     for i, action in enumerate(actions)],
                             SimpleNamespace(x_root=20, y_root=20))
        self.root.update()
        menu = widgets._ACTIVE_CONTEXT_MENU
        self.assertIsNotNone(menu)
        self.assertLessEqual(menu.winfo_rooty() + menu.winfo_height(),
                             menu.winfo_screenheight())
        canvas = menu._menu_canvas
        self.assertLess(canvas.yview()[1], 1.0)
        menu._menu_move(-1)
        self.root.update()
        self.assertAlmostEqual(canvas.yview()[1], 1.0, delta=0.02)
        menu._menu_choose()
        actions[-1].assert_called_once_with()
        self.assertTrue(all(action.call_count == 0 for action in actions[:-1]))
        self.assertFalse(widgets.context_menu_open())
        self.assertIsNone(self.root.grab_current())

    def test_context_menu_close_preserves_independent_dialog(self):
        from blackchpok_ide import widgets
        dialog = tk.Toplevel(self.root)
        widgets.context_menu(self.root, [("Action", Mock())],
                             SimpleNamespace(x_root=10, y_root=10))
        widgets.close_context_menu()
        self.assertTrue(dialog.winfo_exists())

    def test_header_stop_targets_site_not_agent_plan(self):
        from blackchpok_ide import commands
        ui = Mock(spec=BlackChpokIDE)
        ui.stop_site = Mock()
        ui.stop_plan = Mock()
        self.assertTrue(BlackChpokIDE.run_command(ui, "run.stop"))
        ui.stop_site.assert_called_once_with()
        ui.stop_plan.assert_not_called()

    def test_night_shift_starts_continuous_authorized_queue(self):
        ui = SimpleNamespace(start_autonomous=Mock())
        BlackChpokIDE.start_night_shift(ui)
        ui.start_autonomous.assert_called_once_with(queue_only=True)
        self.assertFalse(hasattr(ui, "_night_shift_deadline"))

    def test_night_shift_finishes_explicit_graceful_stop_even_without_active_chat(self):
        from blackchpok_ide import autonomous
        engine = SimpleNamespace(active=True, state=autonomous.STATE_STOPPING,
                                 tick=Mock(return_value="stop_finish"))
        ui = SimpleNamespace(autonomous_engine=engine, _autonomous_after="timer",
                             _agent_working=Mock(return_value=False),
                             agent=SimpleNamespace(busy=False), executor=SimpleNamespace(busy=False),
                             _finish_autonomous_stop=Mock(), set_status=Mock())
        ui._finish_autonomous_stop.side_effect = lambda: setattr(engine, "active", False)
        BlackChpokIDE._autonomous_tick(ui)
        engine.tick.assert_called_once_with(busy=False, has_pending=False)
        ui._finish_autonomous_stop.assert_called_once_with()
        self.assertIsNone(ui._autonomous_after)
        ui.set_status.assert_not_called()

    def test_clear_current_chat_requires_confirmation_and_targets_one_chat(self):
        from unittest.mock import patch
        ui = SimpleNamespace(chat_store=Mock(), chat=Mock(),
                             agent=SimpleNamespace(busy=False),
                             autonomous_engine=SimpleNamespace(active=False),
                             _agent_working=Mock(return_value=False),
                             _load_chat_context=Mock(), _refresh_context=Mock(),
                             chat_list=Mock(), _sync_chat_title=Mock(), set_status=Mock())
        ui.chat_store.active.return_value = SimpleNamespace(id="active-chat")
        ui.chat_store.clear_messages.return_value = True
        with patch("blackchpok_ide.main_window.messagebox.askyesno", return_value=False):
            BlackChpokIDE.clear_current_chat(ui)
        ui.chat_store.clear_messages.assert_not_called()
        with patch("blackchpok_ide.main_window.messagebox.askyesno", return_value=True):
            BlackChpokIDE.clear_current_chat(ui)
        ui.chat_store.clear_messages.assert_called_once_with("active-chat")
        ui.chat.show_history.assert_called_once_with([])
        ui._load_chat_context.assert_called_once_with("active-chat")

    def test_restart_uses_same_managed_server_and_waits_until_ready(self):
        from unittest.mock import patch
        server = Mock()
        server.base_url = "http://127.0.0.1:8080/v1"
        server.config.port = 8080
        server.running = True
        server.stop.side_effect = lambda: setattr(server, "running", False)
        server.start.side_effect = lambda: setattr(server, "running", True)
        server.wait_ready.return_value = (True, "ready")
        ui = SimpleNamespace(
            settings=SimpleNamespace(llm=SimpleNamespace(base_url=server.base_url, model="chosen"),
                                     engine=SimpleNamespace(ctx_size=4096)),
            native_runtime=SimpleNamespace(loaded=False),
            _managed_server=server, model_keeper=Mock(), _agent_working=Mock(return_value=False),
            agent=SimpleNamespace(busy=False), autonomous_engine=SimpleNamespace(active=False),
            set_status=Mock(), _invalidate_model_state=Mock(), server_state=Mock(),
            _on_hub_model_ready=Mock(), _ui_call=lambda fn, *args: fn(*args))
        def inline_thread(*, target, **kwargs):
            return SimpleNamespace(start=target)
        with patch("blackchpok_ide.main_window.threading.Thread", side_effect=inline_thread):
            BlackChpokIDE.restart_model_server(ui)
        server.stop.assert_called_once_with()
        server.start.assert_called_once_with()
        server.wait_ready.assert_called_once()
        ui._on_hub_model_ready.assert_called_once_with(server.base_url, "chosen")
        self.assertFalse(ui._model_restart_busy)

    def test_hide_maximized_dock_restores_workspace(self):
        ui = self.ui
        ui._set_dock_maximized(True)
        ui._place_bottom(False)
        self.assertFalse(ui._dock_maximized)
        self.assertFalse(ui._bottom_shown)
        self.assertEqual(ui.h_split.winfo_manager(), "grid")
        self.assertEqual(ui.bottom_tabs.winfo_manager(), "")

    def test_project_results_delegate_exact_artifacts_without_io_or_acceptance(self):
        from pathlib import Path
        from unittest.mock import patch
        from blackchpok_ide import i18n, theme
        from blackchpok_ide.project_results import FileArtifact
        from blackchpok_ide.project_results_view import ProjectResultsView

        theme.Theme(self.root)
        actions = Mock()
        refresh = Mock()
        records = (
            FileArtifact("src/app.py", "present", "a" * 64, 8,
                         source_check="passed", before_state="missing"),
            FileArtifact("src/restored.py", "present", "b" * 64, 8,
                         origin="restored", status="stale"),
            FileArtifact("src/deleted.py", "missing", origin="deleted"),
            FileArtifact("src/unknown.py", "unavailable", origin="unconfirmed",
                         status="unavailable"),
        )
        with patch.object(i18n, "_CURRENT_LANG", "en"), \
             patch.object(Path, "open", side_effect=AssertionError("UI file read")), \
             patch.object(Path, "stat", side_effect=AssertionError("UI file stat")), \
             patch.object(Path, "resolve", side_effect=AssertionError("UI path IO")), \
             patch.object(tk.Toplevel, "__init__", side_effect=AssertionError("Floating result window")):
            view = ProjectResultsView(self.root, on_action=actions, on_refresh=refresh)
            view.pack(fill="both", expand=True)
            self.root.deiconify()
            view.set_results(records, task_status="failed")
            self.root.update()
            self.assertIs(view._root(), self.root)
            self.assertEqual(view.file_list.item("file0", "text"), "src/app.py")
            self.assertIn(i18n.tr("studio.status.failed"), view._outcome.get())
            self.assertIn(i18n.tr("result.check.passed"), view._provenance.get())
            view.buttons["preview"].invoke()
            actions.assert_called_once_with(records[0], "preview")
            view.buttons["diff"].invoke()
            actions.assert_called_with(records[0], "diff")
            view.file_list.selection_set("file1")
            self.root.update()
            self.assertIn(i18n.tr("result.origin.restored"), view._provenance.get())
            self.assertIn(i18n.tr("result.detail.stale"), view._provenance.get())
            # A request is still routed to the worker; the widget cannot
            # decide that a stale revision is safe to open.
            view.buttons["open"].invoke()
            actions.assert_called_with(records[1], "open")
            before = actions.call_count
            view.set_busy(True)
            self.assertEqual(str(view.file_list.cget("selectmode")), "none")
            self.assertFalse(view.select_path(records[0].path))
            view.buttons["open"].invoke()
            view._request("preview")
            self.assertEqual(actions.call_count, before)
            view.set_busy(False)
            self.assertTrue(view.select_path(records[0].path))
            self.assertIs(view.selected_artifact, records[0])
            for row in ("file2", "file3"):
                view.file_list.selection_set(row)
                self.root.update()
                self.assertTrue(view.buttons["preview"].instate(["disabled"]))
                view._request("preview")
            self.assertEqual(actions.call_count, before)
            view.refresh_button.invoke()
            refresh.assert_called_once_with()
            self.assertIn(i18n.tr("studio.status.failed"), view._outcome.get())
            self.assertEqual(records[0].source_check, "passed")
            view.destroy()

    def test_project_results_navigation_reaches_all_retained_revisions(self):
        from dataclasses import replace
        from unittest.mock import patch
        from blackchpok_ide import i18n, theme
        from blackchpok_ide.project_results import FileArtifact, MAX_FILES
        from blackchpok_ide.project_results_view import ProjectResultsView, MAX_VISIBLE_FILES

        theme.Theme(self.root)
        records = tuple(FileArtifact(f"src/file{n}.py", "present", "a" * 64, 8)
                        for n in range(MAX_FILES))
        actions = Mock()
        with patch.object(i18n, "_CURRENT_LANG", "en"):
            view = ProjectResultsView(self.root, on_action=actions)
            view.set_results(records, truncated=True)
            self.assertEqual(len(view.file_list.get_children()), MAX_VISIBLE_FILES)
            view.next_button.invoke()
            self.assertIs(view.selected_artifact, records[MAX_VISIBLE_FILES])
            self.assertTrue(view.select_path(records[-1].path))
            view.buttons["open"].invoke()
            actions.assert_called_once_with(records[-1], "open")
            view.show_text("old revision")
            view.set_busy(True)
            view.previous_button.invoke()
            self.assertFalse(view.select_path(records[0].path))
            self.assertIs(view.selected_artifact, records[-1])
            view.set_busy(False)
            view.set_results(tuple(reversed(records)), truncated=True)
            self.assertIs(view.selected_artifact, records[-1])
            self.assertIn("old revision", view.content.get("1.0", "end-1c"))
            changed = replace(records[-1], status="stale")
            view.set_results((changed,) + records[:-1], truncated=True)
            self.assertIs(view.selected_artifact, changed)
            self.assertNotIn("old revision", view.content.get("1.0", "end-1c"))
            self.assertIn(i18n.tr("result.latest_retained"), view._count.get())
            view.clear()
            self.assertIsNone(view.selected_artifact)
            self.assertTrue(view.next_button.instate(["disabled"]))
            view.destroy()

    def test_project_results_embedded_draft_language_stale_and_bounded_content(self):
        from dataclasses import replace
        from unittest.mock import patch
        from blackchpok_ide import i18n, theme
        from blackchpok_ide.project_results import FileArtifact
        from blackchpok_ide.project_results_view import (
            ProjectResultsView, MAX_VISIBLE_FILES, MAX_TEXT_BYTES)

        theme.Theme(self.root)
        records = tuple(FileArtifact(f"src/file{index}.py", "present", "a" * 64, 8)
                        for index in range(MAX_VISIBLE_FILES + 2))
        with patch.object(i18n, "_CURRENT_LANG", "uk"), patch.object(i18n, "_persist_language"), \
             patch.object(tk.Toplevel, "__init__", side_effect=AssertionError("Floating draft window")):
            i18n.register_window(self.root)
            view = ProjectResultsView(self.root, on_action=Mock())
            view.pack(fill="both", expand=True)
            self.root.deiconify()
            view.set_results(records, task_status="paused", truncated=True)
            self.root.update()
            self.assertEqual(len(view.file_list.get_children()), MAX_VISIBLE_FILES)
            self.assertIn(i18n.tr("result.file_range", first=1, last=MAX_VISIBLE_FILES, total=len(records)),
                          view._count.get())
            self.assertIn(i18n.tr("result.latest_retained"), view._count.get())
            view.show_draft("src/file0.py", "print('чернетка 🐈')\n" * MAX_TEXT_BYTES)
            self.assertLessEqual(len(view._content[1].encode("utf-8")), MAX_TEXT_BYTES)
            for language in ("en", "uk"):
                i18n.set_lang(language)
                self.root.update()
                text = view.content.get("1.0", "end-1c")
                self.assertIn(i18n.tr("result.draft_note"), text)
                self.assertIn(i18n.tr("result.truncated_text", count=MAX_TEXT_BYTES), text)
                self.assertIn("чернетка 🐈", text)
                self.assertEqual(view.buttons["preview"].cget("text"),
                                 i18n.tr("result.action.preview"))
                self.assertIn(i18n.tr("studio.status.paused"), view._outcome.get())
            self.assertEqual(str(view.content.cget("state")), "disabled")
            self.assertTrue(view.content.bind("<Tab>"))
            self.assertTrue(view.file_list.bind("<Return>"))
            self.assertTrue(view.buttons["open"].bind("<Return>"))
            view.clear_draft()
            self.assertNotIn("чернетка 🐈", view.content.get("1.0", "end-1c"))
            view.show_text("old revision content", title="src/file0.py")
            view.show_status(message_id="result.opened", path="src/file0.py")
            i18n.set_lang("en")
            self.root.update()
            self.assertEqual(view._status.get(), i18n.tr("result.opened", path="src/file0.py"))
            self.assertIn("old revision content", view.content.get("1.0", "end-1c"))
            view.set_results((replace(records[0], status="stale"),), task_status="paused")
            self.root.update()
            self.assertNotIn("old revision content", view.content.get("1.0", "end-1c"))
            view.show_diff("src/file0.py", "--- before\n+++ after\n-old\n+new\n")
            self.assertTrue(view.content.tag_ranges("added"))
            self.assertTrue(view.content.tag_ranges("removed"))
            view.show_status(i18n.tr("result.preview_unavailable"), clear_content=True)
            self.assertNotIn("+new", view.content.get("1.0", "end-1c"))
            i18n.set_lang("en")
            self.root.update()
            self.assertEqual(view._status.get(), i18n.tr("result.preview_unavailable"))
            view.clear()
            self.assertFalse(view.file_list.get_children())
            self.assertIsNone(view.selected_artifact)
            self.assertEqual(view._outcome.get(), i18n.tr("result.acceptance_separate"))
            binding = view._language_binding
            view.destroy()
            self.assertIsNone(view._language_binding)
            self.assertNotIn(binding, self.root.bind(i18n.LANGUAGE_CHANGED) or "")
            i18n.set_lang("uk")
            self.root.update()

    def test_task_center_opens_partial_results_and_refreshes_cached_artifacts(self):
        from dataclasses import replace
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import patch
        from blackchpok_ide import queue_engine, theme, i18n
        from blackchpok_ide.project_results import FileArtifact, serialize_artifacts
        from blackchpok_ide.task_center import TaskCenter

        records = (
            FileArtifact("nested/result.py", "present", "a" * 64, 8, origin="restored"),
            FileArtifact("nested/deleted.py", "missing", origin="deleted"),
            FileArtifact("nested/unknown.py", "unavailable", origin="unconfirmed", status="unavailable"),
        )
        with TemporaryDirectory() as temp, patch.object(i18n, "_CURRENT_LANG", "en"), \
             patch.object(i18n, "_persist_language"):
            queue = queue_engine.TaskQueue(Path(temp) / "queue.json")
            task = queue.add("Review interrupted output", chat_id="one")
            task.result_files = serialize_artifacts(records)
            task.result_files_truncated = True
            task.recovery_required = True
            task.status = queue_engine.PAUSED
            self.assertEqual(task.files_changed, [])
            owner = ["one"]
            show = Mock()
            panel = TaskCenter(self.root, theme.Theme(self.root), queue,
                               chat_id_provider=lambda: owner[0], on_show_results=show)
            panel.pack(fill="both", expand=True)
            self.root.deiconify()
            self.root.update()
            panel.select(task.id)
            i18n.register_window(self.root)

            def details():
                return "\n".join(str(child.cget("text")) for child in panel.detail_body.winfo_children()
                                 if isinstance(child, tk.Label))

            def review_button():
                return next(child for child in panel.detail_body.winfo_children()
                            if isinstance(child, ttk.Button) and child.cget("text") == i18n.tr("result.review"))

            for language in ("uk", "en"):
                i18n.set_lang(language)
                self.root.update()
                self.assertIn(i18n.tr("result.cached_note"), details())
                self.assertIn(i18n.tr("result.latest_retained"), details())
                self.assertIn("nested/deleted.py", details())
                self.assertIn("nested/unknown.py", details())
                review_button().invoke()
                show.assert_called_with(task, "")
            history_length = len(task.history)
            task.result_files = serialize_artifacts((replace(records[0], status="missing"),))
            task.result_files_truncated = False
            with patch("sqlite3.connect", side_effect=AssertionError("UI journal read")):
                panel.refresh()
            self.assertIn(i18n.tr("result.state.missing"), details())
            self.assertNotIn("nested/deleted.py", details())
            self.assertNotIn(i18n.tr("result.latest_retained"), details())
            self.assertEqual(len(task.history), history_length)
            panel._open_named("nested/result.py", task)
            show.assert_called_with(task, "nested/result.py")
            calls = show.call_count
            owner[0] = "other-chat"
            panel._open_files(task)
            panel._open_named("nested/result.py", task)
            self.assertEqual(show.call_count, calls)
            self.assertEqual(task.status, queue_engine.PAUSED)
            self.assertTrue(task.recovery_required)
            panel.destroy()

    def test_real_chat_files_dock_keeps_selected_task_file_and_draft_embedded(self):
        import hashlib
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import patch
        from blackchpok_ide import config, i18n, theme, queue_engine
        from blackchpok_ide.agent_tools import ToolRegistry
        from blackchpok_ide.chat_panel import ChatPanel
        from blackchpok_ide.project_results import FileArtifact, serialize_artifacts

        with TemporaryDirectory() as temp, patch.dict("os.environ", {
                "BLACKCHPOK_HOME": str(Path(temp) / "profile"), "BLACKCHPOK_NO_SAVE": "1"}), \
             patch.object(i18n, "_CURRENT_LANG", "en"), patch.object(i18n, "_persist_language"):
            workspace = (Path(temp) / "project").resolve()
            workspace.mkdir()
            records = []
            for path, text in (("first.py", "first result\n"), ("nested/second.py", "second result\n")):
                target = workspace / path
                target.parent.mkdir(parents=True, exist_ok=True)
                # Evidence commits exact bytes; avoid Windows newline translation.
                target.write_bytes(text.encode("utf-8"))
                records.append(FileArtifact(path, "present", hashlib.sha256(text.encode()).hexdigest(),
                                            len(text.encode()), origin="restored"))
            settings = config.Settings(workspace=str(workspace), project_chosen=True)
            panel = ChatPanel(self.root, theme.Theme(self.root), settings, ToolRegistry(workspace))
            self.ui.main_area.pack_forget()
            panel.pack(fill="both", expand=True)
            self.root.geometry("1000x1050")
            self.root.deiconify()
            self.root.update()
            i18n.register_window(self.root)
            task = SimpleNamespace(id="task", chat_id="one", operation_chat_id="one",
                operation_workspace=str(workspace), operation_dispatch_id="dispatch",
                result_files=serialize_artifacts(records), result_files_truncated=True,
                status=queue_engine.PAUSED)
            callbacks = []
            workers = []
            host = SimpleNamespace(chat=panel, settings=settings, app=None,
                agent=SimpleNamespace(_project_turn_id="turn"), _active_chat_id=lambda: "one",
                task_queue=SimpleNamespace(get=lambda task_id: task if task_id == task.id else None),
                set_status=Mock(), tabs=SimpleNamespace(by_path=Mock(return_value=None)), open_path=Mock(),
                _ui_call=lambda function, *args: callbacks.append((function, args)))
            host._project_result_scope_current = lambda scope: BlackChpokIDE._project_result_scope_current(host, scope)
            host._project_result_action = lambda *args: BlackChpokIDE._project_result_action(host, *args)
            host._refresh_project_results = lambda: BlackChpokIDE._refresh_project_results(host)
            panel.on_project_action = host._project_result_action
            panel.on_project_refresh = host._refresh_project_results

            def thread(*, target, **kwargs):
                return SimpleNamespace(start=lambda: workers.append(target))

            with patch("blackchpok_ide.main_window.threading.Thread", side_effect=thread), \
                 patch.object(tk.Toplevel, "__init__", side_effect=AssertionError("Result inspection opened a floating window")):
                BlackChpokIDE._show_task_project_results(host, task, "nested/second.py")
                self.root.update()
                view = panel.project_results_view
                self.assertIs(view.master, panel.thoughts_dock)
                self.assertIs(view.winfo_toplevel(), self.root)
                self.assertEqual(panel._timeline_mode, "files")
                self.assertTrue(view.winfo_ismapped())
                self.assertEqual(view.selected_artifact.path, "nested/second.py")
                self.assertIn("nested/second.py", view._provenance.get())
                self.assertIn(i18n.tr("result.latest_retained"), view._count.get())
                self.assertEqual(len(workers), 1)
                workers.pop()()
                self.assertEqual(len(callbacks), 1)
                callback, args = callbacks.pop()
                callback(*args)
                self.root.update()
                self.assertEqual(view.selected_artifact.path, "nested/second.py")
                self.assertIn("nested/second.py", view._provenance.get())
                self.assertEqual(view.content.get("1.0", "end-1c"), "second result\n")
                host.open_path.assert_called_once_with(workspace / "nested/second.py",
                    content_snapshot=("second result\n", "utf-8"))
                panel._set_timeline_size(10, 180)
                self.assertEqual(int(view.content.cget("height")), 10)
                panel._show_timeline("commands")
                self.root.update()
                self.assertFalse(view.winfo_ismapped())
                panel._show_timeline("files")
                self.root.update()
                self.assertEqual(view.content.get("1.0", "end-1c"), "second result\n")
                BlackChpokIDE._apply_live_edit(host, dict(workspace=str(workspace),
                    chat_id="one", task_id="task", dispatch_id="dispatch", turn_id="turn",
                    path="nested/proposal.py", content="print('not saved')\n"))
                self.root.update()
                self.assertIn(i18n.tr("result.draft_note"), view.content.get("1.0", "end-1c"))
                self.assertFalse((workspace / "nested/proposal.py").exists())
                for language in ("uk", "en"):
                    i18n.set_lang(language)
                    self.root.update()
                    self.assertEqual(view._content_title.get(),
                                     i18n.tr("result.content.draft", path="nested/proposal.py"))
                panel.clear_project_results()
                self.assertEqual(panel._project_result_scope, {})
                self.assertEqual(panel._project_result_rows, ())
                self.assertNotIn("not saved", view.content.get("1.0", "end-1c"))
                self.assertEqual(task.status, queue_engine.PAUSED)
            panel.cancel_events()
            panel.destroy()


if __name__ == "__main__":
    unittest.main()
