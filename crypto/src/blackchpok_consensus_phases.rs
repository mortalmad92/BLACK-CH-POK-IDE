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
const BLACKCHPOK_MIXED_DOMAIN: &[u8] = b"BLACKCHPOK:CONSENSUS:MIXED-PRECOMMIT:v1\0";
const BLACKCHPOK_MIXED_HEADER: usize = BLACKCHPOK_MIXED_DOMAIN.len() + BLACKCHPOK_PHASE_MESSAGE_BYTES + 2;
const BLACKCHPOK_MIXED_ENTRY: usize = 2 + 1 + 48 + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;
pub const BLACKCHPOK_MIXED_PRECOMMIT_MAX_BYTES: usize =
    BLACKCHPOK_MIXED_HEADER + BLACKCHPOK_MAX_VALIDATORS * BLACKCHPOK_MIXED_ENTRY;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokVotePhase { Prevote, Precommit }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokPhaseValue { Nil, Block([u8;48]) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokPhaseError {
    Capacity,
    InvalidValue,
    Quorum(BlackChpokQuorumError),
    InvalidMixedProof,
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

    /// Distinct, authenticated precommits for the exact current context.
    /// This is evidence to allow a conservative round advance after the
    /// host's timeout, never a block certificate or proof that no block
    /// certificate exists elsewhere. No single value may reach quorum
    /// within this proof; use the existing homogeneous path otherwise.
    pub fn blackchpok_verify_mixed_precommits(&self, bytes: &[u8])
        -> Result<usize, BlackChpokPhaseError> {
        use BlackChpokPhaseError as E;
        use BlackChpokQuorumError as Q;
        if self.phase != BlackChpokVotePhase::Precommit { return Err(E::InvalidMixedProof); }
        if bytes.len() > BLACKCHPOK_MIXED_PRECOMMIT_MAX_BYTES { return Err(E::Capacity); }
        if bytes.len() < BLACKCHPOK_MIXED_HEADER || !bytes.starts_with(BLACKCHPOK_MIXED_DOMAIN) {
            return Err(E::Quorum(Q::Framing));
        }
        let offset = BLACKCHPOK_MIXED_DOMAIN.len();
        let scope = self.blackchpok_message(BlackChpokPhaseValue::Nil)?;
        if bytes[offset..offset+BLACKCHPOK_PHASE_MESSAGE_BYTES] != scope {
            return Err(E::Quorum(Q::ScopeMismatch));
        }
        let count = u16::from_be_bytes(bytes[BLACKCHPOK_MIXED_HEADER-2..BLACKCHPOK_MIXED_HEADER]
            .try_into().map_err(|_| E::Quorum(Q::Framing))?) as usize;
        if count > self.set.blackchpok_member_count() { return Err(E::Capacity); }
        if count < self.set.blackchpok_required_votes() { return Err(E::Quorum(Q::InsufficientVotes)); }
        if bytes.len() != BLACKCHPOK_MIXED_HEADER + count * BLACKCHPOK_MIXED_ENTRY {
            return Err(E::Quorum(Q::Framing));
        }
        let mut entries = Vec::with_capacity(count);
        let mut previous = None;
        // Complete bounded structural preflight before expensive signatures.
        for raw in bytes[BLACKCHPOK_MIXED_HEADER..].chunks_exact(BLACKCHPOK_MIXED_ENTRY) {
            let index = u16::from_be_bytes(raw[..2].try_into().map_err(|_| E::Quorum(Q::Framing))?);
            if previous.is_some_and(|prior| prior >= index) { return Err(E::Quorum(Q::InvalidSignerOrder)); }
            self.set.blackchpok_member(index).map_err(E::Quorum)?;
            let block: [u8;48] = raw[3..51].try_into().map_err(|_| E::Quorum(Q::Framing))?;
            let value = match raw[2] {
                0 if block == [0;48] => BlackChpokPhaseValue::Nil,
                1 if block != [0;48] && block != self.parent.block => BlackChpokPhaseValue::Block(block),
                _ => return Err(E::InvalidValue),
            };
            let signature: &[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES] = raw[51..]
                .try_into().map_err(|_| E::Quorum(Q::Framing))?;
            entries.push((index, value, signature));
            previous = Some(index);
        }
        if entries.iter().any(|entry| entries.iter().filter(|other| other.1 == entry.1).count()
            >= self.set.blackchpok_required_votes()) { return Err(E::InvalidMixedProof); }
        for (index, value, signature) in entries {
            let member = self.set.blackchpok_member(index).map_err(E::Quorum)?;
            blackchpok_verify_mldsa65(&member.public, &self.blackchpok_message(value)?, signature)
                .map_err(|_| E::Quorum(Q::SignatureRejected { index }))?;
        }
        Ok(count)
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

    /// Encode a bounded canonical set of already authenticated distinct
    /// precommits. The recipient independently verifies each signature.
    pub fn blackchpok_mixed_precommits(&self) -> Result<Vec<u8>, BlackChpokPhaseError> {
        use BlackChpokPhaseError as E;
        if self.context.phase != BlackChpokVotePhase::Precommit { return Err(E::InvalidMixedProof); }
        let count = self.votes.iter().flatten().count();
        let required = self.context.set.blackchpok_required_votes();
        if count < required { return Err(E::Quorum(BlackChpokQuorumError::InsufficientVotes)); }
        if self.votes.iter().flatten().any(|entry| self.blackchpok_count(entry.value) >= required) {
            return Err(E::InvalidMixedProof);
        }
        let mut bytes = Vec::with_capacity(BLACKCHPOK_MIXED_HEADER + count * BLACKCHPOK_MIXED_ENTRY);
        bytes.extend_from_slice(BLACKCHPOK_MIXED_DOMAIN);
        bytes.extend_from_slice(&self.context.blackchpok_message(BlackChpokPhaseValue::Nil)?);
        bytes.extend_from_slice(&(count as u16).to_be_bytes());
        for entry in self.votes.iter().flatten() {
            bytes.extend_from_slice(&entry.vote.index.to_be_bytes());
            let (tag, block) = match entry.value {
                BlackChpokPhaseValue::Nil => (0, [0;48]),
                BlackChpokPhaseValue::Block(block) => (1, block),
            };
            bytes.push(tag);
            bytes.extend_from_slice(&block);
            bytes.extend_from_slice(&entry.vote.signature);
        }
        Ok(bytes)
    }
}

/// BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-PHASE-INGRESS; STATE=IMPLEMENTED_UNVERIFIED
/// Fixed-width vote envelope, separate from certificates and transport.
/// The signature covers the existing exact phase transcript. The index
/// selects a pinned verification key; it does not establish session identity.
use blackchpok_chain_core::blackchpok_adaptive_shield::{
    BlackChpokAdaptiveShield, BlackChpokShieldError, BlackChpokShieldLimits,
    BlackChpokShieldSession,
};

const BLACKCHPOK_PHASE_FRAME_DOMAIN: &[u8] = b"BLACKCHPOK:CONSENSUS:PHASE-FRAME:v1\0";
pub const BLACKCHPOK_PHASE_FRAME_BYTES: usize = BLACKCHPOK_PHASE_FRAME_DOMAIN.len()
    + BLACKCHPOK_PHASE_MESSAGE_BYTES + 2 + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokPhaseIngressError {
    Shield(BlackChpokShieldError),
    Phase(BlackChpokPhaseError),
    Framing,
    Scope,
}

/// Encode an existing vote, without signing or granting authority.
pub fn blackchpok_phase_frame(context: &BlackChpokPhaseContext<'_>, value: BlackChpokPhaseValue,
    vote: &BlackChpokCommitVote) -> Result<Vec<u8>, BlackChpokPhaseIngressError> {
    use BlackChpokPhaseIngressError as E;
    context.set.blackchpok_member(vote.index)
        .map_err(|error| E::Phase(BlackChpokPhaseError::Quorum(error)))?;
    let message = context.blackchpok_message(value).map_err(E::Phase)?;
    let mut bytes = Vec::with_capacity(BLACKCHPOK_PHASE_FRAME_BYTES);
    bytes.extend_from_slice(BLACKCHPOK_PHASE_FRAME_DOMAIN);
    bytes.extend_from_slice(&message);
    bytes.extend_from_slice(&vote.index.to_be_bytes());
    bytes.extend_from_slice(&vote.signature);
    Ok(bytes)
}

/// Exactly two bounded collectors for one independently selected round.
/// Packets cannot allocate new round contexts or change the parent.
pub struct BlackChpokPhaseInbox<'a> {
    prevotes: BlackChpokPhaseVotes<'a>,
    precommits: BlackChpokPhaseVotes<'a>,
}

impl<'a> BlackChpokPhaseInbox<'a> {
    pub fn blackchpok_new(blocks: &'a BlackChpokReviewBlocks, round: u64)
        -> Result<Self, BlackChpokPhaseError> {
        Ok(Self {
            prevotes: BlackChpokPhaseVotes::blackchpok_new(
                BlackChpokPhaseContext::blackchpok_new(blocks, round, BlackChpokVotePhase::Prevote)?),
            precommits: BlackChpokPhaseVotes::blackchpok_new(
                BlackChpokPhaseContext::blackchpok_new(blocks, round, BlackChpokVotePhase::Precommit)?),
        })
    }

    fn blackchpok_accept_frame(&mut self, bytes: &[u8])
        -> Result<BlackChpokPhaseObservation, BlackChpokPhaseIngressError> {
        use BlackChpokPhaseIngressError as E;
        if bytes.len() != BLACKCHPOK_PHASE_FRAME_BYTES
            || !bytes.starts_with(BLACKCHPOK_PHASE_FRAME_DOMAIN) { return Err(E::Framing); }
        let offset = BLACKCHPOK_PHASE_FRAME_DOMAIN.len();
        let end = offset + BLACKCHPOK_PHASE_MESSAGE_BYTES;
        let message = &bytes[offset..end];
        let block: [u8;48] = message[message.len()-48..].try_into().map_err(|_| E::Framing)?;
        let value = match message[message.len()-49] {
            0 if block == [0;48] => BlackChpokPhaseValue::Nil,
            1 if block != [0;48] => BlackChpokPhaseValue::Block(block),
            _ => return Err(E::Framing),
        };
        let collector = match message[message.len()-50] {
            1 => &mut self.prevotes,
            2 => &mut self.precommits,
            _ => return Err(E::Framing),
        };
        // Reject stale/future/foreign or noncanonical scopes before crypto.
        if collector.context.blackchpok_message(value).map_err(E::Phase)?.as_slice() != message {
            return Err(E::Scope);
        }
        let index = u16::from_be_bytes(bytes[end..end+2].try_into().map_err(|_| E::Framing)?);
        let signature = bytes[end+2..].try_into().map_err(|_| E::Framing)?;
        collector.blackchpok_submit(value, BlackChpokCommitVote { index, signature }).map_err(E::Phase)
    }

    pub fn blackchpok_count(&self, phase: BlackChpokVotePhase, value: BlackChpokPhaseValue) -> usize {
        match phase {
            BlackChpokVotePhase::Prevote => self.prevotes.blackchpok_count(value),
            BlackChpokVotePhase::Precommit => self.precommits.blackchpok_count(value),
        }
    }

    pub fn blackchpok_certificate(&self, phase: BlackChpokVotePhase, value: BlackChpokPhaseValue)
        -> Result<Vec<u8>, BlackChpokPhaseError> {
        match phase {
            BlackChpokVotePhase::Prevote => self.prevotes.blackchpok_certificate(value),
            BlackChpokVotePhase::Precommit => self.precommits.blackchpok_certificate(value),
        }
    }

    pub fn blackchpok_mixed_precommits(&self) -> Result<Vec<u8>, BlackChpokPhaseError> {
        self.precommits.blackchpok_mixed_precommits()
    }
}

/// One capacity-reserved consensus vote lane. Keep this instance across
/// parent and round changes; replacing the inbox must not reset budgets.
/// Trusted transport supplies authenticated session handles and monotonic
/// time. Relay session and validator index are deliberately independent.
/// Charge every frame, including exact replays, before parsing/verification.
/// The transport must enforce the fixed frame length before allocation.
pub struct BlackChpokPhaseIngress {
    shield: BlackChpokAdaptiveShield,
}

impl BlackChpokPhaseIngress {
    pub fn blackchpok_new(mut limits: BlackChpokShieldLimits, now_ms: u64)
        -> Result<Self, BlackChpokPhaseIngressError> {
        use BlackChpokPhaseIngressError as E;
        if limits.frame_bytes < BLACKCHPOK_PHASE_FRAME_BYTES {
            return Err(E::Shield(BlackChpokShieldError::InvalidLimits));
        }
        // This lane accepts only fixed-size vote frames, never certificates.
        limits.frame_bytes = BLACKCHPOK_PHASE_FRAME_BYTES;
        Ok(Self { shield: BlackChpokAdaptiveShield::blackchpok_new(limits, now_ms).map_err(E::Shield)? })
    }

    pub fn blackchpok_register(&mut self, session: BlackChpokShieldSession, now_ms: u64)
        -> Result<(), BlackChpokPhaseIngressError> {
        self.shield.blackchpok_register(session, now_ms).map_err(BlackChpokPhaseIngressError::Shield)
    }

    pub fn blackchpok_unregister(&mut self, session: BlackChpokShieldSession) -> bool {
        self.shield.blackchpok_unregister(session)
    }

    pub fn blackchpok_session_count(&self) -> usize { self.shield.blackchpok_session_count() }

    pub fn blackchpok_submit(&mut self, inbox: &mut BlackChpokPhaseInbox<'_>,
        session: BlackChpokShieldSession, bytes: &[u8], now_ms: u64)
        -> Result<BlackChpokPhaseObservation, BlackChpokPhaseIngressError> {
        self.shield.blackchpok_check_frame(session, bytes.len(), now_ms)
            .map_err(BlackChpokPhaseIngressError::Shield)?;
        // Opaque crypto failures and stale votes are not grounds for
        // attributing an attack to the relaying session or validator.
        inbox.blackchpok_accept_frame(bytes)
    }
}

/// BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-PHASE-STREAM-INGRESS; STATE=IMPLEMENTED_UNVERIFIED
/// Incremental fixed-frame reception for an already authenticated transport.
/// No socket, handshake, encryption, untrusted session allocation or signing.
/// All deadlines are absolute trusted monotonic milliseconds, not packet data.
pub const BLACKCHPOK_PHASE_STREAM_MAX_PENDING: usize = 128;
pub const BLACKCHPOK_PHASE_STREAM_MAX_TIMEOUT_MS: u64 = 30_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokPhaseStreamError {
    Ingress(BlackChpokPhaseIngressError),
    InvalidLimits,
    ClockRegressed,
    DeadlineOverflow,
    Capacity,
    Busy,
    NoPendingFrame,
    Expired,
    InvalidChunk,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokPhaseStreamProgress {
    Pending { remaining: usize },
    Complete(BlackChpokPhaseObservation),
}

struct BlackChpokPendingPhaseFrame {
    bytes: Vec<u8>,
    deadline_ms: u64,
}

/// Own one shared vote lane across rounds and connections. Charge a frame
/// before allocating its fixed-size buffer; at most one frame per session
/// and at most the configured number across all sessions. The trusted host
/// must call expire at the next deadline and close returned connections.
/// On framing/timeout failure, close the stream; never scan for a new magic
/// value in attacker-controlled bytes. No background worker or disk writes.
/// The host must use unique session handles and bounded transport reads;
/// this layer cannot constrain buffers allocated by an upstream transport.
pub struct BlackChpokPhaseStreamIngress {
    ingress: BlackChpokPhaseIngress,
    pending: std::collections::BTreeMap<BlackChpokShieldSession, BlackChpokPendingPhaseFrame>,
    pending_limit: usize,
    timeout_ms: u64,
    last_ms: u64,
}

impl BlackChpokPhaseStreamIngress {
    pub fn blackchpok_new(limits: BlackChpokShieldLimits, pending_limit: usize,
        timeout_ms: u64, now_ms: u64) -> Result<Self, BlackChpokPhaseStreamError> {
        use BlackChpokPhaseStreamError as E;
        if pending_limit == 0 || pending_limit > BLACKCHPOK_PHASE_STREAM_MAX_PENDING
            || pending_limit > limits.sessions as usize || timeout_ms == 0
            || timeout_ms > BLACKCHPOK_PHASE_STREAM_MAX_TIMEOUT_MS {
            return Err(E::InvalidLimits);
        }
        Ok(Self { ingress: BlackChpokPhaseIngress::blackchpok_new(limits, now_ms).map_err(E::Ingress)?,
            pending: std::collections::BTreeMap::new(), pending_limit, timeout_ms, last_ms: now_ms })
    }

    fn blackchpok_clock(&mut self, now_ms: u64) -> Result<(), BlackChpokPhaseStreamError> {
        if now_ms < self.last_ms { return Err(BlackChpokPhaseStreamError::ClockRegressed); }
        self.last_ms = now_ms;
        Ok(())
    }

    /// Only after transport authentication; never from a claimed signer ID.
    pub fn blackchpok_register(&mut self, session: BlackChpokShieldSession, now_ms: u64)
        -> Result<(), BlackChpokPhaseStreamError> {
        self.blackchpok_clock(now_ms)?;
        self.ingress.blackchpok_register(session, now_ms).map_err(BlackChpokPhaseStreamError::Ingress)
    }

    /// Close/cancel the connection, retaining the shared global work budget.
    pub fn blackchpok_unregister(&mut self, session: BlackChpokShieldSession) -> bool {
        self.pending.remove(&session);
        self.ingress.blackchpok_unregister(session)
    }

    pub fn blackchpok_pending_count(&self) -> usize { self.pending.len() }

    pub fn blackchpok_next_deadline(&self) -> Option<u64> {
        self.pending.values().map(|frame| frame.deadline_ms).min()
    }

    pub(crate) fn blackchpok_session_deadline(&self, session: BlackChpokShieldSession) -> Option<u64> {
        self.pending.get(&session).map(|frame| frame.deadline_ms)
    }

    /// Called by the host's event loop even when no new bytes arrive.
    /// Expiry is inclusive and never extended by a fragment. Return bounded
    /// session handles for transport closure; also unregister them here.
    pub fn blackchpok_expire(&mut self, now_ms: u64)
        -> Result<Vec<BlackChpokShieldSession>, BlackChpokPhaseStreamError> {
        self.blackchpok_clock(now_ms)?;
        let expired: Vec<_> = self.pending.iter()
            .filter(|(_, frame)| now_ms >= frame.deadline_ms).map(|(session, _)| *session).collect();
        for session in &expired { self.blackchpok_unregister(*session); }
        Ok(expired)
    }

    /// Preflight an entire declared vote frame before the host reads its
    /// body. No allocation for unknown sessions, bad lengths, or denied
    /// quotas. A capacity refusal consumes the attempted frame's quota but
    /// creates no pending buffer. The host must close a refused stream or
    /// safely discard its already framed body at the transport boundary.
    pub fn blackchpok_begin(&mut self, session: BlackChpokShieldSession, declared: usize,
        now_ms: u64) -> Result<(), BlackChpokPhaseStreamError> {
        use BlackChpokPhaseStreamError as E;
        self.blackchpok_clock(now_ms)?;
        if self.pending.contains_key(&session) { return Err(E::Busy); }
        let deadline_ms = now_ms.checked_add(self.timeout_ms).ok_or(E::DeadlineOverflow)?;
        self.ingress.shield.blackchpok_check_frame(session, declared, now_ms)
            .map_err(|error| E::Ingress(BlackChpokPhaseIngressError::Shield(error)))?;
        if declared != BLACKCHPOK_PHASE_FRAME_BYTES {
            return Err(E::Ingress(BlackChpokPhaseIngressError::Framing));
        }
        if self.pending.len() >= self.pending_limit { return Err(E::Capacity); }
        self.pending.insert(session, BlackChpokPendingPhaseFrame {
            bytes: Vec::with_capacity(BLACKCHPOK_PHASE_FRAME_BYTES), deadline_ms });
        Ok(())
    }

    /// Supply a nonempty fragment containing only bytes of this frame.
    /// Return remaining byte count, or dispatch exactly once after completion.
    /// Overrun/empty fragments and deadline violations close the local
    /// session; a complete but invalid vote is rejected by the normal
    /// inbox checks without blaming the claimed validator or relay.
    pub fn blackchpok_push(&mut self, inbox: &mut BlackChpokPhaseInbox<'_>,
        session: BlackChpokShieldSession, chunk: &[u8], now_ms: u64)
        -> Result<BlackChpokPhaseStreamProgress, BlackChpokPhaseStreamError> {
        use BlackChpokPhaseStreamError as E;
        self.blackchpok_clock(now_ms)?;
        let frame = self.pending.get_mut(&session).ok_or(E::NoPendingFrame)?;
        if now_ms >= frame.deadline_ms {
            self.blackchpok_unregister(session);
            return Err(E::Expired);
        }
        let remaining = BLACKCHPOK_PHASE_FRAME_BYTES - frame.bytes.len();
        if chunk.is_empty() || chunk.len() > remaining {
            self.blackchpok_unregister(session);
            return Err(E::InvalidChunk);
        }
        frame.bytes.extend_from_slice(chunk);
        let remaining = remaining - chunk.len();
        if remaining != 0 { return Ok(BlackChpokPhaseStreamProgress::Pending { remaining }); }
        let frame = self.pending.remove(&session).ok_or(E::NoPendingFrame)?;
        // Already quota-charged at begin. Do not charge twice and do not
        // bypass the current inbox's independent parent/round/signature checks.
        let observation = inbox.blackchpok_accept_frame(&frame.bytes).map_err(E::Ingress)?;
        Ok(BlackChpokPhaseStreamProgress::Complete(observation))
    }
}
