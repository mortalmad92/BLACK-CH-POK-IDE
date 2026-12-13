# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: Validate timeout and cancellation before starting an isolated execution.
"""Explicitly provisioned Guardian custom-tool sandbox. Never falls back to host execution."""
from __future__ import annotations

import logging
import os
import sys
from threading import Lock

from .codemesh_sandbox import DockerSandbox, SandboxProfile, BackendReleaseUncertain

LOG = logging.getLogger(__name__)
# Read once from the host environment; not from project files or tool arguments.
_CONFIG = (os.environ.get("BLACKCHPOK_GUARDIAN_DOCKER", ""),
           os.environ.get("BLACKCHPOK_GUARDIAN_IMAGE", ""),
           os.environ.get("BLACKCHPOK_GUARDIAN_APPROVED", ""))
_LOCK = Lock()
_BACKEND = None
_UNCERTAIN = False


def run(payload: bytes, *, timeout: int = 60, stop=None) -> tuple[bool, str]:
    """Use an operator-approved local Linux container with no host mounts/network."""
    global _BACKEND, _UNCERTAIN
    if type(timeout) is not int or not 1 <= timeout <= 60:
        return False, "Guardian: invalid sandbox timeout."
    if stop is not None and not callable(stop):
        return False, "Guardian: invalid cancellation callback."
    executable, image, approved = _CONFIG
    if approved != "1" or not executable or not image:
        return False, "Guardian: isolated execution unavailable. Configure a reviewed local sandbox; no host fallback."
    if not _LOCK.acquire(blocking=False):
        return False, "Guardian: isolated execution is busy."
    try:
        if _UNCERTAIN:
            return False, "Guardian: previous sandbox cleanup uncertain; operator inspection required."
        if stop is not None and stop():
            return False, "Guardian: sandbox canceled."
        if _BACKEND is None:
            endpoint = ("npipe:////./pipe/dockerDesktopLinuxEngine" if sys.platform == "win32"
                        else "unix:///var/run/docker.sock")
            profile = SandboxProfile(image=image, entrypoint="/opt/blackchpok/guardian_harness.py",
                                     memory_mib=256, timeout_seconds=60, output_bytes=65536)
            _BACKEND = DockerSandbox(executable, endpoint, profile, approved=True)
        # Retain the same backend and cleanup fence across calls. A shorter
        # requested timeout is enforced via the stop callback as well.
        from time import monotonic
        deadline = monotonic() + timeout
        result = _BACKEND.run(payload, lambda: monotonic() >= deadline or
                              (callable(stop) and stop()))
        if result.status != "completed":
            return False, "Guardian: sandbox " + result.status
        return True, result.body.decode("utf-8", errors="replace")[:20000]
    except BackendReleaseUncertain:
        _UNCERTAIN = True
        return False, "Guardian: sandbox cleanup uncertain; subsequent runs blocked."
    except Exception:
        LOG.warning("Guardian sandbox unavailable or failed", exc_info=True)
        return False, "Guardian: isolated execution failed; no host fallback."
    finally:
        _LOCK.release()
