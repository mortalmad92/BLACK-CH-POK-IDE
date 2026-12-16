"""Bounded, disposable signed-contact cache. No keys, funds or uptime evidence."""
from __future__ import annotations
import hashlib
import json
import os
from pathlib import Path
import tempfile
import time

from cryptography.exceptions import InvalidSignature
from .file_io import read_bytes, sync_directory, _selected, _regular
from .mesh_directory import MAX_RECORDS, verify_contact

MAX_BYTES = 512 * 1024
SAVE_INTERVAL = 120

def _canonical(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"),
                      ensure_ascii=True, allow_nan=False).encode("ascii")

def _unique(pairs):
    result = {}
    for k, v in pairs:
        if k in result:
            raise ValueError("Duplicate field")
        result[k] = v
    return result

def _replace(source, target):
    # Windows write-through rename; POSIX requires a directory sync too.
    if os.name == "nt":
        import ctypes
        from ctypes import wintypes
        move = ctypes.WinDLL("kernel32.dll", use_last_error=True).MoveFileExW
        move.argtypes = [wintypes.LPCWSTR, wintypes.LPCWSTR, wintypes.DWORD]
        move.restype = wintypes.BOOL
        if not move(str(source), str(target), 0x1 | 0x8):
            raise ctypes.WinError(ctypes.get_last_error())
    else:
        os.replace(source, target)
        sync_directory(target.parent)

class ContactRecovery:
    """Two alternating slots; only changed contacts are written, at most
    once per interval during service. Corruption is never authority."""
    def __init__(self, directory, profile, *, clock=time.monotonic):
        self.directory = directory
        self.profile = Path(profile)
        self.clock = clock
        self.next_save = clock() + SAVE_INTERVAL
        self.generation = 0
        self.last = _canonical([])
        self.restored = 0
        self.rejected = 0
        self.writes = 0

    def _path(self, slot):
        return self.profile / ("contacts-" + self.directory.scope + "-" + str(slot) + ".json")

    def _load(self, slot):
        raw = read_bytes(self._path(slot), limit=MAX_BYTES, private=True)
        envelope = json.loads(raw, object_pairs_hook=_unique)
        if type(envelope) is not dict or set(envelope) != {"body", "sha256"}:
            raise ValueError("Invalid cache envelope")
        body = envelope["body"]
        if hashlib.sha256(_canonical(body)).hexdigest() != envelope["sha256"]:
            raise ValueError("Cache checksum mismatch")
        if (type(body) is not dict or set(body) != {"scope", "generation", "records"}
                or body["scope"] != self.directory.scope
                or type(body["generation"]) is not int
                or not 1 <= body["generation"] < 2**63
                or body["generation"] % 2 != slot
                or type(body["records"]) is not list
                or len(body["records"]) > MAX_RECORDS):
            raise ValueError("Invalid cache schema")
        # Each record must independently pass signature and time checks.
        now = int(self.directory.clock())
        records = {}
        for value in body["records"]:
            try:
                record = verify_contact(value, scope=self.directory.scope, now=now)
            except (ValueError, TypeError, InvalidSignature, PermissionError):
                continue
            public = record["public"]
            if public in records:
                raise ValueError("Duplicate contact")
            records[public] = record
        return body["generation"], records

    def restore(self):
        # The host lease is held; remove only abandoned private staging files.
        # Bound work at startup, never touch service keys or wallet material.
        import re
        import itertools
        for candidate in itertools.islice(self.profile.glob(".contact-stage-*"), 32):
            if re.fullmatch(r"\.contact-stage-[a-z0-9_]{8}", candidate.name):
                try:
                    _regular(candidate.lstat(), True)
                    candidate.unlink()
                except OSError:
                    pass
        candidates = []
        for slot in (0, 1):
            try:
                candidates.append(self._load(slot))
            except FileNotFoundError:
                continue
            except (OSError, ValueError, TypeError, RecursionError, OverflowError):
                self.rejected += 1
        if candidates:
            self.generation, records = max(candidates, key=lambda item: item[0])
            self.directory._records = records
            self.restored = len(records)
            self.last = self._snapshot()
        return self.restored

    def _snapshot(self):
        self.directory._prune(int(self.directory.clock()))
        return _canonical([self.directory._records[key]
                           for key in sorted(self.directory._records)])

    def save(self, *, final=False):
        now = self.clock()
        if not final and now < self.next_save:
            return False
        # Back off after errors as well; never retry on every network poll.
        self.next_save = now + SAVE_INTERVAL
        records = self._snapshot()
        if records == self.last:
            return False
        generation = self.generation + 1
        if generation >= 2**63:
            raise ValueError("Cache generation exhausted")
        body = {"scope": self.directory.scope, "generation": generation,
                "records": json.loads(records)}
        data = _canonical({"body": body, "sha256": hashlib.sha256(_canonical(body)).hexdigest()})
        if len(data) > MAX_BYTES:
            raise ValueError("Cache size limit")
        target = _selected(self._path(generation % 2))
        try:
            _regular(target.lstat(), True)
        except FileNotFoundError:
            pass
        temp = None
        try:
            with tempfile.NamedTemporaryFile(dir=target.parent, prefix=".contact-stage-", delete=False) as f:
                temp = Path(f.name)
                f.write(data)
                f.flush()
                os.fsync(f.fileno())
            _replace(temp, target)
            if read_bytes(target, limit=MAX_BYTES, private=True) != data:
                raise OSError("Cache readback mismatch")
        finally:
            if temp is not None:
                temp.unlink(missing_ok=True)
        self.generation = generation
        self.last = records
        self.writes += 1
        return True
