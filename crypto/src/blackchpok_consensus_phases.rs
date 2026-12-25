//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-CONSENSUS-PHASES; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded phase-specific authenticated voting evidence for BFT review.
//! INVARIANT: one counted vote per pinned validator per context; exact phase and value.
//! BOUNDARY: evidence collection only; no signing policy, unlock, finality or ledger mutation.
//! HANDOFF: docs/blackchpok_handoff.md

use crate::{
    blackchpok_verify_mldsa65, BLACKCHPOK_ML_DSA_SIGNATURE_BYTES,
    blackchpok_consensus_quorum::{BlackChpokValidatorSet, BlackChpokCommitVote, BLACKCHPOK_MAX_VALIDATORS,
        BlackChpokQuorumError},
    blackchpok_consensus_rounds::BLACKCHPOK_MAX_REVIEW_ROUND,
    blackchpok_review_block::{BlackChpokReviewBlocks, BlackChpokBlockHead},
};

const BLACKCHPOK_PHASE_DOMAIN: &[u8] = b"BLACKCHPOK:CONSENSUS:REVIEW-PHASE:v1\0";
const BLACKCHPOK_PHASE_MESSAGE_BYTES: usize = BLACKCHPOK_PHASE_DOMAIN.len() + 32 + 48 * 6 + 8 * 2 + 2;
pub const BLACKCHPOK_PHASE_CERTIFICATE_MAX_BYTES: usize = BLACKCHPOK_PHASE_MESSAGE_BYTES + 2
    + BLACKCHPOK_MAX_VALIDATORS * (2 + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokVotePhase { Prevote, Precommit }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokPhaseValue { Nil, Block([u8;48]) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokPhaseError {
    Capacity,
    InvalidValue,
    Quorum(BlackChpokQuorumError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokPhaseObservation {
    Accepted,
    Duplicate,
    // Authenticated different value from the same pinned validator.
    // The first vote remains counted. This is not a slashing decision.
    Equivocation,
}

/// An exact parent, membership, round and phase. This borrows the immutable
/// executor's set; callers cannot inject an arbitrary network or membership.
/// The round must come from trusted scheduling. This context does not grant
/// permission to sign or imply a proposal's bytes are available or valid.
pub struct BlackChpokPhaseContext<'a> {
    set: &'a BlackChpokValidatorSet,
    genesis: BlackChpokBlockHead,
    parent: BlackChpokBlockHead,
    round: u64,
    phase: BlackChpokVotePhase,
}

impl<'a> BlackChpokPhaseContext<'a> {
    pub fn blackchpok_new(blocks: &'a BlackChpokReviewBlocks, round: u64,
        phase: BlackChpokVotePhase) -> Result<Self, BlackChpokPhaseError> {
        let parent = blocks.blackchpok_head();
        if round > BLACKCHPOK_MAX_REVIEW_ROUND || parent.height.checked_add(1).is_none() {
            return Err(BlackChpokPhaseError::Capacity);
        }
        Ok(Self { set: blocks.blackchpok_set(), genesis: blocks.blackchpok_genesis(),
            parent, round, phase })
    }

    /// Canonical transcript; NIL has a distinct tag and zero digest.
    /// No phase transcript is accepted by the old commit/timeout codec.
    pub fn blackchpok_message(&self, value: BlackChpokPhaseValue)
        -> Result<Vec<u8>, BlackChpokPhaseError> {
        let (tag, block) = match value {
            BlackChpokPhaseValue::Nil => (0, [0;48]),
            BlackChpokPhaseValue::Block(block)
                if block != [0;48] && block != self.parent.block => (1, block),
            _ => return Err(BlackChpokPhaseError::InvalidValue),
        };
        let mut bytes = Vec::with_capacity(BLACKCHPOK_PHASE_MESSAGE_BYTES);
        bytes.extend_from_slice(BLACKCHPOK_PHASE_DOMAIN);
        bytes.extend_from_slice(&self.set.blackchpok_network());
        bytes.extend_from_slice(&self.set.blackchpok_commitment());
        bytes.extend_from_slice(&self.genesis.block);
        bytes.extend_from_slice(&self.genesis.state);
        bytes.extend_from_slice(&(self.parent.height + 1).to_be_bytes());
        bytes.extend_from_slice(&self.parent.block);
        bytes.extend_from_slice(&self.parent.state);
        bytes.extend_from_slice(&self.round.to_be_bytes());
        bytes.push(match self.phase { BlackChpokVotePhase::Prevote => 1, BlackChpokVotePhase::Precommit => 2 });
        bytes.push(tag);
        bytes.extend_from_slice(&block);
        Ok(bytes)
    }

    /// Verify exact independently expected phase/value and all distinct
    /// pinned signatures using the shared bounded quorum codec.
    pub fn blackchpok_verify_certificate(&self, value: BlackChpokPhaseValue,
        bytes: &[u8]) -> Result<usize, BlackChpokPhaseError> {
        let message = self.blackchpok_message(value)?;
        self.set.blackchpok_verify_scoped(&message, bytes).map_err(BlackChpokPhaseError::Quorum)
    }
}

struct BlackChpokCountedPhaseVote {
    value: BlackChpokPhaseValue,
    vote: BlackChpokCommitVote,
}

/// Single-context bounded accumulator. At most one fixed-width signature
/// per member, no unbounded map of attacker-chosen block digests. Invalid
/// signatures do not occupy slots. An exact packet replay is cheap; other
/// signatures are verified before they can be called duplicates/conflicts.
/// The host still needs ingress rate limiting and bounded active rounds.
pub struct BlackChpokPhaseVotes<'a> {
    context: BlackChpokPhaseContext<'a>,
    votes: Vec<Option<BlackChpokCountedPhaseVote>>,
}

impl<'a> BlackChpokPhaseVotes<'a> {
    pub fn blackchpok_new(context: BlackChpokPhaseContext<'a>) -> Self {
        let votes = (0..context.set.blackchpok_member_count()).map(|_| None).collect();
        Self { context, votes }
    }

    pub fn blackchpok_submit(&mut self, value: BlackChpokPhaseValue, vote: BlackChpokCommitVote)
        -> Result<BlackChpokPhaseObservation, BlackChpokPhaseError> {
        use BlackChpokPhaseError as E;
        use BlackChpokPhaseObservation as O;
        let member = self.context.set.blackchpok_member(vote.index).map_err(E::Quorum)?;
        let slot = &mut self.votes[vote.index as usize];
        if slot.as_ref().is_some_and(|prior| prior.value == value && prior.vote.signature == vote.signature) {
            return Ok(O::Duplicate);
        }
        let message = self.context.blackchpok_message(value)?;
        blackchpok_verify_mldsa65(&member.public, &message, &vote.signature)
            .map_err(|_| E::Quorum(BlackChpokQuorumError::SignatureRejected { index: vote.index }))?;
        if let Some(prior) = slot {
            return Ok(if prior.value == value { O::Duplicate } else { O::Equivocation });
        }
        *slot = Some(BlackChpokCountedPhaseVote { value, vote });
        Ok(O::Accepted)
    }

    pub fn blackchpok_count(&self, value: BlackChpokPhaseValue) -> usize {
        self.votes.iter().flatten().filter(|vote| vote.value == value).count()
    }

    /// Return only already verified votes in canonical member order.
    /// A NIL quorum is evidence, never a block commitment or unlock.
    /// A block quorum is likewise not yet finality: lock/phase transitions
    /// and independent execution must be verified by a future coordinator.
    pub fn blackchpok_certificate(&self, value: BlackChpokPhaseValue)
        -> Result<Vec<u8>, BlackChpokPhaseError> {
        use BlackChpokPhaseError as E;
        let message = self.context.blackchpok_message(value)?;
        if self.blackchpok_count(value) < self.context.set.blackchpok_required_votes() {
            return Err(E::Quorum(BlackChpokQuorumError::InsufficientVotes));
        }
        let votes: Vec<_> = self.votes.iter().flatten().filter(|entry| entry.value == value)
            .map(|entry| BlackChpokCommitVote { index: entry.vote.index, signature: entry.vote.signature })
            .collect();
        self.context.set.blackchpok_encode_scoped(message, &votes).map_err(E::Quorum)
    }
}
