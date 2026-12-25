//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-PHASE-BLOCK-STORE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: durable isolated dual-phase block archive and exact replay.
//! INVARIANT: both pinned quorums and full execution before create-only sync,
//! sync before logical state swap; exact independent identity at recovery.
//! BOUNDARY: trusted private filesystem, fixed membership and genesis;
//! no production finality, cross-parent signer custody or independent anchor backend.
//! HANDOFF: docs/blackchpok_handoff.md

use std::{io, path::Path};
use aws_lc_rs::digest::{Context, digest, SHA384};
use blackchpok_chain_core::blackchpok_checkpoint_store::{
    blackchpok_read_candidate_bounded, blackchpok_store_candidate,
    BlackChpokCheckpointError, BlackChpokCheckpointSync,
};
use crate::{
    blackchpok_consensus_phases::{BlackChpokPhaseContext, BlackChpokPhaseValue,
        BlackChpokVotePhase, BLACKCHPOK_PHASE_CERTIFICATE_MAX_BYTES},
    blackchpok_consensus_rounds::BLACKCHPOK_MAX_REVIEW_ROUND,
    blackchpok_review_block::{BlackChpokReviewBlocks, BlackChpokBlockHead,
        BlackChpokPhaseReview, BlackChpokPhaseReviewError, BLACKCHPOK_BLOCK_MAX_BYTES},
};
use super::{BlackChpokStorageLease, BlackChpokRevisionError, blackchpok_candidate_count,
    blackchpok_checked_root,
    blackchpok_recovery_anchor_store::{BlackChpokRecoveryAnchorStore, BlackChpokAnchorStoreError},
    blackchpok_recovery_journal::BlackChpokRecoveryJournalHead};

const BLACKCHPOK_PHASE_STORE_DOMAIN: &[u8] = b"BLACKCHPOK:CHAIN:PHASE-BLOCK-STORE:v1\0";
const BLACKCHPOK_PHASE_STORE_SCOPE: &[u8] = b"BLACKCHPOK:CHAIN:PHASE-BLOCK-SCOPE:v1\0";
pub const BLACKCHPOK_PHASE_STORE_MAX_HEIGHT: u64 = 4096;
const BLACKCHPOK_PHASE_RECORD_HEADER: usize = BLACKCHPOK_PHASE_STORE_DOMAIN.len() + 48 + 8 + 48 + 8 + 3 * 4;
pub const BLACKCHPOK_PHASE_RECORD_MAX: usize = BLACKCHPOK_PHASE_RECORD_HEADER
    + BLACKCHPOK_BLOCK_MAX_BYTES + 2 * BLACKCHPOK_PHASE_CERTIFICATE_MAX_BYTES + 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokPhaseBlockIdentity {
    pub head: BlackChpokBlockHead,
    pub record_digest: [u8;48],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokPhaseBlockReceipt {
    pub identity: BlackChpokPhaseBlockIdentity,
    pub sync: BlackChpokCheckpointSync,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokPhaseBlockStoreError {
    Io(io::ErrorKind),
    Directory(BlackChpokRevisionError),
    Storage(BlackChpokCheckpointError),
    Review(BlackChpokPhaseReviewError),
    Scope,
    Layout,
    IdentityMismatch,
    Capacity,
    Poisoned,
}

impl From<BlackChpokPhaseReviewError> for BlackChpokPhaseBlockStoreError {
    fn from(error: BlackChpokPhaseReviewError) -> Self { Self::Review(error) }
}

pub struct BlackChpokPhaseBlockStore {
    lease: BlackChpokStorageLease,
    review: BlackChpokPhaseReview,
    scope: [u8;48],
    identity: BlackChpokPhaseBlockIdentity,
    poisoned: bool,
}

fn blackchpok_phase_record_digest(bytes: &[u8]) -> [u8;48] {
    let mut result = [0;48];
    result.copy_from_slice(digest(&SHA384, bytes).as_ref());
    result
}

fn blackchpok_phase_store_scope(blocks: &BlackChpokReviewBlocks)
    -> Result<[u8;48], BlackChpokPhaseBlockStoreError> {
    use BlackChpokPhaseBlockStoreError as E;
    if blocks.blackchpok_head() != blocks.blackchpok_genesis() { return Err(E::Scope); }
    let context = BlackChpokPhaseContext::blackchpok_new(blocks, 0, BlackChpokVotePhase::Prevote)
        .map_err(|_| E::Scope)?;
    let message = context.blackchpok_message(BlackChpokPhaseValue::Nil).map_err(|_| E::Scope)?;
    let mut hash = Context::new(&SHA384);
    hash.update(BLACKCHPOK_PHASE_STORE_SCOPE);
    hash.update(&message);
    let mut result = [0;48];
    result.copy_from_slice(hash.finish().as_ref());
    Ok(result)
}

fn blackchpok_phase_record(scope: [u8;48], prior: BlackChpokPhaseBlockIdentity,
    round: u64, proposal: &[u8], prevote: &[u8], precommit: &[u8])
    -> Result<(Vec<u8>, [u8;48]), BlackChpokPhaseBlockStoreError> {
    use BlackChpokPhaseBlockStoreError as E;
    if prior.head.height >= BLACKCHPOK_PHASE_STORE_MAX_HEIGHT || round > BLACKCHPOK_MAX_REVIEW_ROUND
        || proposal.len() > BLACKCHPOK_BLOCK_MAX_BYTES
        || prevote.len() > BLACKCHPOK_PHASE_CERTIFICATE_MAX_BYTES
        || precommit.len() > BLACKCHPOK_PHASE_CERTIFICATE_MAX_BYTES { return Err(E::Capacity); }
    if proposal.is_empty() || prevote.is_empty() || precommit.is_empty() { return Err(E::Layout); }
    let mut bytes = Vec::with_capacity(BLACKCHPOK_PHASE_RECORD_HEADER
        + proposal.len() + prevote.len() + precommit.len() + 48);
    bytes.extend_from_slice(BLACKCHPOK_PHASE_STORE_DOMAIN);
    bytes.extend_from_slice(&scope);
    bytes.extend_from_slice(&(prior.head.height + 1).to_be_bytes());
    bytes.extend_from_slice(&prior.record_digest);
    bytes.extend_from_slice(&round.to_be_bytes());
    for part in [proposal, prevote, precommit] {
        bytes.extend_from_slice(&(part.len() as u32).to_be_bytes());
    }
    for part in [proposal, prevote, precommit] { bytes.extend_from_slice(part); }
    let hash = blackchpok_phase_record_digest(&bytes);
    bytes.extend_from_slice(&hash);
    Ok((bytes, hash))
}

struct BlackChpokStoredPhaseBlock<'a> {
    round: u64,
    proposal: &'a [u8],
    prevote: &'a [u8],
    precommit: &'a [u8],
    digest: [u8;48],
}

fn blackchpok_phase_decode_record(scope: [u8;48], prior: BlackChpokPhaseBlockIdentity,
    bytes: &[u8]) -> Result<BlackChpokStoredPhaseBlock<'_>, BlackChpokPhaseBlockStoreError> {
    use BlackChpokPhaseBlockStoreError as E;
    if bytes.len() > BLACKCHPOK_PHASE_RECORD_MAX { return Err(E::Capacity); }
    if bytes.len() <= BLACKCHPOK_PHASE_RECORD_HEADER + 48 { return Err(E::Layout); }
    let offset = BLACKCHPOK_PHASE_STORE_DOMAIN.len() + 48 + 8 + 48;
    let round = u64::from_be_bytes(bytes[offset..offset+8].try_into().map_err(|_| E::Layout)?);
    let p = u32::from_be_bytes(bytes[offset+8..offset+12].try_into().map_err(|_| E::Layout)?) as usize;
    let v = u32::from_be_bytes(bytes[offset+12..offset+16].try_into().map_err(|_| E::Layout)?) as usize;
    let c = u32::from_be_bytes(bytes[offset+16..offset+20].try_into().map_err(|_| E::Layout)?) as usize;
    if p > BLACKCHPOK_BLOCK_MAX_BYTES || v > BLACKCHPOK_PHASE_CERTIFICATE_MAX_BYTES
        || c > BLACKCHPOK_PHASE_CERTIFICATE_MAX_BYTES { return Err(E::Capacity); }
    let a = BLACKCHPOK_PHASE_RECORD_HEADER + p;
    let b = a + v;
    let end = b + c;
    if bytes.len() != end + 48 { return Err(E::Layout); }
    let proposal = &bytes[BLACKCHPOK_PHASE_RECORD_HEADER..a];
    let prevote = &bytes[a..b];
    let precommit = &bytes[b..end];
    let (canonical, digest) = blackchpok_phase_record(scope, prior, round, proposal, prevote, precommit)?;
    if canonical.as_slice() != bytes { return Err(E::Layout); }
    Ok(BlackChpokStoredPhaseBlock { round, proposal, prevote, precommit, digest })
}

impl BlackChpokPhaseBlockStore {
    pub fn blackchpok_initial(blocks: &BlackChpokReviewBlocks)
        -> Result<BlackChpokPhaseBlockIdentity, BlackChpokPhaseBlockStoreError> {
        Ok(BlackChpokPhaseBlockIdentity { head: blocks.blackchpok_genesis(),
            record_digest: blackchpok_phase_store_scope(blocks)? })
    }

    /// Recover from independently provisioned genesis and exact archive
    /// identity. Never select newest, truncate or adopt an extra suffix.
    pub fn blackchpok_claim(root: &Path, blocks: BlackChpokReviewBlocks,
        expected: BlackChpokPhaseBlockIdentity) -> Result<Self, BlackChpokPhaseBlockStoreError> {
        use BlackChpokPhaseBlockStoreError as E;
        let store = Self::blackchpok_claim_retained(root, blocks, expected.head.height, expected.record_digest)?;
        if store.identity != expected { return Err(E::IdentityMismatch); }
        Ok(store)
    }

    // The independently retained height and linked record digest bind the
    // full replay, including the resulting block and state identities.
    fn blackchpok_claim_retained(root: &Path, blocks: BlackChpokReviewBlocks,
        height: u64, digest: [u8;48]) -> Result<Self, BlackChpokPhaseBlockStoreError> {
        use BlackChpokPhaseBlockStoreError as E;
        if height > BLACKCHPOK_PHASE_STORE_MAX_HEIGHT { return Err(E::Capacity); }
        let mut identity = Self::blackchpok_initial(&blocks)?;
        let scope = identity.record_digest;
        let mut review = BlackChpokPhaseReview::blackchpok_new(blocks)?;
        let lease = BlackChpokStorageLease::blackchpok_claim(root).map_err(|e| E::Io(e.kind()))?;
        let count = blackchpok_candidate_count(&lease.root, BLACKCHPOK_PHASE_STORE_MAX_HEIGHT).map_err(E::Directory)?;
        if count != height { return Err(E::IdentityMismatch); }
        for height in 1..=count {
            let bytes = blackchpok_read_candidate_bounded(&lease.root, height, BLACKCHPOK_PHASE_RECORD_MAX)
                .map_err(E::Storage)?;
            let record = blackchpok_phase_decode_record(scope, identity, &bytes)?;
            let head = review.blackchpok_accept(record.proposal, record.round, record.prevote, record.precommit)?;
            if head.height != height { return Err(E::Layout); }
            identity = BlackChpokPhaseBlockIdentity { head, record_digest: record.digest };
        }
        if identity.head.height != height || identity.record_digest != digest { return Err(E::IdentityMismatch); }
        Ok(Self { lease, review, scope, identity, poisoned: false })
    }

    pub fn blackchpok_identity(&self) -> Result<BlackChpokPhaseBlockIdentity, BlackChpokPhaseBlockStoreError> {
        if self.poisoned { Err(BlackChpokPhaseBlockStoreError::Poisoned) } else { Ok(self.identity) }
    }

    /// Read-only context; never expose the legacy mutable executor.
    pub fn blackchpok_blocks(&self, confirmed: BlackChpokPhaseBlockIdentity)
        -> Result<&BlackChpokReviewBlocks, BlackChpokPhaseBlockStoreError> {
        if self.blackchpok_identity()? != confirmed { return Err(BlackChpokPhaseBlockStoreError::IdentityMismatch); }
        Ok(self.review.blackchpok_blocks())
    }

    /// Preserve evidence on any storage failure; no automatic repair.
    /// Receipt still requires independent retention, not local self-approval.
    pub fn blackchpok_publish(&mut self, confirmed: BlackChpokPhaseBlockIdentity,
        proposal: &[u8], round: u64, prevote: &[u8], precommit: &[u8])
        -> Result<BlackChpokPhaseBlockReceipt, BlackChpokPhaseBlockStoreError> {
        use BlackChpokPhaseBlockStoreError as E;
        let prior = self.blackchpok_identity()?;
        if prior != confirmed { return Err(E::IdentityMismatch); }
        let (record, record_digest) = blackchpok_phase_record(self.scope, prior, round, proposal, prevote, precommit)?;
        let root = &self.lease.root;
        let mut sync = None;
        let result = self.review.blackchpok_accept_after(proposal, round, prevote, precommit, |head| {
            let stored = blackchpok_store_candidate(root, head.height, &record).map_err(E::Storage)?;
            sync = Some(stored);
            Ok(())
        });
        match result {
            Ok(head) => {
                let Some(sync) = sync else { self.poisoned = true; return Err(E::Layout); };
                self.identity = BlackChpokPhaseBlockIdentity { head, record_digest };
                Ok(BlackChpokPhaseBlockReceipt { identity: self.identity, sync })
            }
            Err(error) => {
                if matches!(error, E::Storage(_)) { self.poisoned = true; }
                Err(error)
            }
        }
    }
}

/// BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-PHASE-ARCHIVE-AUTHORITY; STATE=IMPLEMENTED_UNVERIFIED
/// Typed external floor for the phase archive, never a recovery-journal
/// revision or a raw network-provided assertion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokPhaseArchiveFloor {
    pub height: u64,
    pub record_digest: [u8;48],
}

impl BlackChpokPhaseArchiveFloor {
    pub fn blackchpok_from_identity(identity: BlackChpokPhaseBlockIdentity) -> Self {
        Self { height: identity.head.height, record_digest: identity.record_digest }
    }

    fn blackchpok_retained(self) -> BlackChpokRecoveryJournalHead {
        BlackChpokRecoveryJournalHead { revision: self.height, digest: self.record_digest }
    }
}

const BLACKCHPOK_PHASE_ANCHOR_SCOPE: &[u8] = b"BLACKCHPOK:CHAIN:PHASE-ARCHIVE-ANCHOR:v1\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokPhaseArchiveError {
    Archive(BlackChpokPhaseBlockStoreError),
    Anchor(BlackChpokAnchorStoreError),
    Root(io::ErrorKind),
    RootOverlap,
    AnchorMismatch,
    RetentionUncertain,
    Capacity,
    Poisoned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokPhaseArchiveReceipt {
    pub block: BlackChpokPhaseBlockReceipt,
    pub anchor_sync: BlackChpokCheckpointSync,
}

/// Owns both exclusive leases. No direct mutable archive or anchor access
/// escapes. The disk adapter is trusted, not hardware anti-rollback; the
/// operator must place it in a genuinely independent failure domain.
/// Two local directories alone do not establish physical independence.
pub struct BlackChpokPhaseArchiveAuthority {
    archive: BlackChpokPhaseBlockStore,
    anchor: BlackChpokRecoveryAnchorStore,
    scope: [u8;48],
    poisoned: bool,
}

fn blackchpok_phase_anchor_scope(initial: BlackChpokPhaseBlockIdentity) -> [u8;48] {
    let mut hash = Context::new(&SHA384);
    hash.update(BLACKCHPOK_PHASE_ANCHOR_SCOPE);
    hash.update(&initial.record_digest);
    let mut result = [0;48];
    result.copy_from_slice(hash.finish().as_ref());
    result
}

fn blackchpok_phase_roots(archive: &Path, anchor: &Path)
    -> Result<(std::path::PathBuf, std::path::PathBuf), BlackChpokPhaseArchiveError> {
    use BlackChpokPhaseArchiveError as E;
    let archive = blackchpok_checked_root(archive).map_err(|e| E::Root(e.kind()))?;
    let anchor = blackchpok_checked_root(anchor).map_err(|e| E::Root(e.kind()))?;
    if archive.starts_with(&anchor) || anchor.starts_with(&archive) { return Err(E::RootOverlap); }
    Ok((archive, anchor))
}

impl BlackChpokPhaseArchiveAuthority {
    /// Explicit new provisioning only. Both roots must be existing trusted
    /// directories, the archive empty, the anchor never initialized.
    /// Ordinary restart must use claim, not this operation.
    pub fn blackchpok_initialize(archive_root: &Path, anchor_root: &Path,
        blocks: BlackChpokReviewBlocks) -> Result<Self, BlackChpokPhaseArchiveError> {
        use BlackChpokPhaseArchiveError as E;
        let (archive_root, anchor_root) = blackchpok_phase_roots(archive_root, anchor_root)?;
        let initial = BlackChpokPhaseBlockStore::blackchpok_initial(&blocks).map_err(E::Archive)?;
        let scope = blackchpok_phase_anchor_scope(initial);
        let archive = BlackChpokPhaseBlockStore::blackchpok_claim(&archive_root, blocks, initial).map_err(E::Archive)?;
        let anchor = BlackChpokRecoveryAnchorStore::blackchpok_initialize_scoped(
            &anchor_root, scope, BlackChpokPhaseArchiveFloor::blackchpok_from_identity(initial).blackchpok_retained())
            .map_err(E::Anchor)?;
        Ok(Self { archive, anchor, scope, poisoned: false })
    }

    /// Open the protected anchor first and independently replay the
    /// primary archive to that exact retained height and digest. Never
    /// adopt an extra primary suffix or fill a missing record implicitly.
    pub fn blackchpok_claim(archive_root: &Path, anchor_root: &Path,
        blocks: BlackChpokReviewBlocks, floor: BlackChpokPhaseArchiveFloor)
        -> Result<Self, BlackChpokPhaseArchiveError> {
        use BlackChpokPhaseArchiveError as E;
        if floor.height > BLACKCHPOK_PHASE_STORE_MAX_HEIGHT { return Err(E::Capacity); }
        let (archive_root, anchor_root) = blackchpok_phase_roots(archive_root, anchor_root)?;
        let initial = BlackChpokPhaseBlockStore::blackchpok_initial(&blocks).map_err(E::Archive)?;
        let scope = blackchpok_phase_anchor_scope(initial);
        let anchor = BlackChpokRecoveryAnchorStore::blackchpok_claim_scoped(&anchor_root, scope,
            BlackChpokPhaseArchiveFloor::blackchpok_from_identity(initial).blackchpok_retained(),
            floor.blackchpok_retained()).map_err(E::Anchor)?;
        let retained = anchor.blackchpok_head(&scope).map_err(E::Anchor)?;
        let archive = BlackChpokPhaseBlockStore::blackchpok_claim_retained(&archive_root, blocks,
            retained.revision, retained.digest).map_err(E::Archive)?;
        Ok(Self { archive, anchor, scope, poisoned: false })
    }

    pub fn blackchpok_identity(&self) -> Result<BlackChpokPhaseBlockIdentity, BlackChpokPhaseArchiveError> {
        use BlackChpokPhaseArchiveError as E;
        if self.poisoned { return Err(E::Poisoned); }
        let local = self.archive.blackchpok_identity().map_err(E::Archive)?;
        if self.anchor.blackchpok_head(&self.scope).map_err(E::Anchor)?
            != BlackChpokPhaseArchiveFloor::blackchpok_from_identity(local).blackchpok_retained() {
            return Err(E::AnchorMismatch);
        }
        Ok(local)
    }

    pub fn blackchpok_blocks(&self) -> Result<&BlackChpokReviewBlocks, BlackChpokPhaseArchiveError> {
        self.archive.blackchpok_blocks(self.blackchpok_identity()?).map_err(BlackChpokPhaseArchiveError::Archive)
    }

    /// Local archive sync, then scoped monotonic retention and readback.
    /// No receipt or read-only executor escapes after uncertain retention.
    /// There is no distributed atomicity: preserve the unconfirmed suffix
    /// for explicit reconciliation. Never roll back, overwrite or retry it.
    pub fn blackchpok_publish(&mut self, proposal: &[u8], round: u64,
        prevote: &[u8], precommit: &[u8]) -> Result<BlackChpokPhaseArchiveReceipt, BlackChpokPhaseArchiveError> {
        use BlackChpokPhaseArchiveError as E;
        let prior = self.blackchpok_identity()?;
        let block = self.archive.blackchpok_publish(prior, proposal, round, prevote, precommit).map_err(E::Archive)?;
        let prior = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(prior).blackchpok_retained();
        let next = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(block.identity).blackchpok_retained();
        // Mark unavailable before attempting the second durable write.
        self.poisoned = true;
        self.anchor.blackchpok_compare_and_set(&self.scope, prior, next)
            .map_err(|_| E::RetentionUncertain)?;
        if self.anchor.blackchpok_head(&self.scope).map_err(|_| E::RetentionUncertain)? != next {
            return Err(E::RetentionUncertain);
        }
        let anchor_sync = self.anchor.blackchpok_sync_level().map_err(|_| E::RetentionUncertain)?;
        self.poisoned = false;
        Ok(BlackChpokPhaseArchiveReceipt { block, anchor_sync })
    }
}
