//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-ROUND-STORE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded create-only timeout certificate history and exact recovery.
//! INVARIANT: verify quorum and lock before persistence; publish RAM only after sync.
//! BOUNDARY: fixed-parent review scheduling, independently trusted exact identity,
//! protected local storage; not BFT finality, a monotonic counter or signing service.
//! HANDOFF: docs/blackchpok_handoff.md

use std::{io, path::Path};
use aws_lc_rs::digest::{digest, SHA384};
use blackchpok_chain_core::blackchpok_checkpoint_store::{
    blackchpok_read_candidate_bounded, blackchpok_store_candidate, BlackChpokCheckpointError,
    BlackChpokCheckpointSync,
};
use crate::{
    BLACKCHPOK_ML_DSA_SIGNATURE_BYTES,
    blackchpok_consensus_quorum::{BlackChpokCommitStatement, BlackChpokCommitVote, BLACKCHPOK_QUORUM_MAX_BYTES},
    blackchpok_consensus_rounds::{BlackChpokConsensusRounds, BlackChpokRoundError,
        BLACKCHPOK_MAX_REVIEW_ROUND},
    blackchpok_review_block::BlackChpokReviewBlocks,
};
use super::{
    BlackChpokStorageLease, BlackChpokRevisionError, blackchpok_candidate_count,
    blackchpok_vote_lock::{BlackChpokVoteLock, BlackChpokVoteIdentity, BlackChpokVoteReservation,
        BlackChpokVoteLockError},
};

const BLACKCHPOK_ROUND_STORE_DOMAIN: &[u8] = b"BLACKCHPOK:CONSENSUS:REVIEW-ROUND-STORE:v1\0";
const BLACKCHPOK_ROUND_SCOPE_DOMAIN: &[u8] = b"BLACKCHPOK:CONSENSUS:REVIEW-ROUND-SCOPE:v1\0";
const BLACKCHPOK_ROUND_CERT_MAX: usize = BLACKCHPOK_QUORUM_MAX_BYTES + 256;
const BLACKCHPOK_ROUND_HEADER: usize = BLACKCHPOK_ROUND_STORE_DOMAIN.len() + 48 + 8 + 48 + 4;
const BLACKCHPOK_ROUND_RECORD_MAX: usize = BLACKCHPOK_ROUND_HEADER + BLACKCHPOK_ROUND_CERT_MAX + 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokRoundIdentity {
    pub round: u64,
    pub digest: [u8;48],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokRoundReceipt {
    pub identity: BlackChpokRoundIdentity,
    pub sync: BlackChpokCheckpointSync,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokRoundStoreError {
    Io(io::ErrorKind),
    Directory(BlackChpokRevisionError),
    Storage(BlackChpokCheckpointError),
    Round(BlackChpokRoundError),
    Lock(BlackChpokVoteLockError),
    Layout,
    IdentityMismatch,
    Capacity,
    Poisoned,
}

pub struct BlackChpokRoundStore {
    lease: BlackChpokStorageLease,
    rounds: BlackChpokConsensusRounds,
    scope: [u8;48],
    identity: BlackChpokRoundIdentity,
    poisoned: bool,
}

fn blackchpok_round_digest(bytes: &[u8]) -> [u8;48] {
    let mut result = [0;48];
    result.copy_from_slice(digest(&SHA384, bytes).as_ref());
    result
}

fn blackchpok_round_scope(blocks: &BlackChpokReviewBlocks)
    -> Result<[u8;48], BlackChpokRoundStoreError> {
    let rounds = BlackChpokConsensusRounds::blackchpok_new(blocks).map_err(BlackChpokRoundStoreError::Round)?;
    let mut bytes = BLACKCHPOK_ROUND_SCOPE_DOMAIN.to_vec();
    bytes.extend_from_slice(&rounds.blackchpok_timeout_message(blocks).map_err(BlackChpokRoundStoreError::Round)?);
    Ok(blackchpok_round_digest(&bytes))
}

fn blackchpok_round_record(scope: [u8;48], prior: BlackChpokRoundIdentity, certificate: &[u8])
    -> Result<(Vec<u8>, BlackChpokRoundIdentity), BlackChpokRoundStoreError> {
    use BlackChpokRoundStoreError as E;
    if prior.round >= BLACKCHPOK_MAX_REVIEW_ROUND || certificate.len() > BLACKCHPOK_ROUND_CERT_MAX {
        return Err(E::Capacity);
    }
    if certificate.is_empty() { return Err(E::Layout); }
    let round = prior.round + 1;
    let mut bytes = Vec::with_capacity(BLACKCHPOK_ROUND_HEADER + certificate.len() + 48);
    bytes.extend_from_slice(BLACKCHPOK_ROUND_STORE_DOMAIN);
    bytes.extend_from_slice(&scope);
    bytes.extend_from_slice(&round.to_be_bytes());
    bytes.extend_from_slice(&prior.digest);
    bytes.extend_from_slice(&(certificate.len() as u32).to_be_bytes());
    bytes.extend_from_slice(certificate);
    let digest = blackchpok_round_digest(&bytes);
    bytes.extend_from_slice(&digest);
    Ok((bytes, BlackChpokRoundIdentity { round, digest }))
}

fn blackchpok_decode_round(scope: [u8;48], prior: BlackChpokRoundIdentity, bytes: &[u8])
    -> Result<(&[u8], BlackChpokRoundIdentity), BlackChpokRoundStoreError> {
    use BlackChpokRoundStoreError as E;
    if bytes.len() > BLACKCHPOK_ROUND_RECORD_MAX { return Err(E::Capacity); }
    if bytes.len() <= BLACKCHPOK_ROUND_HEADER + 48 { return Err(E::Layout); }
    let end = bytes.len() - 48;
    let certificate = &bytes[BLACKCHPOK_ROUND_HEADER..end];
    let (canonical, next) = blackchpok_round_record(scope, prior, certificate)?;
    if canonical.as_slice() != bytes { return Err(E::Layout); }
    Ok((certificate, next))
}

impl BlackChpokRoundStore {
    /// Scope-bound round-zero identity is for explicit new history only.
    /// It is not a certificate of authority or proof that a directory is empty.
    pub fn blackchpok_initial(blocks: &BlackChpokReviewBlocks)
        -> Result<BlackChpokRoundIdentity, BlackChpokRoundStoreError> {
        Ok(BlackChpokRoundIdentity { round: 0, digest: blackchpok_round_scope(blocks)? })
    }

    /// Dedicated trusted private directory for one parent. Require the
    /// exact independently retained identity, not the largest local record
    /// or a minimum floor. A complete but unconfirmed suffix is rejected.
    /// Read one record at a time; no historical certificate vector retained.
    pub fn blackchpok_claim(root: &Path, blocks: &BlackChpokReviewBlocks,
        lock: &BlackChpokVoteLock, expected: BlackChpokRoundIdentity)
        -> Result<Self, BlackChpokRoundStoreError> {
        Self::blackchpok_claim_extending(root, blocks, lock, expected, None)
    }

    // Require a previously trusted prefix in the same parent's history.
    // Never treat a new valid timeout signature as proof of continuity.
    pub(super) fn blackchpok_claim_extending(root: &Path, blocks: &BlackChpokReviewBlocks,
        lock: &BlackChpokVoteLock, expected: BlackChpokRoundIdentity, prefix: Option<BlackChpokRoundIdentity>)
        -> Result<Self, BlackChpokRoundStoreError> {
        use BlackChpokRoundStoreError as E;
        if expected.round > BLACKCHPOK_MAX_REVIEW_ROUND { return Err(E::Capacity); }
        if prefix.is_some_and(|prior| prior.round > expected.round) { return Err(E::IdentityMismatch); }
        let scope = blackchpok_round_scope(blocks)?;
        let lease = BlackChpokStorageLease::blackchpok_claim(root).map_err(|e| E::Io(e.kind()))?;
        let count = blackchpok_candidate_count(&lease.root, BLACKCHPOK_MAX_REVIEW_ROUND).map_err(E::Directory)?;
        if count != expected.round { return Err(E::IdentityMismatch); }
        let mut rounds = BlackChpokConsensusRounds::blackchpok_new(blocks).map_err(E::Round)?;
        let mut identity = BlackChpokRoundIdentity { round: 0, digest: scope };
        if prefix.is_some_and(|prior| prior.round == 0 && prior != identity) {
            return Err(E::IdentityMismatch);
        }
        for revision in 1..=count {
            let bytes = blackchpok_read_candidate_bounded(&lease.root, revision, BLACKCHPOK_ROUND_RECORD_MAX).map_err(E::Storage)?;
            let (certificate, next) = blackchpok_decode_round(scope, identity, &bytes)?;
            rounds.blackchpok_replay_timeout(blocks, certificate).map_err(E::Round)?;
            if rounds.blackchpok_round() != revision || next.round != revision { return Err(E::Layout); }
            identity = next;
            if prefix.is_some_and(|prior| prior.round == revision && prior != identity) {
                return Err(E::IdentityMismatch);
            }
        }
        if identity != expected { return Err(E::IdentityMismatch); }
        lock.blackchpok_check_round(blocks, identity.round).map_err(E::Lock)?;
        Ok(Self { lease, rounds, scope, identity, poisoned: false })
    }

    pub fn blackchpok_identity(&self) -> Result<BlackChpokRoundIdentity, BlackChpokRoundStoreError> {
        if self.poisoned { Err(BlackChpokRoundStoreError::Poisoned) } else { Ok(self.identity) }
    }

    pub fn blackchpok_timeout_message(&self, blocks: &BlackChpokReviewBlocks)
        -> Result<Vec<u8>, BlackChpokRoundStoreError> {
        self.blackchpok_identity()?;
        self.rounds.blackchpok_timeout_message(blocks).map_err(BlackChpokRoundStoreError::Round)
    }

    pub fn blackchpok_proposer(&self, blocks: &BlackChpokReviewBlocks)
        -> Result<u16, BlackChpokRoundStoreError> {
        self.blackchpok_identity()?;
        self.rounds.blackchpok_proposer(blocks).map_err(BlackChpokRoundStoreError::Round)
    }

    /// Encode external timeout signatures for the current scope. No signing
    /// or automatic authorization. Verification still occurs during advance.
    pub fn blackchpok_encode_timeout(&self, blocks: &BlackChpokReviewBlocks,
        votes: &[BlackChpokCommitVote]) -> Result<Vec<u8>, BlackChpokRoundStoreError> {
        self.blackchpok_identity()?;
        self.rounds.blackchpok_encode_timeout(blocks, votes).map_err(BlackChpokRoundStoreError::Round)
    }

    /// Canonical proposer message for independent review, not permission to sign.
    pub fn blackchpok_proposal_message(&self, blocks: &BlackChpokReviewBlocks,
        confirmed: BlackChpokRoundIdentity, proposal: &[u8])
        -> Result<(BlackChpokCommitStatement, Vec<u8>), BlackChpokRoundStoreError> {
        if self.blackchpok_identity()? != confirmed { return Err(BlackChpokRoundStoreError::IdentityMismatch); }
        self.rounds.blackchpok_proposal_message(blocks, proposal).map_err(BlackChpokRoundStoreError::Round)
    }

    /// Independently authorize the current exact identity, then validate
    /// the next certificate and local lock in a private RAM candidate.
    /// Only a successful create-only sync publishes the candidate in RAM.
    /// The new receipt is evidence, not independent confirmation.
    pub fn blackchpok_advance(&mut self, blocks: &BlackChpokReviewBlocks,
        lock: &BlackChpokVoteLock, confirmed: BlackChpokRoundIdentity, certificate: &[u8])
        -> Result<BlackChpokRoundReceipt, BlackChpokRoundStoreError> {
        use BlackChpokRoundStoreError as E;
        let prior = self.blackchpok_identity()?;
        if confirmed != prior { return Err(E::IdentityMismatch); }
        let (bytes, identity) = blackchpok_round_record(self.scope, prior, certificate)?;
        let mut candidate = self.rounds.clone();
        candidate.blackchpok_advance(blocks, lock, certificate).map_err(E::Round)?;
        if candidate.blackchpok_round() != identity.round { return Err(E::Layout); }
        let sync = match blackchpok_store_candidate(&self.lease.root, identity.round, &bytes) {
            Ok(sync) => sync,
            Err(error) => { self.poisoned = true; return Err(E::Storage(error)); }
        };
        self.rounds = candidate;
        self.identity = identity;
        Ok(BlackChpokRoundReceipt { identity, sync })
    }

    /// Expose only the existing scheduled reservation gate. Require the
    /// exact externally confirmed round identity before reserving a vote.
    /// The vote reservation still needs its separate independent approval.
    pub fn blackchpok_reserve(&self, blocks: &BlackChpokReviewBlocks,
        lock: &mut BlackChpokVoteLock, confirmed: BlackChpokRoundIdentity,
        proposal: &[u8], index: u16, signature: &[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],
        confirmed_prior: Option<BlackChpokVoteIdentity>)
        -> Result<BlackChpokVoteReservation, BlackChpokRoundStoreError> {
        use BlackChpokRoundStoreError as E;
        if self.blackchpok_identity()? != confirmed { return Err(E::IdentityMismatch); }
        self.rounds.blackchpok_reserve(blocks, lock, proposal, index, signature, confirmed_prior)
            .map_err(E::Round)
    }
}
