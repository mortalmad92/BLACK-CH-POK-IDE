"""Linux CI-only actual window smoke, with disposable home and no live providers.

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
    if not sys.platform.startswith("linux") or os.environ.get("GITHUB_ACTIONS") != "true":
        raise RuntimeError("This smoke is reserved for a disposable Linux CI runner.")
    repo = Path(__file__).resolve().parents[1]
    sys.path.insert(0, str(repo))
    with tempfile.TemporaryDirectory(prefix="blackchpok-smoke-") as folder:
        root = Path(folder)
        home = root / "home"
        workspace = root / "project"
        home.mkdir()
        workspace.mkdir()
        (workspace / "fixture.py").write_text("print('synthetic fixture')\n", encoding="utf-8")
        for name, value in {
            "HOME": home, "USERPROFILE": home, "APPDATA": root / "appdata",
            "XDG_CONFIG_HOME": root / "config", "XDG_DATA_HOME": root / "data",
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
                    self.open_live_studio()
                    self.update_idletasks()
                    studio = self.live_studio
                    assert studio.winfo_toplevel() is self
                    assert str(studio) in self.h_split.panes()
                    assert self.h_split.panes()[0] == str(self.conversation_host)
                    for lang, label in (("en", "Collapse"), ("uk", "Згорнути")):
                        i18n.set_lang(lang)
                        self.update()
                        assert studio._labels["close"].get() == label
                    self.close_live_studio()
                    self.update()
                    assert str(studio) not in self.h_split.panes()
                    assert studio._timer is None
                    self.open_live_studio()
                    self.update()
                    assert self.live_studio is studio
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
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
