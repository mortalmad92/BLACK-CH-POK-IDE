# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-01 strict archive member and manifest validation, portable directory aliases and bounded registry framing.
"""Explicit registry archive audit. No npm process, extraction or installation.

An archive audit verifies the bytes returned for a lockfile snapshot. An
optional installed-file comparison checks package-owned files at review time.
Neither establishes publisher identity, malware absence or launch isolation.
"""
from __future__ import annotations

import base64
import gzip
import hashlib
import hmac
import http.client
import io
import json
import tarfile
import zlib
from dataclasses import dataclass
from pathlib import Path
from time import monotonic
from urllib.parse import urlsplit

from . import endpoint_security, guardian_npm, skill_security
from .guardian_dependencies import _portable_parts

MAX_ARCHIVE = 16 * 1024 * 1024
MAX_EXPANDED = 64 * 1024 * 1024
MAX_MEMBERS = 10000
MAX_ARTIFACTS = 128
MAX_BATCH = 128 * 1024 * 1024
MAX_SECONDS = 180
_TEXT = {".js", ".mjs", ".cjs", ".ts", ".sh", ".ps1", ".cmd", ".bat", ".py"}


@dataclass(frozen=True)
class AuditResult:
    ok: bool
    checked: int
    total: int
    reason: str


def review_archive(raw: bytes, integrity: str) -> dict[str, tuple[int, str]]:
    if type(raw) is not bytes or not raw or len(raw)>MAX_ARCHIVE:
        raise PermissionError("npm-archive-size")
    if not guardian_npm._integrity(integrity):
        raise PermissionError("npm-archive-integrity-invalid")
    expected = base64.b64decode(integrity[7:], validate=True)
    if not hmac.compare_digest(hashlib.sha512(raw).digest(), expected):
        raise PermissionError("npm-archive-integrity-mismatch")
    if endpoint_security.scan_findings(raw, container="gzip"):
        raise PermissionError("npm-archive-endpoint-block")
    # Bound the entire expanded stream before parsing tar metadata, including
    # extended headers and padding. Never call tarfile.extract/extractall.
    with gzip.GzipFile(fileobj=io.BytesIO(raw)) as compressed:
        expanded = compressed.read(MAX_EXPANDED + 1)
    if len(expanded) > MAX_EXPANDED:
        raise PermissionError("npm-expanded-size")
    names, files, directories = set(), set(), set()
    spellings = {}
    manifest_seen = False
    inventory: dict[str, tuple[int, str]] = {}
    with tarfile.open(fileobj=io.BytesIO(expanded), mode="r:") as archive:
        for index, member in enumerate(archive):
            if index >= MAX_MEMBERS:
                raise PermissionError("npm-member-limit")
            if len(member.name)>4096 or member.name.count("/")>64 or member.size<0:
                raise PermissionError("npm-member-size")
            parts=_portable_parts(member.name)
            original = (member.name[:-1] if member.name.endswith("/") else member.name).split("/")
            if original[0] != "package" or (len(parts) == 1 and not member.isdir()):
                raise PermissionError("npm-archive-root")
            if "node_modules" in parts[1:]:
                raise PermissionError("npm-bundled-or-ambiguous-member")
            try:
                skill_security.record_portable_spelling(spellings, tuple(original), parts)
            except PermissionError as exc:
                raise PermissionError("npm-path-conflict") from exc
            if parts in names or (not member.isdir() and parts in directories):
                raise PermissionError("npm-path-conflict")
            parents = {parts[:i] for i in range(1, len(parts))}
            if parents & files:
                raise PermissionError("npm-path-conflict")
            names.add(parts)
            directories.update(parents)
            if member.isdir():
                if member.size:
                    raise PermissionError("npm-special-member")
                directories.add(parts)
                continue
            if not member.isfile() or member.issparse() or member.size > MAX_ARCHIVE:
                raise PermissionError("npm-special-member")
            files.add(parts)
            stream = archive.extractfile(member)
            if stream is None:
                raise PermissionError("npm-member-unavailable")
            with stream:
                data = stream.read(MAX_ARCHIVE + 1)
            if len(data) != member.size:
                raise PermissionError("npm-member-size")
            inventory["/".join(original[1:])] = (len(data), hashlib.sha256(data).hexdigest())
            if data and endpoint_security.scan_findings(data):
                raise PermissionError("npm-member-endpoint-block")
            if parts == ("package", "package.json"):
                if len(data) > skill_security.MAX_SKILL_BYTES:
                    raise PermissionError("npm-package-manifest-size")
                manifest = json.loads(data.decode("utf-8"), object_pairs_hook=guardian_npm._unique,parse_constant=guardian_npm._reject_constant)
                if not isinstance(manifest, dict):
                    raise PermissionError("npm-package-manifest-invalid")
                scripts = manifest.get("scripts", {})
                if not isinstance(scripts, dict) or len(scripts) > 256:
                    raise PermissionError("npm-package-scripts-invalid")
                for script in scripts.values():
                    if (not isinstance(script, str)
                            or skill_security.command_findings(script)
                            or endpoint_security.scan_findings(script)):
                        raise PermissionError("npm-package-script-block")
                manifest_seen = True
            if Path(parts[-1]).suffix in _TEXT and len(data) <= skill_security.MAX_COMMAND_CHARS:
                try:
                    source = data.decode("utf-8-sig")
                except UnicodeError:
                    raise PermissionError("npm-script-encoding")
                if skill_security.command_findings(source):
                    raise PermissionError("npm-script-static-block")
    if not manifest_seen or "package.json" not in inventory:
        raise PermissionError("npm-package-manifest-missing")
    return inventory


def fetch_archive(url: str, deadline: float, remaining: int) -> bytes:
    """Fixed TLS registry endpoint, no redirects, cookies, proxies or credentials."""
    if not guardian_npm._registry_tarball(url):
        raise PermissionError("npm-nonregistry-resolution")
    limit = min(MAX_ARCHIVE, remaining)
    if limit <= 0 or monotonic() >= deadline:
        raise PermissionError("npm-audit-budget")
    connection = http.client.HTTPSConnection("registry.npmjs.org",
                                            timeout=min(5.0, max(0.1, deadline - monotonic())))
    try:
        connection.request("GET", urlsplit(url).path, headers={"Accept-Encoding": "identity"})
        response = connection.getresponse()
        if response.status != 200 or response.getheader("Content-Encoding", "identity") != "identity":
            raise PermissionError("npm-registry-response")
        lengths=response.headers.get_all("Content-Length",[])
        transfers=response.headers.get_all("Transfer-Encoding",[])
        if len(lengths)>1 or (lengths and transfers) or (transfers and transfers!=["chunked"]):
            raise PermissionError("npm-registry-response")
        declared=lengths[0] if lengths else None
        if declared is not None and (not declared.isascii() or not declared.isdecimal() or len(declared)>9 or int(declared)>limit):
            raise PermissionError("npm-archive-size")
        data = bytearray()
        while True:
            if monotonic() >= deadline:
                raise PermissionError("npm-audit-budget")
            block = response.read1(min(65536, limit + 1 - len(data)))
            if not block:
                break
            data.extend(block)
            if len(data) > limit:
                raise PermissionError("npm-archive-size")
        if monotonic()>=deadline or (declared is not None and len(data)!=int(declared)):
            raise PermissionError("npm-registry-response")
        return bytes(data)
    finally:
        connection.close()


def audit(root: Path, *, verify_installed: bool = False) -> AuditResult:
    """Audit the current lock snapshot, with bounded local/network work."""
    checked = total = 0
    try:
        root = Path(root).resolve(strict=True)
        manifest_text = skill_security.read_bounded_text(root / "package.json", root)
        manifest = json.loads(manifest_text, object_pairs_hook=guardian_npm._unique,parse_constant=guardian_npm._reject_constant)
        if not isinstance(manifest, dict):
            return AuditResult(False, 0, 0, "npm-invalid-manifest")
        lock_text = skill_security.read_bounded_text(root / "package-lock.json", root)
        findings = guardian_npm.lock_findings(root, manifest, lock_text=lock_text)
        if findings:
            return AuditResult(False, 0, 0, findings[0])
        # Validate and use the same immutable snapshot, then check for edits.
        if skill_security.read_bounded_text(root / "package-lock.json", root) != lock_text:
            return AuditResult(False, 0, 0, "npm-lock-changed")
        packages = json.loads(lock_text, object_pairs_hook=guardian_npm._unique,parse_constant=guardian_npm._reject_constant)["packages"]
        items = {(item["resolved"], item["integrity"]) for key, item in packages.items() if key}
        total = len(items)
        if not total or total > MAX_ARTIFACTS:
            return AuditResult(False, 0, total, "npm-audit-count-limit")
        remaining = MAX_BATCH
        deadline = monotonic() + MAX_SECONDS
        from .guardian_npm_installed import (ComparisonBudget, compare_package, compare_tree,
                                             approved_posix_shims)
        budget = ComparisonBudget(deadline=deadline)
        if verify_installed:
            compare_tree(root, set(packages) - {""}, budget, defer_shims=True)
        inventories = {}
        inventory_entries = 0
        for url, integrity in sorted(items):
            raw = fetch_archive(url, deadline, remaining)
            if len(raw) > remaining:
                raise PermissionError("npm-audit-budget")
            remaining -= len(raw)
            inventory = review_archive(raw, integrity)
            if verify_installed:
                inventory_entries += len(inventory)
                if inventory_entries > 50000:
                    raise PermissionError("npm-installed-budget")
                inventories[(url, integrity)] = inventory
                for key, item in packages.items():
                    if key and (item['resolved'], item['integrity']) == (url, integrity):
                        compare_package(root, key, inventory, budget)
            checked += 1
            if monotonic() >= deadline:
                raise PermissionError("npm-audit-budget")
        if verify_installed:
            # Recheck every package after the last network fetch. A package
            # checked early may have been modified while fetching later ones.
            shims = {}
            for key, item in sorted(packages.items()):
                if key:
                    inventory = inventories[(item["resolved"], item["integrity"])]
                    compare_package(root, key, inventory, budget)
                    for name, target in approved_posix_shims(root, key, inventory, budget).items():
                        if name in shims and shims[name] != target:
                            raise PermissionError("npm-installed-ambiguous-bin")
                        shims[name] = target
            compare_tree(root, set(packages) - {""}, budget, shims=shims)
        if (monotonic()>=deadline or skill_security.read_bounded_text(root / "package.json", root) != manifest_text
                or skill_security.read_bounded_text(root / "package-lock.json", root) != lock_text
                or (root / "npm-shrinkwrap.json").exists()
                or (root / "npm-shrinkwrap.json").is_symlink()):
            return AuditResult(False, checked, total, "npm-audit-input-changed")
        return AuditResult(True, checked, total,
                           "npm-installed-files-reviewed" if verify_installed else "npm-archives-reviewed")
    except PermissionError as exc:
        # Do not return server errors, paths, archive names or arbitrary text.
        reason = str(exc)
        if not reason.startswith("npm-") or len(reason) > 80 or not all(
                c.isascii() and (c.isalnum() or c == "-") for c in reason):
            reason = "npm-audit-blocked"
        return AuditResult(False, checked, total, reason)
    except (OSError, ValueError, RuntimeError, KeyError, TypeError, EOFError,
            tarfile.TarError,http.client.HTTPException,zlib.error,RecursionError,OverflowError):
        return AuditResult(False, checked, total, "npm-audit-unavailable")
