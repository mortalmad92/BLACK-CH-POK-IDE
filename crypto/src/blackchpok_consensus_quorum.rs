//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-CONSENSUS-QUORUM; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded equal-vote review certificate validation through approved ML-DSA-65.
//! INVARIANT: only distinct pinned validators signing the exact scoped statement count.
//! BOUNDARY: certificate validation alone is not a consensus protocol, finality,
//! block execution, data availability, validator enrollment or signing authority.
//! HANDOFF: docs/blackchpok_handoff.md

use std::collections::BTreeSet;
use aws_lc_rs::digest::{Context, SHA384};
use crate::{blackchpok_verify_mldsa65, BLACKCHPOK_ML_DSA_PUBLIC_BYTES,
    BLACKCHPOK_ML_DSA_SIGNATURE_BYTES};

pub const BLACKCHPOK_MAX_VALIDATORS: usize = 128;
const BLACKCHPOK_SET_DOMAIN: &[u8] = b"BLACKCHPOK:CONSENSUS:REVIEW-SET:v1\0";
pub const BLACKCHPOK_VOTE_DOMAIN: &[u8] = b"BLACKCHPOK:CONSENSUS:REVIEW-COMMIT:v1\0";
const BLACKCHPOK_VOTE_BYTES: usize = BLACKCHPOK_VOTE_DOMAIN.len() + 32 + 48 + 8 + 8 + 8 + 48 + 48;
const BLACKCHPOK_VOTE_ENTRY_BYTES: usize = 2 + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;
pub const BLACKCHPOK_QUORUM_MAX_BYTES: usize = BLACKCHPOK_VOTE_BYTES + 2
    + BLACKCHPOK_MAX_VALIDATORS * BLACKCHPOK_VOTE_ENTRY_BYTES;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlackChpokValidator {
    pub id: [u8;32],
    pub public: [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokCommitStatement {
    pub height: u64,
    pub round: u64,
    pub parent: [u8;48],
    pub block: [u8;48],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokQuorumError {
    InvalidSet,
    InvalidStatement,
    Capacity,
    Framing,
    ScopeMismatch,
    InsufficientVotes,
    InvalidSignerOrder,
    UnknownSigner,
    SignatureRejected { index: u16 },
}

/// A trusted review configuration, not network-provided membership. The
/// host must establish the correct epoch and exact membership independently.
pub struct BlackChpokValidatorSet {
    network: [u8;32],
    epoch: u64,
    validators: Vec<BlackChpokValidator>,
    commitment: [u8;48],
}

pub struct BlackChpokCommitVote {
    /// Zero-based position in the canonical ID-sorted trusted set.
    pub index: u16,
    pub signature: [u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],
}

/// Evidence of exact verified signatures, not an authorization to finalize.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokVerifiedQuorum {
    pub statement: BlackChpokCommitStatement,
    pub set_commitment: [u8;48],
    pub verified_votes: usize,
    pub required_votes: usize,
}

impl BlackChpokValidatorSet {
    pub fn blackchpok_new(network: [u8;32], epoch: u64, members: &[BlackChpokValidator])
        -> Result<Self, BlackChpokQuorumError> {
        use BlackChpokQuorumError as E;
        if network == [0;32] || epoch == 0 || members.is_empty() {
            return Err(E::InvalidSet);
        }
        if members.len() > BLACKCHPOK_MAX_VALIDATORS { return Err(E::Capacity); }
        let mut validators = members.to_vec();
        validators.sort_unstable_by(|a,b| a.id.cmp(&b.id));
        let mut keys = BTreeSet::new();
        let mut previous = None;
        let mut context = Context::new(&SHA384);
        context.update(BLACKCHPOK_SET_DOMAIN);
        context.update(&network);
        context.update(&epoch.to_be_bytes());
        context.update(&(validators.len() as u16).to_be_bytes());
        for member in &validators {
            if member.id == [0;32] || previous == Some(member.id)
                || member.public.iter().all(|&b| b == 0) || !keys.insert(&member.public) {
                return Err(E::InvalidSet);
            }
            previous = Some(member.id);
            context.update(&member.id);
            context.update(&member.public);
        }
        let mut commitment = [0;48];
        commitment.copy_from_slice(context.finish().as_ref());
        Ok(Self { network, epoch, validators, commitment })
    }

    pub fn blackchpok_network(&self) -> [u8;32] { self.network }

    #[cfg(feature = "chain-admission")]
    pub(crate) fn blackchpok_member(&self, index: u16) -> Result<&BlackChpokValidator, BlackChpokQuorumError> {
        self.validators.get(index as usize).ok_or(BlackChpokQuorumError::UnknownSigner)
    }

    pub fn blackchpok_commitment(&self) -> [u8;48] { self.commitment }

    #[cfg(feature = "chain-admission")]
    pub(crate) fn blackchpok_member_count(&self) -> usize { self.validators.len() }

    pub fn blackchpok_required_votes(&self) -> usize {
        (2 * self.validators.len()) / 3 + 1
    }

    /// Canonical review-commit statement for an external test signer.
    /// Parent and block digests are opaque independently validated commitments;
    /// even height one requires an explicit nonzero genesis parent commitment.
    pub fn blackchpok_vote_message(&self, statement: BlackChpokCommitStatement)
        -> Result<Vec<u8>, BlackChpokQuorumError> {
        if statement.height == 0 || statement.parent == [0;48]
            || statement.block == [0;48] || statement.parent == statement.block {
            return Err(BlackChpokQuorumError::InvalidStatement);
        }
        let mut bytes = Vec::with_capacity(BLACKCHPOK_VOTE_BYTES);
        bytes.extend_from_slice(BLACKCHPOK_VOTE_DOMAIN);
        bytes.extend_from_slice(&self.network);
        bytes.extend_from_slice(&self.commitment);
        bytes.extend_from_slice(&self.epoch.to_be_bytes());
        bytes.extend_from_slice(&statement.height.to_be_bytes());
        bytes.extend_from_slice(&statement.round.to_be_bytes());
        bytes.extend_from_slice(&statement.parent);
        bytes.extend_from_slice(&statement.block);
        Ok(bytes)
    }

    /// Encoding supplied signatures does not verify or authorize them.
    pub fn blackchpok_encode_certificate(&self, statement: BlackChpokCommitStatement,
        votes: &[BlackChpokCommitVote]) -> Result<Vec<u8>, BlackChpokQuorumError> {
        use BlackChpokQuorumError as E;
        if votes.len() > self.validators.len() { return Err(E::Capacity); }
        if votes.len() < self.blackchpok_required_votes() { return Err(E::InsufficientVotes); }
        let bytes = self.blackchpok_vote_message(statement)?;
        self.blackchpok_encode_scoped(bytes, votes)
    }

    // Only internally constructed, domain-separated messages may use this
    // shared codec. Never expose arbitrary external messages as votes.
    pub(crate) fn blackchpok_encode_scoped(&self, mut bytes: Vec<u8>,
        votes: &[BlackChpokCommitVote]) -> Result<Vec<u8>, BlackChpokQuorumError> {
        use BlackChpokQuorumError as E;
        if votes.len() > self.validators.len() { return Err(E::Capacity); }
        if votes.len() < self.blackchpok_required_votes() { return Err(E::InsufficientVotes); }
        bytes.extend_from_slice(&(votes.len() as u16).to_be_bytes());
        let mut previous = None;
        for vote in votes {
            self.blackchpok_check_index(vote.index, previous)?;
            previous = Some(vote.index);
            bytes.extend_from_slice(&vote.index.to_be_bytes());
            bytes.extend_from_slice(&vote.signature);
        }
        Ok(bytes)
    }

    fn blackchpok_check_index(&self, index: u16, previous: Option<u16>)
        -> Result<(), BlackChpokQuorumError> {
        if index as usize >= self.validators.len() { return Err(BlackChpokQuorumError::UnknownSigner); }
        if previous.is_some_and(|prior| index <= prior) {
            return Err(BlackChpokQuorumError::InvalidSignerOrder);
        }
        Ok(())
    }

    /// The exact expected statement and set must be supplied independently
    /// of the received certificate. Preflight all framing and signer indices
    /// before expensive signature checks; reject every invalid included vote.
    /// No partial result, quorum reduction, fallback or state mutation.
    pub fn blackchpok_verify_certificate(&self, expected: BlackChpokCommitStatement,
        bytes: &[u8]) -> Result<BlackChpokVerifiedQuorum, BlackChpokQuorumError> {
        use BlackChpokQuorumError as E;
        if bytes.len() > BLACKCHPOK_QUORUM_MAX_BYTES { return Err(E::Capacity); }
        if bytes.len() < BLACKCHPOK_VOTE_BYTES + 2 { return Err(E::Framing); }
        let message = self.blackchpok_vote_message(expected)?;
        let count = self.blackchpok_verify_scoped(&message, bytes)?;
        Ok(BlackChpokVerifiedQuorum { statement: expected, set_commitment: self.commitment,
            verified_votes: count, required_votes: self.blackchpok_required_votes() })
    }

    pub(crate) fn blackchpok_verify_scoped(&self, message: &[u8], bytes: &[u8])
        -> Result<usize, BlackChpokQuorumError> {
        use BlackChpokQuorumError as E;
        if bytes.len() > message.len() + 2 + BLACKCHPOK_MAX_VALIDATORS * BLACKCHPOK_VOTE_ENTRY_BYTES {
            return Err(E::Capacity);
        }
        if bytes.len() < message.len() + 2 { return Err(E::Framing); }
        if bytes[..message.len()] != message[..] { return Err(E::ScopeMismatch); }
        let count = u16::from_be_bytes(bytes[message.len()..message.len()+2]
            .try_into().map_err(|_| E::Framing)?) as usize;
        if count > self.validators.len() { return Err(E::Capacity); }
        if bytes.len() != message.len() + 2 + count * BLACKCHPOK_VOTE_ENTRY_BYTES {
            return Err(E::Framing);
        }
        let required = self.blackchpok_required_votes();
        if count < required { return Err(E::InsufficientVotes); }
        let entries = &bytes[message.len()+2..];
        let mut previous = None;
        for entry in entries.chunks_exact(BLACKCHPOK_VOTE_ENTRY_BYTES) {
            let index = u16::from_be_bytes([entry[0], entry[1]]);
            self.blackchpok_check_index(index, previous)?;
            previous = Some(index);
        }
        for entry in entries.chunks_exact(BLACKCHPOK_VOTE_ENTRY_BYTES) {
            let index = u16::from_be_bytes([entry[0], entry[1]]);
            let signature = entry[2..].try_into().map_err(|_| E::Framing)?;
            blackchpok_verify_mldsa65(&self.validators[index as usize].public, message, signature)
                .map_err(|_| E::SignatureRejected { index })?;
        }
        Ok(count)
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use crate::blackchpok_tests::{blackchpok_key, blackchpok_public, blackchpok_sign};
    use aws_lc_rs::signature::PqdsaKeyPair;
    use BlackChpokQuorumError as E;

    fn blackchpok_members(n: usize) -> (Vec<PqdsaKeyPair>, Vec<BlackChpokValidator>) {
        let keys: Vec<_> = (0..n).map(|_| blackchpok_key()).collect();
        let members = keys.iter().enumerate().map(|(i,key)| BlackChpokValidator {
            id: [(i+1) as u8;32], public: blackchpok_public(key) }).collect();
        (keys, members)
    }

    fn blackchpok_statement() -> BlackChpokCommitStatement {
        BlackChpokCommitStatement { height: 1, round: 0, parent: [1;48], block: [2;48] }
    }

    fn blackchpok_votes(set: &BlackChpokValidatorSet, keys: &[PqdsaKeyPair],
        statement: BlackChpokCommitStatement) -> Vec<BlackChpokCommitVote> {
        let message = set.blackchpok_vote_message(statement).unwrap();
        keys.iter().enumerate().map(|(i,key)| BlackChpokCommitVote {
            index: i as u16, signature: blackchpok_sign(key, &message) }).collect()
    }

    #[test]
    fn blackchpok_quorum_threshold_intersection() {
        // Pure integer bound for every allowed equal-vote set size.
        for n in 1..=BLACKCHPOK_MAX_VALIDATORS {
            let q = 2*n/3 + 1;
            let f = (n-1)/3;
            assert!(3*q > 2*n);
            assert!(3*(q-1) <= 2*n);
            assert!(2*q-n > f);
            assert!(q <= n-f);
        }
    }

    #[test]
    fn blackchpok_membership_canonical_and_duplicate_keys_refused() {
        let (_, members) = blackchpok_members(4);
        let first = BlackChpokValidatorSet::blackchpok_new([9;32], 1, &members).unwrap();
        let mut reordered = members.clone();
        reordered.reverse();
        let second = BlackChpokValidatorSet::blackchpok_new([9;32], 1, &reordered).unwrap();
        assert_eq!(first.blackchpok_commitment(), second.blackchpok_commitment());
        assert_eq!(first.blackchpok_required_votes(), 3);
        reordered[1].public = reordered[0].public;
        assert!(matches!(BlackChpokValidatorSet::blackchpok_new([9;32], 1, &reordered), Err(E::InvalidSet)));
        let mut duplicate = members.clone();
        duplicate[1].id = duplicate[0].id;
        assert!(matches!(BlackChpokValidatorSet::blackchpok_new([9;32], 1, &duplicate), Err(E::InvalidSet)));
        assert!(matches!(BlackChpokValidatorSet::blackchpok_new([0;32], 1, &members), Err(E::InvalidSet)));
        assert!(matches!(BlackChpokValidatorSet::blackchpok_new([9;32], 0, &members), Err(E::InvalidSet)));
        assert!(matches!(BlackChpokValidatorSet::blackchpok_new([9;32], 1, &[]), Err(E::InvalidSet)));
        assert!(matches!(BlackChpokValidatorSet::blackchpok_new([9;32], 1,
            &vec![members[0].clone(); BLACKCHPOK_MAX_VALIDATORS+1]), Err(E::Capacity)));
    }

    #[test]
    fn blackchpok_real_quorum_and_insufficient_votes() {
        let (keys, members) = blackchpok_members(4);
        let set = BlackChpokValidatorSet::blackchpok_new([9;32], 1, &members).unwrap();
        let statement = blackchpok_statement();
        let votes = blackchpok_votes(&set, &keys, statement);
        assert_eq!(set.blackchpok_encode_certificate(statement, &votes[..2]), Err(E::InsufficientVotes));
        let certificate = set.blackchpok_encode_certificate(statement, &votes[..3]).unwrap();
        let result = set.blackchpok_verify_certificate(statement, &certificate).unwrap();
        assert_eq!(result.verified_votes, 3);
        assert_eq!(result.required_votes, 3);
        assert_eq!(result.statement, statement);
        let mut insufficient = certificate[..BLACKCHPOK_VOTE_BYTES+2+2*BLACKCHPOK_VOTE_ENTRY_BYTES].to_vec();
        insufficient[BLACKCHPOK_VOTE_BYTES..BLACKCHPOK_VOTE_BYTES+2].copy_from_slice(&2u16.to_be_bytes());
        assert_eq!(set.blackchpok_verify_certificate(statement, &insufficient), Err(E::InsufficientVotes));
        let all = set.blackchpok_encode_certificate(statement, &votes).unwrap();
        assert_eq!(set.blackchpok_verify_certificate(statement, &all).unwrap().verified_votes, 4);
    }

    #[test]
    fn blackchpok_scope_and_statement_substitution_refused() {
        let (keys, members) = blackchpok_members(4);
        let set = BlackChpokValidatorSet::blackchpok_new([9;32], 1, &members).unwrap();
        let statement = blackchpok_statement();
        let votes = blackchpok_votes(&set, &keys, statement);
        let certificate = set.blackchpok_encode_certificate(statement, &votes[..3]).unwrap();
        for other in [
            BlackChpokCommitStatement { height: 2, ..statement },
            BlackChpokCommitStatement { round: 1, ..statement },
            BlackChpokCommitStatement { parent: [3;48], ..statement },
            BlackChpokCommitStatement { block: [4;48], ..statement },
        ] {
            assert_eq!(set.blackchpok_verify_certificate(other, &certificate), Err(E::ScopeMismatch));
        }
        for other in [
            BlackChpokValidatorSet::blackchpok_new([8;32], 1, &members).unwrap(),
            BlackChpokValidatorSet::blackchpok_new([9;32], 2, &members).unwrap(),
            BlackChpokValidatorSet::blackchpok_new([9;32], 1, &members[..3]).unwrap(),
        ] {
            assert_eq!(other.blackchpok_verify_certificate(statement, &certificate), Err(E::ScopeMismatch));
        }
        assert_eq!(set.blackchpok_vote_message(BlackChpokCommitStatement { height: 0, ..statement }), Err(E::InvalidStatement));
        assert_eq!(set.blackchpok_vote_message(BlackChpokCommitStatement { parent: [0;48], ..statement }), Err(E::InvalidStatement));
    }

    #[test]
    fn blackchpok_duplicate_unknown_and_invalid_extra_signatures_rejected() {
        let (keys, members) = blackchpok_members(4);
        let set = BlackChpokValidatorSet::blackchpok_new([9;32], 1, &members).unwrap();
        let statement = blackchpok_statement();
        let votes = blackchpok_votes(&set, &keys, statement);
        let certificate = set.blackchpok_encode_certificate(statement, &votes).unwrap();
        let start = BLACKCHPOK_VOTE_BYTES+2;
        let second = start+BLACKCHPOK_VOTE_ENTRY_BYTES;
        let mut bad = certificate.clone();
        bad[second..second+2].copy_from_slice(&0u16.to_be_bytes());
        assert_eq!(set.blackchpok_verify_certificate(statement, &bad), Err(E::InvalidSignerOrder));
        bad = certificate.clone();
        bad[second..second+2].copy_from_slice(&4u16.to_be_bytes());
        assert_eq!(set.blackchpok_verify_certificate(statement, &bad), Err(E::UnknownSigner));
        bad = certificate.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert_eq!(set.blackchpok_verify_certificate(statement, &bad), Err(E::SignatureRejected { index: 3 }));
        bad = certificate.clone();
        bad[start+2..second].copy_from_slice(&votes[1].signature);
        assert_eq!(set.blackchpok_verify_certificate(statement, &bad), Err(E::SignatureRejected { index: 0 }));
    }

    #[test]
    fn blackchpok_framing_truncation_trailing_and_bounds() {
        let (keys, members) = blackchpok_members(1);
        let set = BlackChpokValidatorSet::blackchpok_new([9;32], 1, &members).unwrap();
        let statement = blackchpok_statement();
        let votes = blackchpok_votes(&set, &keys, statement);
        let mut certificate = set.blackchpok_encode_certificate(statement, &votes).unwrap();
        for cut in 0..certificate.len() {
            assert!(set.blackchpok_verify_certificate(statement, &certificate[..cut]).is_err());
        }
        certificate.push(0);
        assert_eq!(set.blackchpok_verify_certificate(statement, &certificate), Err(E::Framing));
        assert_eq!(set.blackchpok_verify_certificate(statement, &vec![0;BLACKCHPOK_QUORUM_MAX_BYTES+1]), Err(E::Capacity));
    }
}
