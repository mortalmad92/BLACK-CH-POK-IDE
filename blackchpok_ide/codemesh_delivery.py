"""Contract-scoped multi-file assembly for remote staging (review/testnet).

This module processes text snapshots, not a live user workspace. It creates
an immutable delivery manifest and verified changed-file blobs. A complete
remote project build/test and an editor-aware transactional apply are
separate requirements. No host filesystem writes or execution.
"""
from __future__ import annotations

import base64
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
    """Assemble remotely one file at a time; emit to a private staging CAS.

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
    if set(pieces)!=expected or {s.piece for s in contract.scopes}!=expected:
        raise ValueError("Missing or unexpected pieces/scopes")
    scopes = {}
    for scope in contract.scopes:
        scopes.setdefault((scope.piece,scope.path),[]).append(scope)
    by_path = {}
    total_patch = 0
    for spec in manifest.pieces:
        raw = pieces[spec.piece_id]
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
        emit(after,result)
        files.append(changed)
    return DeliveryManifest(manifest.digest,manifest.base_digest,piece_root,tuple(files))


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
