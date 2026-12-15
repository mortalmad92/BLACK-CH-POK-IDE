# CHPOK-STABLE-REVIEW: 2026-12-15 | implementation; runtime-tests=pending
# Scope: GPU-11/14 S2 bind explicit consent, encrypted recovery and durable claim to closed-buffer delivery.
"""Trusted local delivery orchestration, not a registered agent tool.

The host must supply a real workspace/editor mutation fence and an atomic
conditional writer enforcing Guardian, path containment, current identity,
durable replacement and metadata policy. This module cannot protect against
uncooperative external writers or hostile filesystems. It intentionally
refuses open editor buffers until a coordinated editor adapter exists.
There is no automatic retry, rollback, execution, or payment authority.
"""
from __future__ import annotations

from dataclasses import dataclass
from hashlib import sha256
from typing import Mapping

from .codemesh_delivery import EditorFileState, MAX_FILE_BYTES, MAX_FILES
from .codemesh_delivery_recovery import DeliveryRecoveryStore
from .codemesh_protocol import commitment, digest_value
from .operation_journal import OperationJournal


def recovery_journal_scope(workspace):
    return commitment("delivery-operation-scope-v1",digest_value(workspace))[:32]


@dataclass(frozen=True)
class DeliveryConsent:
    workspace: str
    delivery: str
    recovery: str
    files: tuple


@dataclass(frozen=True)
class ApplyOutcome:
    state: str
    operation_id: str
    verified_files: int=0


def _clean_closed(states,path):
    if not isinstance(states,Mapping):
        return False
    state=states.get(path)
    return type(state) is EditorFileState and not state.opened and not state.dirty


def apply_prepared_delivery(store,journal,*,expected_recovery_digest,
                            expected_delivery_digest,allowed_paths,
                            current_workspace,editor_states,read_current,
                            replace_verified,mutation_fence,confirm,stop=lambda:False):
    """Apply one exact, previously prepared recovery record at most once.

    The host supplies independent expected commitments, a local affirmative
    confirmation UI, and trusted adapters (never remote/model callbacks).
    replace_verified(path, before_bytes, after_bytes) must atomically check
    the exact preimage under its own guarded writer and return True only
    after durable replacement. No best-effort fallback is permitted.
    A crash or failure after claiming is uncertain; inspect recovery rather
    than retrying. Confirmed means local readback only, not final acceptance.
    """
    if type(store) is not DeliveryRecoveryStore or type(journal) is not OperationJournal:
        raise ValueError("Expected trusted local stores")
    digest_value(expected_recovery_digest)
    if (digest_value(expected_delivery_digest)!=store.delivery.digest
            or journal.scope!=recovery_journal_scope(store.workspace)):
        raise PermissionError("Delivery operation scope mismatch")
    for callback in (current_workspace,editor_states,read_current,replace_verified,
                     mutation_fence,confirm,stop):
        if not callable(callback):
            raise ValueError("Expected trusted host callbacks")
    record,snapshot=store.verified_snapshot(expected_recovery_digest=expected_recovery_digest)
    # A stable operation identity makes a repeated click or restart reuse
    # the same claim, even if the host reconstructs the controller.
    operation=commitment("delivery-operation-id-v1",[record.workspace,record.delivery])[:32]
    binding=commitment("delivery-operation-binding-v1",record.digest)[:32]
    paths=tuple(entry.path for entry,_,_ in snapshot)
    if type(allowed_paths) not in (tuple,list,set,frozenset) or len(allowed_paths)>MAX_FILES:
        raise ValueError("Expected approved path scope")
    allowed_paths=tuple(allowed_paths)
    def check_scope():
        if stop() or current_workspace()!=record.workspace:
            raise PermissionError("Delivery canceled or workspace changed")
    def check_file(entry,body):
        check_scope()
        if not _clean_closed(editor_states(paths),entry.path):
            raise PermissionError("Delivery target editor is open or unknown")
        current=read_current(entry.path)
        if type(current) is not bytes or len(current)>MAX_FILE_BYTES or current!=body:
            raise PermissionError("Delivery target changed")
    previous=journal.read_receipt(operation,binding)
    if previous is not None:
        return ApplyOutcome("already_"+previous.state,operation)
    check_scope()
    assessment=store.assess(expected_recovery_digest=record.digest,
        expected_delivery_digest=expected_delivery_digest,allowed_paths=allowed_paths,
        read_current=read_current,editor_states=editor_states(paths))
    if assessment.state!="all_before" or not all(
            _clean_closed(editor_states(paths),path) for path in paths):
        raise PermissionError("Delivery requires intact closed targets")
    consent=DeliveryConsent(record.workspace,record.delivery,record.digest,
                            tuple(entry for entry,_,_ in snapshot))
    if confirm(consent) is not True:
        return ApplyOutcome("declined",operation)
    with mutation_fence():
        check_scope()
        # Validate the complete set again after modal confirmation and before
        # the durable claim. A failure here cannot partially mutate files.
        for entry,before,_ in snapshot:
            check_file(entry,before)
        fresh=store.assess(expected_recovery_digest=record.digest,
            expected_delivery_digest=expected_delivery_digest,allowed_paths=allowed_paths,
            read_current=read_current,editor_states=editor_states(paths))
        if fresh.state!="all_before":
            raise PermissionError("Recovery snapshot no longer applicable")
        claim=journal.begin(operation,binding)
        if not claim.acquired:
            return ApplyOutcome("already_"+claim.state,operation)
        try:
            for entry,before,after in snapshot:
                check_file(entry,before)
                if replace_verified(entry.path,before,after) is not True:
                    raise OSError("Guarded replacement not confirmed")
                check_file(entry,after)
            for entry,_,after in snapshot:
                check_file(entry,after)
            check_scope()
            evidence=commitment("delivery-local-readback-v1",
                [record.digest,[(entry.path,sha256(after).hexdigest())
                                for entry,_,after in snapshot]])[:32]
            if not journal.finish(operation,claim.token,evidence_id=evidence):
                raise OSError("Delivery receipt not committed")
        except BaseException:
            # Do not mask the original failure; a remaining pending claim is
            # also unresolved and cannot authorize another dispatch.
            try:
                journal.finish(operation,claim.token)
            except Exception:
                pass
            raise
    return ApplyOutcome("confirmed_local_readback",operation,len(snapshot))
