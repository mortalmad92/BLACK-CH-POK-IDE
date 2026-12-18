# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: Validate workspace before attaching telemetry or importing GUI.
"""BlackChpok IDE — локальна IDE з агентом у стилі сучасної IDE.

Публічний API пакета: налаштування, запуск вікна, версія.
"""

from __future__ import annotations

import os
import sys

from .config import APP_NAME, APP_VERSION, Settings, setup_logging

__all__ = ["APP_NAME", "APP_VERSION", "Settings", "setup_logging", "run"]


def run(workspace: str = "", *, overnight_migration: bool = False) -> int:
    """Запустити IDE. Використовується з main.py і з .exe.

    Другий запуск не піднімає другий рушій: файл-замок
    (:mod:`blackchpok_ide.lockfile`) не дає двом копіям ділити VRAM.
    """
    from . import hidpi

    # Ідемпотентно: main.py уже міг викликати, але шлях через ``.exe``
    # і прямі виклики ``run()`` теж мають отримати чіткий рендер.
    hidpi.enable()

    from . import lockfile

    lock = lockfile.Lock(workspace)
    if not lock.acquire():
        other = lock.other
        detail = other.describe() if other is not None else lock.error
        print(f"{APP_NAME}: {detail}", file=sys.stderr)
        return 2
    from contextlib import ExitStack
    resources = ExitStack()
    try:
        setup_logging()
        from pathlib import Path
        from .chat_store import ChatStore
        from .workspace_binding import startup_workspace

        settings = Settings.load()
        active = ChatStore().active() if not workspace else None
        try:
            folder = startup_workspace(
                explicit=workspace, saved=settings.workspace,
                chosen=settings.project_chosen,
                active_binding=getattr(active, "workspace", ""),
                installation=Path(__file__).resolve().parent.parent)
        except (OSError, ValueError) as exc:
            print(f"{APP_NAME}: {exc}", file=sys.stderr)
            return 2
        if folder is None:
            # Neutral UI state: no selected workspace, no automatic folder
            # creation, no migration of a chat whose project disappeared.
            settings.workspace = str(Path.home())
            settings.project_chosen = False
        else:
            settings.remember_workspace(str(folder))
        # Do not attach telemetry or import the GUI for an invalid workspace.
        from .telemetry_store import telemetry_session
        from .swarm_mesh import GLOBAL_TPS_TELEMETRY
        resources.enter_context(telemetry_session(lock.profile_directory, GLOBAL_TPS_TELEMETRY))
        from .main_window import launch

        # Importing the package or refusing a duplicate IDE must not run
        # startup diagnostics against a profile owned by another instance.
        if os.environ.get("BLACKCHPOK_NO_SAVE", "").strip().lower() not in {"1", "true", "yes"}:
            from .self_diagnostics import start_background_diagnostics
            diagnostics = start_background_diagnostics(lock.profile_directory / "diagnostic_report.log")
            resources.callback(diagnostics.cancel_publication)
        if overnight_migration:
            return launch(settings, overnight_migration=True)
        return launch(settings)
    finally:
        try:
            resources.close()
        finally:
            lock.release()

try:
    from .cli_logger import setup_clean_terminal_logging
    setup_clean_terminal_logging()
except Exception:
    pass
