"""Actual window smoke for Linux CI and opt-in Windows acceptance, with disposable home and no live providers.

This is a UI lifecycle check, not a model, GPU, wallet or production-network
acceptance test. Do not run against a user's real home or workspace.
"""
from __future__ import annotations

import os
from pathlib import Path
import sys
import tempfile
from time import monotonic
import traceback
from unittest.mock import patch


def main() -> int:
    linux_ci = sys.platform.startswith("linux") and os.environ.get("GITHUB_ACTIONS") == "true"
    windows_trial = sys.platform == "win32" and sys.argv[1:] == ["--windows-isolated"]
    if not (linux_ci or windows_trial):
        raise RuntimeError("Use Linux CI or explicitly select --windows-isolated on Windows.")
    with tempfile.TemporaryDirectory(prefix="blackchpok-smoke-") as folder:
        if windows_trial:
            # Native process locks and log handles live until interpreter exit.
            from multiprocessing import get_context
            process = get_context("spawn").Process(target=verify, args=(Path(folder), True))
            process.start()
            process.join(90)
            if process.is_alive():
                process.terminate()
                process.join()
                raise RuntimeError("Windows window smoke timed out")
            return process.exitcode or 0
        verify(Path(folder), False)
    return 0


def verify_workspace_tools(window, workspace: Path) -> None:
    window.open_path(workspace / "fixture.py")
    for key in ("chats", "queue", "rag", "mcp", "neuromesh", "tools", "explorer"):
        window.show_side(key)
        window.update_idletasks()
        assert window._side_widgets[key].winfo_ismapped(), key
    for key in ("terminal", "search", "tasks", "hub"):
        window.show_bottom(key)
        window.update()
        assert window.tool_windows.panels[key].winfo_viewable(), key
        window.tool_windows.hide(key)
    window.project_search.search_for("synthetic fixture")
    assert len(window.project_search.results.get_children()) == 1
    window.rag_service.index(extensions=".py", max_files=1)
    answer = window.rag_service.search("synthetic fixture")
    assert any(hit.path == "fixture.py" for hit in answer.hits), answer
    window.memory.remember("synthetic observatory", with_vector=False)
    assert window.memory.search("synthetic observatory")["count"] >= 1
    window.terminal.run("echo synthetic-receipt > terminal-result.txt")
    receipt = workspace / "terminal-result.txt"
    deadline = monotonic() + 8
    while monotonic() < deadline and not (receipt.exists() and receipt.stat().st_size):
        window.update()
        window.tk.call("after", 10)
    assert b"synthetic-receipt" in receipt.read_bytes().replace(b"\x00", b"")
    assert window.new_chat_session(workspace)
    first = window._active_chat_id()
    window.agent.state.constraints.append("no_commands")
    window.chat_store.append("user", "synthetic history marker", chat_id=first)
    assert window.new_chat_session(workspace)
    assert first != window._active_chat_id()
    assert "no_commands" not in window.agent.state.constraints
    window.open_chat(first)
    assert window._active_chat_id() == first
    assert "no_commands" in window.agent.state.constraints
    assert any(m.text == "synthetic history marker" for m in window.chat_store.active().messages)


def verify(root: Path, windows_trial: bool) -> None:
    repo = Path(__file__).resolve().parents[1]
    sys.path.insert(0, str(repo))
    home = root / "home"
    workspace = root / "project"
    home.mkdir()
    workspace.mkdir()
    (workspace / "fixture.py").write_text("print('synthetic fixture')\n", encoding="utf-8")
    for name, value in {
        "HOME": home, "USERPROFILE": home, "APPDATA": root / "appdata",
        "LOCALAPPDATA": root / "local", "XDG_CONFIG_HOME": root / "config", "XDG_DATA_HOME": root / "data",
        "XDG_CACHE_HOME": root / "cache", "BLACKCHPOK_HOME": root / "profile",
        "BLACKCHPOK_VAULT_DIR": root / "no-drive-vault",
    }.items():
        os.environ[name] = str(value)
    os.environ["BLACKCHPOK_NO_SAVE"] = "1"

    from blackchpok_ide import config, i18n, main_window, run
    from blackchpok_ide import lockfile
    settings = config.Settings()
    settings.remember_workspace(str(workspace))
    settings.first_run_done = True
    settings.engine.auto_start = False
    settings.mcp.enabled = False
    # enabled is a derived read-only property, not a setting.
    settings.cloud.api_key = ""
    settings.cloud.base_url = ""
    settings.cloud.provider = ""
    assert not settings.cloud.enabled
    settings.ui.restore_session = False
    settings.save(path=config.settings_path())
    persisted = config.Settings.load()
    assert persisted.first_run_done and not persisted.engine.auto_start
    assert not persisted.mcp.enabled and not persisted.cloud.enabled
    assert not persisted.ui.restore_session
    assert Path(persisted.workspace).resolve() == workspace.resolve()
    window_type = main_window.BlackChpokIDE
    errors = []
    completed = []
    start = monotonic()

    class SmokeWindow(window_type):
        def __init__(self, settings):
            super().__init__(settings)
            self.after(1800, self.verify_window)

        def report_callback_exception(self, exc_type, value, tb):
            errors.append(exc_type.__name__)
            traceback.print_exception(exc_type, value, tb)

        def verify_window(self):
            try:
                if errors:
                    raise AssertionError("Startup callback errors")
                assert self.winfo_viewable(), "Main window not visible"
                assert self.has_project(), "Fixture project not selected"
                assert self._project_root() == workspace.resolve()
                assert self.swarm_p2p is None, "Legacy network activated"
                with lockfile.Lock() as contender:
                    assert not contender, "Second instance acquired running IDE profile"
                self.hide_welcome()
                self.set_view("workspace")
                if windows_trial:
                    verify_workspace_tools(self, workspace)
                if not self._active_chat_id():
                    assert self.new_chat_session(workspace), "Fixture chat not created"
                assert self._active_chat_id(), "Fixture chat has no owner"
                # Live Studio now belongs to the active conversation, not
                # a separate IDE pane. Attach an inert synthetic session.
                from blackchpok_ide.codemesh_mixed_coordinator import MixedCoordinator
                from blackchpok_ide.codemesh_session import MeshSession
                from blackchpok_ide.live_studio import LiveStudio
                self.open_live_studio()
                self.update_idletasks()
                assert self.h_split.panes()[0] == str(self.conversation_host)
                assert getattr(self, "_studio_message_card", None) is None
                session = MeshSession(object.__new__(MixedCoordinator))
                owner = self._active_chat_id()
                self.attach_live_studio_session(session, chat_id=owner)
                self.update()
                card = self._studio_message_card
                studio = next(child for child in card.content.winfo_children()
                              if isinstance(child, LiveStudio))
                assert studio.winfo_toplevel() is self
                assert str(studio) not in self.h_split.panes()
                assert studio._session is session and studio._session_chat == owner
                for lang, label in (("en", "Collapse"), ("uk", "Згорнути")):
                    i18n.set_lang(lang)
                    self.update()
                    assert studio._labels["close"].get() == label
                self.close_live_studio()
                self.update()
                assert not studio.winfo_exists()
                assert studio._timer is None
                assert self._studio_message_card is None
                self.attach_live_studio_session(session, chat_id=owner)
                self.update()
                assert self._studio_message_card is not None
                self.attach_live_studio_session(None)
                self.update()
                assert self._studio_message_card is None
                assert not errors, "Tk callback errors"
                completed.append(True)
                print(f"IDE_SMOKE_WINDOW_OK elapsed_s={monotonic()-start:.3f}", flush=True)
            except Exception:
                errors.append("window verification")
                traceback.print_exc()
            finally:
                self.on_close()

    # Explicitly isolate external providers and background hardware/process
    # actions. Real application shell, startup callbacks, lock, project,
    # Studio, localization, normal close and Tk event loop remain active.
    with patch.object(main_window, "BlackChpokIDE", SmokeWindow), \
         patch.object(window_type, "probe_providers", lambda *a, **k: None), \
         patch.object(window_type, "_auto_setup_in_background", lambda self: None), \
         patch.object(window_type, "_cleanup_orphans_quietly", lambda self: None):
        result = run(str(workspace))
    if result or errors or not completed:
        raise RuntimeError(f"IDE smoke failed: exit={result}, errors={errors}")
    assert not lockfile.lock_path().exists(), "IDE metadata was not released"
    with lockfile.Lock() as reopened:
        assert reopened, "IDE native guard was not released"
    print("IDE_SMOKE_NORMAL_CLOSE_OK", flush=True)


if __name__ == "__main__":
    raise SystemExit(main())
