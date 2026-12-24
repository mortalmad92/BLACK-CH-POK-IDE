//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-CONSENSUS-ROUNDS; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded authenticated review round scheduling and proposer checks.
//! INVARIANT: timeout quorum never unlocks a durable commit reservation.
//! BOUNDARY: volatile scheduling, fixed membership, conservative local lock;
//! no production round-lock algorithm, timeout signing service or finality.
//! HANDOFF: docs/blackchpok_handoff.md

use crate::{
    blackchpok_verify_mldsa65, BLACKCHPOK_ML_DSA_SIGNATURE_BYTES,
    blackchpok_consensus_quorum::{BlackChpokCommitStatement, BlackChpokCommitVote,
        BlackChpokQuorumError},
    blackchpok_review_block::{BlackChpokReviewBlocks, BlackChpokBlockHead, BlackChpokBlockError},
    blackchpok_storage_lease::blackchpok_vote_lock::{
        BlackChpokVoteLock, BlackChpokVoteIdentity, BlackChpokVoteLockError, BlackChpokVoteReservation},
};

pub const BLACKCHPOK_MAX_REVIEW_ROUND: u64 = 1024;
const BLACKCHPOK_TIMEOUT_DOMAIN: &[u8] = b"BLACKCHPOK:CONSENSUS:REVIEW-TIMEOUT:v1\0";
const BLACKCHPOK_PROPOSER_DOMAIN: &[u8] = b"BLACKCHPOK:CONSENSUS:REVIEW-PROPOSER:v1\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokRoundError {
    Scope,
    Capacity,
    WrongProposer,
    SignatureRejected,
    Block(BlackChpokBlockError),
    Quorum(BlackChpokQuorumError),
    Lock(BlackChpokVoteLockError),
}

/// An in-memory review scheduling context for exactly one parent and set.
/// Recreate at the next independently accepted parent. On restart, replay
/// independently retained timeout certificates in order; the context alone
/// is not a durable round counter or signing authority.
#[derive(Clone)]
pub struct BlackChpokConsensusRounds {
    parent: BlackChpokBlockHead,
    genesis: BlackChpokBlockHead,
    membership: [u8;48],
    round: u64,
}

impl BlackChpokConsensusRounds {
    pub fn blackchpok_new(blocks: &BlackChpokReviewBlocks) -> Result<Self, BlackChpokRoundError> {
        let parent = blocks.blackchpok_head();
        parent.height.checked_add(1).ok_or(BlackChpokRoundError::Capacity)?;
        Ok(Self { parent, genesis: blocks.blackchpok_genesis(),
            membership: blocks.blackchpok_set().blackchpok_commitment(), round: 0 })
    }

    /// Reconstruct the exact round from an independently retained ordered
    /// certificate history. The intermediate context cannot escape; check
    /// the durable vote lock at the final round before returning it.
    /// This does not prove freshness of the external timeout history.
    pub fn blackchpok_restore(blocks: &BlackChpokReviewBlocks, lock: &BlackChpokVoteLock,
        certificates: &[&[u8]]) -> Result<Self, BlackChpokRoundError> {
        use BlackChpokRoundError as E;
        if certificates.len() > BLACKCHPOK_MAX_REVIEW_ROUND as usize { return Err(E::Capacity); }
        let mut rounds = Self::blackchpok_new(blocks)?;
        for certificate in certificates {
            rounds.blackchpok_replay_timeout(blocks, certificate)?;
        }
        lock.blackchpok_check_round(blocks, rounds.round).map_err(E::Lock)?;
        Ok(rounds)
    }

    pub fn blackchpok_round(&self) -> u64 { self.round }

    fn blackchpok_scope(&self, blocks: &BlackChpokReviewBlocks) -> Result<(), BlackChpokRoundError> {
        if self.parent != blocks.blackchpok_head() || self.genesis != blocks.blackchpok_genesis()
            || self.membership != blocks.blackchpok_set().blackchpok_commitment() {
            return Err(BlackChpokRoundError::Scope);
        }
        Ok(())
    }

    /// Canonical ID-sorted round robin. Integer modular arithmetic avoids
    /// overflow at large heights. Not a production leader-election policy.
    pub fn blackchpok_proposer(&self, blocks: &BlackChpokReviewBlocks)
        -> Result<u16, BlackChpokRoundError> {
        self.blackchpok_scope(blocks)?;
        let n = blocks.blackchpok_set().blackchpok_member_count() as u64;
        Ok(((self.parent.height % n + self.round % n) % n) as u16)
    }

    /// Exact current timeout message. No clock reading, timeout signing
    /// policy, automatic timeout emission or permission to change a lock.
    pub fn blackchpok_timeout_message(&self, blocks: &BlackChpokReviewBlocks)
        -> Result<Vec<u8>, BlackChpokRoundError> {
        self.blackchpok_scope(blocks)?;
        if self.round >= BLACKCHPOK_MAX_REVIEW_ROUND { return Err(BlackChpokRoundError::Capacity); }
        let mut bytes = BLACKCHPOK_TIMEOUT_DOMAIN.to_vec();
        bytes.extend_from_slice(&blocks.blackchpok_set().blackchpok_network());
        bytes.extend_from_slice(&self.membership);
        bytes.extend_from_slice(&self.genesis.block);
        bytes.extend_from_slice(&self.genesis.state);
        bytes.extend_from_slice(&(self.parent.height + 1).to_be_bytes());
        bytes.extend_from_slice(&self.parent.block);
        bytes.extend_from_slice(&self.parent.state);
        bytes.extend_from_slice(&self.round.to_be_bytes());
        Ok(bytes)
    }

    /// Encode supplied timeout signatures with the shared bounded quorum
    /// codec. Encoding does not verify or authorize the signatures.
    pub fn blackchpok_encode_timeout(&self, blocks: &BlackChpokReviewBlocks, votes: &[BlackChpokCommitVote])
        -> Result<Vec<u8>, BlackChpokRoundError> {
        let message = self.blackchpok_timeout_message(blocks)?;
        blocks.blackchpok_set().blackchpok_encode_scoped(message, votes).map_err(BlackChpokRoundError::Quorum)
    }

    /// Move only one round after exact current scoped timeout quorum.
    /// A previously reserved commit statement cannot be unlocked by
    /// timeouts. Verify the local lease's reservation before changing RAM.
    pub fn blackchpok_advance(&mut self, blocks: &BlackChpokReviewBlocks,
        lock: &BlackChpokVoteLock, certificate: &[u8]) -> Result<u64, BlackChpokRoundError> {
        use BlackChpokRoundError as E;
        self.blackchpok_timeout_message(blocks)?;
        let next = self.round + 1;
        lock.blackchpok_check_round(blocks, next).map_err(E::Lock)?;
        self.blackchpok_replay_timeout(blocks, certificate)
    }

    // Private-to-crate replay step. Callers reconstruct a private candidate
    // and check the durable reservation before exposing the final round.
    pub(crate) fn blackchpok_replay_timeout(&mut self, blocks: &BlackChpokReviewBlocks,
        certificate: &[u8]) -> Result<u64, BlackChpokRoundError> {
        let message = self.blackchpok_timeout_message(blocks)?;
        blocks.blackchpok_set().blackchpok_verify_scoped(&message, certificate)
            .map_err(BlackChpokRoundError::Quorum)?;
        self.round += 1;
        Ok(self.round)
    }

    /// Bind proposer authentication to the actual validated block and
    /// exact scheduled round. This domain is distinct from commit/timeout.
    pub fn blackchpok_proposal_message(&self, blocks: &BlackChpokReviewBlocks, proposal: &[u8])
        -> Result<(BlackChpokCommitStatement, Vec<u8>), BlackChpokRoundError> {
        self.blackchpok_scope(blocks)?;
        let statement = blocks.blackchpok_validate(proposal, self.round).map_err(BlackChpokRoundError::Block)?;
        let mut bytes = BLACKCHPOK_PROPOSER_DOMAIN.to_vec();
        bytes.extend_from_slice(&self.blackchpok_proposer(blocks)?.to_be_bytes());
        bytes.extend_from_slice(&blocks.blackchpok_set().blackchpok_vote_message(statement)
            .map_err(BlackChpokRoundError::Quorum)?);
        Ok((statement, bytes))
    }

    /// Verify proposer signature using only the independently pinned set.
    /// This is not a quorum or a commit vote.
    pub fn blackchpok_validate_proposer(&self, blocks: &BlackChpokReviewBlocks,
        proposal: &[u8], index: u16, signature: &[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])
        -> Result<BlackChpokCommitStatement, BlackChpokRoundError> {
        use BlackChpokRoundError as E;
        if index != self.blackchpok_proposer(blocks)? { return Err(E::WrongProposer); }
        let (statement, message) = self.blackchpok_proposal_message(blocks, proposal)?;
        let member = blocks.blackchpok_set().blackchpok_member(index).map_err(E::Quorum)?;
        blackchpok_verify_mldsa65(&member.public, &message, signature).map_err(|_| E::SignatureRejected)?;
        Ok(statement)
    }

    /// Scheduled, authenticated proposal path to the existing durable
    /// vote reservation. No duplicate state machine or release of a vote.
    /// External exact reservation confirmation is still required to sign.
    pub fn blackchpok_reserve(&self, blocks: &BlackChpokReviewBlocks, lock: &mut BlackChpokVoteLock,
        proposal: &[u8], index: u16, signature: &[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],
        confirmed_prior: Option<BlackChpokVoteIdentity>) -> Result<BlackChpokVoteReservation, BlackChpokRoundError> {
        use BlackChpokRoundError as E;
        lock.blackchpok_check_round(blocks, self.round).map_err(E::Lock)?;
        self.blackchpok_validate_proposer(blocks, proposal, index, signature)?;
        lock.blackchpok_reserve(blocks, proposal, self.round, confirmed_prior).map_err(E::Lock)
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use std::{fs, path::PathBuf, sync::atomic::{AtomicUsize, Ordering}};
    use aws_lc_rs::signature::PqdsaKeyPair;
    use crate::{blackchpok_tests::{blackchpok_key, blackchpok_public, blackchpok_sign},
        blackchpok_consensus_quorum::{BlackChpokValidatorSet, BlackChpokValidator}};
    use blackchpok_chain_core::BlackChpokLedgerLimits;
    use BlackChpokRoundError as E;

    static BLACKCHPOK_SEQ: AtomicUsize = AtomicUsize::new(0);
    struct BlackChpokTestRoot(PathBuf);
    impl BlackChpokTestRoot {
        fn blackchpok_new() -> Self {
            let base = std::env::temp_dir().canonicalize().unwrap();
            for _ in 0..128 {
                let n = BLACKCHPOK_SEQ.fetch_add(1, Ordering::Relaxed);
                let p = base.join(format!("blackchpok_round_test_{}_{n}", std::process::id()));
                let mut builder = fs::DirBuilder::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    builder.mode(0o700);
                }
                match builder.create(&p) {
                    Ok(()) => return Self(p),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("synthetic round directory: {error}"),
                }
            }
            panic!("synthetic round directory exhausted")
        }
    }
    impl Drop for BlackChpokTestRoot {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }
    fn blackchpok_chain(actor: &PqdsaKeyPair, keys: &[PqdsaKeyPair], genesis: [u8;48])
        -> BlackChpokReviewBlocks {
        let mut members: Vec<_> = keys.iter().enumerate().map(|(i,key)| BlackChpokValidator {
            id: [(i+1) as u8;32], public: blackchpok_public(key) }).collect();
        members.reverse();
        let set = BlackChpokValidatorSet::blackchpok_new([9;32], 1, &members).unwrap();
        BlackChpokReviewBlocks::blackchpok_new([9;32], 8,
            BlackChpokLedgerLimits { assets: 4, balances: 8, actors: 4 },
            &[([1;32], blackchpok_public(actor))], set, genesis).unwrap()
    }
    fn blackchpok_votes(keys: &[PqdsaKeyPair], message: &[u8]) -> Vec<BlackChpokCommitVote> {
        keys.iter().enumerate().map(|(i,key)| BlackChpokCommitVote {
            index: i as u16, signature: blackchpok_sign(key, message) }).collect()
    }

    #[test]
    fn blackchpok_timeout_quorum_round_robin_and_replay() {
        let root = BlackChpokTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let blocks = blackchpok_chain(&actor, &keys, [7;48]);
        let lock = BlackChpokVoteLock::blackchpok_claim(&root.0, &blocks, 0, None).unwrap();
        let mut rounds = BlackChpokConsensusRounds::blackchpok_new(&blocks).unwrap();
        for round in 0..8 {
            assert_eq!(rounds.blackchpok_proposer(&blocks).unwrap(), (round % 4) as u16);
            let msg = rounds.blackchpok_timeout_message(&blocks).unwrap();
            let votes = blackchpok_votes(&keys, &msg);
            assert_eq!(rounds.blackchpok_encode_timeout(&blocks, &votes[..2]),
                Err(E::Quorum(BlackChpokQuorumError::InsufficientVotes)));
            let cert = rounds.blackchpok_encode_timeout(&blocks, &votes[..3]).unwrap();
            assert_eq!(rounds.blackchpok_advance(&blocks, &lock, &cert), Ok(round+1));
            assert!(matches!(rounds.blackchpok_advance(&blocks, &lock, &cert), Err(E::Quorum(_))));
        }
        assert_eq!(rounds.blackchpok_round(), 8);
        assert_eq!(lock.blackchpok_latest(), Ok(None));
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 1);
    }

    #[test]
    fn blackchpok_timeout_rejects_wrong_scope_domain_and_framing() {
        let root = BlackChpokTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let blocks = blackchpok_chain(&actor, &keys, [7;48]);
        let lock = BlackChpokVoteLock::blackchpok_claim(&root.0, &blocks, 0, None).unwrap();
        let mut rounds = BlackChpokConsensusRounds::blackchpok_new(&blocks).unwrap();
        let other = blackchpok_chain(&actor, &keys, [8;48]);
        assert_eq!(rounds.blackchpok_timeout_message(&other), Err(E::Scope));
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        let statement = blocks.blackchpok_validate(&proposal, 0).unwrap();
        let set = blocks.blackchpok_set();
        let commit = set.blackchpok_encode_certificate(statement,
            &blackchpok_votes(&keys, &set.blackchpok_vote_message(statement).unwrap())).unwrap();
        assert!(matches!(rounds.blackchpok_advance(&blocks, &lock, &commit), Err(E::Quorum(_))));
        let msg = rounds.blackchpok_timeout_message(&blocks).unwrap();
        let cert = rounds.blackchpok_encode_timeout(&blocks, &blackchpok_votes(&keys, &msg)).unwrap();
        for cut in 0..cert.len() {
            assert!(rounds.blackchpok_advance(&blocks, &lock, &cert[..cut]).is_err());
        }
        let mut extra = cert.clone();
        extra.push(0);
        assert!(rounds.blackchpok_advance(&blocks, &lock, &extra).is_err());
        let mut bad = cert.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(matches!(rounds.blackchpok_advance(&blocks, &lock, &bad),
            Err(E::Quorum(BlackChpokQuorumError::SignatureRejected { .. }))));
        assert_eq!(rounds.blackchpok_round(), 0);
        assert_eq!(rounds.blackchpok_advance(&blocks, &lock, &cert), Ok(1));
    }

    #[test]
    fn blackchpok_authenticated_proposer_and_durable_lock_prevent_unlock() {
        let root = BlackChpokTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let blocks = blackchpok_chain(&actor, &keys, [7;48]);
        let mut lock = BlackChpokVoteLock::blackchpok_claim(&root.0, &blocks, 0, None).unwrap();
        let mut rounds = BlackChpokConsensusRounds::blackchpok_new(&blocks).unwrap();
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        let msg = rounds.blackchpok_timeout_message(&blocks).unwrap();
        let cert = rounds.blackchpok_encode_timeout(&blocks, &blackchpok_votes(&keys, &msg)).unwrap();
        rounds.blackchpok_advance(&blocks, &lock, &cert).unwrap();
        let (statement, message) = rounds.blackchpok_proposal_message(&blocks, &proposal).unwrap();
        let signature = blackchpok_sign(&keys[1], &message);
        assert_eq!(rounds.blackchpok_reserve(&blocks, &mut lock, &proposal, 0, &signature, None), Err(E::WrongProposer));
        let wrong = blackchpok_sign(&keys[0], &message);
        assert_eq!(rounds.blackchpok_reserve(&blocks, &mut lock, &proposal, 1, &wrong, None), Err(E::SignatureRejected));
        assert_eq!(lock.blackchpok_latest(), Ok(None));
        let reservation = rounds.blackchpok_reserve(&blocks, &mut lock, &proposal, 1, &signature, None).unwrap();
        assert_eq!(reservation.statement, statement);
        assert_eq!(statement.round, 1);
        let msg = rounds.blackchpok_timeout_message(&blocks).unwrap();
        let cert = rounds.blackchpok_encode_timeout(&blocks, &blackchpok_votes(&keys, &msg)).unwrap();
        assert_eq!(rounds.blackchpok_advance(&blocks, &lock, &cert), Err(E::Lock(BlackChpokVoteLockError::Conflict)));
        assert_eq!(rounds.blackchpok_round(), 1);
        drop(lock);
        let lock = BlackChpokVoteLock::blackchpok_claim(&root.0, &blocks, 0, Some(reservation.identity)).unwrap();
        assert_eq!(rounds.blackchpok_advance(&blocks, &lock, &cert), Err(E::Lock(BlackChpokVoteLockError::Conflict)));
        assert_eq!(lock.blackchpok_latest(), Ok(Some(reservation.identity)));
    }

    #[test]
    fn blackchpok_round_capacity_and_parent_change() {
        let root = BlackChpokTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let mut blocks = blackchpok_chain(&actor, &keys, [7;48]);
        let lock = BlackChpokVoteLock::blackchpok_claim(&root.0, &blocks, 0, None).unwrap();
        let mut rounds = BlackChpokConsensusRounds::blackchpok_new(&blocks).unwrap();
        rounds.round = BLACKCHPOK_MAX_REVIEW_ROUND;
        assert_eq!(rounds.blackchpok_advance(&blocks, &lock, &[]), Err(E::Capacity));
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        let statement = blocks.blackchpok_validate(&proposal, rounds.round).unwrap();
        let set = blocks.blackchpok_set();
        let cert = set.blackchpok_encode_certificate(statement,
            &blackchpok_votes(&keys, &set.blackchpok_vote_message(statement).unwrap())).unwrap();
        blocks.blackchpok_accept_review(&proposal, rounds.round, &cert).unwrap();
        assert_eq!(rounds.blackchpok_proposer(&blocks), Err(E::Scope));
        assert_eq!(BlackChpokConsensusRounds::blackchpok_new(&blocks).unwrap().blackchpok_round(), 0);
    }

    #[test]
    fn blackchpok_restore_round_two_requires_complete_history_and_lock() {
        let root = BlackChpokTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let blocks = blackchpok_chain(&actor, &keys, [7;48]);
        let mut lock = BlackChpokVoteLock::blackchpok_claim(&root.0, &blocks, 0, None).unwrap();
        let mut rounds = BlackChpokConsensusRounds::blackchpok_new(&blocks).unwrap();
        let mut history = Vec::new();
        for _ in 0..2 {
            let msg = rounds.blackchpok_timeout_message(&blocks).unwrap();
            let cert = rounds.blackchpok_encode_timeout(&blocks, &blackchpok_votes(&keys, &msg)).unwrap();
            rounds.blackchpok_advance(&blocks, &lock, &cert).unwrap();
            history.push(cert);
        }
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        let (_, msg) = rounds.blackchpok_proposal_message(&blocks, &proposal).unwrap();
        let reservation = rounds.blackchpok_reserve(&blocks, &mut lock, &proposal, 0,
            &blackchpok_sign(&keys[0], &msg), None).unwrap();
        drop(lock);
        let lock = BlackChpokVoteLock::blackchpok_claim(&root.0, &blocks, 0, Some(reservation.identity)).unwrap();
        assert!(matches!(BlackChpokConsensusRounds::blackchpok_restore(&blocks, &lock, &[&history[0]]),
            Err(E::Lock(BlackChpokVoteLockError::Conflict))));
        assert!(matches!(BlackChpokConsensusRounds::blackchpok_restore(&blocks, &lock, &[&history[1], &history[0]]),
            Err(E::Quorum(_))));
        let restored = BlackChpokConsensusRounds::blackchpok_restore(&blocks, &lock,
            &[&history[0], &history[1]]).unwrap();
        assert_eq!(restored.blackchpok_round(), 2);
        assert_eq!(lock.blackchpok_latest(), Ok(Some(reservation.identity)));
    }

    #[test]
    fn blackchpok_round_store_exact_restart_and_locked_reservation() {
        use crate::blackchpok_storage_lease::blackchpok_round_store::{BlackChpokRoundStore, BlackChpokRoundStoreError as S};
        let root = BlackChpokTestRoot::blackchpok_new();
        let lock_root = BlackChpokTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let blocks = blackchpok_chain(&actor, &keys, [7;48]);
        let mut lock = BlackChpokVoteLock::blackchpok_claim(&lock_root.0, &blocks, 0, None).unwrap();
        let initial = BlackChpokRoundStore::blackchpok_initial(&blocks).unwrap();
        let mut store = BlackChpokRoundStore::blackchpok_claim(&root.0, &blocks, &lock, initial).unwrap();
        assert!(BlackChpokRoundStore::blackchpok_claim(&root.0, &blocks, &lock, initial).is_err());
        let mut expected = initial;
        for _ in 0..2 {
            let msg = store.blackchpok_timeout_message(&blocks).unwrap();
            let cert = store.blackchpok_encode_timeout(&blocks, &blackchpok_votes(&keys, &msg)).unwrap();
            let receipt = store.blackchpok_advance(&blocks, &lock, expected, &cert).unwrap();
            expected = receipt.identity;
        }
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        assert_eq!(store.blackchpok_proposal_message(&blocks, initial, &proposal), Err(S::IdentityMismatch));
        let (_, msg) = store.blackchpok_proposal_message(&blocks, expected, &proposal).unwrap();
        let sig = blackchpok_sign(&keys[0], &msg);
        assert_eq!(store.blackchpok_reserve(&blocks, &mut lock, initial, &proposal, 0, &sig, None), Err(S::IdentityMismatch));
        let reservation = store.blackchpok_reserve(&blocks, &mut lock, expected, &proposal, 0, &sig, None).unwrap();
        let third = store.blackchpok_encode_timeout(&blocks,
            &blackchpok_votes(&keys, &store.blackchpok_timeout_message(&blocks).unwrap())).unwrap();
        assert_eq!(store.blackchpok_advance(&blocks, &lock, expected, &third),
            Err(S::Round(E::Lock(BlackChpokVoteLockError::Conflict))));
        drop(store);
        drop(lock);
        let lock = BlackChpokVoteLock::blackchpok_claim(&lock_root.0, &blocks, 0, Some(reservation.identity)).unwrap();
        assert!(matches!(BlackChpokRoundStore::blackchpok_claim(&root.0, &blocks, &lock, initial), Err(S::IdentityMismatch)));
        let mut wrong = expected;
        wrong.digest[0] ^= 1;
        assert!(matches!(BlackChpokRoundStore::blackchpok_claim(&root.0, &blocks, &lock, wrong), Err(S::IdentityMismatch)));
        let restored = BlackChpokRoundStore::blackchpok_claim(&root.0, &blocks, &lock, expected).unwrap();
        assert_eq!(restored.blackchpok_identity(), Ok(expected));
        assert_eq!(restored.blackchpok_proposer(&blocks), Ok(0));
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 3);
    }

    #[test]
    fn blackchpok_round_store_corruption_and_unexpected_write_preserve_evidence() {
        use crate::blackchpok_storage_lease::blackchpok_round_store::{BlackChpokRoundStore, BlackChpokRoundStoreError as S};
        use blackchpok_chain_core::blackchpok_checkpoint_store::{blackchpok_store_candidate, BlackChpokCheckpointError};
        let root = BlackChpokTestRoot::blackchpok_new();
        let lock_root = BlackChpokTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let blocks = blackchpok_chain(&actor, &keys, [7;48]);
        let lock = BlackChpokVoteLock::blackchpok_claim(&lock_root.0, &blocks, 0, None).unwrap();
        let initial = BlackChpokRoundStore::blackchpok_initial(&blocks).unwrap();
        let mut store = BlackChpokRoundStore::blackchpok_claim(&root.0, &blocks, &lock, initial).unwrap();
        let rounds = BlackChpokConsensusRounds::blackchpok_new(&blocks).unwrap();
        let cert = rounds.blackchpok_encode_timeout(&blocks,
            &blackchpok_votes(&keys, &store.blackchpok_timeout_message(&blocks).unwrap())).unwrap();
        let mut bad = cert.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(matches!(store.blackchpok_advance(&blocks, &lock, initial, &bad), Err(S::Round(_))));
        assert_eq!(store.blackchpok_identity(), Ok(initial));
        let first = store.blackchpok_advance(&blocks, &lock, initial, &cert).unwrap().identity;
        drop(store);
        let path = root.0.join("blackchpok_review_0000000000000001.bin");
        let original = fs::read(&path).unwrap();
        let torn = &original[..original.len()-1];
        fs::write(&path, torn).unwrap();
        assert!(matches!(BlackChpokRoundStore::blackchpok_claim(&root.0, &blocks, &lock, first), Err(S::Layout)));
        assert_eq!(fs::read(&path).unwrap(), torn);
        // Restore only this test-owned synthetic file.
        fs::write(&path, &original).unwrap();
        let mut store = BlackChpokRoundStore::blackchpok_claim(&root.0, &blocks, &lock, first).unwrap();
        let rounds = BlackChpokConsensusRounds::blackchpok_restore(&blocks, &lock, &[&cert]).unwrap();
        let cert = rounds.blackchpok_encode_timeout(&blocks,
            &blackchpok_votes(&keys, &store.blackchpok_timeout_message(&blocks).unwrap())).unwrap();
        blackchpok_store_candidate(&root.0, 2, b"preserve").unwrap();
        assert_eq!(store.blackchpok_advance(&blocks, &lock, first, &cert),
            Err(S::Storage(BlackChpokCheckpointError::AlreadyExists)));
        assert_eq!(store.blackchpok_identity(), Err(S::Poisoned));
        assert_eq!(store.blackchpok_advance(&blocks, &lock, first, &cert), Err(S::Poisoned));
        assert_eq!(fs::read(root.0.join("blackchpok_review_0000000000000002.bin")).unwrap(), b"preserve");
        assert_eq!(fs::read(&path).unwrap(), original);
    }
}
