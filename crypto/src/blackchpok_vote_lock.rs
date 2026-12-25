//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-VOTE-LOCK; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: durable conservative review vote reservation before signer invocation.
//! INVARIANT: one exact commit statement per height, including across rounds.
//! BOUNDARY: fixed review membership, trusted isolated signer and independent
//! reservation anchor; no live signing service, round changes or BFT finality.
//! HANDOFF: docs/blackchpok_handoff.md

use std::{io, path::Path};
use blackchpok_chain_core::blackchpok_checkpoint_store::{
    blackchpok_read_candidate, blackchpok_store_candidate, BlackChpokCheckpointError,
    BlackChpokCheckpointSync,
};
use aws_lc_rs::digest::{Context, digest, SHA384};
use crate::{
    blackchpok_verify_mldsa65, BLACKCHPOK_ML_DSA_PUBLIC_BYTES, BLACKCHPOK_ML_DSA_SIGNATURE_BYTES,
    blackchpok_consensus_quorum::{BlackChpokCommitStatement, BlackChpokCommitVote, BlackChpokQuorumError},
    blackchpok_review_block::{BlackChpokReviewBlocks, BlackChpokBlockError},
};
use super::{BlackChpokStorageLease, BlackChpokRevisionError, blackchpok_candidate_count};

const BLACKCHPOK_LOCK_DOMAIN: &[u8] = b"BLACKCHPOK:CONSENSUS:REVIEW-VOTE-LOCK:v1\0";
const BLACKCHPOK_LOCK_SCOPE_DOMAIN: &[u8] = b"BLACKCHPOK:CONSENSUS:REVIEW-LOCK-SCOPE:v1\0";
pub const BLACKCHPOK_MAX_LOCK_HEIGHT: u64 = 4096;
const BLACKCHPOK_LOCK_BYTES: usize = BLACKCHPOK_LOCK_DOMAIN.len() + 48 + 8 + 8 + 48 + 48 + 48 + 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokVoteIdentity {
    pub height: u64,
    pub digest: [u8;48],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokVoteReservation {
    pub identity: BlackChpokVoteIdentity,
    pub statement: BlackChpokCommitStatement,
    /// None means an existing exact reservation was reused, no new write.
    pub sync: Option<BlackChpokCheckpointSync>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokVoteLockError {
    Io(io::ErrorKind),
    Storage(BlackChpokCheckpointError),
    Directory(BlackChpokRevisionError),
    Block(BlackChpokBlockError),
    Quorum(BlackChpokQuorumError),
    Scope,
    Layout,
    FloorMismatch,
    Conflict,
    Unconfirmed,
    Capacity,
    Poisoned,
    SignerRejected,
}

#[derive(Clone, Copy)]
struct BlackChpokLockedStatement {
    statement: BlackChpokCommitStatement,
    identity: BlackChpokVoteIdentity,
}

/// Dedicated private local directory under native cooperating lease. The
/// host must protect the unique signing identity from all other signers,
/// copied keys, cloned roots and rollback. The external anchor is trusted
/// input, not established by this module or by an unkeyed checksum.
pub struct BlackChpokVoteLock {
    lease: BlackChpokStorageLease,
    scope: [u8;48],
    index: u16,
    public: [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
    genesis: [u8;48],
    latest: Option<BlackChpokLockedStatement>,
    poisoned: bool,
}

fn blackchpok_lock_scope(blocks: &BlackChpokReviewBlocks, index: u16)
    -> Result<[u8;48], BlackChpokVoteLockError> {
    let set = blocks.blackchpok_set();
    let member = set.blackchpok_member(index).map_err(BlackChpokVoteLockError::Quorum)?;
    let genesis = blocks.blackchpok_genesis();
    let mut context = Context::new(&SHA384);
    context.update(BLACKCHPOK_LOCK_SCOPE_DOMAIN);
    context.update(&set.blackchpok_network());
    context.update(&set.blackchpok_commitment());
    context.update(&genesis.block);
    context.update(&genesis.state);
    context.update(&index.to_be_bytes());
    context.update(&member.id);
    context.update(&member.public);
    let mut result = [0;48];
    result.copy_from_slice(context.finish().as_ref());
    Ok(result)
}

fn blackchpok_lock_record(scope: &[u8;48], genesis: [u8;48],
    prior: Option<BlackChpokLockedStatement>, statement: BlackChpokCommitStatement)
    -> Result<(Vec<u8>, BlackChpokLockedStatement), BlackChpokVoteLockError> {
    use BlackChpokVoteLockError as E;
    let height = prior.map_or(1, |old| old.identity.height + 1);
    let parent = prior.map_or(genesis, |old| old.statement.block);
    if height > BLACKCHPOK_MAX_LOCK_HEIGHT { return Err(E::Capacity); }
    if statement.height != height || statement.parent != parent
        || statement.block == [0;48] || statement.block == parent {
        return Err(E::Conflict);
    }
    let mut bytes = Vec::with_capacity(BLACKCHPOK_LOCK_BYTES);
    bytes.extend_from_slice(BLACKCHPOK_LOCK_DOMAIN);
    bytes.extend_from_slice(scope);
    bytes.extend_from_slice(&statement.height.to_be_bytes());
    bytes.extend_from_slice(&statement.round.to_be_bytes());
    bytes.extend_from_slice(&statement.parent);
    bytes.extend_from_slice(&statement.block);
    bytes.extend_from_slice(&prior.map_or([0;48], |old| old.identity.digest));
    let mut checksum = [0;48];
    checksum.copy_from_slice(digest(&SHA384, &bytes).as_ref());
    bytes.extend_from_slice(&checksum);
    Ok((bytes, BlackChpokLockedStatement { statement,
        identity: BlackChpokVoteIdentity { height, digest: checksum } }))
}

fn blackchpok_decode_lock(scope: &[u8;48], genesis: [u8;48],
    prior: Option<BlackChpokLockedStatement>, bytes: &[u8])
    -> Result<BlackChpokLockedStatement, BlackChpokVoteLockError> {
    use BlackChpokVoteLockError as E;
    if bytes.len() != BLACKCHPOK_LOCK_BYTES { return Err(E::Layout); }
    let offset = BLACKCHPOK_LOCK_DOMAIN.len() + 48;
    let raw = &bytes[offset..];
    let statement = BlackChpokCommitStatement {
        height: u64::from_be_bytes(raw[..8].try_into().map_err(|_| E::Layout)?),
        round: u64::from_be_bytes(raw[8..16].try_into().map_err(|_| E::Layout)?),
        parent: raw[16..64].try_into().map_err(|_| E::Layout)?,
        block: raw[64..112].try_into().map_err(|_| E::Layout)?,
    };
    let (canonical, record) = blackchpok_lock_record(scope, genesis, prior, statement)?;
    if canonical.as_slice() != bytes { return Err(E::Layout); }
    Ok(record)
}

impl BlackChpokVoteLock {
    /// Empty initialization requires explicit None; nonempty restart requires
    /// an independent trusted minimum reservation identity. Check every
    /// contiguous record and exact floor, never adopt a malformed suffix.
    pub fn blackchpok_claim(root: &Path, blocks: &BlackChpokReviewBlocks, index: u16,
        floor: Option<BlackChpokVoteIdentity>) -> Result<Self, BlackChpokVoteLockError> {
        Self::blackchpok_claim_observing(root, blocks, index, floor, |_, _| {})
    }

    // Internal observer for coordinated archive recovery. Each statement
    // has passed the canonical scope and predecessor checks.
    pub(super) fn blackchpok_claim_observing(root: &Path, blocks: &BlackChpokReviewBlocks,
        index: u16, floor: Option<BlackChpokVoteIdentity>,
        mut observe: impl FnMut(BlackChpokCommitStatement, BlackChpokVoteIdentity)) -> Result<Self, BlackChpokVoteLockError> {
        use BlackChpokVoteLockError as E;
        let scope = blackchpok_lock_scope(blocks, index)?;
        let public = blocks.blackchpok_set().blackchpok_member(index).map_err(E::Quorum)?.public;
        let genesis = blocks.blackchpok_genesis().block;
        let lease = BlackChpokStorageLease::blackchpok_claim(root).map_err(|e| E::Io(e.kind()))?;
        let count = blackchpok_candidate_count(&lease.root, BLACKCHPOK_MAX_LOCK_HEIGHT).map_err(E::Directory)?;
        match floor {
            None if count != 0 => return Err(E::FloorMismatch),
            Some(id) if id.height == 0 || id.height > count => return Err(E::FloorMismatch),
            _ => {}
        }
        let mut latest = None;
        for height in 1..=count {
            let bytes = blackchpok_read_candidate(&lease.root, height).map_err(E::Storage)?;
            let record = blackchpok_decode_lock(&scope, genesis, latest, &bytes)?;
            if record.identity.height != height { return Err(E::Layout); }
            if floor.is_some_and(|id| id.height == height && id != record.identity) {
                return Err(E::FloorMismatch);
            }
            observe(record.statement, record.identity);
            latest = Some(record);
        }
        Ok(Self { lease, scope, index, public, genesis, latest, poisoned: false })
    }

    pub fn blackchpok_latest(&self) -> Result<Option<BlackChpokVoteIdentity>, BlackChpokVoteLockError> {
        if self.poisoned { Err(BlackChpokVoteLockError::Poisoned) }
        else { Ok(self.latest.map(|record| record.identity)) }
    }

    pub(super) fn blackchpok_latest_statement(&self)
        -> Result<Option<BlackChpokCommitStatement>, BlackChpokVoteLockError> {
        self.blackchpok_latest()?;
        Ok(self.latest.map(|record| record.statement))
    }

    /// A scheduling change cannot override a durable reservation. In
    /// particular, a timeout certificate is not permission to unlock.
    pub(crate) fn blackchpok_check_round(&self, blocks: &BlackChpokReviewBlocks,
        round: u64) -> Result<(), BlackChpokVoteLockError> {
        use BlackChpokVoteLockError as E;
        self.blackchpok_latest()?;
        if blackchpok_lock_scope(blocks, self.index)? != self.scope { return Err(E::Scope); }
        let height = blocks.blackchpok_head().height.checked_add(1).ok_or(E::Capacity)?;
        if let Some(old) = self.latest {
            if old.statement.height > height
                || (old.statement.height == height && old.statement.round != round) {
                return Err(E::Conflict);
            }
            if old.statement.height < height && (old.statement.height.checked_add(1) != Some(height)
                || old.statement.block != blocks.blackchpok_head().block) {
                return Err(E::Conflict);
            }
        } else if height != 1 {
            return Err(E::Conflict);
        }
        Ok(())
    }

    /// Validate the complete proposal before recording any decision. New
    /// heights require the independently confirmed prior reservation and
    /// a review executor already advanced through the matching parent.
    /// Same exact statement may be reused; no other round/block at that
    /// height and no skipped heights. Intentional fail-closed liveness limit.
    pub fn blackchpok_reserve(&mut self, blocks: &BlackChpokReviewBlocks,
        proposal: &[u8], round: u64, confirmed_prior: Option<BlackChpokVoteIdentity>)
        -> Result<BlackChpokVoteReservation, BlackChpokVoteLockError> {
        use BlackChpokVoteLockError as E;
        let latest = self.blackchpok_latest()?;
        if blackchpok_lock_scope(blocks, self.index)? != self.scope { return Err(E::Scope); }
        let statement = blocks.blackchpok_validate(proposal, round).map_err(E::Block)?;
        if let Some(old) = self.latest {
            if statement.height <= old.statement.height {
                if statement != old.statement { return Err(E::Conflict); }
                return Ok(BlackChpokVoteReservation { identity: old.identity, statement, sync: None });
            }
        }
        if confirmed_prior != latest { return Err(E::Unconfirmed); }
        let (bytes, record) = blackchpok_lock_record(&self.scope, self.genesis, self.latest, statement)?;
        let sync = match blackchpok_store_candidate(&self.lease.root, statement.height, &bytes) {
            Ok(sync) => sync,
            Err(error) => { self.poisoned = true; return Err(E::Storage(error)); }
        };
        self.latest = Some(record);
        Ok(BlackChpokVoteReservation { identity: record.identity, statement, sync: Some(sync) })
    }

    /// Invoke a trusted external signer only after the exact latest
    /// reservation has been independently and durably confirmed by its
    /// authority. This input is NOT a self-authenticating proof: a caller
    /// must never simply echo a local reservation as production approval.
    /// Recheck complete proposal and scope. Verify returned signature under
    /// the pinned member key before releasing a review vote. No key access,
    /// signing service or retry of a different statement.
    pub fn blackchpok_sign_reserved(&self, blocks: &BlackChpokReviewBlocks,
        proposal: &[u8], round: u64, confirmed: BlackChpokVoteIdentity,
        signer: impl FnOnce(&[u8]) -> Result<[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES], BlackChpokVoteLockError>)
        -> Result<BlackChpokCommitVote, BlackChpokVoteLockError> {
        use BlackChpokVoteLockError as E;
        if self.blackchpok_latest()? != Some(confirmed) { return Err(E::Unconfirmed); }
        let locked = self.latest.ok_or(E::Unconfirmed)?;
        if blackchpok_lock_scope(blocks, self.index)? != self.scope { return Err(E::Scope); }
        let statement = blocks.blackchpok_validate(proposal, round).map_err(E::Block)?;
        if statement != locked.statement { return Err(E::Conflict); }
        let message = blocks.blackchpok_set().blackchpok_vote_message(statement).map_err(E::Quorum)?;
        let signature = signer(&message)?;
        blackchpok_verify_mldsa65(&self.public, &message, &signature).map_err(|_| E::SignerRejected)?;
        Ok(BlackChpokCommitVote { index: self.index, signature })
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use std::{fs, path::PathBuf, sync::atomic::{AtomicUsize, Ordering}};
    use crate::{blackchpok_tests::{blackchpok_key, blackchpok_public, blackchpok_sign},
        blackchpok_consensus_quorum::{BlackChpokValidatorSet, BlackChpokValidator}};
    use aws_lc_rs::signature::PqdsaKeyPair;
    use blackchpok_chain_core::BlackChpokLedgerLimits;
    use BlackChpokVoteLockError as E;
    static BLACKCHPOK_SEQ: AtomicUsize = AtomicUsize::new(0);
    struct BlackChpokTestRoot(PathBuf);
    impl BlackChpokTestRoot {
        fn blackchpok_new() -> Self {
            let base = std::env::temp_dir().canonicalize().unwrap();
            for _ in 0..128 {
                let n = BLACKCHPOK_SEQ.fetch_add(1, Ordering::Relaxed);
                let path = base.join(format!("blackchpok_vote_lock_{}_{n}", std::process::id()));
                let mut builder = fs::DirBuilder::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    builder.mode(0o700);
                }
                match builder.create(&path) {
                    Ok(()) => return Self(path),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(e) => panic!("synthetic vote root: {e}"),
                }
            }
            panic!("synthetic vote root exhausted");
        }
        fn blackchpok_path(&self, height: u64) -> PathBuf {
            self.0.join(format!("blackchpok_review_{height:016x}.bin"))
        }
    }
    impl Drop for BlackChpokTestRoot {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }
    fn blackchpok_chain(actor: &PqdsaKeyPair, validator: &PqdsaKeyPair) -> BlackChpokReviewBlocks {
        let set = BlackChpokValidatorSet::blackchpok_new([9;32], 1,
            &[BlackChpokValidator { id: [1;32], public: blackchpok_public(validator) }]).unwrap();
        BlackChpokReviewBlocks::blackchpok_new([9;32], 8,
            BlackChpokLedgerLimits { assets: 4, balances: 8, actors: 4 },
            &[([1;32], blackchpok_public(actor))], set, [7;48]).unwrap()
    }

    #[test]
    fn blackchpok_reserve_before_sign_and_restart_refuses_other_round() {
        let root = BlackChpokTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let validator = blackchpok_key();
        let mut blocks = blackchpok_chain(&actor, &validator);
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        let mut lock = BlackChpokVoteLock::blackchpok_claim(&root.0, &blocks, 0, None).unwrap();
        assert!(BlackChpokVoteLock::blackchpok_claim(&root.0, &blocks, 0, None).is_err());
        let reserved = lock.blackchpok_reserve(&blocks, &proposal, 0, None).unwrap();
        assert!(reserved.sync.is_some());
        let bytes = fs::read(root.blackchpok_path(1)).unwrap();
        let mut wrong = reserved.identity;
        wrong.digest[0] ^= 1;
        assert!(matches!(lock.blackchpok_sign_reserved(&blocks, &proposal, 0, wrong,
            |_| panic!("unconfirmed reservation reached signer")), Err(E::Unconfirmed)));
        // Synthetic external approval fixture, not production freshness.
        let vote = lock.blackchpok_sign_reserved(&blocks, &proposal, 0, reserved.identity,
            |message| Ok(blackchpok_sign(&validator, message))).unwrap();
        assert_eq!(lock.blackchpok_reserve(&blocks, &proposal, 1, Some(reserved.identity)), Err(E::Conflict));
        drop(lock);
        assert!(matches!(BlackChpokVoteLock::blackchpok_claim(&root.0, &blocks, 0, None), Err(E::FloorMismatch)));
        let mut lock = BlackChpokVoteLock::blackchpok_claim(&root.0, &blocks, 0, Some(reserved.identity)).unwrap();
        let reused = lock.blackchpok_reserve(&blocks, &proposal, 0, Some(reserved.identity)).unwrap();
        assert_eq!(reused.identity, reserved.identity);
        assert_eq!(reused.sync, None);
        assert_eq!(fs::read(root.blackchpok_path(1)).unwrap(), bytes);
        let cert = blocks.blackchpok_set().blackchpok_encode_certificate(reserved.statement, &[vote]).unwrap();
        blocks.blackchpok_accept_review(&proposal, 0, &cert).unwrap();
        let next = blocks.blackchpok_propose(&[]).unwrap();
        assert_eq!(lock.blackchpok_reserve(&blocks, &next, 0, None), Err(E::Unconfirmed));
        let second = lock.blackchpok_reserve(&blocks, &next, 0, Some(reserved.identity)).unwrap();
        assert_eq!(second.identity.height, 2);
        assert_eq!(fs::read(root.blackchpok_path(1)).unwrap(), bytes);
    }

    #[test]
    fn blackchpok_valid_alternative_block_and_wrong_signer_refused() {
        use blackchpok_chain_core::{BlackChpokExecutionRequest, BlackChpokOperation, BlackChpokSupplyPolicy,
            blackchpok_chain_admission::{blackchpok_review_message, blackchpok_review_envelope}};
        let root = BlackChpokTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let validator = blackchpok_key();
        let blocks = blackchpok_chain(&actor, &validator);
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        let request = BlackChpokExecutionRequest { network: [9;32], actor: [1;32], nonce: 0,
            operation: BlackChpokOperation::CreateAsset { symbol: "TEST".into(), decimals: 2,
                initial: 100, policy: BlackChpokSupplyPolicy::Fixed } };
        let msg = blackchpok_review_message(&request).unwrap();
        let envelope = blackchpok_review_envelope(&request, &blackchpok_sign(&actor, &msg)).unwrap();
        let alternative = blocks.blackchpok_propose(&[&envelope]).unwrap();
        let mut lock = BlackChpokVoteLock::blackchpok_claim(&root.0, &blocks, 0, None).unwrap();
        let mut invalid = proposal.clone();
        invalid.push(0);
        assert!(matches!(lock.blackchpok_reserve(&blocks, &invalid, 0, None), Err(E::Block(_))));
        assert!(!root.blackchpok_path(1).exists());
        let id = lock.blackchpok_reserve(&blocks, &proposal, 0, None).unwrap().identity;
        assert_eq!(lock.blackchpok_reserve(&blocks, &alternative, 0, Some(id)), Err(E::Conflict));
        assert!(matches!(lock.blackchpok_sign_reserved(&blocks, &alternative, 0, id,
            |_| panic!("conflicting proposal reached signer")), Err(E::Conflict)));
        assert!(matches!(lock.blackchpok_sign_reserved(&blocks, &proposal, 0, id,
            |msg| Ok(blackchpok_sign(&actor, msg))), Err(E::SignerRejected)));
        drop(lock);
        let mut lock = BlackChpokVoteLock::blackchpok_claim(&root.0, &blocks, 0, Some(id)).unwrap();
        assert_eq!(lock.blackchpok_reserve(&blocks, &alternative, 0, Some(id)), Err(E::Conflict));
    }

    #[test]
    fn blackchpok_lock_corruption_and_scope_mismatch_fail_closed() {
        let root = BlackChpokTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let validator = blackchpok_key();
        let blocks = blackchpok_chain(&actor, &validator);
        let mut lock = BlackChpokVoteLock::blackchpok_claim(&root.0, &blocks, 0, None).unwrap();
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        let id = lock.blackchpok_reserve(&blocks, &proposal, 0, None).unwrap().identity;
        drop(lock);
        let different = blackchpok_chain(&blackchpok_key(), &validator);
        assert!(BlackChpokVoteLock::blackchpok_claim(&root.0, &different, 0, Some(id)).is_err());
        let mut wrong = id;
        wrong.digest[0] ^= 1;
        assert!(matches!(BlackChpokVoteLock::blackchpok_claim(&root.0, &blocks, 0, Some(wrong)), Err(E::FloorMismatch)));
        let path = root.blackchpok_path(1);
        let original = fs::read(&path).unwrap();
        let torn = &original[..original.len()-1];
        fs::write(&path, torn).unwrap();
        assert!(BlackChpokVoteLock::blackchpok_claim(&root.0, &blocks, 0, Some(id)).is_err());
        assert_eq!(fs::read(&path).unwrap(), torn);
    }

    #[test]
    fn blackchpok_existing_unexpected_record_poisons_reservation() {
        let root = BlackChpokTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let validator = blackchpok_key();
        let blocks = blackchpok_chain(&actor, &validator);
        let mut lock = BlackChpokVoteLock::blackchpok_claim(&root.0, &blocks, 0, None).unwrap();
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        // Synthetic external corruption fixture under a cooperating lease.
        blackchpok_store_candidate(&root.0, 1, b"preserve").unwrap();
        assert_eq!(lock.blackchpok_reserve(&blocks, &proposal, 0, None),
            Err(E::Storage(BlackChpokCheckpointError::AlreadyExists)));
        assert_eq!(lock.blackchpok_latest(), Err(E::Poisoned));
        assert_eq!(lock.blackchpok_reserve(&blocks, &proposal, 0, None), Err(E::Poisoned));
        assert_eq!(fs::read(root.blackchpok_path(1)).unwrap(), b"preserve");
    }
}
