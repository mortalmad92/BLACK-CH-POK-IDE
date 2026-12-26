//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-PHASE-LOCK; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: durable one-parent phase reservations with conservative lock transitions.
//! INVARIANT: validate evidence, sync reservation, independently confirm head, then sign.
//! BOUNDARY: fixed parent and membership, isolated signer and trusted exact external head;
//! conservative round subset, no complete BFT liveness, finality or production authority.
//! HANDOFF: docs/blackchpok_handoff.md

use std::{io, path::Path};
use aws_lc_rs::digest::{Context, SHA384};
use blackchpok_chain_core::blackchpok_checkpoint_store::{
    blackchpok_read_candidate_bounded, blackchpok_store_candidate,
    BlackChpokCheckpointError, BlackChpokCheckpointSync,
};
use crate::{
    blackchpok_verify_mldsa65, BLACKCHPOK_ML_DSA_SIGNATURE_BYTES,
    blackchpok_consensus_quorum::{BlackChpokCommitVote, BLACKCHPOK_MAX_VALIDATORS},
    blackchpok_consensus_phases::{BlackChpokPhaseContext, BlackChpokPhaseError,
        BlackChpokPhaseValue, BlackChpokVotePhase, BLACKCHPOK_MIXED_PRECOMMIT_MAX_BYTES},
    blackchpok_consensus_rounds::BLACKCHPOK_MAX_REVIEW_ROUND,
    blackchpok_review_block::{BlackChpokReviewBlocks, BlackChpokBlockError, BLACKCHPOK_BLOCK_MAX_BYTES},
};
use super::{BlackChpokStorageLease, BlackChpokRevisionError, blackchpok_candidate_count};

const BLACKCHPOK_PHASE_LOCK_DOMAIN: &[u8] = b"BLACKCHPOK:CONSENSUS:PHASE-LOCK:v1\0";
const BLACKCHPOK_PHASE_LOCK_SCOPE: &[u8] = b"BLACKCHPOK:CONSENSUS:PHASE-LOCK-SCOPE:v1\0";
const BLACKCHPOK_PHASE_PROPOSER: &[u8] = b"BLACKCHPOK:CONSENSUS:PHASE-PROPOSER:v1\0";
const BLACKCHPOK_PHASE_PROOF_MAX: usize = if BLACKCHPOK_MIXED_PRECOMMIT_MAX_BYTES
    > 1024 + BLACKCHPOK_MAX_VALIDATORS * (2 + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES) {
    BLACKCHPOK_MIXED_PRECOMMIT_MAX_BYTES
} else { 1024 + BLACKCHPOK_MAX_VALIDATORS * (2 + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES) };
const BLACKCHPOK_PHASE_LOCK_HEADER: usize = BLACKCHPOK_PHASE_LOCK_DOMAIN.len() + 48 + 48 + 1 + 8 + 4 + 4;
const BLACKCHPOK_PHASE_LOCK_MAX_BYTES: usize = BLACKCHPOK_PHASE_LOCK_HEADER + BLACKCHPOK_BLOCK_MAX_BYTES
    + BLACKCHPOK_PHASE_PROOF_MAX + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;
pub const BLACKCHPOK_PHASE_LOCK_MAX_RECORDS: u64 = 3 * BLACKCHPOK_MAX_REVIEW_ROUND + 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokPhaseLockHead {
    pub revision: u64,
    pub digest: [u8;48],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokPhaseLockReceipt {
    pub head: BlackChpokPhaseLockHead,
    pub sync: BlackChpokCheckpointSync,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokPhaseLockError {
    Io(io::ErrorKind),
    Directory(BlackChpokRevisionError),
    Storage(BlackChpokCheckpointError),
    Phase(BlackChpokPhaseError),
    Block(BlackChpokBlockError),
    Scope,
    Capacity,
    Layout,
    AnchorMismatch,
    Order,
    Locked,
    InvalidProof,
    SignerRejected,
    Poisoned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokPhaseStep { Prevote, Precommit, AwaitRound }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokPhaseLockState {
    pub round: u64,
    pub step: BlackChpokPhaseStep,
    pub locked: Option<(u64, [u8;48])>,
    pub prevote: Option<BlackChpokPhaseValue>,
    pub reserved: Option<(BlackChpokVotePhase, BlackChpokPhaseValue)>,
}

pub enum BlackChpokPhaseAction<'a> {
    PrevoteNil,
    PrevoteBlock { proposal: &'a [u8], valid_round: Option<u64>,
        proof: &'a [u8], proposer_signature: &'a [u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES] },
    PrecommitNil,
    PrecommitBlock { proof: &'a [u8] },
    AdvanceNil { proof: &'a [u8] },
    // The trusted scheduler must enforce the precommit timeout.
    AdvanceMixed { proof: &'a [u8] },
}

/// One immutable parent per instance. Never share this signing identity
/// with the old review vote lock or a second active phase signer.
pub struct BlackChpokPhaseLock<'a> {
    lease: BlackChpokStorageLease,
    blocks: &'a BlackChpokReviewBlocks,
    index: u16,
    scope: [u8;48],
    head: BlackChpokPhaseLockHead,
    state: BlackChpokPhaseLockState,
    poisoned: bool,
}

fn blackchpok_phase_hash(bytes: &[u8]) -> [u8;48] {
    let mut context = Context::new(&SHA384);
    context.update(bytes);
    let mut output = [0;48];
    output.copy_from_slice(context.finish().as_ref());
    output
}

fn blackchpok_phase_scope(blocks: &BlackChpokReviewBlocks, index: u16)
    -> Result<[u8;48], BlackChpokPhaseLockError> {
    use BlackChpokPhaseLockError as E;
    let member = blocks.blackchpok_set().blackchpok_member(index).map_err(|_| E::Scope)?;
    let context = BlackChpokPhaseContext::blackchpok_new(blocks, 0, BlackChpokVotePhase::Prevote).map_err(E::Phase)?;
    let mut bytes = BLACKCHPOK_PHASE_LOCK_SCOPE.to_vec();
    bytes.extend_from_slice(&context.blackchpok_message(BlackChpokPhaseValue::Nil).map_err(E::Phase)?);
    bytes.extend_from_slice(&index.to_be_bytes());
    bytes.extend_from_slice(&member.id);
    bytes.extend_from_slice(&member.public);
    Ok(blackchpok_phase_hash(&bytes))
}

/// Bind the proposer to the exact value, parent, membership, current
/// round and claimed earlier proof round. The proof itself is verified
/// independently, not trusted just because the proposer signed.
pub fn blackchpok_phase_proposal_message(blocks: &BlackChpokReviewBlocks, round: u64,
    proposal: &[u8], valid_round: Option<u64>)
    -> Result<(u16, BlackChpokPhaseValue, Vec<u8>), BlackChpokPhaseLockError> {
    use BlackChpokPhaseLockError as E;
    if valid_round.is_some_and(|prior| prior >= round) { return Err(E::InvalidProof); }
    let context = BlackChpokPhaseContext::blackchpok_new(blocks, round, BlackChpokVotePhase::Prevote).map_err(E::Phase)?;
    let statement = blocks.blackchpok_validate(proposal, round).map_err(E::Block)?;
    let value = BlackChpokPhaseValue::Block(statement.block);
    let n = blocks.blackchpok_set().blackchpok_member_count() as u64;
    let proposer = ((blocks.blackchpok_head().height % n + round % n) % n) as u16;
    let mut message = BLACKCHPOK_PHASE_PROPOSER.to_vec();
    message.extend_from_slice(&proposer.to_be_bytes());
    message.extend_from_slice(&valid_round.unwrap_or(u64::MAX).to_be_bytes());
    message.extend_from_slice(&context.blackchpok_message(value).map_err(E::Phase)?);
    Ok((proposer, value, message))
}

// Shared exact verification for wire admission and durable replay. The
// scheduler still owns lock/order/timeout enforcement and signing authority.
pub(crate) fn blackchpok_verify_phase_proposal(blocks: &BlackChpokReviewBlocks, round: u64,
    proposal: &[u8], valid_round: Option<u64>, proof: &[u8],
    proposer_signature: &[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])
    -> Result<BlackChpokPhaseValue, BlackChpokPhaseLockError> {
    use BlackChpokPhaseLockError as E;
    let (proposer, value, message) = blackchpok_phase_proposal_message(blocks, round, proposal, valid_round)?;
    let member = blocks.blackchpok_set().blackchpok_member(proposer).map_err(|_| E::Scope)?;
    blackchpok_verify_mldsa65(&member.public, &message, proposer_signature).map_err(|_| E::SignerRejected)?;
    match valid_round {
        Some(prior) => {
            BlackChpokPhaseContext::blackchpok_new(blocks, prior, BlackChpokVotePhase::Prevote)
                .map_err(E::Phase)?.blackchpok_verify_certificate(value, proof).map_err(E::Phase)?;
        }
        None if proof.is_empty() => {}
        None => return Err(E::InvalidProof),
    }
    Ok(value)
}

fn blackchpok_phase_initial_state() -> BlackChpokPhaseLockState {
    BlackChpokPhaseLockState { round: 0, step: BlackChpokPhaseStep::Prevote,
        locked: None, prevote: None, reserved: None }
}

// Share the complete evidence transition for live reservations and replay.
fn blackchpok_phase_transition(blocks: &BlackChpokReviewBlocks, mut state: BlackChpokPhaseLockState,
    action: BlackChpokPhaseAction<'_>) -> Result<BlackChpokPhaseLockState, BlackChpokPhaseLockError> {
    use BlackChpokPhaseLockError as E;
    use BlackChpokPhaseAction as A;
    use BlackChpokPhaseStep as S;
    use BlackChpokPhaseValue as V;
    use BlackChpokVotePhase as P;
    let verify = |round, phase, value, proof: &[u8]| {
        BlackChpokPhaseContext::blackchpok_new(blocks, round, phase).map_err(E::Phase)?
            .blackchpok_verify_certificate(value, proof).map_err(E::Phase)
    };
    match (state.step, action) {
        (S::Prevote, A::PrevoteNil) => {
            state.prevote = Some(V::Nil);
            state.reserved = Some((P::Prevote, V::Nil));
            state.step = S::Precommit;
        }
        (S::Prevote, A::PrevoteBlock { proposal, valid_round, proof, proposer_signature }) => {
            let value = blackchpok_verify_phase_proposal(blocks, state.round, proposal,
                valid_round, proof, proposer_signature)?;
            let V::Block(block) = value else { return Err(E::Layout); };
            if let Some((locked_round, locked_block)) = state.locked {
                if block != locked_block && !valid_round.is_some_and(|round| round > locked_round) {
                    return Err(E::Locked);
                }
            }
            // An earlier certificate permits this prevote, but never clears
            // the durable lock; only a current block prevote quorum replaces it.
            state.prevote = Some(value);
            state.reserved = Some((P::Prevote, value));
            state.step = S::Precommit;
        }
        (S::Precommit, A::PrecommitNil) => {
            state.reserved = Some((P::Precommit, V::Nil));
            state.step = S::AwaitRound;
        }
        (S::Precommit, A::PrecommitBlock { proof }) => {
            let Some(V::Block(block)) = state.prevote else { return Err(E::Order); };
            let value = V::Block(block);
            verify(state.round, P::Prevote, value, proof)?;
            state.locked = Some((state.round, block));
            state.reserved = Some((P::Precommit, value));
            state.step = S::AwaitRound;
        }
        (S::AwaitRound, A::AdvanceNil { proof }) => {
            if state.round >= BLACKCHPOK_MAX_REVIEW_ROUND { return Err(E::Capacity); }
            verify(state.round, P::Precommit, V::Nil, proof)?;
            state.round += 1;
            state.step = S::Prevote;
            state.prevote = None;
            state.reserved = None;
        }
        (S::AwaitRound, A::AdvanceMixed { proof }) => {
            if state.round >= BLACKCHPOK_MAX_REVIEW_ROUND { return Err(E::Capacity); }
            BlackChpokPhaseContext::blackchpok_new(blocks, state.round, P::Precommit).map_err(E::Phase)?
                .blackchpok_verify_mixed_precommits(proof).map_err(E::Phase)?;
            state.round += 1;
            state.step = S::Prevote;
            state.prevote = None;
            state.reserved = None;
            // Preserve the exact previous block lock. Mixed evidence is
            // not a valid-round proof and cannot unlock or commit a block.
        }
        _ => return Err(E::Order),
    }
    Ok(state)
}

fn blackchpok_phase_record(scope: [u8;48], prior: BlackChpokPhaseLockHead,
    action: BlackChpokPhaseAction<'_>) -> Result<Vec<u8>, BlackChpokPhaseLockError> {
    use BlackChpokPhaseAction as A;
    use BlackChpokPhaseLockError as E;
    let (tag, valid, proposal, proof, signature): (u8, Option<u64>, &[u8], &[u8], &[u8]) = match action {
        A::PrevoteNil => (0, None, &[], &[], &[]),
        A::PrevoteBlock { proposal, valid_round, proof, proposer_signature } =>
            (1, valid_round, proposal, proof, proposer_signature),
        A::PrecommitNil => (2, None, &[], &[], &[]),
        A::PrecommitBlock { proof } => (3, None, &[], proof, &[]),
        A::AdvanceNil { proof } => (4, None, &[], proof, &[]),
        A::AdvanceMixed { proof } => (5, None, &[], proof, &[]),
    };
    if valid == Some(u64::MAX) { return Err(E::InvalidProof); }
    if proposal.len() > BLACKCHPOK_BLOCK_MAX_BYTES || proof.len() > BLACKCHPOK_PHASE_PROOF_MAX {
        return Err(E::Capacity);
    }
    let mut bytes = Vec::with_capacity(BLACKCHPOK_PHASE_LOCK_HEADER + proposal.len() + proof.len() + signature.len());
    bytes.extend_from_slice(BLACKCHPOK_PHASE_LOCK_DOMAIN);
    bytes.extend_from_slice(&scope);
    bytes.extend_from_slice(&prior.digest);
    bytes.push(tag);
    bytes.extend_from_slice(&valid.unwrap_or(u64::MAX).to_be_bytes());
    bytes.extend_from_slice(&(proposal.len() as u32).to_be_bytes());
    bytes.extend_from_slice(&(proof.len() as u32).to_be_bytes());
    bytes.extend_from_slice(proposal);
    bytes.extend_from_slice(proof);
    bytes.extend_from_slice(signature);
    Ok(bytes)
}

fn blackchpok_phase_decode(scope: [u8;48], prior: BlackChpokPhaseLockHead, bytes: &[u8])
    -> Result<BlackChpokPhaseAction<'_>, BlackChpokPhaseLockError> {
    use BlackChpokPhaseAction as A;
    use BlackChpokPhaseLockError as E;
    if bytes.len() < BLACKCHPOK_PHASE_LOCK_HEADER || bytes.len() > BLACKCHPOK_PHASE_LOCK_MAX_BYTES {
        return Err(E::Layout);
    }
    let offset = BLACKCHPOK_PHASE_LOCK_DOMAIN.len();
    if !bytes.starts_with(BLACKCHPOK_PHASE_LOCK_DOMAIN)
        || bytes[offset..offset+48] != scope || bytes[offset+48..offset+96] != prior.digest {
        return Err(E::Scope);
    }
    let raw = &bytes[offset+96..];
    let tag = raw[0];
    let round = u64::from_be_bytes(raw[1..9].try_into().map_err(|_| E::Layout)?);
    let valid_round = (round != u64::MAX).then_some(round);
    let p = u32::from_be_bytes(raw[9..13].try_into().map_err(|_| E::Layout)?) as usize;
    let c = u32::from_be_bytes(raw[13..17].try_into().map_err(|_| E::Layout)?) as usize;
    if p > BLACKCHPOK_BLOCK_MAX_BYTES || c > BLACKCHPOK_PHASE_PROOF_MAX { return Err(E::Capacity); }
    let payload = &raw[17..];
    if payload.len() < p+c { return Err(E::Layout); }
    let proposal = &payload[..p];
    let proof = &payload[p..p+c];
    let signature = &payload[p+c..];
    match tag {
        0 if payload.is_empty() && valid_round.is_none() => Ok(A::PrevoteNil),
        1 if p > 0 => Ok(A::PrevoteBlock { proposal, valid_round, proof,
            proposer_signature: signature.try_into().map_err(|_| E::Layout)? }),
        2 if payload.is_empty() && valid_round.is_none() => Ok(A::PrecommitNil),
        3 if p == 0 && c > 0 && signature.is_empty() && valid_round.is_none() => Ok(A::PrecommitBlock { proof }),
        4 if p == 0 && c > 0 && signature.is_empty() && valid_round.is_none() => Ok(A::AdvanceNil { proof }),
        5 if p == 0 && c > 0 && signature.is_empty() && valid_round.is_none() => Ok(A::AdvanceMixed { proof }),
        _ => Err(E::Layout),
    }
}

impl<'a> BlackChpokPhaseLock<'a> {
    pub fn blackchpok_initial(blocks: &BlackChpokReviewBlocks, index: u16)
        -> Result<BlackChpokPhaseLockHead, BlackChpokPhaseLockError> {
        Ok(BlackChpokPhaseLockHead { revision: 0, digest: blackchpok_phase_scope(blocks, index)? })
    }

    /// The independently retained exact head is required, including for
    /// an empty root. Do not choose latest or adopt unconfirmed suffixes.
    /// Replay all proposer and quorum evidence, not merely resulting state.
    pub fn blackchpok_claim(root: &Path, blocks: &'a BlackChpokReviewBlocks, index: u16,
        expected: BlackChpokPhaseLockHead) -> Result<Self, BlackChpokPhaseLockError> {
        use BlackChpokPhaseLockError as E;
        if expected.revision > BLACKCHPOK_PHASE_LOCK_MAX_RECORDS { return Err(E::Capacity); }
        let mut head = Self::blackchpok_initial(blocks, index)?;
        let scope = head.digest;
        let lease = BlackChpokStorageLease::blackchpok_claim(root).map_err(|e| E::Io(e.kind()))?;
        let count = blackchpok_candidate_count(&lease.root, BLACKCHPOK_PHASE_LOCK_MAX_RECORDS).map_err(E::Directory)?;
        if count != expected.revision { return Err(E::AnchorMismatch); }
        let mut state = blackchpok_phase_initial_state();
        for revision in 1..=count {
            let bytes = blackchpok_read_candidate_bounded(&lease.root, revision, BLACKCHPOK_PHASE_LOCK_MAX_BYTES)
                .map_err(E::Storage)?;
            let action = blackchpok_phase_decode(scope, head, &bytes)?;
            state = blackchpok_phase_transition(blocks, state, action)?;
            head = BlackChpokPhaseLockHead { revision, digest: blackchpok_phase_hash(&bytes) };
        }
        if head != expected { return Err(E::AnchorMismatch); }
        Ok(Self { lease, blocks, index, scope, head, state, poisoned: false })
    }

    pub fn blackchpok_latest(&self) -> Result<(BlackChpokPhaseLockHead, BlackChpokPhaseLockState), BlackChpokPhaseLockError> {
        if self.poisoned { Err(BlackChpokPhaseLockError::Poisoned) } else { Ok((self.head, self.state)) }
    }

    /// Every transition is a new create-only reservation. No automatic
    /// unlock or retry after an uncertain storage result. Returned head is
    /// candidate evidence until independently retained by the trusted host.
    pub fn blackchpok_reserve(&mut self, confirmed: BlackChpokPhaseLockHead,
        action: BlackChpokPhaseAction<'_>) -> Result<BlackChpokPhaseLockReceipt, BlackChpokPhaseLockError> {
        use BlackChpokPhaseLockError as E;
        let (head, state) = self.blackchpok_latest()?;
        if head != confirmed { return Err(E::AnchorMismatch); }
        if head.revision >= BLACKCHPOK_PHASE_LOCK_MAX_RECORDS { return Err(E::Capacity); }
        let bytes = blackchpok_phase_record(self.scope, head, action)?;
        let candidate = blackchpok_phase_transition(self.blocks, state, blackchpok_phase_decode(self.scope, head, &bytes)?)?;
        let next = BlackChpokPhaseLockHead { revision: head.revision+1, digest: blackchpok_phase_hash(&bytes) };
        let sync = match blackchpok_store_candidate(&self.lease.root, next.revision, &bytes) {
            Ok(sync) => sync,
            Err(error) => { self.poisoned = true; return Err(E::Storage(error)); }
        };
        self.state = candidate;
        self.head = next;
        Ok(BlackChpokPhaseLockReceipt { head: next, sync })
    }

    /// Sign only the latest exact externally confirmed reservation.
    /// Repeated calls can sign only the identical message; after advancing
    /// the previous reservation is inaccessible. The external host must
    /// enforce unique custody and independent monotonic head retention.
    pub fn blackchpok_sign_reserved(&self, confirmed: BlackChpokPhaseLockHead,
        signer: impl FnOnce(&[u8]) -> Result<[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES], ()>)
        -> Result<BlackChpokCommitVote, BlackChpokPhaseLockError> {
        use BlackChpokPhaseLockError as E;
        let (head, state) = self.blackchpok_latest()?;
        if confirmed != head { return Err(E::AnchorMismatch); }
        let (phase, value) = state.reserved.ok_or(E::Order)?;
        let context = BlackChpokPhaseContext::blackchpok_new(self.blocks, state.round, phase).map_err(E::Phase)?;
        let message = context.blackchpok_message(value).map_err(E::Phase)?;
        let signature = signer(&message).map_err(|_| E::SignerRejected)?;
        let member = self.blocks.blackchpok_set().blackchpok_member(self.index).map_err(|_| E::Scope)?;
        blackchpok_verify_mldsa65(&member.public, &message, &signature).map_err(|_| E::SignerRejected)?;
        Ok(BlackChpokCommitVote { index: self.index, signature })
    }
}
