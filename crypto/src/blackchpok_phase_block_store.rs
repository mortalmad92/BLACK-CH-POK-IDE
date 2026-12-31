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
    history: Vec<BlackChpokPhaseBlockIdentity>,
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

pub(super) fn blackchpok_phase_record(scope: [u8;48], prior: BlackChpokPhaseBlockIdentity,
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
        let store = Self::blackchpok_claim_retained(root, blocks, expected.head.height, expected.record_digest,true)?;
        if store.identity != expected { return Err(E::IdentityMismatch); }
        Ok(store)
    }

    // The independently retained height and linked record digest bind the
    // full replay, including the resulting block and state identities.
    fn blackchpok_claim_retained(root: &Path, blocks: BlackChpokReviewBlocks,
        height: u64, digest: [u8;48],provision:bool) -> Result<Self, BlackChpokPhaseBlockStoreError> {
        use BlackChpokPhaseBlockStoreError as E;
        if height > BLACKCHPOK_PHASE_STORE_MAX_HEIGHT { return Err(E::Capacity); }
        let lease = if provision&&height==0{BlackChpokStorageLease::blackchpok_claim(root)}
            else{BlackChpokStorageLease::blackchpok_claim_existing(root)}.map_err(|e| E::Io(e.kind()))?;
        Self::blackchpok_replay_retained(lease,blocks,height,digest)
    }

    // The caller retains the same archive lease from observation through
    // exact replay and any subsequent repair. Never release and reacquire
    // ownership merely to distinguish two interrupted publication states.
    fn blackchpok_replay_retained(lease:BlackChpokStorageLease,blocks:BlackChpokReviewBlocks,
        height:u64,digest:[u8;48])->Result<Self,BlackChpokPhaseBlockStoreError>{
        use BlackChpokPhaseBlockStoreError as E;
        if height>BLACKCHPOK_PHASE_STORE_MAX_HEIGHT{return Err(E::Capacity);}
        let mut identity=Self::blackchpok_initial(&blocks)?;
        let scope=identity.record_digest;
        let mut review=BlackChpokPhaseReview::blackchpok_new(blocks)?;
        let count = blackchpok_candidate_count(&lease.root, BLACKCHPOK_PHASE_STORE_MAX_HEIGHT).map_err(E::Directory)?;
        if count != height { return Err(E::IdentityMismatch); }
        let mut history = vec![identity];
        for height in 1..=count {
            let bytes = blackchpok_read_candidate_bounded(&lease.root, height, BLACKCHPOK_PHASE_RECORD_MAX)
                .map_err(E::Storage)?;
            let record = blackchpok_phase_decode_record(scope, identity, &bytes)?;
            let head = review.blackchpok_accept(record.proposal, record.round, record.prevote, record.precommit)?;
            if head.height != height { return Err(E::Layout); }
            identity = BlackChpokPhaseBlockIdentity { head, record_digest: record.digest };
            history.push(identity);
        }
        if identity.head.height != height || identity.record_digest != digest { return Err(E::IdentityMismatch); }
        Ok(Self { lease, review, scope, identity, history, poisoned: false })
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

    /// The in-memory index is reconstructed only by verified replay and
    /// extended only by successful publication. Never trust a disk index.
    fn blackchpok_history_identity(&self, height: u64)
        -> Result<BlackChpokPhaseBlockIdentity, BlackChpokPhaseBlockStoreError> {
        use BlackChpokPhaseBlockStoreError as E;
        if height > self.blackchpok_identity()?.head.height { return Err(E::IdentityMismatch); }
        let index = usize::try_from(height).map_err(|_| E::Capacity)?;
        let identity = *self.history.get(index).ok_or(E::Layout)?;
        if identity.head.height != height { return Err(E::Layout); }
        Ok(identity)
    }

    /// Re-read only a confirmed historical record under the existing lease.
    /// Both the predecessor and record digest come from verified history.
    fn blackchpok_export_at(&self, confirmed: BlackChpokPhaseBlockIdentity, height: u64)
        -> Result<Vec<u8>, BlackChpokPhaseBlockStoreError> {
        use BlackChpokPhaseBlockStoreError as E;
        if self.blackchpok_identity()? != confirmed { return Err(E::IdentityMismatch); }
        let prior = self.blackchpok_history_identity(height.checked_sub(1).ok_or(E::Layout)?)?;
        let expected = self.blackchpok_history_identity(height)?;
        let bytes = blackchpok_read_candidate_bounded(&self.lease.root, height,
            BLACKCHPOK_PHASE_RECORD_MAX).map_err(E::Storage)?;
        let record = blackchpok_phase_decode_record(self.scope, prior, &bytes)?;
        if record.digest != expected.record_digest { return Err(E::IdentityMismatch); }
        crate::blackchpok_public_archive::BlackChpokPublicBundle {
            round: record.round, proposal: record.proposal, prevote: record.prevote,
            precommit: record.precommit,
        }.blackchpok_encode().map_err(|_| E::Layout)
    }

    /// Preflight the exact linked record digests of a bounded batch before
    /// any writes. This is not quorum validation; publication still executes
    /// the existing complete independent verifier on every block.
    fn blackchpok_check_batch(&self, confirmed: BlackChpokPhaseBlockIdentity,
        target: BlackChpokPhaseArchiveFloor, bundles: &[Vec<u8>])
        -> Result<(), BlackChpokPhaseBlockStoreError> {
        use BlackChpokPhaseBlockStoreError as E;
        if self.blackchpok_identity()? != confirmed { return Err(E::IdentityMismatch); }
        if bundles.is_empty() || bundles.len() > crate::blackchpok_public_archive::BLACKCHPOK_CATCHUP_MAX_BLOCKS {
            return Err(E::Capacity);
        }
        if confirmed.head.height.checked_add(bundles.len() as u64) != Some(target.height)
            || target.height > BLACKCHPOK_PHASE_STORE_MAX_HEIGHT { return Err(E::IdentityMismatch); }
        let mut prior = confirmed;
        for bytes in bundles {
            let bundle = crate::blackchpok_public_archive::BlackChpokPublicBundle::blackchpok_decode(bytes)
                .map_err(|_| E::Layout)?;
            let (_, digest) = blackchpok_phase_record(self.scope, prior, bundle.round,
                bundle.proposal, bundle.prevote, bundle.precommit)?;
            prior.head.height += 1;
            prior.record_digest = digest;
        }
        if prior.record_digest != target.record_digest { return Err(E::IdentityMismatch); }
        Ok(())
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
                self.history.push(self.identity);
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
    Resources(crate::blackchpok_resource_gate::BlackChpokResourceError),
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
struct BlackChpokLegacyPhaseArchiveAuthority {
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

impl BlackChpokLegacyPhaseArchiveAuthority {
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
            retained.revision, retained.digest,false).map_err(E::Archive)?;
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

    pub fn blackchpok_export_latest(&self) -> Result<Vec<u8>, BlackChpokPhaseArchiveError> {
        let identity = self.blackchpok_identity()?;
        self.archive.blackchpok_export_at(identity, identity.head.height).map_err(BlackChpokPhaseArchiveError::Archive)
    }

    /// Historical identity from the already verified, retained archive.
    /// Not a network freshness assertion or a disk-selected newest record.
    pub fn blackchpok_floor_at(&self,height:u64)->Result<BlackChpokPhaseArchiveFloor,BlackChpokPhaseArchiveError>{
        self.blackchpok_identity()?;
        let identity=self.archive.blackchpok_history_identity(height).map_err(BlackChpokPhaseArchiveError::Archive)?;
        Ok(BlackChpokPhaseArchiveFloor::blackchpok_from_identity(identity))
    }

    pub fn blackchpok_export_range(&self, prior: BlackChpokPhaseArchiveFloor, end: u64)
        -> Result<Vec<Vec<u8>>, BlackChpokPhaseArchiveError> {
        use BlackChpokPhaseArchiveError as E;
        let identity = self.blackchpok_identity()?;
        let count = end.checked_sub(prior.height).ok_or(E::Capacity)?;
        if count == 0 || count > crate::blackchpok_public_archive::BLACKCHPOK_CATCHUP_MAX_BLOCKS as u64
            || end > identity.head.height { return Err(E::Capacity); }
        let known = self.archive.blackchpok_history_identity(prior.height).map_err(E::Archive)?;
        if known.record_digest != prior.record_digest { return Err(E::AnchorMismatch); }
        (prior.height + 1..=end).map(|height|
            self.archive.blackchpok_export_at(identity, height).map_err(E::Archive)).collect()
    }

    pub(crate) fn blackchpok_check_batch(&self, target: BlackChpokPhaseArchiveFloor, bundles: &[Vec<u8>])
        -> Result<(), BlackChpokPhaseArchiveError> {
        self.archive.blackchpok_check_batch(self.blackchpok_identity()?, target, bundles)
            .map_err(BlackChpokPhaseArchiveError::Archive)
    }

    /// Called only with the separately retained history intent held.
    /// Independently replay the entire exact target, and repair at most
    /// one missing local anchor CAS. Never choose a disk-derived floor.
    fn blackchpok_recover_public_target(root:&Path,anchor:&Path,blocks:BlackChpokReviewBlocks,
        prior:BlackChpokPhaseArchiveFloor,target:BlackChpokPhaseArchiveFloor,allow_repair:bool)
        ->Result<Self,BlackChpokPhaseArchiveError>{
        Self::blackchpok_recover_public_transition(root,anchor,blocks,prior,target,allow_repair,false)
    }

    // A separately retained exact intent permits precisely two states:
    // the original predecessor, or the independently pinned successor.
    // The archive count chooses only which of those pins to replay, not
    // a new authority. A torn record or unknown suffix never triggers fetch.
    fn blackchpok_recover_public_transition(root:&Path,anchor:&Path,blocks:BlackChpokReviewBlocks,
        prior:BlackChpokPhaseArchiveFloor,target:BlackChpokPhaseArchiveFloor,allow_repair:bool,allow_prior:bool)
        ->Result<Self,BlackChpokPhaseArchiveError>{
        use BlackChpokPhaseArchiveError as E;
        if allow_prior&&(!allow_repair||prior.height.checked_add(1)!=Some(target.height)){
            return Err(E::AnchorMismatch);
        }
        if target.height<=prior.height||target.height>BLACKCHPOK_PHASE_STORE_MAX_HEIGHT{return Err(E::Capacity);}
        let (root,anchor_root)=blackchpok_phase_roots(root,anchor)?;
        for path in [&root,&anchor_root]{
            std::fs::symlink_metadata(path.join(super::BLACKCHPOK_LEASE_NAME)).map_err(|e|E::Root(e.kind()))?;
        }
        let initial=BlackChpokPhaseBlockStore::blackchpok_initial(&blocks).map_err(E::Archive)?;
        let scope=blackchpok_phase_anchor_scope(initial);
        let mut anchor=BlackChpokRecoveryAnchorStore::blackchpok_claim_scoped(&anchor_root,scope,
            BlackChpokPhaseArchiveFloor::blackchpok_from_identity(initial).blackchpok_retained(),
            prior.blackchpok_retained()).map_err(E::Anchor)?;
        let observed=anchor.blackchpok_head(&scope).map_err(E::Anchor)?;
        let next=target.blackchpok_retained();
        let repair=observed!=next;
        if repair&&(!allow_repair||observed!=prior.blackchpok_retained()
            ||prior.height.checked_add(1)!=Some(target.height)){return Err(E::AnchorMismatch);}
        let lease=BlackChpokStorageLease::blackchpok_claim_existing(&root)
            .map_err(|e|E::Root(e.kind()))?;
        let count=blackchpok_candidate_count(&lease.root,BLACKCHPOK_PHASE_STORE_MAX_HEIGHT)
            .map_err(|e|E::Archive(BlackChpokPhaseBlockStoreError::Directory(e)))?;
        if allow_prior&&count==prior.height&&observed==prior.blackchpok_retained(){
            let archive=BlackChpokPhaseBlockStore::blackchpok_replay_retained(lease,blocks,
                prior.height,prior.record_digest).map_err(E::Archive)?;
            return Ok(Self{archive,anchor,scope,poisoned:false});
        }
        if count!=target.height{return Err(E::AnchorMismatch);}
        let archive=BlackChpokPhaseBlockStore::blackchpok_replay_retained(lease,blocks,target.height,target.record_digest)
            .map_err(E::Archive)?;
        if BlackChpokPhaseArchiveFloor::blackchpok_from_identity(
            archive.blackchpok_history_identity(prior.height).map_err(E::Archive)?)!=prior{return Err(E::AnchorMismatch);}
        if repair{
            use blackchpok_chain_core::blackchpok_checkpoint_store::blackchpok_resync_candidate;
            let bytes=blackchpok_read_candidate_bounded(&root,target.height,BLACKCHPOK_PHASE_RECORD_MAX)
                .map_err(|e|E::Archive(BlackChpokPhaseBlockStoreError::Storage(e)))?;
            // The replay above verified this record; recheck its exact
            // linked digest before the explicit durability barrier.
            let previous=archive.blackchpok_history_identity(prior.height).map_err(E::Archive)?;
            let record=blackchpok_phase_decode_record(archive.scope,previous,&bytes).map_err(E::Archive)?;
            if record.digest!=target.record_digest{return Err(E::AnchorMismatch);}
            blackchpok_resync_candidate(&root,target.height,&bytes)
                .map_err(|e|E::Archive(BlackChpokPhaseBlockStoreError::Storage(e)))?;
            anchor.blackchpok_compare_and_set(&scope,observed,next).map_err(|_|E::RetentionUncertain)?;
        }
        if anchor.blackchpok_head(&scope).map_err(E::Anchor)?!=next{return Err(E::AnchorMismatch);}
        Ok(Self{archive,anchor,scope,poisoned:false})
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

use super::blackchpok_adaptive_archive::{BlackChpokAdaptiveError,BlackChpokAdaptiveHead,BlackChpokPreparedHistory,BlackChpokSegmentPhaseAuthority};
// Adaptive export errors already contain a public archive error, which
// itself contains this authority error. Flatten at the backend boundary
// rather than introduce a recursive value type or heap-boxed error.
fn blackchpok_segment_authority_error(error:BlackChpokAdaptiveError)->BlackChpokPhaseArchiveError{
    use BlackChpokAdaptiveError as A;
    use BlackChpokPhaseArchiveError as E;
    match error{
        A::Scope|A::Conflict=>E::AnchorMismatch,
        A::Layout|A::Archive(_)=>E::Archive(BlackChpokPhaseBlockStoreError::Layout),
        A::Budget=>E::Capacity,
        A::Poisoned=>E::Poisoned,
        A::Retention=>E::RetentionUncertain,
        A::Io(kind)=>E::Root(kind),
        A::Directory(error)=>E::Archive(BlackChpokPhaseBlockStoreError::Directory(error)),
        A::Storage(error)=>E::Archive(BlackChpokPhaseBlockStoreError::Storage(error)),
        A::Resources(error)=>E::Resources(error),
    }
}
use crate::blackchpok_resource_gate::BlackChpokResourceGate;
enum BlackChpokPhaseArchiveBackend{
    Legacy(BlackChpokLegacyPhaseArchiveAuthority),
    Segmented(BlackChpokSegmentPhaseAuthority),
}
/// One selected archive backend for the same durable signer authority.
/// Existing review roots remain readable; switching formats is never implicit.
pub struct BlackChpokPhaseArchiveAuthority{
    backend:BlackChpokPhaseArchiveBackend,
}
impl BlackChpokPhaseArchiveAuthority{
    pub fn blackchpok_initialize(root:&Path,anchor:&Path,blocks:BlackChpokReviewBlocks)
        ->Result<Self,BlackChpokPhaseArchiveError>{
        Ok(Self{backend:BlackChpokPhaseArchiveBackend::Legacy(
            BlackChpokLegacyPhaseArchiveAuthority::blackchpok_initialize(root,anchor,blocks)?)})
    }
    pub fn blackchpok_claim(root:&Path,anchor:&Path,blocks:BlackChpokReviewBlocks,floor:BlackChpokPhaseArchiveFloor)
        ->Result<Self,BlackChpokPhaseArchiveError>{
        Ok(Self{backend:BlackChpokPhaseArchiveBackend::Legacy(
            BlackChpokLegacyPhaseArchiveAuthority::blackchpok_claim(root,anchor,blocks,floor)?)})
    }
    pub(crate) fn blackchpok_recover_public_target(root:&Path,anchor:&Path,blocks:BlackChpokReviewBlocks,
        prior:BlackChpokPhaseArchiveFloor,target:BlackChpokPhaseArchiveFloor,allow_repair:bool)
        ->Result<Self,BlackChpokPhaseArchiveError>{
        Ok(Self{backend:BlackChpokPhaseArchiveBackend::Legacy(
            BlackChpokLegacyPhaseArchiveAuthority::blackchpok_recover_public_target(root,anchor,blocks,prior,target,allow_repair)?)})
    }
    pub(crate) fn blackchpok_resume_public_transition(root:&Path,anchor:&Path,blocks:BlackChpokReviewBlocks,
        prior:BlackChpokPhaseArchiveFloor,target:BlackChpokPhaseArchiveFloor)
        ->Result<Self,BlackChpokPhaseArchiveError>{
        Ok(Self{backend:BlackChpokPhaseArchiveBackend::Legacy(
            BlackChpokLegacyPhaseArchiveAuthority::blackchpok_recover_public_transition(
                root,anchor,blocks,prior,target,true,true)?)})
    }
    /// New, separately provisioned validator roots only; no migration.
    pub fn blackchpok_initialize_segmented(root:&Path,anchor:&Path,blocks:BlackChpokReviewBlocks,
        budget:u64,reserve:u64,gate:std::sync::Arc<BlackChpokResourceGate>)->Result<Self,BlackChpokPhaseArchiveError>{
        Ok(Self{backend:BlackChpokPhaseArchiveBackend::Segmented(
            BlackChpokSegmentPhaseAuthority::blackchpok_initialize(root,anchor,blocks,budget,reserve,gate)
                .map_err(blackchpok_segment_authority_error)?)})
    }
    /// Both the exact segment head and the independent signer tuple must
    /// be retained by the trusted host; no newest-file recovery.
    pub fn blackchpok_claim_segmented(root:&Path,anchor:&Path,blocks:BlackChpokReviewBlocks,
        budget:u64,reserve:u64,expected:BlackChpokAdaptiveHead,gate:std::sync::Arc<BlackChpokResourceGate>)
        ->Result<Self,BlackChpokPhaseArchiveError>{
        Ok(Self{backend:BlackChpokPhaseArchiveBackend::Segmented(
            BlackChpokSegmentPhaseAuthority::blackchpok_claim(root,anchor,blocks,budget,reserve,expected,gate)
                .map_err(blackchpok_segment_authority_error)?)})
    }
    /// Offline recovery of the exact segment anchor transition, before
    /// ordinary signer claim or final signer CAS reconciliation. Both
    /// segment heads must come from independent trusted retention.
    pub fn blackchpok_recover_segmented(root:&Path,anchor:&Path,blocks:BlackChpokReviewBlocks,
        budget:u64,reserve:u64,prior:BlackChpokAdaptiveHead,next:BlackChpokAdaptiveHead,
        gate:std::sync::Arc<BlackChpokResourceGate>,consent:bool)->Result<Self,BlackChpokPhaseArchiveError>{
        Ok(Self{backend:BlackChpokPhaseArchiveBackend::Segmented(
            BlackChpokSegmentPhaseAuthority::blackchpok_recover(root,anchor,blocks,budget,reserve,prior,next,gate,consent)
                .map_err(blackchpok_segment_authority_error)?)})
    }
    pub fn blackchpok_segment_head(&self)->Result<Option<BlackChpokAdaptiveHead>,BlackChpokPhaseArchiveError>{
        self.blackchpok_identity()?;
        match &self.backend{
            BlackChpokPhaseArchiveBackend::Legacy(_)=>Ok(None),
            BlackChpokPhaseArchiveBackend::Segmented(a)=>a.blackchpok_head().map(Some).map_err(blackchpok_segment_authority_error),
        }
    }
    fn blackchpok_scope(&self)->[u8;48]{
        match &self.backend{
            BlackChpokPhaseArchiveBackend::Legacy(a)=>a.archive.scope,
            BlackChpokPhaseArchiveBackend::Segmented(a)=>a.blackchpok_scope(),
        }
    }
    fn blackchpok_roots(&self)->(&Path,&Path){
        match &self.backend{
            BlackChpokPhaseArchiveBackend::Legacy(a)=>(&a.archive.lease.root,a.anchor.blackchpok_root()),
            BlackChpokPhaseArchiveBackend::Segmented(a)=>a.blackchpok_roots(),
        }
    }
    pub fn blackchpok_identity(&self)->Result<BlackChpokPhaseBlockIdentity,BlackChpokPhaseArchiveError>{
        match &self.backend{
            BlackChpokPhaseArchiveBackend::Legacy(a)=>a.blackchpok_identity(),
            BlackChpokPhaseArchiveBackend::Segmented(a)=>a.blackchpok_identity().map_err(blackchpok_segment_authority_error),
        }
    }
    pub fn blackchpok_blocks(&self)->Result<&BlackChpokReviewBlocks,BlackChpokPhaseArchiveError>{
        match &self.backend{
            BlackChpokPhaseArchiveBackend::Legacy(a)=>a.blackchpok_blocks(),
            BlackChpokPhaseArchiveBackend::Segmented(a)=>a.blackchpok_blocks().map_err(blackchpok_segment_authority_error),
        }
    }
    pub fn blackchpok_export_latest(&self)->Result<Vec<u8>,BlackChpokPhaseArchiveError>{
        match &self.backend{
            BlackChpokPhaseArchiveBackend::Legacy(a)=>a.blackchpok_export_latest(),
            BlackChpokPhaseArchiveBackend::Segmented(a)=>{
                let height=a.blackchpok_identity().map_err(blackchpok_segment_authority_error)?.head.height;
                let prior=self.blackchpok_floor_at(height.checked_sub(1).ok_or(BlackChpokPhaseArchiveError::Capacity)?)?;
                self.blackchpok_export_range(prior,height)?.pop().ok_or(BlackChpokPhaseArchiveError::Capacity)
            }
        }
    }
    pub fn blackchpok_floor_at(&self,height:u64)->Result<BlackChpokPhaseArchiveFloor,BlackChpokPhaseArchiveError>{
        match &self.backend{
            BlackChpokPhaseArchiveBackend::Legacy(a)=>a.blackchpok_floor_at(height),
            BlackChpokPhaseArchiveBackend::Segmented(a)=>a.blackchpok_floor_at(height).map_err(blackchpok_segment_authority_error),
        }
    }
    pub fn blackchpok_export_range(&self,prior:BlackChpokPhaseArchiveFloor,end:u64)
        ->Result<Vec<Vec<u8>>,BlackChpokPhaseArchiveError>{
        match &self.backend{
            BlackChpokPhaseArchiveBackend::Legacy(a)=>a.blackchpok_export_range(prior,end),
            BlackChpokPhaseArchiveBackend::Segmented(a)=>a.blackchpok_export_range(prior,end).map_err(blackchpok_segment_authority_error),
        }
    }
    pub(crate) fn blackchpok_check_batch(&self,target:BlackChpokPhaseArchiveFloor,bundles:&[Vec<u8>])
        ->Result<(),BlackChpokPhaseArchiveError>{
        use BlackChpokPhaseArchiveError as E;
        match &self.backend{
            BlackChpokPhaseArchiveBackend::Legacy(a)=>a.blackchpok_check_batch(target,bundles),
            BlackChpokPhaseArchiveBackend::Segmented(_)=>{
                let mut prior=self.blackchpok_identity()?;
                if bundles.is_empty()||bundles.len()>crate::blackchpok_public_archive::BLACKCHPOK_CATCHUP_MAX_BLOCKS
                    ||prior.head.height.checked_add(bundles.len() as u64)!=Some(target.height)
                    ||target.height>BLACKCHPOK_PHASE_STORE_MAX_HEIGHT{return Err(E::Capacity);}
                for bytes in bundles{
                    let bundle=crate::blackchpok_public_archive::BlackChpokPublicBundle::blackchpok_decode(bytes)
                        .map_err(|_|E::Archive(BlackChpokPhaseBlockStoreError::Layout))?;
                    let (_,digest)=blackchpok_phase_record(self.blackchpok_scope(),prior,bundle.round,bundle.proposal,
                        bundle.prevote,bundle.precommit).map_err(E::Archive)?;
                    prior.head.height+=1;prior.record_digest=digest;
                }
                if prior.record_digest!=target.record_digest{return Err(E::AnchorMismatch);}
                Ok(())
            }
        }
    }
    pub fn blackchpok_publish(&mut self,proposal:&[u8],round:u64,prevote:&[u8],precommit:&[u8])
        ->Result<BlackChpokPhaseArchiveReceipt,BlackChpokPhaseArchiveError>{
        match &mut self.backend{
            BlackChpokPhaseArchiveBackend::Legacy(a)=>a.blackchpok_publish(proposal,round,prevote,precommit),
            BlackChpokPhaseArchiveBackend::Segmented(a)=>a.blackchpok_publish(proposal,round,prevote,precommit)
                .map_err(blackchpok_segment_authority_error),
        }
    }
}

/// BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-PHASE-SIGNER-AUTHORITY; STATE=IMPLEMENTED_UNVERIFIED
/// An exact externally retained cross-parent reservation floor. The
/// anchor commits the entire tuple, not merely a height or round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokPhaseSignerFloor {
    pub revision: u64,
    pub archive: BlackChpokPhaseBlockIdentity,
    pub phase: BlackChpokPhaseLockHead,
}

use super::blackchpok_phase_lock::{BlackChpokPhaseLock, BlackChpokPhaseAction,
    BlackChpokPhaseLockError, BlackChpokPhaseLockHead};
use super::blackchpok_recovery_journal::BLACKCHPOK_RECOVERY_JOURNAL_MAX;
use crate::{BLACKCHPOK_ML_DSA_SIGNATURE_BYTES, blackchpok_consensus_quorum::BlackChpokCommitVote};

const BLACKCHPOK_PHASE_SIGNER_SCOPE: &[u8] = b"BLACKCHPOK:CHAIN:PHASE-SIGNER-SCOPE:v1\0";
const BLACKCHPOK_PHASE_SIGNER_HEAD: &[u8] = b"BLACKCHPOK:CHAIN:PHASE-SIGNER-HEAD:v1\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokPhaseSignerError {
    Archive(BlackChpokPhaseArchiveError),
    Lock(BlackChpokPhaseLockError),
    Anchor(BlackChpokAnchorStoreError),
    Root(io::ErrorKind),
    RootOverlap,
    FloorMismatch,
    RetentionUncertain,
    Capacity,
    Poisoned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokPhaseSignerReceipt {
    pub floor: BlackChpokPhaseSignerFloor,
    pub local_sync: BlackChpokCheckpointSync,
    pub anchor_sync: BlackChpokCheckpointSync,
}

/// Exclusive trusted host facade; owns the archive, signer and a distinct
/// monotonic signer anchor. No mutable lower-level capability escapes.
/// The host must protect roots, provision one signer per validator and
/// independently retain each returned floor before continuing. No remote
/// raw signing API, hardware rollback guarantee or distributed atomicity.
pub struct BlackChpokPhaseSignerAuthority<S> {
    archive: BlackChpokPhaseArchiveAuthority,
    anchor: BlackChpokRecoveryAnchorStore,
    index: u16,
    scope: [u8;48],
    floor: BlackChpokPhaseSignerFloor,
    signer: S,
    poisoned: bool,
}

fn blackchpok_signer_scope(archive: &BlackChpokPhaseArchiveAuthority, index: u16)
    -> Result<[u8;48], BlackChpokPhaseSignerError> {
    use BlackChpokPhaseSignerError as E;
    let blocks = archive.blackchpok_blocks().map_err(E::Archive)?;
    let member = blocks.blackchpok_set().blackchpok_member(index)
        .map_err(|_| E::Lock(BlackChpokPhaseLockError::Scope))?;
    let mut hash = Context::new(&SHA384);
    hash.update(BLACKCHPOK_PHASE_SIGNER_SCOPE);
    hash.update(&archive.blackchpok_scope());
    hash.update(&index.to_be_bytes());
    hash.update(&member.id);
    hash.update(&member.public);
    let mut result = [0;48];
    result.copy_from_slice(hash.finish().as_ref());
    Ok(result)
}

fn blackchpok_signer_anchor_head(scope: [u8;48], floor: BlackChpokPhaseSignerFloor)
    -> BlackChpokRecoveryJournalHead {
    // The unique genesis floor is checked separately at provisioning and claim.
    if floor.revision == 0 { return BlackChpokRecoveryJournalHead { revision: 0, digest: scope }; }
    let mut hash = Context::new(&SHA384);
    hash.update(BLACKCHPOK_PHASE_SIGNER_HEAD);
    hash.update(&scope);
    hash.update(&floor.revision.to_be_bytes());
    hash.update(&floor.archive.head.height.to_be_bytes());
    hash.update(&floor.archive.head.block);
    hash.update(&floor.archive.head.state);
    hash.update(&floor.archive.record_digest);
    hash.update(&floor.phase.revision.to_be_bytes());
    hash.update(&floor.phase.digest);
    let mut result = [0;48];
    result.copy_from_slice(hash.finish().as_ref());
    BlackChpokRecoveryJournalHead { revision: floor.revision, digest: result }
}

impl BlackChpokPhaseArchiveAuthority {
    /// Explicit offline repair of only the final signer-anchor CAS after
    /// the segment and its independent anchor are already durable.
    /// The host supplies the exact prior signer tuple and independently
    /// retained successor segment. No signer or signing capability is
    /// accepted or returned. Retain the returned tuple independently,
    /// then reopen using the ordinary exact signer claim.
    pub fn blackchpok_reconcile_segmented_advance(&self,genesis:BlackChpokReviewBlocks,index:u16,
        anchor_root:&Path,prior_phase_root:&Path,next_phase_root:&Path,
        confirmed:BlackChpokPhaseSignerFloor,expected_segment:BlackChpokAdaptiveHead,consent:bool)
        ->Result<BlackChpokPhaseSignerFloor,BlackChpokPhaseSignerError>{
        use BlackChpokPhaseSignerError as E;
        if !consent||confirmed.revision>=BLACKCHPOK_RECOVERY_JOURNAL_MAX{return Err(E::FloorMismatch);}
        let BlackChpokPhaseArchiveBackend::Segmented(archive)=&self.backend else{return Err(E::FloorMismatch);};
        if self.blackchpok_segment_head().map_err(E::Archive)?!=Some(expected_segment)
            ||confirmed.archive.head.height.checked_add(1)!=Some(expected_segment.floor.height){
            return Err(E::FloorMismatch);
        }
        let scope=blackchpok_signer_scope(self,index)?;
        let root=blackchpok_signer_root(self,anchor_root,None)?;
        let prior_root=blackchpok_signer_root(self,prior_phase_root,Some(&root))?;
        let next_root=blackchpok_signer_root(self,next_phase_root,Some(&root))?;
        if next_root.starts_with(&prior_root)||prior_root.starts_with(&next_root){return Err(E::RootOverlap);}
        // The scheduler preflights the next root before archive publication.
        // No missing marker or authority root is recreated by recovery.
        for path in [&root,&prior_root,&next_root]{
            std::fs::symlink_metadata(path.join(super::BLACKCHPOK_LEASE_NAME)).map_err(|e|E::Root(e.kind()))?;
        }
        let (replay,reservation)=archive.blackchpok_replay_prior(genesis,confirmed.archive)
            .map_err(|error|E::Archive(blackchpok_segment_authority_error(error)))?;
        let blocks=replay.blackchpok_blocks();
        if confirmed.revision==0&&(confirmed.archive.head.height!=0
            ||confirmed.phase!=BlackChpokPhaseLock::blackchpok_initial(blocks,index).map_err(E::Lock)?){
            return Err(E::FloorMismatch);
        }
        let prior=blackchpok_signer_anchor_head(scope,confirmed);
        let mut anchor=BlackChpokRecoveryAnchorStore::blackchpok_claim_scoped(&root,scope,
            BlackChpokRecoveryJournalHead{revision:0,digest:scope},prior).map_err(E::Anchor)?;
        let prior_lock=BlackChpokPhaseLock::blackchpok_claim(&prior_root,blocks,index,confirmed.phase).map_err(E::Lock)?;
        let current=self.blackchpok_blocks().map_err(E::Archive)?;
        let next=BlackChpokPhaseSignerFloor{revision:confirmed.revision+1,
            archive:self.blackchpok_identity().map_err(E::Archive)?,
            phase:BlackChpokPhaseLock::blackchpok_initial(current,index).map_err(E::Lock)?};
        // An already used successor phase root is NOT an interrupted
        // advancement. Hold both leases until the exact CAS is retained.
        let next_lock=BlackChpokPhaseLock::blackchpok_claim(&next_root,current,index,next.phase).map_err(E::Lock)?;
        let retained=blackchpok_signer_anchor_head(scope,next);
        let observed=anchor.blackchpok_head(&scope).map_err(E::Anchor)?;
        if observed!=prior&&observed!=retained{return Err(E::FloorMismatch);}
        reservation.blackchpok_check().map_err(|error|E::Archive(BlackChpokPhaseArchiveError::Resources(error)))?;
        if observed==prior{
            anchor.blackchpok_compare_and_set(&scope,prior,retained).map_err(|_|E::RetentionUncertain)?;
        }
        if anchor.blackchpok_head(&scope).map_err(E::Anchor)?!=retained{return Err(E::RetentionUncertain);}
        anchor.blackchpok_sync_level().map_err(E::Anchor)?;
        drop(next_lock);drop(prior_lock);
        Ok(next)
    }
}

fn blackchpok_signer_root(archive: &BlackChpokPhaseArchiveAuthority, root: &Path,
    signer_root: Option<&Path>) -> Result<std::path::PathBuf, BlackChpokPhaseSignerError> {
    use BlackChpokPhaseSignerError as E;
    let root = blackchpok_checked_root(root).map_err(|e| E::Root(e.kind()))?;
    let overlaps = |other: &Path| root.starts_with(other) || other.starts_with(&root);
    let (primary,anchor)=archive.blackchpok_roots();
    if overlaps(primary) || overlaps(anchor) || signer_root.is_some_and(overlaps) { return Err(E::RootOverlap); }
    Ok(root)
}

impl<S> BlackChpokPhaseSignerAuthority<S>
where S: FnMut(&[u8]) -> Result<[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES], ()>,
{
    /// Explicit provisioning only at genesis with an empty exact phase log.
    pub fn blackchpok_initialize(archive: BlackChpokPhaseArchiveAuthority, index: u16,
        anchor_root: &Path, phase_root: &Path, signer: S) -> Result<Self, BlackChpokPhaseSignerError> {
        use BlackChpokPhaseSignerError as E;
        let identity = archive.blackchpok_identity().map_err(E::Archive)?;
        if identity.head.height != 0 { return Err(E::FloorMismatch); }
        let scope = blackchpok_signer_scope(&archive, index)?;
        let root = blackchpok_signer_root(&archive, anchor_root, None)?;
        let phase_root = blackchpok_signer_root(&archive, phase_root, Some(&root))?;
        let blocks = archive.blackchpok_blocks().map_err(E::Archive)?;
        let phase = BlackChpokPhaseLock::blackchpok_initial(blocks, index).map_err(E::Lock)?;
        let lock = BlackChpokPhaseLock::blackchpok_claim(&phase_root, blocks, index, phase).map_err(E::Lock)?;
        let floor = BlackChpokPhaseSignerFloor { revision: 0, archive: identity, phase };
        let anchor = BlackChpokRecoveryAnchorStore::blackchpok_initialize_scoped(&root, scope,
            blackchpok_signer_anchor_head(scope, floor)).map_err(E::Anchor)?;
        drop(lock);
        Ok(Self { archive, anchor, index, scope, floor, signer, poisoned: false })
    }

    /// Reopen only at an exact independently retained tuple. An advanced
    /// anchor with a lost tuple or unmatched local records requires
    /// explicit offline reconciliation; never guess or re-sign.
    pub fn blackchpok_claim(archive: BlackChpokPhaseArchiveAuthority, index: u16,
        anchor_root: &Path, phase_root: &Path, floor: BlackChpokPhaseSignerFloor, signer: S)
        -> Result<Self, BlackChpokPhaseSignerError> {
        use BlackChpokPhaseSignerError as E;
        if floor.revision > BLACKCHPOK_RECOVERY_JOURNAL_MAX { return Err(E::Capacity); }
        if archive.blackchpok_identity().map_err(E::Archive)? != floor.archive { return Err(E::FloorMismatch); }
        let scope = blackchpok_signer_scope(&archive, index)?;
        let root = blackchpok_signer_root(&archive, anchor_root, None)?;
        let phase_root = blackchpok_signer_root(&archive, phase_root, Some(&root))?;
        let blocks = archive.blackchpok_blocks().map_err(E::Archive)?;
        if floor.revision == 0 && (floor.archive.head.height != 0
            || floor.phase != BlackChpokPhaseLock::blackchpok_initial(blocks, index).map_err(E::Lock)?) {
            return Err(E::FloorMismatch);
        }
        let expected = blackchpok_signer_anchor_head(scope, floor);
        let anchor = BlackChpokRecoveryAnchorStore::blackchpok_claim_scoped(&root, scope,
            BlackChpokRecoveryJournalHead { revision: 0, digest: scope }, expected).map_err(E::Anchor)?;
        if anchor.blackchpok_head(&scope).map_err(E::Anchor)? != expected { return Err(E::FloorMismatch); }
        let lock = BlackChpokPhaseLock::blackchpok_claim(&phase_root, blocks, index, floor.phase).map_err(E::Lock)?;
        drop(lock);
        Ok(Self { archive, anchor, index, scope, floor, signer, poisoned: false })
    }

    pub fn blackchpok_floor(&self) -> Result<BlackChpokPhaseSignerFloor, BlackChpokPhaseSignerError> {
        use BlackChpokPhaseSignerError as E;
        if self.poisoned { return Err(E::Poisoned); }
        if self.archive.blackchpok_identity().map_err(E::Archive)? != self.floor.archive
            || self.anchor.blackchpok_head(&self.scope).map_err(E::Anchor)?
                != blackchpok_signer_anchor_head(self.scope, self.floor) {
            return Err(E::FloorMismatch);
        }
        Ok(self.floor)
    }

    pub fn blackchpok_blocks(&self) -> Result<&BlackChpokReviewBlocks, BlackChpokPhaseSignerError> {
        self.blackchpok_floor()?;
        self.archive.blackchpok_blocks().map_err(BlackChpokPhaseSignerError::Archive)
    }

    fn blackchpok_next_revision(&self, confirmed: BlackChpokPhaseSignerFloor)
        -> Result<u64, BlackChpokPhaseSignerError> {
        use BlackChpokPhaseSignerError as E;
        if self.blackchpok_floor()? != confirmed { return Err(E::FloorMismatch); }
        if confirmed.revision >= BLACKCHPOK_RECOVERY_JOURNAL_MAX { return Err(E::Capacity); }
        Ok(confirmed.revision + 1)
    }

    // Both reservation and parent changes share exactly one monotonic
    // anchor sequence. Poison before attempting the second durable write.
    fn blackchpok_retain(anchor: &mut BlackChpokRecoveryAnchorStore, scope: [u8;48],
        floor: &mut BlackChpokPhaseSignerFloor, poisoned: &mut bool, next: BlackChpokPhaseSignerFloor)
        -> Result<BlackChpokCheckpointSync, BlackChpokPhaseSignerError> {
        use BlackChpokPhaseSignerError as E;
        *poisoned = true;
        let prior = blackchpok_signer_anchor_head(scope, *floor);
        let expected = blackchpok_signer_anchor_head(scope, next);
        anchor.blackchpok_compare_and_set(&scope, prior, expected).map_err(|_| E::RetentionUncertain)?;
        if anchor.blackchpok_head(&scope).map_err(|_| E::RetentionUncertain)? != expected {
            return Err(E::RetentionUncertain);
        }
        let sync = anchor.blackchpok_sync_level().map_err(|_| E::RetentionUncertain)?;
        *floor = next;
        *poisoned = false;
        Ok(sync)
    }

    /// Reserve first, return the retained tuple, then sign separately.
    /// No signer invocation or receipt if the independent retention fails.
    /// This conservative adapter replays the parent log each operation.
    pub fn blackchpok_reserve(&mut self, confirmed: BlackChpokPhaseSignerFloor,
        phase_root: &Path, action: BlackChpokPhaseAction<'_>)
        -> Result<BlackChpokPhaseSignerReceipt, BlackChpokPhaseSignerError> {
        use BlackChpokPhaseSignerError as E;
        let revision = self.blackchpok_next_revision(confirmed)?;
        let root = blackchpok_signer_root(&self.archive, phase_root, Some(self.anchor.blackchpok_root()))?;
        let blocks = self.archive.blackchpok_blocks().map_err(E::Archive)?;
        let mut lock = BlackChpokPhaseLock::blackchpok_claim(&root, blocks, self.index, confirmed.phase).map_err(E::Lock)?;
        let reserved = match lock.blackchpok_reserve(confirmed.phase, action) {
            Ok(receipt) => receipt,
            Err(error) => {
                if matches!(error, BlackChpokPhaseLockError::Storage(_)) { self.poisoned = true; }
                return Err(E::Lock(error));
            }
        };
        let next = BlackChpokPhaseSignerFloor { revision, archive: confirmed.archive, phase: reserved.head };
        // Keep the per-parent lease through independent retention.
        let anchor_sync = Self::blackchpok_retain(&mut self.anchor, self.scope,
            &mut self.floor, &mut self.poisoned, next)?;
        drop(lock);
        Ok(BlackChpokPhaseSignerReceipt { floor: next, local_sync: reserved.sync, anchor_sync })
    }

    /// Host-provisioned signer only; no caller-selected signing callback.
    pub fn blackchpok_sign_reserved(&mut self, confirmed: BlackChpokPhaseSignerFloor,
        phase_root: &Path) -> Result<BlackChpokCommitVote, BlackChpokPhaseSignerError> {
        use BlackChpokPhaseSignerError as E;
        if self.blackchpok_floor()? != confirmed { return Err(E::FloorMismatch); }
        let root = blackchpok_signer_root(&self.archive, phase_root, Some(self.anchor.blackchpok_root()))?;
        let blocks = self.archive.blackchpok_blocks().map_err(E::Archive)?;
        let lock = BlackChpokPhaseLock::blackchpok_claim(&root, blocks, self.index, confirmed.phase).map_err(E::Lock)?;
        lock.blackchpok_sign_reserved(confirmed.phase, &mut self.signer).map_err(E::Lock)
    }

    /// A new parent requires actual dual-quorum execution and retained
    /// archive publication, never a supplied height or a timeout alone.
    /// On uncertain local or anchor write no further votes are released.
    pub fn blackchpok_advance(&mut self, confirmed: BlackChpokPhaseSignerFloor, phase_root: &Path,
        proposal: &[u8], round: u64, prevote: &[u8], precommit: &[u8])
        -> Result<BlackChpokPhaseSignerReceipt, BlackChpokPhaseSignerError> {
        use BlackChpokPhaseSignerError as E;
        let revision = self.blackchpok_next_revision(confirmed)?;
        let root = blackchpok_signer_root(&self.archive, phase_root, Some(self.anchor.blackchpok_root()))?;
        let blocks = self.archive.blackchpok_blocks().map_err(E::Archive)?;
        let lock = BlackChpokPhaseLock::blackchpok_claim(&root, blocks, self.index, confirmed.phase).map_err(E::Lock)?;
        drop(lock);
        // Conservatively stop this instance on any advance error. The
        // trusted host can reopen an unchanged exact tuple after diagnosis.
        self.poisoned = true;
        let receipt = self.archive.blackchpok_publish(proposal, round, prevote, precommit).map_err(E::Archive)?;
        let phase = BlackChpokPhaseLock::blackchpok_initial(
            self.archive.blackchpok_blocks().map_err(E::Archive)?, self.index).map_err(E::Lock)?;
        let next = BlackChpokPhaseSignerFloor { revision, archive: receipt.block.identity, phase };
        let anchor_sync = Self::blackchpok_retain(&mut self.anchor, self.scope,
            &mut self.floor, &mut self.poisoned, next)?;
        Ok(BlackChpokPhaseSignerReceipt { floor: next, local_sync: receipt.block.sync, anchor_sync })
    }
}

/// BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-PHASE-SCHEDULER; STATE=IMPLEMENTED_UNVERIFIED
/// Trusted local timing policy for the existing durable signer authority.
/// Timing never substitutes for authenticated quorum evidence. Raw review
/// APIs remain available for offline tests; do not expose those alongside
/// this facade on a live signing host.
use std::{path::PathBuf, time::{Duration, Instant}};
use super::blackchpok_phase_lock::{BlackChpokPhaseLockState, BLACKCHPOK_PHASE_LOCK_MAX_RECORDS};

const BLACKCHPOK_PHASE_TIMEOUT_BASE_MS: u64 = 1000;
const BLACKCHPOK_PHASE_TIMEOUT_ROUND_MS: u64 = 250;
const BLACKCHPOK_PHASE_TIMEOUT_MAX_MS: u64 = 30_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokPhaseSchedulerError {
    Signer(BlackChpokPhaseSignerError),
    TooEarly,
    Clock,
    NextRoot,
    Poisoned,
}

pub struct BlackChpokPhaseScheduler<S> {
    authority: BlackChpokPhaseSignerAuthority<S>,
    phase_root: PathBuf,
    state: BlackChpokPhaseLockState,
    started: Instant,
    poisoned: bool,
}

fn blackchpok_phase_timeout(round: u64) -> Duration {
    Duration::from_millis(BLACKCHPOK_PHASE_TIMEOUT_BASE_MS
        .saturating_add(round.saturating_mul(BLACKCHPOK_PHASE_TIMEOUT_ROUND_MS))
        .min(BLACKCHPOK_PHASE_TIMEOUT_MAX_MS))
}

impl<S> BlackChpokPhaseScheduler<S>
where S: FnMut(&[u8]) -> Result<[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES], ()>,
{
    /// Recover the exact durable phase before starting a fresh local
    /// timeout. Never persist wall-clock timestamps or infer elapsed
    /// offline time. Restart may delay progress, never accelerate it.
    pub fn blackchpok_new(authority: BlackChpokPhaseSignerAuthority<S>, phase_root: &Path)
        -> Result<Self, BlackChpokPhaseSchedulerError> {
        use BlackChpokPhaseSchedulerError as E;
        let phase_root = blackchpok_signer_root(&authority.archive, phase_root,
            Some(authority.anchor.blackchpok_root())).map_err(E::Signer)?;
        let state = Self::blackchpok_read_state(&authority, &phase_root)?;
        Ok(Self { authority, phase_root, state, started: Instant::now(), poisoned: false })
    }

    fn blackchpok_read_state(authority: &BlackChpokPhaseSignerAuthority<S>, root: &Path)
        -> Result<BlackChpokPhaseLockState, BlackChpokPhaseSchedulerError> {
        use BlackChpokPhaseSchedulerError as E;
        let floor = authority.blackchpok_floor().map_err(E::Signer)?;
        let blocks = authority.blackchpok_blocks().map_err(E::Signer)?;
        let lock = BlackChpokPhaseLock::blackchpok_claim(root, blocks, authority.index, floor.phase)
            .map_err(|error| E::Signer(BlackChpokPhaseSignerError::Lock(error)))?;
        lock.blackchpok_latest().map(|(_, state)| state)
            .map_err(|error| E::Signer(BlackChpokPhaseSignerError::Lock(error)))
    }

    pub fn blackchpok_floor(&self) -> Result<BlackChpokPhaseSignerFloor, BlackChpokPhaseSchedulerError> {
        if self.poisoned { return Err(BlackChpokPhaseSchedulerError::Poisoned); }
        self.authority.blackchpok_floor().map_err(BlackChpokPhaseSchedulerError::Signer)
    }

    /// Export from the scheduler's existing authority without reopening
    /// its exclusively leased archive. The trusted host supplies its exact
    /// independently retained signer receipt and both requested floors.
    /// Segmented exports use the existing optional admission lane; this
    /// method never re-enables that lane or exposes signing authority.
    pub fn blackchpok_export_retained(&self,confirmed:BlackChpokPhaseSignerFloor,
        prior:BlackChpokPhaseArchiveFloor,target:BlackChpokPhaseArchiveFloor)
        ->Result<Vec<Vec<u8>>,BlackChpokPhaseSchedulerError>{
        use BlackChpokPhaseSchedulerError as E;
        let current=self.blackchpok_floor()?;
        if current!=confirmed{return Err(E::Signer(BlackChpokPhaseSignerError::FloorMismatch));}
        let map=|error|E::Signer(BlackChpokPhaseSignerError::Archive(error));
        let archive=&self.authority.archive;
        if archive.blackchpok_floor_at(target.height).map_err(map)?!=target{
            return Err(map(BlackChpokPhaseArchiveError::AnchorMismatch));
        }
        let bundles=archive.blackchpok_export_range(prior,target.height).map_err(map)?;
        if self.blackchpok_floor()?!=confirmed{return Err(E::Signer(BlackChpokPhaseSignerError::FloorMismatch));}
        Ok(bundles)
    }
    /// Prepare an exact retained history response without retaining a
    /// borrow of the scheduler. The host can resume consensus while the
    /// separate transport owns the revocable, still-accounted proof bytes.
    pub fn blackchpok_prepare_history<'a>(&self,gate:&'a BlackChpokResourceGate,
        confirmed:BlackChpokPhaseSignerFloor,segment:BlackChpokAdaptiveHead,
        prior:BlackChpokPhaseArchiveFloor,target:BlackChpokPhaseArchiveFloor)
        ->Result<BlackChpokPreparedHistory<'a>,BlackChpokPhaseSchedulerError>{
        use BlackChpokPhaseSchedulerError as E;
        let map=|error|E::Signer(BlackChpokPhaseSignerError::Archive(error));
        if self.blackchpok_floor()?!=confirmed||self.blackchpok_segment_head()?!=Some(segment){
            return Err(E::Signer(BlackChpokPhaseSignerError::FloorMismatch));
        }
        let BlackChpokPhaseArchiveBackend::Segmented(archive)=&self.authority.archive.backend else{
            return Err(map(BlackChpokPhaseArchiveError::AnchorMismatch));
        };
        let prepared=archive.blackchpok_prepare_history(gate,prior,target)
            .map_err(blackchpok_segment_authority_error).map_err(map)?;
        if self.blackchpok_floor()?!=confirmed||self.blackchpok_segment_head()?!=Some(segment){
            return Err(E::Signer(BlackChpokPhaseSignerError::FloorMismatch));
        }
        Ok(prepared)
    }
    pub fn blackchpok_segment_head(&self)->Result<Option<BlackChpokAdaptiveHead>,BlackChpokPhaseSchedulerError>{
        self.blackchpok_floor()?;
        self.authority.archive.blackchpok_segment_head().map_err(|error|
            BlackChpokPhaseSchedulerError::Signer(BlackChpokPhaseSignerError::Archive(error)))
    }
    pub fn blackchpok_state(&self) -> Result<BlackChpokPhaseLockState, BlackChpokPhaseSchedulerError> {
        self.blackchpok_floor()?;
        Ok(self.state)
    }

    pub fn blackchpok_blocks(&self) -> Result<&BlackChpokReviewBlocks, BlackChpokPhaseSchedulerError> {
        self.blackchpok_floor()?;
        self.authority.blackchpok_blocks().map_err(BlackChpokPhaseSchedulerError::Signer)
    }

    /// Event-driven scheduling: no idle disk writes, polling thread,
    /// persisted timer or caller-provided time in the live interface.
    pub fn blackchpok_remaining(&self) -> Result<Duration, BlackChpokPhaseSchedulerError> {
        self.blackchpok_floor()?;
        let elapsed = Instant::now().checked_duration_since(self.started)
            .ok_or(BlackChpokPhaseSchedulerError::Clock)?;
        Ok(blackchpok_phase_timeout(self.state.round).saturating_sub(elapsed))
    }

    fn blackchpok_refresh(&mut self) -> Result<(), BlackChpokPhaseSchedulerError> {
        // A transition has already been retained. If replay fails, never
        // release a receipt, sign or retry using an uncertain cached state.
        self.poisoned = true;
        self.state = Self::blackchpok_read_state(&self.authority, &self.phase_root)?;
        self.started = Instant::now();
        self.poisoned = false;
        Ok(())
    }

    pub fn blackchpok_reserve(&mut self, confirmed: BlackChpokPhaseSignerFloor,
        action: BlackChpokPhaseAction<'_>)
        -> Result<BlackChpokPhaseSignerReceipt, BlackChpokPhaseSchedulerError> {
        self.blackchpok_reserve_at(confirmed, action, Instant::now())
    }

    fn blackchpok_reserve_at(&mut self, confirmed: BlackChpokPhaseSignerFloor,
        action: BlackChpokPhaseAction<'_>, now: Instant)
        -> Result<BlackChpokPhaseSignerReceipt, BlackChpokPhaseSchedulerError> {
        use BlackChpokPhaseSchedulerError as E;
        if self.blackchpok_floor()? != confirmed {
            return Err(E::Signer(BlackChpokPhaseSignerError::FloorMismatch));
        }
        let elapsed = now.checked_duration_since(self.started).ok_or(E::Clock)?;
        let timed = matches!(&action, BlackChpokPhaseAction::PrevoteNil |
            BlackChpokPhaseAction::PrecommitNil | BlackChpokPhaseAction::AdvanceNil { .. } |
            BlackChpokPhaseAction::AdvanceMixed { .. });
        if timed && elapsed < blackchpok_phase_timeout(self.state.round) {
            return Err(E::TooEarly);
        }
        // The authority still enforces order, lock, evidence and retention.
        // No timer event alone can manufacture a quorum or move height.
        let receipt = self.authority.blackchpok_reserve(confirmed, &self.phase_root, action)
            .map_err(E::Signer)?;
        self.blackchpok_refresh()?;
        Ok(receipt)
    }

    #[cfg(test)]
    pub(crate) fn blackchpok_test_reserve_elapsed(&mut self, confirmed: BlackChpokPhaseSignerFloor,
        action: BlackChpokPhaseAction<'_>, elapsed: Duration)
        -> Result<BlackChpokPhaseSignerReceipt, BlackChpokPhaseSchedulerError> {
        let now = self.started.checked_add(elapsed).ok_or(BlackChpokPhaseSchedulerError::Clock)?;
        self.blackchpok_reserve_at(confirmed, action, now)
    }

    pub fn blackchpok_sign_reserved(&mut self, confirmed: BlackChpokPhaseSignerFloor)
        -> Result<BlackChpokCommitVote, BlackChpokPhaseSchedulerError> {
        self.blackchpok_floor()?;
        self.authority.blackchpok_sign_reserved(confirmed, &self.phase_root)
            .map_err(BlackChpokPhaseSchedulerError::Signer)
    }

    /// A verified block may arrive at any step or after the timer expires.
    /// Validate a separate empty next-parent root before mutating history.
    /// No old log is deleted. The trusted host alone supplies private roots.
    pub fn blackchpok_advance(&mut self, confirmed: BlackChpokPhaseSignerFloor,
        next_phase_root: &Path, proposal: &[u8], round: u64, prevote: &[u8], precommit: &[u8])
        -> Result<BlackChpokPhaseSignerReceipt, BlackChpokPhaseSchedulerError> {
        use BlackChpokPhaseSchedulerError as E;
        if self.blackchpok_floor()? != confirmed {
            return Err(E::Signer(BlackChpokPhaseSignerError::FloorMismatch));
        }
        let root = blackchpok_signer_root(&self.authority.archive, next_phase_root,
            Some(self.authority.anchor.blackchpok_root())).map_err(E::Signer)?;
        if root.starts_with(&self.phase_root) || self.phase_root.starts_with(&root) {
            return Err(E::NextRoot);
        }
        let lease = BlackChpokStorageLease::blackchpok_claim(&root).map_err(|_| E::NextRoot)?;
        if blackchpok_candidate_count(&lease.root, BLACKCHPOK_PHASE_LOCK_MAX_RECORDS)
            .map_err(|_| E::NextRoot)? != 0 { return Err(E::NextRoot); }
        let receipt = self.authority.blackchpok_advance(confirmed, &self.phase_root,
            proposal, round, prevote, precommit).map_err(E::Signer)?;
        // Hold the preflight lease until archive advancement is retained.
        // Reclaim through the usual exact replay path; trusted raw writers
        // must not modify roots between these operations.
        drop(lease);
        self.phase_root = root;
        self.blackchpok_refresh()?;
        Ok(receipt)
    }
}
