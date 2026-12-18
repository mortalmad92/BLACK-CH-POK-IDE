# CHPOK-STABLE-REVIEW: 2026-12-16 | scoped-static-reviewed; runtime-tests=pending
# Pass 141: protect live desktop and MCP admission modules from direct IDE writes.
# Scope: SEC-01 protect installed Polyglot execution gate and point-edit trust boundary.
"""Protect the running Guardian's code from direct IDE file tools.

Not an OS ACL or a defense against arbitrary host shell execution. Separate
development checkouts are intentionally not protected by this live-path check.
"""
import os
from pathlib import Path

_PACKAGE = Path(__file__).resolve().parent
_NAMES = ("skill_security.py", "endpoint_security.py", "guardian_sandbox.py",
          "guardian_integrity.py", "guardian_skill_import.py", "guardian_npm_install.py", "guardian_npm_shims.py", "guardian_npm_installed.py", "guardian_npm_artifacts.py", "guardian_npm.py", "guardian_dependencies.py", "env_setup.py", "guardian_quarantine.py", "guardian_launch.py", "web_server.py", "polyglot_live.py", "codemesh_sandbox.py", "skills.py", "skills_panel.py",
          "permissions.py", "agent.py", "agent_tools.py", "extensions.py",
          "main_window.py", "selfrepair.py", "computer_use.py", "computer_use_agent.py",
          "computer_use_windows.py", "computer_use_panel.py", "mcp_client.py",
          "mcp_supervisor.py", "mcp_watch.py",
          "codemesh_delivery_controller.py", "codemesh_delivery_host.py",
          "codemesh_delivery_recovery.py", "codemesh_provisioning.py",
          "operation_journal.py", "workspace.py", "point_edit.py",
          "scoped_code_edit.py", "git_repo.py", "task_operations.py", "task_lifecycle.py",
          "autonomous.py", "queue_engine.py", "semantic_router.py", "tool_specs.py",
          "tool_lazy.py", "project_results.py", "file_evidence.py")
_PROTECTED = tuple(_PACKAGE / name for name in _NAMES)
_RUNTIME_DIRECTORIES = set()

def protect_runtime_directory(path: Path) -> None:
    """Register app-owned stores, never arbitrary project paths from a model."""
    _RUNTIME_DIRECTORIES.add(path.resolve())


def protected_write(path: Path | str) -> bool:
    """Reject direct modifications to live security files and their ancestors."""
    try:
        lexical = Path(os.path.abspath(path))
        target = lexical.resolve()
        for folder in tuple(_RUNTIME_DIRECTORIES):
            if any(item == folder or item in folder.parents or folder in item.parents
                   for item in (lexical, target)):
                return True
        for protected in _PROTECTED:
            # Guard both the installed directory entry and the resolved
            # object, including installations that contain symbolic links.
            for candidate in (protected, protected.resolve()):
                if any(item == candidate or item in candidate.parents
                       for item in (lexical, target)):
                    return True
        if target.is_file():
            for protected in _PROTECTED:
                if protected.is_file() and target.samefile(protected):
                    return True
        # Existing backups may themselves be links to a protected file.
        backup = target.with_suffix(target.suffix + ".bak")
        if backup.exists() or backup.is_symlink():
            resolved = backup.resolve()
            if resolved in _PROTECTED:
                return True
            if resolved.is_file() and any(p.is_file() and resolved.samefile(p) for p in _PROTECTED):
                return True
        return False
    except (OSError, ValueError, RuntimeError):
        return True
