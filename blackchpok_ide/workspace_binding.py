# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: Reject invalid/deleted workspaces before selecting saved chats and check every participant.
"""Workspace identity and startup selection; no UI or model side effects."""
from __future__ import annotations

from pathlib import Path

from .chat_store import same_folder


def startup_workspace(*, explicit="", saved="", chosen=False,
                      active_binding="", installation=None) -> Path | None:
    """Explicit project wins; otherwise resume the active chat's own folder.

    A missing bound project must not silently fall back to another directory.
    First launch and invalid saved selection return an unselected workspace.
    """
    def available(raw):
        if not str(raw or "").strip():
            return None
        try:
            folder = Path(raw).resolve()
            if not folder.is_dir():
                return None
            if installation is not None:
                installed = Path(installation).resolve()
                if folder == installed or installed in folder.parents:
                    return None
            return folder
        except (OSError, ValueError, RuntimeError, TypeError):
            return None

    if str(explicit or "").strip():
        folder = available(explicit)
        if folder is None:
            raise ValueError(f"Invalid or unavailable workspace: {explicit}")
        return folder
    if str(active_binding or "").strip():
        return available(active_binding)
    return available(saved) if chosen else None


def select_workspace_chat(store, workspace):
    """Select only a matching chat or an empty draft; never rebind history."""
    # A deleted/invalid project cannot be used to reopen historical chat state.
    try:
        ready = bool(str(workspace or "").strip()) and Path(workspace).is_dir()
    except (OSError, ValueError, RuntimeError, TypeError):
        ready = False
    if not ready:
        if store.active_id:
            store.set_active("")
        return None
    active = store.active()
    if active is not None and same_folder(active.workspace, workspace):
        return active
    matching = next((chat for chat in store.visible()
                     if same_folder(chat.workspace, workspace)), None)
    target = matching.id if matching is not None else ""
    if store.active_id != target:
        store.set_active(target)
    return matching


def workspace_matches(bound, *paths) -> bool:
    """All participants must identify the existing, explicitly bound folder."""
    if not str(bound or "").strip():
        return False
    try:
        return Path(bound).is_dir() and all(
            str(path or "").strip() and Path(path).is_dir()
            and same_folder(bound, str(path))
            for path in paths)
    except (OSError, ValueError, RuntimeError, TypeError):
        return False
