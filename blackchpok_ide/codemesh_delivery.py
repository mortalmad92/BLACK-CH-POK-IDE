# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-11/14 bounded delivery preparation, exact recovery commitments and read-only interrupted-delivery classification.
"""Contract-scoped multi-file assembly for remote staging (review/testnet).

This module processes text snapshots, not a live user workspace. It creates
an immutable delivery manifest and verified changed-file blobs. A complete
remote project build/test and an editor-aware transactional apply are
separate requirements. No host filesystem writes or execution.
"""
from __future__ import annotations

import base64
from collections.abc import Mapping
from dataclasses import asdict, dataclass
from functools import cached_property
from hashlib import sha256

from .codemesh_assembly import (ByteEdit, MAX_FILE_BYTES, MAX_EDITS,
                                assemble_file, safe_relative_path)
from .codemesh_protocol import Manifest, MAX_PIECES, MAX_PATCH_BYTES, canonical, commitment, digest_value, identifier, integer
from .codemesh_wire import _strict_json

MAX_FILES = 128
MAX_DELIVERY = 64 * 1024 * 1024


@dataclass(frozen=True)
class EditScope:
    piece: str
    path: str
    base_digest: str
    start: int
    end: int

    def __post_init__(self):
        identifier(self.piece)
        safe_relative_path(self.path)
        digest_value(self.base_digest)
        integer(self.start,0,MAX_FILE_BYTES)
        integer(self.end,self.start,MAX_FILE_BYTES)


@dataclass(frozen=True)
class ScopeContract:
    base_digest: str
    requirements_digest: str
    scopes: tuple[EditScope,...]

    def __post_init__(self):
        digest_value(self.base_digest)
        digest_value(self.requirements_digest)
        if (type(self.scopes) is not tuple or not 1<=len(self.scopes)<=MAX_PIECES*4
                or any(type(scope) is not EditScope for scope in self.scopes)
                or len(set(self.scopes))!=len(self.scopes)):
            raise ValueError("Invalid immutable edit scopes")
        files = {}
        for scope in self.scopes:
            prior = files.setdefault(scope.path.casefold(),(scope.path,scope.base_digest))
            if prior!=(scope.path,scope.base_digest):
                raise ValueError("Ambiguous path or file base")
        if len(files)>MAX_FILES:
            raise ValueError("Too many scoped files")
        if _aliased_paths({path for path,_ in files.values()}):
            raise ValueError("Aliased or conflicting scoped paths")

    @cached_property
    def digest(self):
        return commitment("scope-contract",asdict(self))


def decode_edits(piece,raw):
    """Strictly decode a bounded canonical patch, not executable instructions."""
    identifier(piece)
    if type(raw) is not bytes or not 1<=len(raw)<=MAX_PATCH_BYTES:
        raise ValueError("Invalid patch size")
    data = _strict_json(raw)
    if (type(data) is not list or not 1<=len(data)<=MAX_EDITS
            or canonical(data)!=raw):
        raise ValueError("Invalid canonical edit collection")
    result = []
    for item in data:
        if (type(item) is not dict or set(item)!={"path","base_digest","start",
                                                 "end","preimage_digest","replacement"}):
            raise ValueError("Unexpected edit shape")
        if type(item["replacement"]) is not str:
            raise ValueError("Invalid replacement encoding")
        replacement = base64.b64decode(item["replacement"],validate=True)
        if base64.b64encode(replacement).decode("ascii")!=item["replacement"]:
            raise ValueError("Noncanonical replacement")
        result.append(ByteEdit(piece,item["path"],item["base_digest"],
                              item["start"],item["end"],item["preimage_digest"],replacement))
    return tuple(result)


@dataclass(frozen=True)
class ChangedFile:
    path: str
    before: str
    after: str
    size: int

    def __post_init__(self):
        safe_relative_path(self.path)
        digest_value(self.before)
        digest_value(self.after)
        integer(self.size,0,MAX_FILE_BYTES)
        if self.before==self.after:
            raise ValueError("No-op changed file")


@dataclass(frozen=True)
class DeliveryManifest:
    job_digest: str
    base_digest: str
    piece_root: str
    files: tuple[ChangedFile,...]

    def __post_init__(self):
        for value in (self.job_digest,self.base_digest,self.piece_root):
            digest_value(value)
        if (type(self.files) is not tuple or not 1<=len(self.files)<=MAX_FILES
                or any(type(f) is not ChangedFile for f in self.files)
                or tuple(sorted(self.files,key=lambda f:f.path))!=self.files
                or len({f.path.casefold() for f in self.files})!=len(self.files)
                or sum(f.size for f in self.files)>MAX_DELIVERY):
            raise ValueError("Invalid delivery collection")

    @cached_property
    def digest(self):
        return commitment("delivery",asdict(self))


def prepare_delivery(manifest, contract, *, piece_root, pieces, read_base, emit):
    """Assemble a bounded complete delivery before emitting to private staging CAS.

    pieces must be the trusted journal's accepted piece bytes. The supplied
    piece_root is the journal's verified root, not a remote self-claim.
    read_base(path) returns exact immutable UTF-8 base bytes; emit(digest,body)
    writes to staging only, not user files. The caller must discard staging
    on any failure. Returned digest commits the delta, NOT the whole tree.
    """
    if type(manifest) is not Manifest or type(contract) is not ScopeContract:
        raise ValueError("Expected immutable approved contract")
    if contract.digest!=manifest.contract_digest or contract.base_digest!=manifest.base_digest:
        raise PermissionError("Scope contract mismatch")
    digest_value(piece_root)
    expected = {p.piece_id for p in manifest.pieces}
    if (not isinstance(pieces,Mapping) or len(pieces)!=len(expected)
            or set(pieces)!=expected or {s.piece for s in contract.scopes}!=expected):
        raise ValueError("Missing or unexpected pieces/scopes")
    scopes = {}
    for scope in contract.scopes:
        scopes.setdefault((scope.piece,scope.path),[]).append(scope)
    by_path = {}
    total_patch = 0
    for spec in manifest.pieces:
        raw = pieces[spec.piece_id]
        if type(raw) is not bytes:
            raise ValueError("Invalid accepted patch bytes")
        total_patch += len(raw)
        if len(raw)>spec.max_bytes or total_patch>MAX_DELIVERY:
            raise ValueError("Patch budget exceeded")
        for edit in decode_edits(spec.piece_id,raw):
            if not any(s.base_digest==edit.base_digest and s.start<=edit.start
                       and edit.end<=s.end for s in scopes.get((edit.piece_id,edit.path),())):
                raise PermissionError("Edit outside frozen byte scope")
            by_path.setdefault(edit.path,[]).append(edit)
            if len(by_path[edit.path])>MAX_EDITS:
                raise ValueError("Per-file edit budget exceeded")
    files = []
    prepared = []
    total = 0
    for path,edits in sorted(by_path.items()):
        base = read_base(path)
        result = assemble_file(path,base,edits,
                               allowed_pieces=tuple(e.piece_id for e in edits))
        before,after = sha256(base).hexdigest(),sha256(result).hexdigest()
        changed = ChangedFile(path,before,after,len(result))
        total += changed.size
        if total>MAX_DELIVERY:
            raise ValueError("Delivery byte budget exceeded")
        prepared.append((after,result))
        files.append(changed)
    delivery = DeliveryManifest(manifest.digest,manifest.base_digest,piece_root,tuple(files))
    # No staging callback until every edit, base snapshot and manifest is valid.
    # The caller still owns cleanup if the storage callback itself fails.
    for after,result in prepared:
        emit(after,result)
    return delivery


def group_delivery_digest(delivery, final_tree_digest):
    """Final verifier must sign this binding after real integrated testing.

    A digest is only a commitment, never itself a quality verdict.
    """
    if type(delivery) is not DeliveryManifest:
        raise ValueError("Expected immutable delivery")
    return commitment("verified-group-delivery",[delivery.digest,digest_value(final_tree_digest)])


def verify_delivered_file(delivery,path,body,*,current_digest):
    """Cheap client-side exact preimage/delta check. Does not modify files."""
    if type(delivery) is not DeliveryManifest:
        raise ValueError("Expected verified delivery manifest")
    safe_relative_path(path)
    digest_value(current_digest)
    entry = next((f for f in delivery.files if f.path==path),None)
    return bool(entry is not None and entry.before==current_digest
                and type(body) is bytes and len(body)==entry.size
                and sha256(body).hexdigest()==entry.after)


@dataclass(frozen=True)
class EditorFileState:
    """Trusted local editor snapshot; absence of a record never means closed.

    For an open buffer the revision is an opaque host-provided change token,
    and buffer_digest is the hash of its exact bytes (not a normalized string).
    The host must obtain these fields together on the editor's owning thread.
    """
    opened: bool
    dirty: bool = False
    buffer_digest: str | None = None
    revision: str | None = None

    def __post_init__(self):
        if type(self.opened) is not bool or type(self.dirty) is not bool:
            raise ValueError("Invalid editor flags")
        if self.opened:
            digest_value(self.buffer_digest)
            if type(self.revision) is not str or not 1 <= len(self.revision) <= 256:
                raise ValueError("Open buffer requires a bounded revision token")
        elif self.dirty or self.buffer_digest is not None or self.revision is not None:
            raise ValueError("Closed buffer has no editor revision")


@dataclass(frozen=True)
class DeliveryConflict:
    path: str | None
    reason: str


@dataclass(frozen=True)
class PreflightFile:
    entry: ChangedFile
    editor: EditorFileState
    staged_body: bytes


@dataclass(frozen=True)
class DeliveryPreflight:
    delivery_digest: str
    files: tuple[PreflightFile, ...]
    conflicts: tuple[DeliveryConflict, ...]

    @property
    def ok(self):
        return not self.conflicts and bool(self.files)


def _aliased_paths(paths):
    """Reject portable case aliases and file/directory collisions.

    This is a lexical policy only; the local snapshot adapter must separately
    reject symlinks, reparse points, hard-link aliases and workspace escapes.
    """
    parts = [(p, p.split("/")) for p in sorted(paths)]
    aliases = set()
    for index, (left, a) in enumerate(parts):
        for right, b in parts[index + 1:]:
            for x, y in zip(a, b):
                if x.casefold() != y.casefold():
                    break
                if x != y:
                    aliases.update((left, right))
                    break
            else:
                # All common components are equal. Distinct paths cannot
                # designate a regular file and a directory of the same name.
                aliases.update((left, right))
    return aliases


def preflight_delivery(delivery, *, expected_delivery_digest, allowed_paths,
                       read_current, editor_states, read_staged):
    """Check every target before any future editor/workspace transaction.

    expected_delivery_digest and allowed_paths must come from the trusted
    local contract/evidence adapter, not the remote delivery itself.
    read_current(path) must return exact bounded regular-file bytes or None
    for missing files; read_staged(after_digest) returns exact CAS bytes or
    None. Both adapters must be read-only and enforce their own filesystem
    containment and bounded reads. OSError is reported as a conflict.
    editor_states maps every target to an explicit EditorFileState.

    A successful result pins immutable staged bytes and editor revisions.
    A failed result exposes no partially ready files. This is only preflight:
    group acceptance, workspace identity, secure path resolution, fresh disk
    and buffer checks under an apply fence, journaling and recovery remain
    mandatory before writes. It grants no delivery or settlement authority.
    """
    if type(delivery) is not DeliveryManifest:
        raise ValueError("Expected immutable delivery")
    digest_value(expected_delivery_digest)
    if delivery.digest != expected_delivery_digest:
        return DeliveryPreflight(delivery.digest, (),
                                 (DeliveryConflict(None, "manifest_mismatch"),))
    if (type(allowed_paths) not in (tuple, list, set, frozenset)
            or len(allowed_paths) > MAX_FILES):
        raise ValueError("Invalid approved path collection")
    allowed = frozenset(safe_relative_path(p) for p in allowed_paths)
    if len(allowed) != len(allowed_paths):
        raise ValueError("Duplicate approved paths")
    if not isinstance(editor_states, Mapping):
        raise ValueError("Expected local editor state mapping")

    targets = {entry.path for entry in delivery.files}
    aliases = _aliased_paths(allowed | targets)
    # Capture all supplied editor metadata before invoking read adapters.
    states = {entry.path: editor_states.get(entry.path)
              for entry in delivery.files}
    ready, conflicts = [], []
    for entry in delivery.files:
        path = entry.path
        start = len(conflicts)
        if path not in allowed:
            conflicts.append(DeliveryConflict(path, "not_allowed"))
        if path in aliases:
            conflicts.append(DeliveryConflict(path, "path_alias"))
        if len(conflicts) != start:
            # Never read a target whose authorization/path is ambiguous.
            continue

        editor = states[path]
        if type(editor) is not EditorFileState:
            conflicts.append(DeliveryConflict(path, "editor_state_missing"))
        elif editor.dirty:
            conflicts.append(DeliveryConflict(path, "editor_dirty"))
        elif editor.opened and editor.buffer_digest != entry.before:
            conflicts.append(DeliveryConflict(path, "editor_stale"))

        try:
            current = read_current(path)
        except FileNotFoundError:
            conflicts.append(DeliveryConflict(path, "current_missing"))
        except OSError:
            conflicts.append(DeliveryConflict(path, "current_unreadable"))
        else:
            if current is None:
                conflicts.append(DeliveryConflict(path, "current_missing"))
            elif type(current) is not bytes or len(current) > MAX_FILE_BYTES:
                conflicts.append(DeliveryConflict(path, "current_invalid"))
            elif sha256(current).hexdigest() != entry.before:
                conflicts.append(DeliveryConflict(path, "current_stale"))

        try:
            staged = read_staged(entry.after)
        except FileNotFoundError:
            conflicts.append(DeliveryConflict(path, "staged_missing"))
        except OSError:
            conflicts.append(DeliveryConflict(path, "staged_unreadable"))
        else:
            if staged is None:
                conflicts.append(DeliveryConflict(path, "staged_missing"))
            elif type(staged) is not bytes:
                conflicts.append(DeliveryConflict(path, "staged_invalid"))
            elif len(staged) != entry.size or sha256(staged).hexdigest() != entry.after:
                conflicts.append(DeliveryConflict(path, "staged_mismatch"))
            elif len(conflicts) == start:
                ready.append(PreflightFile(entry, editor, staged))

    return DeliveryPreflight(delivery.digest, () if conflicts else tuple(ready),
                             tuple(conflicts))



def revalidate_preflight(delivery, preflight, *, expected_delivery_digest,
                         allowed_paths, read_current, editor_states):
    """Recheck an earlier complete preflight without re-reading mutable CAS.

    The trusted apply controller must invoke this under its own workspace and
    editor mutation fence immediately before journal preparation. It must not
    write on a conflict. This helper does not acquire that fence, create a
    journal, apply files, grant settlement, or authorize the delivery.
    """
    if type(delivery) is not DeliveryManifest or type(preflight) is not DeliveryPreflight:
        raise ValueError("Expected immutable delivery and preflight")
    digest_value(expected_delivery_digest)
    if (delivery.digest!=expected_delivery_digest
            or preflight.delivery_digest!=expected_delivery_digest or not preflight.ok
            or type(preflight.files) is not tuple
            or any(type(item) is not PreflightFile for item in preflight.files)
            or tuple(item.entry for item in preflight.files)!=delivery.files):
        return DeliveryPreflight(delivery.digest,(),
                                 (DeliveryConflict(None,"preflight_mismatch"),))
    pinned={}
    previous={}
    for item in preflight.files:
        if (type(item.editor) is not EditorFileState or type(item.staged_body) is not bytes
                or len(item.staged_body)!=item.entry.size
                or sha256(item.staged_body).hexdigest()!=item.entry.after):
            return DeliveryPreflight(delivery.digest,(),
                                     (DeliveryConflict(item.entry.path,"preflight_invalid"),))
        pinned[item.entry.after]=item.staged_body
        previous[item.entry.path]=item.editor
    checked=preflight_delivery(delivery,expected_delivery_digest=expected_delivery_digest,
        allowed_paths=allowed_paths,read_current=read_current,editor_states=editor_states,
        read_staged=pinned.get)
    if not checked.ok:
        return checked
    conflicts=tuple(DeliveryConflict(item.entry.path,"editor_revision_changed")
                    for item in checked.files if previous[item.entry.path]!=item.editor)
    if conflicts:
        return DeliveryPreflight(delivery.digest,(),conflicts)
    return checked


@dataclass(frozen=True)
class RecoveryFile:
    entry: ChangedFile
    before_size: int

    def __post_init__(self):
        if type(self.entry) is not ChangedFile:
            raise ValueError("Expected exact delivery entry")
        integer(self.before_size,0,MAX_FILE_BYTES)


@dataclass(frozen=True)
class DeliveryRecovery:
    """Local recovery commitment; contains no code or external authorization."""
    workspace: str
    delivery: str
    files: tuple[RecoveryFile,...]

    def __post_init__(self):
        digest_value(self.workspace)
        digest_value(self.delivery)
        if (type(self.files) is not tuple or not 1<=len(self.files)<=MAX_FILES
                or any(type(item) is not RecoveryFile for item in self.files)
                or tuple(sorted(self.files,key=lambda item:item.entry.path))!=self.files
                or len({item.entry.path for item in self.files})!=len(self.files)
                or _aliased_paths({item.entry.path for item in self.files})
                or sum(item.before_size for item in self.files)>MAX_DELIVERY
                or sum(item.entry.size for item in self.files)>MAX_DELIVERY):
            raise ValueError("Invalid bounded recovery collection")

    @cached_property
    def digest(self):
        return commitment("delivery-recovery-v1",asdict(self))


@dataclass(frozen=True)
class RecoveryObservation:
    path: str
    disk: str
    editor: str


@dataclass(frozen=True)
class RecoveryAssessment:
    state: str
    files: tuple[RecoveryObservation,...]
    # No assessment itself authorizes replay, rollback or settlement.


def prepare_recovery(delivery,preflight,*,workspace,expected_delivery_digest,
                     allowed_paths,read_current,editor_states,save_blob,read_blob):
    """Capture exact preimages and postimages in trusted private durable storage.

    Called under the host mutation fence before any workspace writes. The
    storage adapter must durably save exact bytes by digest, outside the
    workspace, with appropriate access control. It must accept empty blobs.
    Verify readback of all blobs, then return a record for the host to persist
    durably before applying anything. No workspace write or automatic replay.
    """
    digest_value(workspace)
    if not callable(save_blob) or not callable(read_blob):
        raise ValueError("Expected trusted recovery storage")
    originals={}
    original_total=0
    def capture(path):
        nonlocal original_total
        body=read_current(path)
        if type(body) is bytes and len(body)<=MAX_FILE_BYTES:
            original_total+=len(body)
            if original_total>MAX_DELIVERY:
                raise OSError("Recovery preimage byte budget exceeded")
            originals[path]=body
        return body
    checked=revalidate_preflight(delivery,preflight,
        expected_delivery_digest=expected_delivery_digest,allowed_paths=allowed_paths,
        read_current=capture,editor_states=editor_states)
    if not checked.ok:
        raise PermissionError("Delivery changed before recovery preparation")
    record=DeliveryRecovery(workspace,delivery.digest,
        tuple(RecoveryFile(item.entry,len(originals[item.entry.path])) for item in checked.files))
    blobs={}
    for item in checked.files:
        blobs[item.entry.before]=originals[item.entry.path]
        blobs[item.entry.after]=item.staged_body
    for digest,body in blobs.items():
        save_blob(digest,body)
    for digest,body in blobs.items():
        stored=read_blob(digest)
        if type(stored) is not bytes or stored!=body:
            raise OSError("Recovery blob readback mismatch")
    return record


def assess_recovery(delivery,record,*,workspace,expected_recovery_digest,
                    expected_delivery_digest,allowed_paths,read_current,
                    editor_states,read_blob):
    """Read-only classification of an interrupted delivery; never retry writes.

    Expected commitments and workspace identity come from the trusted local
    recovery journal, not a remote sender or the record being checked.
    Both original and staged bytes must still exist and match. A mixed state
    is not an error by itself; unknown bytes or editor state require review.
    The host must recheck under its mutation fence before any manual action.
    """
    for value in (workspace,expected_recovery_digest,expected_delivery_digest):
        digest_value(value)
    if (type(delivery) is not DeliveryManifest or type(record) is not DeliveryRecovery
            or record.workspace!=workspace or record.delivery!=delivery.digest
            or delivery.digest!=expected_delivery_digest or record.digest!=expected_recovery_digest
            or tuple(item.entry for item in record.files)!=delivery.files):
        raise PermissionError("Recovery identity mismatch")
    if type(allowed_paths) not in (tuple,list,set,frozenset) or len(allowed_paths)>MAX_FILES:
        raise ValueError("Invalid approved recovery paths")
    allowed=frozenset(safe_relative_path(path) for path in allowed_paths)
    targets={item.entry.path for item in record.files}
    if len(allowed)!=len(allowed_paths) or not targets.issubset(allowed) or _aliased_paths(allowed|targets):
        raise PermissionError("Recovery path scope mismatch")
    if not isinstance(editor_states,Mapping):
        raise ValueError("Expected explicit editor state mapping")
    editors={path:editor_states.get(path) for path in targets}
    observations=[]
    for item in record.files:
        entry=item.entry
        for digest,size in ((entry.before,item.before_size),(entry.after,entry.size)):
            try:
                body=read_blob(digest)
            except OSError:
                body=None
            if type(body) is not bytes or len(body)!=size or sha256(body).hexdigest()!=digest:
                return RecoveryAssessment("recovery_storage_invalid",())
        try:
            current=read_current(entry.path)
        except OSError:
            current=None
        if type(current) is not bytes or len(current)>MAX_FILE_BYTES:
            disk="unavailable"
            current_digest=None
        else:
            current_digest=sha256(current).hexdigest()
            disk=("before" if current_digest==entry.before and len(current)==item.before_size else
                  "after" if current_digest==entry.after and len(current)==entry.size else "conflict")
        editor=editors[entry.path]
        if type(editor) is not EditorFileState:
            editor_status="unknown"
        elif editor.dirty:
            editor_status="dirty"
        elif editor.opened and (disk not in ("before","after") or editor.buffer_digest!=current_digest):
            editor_status="stale"
        else:
            editor_status="clean"
        observations.append(RecoveryObservation(entry.path,disk,editor_status))
    if any(item.disk not in ("before","after") or item.editor!="clean" for item in observations):
        state="manual_review"
    elif all(item.disk=="before" for item in observations):
        state="all_before"
    elif all(item.disk=="after" for item in observations):
        state="all_after"
    else:
        state="mixed"
    return RecoveryAssessment(state,tuple(observations))
