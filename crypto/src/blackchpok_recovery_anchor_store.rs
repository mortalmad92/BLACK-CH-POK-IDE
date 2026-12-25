//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-RECOVERY-ANCHOR-STORE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: concrete protected local persistent recovery anchor adapter.
//! INVARIANT: explicit provisioning, exact scope and predecessor, create-only CAS.
//! BOUNDARY: trusted separately administered local storage, cooperating lease;
//! no hardware counter, malicious-disk authentication or remote transport.
//! HANDOFF: docs/blackchpok_handoff.md

use std::{io, path::Path};
use aws_lc_rs::digest::{digest, SHA384};
use blackchpok_chain_core::blackchpok_checkpoint_store::{
    blackchpok_read_candidate_bounded, blackchpok_store_candidate,
    blackchpok_resync_candidate, BlackChpokCheckpointError, BlackChpokCheckpointSync,
};
use crate::blackchpok_review_block::BlackChpokReviewBlocks;
use super::{
    BlackChpokStorageLease, BlackChpokRevisionError, blackchpok_candidate_count,
    blackchpok_consensus_recovery::{BlackChpokRecoveryScope, blackchpok_recovery_scope},
    blackchpok_recovery_journal::{BlackChpokRecoveryAnchor, BlackChpokRecoveryJournal,
        BlackChpokRecoveryJournalHead, BlackChpokRecoveryJournalError,
        BLACKCHPOK_RECOVERY_JOURNAL_MAX},
};

const BLACKCHPOK_ANCHOR_STORE_DOMAIN: &[u8] = b"BLACKCHPOK:CONSENSUS:RECOVERY-ANCHOR-STORE:v1\0";
const BLACKCHPOK_ANCHOR_RECORD_BYTES: usize = BLACKCHPOK_ANCHOR_STORE_DOMAIN.len() + 48 + 2 * (8 + 48) + 48;
const BLACKCHPOK_ANCHOR_RECORD_MAX: u64 = BLACKCHPOK_RECOVERY_JOURNAL_MAX + 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokAnchorStoreError {
    Io(io::ErrorKind),
    Directory(BlackChpokRevisionError),
    Storage(BlackChpokCheckpointError),
    Journal(BlackChpokRecoveryJournalError),
    Scope,
    Unprovisioned,
    AlreadyProvisioned,
    FloorMismatch,
    Layout,
    Transition,
    Poisoned,
}

/// Concrete disk-backed adapter for a trusted authority host. A separate
/// physical and administrative failure domain is an operator requirement,
/// not a property established by a path or by this Rust type.
pub struct BlackChpokRecoveryAnchorStore {
    lease: BlackChpokStorageLease,
    scope: [u8;48],
    head: BlackChpokRecoveryJournalHead,
    sync: BlackChpokCheckpointSync,
    poisoned: bool,
}

fn blackchpok_anchor_record(scope: [u8;48], prior: BlackChpokRecoveryJournalHead,
    next: BlackChpokRecoveryJournalHead) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(BLACKCHPOK_ANCHOR_RECORD_BYTES);
    bytes.extend_from_slice(BLACKCHPOK_ANCHOR_STORE_DOMAIN);
    bytes.extend_from_slice(&scope);
    for head in [prior, next] {
        bytes.extend_from_slice(&head.revision.to_be_bytes());
        bytes.extend_from_slice(&head.digest);
    }
    let checksum = digest(&SHA384, &bytes);
    bytes.extend_from_slice(checksum.as_ref());
    bytes
}

fn blackchpok_anchor_transition(prior: BlackChpokRecoveryJournalHead,
    next: BlackChpokRecoveryJournalHead) -> bool {
    prior.revision.checked_add(1) == Some(next.revision)
        && next.revision <= BLACKCHPOK_RECOVERY_JOURNAL_MAX
        && next.digest != [0;48] && next.digest != prior.digest
}

fn blackchpok_anchor_decode(scope: [u8;48], prior: BlackChpokRecoveryJournalHead,
    record: &[u8]) -> Result<BlackChpokRecoveryJournalHead, BlackChpokAnchorStoreError> {
    use BlackChpokAnchorStoreError as E;
    if record.len() != BLACKCHPOK_ANCHOR_RECORD_BYTES { return Err(E::Layout); }
    let offset = BLACKCHPOK_ANCHOR_STORE_DOMAIN.len() + 48 + 56;
    let next = BlackChpokRecoveryJournalHead {
        revision: u64::from_be_bytes(record[offset..offset+8].try_into().map_err(|_| E::Layout)?),
        digest: record[offset+8..offset+56].try_into().map_err(|_| E::Layout)?,
    };
    if blackchpok_anchor_record(scope, prior, next).as_slice() != record { return Err(E::Layout); }
    if !blackchpok_anchor_transition(prior, next) { return Err(E::Transition); }
    Ok(next)
}

fn blackchpok_anchor_scope(genesis: &BlackChpokReviewBlocks, scope: &BlackChpokRecoveryScope<'_>)
    -> Result<([u8;48], BlackChpokRecoveryJournalHead), BlackChpokAnchorStoreError> {
    let scoped = blackchpok_recovery_scope(genesis, scope).map_err(|_| BlackChpokAnchorStoreError::Scope)?;
    let initial = BlackChpokRecoveryJournal::blackchpok_initial(genesis, scope)
        .map_err(BlackChpokAnchorStoreError::Journal)?;
    Ok((scoped, initial))
}

impl BlackChpokRecoveryAnchorStore {
    /// Explicitly provision a new trusted empty root. Never called by
    /// ordinary recovery. Existing, malformed or nonempty roots are not reset.
    /// Provisioning requires independent operator authorization.
    pub fn blackchpok_initialize(root: &Path, genesis: &BlackChpokReviewBlocks,
        scope: &BlackChpokRecoveryScope<'_>) -> Result<Self, BlackChpokAnchorStoreError> {
        let (scope, initial) = blackchpok_anchor_scope(genesis, scope)?;
        Self::blackchpok_initialize_scoped(root, scope, initial)
    }

    // Internal reuse for separately domain-bound archive anchors.
    pub(super) fn blackchpok_initialize_scoped(root: &Path, scope: [u8;48],
        initial: BlackChpokRecoveryJournalHead) -> Result<Self, BlackChpokAnchorStoreError> {
        use BlackChpokAnchorStoreError as E;
        if scope == [0;48] || initial.revision != 0 || initial.digest == [0;48] {
            return Err(E::Scope);
        }
        let lease = BlackChpokStorageLease::blackchpok_claim(root).map_err(|e| E::Io(e.kind()))?;
        let count = blackchpok_candidate_count(&lease.root, BLACKCHPOK_ANCHOR_RECORD_MAX).map_err(E::Directory)?;
        if count != 0 { return Err(E::AlreadyProvisioned); }
        // File 1 is the permanent scope-bound provisioning record.
        let record = blackchpok_anchor_record(scope, initial, initial);
        let sync = blackchpok_store_candidate(&lease.root, 1, &record).map_err(E::Storage)?;
        Ok(Self { lease, scope, head: initial, sync, poisoned: false })
    }

    /// Recover the trusted anchor's own append-only records. At least the
    /// independently retained exact floor must appear in the chain. A
    /// complete successor is recovered only from this trusted authority
    /// store, not from the untrusted primary journal. Resync the last exact
    /// record before exposing it, including after an interrupted response.
    /// Missing provisioning, gaps, torn records and wrong scopes fail closed.
    /// A rollback of this entire root to its supplied floor is not detectable.
    pub fn blackchpok_claim(root: &Path, genesis: &BlackChpokReviewBlocks,
        scope: &BlackChpokRecoveryScope<'_>, floor: BlackChpokRecoveryJournalHead)
        -> Result<Self, BlackChpokAnchorStoreError> {
        let (scope, initial) = blackchpok_anchor_scope(genesis, scope)?;
        Self::blackchpok_claim_scoped(root, scope, initial, floor)
    }

    pub(super) fn blackchpok_claim_scoped(root: &Path, scope: [u8;48],
        initial: BlackChpokRecoveryJournalHead, floor: BlackChpokRecoveryJournalHead)
        -> Result<Self, BlackChpokAnchorStoreError> {
        use BlackChpokAnchorStoreError as E;
        if scope == [0;48] || initial.revision != 0 || initial.digest == [0;48] {
            return Err(E::Scope);
        }
        if floor.revision > BLACKCHPOK_RECOVERY_JOURNAL_MAX || floor.digest == [0;48]
            || (floor.revision == 0 && floor != initial) { return Err(E::FloorMismatch); }
        let lease = BlackChpokStorageLease::blackchpok_claim(root).map_err(|e| E::Io(e.kind()))?;
        let count = blackchpok_candidate_count(&lease.root, BLACKCHPOK_ANCHOR_RECORD_MAX).map_err(E::Directory)?;
        if count == 0 { return Err(E::Unprovisioned); }
        if count - 1 < floor.revision { return Err(E::FloorMismatch); }
        let first = blackchpok_read_candidate_bounded(&lease.root, 1, BLACKCHPOK_ANCHOR_RECORD_BYTES)
            .map_err(E::Storage)?;
        if first != blackchpok_anchor_record(scope, initial, initial) { return Err(E::Layout); }
        let mut last = first;
        let mut head = initial;
        for index in 2..=count {
            let record = blackchpok_read_candidate_bounded(&lease.root, index, BLACKCHPOK_ANCHOR_RECORD_BYTES)
                .map_err(E::Storage)?;
            head = blackchpok_anchor_decode(scope, head, &record)?;
            if head.revision != index - 1 { return Err(E::Layout); }
            if head.revision == floor.revision && head != floor { return Err(E::FloorMismatch); }
            last = record;
        }
        let sync = blackchpok_resync_candidate(&lease.root, count, &last).map_err(E::Storage)?;
        Ok(Self { lease, scope, head, sync, poisoned: false })
    }

    pub(super) fn blackchpok_root(&self) -> &Path { &self.lease.root }

    /// Report actual requested OS synchronization, not physical durability.
    pub fn blackchpok_sync_level(&self) -> Result<BlackChpokCheckpointSync, BlackChpokAnchorStoreError> {
        if self.poisoned { Err(BlackChpokAnchorStoreError::Poisoned) } else { Ok(self.sync) }
    }

    pub fn blackchpok_head(&self, scope: &[u8;48]) -> Result<BlackChpokRecoveryJournalHead, BlackChpokAnchorStoreError> {
        use BlackChpokAnchorStoreError as E;
        if self.poisoned { return Err(E::Poisoned); }
        if &self.scope != scope { return Err(E::Scope); }
        Ok(self.head)
    }

    /// Local exclusive compare-and-set. The trusted caller is responsible
    /// for verifying archive ancestry and the signed recovery confirmation.
    /// No network packet may call this storage operation directly.
    pub fn blackchpok_compare_and_set(&mut self, scope: &[u8;48],
        prior: BlackChpokRecoveryJournalHead, next: BlackChpokRecoveryJournalHead)
        -> Result<(), BlackChpokAnchorStoreError> {
        use BlackChpokAnchorStoreError as E;
        if self.blackchpok_head(scope)? != prior { return Err(E::FloorMismatch); }
        if !blackchpok_anchor_transition(prior, next) { return Err(E::Transition); }
        let record = blackchpok_anchor_record(self.scope, prior, next);
        let sync = match blackchpok_store_candidate(&self.lease.root, next.revision + 1, &record) {
            Ok(sync) => sync,
            Err(error) => { self.poisoned = true; return Err(E::Storage(error)); }
        };
        self.head = next;
        self.sync = sync;
        Ok(())
    }
}

impl BlackChpokRecoveryAnchor for BlackChpokRecoveryAnchorStore {
    fn blackchpok_read_head(&mut self, scope: &[u8;48]) -> Result<BlackChpokRecoveryJournalHead, ()> {
        self.blackchpok_head(scope).map_err(|_| ())
    }

    fn blackchpok_retain_head(&mut self, scope: &[u8;48],
        prior: BlackChpokRecoveryJournalHead, next: BlackChpokRecoveryJournalHead) -> Result<(), ()> {
        self.blackchpok_compare_and_set(scope, prior, next).map_err(|_| ())
    }
}
