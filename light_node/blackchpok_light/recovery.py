"""Privacy migration: routing endpoints are volatile, never stored by the node.

Remove only exact previous-version disposable contact snapshots and staging
files in the managed private profile. No secure erasure claim on SSD.
"""
import os
import re
from pathlib import Path
from .file_io import _regular, sync_directory

_LEGACY = re.compile(r"(?:contacts-[0-9a-f]{64}-[01]\.json|\.contact-stage-[a-z0-9_]{8})")

def purge_legacy_contact_cache(profile):
    profile = Path(profile)
    removed = 0
    # No reading or parsing of old IP records. Fail closed on suspicious
    # matching paths; do not delete unrelated files or follow links.
    with os.scandir(profile) as entries:
        for entry in entries:
            if not _LEGACY.fullmatch(entry.name):
                continue
            if removed >= 1024:
                raise PermissionError("Too many legacy contact files")
            path = profile / entry.name
            _regular(path.lstat(), True)
            path.unlink()
            removed += 1
    if removed:
        sync_directory(profile)
    return removed
