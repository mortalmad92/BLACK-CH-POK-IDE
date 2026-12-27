//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-REVIEW-BLOCK; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded canonical block evaluation and quorum-bound isolated accounting.
//! INVARIANT: rejected block cannot change the current candidate ledger or head.
//! BOUNDARY: review-only, volatile, fixed trusted membership and explicit genesis;
//! no signing, live finality, network or production native issuance authority.
//! HANDOFF: docs/blackchpok_handoff.md

use aws_lc_rs::digest::{Context, digest, SHA384};
use blackchpok_chain_core::{
    BlackChpokAccountId, BlackChpokLedger, BlackChpokLedgerError, BlackChpokLedgerLimits, BlackChpokNetworkId,
    blackchpok_chain_admission::{BlackChpokReviewAdmission, BlackChpokAdmissionError,
        BLACKCHPOK_SIGNED_REVIEW_MAX_BYTES, BlackChpokApprovalPin, BlackChpokRecoveryPin, BlackChpokTreasuryPolicy, BlackChpokEconomicReview, BlackChpokFeePolicy, BlackChpokFeeReview},
};
use crate::{
    blackchpok_chain_crypto::BlackChpokMldsa65Verifier,
    blackchpok_consensus_quorum::{BlackChpokValidatorSet, BlackChpokCommitStatement,
        BlackChpokQuorumError},
    blackchpok_wal_anchor::BlackChpokAnchorPin,
};

pub const BLACKCHPOK_BLOCK_DOMAIN: &[u8] = b"BLACKCHPOK:CHAIN:REVIEW-BLOCK:v1\0";
pub const BLACKCHPOK_BLOCK_MAX_RECORDS: usize = 128;
const BLACKCHPOK_BLOCK_HEADER_BYTES: usize = BLACKCHPOK_BLOCK_DOMAIN.len() + 32 + 48 + 8 + 48 + 48 + 48 + 2;
pub const BLACKCHPOK_BLOCK_MAX_BYTES: usize = BLACKCHPOK_BLOCK_HEADER_BYTES
    + BLACKCHPOK_BLOCK_MAX_RECORDS * (2 + BLACKCHPOK_SIGNED_REVIEW_MAX_BYTES);
const BLACKCHPOK_BLOCK_MAX_ASSETS: u32 = 4096;
const BLACKCHPOK_BLOCK_MAX_BALANCES: u32 = 16384;
const BLACKCHPOK_BLOCK_MAX_ACTORS: u32 = 4096;

type BlackChpokAdmission = BlackChpokReviewAdmission<BlackChpokMldsa65Verifier>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokBlockHead {
    pub height: u64,
    pub block: [u8;48],
    pub state: [u8;48],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokBlockError {
    Scope,
    Capacity,
    Framing,
    StateMismatch,
    Admission(BlackChpokAdmissionError),
    Record { index: u16, error: BlackChpokAdmissionError },
    Audit(BlackChpokLedgerError),
    Quorum(BlackChpokQuorumError),
}

/// Owns a volatile isolated review ledger, not the durable/live chain.
/// Fixed membership and account pins for the entire evaluation. No raw
/// mutable ledger accessor or installation of external candidate state.
pub struct BlackChpokReviewBlocks {
    network: BlackChpokNetworkId,
    set: BlackChpokValidatorSet,
    admission: BlackChpokAdmission,
    genesis: BlackChpokBlockHead,
    head: BlackChpokBlockHead,
}

fn blackchpok_state(admission: &BlackChpokAdmission) -> Result<[u8;48], BlackChpokBlockError> {
    let mut context = Context::new(&SHA384);
    admission.blackchpok_visit_review_state(|bytes| context.update(bytes))
        .map_err(BlackChpokBlockError::Audit)?;
    let mut result = [0;48];
    result.copy_from_slice(context.finish().as_ref());
    Ok(result)
}

fn blackchpok_block_digest(bytes: &[u8]) -> [u8;48] {
    let mut result = [0;48];
    result.copy_from_slice(digest(&SHA384, bytes).as_ref());
    result
}

fn blackchpok_take<'a>(rest: &mut &'a [u8], count: usize) -> Result<&'a [u8], BlackChpokBlockError> {
    if count > rest.len() { return Err(BlackChpokBlockError::Framing); }
    let (part, tail) = rest.split_at(count);
    *rest = tail;
    Ok(part)
}

impl BlackChpokReviewBlocks {
    pub fn blackchpok_new(network: BlackChpokNetworkId, decimals: u8,
        limits: BlackChpokLedgerLimits, pins: &[BlackChpokAnchorPin],
        set: BlackChpokValidatorSet, genesis_parent: [u8;48])
        -> Result<Self, BlackChpokBlockError> {
        use BlackChpokBlockError as E;
        if set.blackchpok_network() != network || genesis_parent == [0;48] { return Err(E::Scope); }
        if limits.assets > BLACKCHPOK_BLOCK_MAX_ASSETS || limits.balances > BLACKCHPOK_BLOCK_MAX_BALANCES
            || limits.actors > BLACKCHPOK_BLOCK_MAX_ACTORS || pins.len() > BLACKCHPOK_BLOCK_MAX_ACTORS as usize {
            return Err(E::Capacity);
        }
        let admission = BlackChpokReviewAdmission::blackchpok_new(network, decimals, limits,
            pins, BlackChpokMldsa65Verifier).map_err(E::Admission)?;
        let state = blackchpok_state(&admission)?;
        let genesis = BlackChpokBlockHead { height: 0, block: genesis_parent, state };
        Ok(Self { network, set, admission, genesis, head: genesis })
    }

    /// Explicit synthetic protected genesis. Historical constructors remain
    /// review-only; this mode cannot accept their single-signature frames.
    pub fn blackchpok_new_protected(network: BlackChpokNetworkId, decimals: u8,
        limits: BlackChpokLedgerLimits, scope: [u8;48], policies: &[BlackChpokApprovalPin],
        set: BlackChpokValidatorSet, genesis_parent: [u8;48])
        -> Result<Self, BlackChpokBlockError> {
        use BlackChpokBlockError as E;
        if set.blackchpok_network() != network || genesis_parent == [0;48] { return Err(E::Scope); }
        if limits.assets > BLACKCHPOK_BLOCK_MAX_ASSETS || limits.balances > BLACKCHPOK_BLOCK_MAX_BALANCES
            || limits.actors > BLACKCHPOK_BLOCK_MAX_ACTORS || policies.len() > BLACKCHPOK_BLOCK_MAX_ACTORS as usize {
            return Err(E::Capacity);
        }
        // Enforce role-key separation here as well as in native bootstrap.
        // A direct library caller cannot bypass the same trusted policy check.
        for index in 0..set.blackchpok_member_count() {
            let validator = set.blackchpok_member(index as u16).map_err(E::Quorum)?;
            if policies.iter().any(|policy| policy.primary == validator.public || policy.approval == validator.public) {
                return Err(E::Admission(BlackChpokAdmissionError::InvalidPins));
            }
        }
        let admission = BlackChpokReviewAdmission::blackchpok_new_protected(network, decimals, limits,
            scope, policies, BlackChpokMldsa65Verifier).map_err(E::Admission)?;
        let state = blackchpok_state(&admission)?;
        let genesis = BlackChpokBlockHead { height: 0, block: genesis_parent, state };
        Ok(Self { network, set, admission, genesis, head: genesis })
    }

    /// Explicit recoverable synthetic genesis. Reserve validator keys against
    /// wallet enrollment and every subsequent replacement. No legacy upgrade.
    pub fn blackchpok_new_recoverable(network: BlackChpokNetworkId, decimals: u8,
        limits: BlackChpokLedgerLimits, scope: [u8;48], policies: &[BlackChpokRecoveryPin],
        delay: u64, set: BlackChpokValidatorSet, genesis_parent: [u8;48])
        -> Result<Self, BlackChpokBlockError> {
        use BlackChpokBlockError as E;
        if set.blackchpok_network() != network || genesis_parent == [0;48] { return Err(E::Scope); }
        if limits.assets > BLACKCHPOK_BLOCK_MAX_ASSETS || limits.balances > BLACKCHPOK_BLOCK_MAX_BALANCES
            || limits.actors > BLACKCHPOK_BLOCK_MAX_ACTORS || policies.len() > BLACKCHPOK_BLOCK_MAX_ACTORS as usize {
            return Err(E::Capacity);
        }
        let mut reserved = Vec::with_capacity(set.blackchpok_member_count());
        for index in 0..set.blackchpok_member_count() {
            reserved.push(set.blackchpok_member(index as u16).map_err(E::Quorum)?.public);
        }
        let admission = BlackChpokReviewAdmission::blackchpok_new_recoverable(network, decimals, limits,
            scope, policies, delay, &reserved, BlackChpokMldsa65Verifier).map_err(E::Admission)?;
        let state = blackchpok_state(&admission)?;
        let genesis = BlackChpokBlockHead { height: 0, block: genesis_parent, state };
        Ok(Self { network, set, admission, genesis, head: genesis })
    }

    pub fn blackchpok_new_treasury(network: BlackChpokNetworkId, decimals: u8,
        limits: BlackChpokLedgerLimits, scope: [u8;48], policies: &[BlackChpokRecoveryPin],
        delay: u64, policy: BlackChpokTreasuryPolicy, allocations: &[(BlackChpokAccountId, u128)],
        set: BlackChpokValidatorSet, genesis_parent: [u8;48])
        -> Result<Self, BlackChpokBlockError> {
        Self::blackchpok_new_treasury_mode(network,decimals,limits,scope,policies,delay,policy,allocations,set,genesis_parent,false,None,false,None)
    }

    pub fn blackchpok_new_governed_treasury(network: BlackChpokNetworkId, decimals: u8,
        limits: BlackChpokLedgerLimits, scope: [u8;48], policies: &[BlackChpokRecoveryPin],
        delay: u64, policy: BlackChpokTreasuryPolicy, allocations: &[(BlackChpokAccountId, u128)],
        set: BlackChpokValidatorSet, genesis_parent: [u8;48])
        -> Result<Self, BlackChpokBlockError> {
        Self::blackchpok_new_treasury_mode(network,decimals,limits,scope,policies,delay,policy,allocations,set,genesis_parent,true,None,false,None)
    }

    pub fn blackchpok_new_fee_treasury(network: BlackChpokNetworkId, decimals: u8,
        limits: BlackChpokLedgerLimits, scope: [u8;48], policies: &[BlackChpokRecoveryPin],
        delay: u64, policy: BlackChpokTreasuryPolicy, allocations: &[(BlackChpokAccountId, u128)],
        set: BlackChpokValidatorSet, genesis_parent: [u8;48], fees: BlackChpokFeePolicy)
        -> Result<Self, BlackChpokBlockError> {
        Self::blackchpok_new_treasury_mode(network,decimals,limits,scope,policies,delay,policy,allocations,set,genesis_parent,true,Some(fees),false,None)
    }

    pub fn blackchpok_new_escrow_treasury(network:BlackChpokNetworkId,decimals:u8,limits:BlackChpokLedgerLimits,scope:[u8;48],policies:&[BlackChpokRecoveryPin],delay:u64,policy:BlackChpokTreasuryPolicy,allocations:&[(BlackChpokAccountId,u128)],set:BlackChpokValidatorSet,genesis_parent:[u8;48],fees:BlackChpokFeePolicy)->Result<Self,BlackChpokBlockError>{
        Self::blackchpok_new_treasury_mode(network,decimals,limits,scope,policies,delay,policy,allocations,set,genesis_parent,true,Some(fees),true,None)
    }
    pub fn blackchpok_new_settlement_treasury(network:BlackChpokNetworkId,decimals:u8,limits:BlackChpokLedgerLimits,scope:[u8;48],policies:&[BlackChpokRecoveryPin],delay:u64,policy:BlackChpokTreasuryPolicy,allocations:&[(BlackChpokAccountId,u128)],set:BlackChpokValidatorSet,genesis_parent:[u8;48],fees:BlackChpokFeePolicy,auditor:BlackChpokAccountId)->Result<Self,BlackChpokBlockError>{
        Self::blackchpok_new_treasury_mode(network,decimals,limits,scope,policies,delay,policy,allocations,set,genesis_parent,true,Some(fees),true,Some(auditor))
    }
    fn blackchpok_new_treasury_mode(network: BlackChpokNetworkId, decimals: u8,
        limits: BlackChpokLedgerLimits, scope: [u8;48], policies: &[BlackChpokRecoveryPin],
        delay: u64, policy: BlackChpokTreasuryPolicy, allocations: &[(BlackChpokAccountId, u128)],
        set: BlackChpokValidatorSet, genesis_parent: [u8;48], governed: bool, fees: Option<BlackChpokFeePolicy>, escrow:bool,auditor:Option<BlackChpokAccountId>)
        -> Result<Self, BlackChpokBlockError> {
        use BlackChpokBlockError as E;
        if set.blackchpok_network() != network || genesis_parent == [0;48] { return Err(E::Scope); }
        if limits.assets > BLACKCHPOK_BLOCK_MAX_ASSETS || limits.balances > BLACKCHPOK_BLOCK_MAX_BALANCES
            || limits.actors > BLACKCHPOK_BLOCK_MAX_ACTORS || policies.len() > BLACKCHPOK_BLOCK_MAX_ACTORS as usize {
            return Err(E::Capacity);
        }
        let mut reserved = Vec::with_capacity(set.blackchpok_member_count());
        for index in 0..set.blackchpok_member_count() {
            reserved.push(set.blackchpok_member(index as u16).map_err(E::Quorum)?.public);
        }
        let admission = if let Some(auditor)=auditor {
            BlackChpokReviewAdmission::blackchpok_new_settlement_treasury(network,decimals,limits,scope,policies,delay,&reserved,policy,allocations,fees.ok_or(E::Scope)?,auditor,BlackChpokMldsa65Verifier)
        } else if escrow {
            BlackChpokReviewAdmission::blackchpok_new_escrow_treasury(network,decimals,limits,scope,policies,delay,&reserved,policy,allocations,fees.ok_or(E::Scope)?,BlackChpokMldsa65Verifier)
        } else if let Some(fees) = fees {
            BlackChpokReviewAdmission::blackchpok_new_fee_treasury(network,decimals,limits,scope,policies,
                delay,&reserved,policy,allocations,fees,BlackChpokMldsa65Verifier)
        } else if governed {
            BlackChpokReviewAdmission::blackchpok_new_governed_treasury(network, decimals, limits,
                scope, policies, delay, &reserved, policy, allocations, BlackChpokMldsa65Verifier)
        } else {
            BlackChpokReviewAdmission::blackchpok_new_treasury(network, decimals, limits,
                scope, policies, delay, &reserved, policy, allocations, BlackChpokMldsa65Verifier)
        }.map_err(E::Admission)?;
        let state = blackchpok_state(&admission)?;
        let genesis = BlackChpokBlockHead { height: 0, block: genesis_parent, state };
        Ok(Self { network, set, admission, genesis, head: genesis })
    }

    pub fn blackchpok_fee_review(&self) -> Option<BlackChpokFeeReview> { self.admission.blackchpok_fee_review() }

    pub fn blackchpok_economic_review(&self) -> Option<BlackChpokEconomicReview> {
        self.admission.blackchpok_economic_review()
    }

    pub fn blackchpok_head(&self) -> BlackChpokBlockHead { self.head }

    pub(crate) fn blackchpok_genesis(&self) -> BlackChpokBlockHead { self.genesis }

    pub(crate) fn blackchpok_set(&self) -> &BlackChpokValidatorSet { &self.set }

    pub fn blackchpok_ledger(&self) -> &BlackChpokLedger { self.admission.blackchpok_ledger() }

    fn blackchpok_prefix(&self) -> Result<Vec<u8>, BlackChpokBlockError> {
        let height = self.head.height.checked_add(1).ok_or(BlackChpokBlockError::Capacity)?;
        let mut bytes = BLACKCHPOK_BLOCK_DOMAIN.to_vec();
        bytes.extend_from_slice(&self.network);
        bytes.extend_from_slice(&self.set.blackchpok_commitment());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&self.head.block);
        bytes.extend_from_slice(&self.head.state);
        Ok(bytes)
    }

    fn blackchpok_stage(&self, frames: &[&[u8]]) -> Result<(BlackChpokAdmission,[u8;48]), BlackChpokBlockError> {
        use BlackChpokBlockError as E;
        if frames.len() > BLACKCHPOK_BLOCK_MAX_RECORDS { return Err(E::Capacity); }
        let mut size = BLACKCHPOK_BLOCK_HEADER_BYTES;
        for frame in frames {
            if frame.is_empty() || frame.len() > self.admission.blackchpok_max_frame() { return Err(E::Framing); }
            size = size.checked_add(2 + frame.len()).ok_or(E::Capacity)?;
            if size > BLACKCHPOK_BLOCK_MAX_BYTES { return Err(E::Capacity); }
        }
        // One bounded isolated state copy per block, never per transaction.
        let mut candidate = self.admission.blackchpok_fork_review();
        let height = self.head.height.checked_add(1).ok_or(E::Capacity)?;
        candidate.blackchpok_begin_block(height).map_err(E::Admission)?;
        for (index, frame) in frames.iter().enumerate() {
            candidate.blackchpok_submit_block_frame(frame).map_err(|error| E::Record { index: index as u16, error })?;
        }
        let state = blackchpok_state(&candidate)?;
        Ok((candidate, state))
    }

    /// Build canonical review proposal bytes after checking every operation.
    /// No signatures from validators, no mutation or automatic signing.
    pub fn blackchpok_propose(&self, frames: &[&[u8]]) -> Result<Vec<u8>, BlackChpokBlockError> {
        let mut bytes = self.blackchpok_prefix()?;
        let (_, state) = self.blackchpok_stage(frames)?;
        bytes.extend_from_slice(&state);
        bytes.extend_from_slice(&(frames.len() as u16).to_be_bytes());
        for frame in frames {
            bytes.extend_from_slice(&(frame.len() as u16).to_be_bytes());
            bytes.extend_from_slice(frame);
        }
        Ok(bytes)
    }

    fn blackchpok_parse<'a>(&self, bytes: &'a [u8])
        -> Result<([u8;48], Vec<&'a [u8]>), BlackChpokBlockError> {
        use BlackChpokBlockError as E;
        if bytes.len() > BLACKCHPOK_BLOCK_MAX_BYTES { return Err(E::Capacity); }
        let prefix = self.blackchpok_prefix()?;
        let mut rest = bytes.strip_prefix(prefix.as_slice()).ok_or(E::Scope)?;
        let state = blackchpok_take(&mut rest, 48)?.try_into().map_err(|_| E::Framing)?;
        let count = u16::from_be_bytes(blackchpok_take(&mut rest, 2)?.try_into().map_err(|_| E::Framing)?) as usize;
        if count > BLACKCHPOK_BLOCK_MAX_RECORDS { return Err(E::Capacity); }
        let mut frames = Vec::with_capacity(count);
        for _ in 0..count {
            let length = u16::from_be_bytes(blackchpok_take(&mut rest, 2)?.try_into().map_err(|_| E::Framing)?) as usize;
            if length == 0 || length > self.admission.blackchpok_max_frame() { return Err(E::Framing); }
            frames.push(blackchpok_take(&mut rest, length)?);
        }
        if !rest.is_empty() { return Err(E::Framing); }
        Ok((state, frames))
    }

    fn blackchpok_statement(&self, bytes: &[u8], round: u64) -> Result<BlackChpokCommitStatement, BlackChpokBlockError> {
        let height = self.head.height.checked_add(1).ok_or(BlackChpokBlockError::Capacity)?;
        Ok(BlackChpokCommitStatement { height, round, parent: self.head.block,
            block: blackchpok_block_digest(bytes) })
    }

    /// Proposal checking for an independently controlled review signer.
    /// Returns the statement only after exact deterministic execution.
    /// This is not permission to sign; durable locks are still required.
    pub fn blackchpok_validate(&self, bytes: &[u8], round: u64)
        -> Result<BlackChpokCommitStatement, BlackChpokBlockError> {
        let (expected, frames) = self.blackchpok_parse(bytes)?;
        let (_, state) = self.blackchpok_stage(&frames)?;
        if state != expected { return Err(BlackChpokBlockError::StateMismatch); }
        let statement = self.blackchpok_statement(bytes, round)?;
        self.set.blackchpok_vote_message(statement).map_err(BlackChpokBlockError::Quorum)?;
        Ok(statement)
    }

    /// Verify bounded framing, exact scoped certificate, then all signed
    /// operations and resulting state. Only then replace the volatile
    /// candidate ledger. No finality, durable receipt or real payment.
    pub fn blackchpok_accept_review(&mut self, bytes: &[u8], round: u64, certificate: &[u8])
        -> Result<BlackChpokBlockHead, BlackChpokBlockError> {
        self.blackchpok_accept_after(bytes, round, certificate, |_| Ok(()))
    }

    /// Shared isolated acceptance. A trusted internal persistence callback
    /// runs after all checks but before the infallible logical state swap.
    /// Failure leaves the old in-memory state unchanged; storage uncertainty
    /// must be handled by the caller. No duplicate transaction replay.
    pub(crate) fn blackchpok_accept_after<T: From<BlackChpokBlockError>>(
        &mut self, bytes: &[u8], round: u64, certificate: &[u8],
        before_commit: impl FnOnce(BlackChpokBlockHead) -> Result<(), T>,
    ) -> Result<BlackChpokBlockHead, T> {
        use BlackChpokBlockError as E;
        // Recoverable wallet transitions are authorized only through the
        // two-phase executor; the historical one-certificate path is closed.
        if self.admission.blackchpok_is_recoverable() { return Err(E::Scope.into()); }
        let (expected, frames) = self.blackchpok_parse(bytes)?;
        let statement = self.blackchpok_statement(bytes, round)?;
        self.set.blackchpok_verify_certificate(statement, certificate).map_err(E::Quorum)?;
        let (candidate, state) = self.blackchpok_stage(&frames)?;
        if state != expected { return Err(E::StateMismatch.into()); }
        let head = BlackChpokBlockHead { height: statement.height, block: statement.block, state };
        before_commit(head)?;
        self.admission = candidate;
        self.head = head;
        Ok(head)
    }
}

/// BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-PHASE-REVIEW; STATE=IMPLEMENTED_UNVERIFIED
/// Separate volatile executor for two-phase review acceptance. Ownership of
/// the legacy executor is transferred at genesis and never exposed mutably.
/// This prevents legacy one-certificate acceptance through this facade.
/// It does not prove correct distributed signing, physical durability or finality.
pub struct BlackChpokPhaseReview {
    blocks: BlackChpokReviewBlocks,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokPhaseReviewError {
    NotGenesis,
    Block(BlackChpokBlockError),
    Prevote(crate::blackchpok_consensus_phases::BlackChpokPhaseError),
    Precommit(crate::blackchpok_consensus_phases::BlackChpokPhaseError),
}

impl BlackChpokPhaseReview {
    pub fn blackchpok_new(blocks: BlackChpokReviewBlocks) -> Result<Self, BlackChpokPhaseReviewError> {
        if blocks.blackchpok_head() != blocks.blackchpok_genesis() {
            return Err(BlackChpokPhaseReviewError::NotGenesis);
        }
        Ok(Self { blocks })
    }

    /// Immutable proposal and phase context access; no legacy mutation path.
    pub fn blackchpok_blocks(&self) -> &BlackChpokReviewBlocks { &self.blocks }

    /// Require independent pinned quorums for the same non-NIL proposal,
    /// parent and round in both phases. Re-execute every signed operation
    /// once and compare the proposed state before changing either ledger
    /// or head. Certificates alone never authorize installing external state.
    /// Review-only until durable publication and signer coordination exist.
    pub fn blackchpok_accept(&mut self, proposal: &[u8], round: u64,
        prevote: &[u8], precommit: &[u8]) -> Result<BlackChpokBlockHead, BlackChpokPhaseReviewError> {
        self.blackchpok_accept_after(proposal, round, prevote, precommit, |_| Ok(()))
    }

    /// Internal persistence boundary shared by volatile and durable review.
    /// Callback runs only after both certificates and complete execution.
    /// An error leaves the current logical state unchanged.
    pub(crate) fn blackchpok_accept_after<T: From<BlackChpokPhaseReviewError>>(
        &mut self, proposal: &[u8], round: u64, prevote: &[u8], precommit: &[u8],
        before_commit: impl FnOnce(BlackChpokBlockHead) -> Result<(), T>,
    ) -> Result<BlackChpokBlockHead, T> {
        use BlackChpokPhaseReviewError as E;
        use crate::blackchpok_consensus_phases::{BlackChpokPhaseContext,
            BlackChpokPhaseValue, BlackChpokVotePhase};
        let (expected, frames) = self.blocks.blackchpok_parse(proposal).map_err(E::Block)?;
        let statement = self.blocks.blackchpok_statement(proposal, round).map_err(E::Block)?;
        let value = BlackChpokPhaseValue::Block(statement.block);
        BlackChpokPhaseContext::blackchpok_new(&self.blocks, round, BlackChpokVotePhase::Prevote)
            .map_err(E::Prevote)?.blackchpok_verify_certificate(value, prevote).map_err(E::Prevote)?;
        BlackChpokPhaseContext::blackchpok_new(&self.blocks, round, BlackChpokVotePhase::Precommit)
            .map_err(E::Precommit)?.blackchpok_verify_certificate(value, precommit).map_err(E::Precommit)?;
        let (candidate, state) = self.blocks.blackchpok_stage(&frames).map_err(E::Block)?;
        if state != expected { return Err(E::Block(BlackChpokBlockError::StateMismatch).into()); }
        let head = BlackChpokBlockHead { height: statement.height, block: statement.block, state };
        before_commit(head)?;
        self.blocks.admission = candidate;
        self.blocks.head = head;
        Ok(head)
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use crate::{blackchpok_tests::{blackchpok_key, blackchpok_public, blackchpok_sign},
        blackchpok_consensus_quorum::{BlackChpokValidator, BlackChpokCommitVote}};
    use aws_lc_rs::signature::PqdsaKeyPair;
    use blackchpok_chain_core::{BlackChpokAssetId, BlackChpokExecutionRequest, BlackChpokOperation,
        BlackChpokSupplyPolicy, blackchpok_chain_admission::{blackchpok_review_envelope, blackchpok_review_message}};
    use BlackChpokBlockError as E;
    const BLACKCHPOK_NET: [u8;32] = [9;32];
    const BLACKCHPOK_LIMITS: BlackChpokLedgerLimits = BlackChpokLedgerLimits { assets: 4, balances: 8, actors: 4 };
    const BLACKCHPOK_ACTOR: [u8;32] = [1;32];
    const BLACKCHPOK_ASSET: BlackChpokAssetId = BlackChpokAssetId::Issued { creator: BLACKCHPOK_ACTOR, nonce: 0 };

    fn blackchpok_set(keys: &[PqdsaKeyPair]) -> BlackChpokValidatorSet {
        let members: Vec<_> = keys.iter().enumerate().map(|(i,key)| BlackChpokValidator {
            id: [(i+1) as u8;32], public: blackchpok_public(key) }).collect();
        BlackChpokValidatorSet::blackchpok_new(BLACKCHPOK_NET, 1, &members).unwrap()
    }
    fn blackchpok_chain(actor: &PqdsaKeyPair, keys: &[PqdsaKeyPair]) -> BlackChpokReviewBlocks {
        BlackChpokReviewBlocks::blackchpok_new(BLACKCHPOK_NET, 8, BLACKCHPOK_LIMITS,
            &[(BLACKCHPOK_ACTOR, blackchpok_public(actor))], blackchpok_set(keys), [7;48]).unwrap()
    }
    fn blackchpok_frame(key: &PqdsaKeyPair, nonce: u64, operation: BlackChpokOperation) -> Vec<u8> {
        let request = BlackChpokExecutionRequest { network: BLACKCHPOK_NET, actor: BLACKCHPOK_ACTOR, nonce, operation };
        let signature = blackchpok_sign(key, &blackchpok_review_message(&request).unwrap());
        blackchpok_review_envelope(&request, &signature).unwrap()
    }
    fn blackchpok_create(key: &PqdsaKeyPair) -> Vec<u8> {
        blackchpok_frame(key, 0, BlackChpokOperation::CreateAsset { symbol: "TEST".into(),
            decimals: 2, initial: 100, policy: BlackChpokSupplyPolicy::Fixed })
    }
    fn blackchpok_cert(set: &BlackChpokValidatorSet, keys: &[PqdsaKeyPair],
        statement: BlackChpokCommitStatement) -> Vec<u8> {
        let msg = set.blackchpok_vote_message(statement).unwrap();
        let votes: Vec<_> = keys.iter().take(set.blackchpok_required_votes()).enumerate()
            .map(|(i,key)| BlackChpokCommitVote { index: i as u16, signature: blackchpok_sign(key, &msg) }).collect();
        set.blackchpok_encode_certificate(statement, &votes).unwrap()
    }

    #[test]
    fn blackchpok_recoverable_genesis_requires_both_phase_certificates() {
        use crate::blackchpok_consensus_phases::{BlackChpokPhaseValue as V, BlackChpokVotePhase as P};
        let primary = blackchpok_key();
        let approval = blackchpok_key();
        let offline = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let policy = BlackChpokRecoveryPin { spend: BlackChpokApprovalPin {
            actor: BLACKCHPOK_ACTOR, epoch: 1, primary: blackchpok_public(&primary),
            approval: blackchpok_public(&approval) }, offline: blackchpok_public(&offline) };
        let make = |policy: BlackChpokRecoveryPin, delay| BlackChpokReviewBlocks::blackchpok_new_recoverable(
            BLACKCHPOK_NET, 8, BLACKCHPOK_LIMITS, [8;48], &[policy], delay, blackchpok_set(&keys), [7;48]);
        assert!(make(policy, 1).is_err());
        assert!(make(BlackChpokRecoveryPin { offline: policy.spend.primary, ..policy }, 2).is_err());
        assert!(make(BlackChpokRecoveryPin { offline: blackchpok_public(&keys[0]), ..policy }, 2).is_err());
        let mut blocks = make(policy, 2).unwrap();
        let initial = blocks.blackchpok_head();
        assert_ne!(initial.state, make(policy, 3).unwrap().blackchpok_head().state);
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        let statement = blocks.blackchpok_validate(&proposal, 0).unwrap();
        let cert = blackchpok_cert(blocks.blackchpok_set(), &keys, statement);
        assert_eq!(blocks.blackchpok_accept_review(&proposal, 0, &cert), Err(E::Scope));
        assert_eq!(blocks.blackchpok_head(), initial);
        let value = V::Block(statement.block);
        let prevote = blackchpok_phase_test_certificate(&blocks, &keys, 0, P::Prevote, value);
        let precommit = blackchpok_phase_test_certificate(&blocks, &keys, 0, P::Precommit, value);
        let mut review = BlackChpokPhaseReview::blackchpok_new(blocks).unwrap();
        assert!(review.blackchpok_accept(&proposal, 0, &prevote, &prevote).is_err());
        assert_eq!(review.blackchpok_blocks().blackchpok_head(), initial);
        assert_eq!(review.blackchpok_accept(&proposal, 0, &prevote, &precommit).unwrap().height, 1);
    }

    #[test]
    fn blackchpok_protected_block_dual_approval_and_replay() {
        use blackchpok_chain_core::blackchpok_chain_admission::{
            blackchpok_protected_message, blackchpok_protected_envelope};
        let primary = blackchpok_key();
        let approval = blackchpok_key();
        let wrong = blackchpok_key();
        let keys = [blackchpok_key()];
        let policy = BlackChpokApprovalPin { actor: BLACKCHPOK_ACTOR, epoch: 1,
            primary: blackchpok_public(&primary), approval: blackchpok_public(&approval) };
        let make = |p: BlackChpokApprovalPin| BlackChpokReviewBlocks::blackchpok_new_protected(
            BLACKCHPOK_NET, 8, BLACKCHPOK_LIMITS, [5;48], &[p], blackchpok_set(&keys), [7;48]);
        let mut a = make(policy).unwrap();
        let mut b = make(policy).unwrap();
        assert!(make(BlackChpokApprovalPin { approval: policy.primary, ..policy }).is_err());
        assert!(make(BlackChpokApprovalPin { approval: blackchpok_public(&keys[0]), ..policy }).is_err());
        assert!(make(BlackChpokApprovalPin { primary: blackchpok_public(&keys[0]), ..policy }).is_err());
        let largest = vec![0u8; a.admission.blackchpok_max_frame()];
        let excessive = vec![largest.as_slice(); BLACKCHPOK_BLOCK_MAX_RECORDS];
        assert_eq!(a.blackchpok_propose(&excessive), Err(E::Capacity));
        assert!(matches!(a.blackchpok_parse(&vec![0; BLACKCHPOK_BLOCK_MAX_BYTES + 1]), Err(E::Capacity)));
        assert_ne!(a.blackchpok_head().state, make(BlackChpokApprovalPin { epoch: 2, ..policy }).unwrap().blackchpok_head().state);
        assert_ne!(a.blackchpok_head().state, make(BlackChpokApprovalPin { approval: blackchpok_public(&wrong), ..policy }).unwrap().blackchpok_head().state);
        assert_ne!(a.blackchpok_head().state, blackchpok_chain(&primary, &keys).blackchpok_head().state);
        let mut request = BlackChpokExecutionRequest { network: BLACKCHPOK_NET,
            actor: BLACKCHPOK_ACTOR, nonce: 0, operation: BlackChpokOperation::CreateAsset {
                symbol: "TEST".into(), decimals: 2, initial: 100, policy: BlackChpokSupplyPolicy::Fixed }};
        let head = a.blackchpok_head();
        let message = blackchpok_protected_message([5;48], &request, 1).unwrap();
        let first = blackchpok_sign(&primary, &message);
        let second = blackchpok_sign(&approval, &message);
        let frame = blackchpok_protected_envelope([5;48], &request, 1, &first, &second).unwrap();
        let wrong_frame = blackchpok_protected_envelope([5;48], &request, 1, &first, &blackchpok_sign(&wrong, &message)).unwrap();
        let stale = blackchpok_protected_envelope([5;48], &request, 2, &first, &second).unwrap();
        let swapped = blackchpok_protected_envelope([5;48], &request, 1, &second, &first).unwrap();
        let foreign = blackchpok_protected_envelope([6;48], &request, 1, &first, &second).unwrap();
        let single = blackchpok_create(&primary);
        for invalid in [&foreign[..], &wrong_frame[..], &stale[..], &swapped[..], &single[..], &frame[..frame.len()-1]] {
            assert!(matches!(a.blackchpok_propose(&[invalid]), Err(E::Record { index: 0, .. })));
        }
        assert_eq!(a.blackchpok_head(), head);
        assert_eq!(a.blackchpok_ledger().blackchpok_next_nonce(BLACKCHPOK_ACTOR), 0);
        let block = a.blackchpok_propose(&[&frame]).unwrap();
        let cert = blackchpok_cert(a.blackchpok_set(), &keys, a.blackchpok_validate(&block, 0).unwrap());
        assert_eq!(a.blackchpok_accept_review(&block, 0, &cert).unwrap(),
            b.blackchpok_accept_review(&block, 0, &cert).unwrap());
        assert!(a.blackchpok_propose(&[&frame]).is_err());
        request.nonce = 1;
        request.operation = BlackChpokOperation::Transfer { asset: BLACKCHPOK_ASSET, recipient: [2;32], amount: 30 };
        let message = blackchpok_protected_message([5;48], &request, 1).unwrap();
        let first = blackchpok_sign(&primary, &message);
        let second = blackchpok_sign(&approval, &message);
        let good = blackchpok_protected_envelope([5;48], &request, 1, &first, &second).unwrap();
        // Stolen primary key signs changed destination and amount, but cannot
        // reuse the second device's signature for the original intent.
        request.operation = BlackChpokOperation::Transfer { asset: BLACKCHPOK_ASSET, recipient: [3;32], amount: 99 };
        let stolen = blackchpok_sign(&primary, &blackchpok_protected_message([5;48], &request, 1).unwrap());
        let invalid = blackchpok_protected_envelope([5;48], &request, 1, &stolen, &second).unwrap();
        assert!(a.blackchpok_propose(&[&invalid]).is_err());
        // Even a certificate over tampered bytes cannot skip execution.
        let block = a.blackchpok_propose(&[&good]).unwrap();
        let mut tampered = block.clone();
        *tampered.last_mut().unwrap() ^= 1;
        let cert = blackchpok_cert(a.blackchpok_set(), &keys, a.blackchpok_statement(&tampered, 0).unwrap());
        let before = a.blackchpok_head();
        assert!(a.blackchpok_accept_review(&tampered, 0, &cert).is_err());
        assert_eq!(a.blackchpok_head(), before);
        let cert = blackchpok_cert(a.blackchpok_set(), &keys, a.blackchpok_validate(&block, 0).unwrap());
        assert_eq!(a.blackchpok_accept_review(&block, 0, &cert).unwrap(),
            b.blackchpok_accept_review(&block, 0, &cert).unwrap());
        assert_eq!(a.blackchpok_ledger(), b.blackchpok_ledger());
        assert_eq!(a.blackchpok_ledger().blackchpok_balance(BLACKCHPOK_ASSET, [2;32]), 30);
        assert_eq!(a.blackchpok_ledger().blackchpok_balance(BLACKCHPOK_ASSET, [3;32]), 0);
        assert_eq!(a.blackchpok_ledger().blackchpok_balance(BLACKCHPOK_ASSET, BLACKCHPOK_ACTOR), 70);
    }

    #[test]
    fn blackchpok_two_blocks_independent_replay_and_exact_state() {
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let set = blackchpok_set(&keys);
        let mut a = blackchpok_chain(&actor, &keys);
        let mut b = blackchpok_chain(&actor, &keys);
        let first = blackchpok_create(&actor);
        let second = blackchpok_frame(&actor, 1, BlackChpokOperation::Transfer {
            asset: BLACKCHPOK_ASSET, recipient: [2;32], amount: 30 });
        for frame in [&first, &second] {
            let block = a.blackchpok_propose(&[frame]).unwrap();
            assert_eq!(b.blackchpok_propose(&[frame]).unwrap(), block);
            let statement = a.blackchpok_validate(&block, 0).unwrap();
            assert_eq!(b.blackchpok_validate(&block, 0).unwrap(), statement);
            let cert = blackchpok_cert(&set, &keys, statement);
            assert_eq!(a.blackchpok_accept_review(&block, 0, &cert).unwrap(),
                b.blackchpok_accept_review(&block, 0, &cert).unwrap());
            assert_eq!(a.blackchpok_accept_review(&block, 0, &cert), Err(E::Scope));
        }
        assert_eq!(a.blackchpok_head().height, 2);
        assert_eq!(a.blackchpok_ledger(), b.blackchpok_ledger());
        assert_eq!(a.blackchpok_ledger().blackchpok_balance(BLACKCHPOK_ASSET, BLACKCHPOK_ACTOR), 70);
        assert_eq!(a.blackchpok_ledger().blackchpok_balance(BLACKCHPOK_ASSET, [2;32]), 30);
    }

    #[test]
    fn blackchpok_invalid_later_operation_does_not_mutate_state() {
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let chain = blackchpok_chain(&actor, &keys);
        let first = blackchpok_create(&actor);
        let bad = blackchpok_frame(&actor, 1, BlackChpokOperation::Transfer {
            asset: BLACKCHPOK_ASSET, recipient: [2;32], amount: 101 });
        let head = chain.blackchpok_head();
        assert!(matches!(chain.blackchpok_propose(&[&first, &bad]),
            Err(E::Record { index: 1, error: BlackChpokAdmissionError::Ledger(BlackChpokLedgerError::InsufficientBalance) })));
        assert_eq!(chain.blackchpok_head(), head);
        assert!(chain.blackchpok_ledger().blackchpok_asset(BLACKCHPOK_ASSET).is_none());
        assert_eq!(chain.blackchpok_ledger().blackchpok_next_nonce(BLACKCHPOK_ACTOR), 0);
    }

    #[test]
    fn blackchpok_even_signed_wrong_state_or_operation_is_rejected() {
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let set = blackchpok_set(&keys);
        let mut chain = blackchpok_chain(&actor, &keys);
        let frame = blackchpok_create(&actor);
        let valid = chain.blackchpok_propose(&[&frame]).unwrap();
        let head = chain.blackchpok_head();
        let mut wrong = valid.clone();
        wrong[BLACKCHPOK_BLOCK_HEADER_BYTES-2-48] ^= 1;
        let cert = blackchpok_cert(&set, &keys, chain.blackchpok_statement(&wrong, 0).unwrap());
        assert_eq!(chain.blackchpok_validate(&wrong, 0), Err(E::StateMismatch));
        assert_eq!(chain.blackchpok_accept_review(&wrong, 0, &cert), Err(E::StateMismatch));
        let mut wrong = valid;
        *wrong.last_mut().unwrap() ^= 1;
        let cert = blackchpok_cert(&set, &keys, chain.blackchpok_statement(&wrong, 0).unwrap());
        assert!(matches!(chain.blackchpok_accept_review(&wrong, 0, &cert), Err(E::Record { index: 0, .. })));
        assert_eq!(chain.blackchpok_head(), head);
        assert!(chain.blackchpok_ledger().blackchpok_asset(BLACKCHPOK_ASSET).is_none());
    }

    #[test]
    fn blackchpok_certificate_round_and_framing_fail_closed() {
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let set = blackchpok_set(&keys);
        let mut chain = blackchpok_chain(&actor, &keys);
        let frame = blackchpok_create(&actor);
        let block = chain.blackchpok_propose(&[&frame]).unwrap();
        let head = chain.blackchpok_head();
        let mut cert = blackchpok_cert(&set, &keys, chain.blackchpok_validate(&block, 0).unwrap());
        assert!(matches!(chain.blackchpok_accept_review(&block, 1, &cert), Err(E::Quorum(_))));
        *cert.last_mut().unwrap() ^= 1;
        assert!(matches!(chain.blackchpok_accept_review(&block, 0, &cert), Err(E::Quorum(_))));
        for cut in 0..block.len() { assert!(chain.blackchpok_parse(&block[..cut]).is_err()); }
        let mut extra = block;
        extra.push(0);
        assert!(matches!(chain.blackchpok_parse(&extra), Err(E::Framing)));
        assert!(matches!(chain.blackchpok_parse(&vec![0;BLACKCHPOK_BLOCK_MAX_BYTES+1]), Err(E::Capacity)));
        assert_eq!(chain.blackchpok_head(), head);
    }

    #[test]
    fn blackchpok_state_binds_pins_and_limits_and_has_canonical_order() {
        let actor = blackchpok_key();
        let other = blackchpok_key();
        let keys = [blackchpok_key()];
        let pins = [(BLACKCHPOK_ACTOR, blackchpok_public(&actor)), ([2;32], blackchpok_public(&other))];
        let reversed = [pins[1], pins[0]];
        let make = |pins: &[BlackChpokAnchorPin], limits: BlackChpokLedgerLimits| {
            BlackChpokReviewBlocks::blackchpok_new(BLACKCHPOK_NET, 8, limits,
                pins, blackchpok_set(&keys), [7;48]).unwrap()
        };
        let a = make(&pins, BLACKCHPOK_LIMITS);
        let b = make(&reversed, BLACKCHPOK_LIMITS);
        assert_eq!(a.blackchpok_head(), b.blackchpok_head());
        assert_ne!(a.blackchpok_head().state, make(&pins[..1], BLACKCHPOK_LIMITS).blackchpok_head().state);
        assert_ne!(a.blackchpok_head().state, make(&pins, BlackChpokLedgerLimits {
            balances: 9, ..BLACKCHPOK_LIMITS }).blackchpok_head().state);
        assert_eq!(a.blackchpok_propose(&vec![&b"x"[..];BLACKCHPOK_BLOCK_MAX_RECORDS+1]), Err(E::Capacity));
        assert!(matches!(BlackChpokReviewBlocks::blackchpok_new(BLACKCHPOK_NET, 8,
            BlackChpokLedgerLimits { balances: BLACKCHPOK_BLOCK_MAX_BALANCES+1, ..BLACKCHPOK_LIMITS },
            &pins, blackchpok_set(&keys), [7;48]), Err(E::Capacity)));
    }

    struct BlackChpokBlockTestRoot(std::path::PathBuf);
    impl BlackChpokBlockTestRoot {
        fn blackchpok_new() -> Self {
            use std::{fs, sync::atomic::{AtomicUsize, Ordering}};
            static BLACKCHPOK_SEQ: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().canonicalize().unwrap();
            for _ in 0..128 {
                let n = BLACKCHPOK_SEQ.fetch_add(1, Ordering::Relaxed);
                let path = root.join(format!("blackchpok_block_store_{}_{n}", std::process::id()));
                let mut builder = fs::DirBuilder::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    builder.mode(0o700);
                }
                match builder.create(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("synthetic block root: {error}"),
                }
            }
            panic!("synthetic block root exhausted");
        }
        fn blackchpok_path(&self, height: u64) -> std::path::PathBuf {
            self.0.join(format!("blackchpok_review_{height:016x}.bin"))
        }
    }
    impl Drop for BlackChpokBlockTestRoot {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn blackchpok_durable_blocks_exact_restart_and_balances() {
        use crate::blackchpok_storage_lease::blackchpok_block_store::{BlackChpokBlockStore, BlackChpokBlockStoreError as S};
        let root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let set = blackchpok_set(&keys);
        let genesis = blackchpok_chain(&actor, &keys);
        let initial = BlackChpokBlockStore::blackchpok_initial(&genesis).unwrap();
        let mut store = BlackChpokBlockStore::blackchpok_claim(&root.0, genesis, initial).unwrap();
        assert!(BlackChpokBlockStore::blackchpok_claim(&root.0, blackchpok_chain(&actor, &keys), initial).is_err());
        let frames = [blackchpok_create(&actor), blackchpok_frame(&actor, 1, BlackChpokOperation::Transfer {
            asset: BLACKCHPOK_ASSET, recipient: [2;32], amount: 30 })];
        let mut identity = initial;
        let mut first_identity = initial;
        let mut first_bytes = Vec::new();
        for (index, frame) in frames.iter().enumerate() {
            let blocks = store.blackchpok_blocks(identity).unwrap();
            let block = blocks.blackchpok_propose(&[frame]).unwrap();
            let cert = blackchpok_cert(&set, &keys, blocks.blackchpok_validate(&block, 0).unwrap());
            identity = store.blackchpok_publish(identity, &block, 0, &cert).unwrap().identity;
            assert_eq!(identity.head.height, index as u64 + 1);
            if index == 0 {
                first_identity = identity;
                first_bytes = std::fs::read(root.blackchpok_path(1)).unwrap();
            }
            assert!(matches!(store.blackchpok_blocks(initial), Err(S::IdentityMismatch)));
        }
        assert_eq!(std::fs::read(root.blackchpok_path(1)).unwrap(), first_bytes);
        drop(store);
        assert!(matches!(BlackChpokBlockStore::blackchpok_claim(&root.0, blackchpok_chain(&actor, &keys), first_identity),
            Err(S::IdentityMismatch)));
        let mut wrong = identity;
        wrong.record_digest[0] ^= 1;
        assert!(matches!(BlackChpokBlockStore::blackchpok_claim(&root.0, blackchpok_chain(&actor, &keys), wrong),
            Err(S::IdentityMismatch)));
        let store = BlackChpokBlockStore::blackchpok_claim(&root.0, blackchpok_chain(&actor, &keys), identity).unwrap();
        let ledger = store.blackchpok_blocks(identity).unwrap().blackchpok_ledger();
        assert_eq!(ledger.blackchpok_balance(BLACKCHPOK_ASSET, BLACKCHPOK_ACTOR), 70);
        assert_eq!(ledger.blackchpok_balance(BLACKCHPOK_ASSET, [2;32]), 30);
        assert_eq!(ledger.blackchpok_next_nonce(BLACKCHPOK_ACTOR), 2);
    }

    #[test]
    fn blackchpok_block_store_refuses_invalid_quorum_and_uncertain_write() {
        use crate::blackchpok_storage_lease::blackchpok_block_store::{BlackChpokBlockStore, BlackChpokBlockStoreError as S};
        use blackchpok_chain_core::blackchpok_checkpoint_store::{blackchpok_store_candidate, BlackChpokCheckpointError};
        let root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let genesis = blackchpok_chain(&actor, &keys);
        let initial = BlackChpokBlockStore::blackchpok_initial(&genesis).unwrap();
        let mut store = BlackChpokBlockStore::blackchpok_claim(&root.0, genesis, initial).unwrap();
        let blocks = store.blackchpok_blocks(initial).unwrap();
        let frame = blackchpok_create(&actor);
        let block = blocks.blackchpok_propose(&[&frame]).unwrap();
        let cert = blackchpok_cert(&blackchpok_set(&keys), &keys, blocks.blackchpok_validate(&block, 0).unwrap());
        let mut bad = cert.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(matches!(store.blackchpok_publish(initial, &block, 0, &bad), Err(S::Block(_))));
        assert_eq!(store.blackchpok_identity(), Ok(initial));
        assert!(!root.blackchpok_path(1).exists());
        // Test-owned conflicting record; never overwrite on create failure.
        blackchpok_store_candidate(&root.0, 1, b"preserve").unwrap();
        assert_eq!(store.blackchpok_publish(initial, &block, 0, &cert),
            Err(S::Storage(BlackChpokCheckpointError::AlreadyExists)));
        assert_eq!(store.blackchpok_identity(), Err(S::Poisoned));
        assert!(matches!(store.blackchpok_blocks(initial), Err(S::Poisoned)));
        assert_eq!(store.blackchpok_publish(initial, &block, 0, &cert), Err(S::Poisoned));
        assert_eq!(std::fs::read(root.blackchpok_path(1)).unwrap(), b"preserve");
    }

    #[test]
    fn blackchpok_block_store_torn_and_oversized_records_fail_closed() {
        use crate::blackchpok_storage_lease::blackchpok_block_store::{
            BlackChpokBlockStore, BlackChpokBlockStoreError as S, BLACKCHPOK_BLOCK_RECORD_MAX};
        use blackchpok_chain_core::blackchpok_checkpoint_store::BlackChpokCheckpointError;
        let root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let genesis = blackchpok_chain(&actor, &keys);
        let initial = BlackChpokBlockStore::blackchpok_initial(&genesis).unwrap();
        let mut store = BlackChpokBlockStore::blackchpok_claim(&root.0, genesis, initial).unwrap();
        let blocks = store.blackchpok_blocks(initial).unwrap();
        let block = blocks.blackchpok_propose(&[]).unwrap();
        let cert = blackchpok_cert(&blackchpok_set(&keys), &keys, blocks.blackchpok_validate(&block, 0).unwrap());
        let identity = store.blackchpok_publish(initial, &block, 0, &cert).unwrap().identity;
        drop(store);
        let path = root.blackchpok_path(1);
        let original = std::fs::read(&path).unwrap();
        let torn = &original[..original.len()-1];
        std::fs::write(&path, torn).unwrap();
        assert!(BlackChpokBlockStore::blackchpok_claim(&root.0, blackchpok_chain(&actor, &keys), identity).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), torn);
        let oversized = vec![0;BLACKCHPOK_BLOCK_RECORD_MAX+1];
        std::fs::write(&path, &oversized).unwrap();
        assert!(matches!(BlackChpokBlockStore::blackchpok_claim(&root.0, blackchpok_chain(&actor, &keys), identity),
            Err(S::Storage(BlackChpokCheckpointError::Capacity))));
        assert_eq!(std::fs::read(&path).unwrap(), oversized);
    }

    #[test]
    fn blackchpok_coordinated_recovery_matches_committed_and_pending_votes() {
        use crate::blackchpok_storage_lease::{
            blackchpok_block_store::BlackChpokBlockStore,
            blackchpok_vote_lock::BlackChpokVoteLock,
            blackchpok_round_store::BlackChpokRoundStore,
            blackchpok_consensus_recovery::{BlackChpokRecoveredConsensus, BlackChpokRecoveryIdentity, BlackChpokRecoveryError as R},
        };
        let block_root = BlackChpokBlockTestRoot::blackchpok_new();
        let vote_root = BlackChpokBlockTestRoot::blackchpok_new();
        let old_round_root = BlackChpokBlockTestRoot::blackchpok_new();
        let round_root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let genesis = blackchpok_chain(&actor, &keys);
        let initial = BlackChpokBlockStore::blackchpok_initial(&genesis).unwrap();
        let mut lock = BlackChpokVoteLock::blackchpok_claim(&vote_root.0, &genesis, 0, None).unwrap();
        let mut store = BlackChpokBlockStore::blackchpok_claim(&block_root.0, genesis, initial).unwrap();
        let blocks = store.blackchpok_blocks(initial).unwrap();
        let round = BlackChpokRoundStore::blackchpok_initial(blocks).unwrap();
        let rounds = BlackChpokRoundStore::blackchpok_claim(&old_round_root.0, blocks, &lock, round).unwrap();
        let frame = blackchpok_create(&actor);
        let proposal = blocks.blackchpok_propose(&[&frame]).unwrap();
        let (_, message) = rounds.blackchpok_proposal_message(blocks, round, &proposal).unwrap();
        let reserved = rounds.blackchpok_reserve(blocks, &mut lock, round, &proposal, 0,
            &blackchpok_sign(&keys[0], &message), None).unwrap();
        let vote = lock.blackchpok_sign_reserved(blocks, &proposal, 0, reserved.identity,
            |message| Ok(blackchpok_sign(&keys[0], message))).unwrap();
        let cert = blocks.blackchpok_set().blackchpok_encode_certificate(reserved.statement, &[vote]).unwrap();
        drop(rounds);
        let block = store.blackchpok_publish(initial, &proposal, 0, &cert).unwrap().identity;
        let blocks = store.blackchpok_blocks(block).unwrap();
        let round = BlackChpokRoundStore::blackchpok_initial(blocks).unwrap();
        let mut rounds = BlackChpokRoundStore::blackchpok_claim(&round_root.0, blocks, &lock, round).unwrap();
        let message = rounds.blackchpok_timeout_message(blocks).unwrap();
        let cert = rounds.blackchpok_encode_timeout(blocks, &[BlackChpokCommitVote {
            index: 0, signature: blackchpok_sign(&keys[0], &message) }]).unwrap();
        let round = rounds.blackchpok_advance(blocks, &lock, round, &cert).unwrap().identity;
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        let (_, message) = rounds.blackchpok_proposal_message(blocks, round, &proposal).unwrap();
        let pending = rounds.blackchpok_reserve(blocks, &mut lock, round, &proposal, 0,
            &blackchpok_sign(&keys[0], &message), Some(reserved.identity)).unwrap();
        drop(rounds);
        drop(lock);
        drop(store);
        let expected = BlackChpokRecoveryIdentity { block, round, vote: Some(pending.identity) };
        let recover = |identity| BlackChpokRecoveredConsensus::blackchpok_recover(
            &block_root.0, &round_root.0, &vote_root.0, blackchpok_chain(&actor, &keys), 0, identity);
        let mut stale = expected;
        stale.vote = Some(reserved.identity);
        assert!(matches!(recover(stale), Err(R::VoteIdentityMismatch)));
        let recovered = recover(expected).unwrap();
        assert_eq!(recovered.blackchpok_identity(), expected);
        assert_eq!(recovered.blackchpok_proposer(), Ok(0));
        assert_eq!(recovered.blackchpok_blocks().unwrap().blackchpok_ledger()
            .blackchpok_balance(BLACKCHPOK_ASSET, BLACKCHPOK_ACTOR), 100);
        assert!(recover(expected).is_err());
        drop(recovered);
        assert!(recover(expected).is_ok());
        assert!(matches!(BlackChpokRecoveredConsensus::blackchpok_recover(
            &block_root.0, &block_root.0, &vote_root.0, blackchpok_chain(&actor, &keys), 0, expected),
            Err(R::RootOverlap)));
    }

    #[test]
    fn blackchpok_coordinated_recovery_refuses_individually_valid_conflicting_history() {
        use crate::blackchpok_storage_lease::{
            blackchpok_block_store::BlackChpokBlockStore,
            blackchpok_vote_lock::BlackChpokVoteLock,
            blackchpok_round_store::BlackChpokRoundStore,
            blackchpok_consensus_recovery::{BlackChpokRecoveredConsensus, BlackChpokRecoveryIdentity, BlackChpokRecoveryError as R},
        };
        let block_root = BlackChpokBlockTestRoot::blackchpok_new();
        let vote_root = BlackChpokBlockTestRoot::blackchpok_new();
        let round_root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let genesis = blackchpok_chain(&actor, &keys);
        let initial = BlackChpokBlockStore::blackchpok_initial(&genesis).unwrap();
        let mut lock = BlackChpokVoteLock::blackchpok_claim(&vote_root.0, &genesis, 0, None).unwrap();
        let proposal = genesis.blackchpok_propose(&[]).unwrap();
        let reservation = lock.blackchpok_reserve(&genesis, &proposal, 0, None).unwrap();
        drop(lock);
        let mut store = BlackChpokBlockStore::blackchpok_claim(&block_root.0, genesis, initial).unwrap();
        let blocks = store.blackchpok_blocks(initial).unwrap();
        let frame = blackchpok_create(&actor);
        let different = blocks.blackchpok_propose(&[&frame]).unwrap();
        // Isolated synthetic Byzantine fixture: valid signature from a key
        // bypassing its reservation. Recovery must refuse the contradiction.
        let cert = blackchpok_cert(&blackchpok_set(&keys), &keys, blocks.blackchpok_validate(&different, 0).unwrap());
        let block = store.blackchpok_publish(initial, &different, 0, &cert).unwrap().identity;
        let round = BlackChpokRoundStore::blackchpok_initial(store.blackchpok_blocks(block).unwrap()).unwrap();
        drop(store);
        let expected = BlackChpokRecoveryIdentity { block, round, vote: Some(reservation.identity) };
        let archive = std::fs::read(block_root.blackchpok_path(1)).unwrap();
        let vote = std::fs::read(vote_root.blackchpok_path(1)).unwrap();
        assert!(matches!(BlackChpokRecoveredConsensus::blackchpok_recover(
            &block_root.0, &round_root.0, &vote_root.0, blackchpok_chain(&actor, &keys), 0, expected),
            Err(R::VoteHistoryMismatch { height: 1 })));
        assert_eq!(std::fs::read(block_root.blackchpok_path(1)).unwrap(), archive);
        assert_eq!(std::fs::read(vote_root.blackchpok_path(1)).unwrap(), vote);
        assert_eq!(std::fs::read_dir(&round_root.0).unwrap().count(), 0);
    }

    #[test]
    fn blackchpok_signed_recovery_confirmation_exact_and_scoped() {
        use crate::blackchpok_storage_lease::{
            blackchpok_block_store::BlackChpokBlockStore,
            blackchpok_round_store::BlackChpokRoundStore,
            blackchpok_consensus_recovery::*,
        };
        use BlackChpokRecoveryCertificateError as E;
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let authority = blackchpok_key();
        let public = blackchpok_public(&authority);
        let genesis = blackchpok_chain(&actor, &keys);
        let scope = BlackChpokRecoveryScope { journal: [5;32], validator: 0, authority: &public };
        let expected = BlackChpokRecoveryConfirmation { revision: 1, identity: BlackChpokRecoveryIdentity {
            block: BlackChpokBlockStore::blackchpok_initial(&genesis).unwrap(),
            round: BlackChpokRoundStore::blackchpok_initial(&genesis).unwrap(), vote: None }};
        let message = blackchpok_recovery_message(&genesis, &scope, expected).unwrap();
        let certificate = blackchpok_recovery_envelope(&genesis, &scope, expected,
            &blackchpok_sign(&authority, &message)).unwrap();
        assert_eq!(certificate.len(), BLACKCHPOK_RECOVERY_CERTIFICATE_BYTES);
        assert_eq!(blackchpok_verify_recovery_confirmation(&genesis, &scope, expected, &certificate), Ok(()));
        let next = BlackChpokRecoveryConfirmation { revision: 2, ..expected };
        assert_eq!(blackchpok_verify_recovery_confirmation(&genesis, &scope, next, &certificate),
            Err(E::ConfirmationMismatch));
        let mut altered = expected;
        altered.identity.round.round = 1;
        assert_eq!(blackchpok_verify_recovery_confirmation(&genesis, &scope, altered, &certificate),
            Err(E::ConfirmationMismatch));
        let other = BlackChpokRecoveryScope { journal: [6;32], ..scope };
        assert_eq!(blackchpok_verify_recovery_confirmation(&genesis, &other, expected, &certificate),
            Err(E::ConfirmationMismatch));
        let mut bad = certificate.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert_eq!(blackchpok_verify_recovery_confirmation(&genesis, &scope, expected, &bad), Err(E::SignatureRejected));
        for cut in 0..certificate.len() {
            assert_eq!(blackchpok_verify_recovery_confirmation(&genesis, &scope, expected, &certificate[..cut]), Err(E::Framing));
        }
        bad = certificate;
        bad.push(0);
        assert_eq!(blackchpok_verify_recovery_confirmation(&genesis, &scope, expected, &bad), Err(E::Framing));
    }

    #[test]
    fn blackchpok_signed_recovery_authenticates_before_storage() {
        use crate::blackchpok_storage_lease::{
            blackchpok_block_store::BlackChpokBlockStore,
            blackchpok_round_store::BlackChpokRoundStore,
            blackchpok_consensus_recovery::*,
        };
        use BlackChpokRecoveryCertificateError as E;
        let block = BlackChpokBlockTestRoot::blackchpok_new();
        let round = BlackChpokBlockTestRoot::blackchpok_new();
        let vote = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let key = blackchpok_key();
        let public = blackchpok_public(&key);
        let genesis = blackchpok_chain(&actor, &keys);
        let scope = BlackChpokRecoveryScope { journal: [5;32], validator: 0, authority: &public };
        let expected = BlackChpokRecoveryConfirmation { revision: 1, identity: BlackChpokRecoveryIdentity {
            block: BlackChpokBlockStore::blackchpok_initial(&genesis).unwrap(),
            round: BlackChpokRoundStore::blackchpok_initial(&genesis).unwrap(), vote: None }};
        let message = blackchpok_recovery_message(&genesis, &scope, expected).unwrap();
        let invalid = blackchpok_recovery_envelope(&genesis, &scope, expected,
            &[0;crate::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES]).unwrap();
        assert!(matches!(BlackChpokRecoveredConsensus::blackchpok_recover_confirmed(
            &block.0, &round.0, &vote.0, genesis, &scope, expected, &invalid), Err(E::SignatureRejected)));
        for root in [&block.0, &round.0, &vote.0] {
            assert_eq!(std::fs::read_dir(root).unwrap().count(), 0);
        }
        let genesis = blackchpok_chain(&actor, &keys);
        let certificate = blackchpok_recovery_envelope(&genesis, &scope, expected,
            &blackchpok_sign(&key, &message)).unwrap();
        let recovered = BlackChpokRecoveredConsensus::blackchpok_recover_confirmed(
            &block.0, &round.0, &vote.0, genesis, &scope, expected, &certificate).unwrap();
        assert_eq!(recovered.blackchpok_identity(), expected.identity);
        assert_eq!(recovered.blackchpok_blocks().unwrap().blackchpok_head().height, 0);
    }

    #[test]
    fn blackchpok_signed_recovery_rejects_validator_authority_and_invalid_identity() {
        use crate::blackchpok_storage_lease::{
            blackchpok_block_store::BlackChpokBlockStore,
            blackchpok_round_store::BlackChpokRoundStore,
            blackchpok_consensus_recovery::*,
            blackchpok_vote_lock::BlackChpokVoteIdentity,
        };
        use BlackChpokRecoveryCertificateError as E;
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let genesis = blackchpok_chain(&actor, &keys);
        let public = blackchpok_public(&keys[0]);
        let scope = BlackChpokRecoveryScope { journal: [5;32], validator: 0, authority: &public };
        let expected = BlackChpokRecoveryConfirmation { revision: 1, identity: BlackChpokRecoveryIdentity {
            block: BlackChpokBlockStore::blackchpok_initial(&genesis).unwrap(),
            round: BlackChpokRoundStore::blackchpok_initial(&genesis).unwrap(), vote: None }};
        assert_eq!(blackchpok_recovery_message(&genesis, &scope, expected), Err(E::Scope));
        let independent = blackchpok_public(&blackchpok_key());
        let scope = BlackChpokRecoveryScope { authority: &independent, ..scope };
        let mut wrong = expected;
        wrong.revision = 0;
        assert_eq!(blackchpok_recovery_message(&genesis, &scope, wrong), Err(E::InvalidIdentity));
        wrong = expected;
        wrong.identity.vote = Some(BlackChpokVoteIdentity { height: 2, digest: [1;48] });
        assert_eq!(blackchpok_recovery_message(&genesis, &scope, wrong), Err(E::InvalidIdentity));
        wrong = expected;
        wrong.identity.block.record_digest[0] ^= 1;
        assert_eq!(blackchpok_recovery_message(&genesis, &scope, wrong), Err(E::InvalidIdentity));
    }

    #[test]
    fn blackchpok_recovery_journal_signed_transitions_and_exact_restart() {
        use crate::blackchpok_storage_lease::{
            blackchpok_block_store::BlackChpokBlockStore,
            blackchpok_round_store::BlackChpokRoundStore,
            blackchpok_vote_lock::BlackChpokVoteLock,
            blackchpok_consensus_recovery::*,
            blackchpok_recovery_journal::{BlackChpokRecoveryJournal, BlackChpokRecoveryJournalError as J},
        };
        let journal_root = BlackChpokBlockTestRoot::blackchpok_new();
        let block_root = BlackChpokBlockTestRoot::blackchpok_new();
        let vote_root = BlackChpokBlockTestRoot::blackchpok_new();
        let round_root = BlackChpokBlockTestRoot::blackchpok_new();
        let next_round_root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let authority = blackchpok_key();
        let public = blackchpok_public(&authority);
        let genesis = blackchpok_chain(&actor, &keys);
        let scope = BlackChpokRecoveryScope { journal: [5;32], validator: 0, authority: &public };
        let initial = BlackChpokRecoveryJournal::blackchpok_initial(&genesis, &scope).unwrap();
        let mut journal = BlackChpokRecoveryJournal::blackchpok_claim(&journal_root.0, &genesis, &scope, initial).unwrap();
        let block = BlackChpokBlockStore::blackchpok_initial(&genesis).unwrap();
        let round = BlackChpokRoundStore::blackchpok_initial(&genesis).unwrap();
        let mut id = BlackChpokRecoveryConfirmation { revision: 1,
            identity: BlackChpokRecoveryIdentity { block, round, vote: None } };
        let certificate = |id| {
            let message = blackchpok_recovery_message(&genesis, &scope, id).unwrap();
            blackchpok_recovery_envelope(&genesis, &scope, id, &blackchpok_sign(&authority, &message)).unwrap()
        };
        let first_cert = certificate(id);
        let first = journal.blackchpok_publish(initial, id, &first_cert).unwrap().head;
        let mut lock = BlackChpokVoteLock::blackchpok_claim(&vote_root.0, &genesis, 0, None).unwrap();
        let mut store = BlackChpokBlockStore::blackchpok_claim(&block_root.0, blackchpok_chain(&actor, &keys), block).unwrap();
        let blocks = store.blackchpok_blocks(block).unwrap();
        let mut rounds = BlackChpokRoundStore::blackchpok_claim(&round_root.0, blocks, &lock, round).unwrap();
        let msg = rounds.blackchpok_timeout_message(blocks).unwrap();
        let cert = rounds.blackchpok_encode_timeout(blocks, &[BlackChpokCommitVote {
            index: 0, signature: blackchpok_sign(&keys[0], &msg) }]).unwrap();
        let round = rounds.blackchpok_advance(blocks, &lock, round, &cert).unwrap().identity;
        id.revision = 2;
        id.identity.round = round;
        let second = journal.blackchpok_publish(first, id, &certificate(id)).unwrap().head;
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        let (_, msg) = rounds.blackchpok_proposal_message(blocks, round, &proposal).unwrap();
        let reserved = rounds.blackchpok_reserve(blocks, &mut lock, round, &proposal, 0,
            &blackchpok_sign(&keys[0], &msg), None).unwrap();
        id.revision = 3;
        id.identity.vote = Some(reserved.identity);
        let third = journal.blackchpok_publish(second, id, &certificate(id)).unwrap().head;
        let mut wrong = id;
        wrong.revision = 4;
        wrong.identity.round.round = 2;
        wrong.identity.round.digest[0] ^= 1;
        assert_eq!(journal.blackchpok_publish(third, wrong, &certificate(wrong)), Err(J::Transition));
        let vote = lock.blackchpok_sign_reserved(blocks, &proposal, 1, reserved.identity,
            |message| Ok(blackchpok_sign(&keys[0], message))).unwrap();
        let cert = blocks.blackchpok_set().blackchpok_encode_certificate(reserved.statement, &[vote]).unwrap();
        drop(rounds);
        let block = store.blackchpok_publish(block, &proposal, 1, &cert).unwrap().identity;
        let blocks = store.blackchpok_blocks(block).unwrap();
        let round = BlackChpokRoundStore::blackchpok_initial(blocks).unwrap();
        let rounds = BlackChpokRoundStore::blackchpok_claim(&next_round_root.0, blocks, &lock, round).unwrap();
        id.revision = 4;
        id.identity.block = block;
        id.identity.round = round;
        let fourth_cert = certificate(id);
        let fourth = journal.blackchpok_publish(third, id, &fourth_cert).unwrap().head;
        assert_eq!(journal.blackchpok_publish(third, id, &fourth_cert), Err(J::AnchorMismatch));
        assert_eq!(journal.blackchpok_publish(fourth, id, &fourth_cert), Err(J::Transition));
        drop(rounds);
        drop(lock);
        drop(store);
        drop(journal);
        assert!(matches!(BlackChpokRecoveryJournal::blackchpok_claim(&journal_root.0, &genesis, &scope, third),
            Err(J::AnchorMismatch)));
        let restored = BlackChpokRecoveryJournal::blackchpok_claim(&journal_root.0, &genesis, &scope, fourth).unwrap();
        assert_eq!(restored.blackchpok_latest(), Ok((fourth, Some(id))));
        assert_eq!(std::fs::read(journal_root.blackchpok_path(1)).unwrap(), first_cert);
        assert_eq!(std::fs::read(journal_root.blackchpok_path(4)).unwrap(), fourth_cert);
        let recovered = BlackChpokRecoveredConsensus::blackchpok_recover_confirmed(
            &block_root.0, &next_round_root.0, &vote_root.0,
            blackchpok_chain(&actor, &keys), &scope, id, &fourth_cert).unwrap();
        assert_eq!(recovered.blackchpok_identity(), id.identity);
    }

    #[test]
    fn blackchpok_recovery_journal_tampering_and_uncertain_write_fail_closed() {
        use crate::blackchpok_storage_lease::{
            blackchpok_block_store::BlackChpokBlockStore,
            blackchpok_round_store::BlackChpokRoundStore,
            blackchpok_consensus_recovery::*,
            blackchpok_recovery_journal::{BlackChpokRecoveryJournal, BlackChpokRecoveryJournalError as J},
        };
        use blackchpok_chain_core::blackchpok_checkpoint_store::{blackchpok_store_candidate, BlackChpokCheckpointError};
        let root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let authority = blackchpok_key();
        let public = blackchpok_public(&authority);
        let genesis = blackchpok_chain(&actor, &keys);
        let scope = BlackChpokRecoveryScope { journal: [5;32], validator: 0, authority: &public };
        let initial = BlackChpokRecoveryJournal::blackchpok_initial(&genesis, &scope).unwrap();
        let mut journal = BlackChpokRecoveryJournal::blackchpok_claim(&root.0, &genesis, &scope, initial).unwrap();
        let id = BlackChpokRecoveryConfirmation { revision: 1, identity: BlackChpokRecoveryIdentity {
            block: BlackChpokBlockStore::blackchpok_initial(&genesis).unwrap(),
            round: BlackChpokRoundStore::blackchpok_initial(&genesis).unwrap(), vote: None }};
        let message = blackchpok_recovery_message(&genesis, &scope, id).unwrap();
        let cert = blackchpok_recovery_envelope(&genesis, &scope, id, &blackchpok_sign(&authority, &message)).unwrap();
        let mut bad = cert.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(matches!(journal.blackchpok_publish(initial, id, &bad), Err(J::Certificate(_))));
        assert_eq!(journal.blackchpok_latest(), Ok((initial, None)));
        let path = root.blackchpok_path(1);
        blackchpok_store_candidate(&root.0, 1, b"preserve").unwrap();
        assert_eq!(journal.blackchpok_publish(initial, id, &cert), Err(J::Storage(BlackChpokCheckpointError::AlreadyExists)));
        assert_eq!(journal.blackchpok_latest(), Err(J::Poisoned));
        assert_eq!(std::fs::read(&path).unwrap(), b"preserve");
        drop(journal);
        // Synthetic fixture replacement, not a production repair path.
        std::fs::write(&path, &bad).unwrap();
        let expected = crate::blackchpok_storage_lease::blackchpok_recovery_journal::BlackChpokRecoveryJournalHead {
            revision: 1, digest: [7;48] };
        assert!(matches!(BlackChpokRecoveryJournal::blackchpok_claim(&root.0, &genesis, &scope, expected),
            Err(J::Certificate(_))));
        assert_eq!(std::fs::read(&path).unwrap(), bad);
    }

    #[test]
    fn blackchpok_recovery_journal_replica_and_orphan_reconciliation() {
        use crate::blackchpok_storage_lease::{
            blackchpok_block_store::BlackChpokBlockStore,
            blackchpok_round_store::BlackChpokRoundStore,
            blackchpok_consensus_recovery::*,
            blackchpok_recovery_journal::{BlackChpokRecoveryJournal, BlackChpokRecoveryJournalError as J},
        };
        use blackchpok_chain_core::blackchpok_checkpoint_store::blackchpok_store_candidate;
        let primary = BlackChpokBlockTestRoot::blackchpok_new();
        let replica = BlackChpokBlockTestRoot::blackchpok_new();
        let orphan = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let authority = blackchpok_key();
        let public = blackchpok_public(&authority);
        let genesis = blackchpok_chain(&actor, &keys);
        let scope = BlackChpokRecoveryScope { journal: [5;32], validator: 0, authority: &public };
        let initial = BlackChpokRecoveryJournal::blackchpok_initial(&genesis, &scope).unwrap();
        let mut source = BlackChpokRecoveryJournal::blackchpok_claim(&primary.0, &genesis, &scope, initial).unwrap();
        let mut mirror = BlackChpokRecoveryJournal::blackchpok_claim(&replica.0, &genesis, &scope, initial).unwrap();
        let id = BlackChpokRecoveryConfirmation { revision: 1, identity: BlackChpokRecoveryIdentity {
            block: BlackChpokBlockStore::blackchpok_initial(&genesis).unwrap(),
            round: BlackChpokRoundStore::blackchpok_initial(&genesis).unwrap(), vote: None }};
        let msg = blackchpok_recovery_message(&genesis, &scope, id).unwrap();
        let cert = blackchpok_recovery_envelope(&genesis, &scope, id, &blackchpok_sign(&authority, &msg)).unwrap();
        let receipt = source.blackchpok_publish(initial, id, &cert).unwrap();
        let first = receipt.head;
        // The two independent-head inputs are synthetic trusted fixtures.
        let exported = source.blackchpok_export_extension(initial, first).unwrap();
        assert_eq!(exported, cert);
        let mut wrong = first;
        wrong.digest[0] ^= 1;
        assert_eq!(mirror.blackchpok_import_extension(initial, wrong, &exported), Err(J::AnchorMismatch));
        assert_eq!(mirror.blackchpok_latest(), Ok((initial, None)));
        assert_eq!(mirror.blackchpok_import_extension(initial, first, &exported).unwrap().head, first);
        assert_eq!(mirror.blackchpok_import_extension(initial, first, &exported), Err(J::AnchorMismatch));
        assert_eq!(mirror.blackchpok_export_extension(initial, first).unwrap(), cert);
        drop(mirror);
        let mirror = BlackChpokRecoveryJournal::blackchpok_claim(&replica.0, &genesis, &scope, first).unwrap();
        assert_eq!(mirror.blackchpok_latest(), Ok((first, Some(id))));
        // Simulate a complete record left before its local RAM update.
        blackchpok_store_candidate(&orphan.0, 1, &cert).unwrap();
        assert!(matches!(BlackChpokRecoveryJournal::blackchpok_claim(&orphan.0, &genesis, &scope, initial),
            Err(J::AnchorMismatch)));
        assert!(matches!(BlackChpokRecoveryJournal::blackchpok_claim_reconciled(&orphan.0, &genesis, &scope, initial, wrong),
            Err(J::AnchorMismatch)));
        let mut wrong_prior = initial;
        wrong_prior.digest[0] ^= 1;
        assert!(matches!(BlackChpokRecoveryJournal::blackchpok_claim_reconciled(&orphan.0, &genesis, &scope, wrong_prior, first),
            Err(J::AnchorMismatch)));
        let (recovered, sync) = BlackChpokRecoveryJournal::blackchpok_claim_reconciled(
            &orphan.0, &genesis, &scope, initial, first).unwrap();
        assert_eq!(sync, receipt.sync);
        assert_eq!(recovered.blackchpok_latest(), Ok((first, Some(id))));
        assert_eq!(std::fs::read(orphan.blackchpok_path(1)).unwrap(), cert);
        drop(recovered);
        let path = orphan.blackchpok_path(1);
        let torn = &cert[..cert.len()-1];
        std::fs::write(&path, torn).unwrap();
        assert!(BlackChpokRecoveryJournal::blackchpok_claim_reconciled(&orphan.0, &genesis, &scope, initial, first).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), torn);
    }

    #[test]
    fn blackchpok_recovery_freshness_live_challenge_and_pinned_journal() {
        use crate::blackchpok_storage_lease::{
            blackchpok_block_store::BlackChpokBlockStore,
            blackchpok_round_store::BlackChpokRoundStore,
            blackchpok_consensus_recovery::*,
            blackchpok_recovery_journal::BlackChpokRecoveryJournal,
            blackchpok_recovery_freshness::{BlackChpokFreshnessChallenge, BlackChpokFreshnessObservation as O,
                BlackChpokFreshnessError as E},
        };
        let root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let authority = blackchpok_key();
        let public = blackchpok_public(&authority);
        let genesis = blackchpok_chain(&actor, &keys);
        let scope = BlackChpokRecoveryScope { journal: [5;32], validator: 0, authority: &public };
        let initial = BlackChpokRecoveryJournal::blackchpok_initial(&genesis, &scope).unwrap();
        let mut journal = BlackChpokRecoveryJournal::blackchpok_claim(&root.0, &genesis, &scope, initial).unwrap();
        let id = BlackChpokRecoveryConfirmation { revision: 1, identity: BlackChpokRecoveryIdentity {
            block: BlackChpokBlockStore::blackchpok_initial(&genesis).unwrap(),
            round: BlackChpokRoundStore::blackchpok_initial(&genesis).unwrap(), vote: None }};
        let msg = blackchpok_recovery_message(&genesis, &scope, id).unwrap();
        let cert = blackchpok_recovery_envelope(&genesis, &scope, id, &blackchpok_sign(&authority, &msg)).unwrap();
        let head = journal.blackchpok_publish(initial, id, &cert).unwrap().head;
        let first = BlackChpokFreshnessChallenge::blackchpok_new(&genesis, &scope, initial).unwrap();
        let second = BlackChpokFreshnessChallenge::blackchpok_new(&genesis, &scope, initial).unwrap();
        assert_ne!(first.blackchpok_request(), second.blackchpok_request());
        let request = first.blackchpok_request();
        assert_eq!(journal.blackchpok_freshness_message(initial, &request), Err(E::AnchorMismatch));
        let mut wrong_scope = request.clone();
        let offset = wrong_scope.len()-32-48;
        wrong_scope[offset] ^= 1;
        assert_eq!(journal.blackchpok_freshness_message(head, &wrong_scope), Err(E::ScopeMismatch));
        let mut response = journal.blackchpok_freshness_message(head, &request).unwrap();
        let signature = blackchpok_sign(&authority, &response);
        response.extend_from_slice(&signature);
        assert_eq!(second.blackchpok_verify(&response), Err(E::ChallengeMismatch));
        assert_eq!(first.blackchpok_verify(&response), Ok(O::Ahead(head)));
        let same = BlackChpokFreshnessChallenge::blackchpok_new(&genesis, &scope, head).unwrap();
        let mut response = journal.blackchpok_freshness_message(head, &same.blackchpok_request()).unwrap();
        let signature = blackchpok_sign(&actor, &response);
        response.extend_from_slice(&signature);
        assert_eq!(same.blackchpok_verify(&response), Err(E::SignatureRejected));
        let same = BlackChpokFreshnessChallenge::blackchpok_new(&genesis, &scope, head).unwrap();
        let mut response = journal.blackchpok_freshness_message(head, &same.blackchpok_request()).unwrap();
        let signature = blackchpok_sign(&authority, &response);
        response.extend_from_slice(&signature);
        assert_eq!(same.blackchpok_verify(&response), Ok(O::Matches(head)));
        assert_eq!(journal.blackchpok_latest(), Ok((head, Some(id))));
        assert_eq!(std::fs::read(root.blackchpok_path(1)).unwrap(), cert);
    }

    #[test]
    fn blackchpok_authority_review_checks_real_pending_proposal_and_exact_history() {
        use crate::blackchpok_storage_lease::{
            blackchpok_block_store::BlackChpokBlockStore,
            blackchpok_round_store::BlackChpokRoundStore,
            blackchpok_vote_lock::BlackChpokVoteLock,
            blackchpok_consensus_recovery::*,
            blackchpok_recovery_journal::{BlackChpokRecoveryJournal, BlackChpokRecoveryJournalError as J},
        };
        let journal_root = BlackChpokBlockTestRoot::blackchpok_new();
        let block_root = BlackChpokBlockTestRoot::blackchpok_new();
        let vote_root = BlackChpokBlockTestRoot::blackchpok_new();
        let round_root = BlackChpokBlockTestRoot::blackchpok_new();
        let next_round_root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let authority = blackchpok_key();
        let public = blackchpok_public(&authority);
        let genesis = blackchpok_chain(&actor, &keys);
        let scope = BlackChpokRecoveryScope { journal: [5;32], validator: 0, authority: &public };
        let initial = BlackChpokRecoveryJournal::blackchpok_initial(&genesis, &scope).unwrap();
        let mut journal = BlackChpokRecoveryJournal::blackchpok_claim(&journal_root.0, &genesis, &scope, initial).unwrap();
        let block = BlackChpokBlockStore::blackchpok_initial(&genesis).unwrap();
        let round = BlackChpokRoundStore::blackchpok_initial(&genesis).unwrap();
        let mut id = BlackChpokRecoveryConfirmation { revision: 1,
            identity: BlackChpokRecoveryIdentity { block, round, vote: None } };
        let reviewed = journal.blackchpok_review_next(initial, id, &block_root.0, &round_root.0,
            &vote_root.0, blackchpok_chain(&actor, &keys), None).unwrap();
        assert_eq!(reviewed.blackchpok_identity(), id.identity);
        let cert = blackchpok_recovery_envelope(&genesis, &scope, id,
            &blackchpok_sign(&authority, reviewed.blackchpok_message())).unwrap();
        drop(reviewed);
        let first = journal.blackchpok_publish(initial, id, &cert).unwrap().head;
        let proposal = genesis.blackchpok_propose(&[]).unwrap();
        let different = genesis.blackchpok_propose(&[&blackchpok_create(&actor)]).unwrap();
        let mut lock = BlackChpokVoteLock::blackchpok_claim(&vote_root.0, &genesis, 0, None).unwrap();
        let reservation = lock.blackchpok_reserve(&genesis, &proposal, 0, None).unwrap();
        drop(lock);
        id.revision = 2;
        id.identity.vote = Some(reservation.identity);
        assert!(matches!(journal.blackchpok_review_next(first, id, &block_root.0, &round_root.0,
            &vote_root.0, blackchpok_chain(&actor, &keys), None),
            Err(J::Recovery(BlackChpokRecoveryError::PendingProposalMismatch))));
        assert!(matches!(journal.blackchpok_review_next(first, id, &block_root.0, &round_root.0,
            &vote_root.0, blackchpok_chain(&actor, &keys), Some(&different)),
            Err(J::Recovery(BlackChpokRecoveryError::PendingProposalMismatch))));
        let reviewed = journal.blackchpok_review_next(first, id, &block_root.0, &round_root.0,
            &vote_root.0, blackchpok_chain(&actor, &keys), Some(&proposal)).unwrap();
        let cert = blackchpok_recovery_envelope(&genesis, &scope, id,
            &blackchpok_sign(&authority, reviewed.blackchpok_message())).unwrap();
        drop(reviewed);
        let second = journal.blackchpok_publish(first, id, &cert).unwrap().head;
        let lock = BlackChpokVoteLock::blackchpok_claim(&vote_root.0, &genesis, 0, Some(reservation.identity)).unwrap();
        let vote = lock.blackchpok_sign_reserved(&genesis, &proposal, 0, reservation.identity,
            |msg| Ok(blackchpok_sign(&keys[0], msg))).unwrap();
        let cert = genesis.blackchpok_set().blackchpok_encode_certificate(reservation.statement, &[vote]).unwrap();
        drop(lock);
        let mut store = BlackChpokBlockStore::blackchpok_claim(&block_root.0, blackchpok_chain(&actor, &keys), block).unwrap();
        let next = store.blackchpok_publish(block, &proposal, 0, &cert).unwrap().identity;
        let round = BlackChpokRoundStore::blackchpok_initial(store.blackchpok_blocks(next).unwrap()).unwrap();
        drop(store);
        id.revision = 3;
        id.identity.block = next;
        id.identity.round = round;
        let reviewed = journal.blackchpok_review_next(second, id, &block_root.0, &next_round_root.0,
            &vote_root.0, blackchpok_chain(&actor, &keys), None).unwrap();
        let cert = blackchpok_recovery_envelope(&genesis, &scope, id,
            &blackchpok_sign(&authority, reviewed.blackchpok_message())).unwrap();
        drop(reviewed);
        let third = journal.blackchpok_publish(second, id, &cert).unwrap().head;
        assert_eq!(journal.blackchpok_latest(), Ok((third, Some(id))));
    }

    #[test]
    fn blackchpok_authority_review_rejects_valid_alternative_timeout_prefix() {
        use crate::blackchpok_storage_lease::{
            blackchpok_block_store::BlackChpokBlockStore,
            blackchpok_round_store::{BlackChpokRoundStore, BlackChpokRoundStoreError},
            blackchpok_vote_lock::BlackChpokVoteLock,
            blackchpok_consensus_recovery::*,
            blackchpok_recovery_journal::{BlackChpokRecoveryJournal, BlackChpokRecoveryJournalError as J},
        };
        let journal_root = BlackChpokBlockTestRoot::blackchpok_new();
        let block_root = BlackChpokBlockTestRoot::blackchpok_new();
        let vote_root = BlackChpokBlockTestRoot::blackchpok_new();
        let first_root = BlackChpokBlockTestRoot::blackchpok_new();
        let alternate_root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let authority = blackchpok_key();
        let public = blackchpok_public(&authority);
        let genesis = blackchpok_chain(&actor, &keys);
        let scope = BlackChpokRecoveryScope { journal: [5;32], validator: 0, authority: &public };
        let initial = BlackChpokRecoveryJournal::blackchpok_initial(&genesis, &scope).unwrap();
        let mut journal = BlackChpokRecoveryJournal::blackchpok_claim(&journal_root.0, &genesis, &scope, initial).unwrap();
        let block = BlackChpokBlockStore::blackchpok_initial(&genesis).unwrap();
        let round = BlackChpokRoundStore::blackchpok_initial(&genesis).unwrap();
        let mut id = BlackChpokRecoveryConfirmation { revision: 1,
            identity: BlackChpokRecoveryIdentity { block, round, vote: None } };
        let reviewed = journal.blackchpok_review_next(initial, id, &block_root.0, &first_root.0,
            &vote_root.0, blackchpok_chain(&actor, &keys), None).unwrap();
        let cert = blackchpok_recovery_envelope(&genesis, &scope, id,
            &blackchpok_sign(&authority, reviewed.blackchpok_message())).unwrap();
        drop(reviewed);
        let first = journal.blackchpok_publish(initial, id, &cert).unwrap().head;
        let lock = BlackChpokVoteLock::blackchpok_claim(&vote_root.0, &genesis, 0, None).unwrap();
        let mut rounds = BlackChpokRoundStore::blackchpok_claim(&first_root.0, &genesis, &lock, round).unwrap();
        let mut alternate = BlackChpokRoundStore::blackchpok_claim(&alternate_root.0, &genesis, &lock, round).unwrap();
        let msg = rounds.blackchpok_timeout_message(&genesis).unwrap();
        let votes: Vec<_> = keys.iter().enumerate().map(|(index, key)| BlackChpokCommitVote {
            index: index as u16, signature: blackchpok_sign(key, &msg) }).collect();
        let cert = rounds.blackchpok_encode_timeout(&genesis, &votes[..3]).unwrap();
        let first_round = rounds.blackchpok_advance(&genesis, &lock, round, &cert).unwrap().identity;
        let cert = alternate.blackchpok_encode_timeout(&genesis, &votes[1..]).unwrap();
        let other_round = alternate.blackchpok_advance(&genesis, &lock, round, &cert).unwrap().identity;
        assert_ne!(first_round, other_round);
        let msg = alternate.blackchpok_timeout_message(&genesis).unwrap();
        let votes: Vec<_> = keys.iter().enumerate().map(|(index, key)| BlackChpokCommitVote {
            index: index as u16, signature: blackchpok_sign(key, &msg) }).collect();
        let cert = alternate.blackchpok_encode_timeout(&genesis, &votes[..3]).unwrap();
        let alternate_head = alternate.blackchpok_advance(&genesis, &lock, other_round, &cert).unwrap().identity;
        drop(alternate);
        drop(rounds);
        drop(lock);
        id.revision = 2;
        id.identity.round = first_round;
        let reviewed = journal.blackchpok_review_next(first, id, &block_root.0, &first_root.0,
            &vote_root.0, blackchpok_chain(&actor, &keys), None).unwrap();
        let cert = blackchpok_recovery_envelope(&genesis, &scope, id,
            &blackchpok_sign(&authority, reviewed.blackchpok_message())).unwrap();
        drop(reviewed);
        let second = journal.blackchpok_publish(first, id, &cert).unwrap().head;
        let mut next = id;
        next.revision = 3;
        next.identity.round = alternate_head;
        assert!(matches!(journal.blackchpok_review_next(second, next, &block_root.0, &alternate_root.0,
            &vote_root.0, blackchpok_chain(&actor, &keys), None),
            Err(J::Recovery(BlackChpokRecoveryError::Round(BlackChpokRoundStoreError::IdentityMismatch)))));
        assert_eq!(journal.blackchpok_latest(), Ok((second, Some(id))));
    }

    #[test]
    fn blackchpok_reviewed_signing_keeps_leases_and_persists_before_release() {
        use crate::blackchpok_storage_lease::{
            BlackChpokStorageLease, blackchpok_block_store::BlackChpokBlockStore,
            blackchpok_round_store::BlackChpokRoundStore,
            blackchpok_consensus_recovery::*,
            blackchpok_recovery_journal::{BlackChpokRecoveryJournal, BlackChpokRecoveryJournalError as J},
        };
        let journal_root = BlackChpokBlockTestRoot::blackchpok_new();
        let block_root = BlackChpokBlockTestRoot::blackchpok_new();
        let round_root = BlackChpokBlockTestRoot::blackchpok_new();
        let vote_root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let authority = blackchpok_key();
        let public = blackchpok_public(&authority);
        let genesis = blackchpok_chain(&actor, &keys);
        let scope = BlackChpokRecoveryScope { journal: [5;32], validator: 0, authority: &public };
        let initial = BlackChpokRecoveryJournal::blackchpok_initial(&genesis, &scope).unwrap();
        let mut journal = BlackChpokRecoveryJournal::blackchpok_claim(&journal_root.0, &genesis, &scope, initial).unwrap();
        let id = BlackChpokRecoveryConfirmation { revision: 1, identity: BlackChpokRecoveryIdentity {
            block: BlackChpokBlockStore::blackchpok_initial(&genesis).unwrap(),
            round: BlackChpokRoundStore::blackchpok_initial(&genesis).unwrap(), vote: None }};
        assert!(matches!(journal.blackchpok_sign_reviewed_next(initial, id, &journal_root.0, &round_root.0,
            &vote_root.0, blackchpok_chain(&actor, &keys), None,
            |_| panic!("overlapping root reached signer")), Err(J::RootOverlap)));
        assert!(matches!(journal.blackchpok_sign_reviewed_next(initial, id, &block_root.0, &round_root.0,
            &vote_root.0, blackchpok_chain(&actor, &keys), Some(b"unexpected"),
            |_| panic!("invalid proposal reached signer")),
            Err(J::Recovery(BlackChpokRecoveryError::PendingProposalMismatch))));
        assert!(matches!(journal.blackchpok_sign_reviewed_next(initial, id, &block_root.0, &round_root.0,
            &vote_root.0, blackchpok_chain(&actor, &keys), None, |_| Err(())), Err(J::SignerUnavailable)));
        assert!(matches!(journal.blackchpok_sign_reviewed_next(initial, id, &block_root.0, &round_root.0,
            &vote_root.0, blackchpok_chain(&actor, &keys), None,
            |msg| Ok(blackchpok_sign(&actor, msg))),
            Err(J::Certificate(BlackChpokRecoveryCertificateError::SignatureRejected))));
        assert_eq!(journal.blackchpok_latest(), Ok((initial, None)));
        assert!(!journal_root.blackchpok_path(1).exists());
        let signed = journal.blackchpok_sign_reviewed_next(initial, id, &block_root.0, &round_root.0,
            &vote_root.0, blackchpok_chain(&actor, &keys), None, |msg| {
                assert_eq!(msg, blackchpok_recovery_message(&genesis, &scope, id).unwrap());
                for root in [&block_root.0, &round_root.0, &vote_root.0, &journal_root.0] {
                    assert!(BlackChpokStorageLease::blackchpok_claim(root).is_err());
                }
                assert!(!journal_root.blackchpok_path(1).exists());
                Ok(blackchpok_sign(&authority, msg))
            }).unwrap();
        assert_eq!(std::fs::read(journal_root.blackchpok_path(1)).unwrap(), signed.certificate);
        assert_eq!(blackchpok_verify_recovery_confirmation(&genesis, &scope, id, &signed.certificate), Ok(()));
        assert_eq!(journal.blackchpok_latest(), Ok((signed.receipt.head, Some(id))));
        assert!(matches!(journal.blackchpok_sign_reviewed_next(initial, id, &block_root.0, &round_root.0,
            &vote_root.0, blackchpok_chain(&actor, &keys), None,
            |_| panic!("stale head reached signer")), Err(J::AnchorMismatch)));
        drop(journal);
        let restored = BlackChpokRecoveryJournal::blackchpok_claim(
            &journal_root.0, &genesis, &scope, signed.receipt.head).unwrap();
        assert_eq!(restored.blackchpok_latest(), Ok((signed.receipt.head, Some(id))));
    }

    #[test]
    fn blackchpok_reviewed_signing_conflicting_write_poisoned_without_receipt() {
        use crate::blackchpok_storage_lease::{
            blackchpok_block_store::BlackChpokBlockStore,
            blackchpok_round_store::BlackChpokRoundStore,
            blackchpok_consensus_recovery::*,
            blackchpok_recovery_journal::{BlackChpokRecoveryJournal, BlackChpokRecoveryJournalError as J},
        };
        use blackchpok_chain_core::blackchpok_checkpoint_store::{blackchpok_store_candidate, BlackChpokCheckpointError};
        let journal_root = BlackChpokBlockTestRoot::blackchpok_new();
        let block_root = BlackChpokBlockTestRoot::blackchpok_new();
        let round_root = BlackChpokBlockTestRoot::blackchpok_new();
        let vote_root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let authority = blackchpok_key();
        let public = blackchpok_public(&authority);
        let genesis = blackchpok_chain(&actor, &keys);
        let scope = BlackChpokRecoveryScope { journal: [5;32], validator: 0, authority: &public };
        let initial = BlackChpokRecoveryJournal::blackchpok_initial(&genesis, &scope).unwrap();
        let mut journal = BlackChpokRecoveryJournal::blackchpok_claim(&journal_root.0, &genesis, &scope, initial).unwrap();
        let id = BlackChpokRecoveryConfirmation { revision: 1, identity: BlackChpokRecoveryIdentity {
            block: BlackChpokBlockStore::blackchpok_initial(&genesis).unwrap(),
            round: BlackChpokRoundStore::blackchpok_initial(&genesis).unwrap(), vote: None }};
        // Simulate a competing, noncooperating writer in a test-only root.
        blackchpok_store_candidate(&journal_root.0, 1, b"preserve").unwrap();
        let mut called = false;
        let outcome = journal.blackchpok_sign_reviewed_next(initial, id, &block_root.0, &round_root.0,
            &vote_root.0, blackchpok_chain(&actor, &keys), None, |msg| {
                called = true;
                Ok(blackchpok_sign(&authority, msg))
            });
        assert!(called);
        assert!(matches!(outcome, Err(J::Storage(BlackChpokCheckpointError::AlreadyExists))));
        assert_eq!(journal.blackchpok_latest(), Err(J::Poisoned));
        assert!(matches!(journal.blackchpok_sign_reviewed_next(initial, id, &block_root.0, &round_root.0,
            &vote_root.0, blackchpok_chain(&actor, &keys), None,
            |_| panic!("poisoned journal reached signer")), Err(J::Poisoned)));
        assert_eq!(std::fs::read(journal_root.blackchpok_path(1)).unwrap(), b"preserve");
    }

    // Synthetic in-memory authority fixture. It deliberately does not
    // establish independent persistence or hardware-backed freshness.
    #[derive(Clone)]
    struct BlackChpokTestAnchor {
        head: std::rc::Rc<std::cell::Cell<crate::blackchpok_storage_lease::blackchpok_recovery_journal::BlackChpokRecoveryJournalHead>>,
        scope: std::rc::Rc<std::cell::Cell<Option<[u8;48]>>>,
        mode: std::rc::Rc<std::cell::Cell<u8>>,
    }

    impl crate::blackchpok_storage_lease::blackchpok_recovery_journal::BlackChpokRecoveryAnchor for BlackChpokTestAnchor {
        fn blackchpok_read_head(&mut self, scope: &[u8;48])
            -> Result<crate::blackchpok_storage_lease::blackchpok_recovery_journal::BlackChpokRecoveryJournalHead, ()> {
            match self.scope.get() {
                Some(pinned) if pinned != *scope => return Err(()),
                None => self.scope.set(Some(*scope)),
                _ => {}
            }
            if self.mode.get() == 3 { return Err(()); }
            Ok(self.head.get())
        }

        fn blackchpok_retain_head(&mut self, scope: &[u8;48],
            prior: crate::blackchpok_storage_lease::blackchpok_recovery_journal::BlackChpokRecoveryJournalHead,
            next: crate::blackchpok_storage_lease::blackchpok_recovery_journal::BlackChpokRecoveryJournalHead)
            -> Result<(), ()> {
            if self.scope.get() != Some(*scope) || self.head.get() != prior
                || prior.revision.checked_add(1) != Some(next.revision) { return Err(()); }
            match self.mode.get() {
                1 => Err(()), // failed retention
                2 => Ok(()), // false success; readback must catch it
                4 => { self.head.set(next); Err(()) } // retained, response lost
                _ => { self.head.set(next); Ok(()) }
            }
        }
    }

    fn blackchpok_test_anchor(head: crate::blackchpok_storage_lease::blackchpok_recovery_journal::BlackChpokRecoveryJournalHead)
        -> BlackChpokTestAnchor {
        use std::{cell::Cell, rc::Rc};
        BlackChpokTestAnchor { head: Rc::new(Cell::new(head)),
            scope: Rc::new(Cell::new(None)), mode: Rc::new(Cell::new(0)) }
    }

    #[test]
    fn blackchpok_authority_requires_independent_retention_before_release() {
        use crate::blackchpok_storage_lease::{
            blackchpok_block_store::BlackChpokBlockStore,
            blackchpok_round_store::BlackChpokRoundStore,
            blackchpok_consensus_recovery::*,
            blackchpok_recovery_journal::{BlackChpokRecoveryJournal, BlackChpokRecoveryAuthority,
                BlackChpokRecoveryJournalError as J},
        };
        let journal_root = BlackChpokBlockTestRoot::blackchpok_new();
        let block_root = BlackChpokBlockTestRoot::blackchpok_new();
        let round_root = BlackChpokBlockTestRoot::blackchpok_new();
        let vote_root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let authority = blackchpok_key();
        let public = blackchpok_public(&authority);
        let genesis = blackchpok_chain(&actor, &keys);
        let scope = BlackChpokRecoveryScope { journal: [5;32], validator: 0, authority: &public };
        let initial = BlackChpokRecoveryJournal::blackchpok_initial(&genesis, &scope).unwrap();
        let anchor = blackchpok_test_anchor(initial);
        let id = BlackChpokRecoveryConfirmation { revision: 1, identity: BlackChpokRecoveryIdentity {
            block: BlackChpokBlockStore::blackchpok_initial(&genesis).unwrap(),
            round: BlackChpokRoundStore::blackchpok_initial(&genesis).unwrap(), vote: None }};
        let calls = std::cell::Cell::new(0);
        let mut host = BlackChpokRecoveryAuthority::blackchpok_claim(&journal_root.0, &genesis,
            &scope, anchor.clone(), |msg: &[u8]| {
                calls.set(calls.get()+1);
                assert_eq!(anchor.head.get(), initial);
                Ok(blackchpok_sign(&authority, msg))
            }).unwrap();
        let signed = host.blackchpok_confirm_next(id, &block_root.0, &round_root.0, &vote_root.0,
            blackchpok_chain(&actor, &keys), None).unwrap();
        assert_eq!(anchor.head.get(), signed.receipt.head);
        assert_eq!(host.blackchpok_latest(), Ok((signed.receipt.head, Some(id))));
        assert_eq!(std::fs::read(journal_root.blackchpok_path(1)).unwrap(), signed.certificate);
        assert_eq!(calls.get(), 1);
        anchor.head.set(initial);
        assert!(matches!(host.blackchpok_confirm_next(id, &block_root.0, &round_root.0, &vote_root.0,
            blackchpok_chain(&actor, &keys), None), Err(J::AnchorMismatch)));
        assert_eq!(calls.get(), 1);
        assert_eq!(host.blackchpok_latest(), Err(J::Poisoned));
        drop(host);
        assert!(matches!(BlackChpokRecoveryAuthority::blackchpok_claim(&journal_root.0, &genesis,
            &scope, anchor.clone(), |_: &[u8]| -> Result<[u8;crate::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES], ()> {
                panic!("stale startup reached signer")
            }), Err(J::AnchorMismatch)));
        anchor.head.set(signed.receipt.head);
        let mut restored = BlackChpokRecoveryAuthority::blackchpok_claim(&journal_root.0, &genesis,
            &scope, anchor.clone(), |msg: &[u8]| Ok(blackchpok_sign(&authority, msg))).unwrap();
        assert_eq!(restored.blackchpok_latest(), Ok((signed.receipt.head, Some(id))));
        anchor.mode.set(3);
        assert_eq!(restored.blackchpok_latest(), Err(J::AnchorUnavailable));
        assert_eq!(restored.blackchpok_latest(), Err(J::Poisoned));
    }

    #[test]
    fn blackchpok_authority_uncertain_retention_never_releases_certificate() {
        use crate::blackchpok_storage_lease::{
            blackchpok_block_store::BlackChpokBlockStore,
            blackchpok_round_store::BlackChpokRoundStore,
            blackchpok_consensus_recovery::*,
            blackchpok_recovery_journal::{BlackChpokRecoveryJournal, BlackChpokRecoveryAuthority,
                BlackChpokRecoveryJournalError as J},
        };
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let authority = blackchpok_key();
        let public = blackchpok_public(&authority);
        let genesis = blackchpok_chain(&actor, &keys);
        let scope = BlackChpokRecoveryScope { journal: [5;32], validator: 0, authority: &public };
        let initial = BlackChpokRecoveryJournal::blackchpok_initial(&genesis, &scope).unwrap();
        let id = BlackChpokRecoveryConfirmation { revision: 1, identity: BlackChpokRecoveryIdentity {
            block: BlackChpokBlockStore::blackchpok_initial(&genesis).unwrap(),
            round: BlackChpokRoundStore::blackchpok_initial(&genesis).unwrap(), vote: None }};
        for mode in [1,2] {
            let journal_root = BlackChpokBlockTestRoot::blackchpok_new();
            let block_root = BlackChpokBlockTestRoot::blackchpok_new();
            let round_root = BlackChpokBlockTestRoot::blackchpok_new();
            let vote_root = BlackChpokBlockTestRoot::blackchpok_new();
            let anchor = blackchpok_test_anchor(initial);
            anchor.mode.set(mode);
            let calls = std::cell::Cell::new(0);
            let mut host = BlackChpokRecoveryAuthority::blackchpok_claim(&journal_root.0, &genesis,
                &scope, anchor.clone(), |msg: &[u8]| {
                    calls.set(calls.get()+1);
                    Ok(blackchpok_sign(&authority, msg))
                }).unwrap();
            assert!(matches!(host.blackchpok_confirm_next(id, &block_root.0, &round_root.0, &vote_root.0,
                blackchpok_chain(&actor, &keys), None), Err(J::AnchorRetentionUncertain)));
            assert_eq!(anchor.head.get(), initial);
            assert_eq!(calls.get(), 1);
            assert_eq!(host.blackchpok_latest(), Err(J::Poisoned));
            assert!(matches!(host.blackchpok_confirm_next(id, &block_root.0, &round_root.0, &vote_root.0,
                blackchpok_chain(&actor, &keys), None), Err(J::Poisoned)));
            assert_eq!(calls.get(), 1);
            let preserved = std::fs::read(journal_root.blackchpok_path(1)).unwrap();
            assert_eq!(blackchpok_verify_recovery_confirmation(&genesis, &scope, id, &preserved), Ok(()));
            drop(host);
            assert!(matches!(BlackChpokRecoveryAuthority::blackchpok_claim(&journal_root.0, &genesis,
                &scope, anchor.clone(), |msg: &[u8]| Ok(blackchpok_sign(&authority, msg))), Err(J::AnchorMismatch)));
            assert_eq!(std::fs::read(journal_root.blackchpok_path(1)).unwrap(), preserved);
        }
    }

    #[test]
    fn blackchpok_authority_recovers_retained_receipt_without_signing_again() {
        use crate::blackchpok_storage_lease::{
            blackchpok_block_store::BlackChpokBlockStore,
            blackchpok_round_store::BlackChpokRoundStore,
            blackchpok_consensus_recovery::*,
            blackchpok_recovery_journal::{BlackChpokRecoveryJournal, BlackChpokRecoveryAuthority,
                BlackChpokRecoveryJournalError as J},
        };
        let journal_root = BlackChpokBlockTestRoot::blackchpok_new();
        let block_root = BlackChpokBlockTestRoot::blackchpok_new();
        let round_root = BlackChpokBlockTestRoot::blackchpok_new();
        let vote_root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let authority = blackchpok_key();
        let public = blackchpok_public(&authority);
        let genesis = blackchpok_chain(&actor, &keys);
        let scope = BlackChpokRecoveryScope { journal: [5;32], validator: 0, authority: &public };
        let initial = BlackChpokRecoveryJournal::blackchpok_initial(&genesis, &scope).unwrap();
        let anchor = blackchpok_test_anchor(initial);
        anchor.mode.set(4);
        let id = BlackChpokRecoveryConfirmation { revision: 1, identity: BlackChpokRecoveryIdentity {
            block: BlackChpokBlockStore::blackchpok_initial(&genesis).unwrap(),
            round: BlackChpokRoundStore::blackchpok_initial(&genesis).unwrap(), vote: None }};
        let calls = std::cell::Cell::new(0);
        let mut host = BlackChpokRecoveryAuthority::blackchpok_claim(&journal_root.0, &genesis,
            &scope, anchor.clone(), |msg: &[u8]| {
                calls.set(calls.get()+1);
                Ok(blackchpok_sign(&authority, msg))
            }).unwrap();
        assert!(matches!(host.blackchpok_confirm_next(id, &block_root.0, &round_root.0,
            &vote_root.0, blackchpok_chain(&actor, &keys), None), Err(J::AnchorRetentionUncertain)));
        let retained = anchor.head.get();
        assert_eq!(retained.revision, 1);
        assert_eq!(calls.get(), 1);
        assert_eq!(host.blackchpok_confirmed_extension(initial, retained), Err(J::Poisoned));
        let path = journal_root.blackchpok_path(1);
        let preserved = std::fs::read(&path).unwrap();
        drop(host);

        anchor.mode.set(0);
        let mut host = BlackChpokRecoveryAuthority::blackchpok_claim(&journal_root.0, &genesis,
            &scope, anchor.clone(), |_: &[u8]| -> Result<[u8;crate::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES], ()> {
                panic!("confirmed receipt retrieval reached signer")
            }).unwrap();
        let mut wrong = initial;
        wrong.digest[0] ^= 1;
        assert_eq!(host.blackchpok_confirmed_extension(wrong, retained), Err(J::AnchorMismatch));
        assert_eq!(host.blackchpok_confirmed_extension(initial, initial), Err(J::AnchorMismatch));
        assert_eq!(host.blackchpok_confirmed_extension(initial, retained), Ok(preserved.clone()));
        assert_eq!(host.blackchpok_confirmed_extension(initial, retained), Ok(preserved.clone()));
        assert_eq!(host.blackchpok_latest(), Ok((retained, Some(id))));
        assert_eq!(blackchpok_verify_recovery_confirmation(&genesis, &scope, id, &preserved), Ok(()));
        assert_eq!(std::fs::read(&path).unwrap(), preserved);
        assert_eq!(std::fs::read_dir(&journal_root.0).unwrap().count(), 2);
        assert_eq!(calls.get(), 1);
        anchor.head.set(initial);
        assert_eq!(host.blackchpok_confirmed_extension(initial, retained), Err(J::AnchorMismatch));
        assert_eq!(host.blackchpok_confirmed_extension(initial, retained), Err(J::Poisoned));
    }

    #[test]
    fn blackchpok_disk_anchor_reopens_exact_floor_and_rejects_conflicts() {
        use crate::blackchpok_storage_lease::{
            blackchpok_consensus_recovery::*,
            blackchpok_recovery_journal::{BlackChpokRecoveryJournal, BlackChpokRecoveryJournalHead},
            blackchpok_recovery_anchor_store::{BlackChpokRecoveryAnchorStore, BlackChpokAnchorStoreError as E},
        };
        let root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let authority = blackchpok_key();
        let public = blackchpok_public(&authority);
        let genesis = blackchpok_chain(&actor, &keys);
        let scope = BlackChpokRecoveryScope { journal: [5;32], validator: 0, authority: &public };
        let hash = blackchpok_recovery_scope(&genesis, &scope).unwrap();
        let initial = BlackChpokRecoveryJournal::blackchpok_initial(&genesis, &scope).unwrap();
        assert!(matches!(BlackChpokRecoveryAnchorStore::blackchpok_claim(&root.0, &genesis, &scope, initial),
            Err(E::Unprovisioned)));
        let mut store = BlackChpokRecoveryAnchorStore::blackchpok_initialize(&root.0, &genesis, &scope).unwrap();
        assert!(BlackChpokRecoveryAnchorStore::blackchpok_initialize(&root.0, &genesis, &scope).is_err());
        let first = BlackChpokRecoveryJournalHead { revision: 1, digest: [6;48] };
        let second = BlackChpokRecoveryJournalHead { revision: 2, digest: [7;48] };
        assert_eq!(store.blackchpok_compare_and_set(&hash, initial, second), Err(E::Transition));
        assert_eq!(store.blackchpok_compare_and_set(&[0;48], initial, first), Err(E::Scope));
        assert_eq!(store.blackchpok_compare_and_set(&hash, initial, first), Ok(()));
        assert_eq!(store.blackchpok_compare_and_set(&hash, initial, first), Err(E::FloorMismatch));
        assert_eq!(store.blackchpok_compare_and_set(&hash, first, second), Ok(()));
        let sync = store.blackchpok_sync_level().unwrap();
        drop(store);
        assert!(matches!(BlackChpokRecoveryAnchorStore::blackchpok_initialize(&root.0, &genesis, &scope),
            Err(E::AlreadyProvisioned)));
        let mut wrong = first;
        wrong.digest[0] ^= 1;
        assert!(matches!(BlackChpokRecoveryAnchorStore::blackchpok_claim(&root.0, &genesis, &scope, wrong),
            Err(E::FloorMismatch)));
        let store = BlackChpokRecoveryAnchorStore::blackchpok_claim(&root.0, &genesis, &scope, first).unwrap();
        assert_eq!(store.blackchpok_head(&hash), Ok(second));
        assert_eq!(store.blackchpok_sync_level(), Ok(sync));
        drop(store);
        let other = BlackChpokRecoveryScope { journal: [9;32], ..scope };
        let other_initial = BlackChpokRecoveryJournal::blackchpok_initial(&genesis, &other).unwrap();
        assert!(matches!(BlackChpokRecoveryAnchorStore::blackchpok_claim(&root.0, &genesis, &other, other_initial),
            Err(E::Layout)));
        assert_eq!(std::fs::read_dir(&root.0).unwrap().count(), 4);
    }

    #[test]
    fn blackchpok_disk_anchor_preserves_torn_or_conflicting_records() {
        use crate::blackchpok_storage_lease::{
            blackchpok_consensus_recovery::*,
            blackchpok_recovery_journal::{BlackChpokRecoveryJournal, BlackChpokRecoveryJournalHead},
            blackchpok_recovery_anchor_store::{BlackChpokRecoveryAnchorStore, BlackChpokAnchorStoreError as E},
        };
        use blackchpok_chain_core::blackchpok_checkpoint_store::{blackchpok_store_candidate, BlackChpokCheckpointError};
        let root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let authority = blackchpok_key();
        let public = blackchpok_public(&authority);
        let genesis = blackchpok_chain(&actor, &keys);
        let scope = BlackChpokRecoveryScope { journal: [5;32], validator: 0, authority: &public };
        let hash = blackchpok_recovery_scope(&genesis, &scope).unwrap();
        let initial = BlackChpokRecoveryJournal::blackchpok_initial(&genesis, &scope).unwrap();
        let mut store = BlackChpokRecoveryAnchorStore::blackchpok_initialize(&root.0, &genesis, &scope).unwrap();
        let next = BlackChpokRecoveryJournalHead { revision: 1, digest: [6;48] };
        blackchpok_store_candidate(&root.0, 2, b"torn").unwrap();
        assert_eq!(store.blackchpok_compare_and_set(&hash, initial, next),
            Err(E::Storage(BlackChpokCheckpointError::AlreadyExists)));
        assert_eq!(store.blackchpok_head(&hash), Err(E::Poisoned));
        drop(store);
        assert!(matches!(BlackChpokRecoveryAnchorStore::blackchpok_claim(&root.0, &genesis, &scope, initial),
            Err(E::Layout)));
        assert_eq!(std::fs::read(root.blackchpok_path(2)).unwrap(), b"torn");
        assert_eq!(std::fs::read_dir(&root.0).unwrap().count(), 3);
    }

    #[test]
    fn blackchpok_authority_with_disk_anchor_survives_reopen() {
        use crate::blackchpok_storage_lease::{
            blackchpok_block_store::BlackChpokBlockStore,
            blackchpok_round_store::BlackChpokRoundStore,
            blackchpok_consensus_recovery::*,
            blackchpok_recovery_journal::{BlackChpokRecoveryJournal, BlackChpokRecoveryAuthority},
            blackchpok_recovery_anchor_store::BlackChpokRecoveryAnchorStore,
        };
        let anchor_root = BlackChpokBlockTestRoot::blackchpok_new();
        let journal_root = BlackChpokBlockTestRoot::blackchpok_new();
        let block_root = BlackChpokBlockTestRoot::blackchpok_new();
        let round_root = BlackChpokBlockTestRoot::blackchpok_new();
        let vote_root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let authority = blackchpok_key();
        let public = blackchpok_public(&authority);
        let genesis = blackchpok_chain(&actor, &keys);
        let scope = BlackChpokRecoveryScope { journal: [5;32], validator: 0, authority: &public };
        let initial = BlackChpokRecoveryJournal::blackchpok_initial(&genesis, &scope).unwrap();
        let anchor = BlackChpokRecoveryAnchorStore::blackchpok_initialize(&anchor_root.0, &genesis, &scope).unwrap();
        let id = BlackChpokRecoveryConfirmation { revision: 1, identity: BlackChpokRecoveryIdentity {
            block: BlackChpokBlockStore::blackchpok_initial(&genesis).unwrap(),
            round: BlackChpokRoundStore::blackchpok_initial(&genesis).unwrap(), vote: None }};
        let mut host = BlackChpokRecoveryAuthority::blackchpok_claim(&journal_root.0, &genesis, &scope,
            anchor, |msg: &[u8]| Ok(blackchpok_sign(&authority, msg))).unwrap();
        let signed = host.blackchpok_confirm_next(id, &block_root.0, &round_root.0, &vote_root.0,
            blackchpok_chain(&actor, &keys), None).unwrap();
        drop(host);
        let anchor = BlackChpokRecoveryAnchorStore::blackchpok_claim(&anchor_root.0, &genesis, &scope, initial).unwrap();
        let mut host = BlackChpokRecoveryAuthority::blackchpok_claim(&journal_root.0, &genesis, &scope,
            anchor, |_: &[u8]| -> Result<[u8;crate::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES], ()> {
                panic!("retained disk anchor receipt reached signer")
            }).unwrap();
        assert_eq!(host.blackchpok_latest(), Ok((signed.receipt.head, Some(id))));
        assert_eq!(host.blackchpok_confirmed_extension(initial, signed.receipt.head), Ok(signed.certificate));
        assert_eq!(std::fs::read_dir(&anchor_root.0).unwrap().count(), 3);
        assert_eq!(std::fs::read_dir(&journal_root.0).unwrap().count(), 2);
    }

    #[test]
    fn blackchpok_phase_quorum_rejects_other_phase_round_and_commit() {
        use crate::blackchpok_consensus_phases::*;
        use crate::blackchpok_consensus_quorum::BlackChpokQuorumError as Q;
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let blocks = blackchpok_chain(&actor, &keys);
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        let statement = blocks.blackchpok_validate(&proposal, 0).unwrap();
        let value = BlackChpokPhaseValue::Block(statement.block);
        let prevote = BlackChpokPhaseContext::blackchpok_new(&blocks, 0, BlackChpokVotePhase::Prevote).unwrap();
        let message = prevote.blackchpok_message(value).unwrap();
        let mut votes = BlackChpokPhaseVotes::blackchpok_new(prevote);
        for index in [2usize, 0, 1] {
            assert_eq!(votes.blackchpok_submit(value, BlackChpokCommitVote {
                index: index as u16, signature: blackchpok_sign(&keys[index], &message) }),
                Ok(BlackChpokPhaseObservation::Accepted));
        }
        let certificate = votes.blackchpok_certificate(value).unwrap();
        let prevote = BlackChpokPhaseContext::blackchpok_new(&blocks, 0, BlackChpokVotePhase::Prevote).unwrap();
        assert_eq!(prevote.blackchpok_verify_certificate(value, &certificate), Ok(3));
        for (round, phase) in [(1, BlackChpokVotePhase::Prevote), (0, BlackChpokVotePhase::Precommit)] {
            let other = BlackChpokPhaseContext::blackchpok_new(&blocks, round, phase).unwrap();
            assert_eq!(other.blackchpok_verify_certificate(value, &certificate),
                Err(BlackChpokPhaseError::Quorum(Q::ScopeMismatch)));
        }
        assert_eq!(prevote.blackchpok_verify_certificate(BlackChpokPhaseValue::Nil, &certificate),
            Err(BlackChpokPhaseError::Quorum(Q::ScopeMismatch)));
        assert!(blocks.blackchpok_set().blackchpok_verify_certificate(statement, &certificate).is_err());
        assert!(prevote.blackchpok_message(BlackChpokPhaseValue::Block([0;48])).is_err());
        assert!(prevote.blackchpok_message(BlackChpokPhaseValue::Block(blocks.blackchpok_head().block)).is_err());
        let mut bad = certificate.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(prevote.blackchpok_verify_certificate(value, &bad).is_err());
        assert!(prevote.blackchpok_verify_certificate(value, &certificate[..certificate.len()-1]).is_err());
    }

    #[test]
    fn blackchpok_phase_accumulator_counts_distinct_authenticated_values_only() {
        use crate::blackchpok_consensus_phases::*;
        use crate::blackchpok_consensus_quorum::BlackChpokQuorumError as Q;
        use BlackChpokPhaseObservation as O;
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let blocks = blackchpok_chain(&actor, &keys);
        let context = BlackChpokPhaseContext::blackchpok_new(&blocks, 0, BlackChpokVotePhase::Prevote).unwrap();
        let nil = BlackChpokPhaseValue::Nil;
        let block = BlackChpokPhaseValue::Block([8;48]);
        let nil_message = context.blackchpok_message(nil).unwrap();
        let block_message = context.blackchpok_message(block).unwrap();
        let mut votes = BlackChpokPhaseVotes::blackchpok_new(context);
        let first = blackchpok_sign(&keys[0], &nil_message);
        assert_eq!(votes.blackchpok_submit(nil, BlackChpokCommitVote { index: 0, signature: [0;3309] }),
            Err(BlackChpokPhaseError::Quorum(Q::SignatureRejected { index: 0 })));
        assert_eq!(votes.blackchpok_count(nil), 0);
        assert_eq!(votes.blackchpok_submit(nil, BlackChpokCommitVote { index: 0, signature: first }), Ok(O::Accepted));
        assert_eq!(votes.blackchpok_submit(nil, BlackChpokCommitVote { index: 0, signature: first }), Ok(O::Duplicate));
        assert_eq!(votes.blackchpok_submit(block, BlackChpokCommitVote { index: 0, signature: first }),
            Err(BlackChpokPhaseError::Quorum(Q::SignatureRejected { index: 0 })));
        assert_eq!(votes.blackchpok_submit(block, BlackChpokCommitVote { index: 0,
            signature: blackchpok_sign(&keys[0], &block_message) }), Ok(O::Equivocation));
        assert_eq!(votes.blackchpok_count(block), 0);
        assert_eq!(votes.blackchpok_submit(block, BlackChpokCommitVote { index: 3,
            signature: blackchpok_sign(&keys[3], &block_message) }), Ok(O::Accepted));
        assert_eq!(votes.blackchpok_submit(nil, BlackChpokCommitVote { index: 1,
            signature: blackchpok_sign(&keys[1], &nil_message) }), Ok(O::Accepted));
        assert_eq!(votes.blackchpok_certificate(nil),
            Err(BlackChpokPhaseError::Quorum(Q::InsufficientVotes)));
        assert_eq!(votes.blackchpok_submit(nil, BlackChpokCommitVote { index: 4, signature: first }),
            Err(BlackChpokPhaseError::Quorum(Q::UnknownSigner)));
        assert_eq!(votes.blackchpok_submit(nil, BlackChpokCommitVote { index: 2,
            signature: blackchpok_sign(&keys[2], &nil_message) }), Ok(O::Accepted));
        let certificate = votes.blackchpok_certificate(nil).unwrap();
        let context = BlackChpokPhaseContext::blackchpok_new(&blocks, 0, BlackChpokVotePhase::Prevote).unwrap();
        assert_eq!(context.blackchpok_verify_certificate(nil, &certificate), Ok(3));
        assert_eq!(votes.blackchpok_count(nil), 3);
        assert_eq!(votes.blackchpok_count(block), 1);
        assert_eq!(blocks.blackchpok_head().height, 0);
    }

    fn blackchpok_phase_test_certificate(blocks: &BlackChpokReviewBlocks, keys: &[PqdsaKeyPair],
        round: u64, phase: crate::blackchpok_consensus_phases::BlackChpokVotePhase,
        value: crate::blackchpok_consensus_phases::BlackChpokPhaseValue) -> Vec<u8> {
        use crate::blackchpok_consensus_phases::*;
        let context = BlackChpokPhaseContext::blackchpok_new(blocks, round, phase).unwrap();
        let message = context.blackchpok_message(value).unwrap();
        let mut votes = BlackChpokPhaseVotes::blackchpok_new(context);
        for (index,key) in keys.iter().enumerate().skip(1).take(blocks.blackchpok_set().blackchpok_required_votes()) {
            votes.blackchpok_submit(value, BlackChpokCommitVote {
                index: index as u16, signature: blackchpok_sign(key, &message) }).unwrap();
        }
        votes.blackchpok_certificate(value).unwrap()
    }

    #[test]
    fn blackchpok_phase_lock_survives_restart_and_requires_later_proof() {
        use crate::blackchpok_consensus_phases::{BlackChpokPhaseValue as V, BlackChpokVotePhase as P};
        use crate::blackchpok_storage_lease::blackchpok_phase_lock::{BlackChpokPhaseLock, BlackChpokPhaseAction as A,
            BlackChpokPhaseLockError as L, blackchpok_phase_proposal_message};
        let root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let blocks = blackchpok_chain(&actor, &keys);
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        let different = blocks.blackchpok_propose(&[&blackchpok_create(&actor)]).unwrap();
        let initial = BlackChpokPhaseLock::blackchpok_initial(&blocks, 0).unwrap();
        let mut lock = BlackChpokPhaseLock::blackchpok_claim(&root.0, &blocks, 0, initial).unwrap();
        let (index, value, msg) = blackchpok_phase_proposal_message(&blocks, 0, &proposal, None).unwrap();
        let signature = blackchpok_sign(&keys[index as usize], &msg);
        let first = lock.blackchpok_reserve(initial, A::PrevoteBlock {
            proposal: &proposal, valid_round: None, proof: &[], proposer_signature: &signature }).unwrap().head;
        assert!(matches!(lock.blackchpok_sign_reserved(initial, |_| panic!("stale anchor reached signer")),
            Err(L::AnchorMismatch)));
        assert!(matches!(lock.blackchpok_reserve(first, A::PrevoteNil), Err(L::Order)));
        assert!(matches!(lock.blackchpok_sign_reserved(first, |msg| Ok(blackchpok_sign(&actor,msg))), Err(L::SignerRejected)));
        lock.blackchpok_sign_reserved(first, |msg| Ok(blackchpok_sign(&keys[0],msg))).unwrap();
        let proof = blackchpok_phase_test_certificate(&blocks, &keys, 0, P::Prevote, value);
        let second = lock.blackchpok_reserve(first, A::PrecommitBlock { proof: &proof }).unwrap().head;
        let V::Block(block) = value else { panic!("block expected"); };
        assert_eq!(lock.blackchpok_latest().unwrap().1.locked, Some((0, block)));
        // Synthetic signed nil quorum: represents other validators not
        // completing this block; the local block lock must survive.
        let nil = blackchpok_phase_test_certificate(&blocks, &keys, 0, P::Precommit, V::Nil);
        let third = lock.blackchpok_reserve(second, A::AdvanceNil { proof: &nil }).unwrap().head;
        assert!(matches!(lock.blackchpok_sign_reserved(third, |_| panic!("round transition reached signer")), Err(L::Order)));
        drop(lock);
        assert!(matches!(BlackChpokPhaseLock::blackchpok_claim(&root.0, &blocks, 0, second), Err(L::AnchorMismatch)));
        let mut lock = BlackChpokPhaseLock::blackchpok_claim(&root.0, &blocks, 0, third).unwrap();
        assert_eq!(lock.blackchpok_latest().unwrap().1.locked, Some((0, block)));
        let (index, other, msg) = blackchpok_phase_proposal_message(&blocks, 1, &different, None).unwrap();
        let signature = blackchpok_sign(&keys[index as usize], &msg);
        assert!(matches!(lock.blackchpok_reserve(third, A::PrevoteBlock { proposal: &different,
            valid_round: None, proof: &[], proposer_signature: &signature }), Err(L::Locked)));
        let fourth = lock.blackchpok_reserve(third, A::PrevoteNil).unwrap().head;
        let fifth = lock.blackchpok_reserve(fourth, A::PrecommitNil).unwrap().head;
        let nil = blackchpok_phase_test_certificate(&blocks, &keys, 1, P::Precommit, V::Nil);
        let sixth = lock.blackchpok_reserve(fifth, A::AdvanceNil { proof: &nil }).unwrap().head;
        assert_eq!(lock.blackchpok_latest().unwrap().1.locked, Some((0, block)));
        let (index, _, msg) = blackchpok_phase_proposal_message(&blocks, 2, &different, Some(1)).unwrap();
        let signature = blackchpok_sign(&keys[index as usize], &msg);
        let proof = blackchpok_phase_test_certificate(&blocks, &keys, 1, P::Prevote, other);
        let seventh = lock.blackchpok_reserve(sixth, A::PrevoteBlock { proposal: &different,
            valid_round: Some(1), proof: &proof, proposer_signature: &signature }).unwrap().head;
        assert_eq!(lock.blackchpok_latest().unwrap().1.locked, Some((0, block)));
        assert!(lock.blackchpok_reserve(seventh, A::PrecommitBlock { proof: &proof }).is_err());
        let proof = blackchpok_phase_test_certificate(&blocks, &keys, 2, P::Prevote, other);
        let eighth = lock.blackchpok_reserve(seventh, A::PrecommitBlock { proof: &proof }).unwrap().head;
        let V::Block(other_block) = other else { panic!("block expected"); };
        assert_eq!(lock.blackchpok_latest().unwrap().1.locked, Some((2, other_block)));
        let state = lock.blackchpok_latest().unwrap();
        drop(lock);
        let lock = BlackChpokPhaseLock::blackchpok_claim(&root.0, &blocks, 0, eighth).unwrap();
        assert_eq!(lock.blackchpok_latest().unwrap(), state);
        assert_eq!(blocks.blackchpok_head().height, 0);
    }

    #[test]
    fn blackchpok_phase_lock_refuses_unconfirmed_or_corrupt_reservations() {
        use crate::blackchpok_storage_lease::blackchpok_phase_lock::{BlackChpokPhaseLock, BlackChpokPhaseAction as A,
            BlackChpokPhaseLockError as L};
        use blackchpok_chain_core::blackchpok_checkpoint_store::{blackchpok_store_candidate, BlackChpokCheckpointError};
        let root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let blocks = blackchpok_chain(&actor, &keys);
        let initial = BlackChpokPhaseLock::blackchpok_initial(&blocks, 0).unwrap();
        let mut lock = BlackChpokPhaseLock::blackchpok_claim(&root.0, &blocks, 0, initial).unwrap();
        assert!(BlackChpokPhaseLock::blackchpok_claim(&root.0, &blocks, 0, initial).is_err());
        assert_eq!(lock.blackchpok_reserve(initial, A::PrecommitNil), Err(L::Order));
        let first = lock.blackchpok_reserve(initial, A::PrevoteNil).unwrap().head;
        let before = std::fs::read(root.blackchpok_path(1)).unwrap();
        blackchpok_store_candidate(&root.0, 2, b"preserve").unwrap();
        assert_eq!(lock.blackchpok_reserve(first, A::PrecommitNil),
            Err(L::Storage(BlackChpokCheckpointError::AlreadyExists)));
        assert_eq!(lock.blackchpok_latest(), Err(L::Poisoned));
        assert!(matches!(lock.blackchpok_sign_reserved(first, |_| panic!("poisoned reached signer")), Err(L::Poisoned)));
        drop(lock);
        assert_eq!(std::fs::read(root.blackchpok_path(1)).unwrap(), before);
        assert_eq!(std::fs::read(root.blackchpok_path(2)).unwrap(), b"preserve");
        assert!(matches!(BlackChpokPhaseLock::blackchpok_claim(&root.0, &blocks, 0, first), Err(L::AnchorMismatch)));
        let wrong = crate::blackchpok_storage_lease::blackchpok_phase_lock::BlackChpokPhaseLockHead {
            revision: 2, digest: [1;48] };
        assert!(matches!(BlackChpokPhaseLock::blackchpok_claim(&root.0, &blocks, 0, wrong), Err(L::Layout)));
    }

    #[test]
    fn blackchpok_phase_review_accepts_exact_two_phase_history() {
        use crate::blackchpok_consensus_phases::{BlackChpokPhaseValue as V, BlackChpokVotePhase as P};
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let mut a = BlackChpokPhaseReview::blackchpok_new(blackchpok_chain(&actor, &keys)).unwrap();
        let mut b = BlackChpokPhaseReview::blackchpok_new(blackchpok_chain(&actor, &keys)).unwrap();
        let first = blackchpok_create(&actor);
        let second = blackchpok_frame(&actor, 1, BlackChpokOperation::Transfer {
            asset: BLACKCHPOK_ASSET, recipient: [2;32], amount: 30 });
        for frame in [&first, &second] {
            let blocks = a.blackchpok_blocks();
            let proposal = blocks.blackchpok_propose(&[frame]).unwrap();
            let value = V::Block(blocks.blackchpok_validate(&proposal, 1).unwrap().block);
            let prevote = blackchpok_phase_test_certificate(blocks, &keys, 1, P::Prevote, value);
            let precommit = blackchpok_phase_test_certificate(blocks, &keys, 1, P::Precommit, value);
            let head = a.blackchpok_accept(&proposal, 1, &prevote, &precommit).unwrap();
            assert_eq!(b.blackchpok_accept(&proposal, 1, &prevote, &precommit), Ok(head));
            assert!(a.blackchpok_accept(&proposal, 1, &prevote, &precommit).is_err());
            assert_eq!(a.blackchpok_blocks().blackchpok_head(), head);
        }
        assert_eq!(a.blackchpok_blocks().blackchpok_head().height, 2);
        assert_eq!(a.blackchpok_blocks().blackchpok_ledger(), b.blackchpok_blocks().blackchpok_ledger());
        assert_eq!(a.blackchpok_blocks().blackchpok_ledger().blackchpok_balance(BLACKCHPOK_ASSET, [2;32]), 30);
    }

    #[test]
    fn blackchpok_phase_review_rejects_mixed_evidence_and_legacy_certificate() {
        use crate::blackchpok_consensus_phases::{BlackChpokPhaseValue as V, BlackChpokVotePhase as P};
        use BlackChpokPhaseReviewError as R;
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let mut review = BlackChpokPhaseReview::blackchpok_new(blackchpok_chain(&actor, &keys)).unwrap();
        let blocks = review.blackchpok_blocks();
        let genesis = blocks.blackchpok_head();
        let proposal = blocks.blackchpok_propose(&[&blackchpok_create(&actor)]).unwrap();
        let statement = blocks.blackchpok_validate(&proposal, 0).unwrap();
        let value = V::Block(statement.block);
        let prevote = blackchpok_phase_test_certificate(blocks, &keys, 0, P::Prevote, value);
        let precommit = blackchpok_phase_test_certificate(blocks, &keys, 0, P::Precommit, value);
        let wrong_round = blackchpok_phase_test_certificate(blocks, &keys, 1, P::Precommit, value);
        let nil = blackchpok_phase_test_certificate(blocks, &keys, 0, P::Precommit, V::Nil);
        let other = blocks.blackchpok_propose(&[]).unwrap();
        let other_value = V::Block(blocks.blackchpok_validate(&other, 0).unwrap().block);
        let other_commit = blackchpok_phase_test_certificate(blocks, &keys, 0, P::Precommit, other_value);
        let legacy = blackchpok_cert(blocks.blackchpok_set(), &keys, statement);
        for wrong in [&wrong_round, &nil, &other_commit, &prevote, &legacy] {
            assert!(matches!(review.blackchpok_accept(&proposal, 0, &prevote, wrong), Err(R::Precommit(_))));
            assert_eq!(review.blackchpok_blocks().blackchpok_head(), genesis);
        }
        assert!(matches!(review.blackchpok_accept(&proposal, 0, &legacy, &precommit), Err(R::Prevote(_))));
        let mut broken = precommit.clone();
        *broken.last_mut().unwrap() ^= 1;
        assert!(matches!(review.blackchpok_accept(&proposal, 0, &prevote, &broken), Err(R::Precommit(_))));
        assert_eq!(review.blackchpok_blocks().blackchpok_ledger(),
            blackchpok_chain(&actor, &keys).blackchpok_ledger());
        let mut legacy_blocks = blackchpok_chain(&actor, &keys);
        assert!(legacy_blocks.blackchpok_accept_review(&proposal, 0, &precommit).is_err());
        legacy_blocks.blackchpok_accept_review(&proposal, 0, &legacy).unwrap();
        assert!(matches!(BlackChpokPhaseReview::blackchpok_new(legacy_blocks), Err(R::NotGenesis)));
        assert_eq!(review.blackchpok_accept(&proposal, 0, &prevote, &precommit).unwrap().height, 1);
    }

    #[test]
    fn blackchpok_phase_review_reexecutes_even_when_both_quorums_are_signed() {
        use crate::blackchpok_consensus_phases::{BlackChpokPhaseValue as V, BlackChpokVotePhase as P};
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let mut review = BlackChpokPhaseReview::blackchpok_new(blackchpok_chain(&actor, &keys)).unwrap();
        let blocks = review.blackchpok_blocks();
        let genesis = blocks.blackchpok_head();
        let mut proposal = blocks.blackchpok_propose(&[&blackchpok_create(&actor)]).unwrap();
        // Mutate the claimed resulting state without altering valid signed transactions.
        proposal[blocks.blackchpok_prefix().unwrap().len()] ^= 1;
        let value = V::Block(blackchpok_block_digest(&proposal));
        let prevote = blackchpok_phase_test_certificate(blocks, &keys, 0, P::Prevote, value);
        let precommit = blackchpok_phase_test_certificate(blocks, &keys, 0, P::Precommit, value);
        assert_eq!(review.blackchpok_accept(&proposal, 0, &prevote, &precommit),
            Err(BlackChpokPhaseReviewError::Block(BlackChpokBlockError::StateMismatch)));
        assert_eq!(review.blackchpok_blocks().blackchpok_head(), genesis);
        assert_eq!(review.blackchpok_blocks().blackchpok_ledger(),
            blackchpok_chain(&actor, &keys).blackchpok_ledger());
    }

    #[test]
    fn blackchpok_phase_archive_persists_and_replays_exact_dual_quorums() {
        use crate::blackchpok_consensus_phases::{BlackChpokPhaseValue as V, BlackChpokVotePhase as P};
        use crate::blackchpok_storage_lease::{
            blackchpok_phase_block_store::{BlackChpokPhaseBlockStore, BlackChpokPhaseBlockStoreError as E,
                BLACKCHPOK_PHASE_RECORD_MAX},
            blackchpok_block_store::BlackChpokBlockStore,
        };
        use blackchpok_chain_core::blackchpok_chain_replay::BLACKCHPOK_REPLAY_MAX_BYTES;
        assert!(BLACKCHPOK_PHASE_RECORD_MAX <= BLACKCHPOK_REPLAY_MAX_BYTES);
        let root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let genesis = blackchpok_chain(&actor, &keys);
        let initial = BlackChpokPhaseBlockStore::blackchpok_initial(&genesis).unwrap();
        assert_ne!(initial.record_digest, BlackChpokBlockStore::blackchpok_initial(&genesis).unwrap().record_digest);
        let mut store = BlackChpokPhaseBlockStore::blackchpok_claim(&root.0, genesis, initial).unwrap();
        let mut head = initial;
        let create = blackchpok_create(&actor);
        let transfer = blackchpok_frame(&actor, 1, BlackChpokOperation::Transfer {
            asset: BLACKCHPOK_ASSET, recipient: [2;32], amount: 30 });
        for frame in [&create, &transfer] {
            let blocks = store.blackchpok_blocks(head).unwrap();
            let proposal = blocks.blackchpok_propose(&[frame]).unwrap();
            let value = V::Block(blocks.blackchpok_validate(&proposal, 1).unwrap().block);
            let prevote = blackchpok_phase_test_certificate(blocks, &keys, 1, P::Prevote, value);
            let precommit = blackchpok_phase_test_certificate(blocks, &keys, 1, P::Precommit, value);
            assert!(matches!(store.blackchpok_publish(head, &proposal, 1, &prevote, &prevote),
                Err(E::Review(BlackChpokPhaseReviewError::Precommit(_)))));
            assert!(!root.blackchpok_path(head.head.height+1).exists());
            let prior = head;
            head = store.blackchpok_publish(head, &proposal, 1, &prevote, &precommit).unwrap().identity;
            assert!(root.blackchpok_path(head.head.height).exists());
            assert!(matches!(store.blackchpok_publish(prior, &proposal, 1, &prevote, &precommit), Err(E::IdentityMismatch)));
        }
        assert_eq!(store.blackchpok_blocks(head).unwrap().blackchpok_ledger()
            .blackchpok_balance(BLACKCHPOK_ASSET, [2;32]), 30);
        drop(store);
        assert!(matches!(BlackChpokPhaseBlockStore::blackchpok_claim(&root.0,
            blackchpok_chain(&actor, &keys), initial), Err(E::IdentityMismatch)));
        let mut wrong = head;
        wrong.record_digest[0] ^= 1;
        assert!(matches!(BlackChpokPhaseBlockStore::blackchpok_claim(&root.0,
            blackchpok_chain(&actor, &keys), wrong), Err(E::IdentityMismatch)));
        let restored = BlackChpokPhaseBlockStore::blackchpok_claim(&root.0, blackchpok_chain(&actor, &keys), head).unwrap();
        assert_eq!(restored.blackchpok_identity(), Ok(head));
        assert_eq!(restored.blackchpok_blocks(head).unwrap().blackchpok_ledger()
            .blackchpok_balance(BLACKCHPOK_ASSET, [2;32]), 30);
        assert_eq!(std::fs::read_dir(&root.0).unwrap().count(), 3);
    }

    #[test]
    fn blackchpok_phase_archive_rejects_rehashed_invalid_certificate() {
        use crate::blackchpok_consensus_phases::{BlackChpokPhaseValue as V, BlackChpokVotePhase as P};
        use crate::blackchpok_storage_lease::blackchpok_phase_block_store::{
            BlackChpokPhaseBlockStore, BlackChpokPhaseBlockStoreError as E};
        let root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let genesis = blackchpok_chain(&actor, &keys);
        let initial = BlackChpokPhaseBlockStore::blackchpok_initial(&genesis).unwrap();
        let mut store = BlackChpokPhaseBlockStore::blackchpok_claim(&root.0, genesis, initial).unwrap();
        let blocks = store.blackchpok_blocks(initial).unwrap();
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        let value = V::Block(blocks.blackchpok_validate(&proposal, 0).unwrap().block);
        let prevote = blackchpok_phase_test_certificate(blocks, &keys, 0, P::Prevote, value);
        let precommit = blackchpok_phase_test_certificate(blocks, &keys, 0, P::Precommit, value);
        let mut identity = store.blackchpok_publish(initial, &proposal, 0, &prevote, &precommit).unwrap().identity;
        drop(store);
        let path = root.blackchpok_path(1);
        let mut record = std::fs::read(&path).unwrap();
        let end = record.len()-48;
        record[end-1] ^= 1;
        let hash = blackchpok_block_digest(&record[..end]);
        record[end..].copy_from_slice(&hash);
        identity.record_digest = hash;
        // Test-only corruption with matching checksum and supplied identity.
        std::fs::write(&path, &record).unwrap();
        assert!(matches!(BlackChpokPhaseBlockStore::blackchpok_claim(&root.0,
            blackchpok_chain(&actor, &keys), identity),
            Err(E::Review(BlackChpokPhaseReviewError::Precommit(_)))));
        assert_eq!(std::fs::read(&path).unwrap(), record);
        std::fs::write(&path, &record[..end-1]).unwrap();
        assert!(BlackChpokPhaseBlockStore::blackchpok_claim(&root.0,
            blackchpok_chain(&actor, &keys), identity).is_err());
    }

    #[test]
    fn blackchpok_phase_archive_uncertain_write_preserves_evidence() {
        use crate::blackchpok_consensus_phases::{BlackChpokPhaseValue as V, BlackChpokVotePhase as P};
        use crate::blackchpok_storage_lease::blackchpok_phase_block_store::{
            BlackChpokPhaseBlockStore, BlackChpokPhaseBlockStoreError as E};
        use blackchpok_chain_core::blackchpok_checkpoint_store::{blackchpok_store_candidate, BlackChpokCheckpointError};
        let root = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let genesis = blackchpok_chain(&actor, &keys);
        let initial = BlackChpokPhaseBlockStore::blackchpok_initial(&genesis).unwrap();
        let mut store = BlackChpokPhaseBlockStore::blackchpok_claim(&root.0, genesis, initial).unwrap();
        assert!(BlackChpokPhaseBlockStore::blackchpok_claim(&root.0, blackchpok_chain(&actor, &keys), initial).is_err());
        let blocks = store.blackchpok_blocks(initial).unwrap();
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        let value = V::Block(blocks.blackchpok_validate(&proposal, 0).unwrap().block);
        let prevote = blackchpok_phase_test_certificate(blocks, &keys, 0, P::Prevote, value);
        let precommit = blackchpok_phase_test_certificate(blocks, &keys, 0, P::Precommit, value);
        blackchpok_store_candidate(&root.0, 1, b"preserve").unwrap();
        assert_eq!(store.blackchpok_publish(initial, &proposal, 0, &prevote, &precommit),
            Err(E::Storage(BlackChpokCheckpointError::AlreadyExists)));
        assert_eq!(store.blackchpok_identity(), Err(E::Poisoned));
        assert!(matches!(store.blackchpok_blocks(initial), Err(E::Poisoned)));
        assert_eq!(std::fs::read(root.blackchpok_path(1)).unwrap(), b"preserve");
        drop(store);
        assert!(matches!(BlackChpokPhaseBlockStore::blackchpok_claim(&root.0,
            blackchpok_chain(&actor, &keys), initial), Err(E::IdentityMismatch)));
        assert_eq!(std::fs::read(root.blackchpok_path(1)).unwrap(), b"preserve");
    }

    #[test]
    fn blackchpok_phase_archive_authority_retains_and_reopens_from_floor() {
        use crate::blackchpok_consensus_phases::{BlackChpokPhaseValue as V, BlackChpokVotePhase as P};
        use crate::blackchpok_storage_lease::blackchpok_phase_block_store::{
            BlackChpokPhaseArchiveAuthority as A, BlackChpokPhaseArchiveFloor, BlackChpokPhaseArchiveError as E};
        let archive = BlackChpokBlockTestRoot::blackchpok_new();
        let anchor = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        assert!(matches!(A::blackchpok_initialize(&archive.0, &archive.0, blackchpok_chain(&actor, &keys)),
            Err(E::RootOverlap)));
        let mut host = A::blackchpok_initialize(&archive.0, &anchor.0, blackchpok_chain(&actor, &keys)).unwrap();
        let floor = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(host.blackchpok_identity().unwrap());
        let blocks = host.blackchpok_blocks().unwrap();
        let proposal = blocks.blackchpok_propose(&[&blackchpok_create(&actor)]).unwrap();
        let value = V::Block(blocks.blackchpok_validate(&proposal, 0).unwrap().block);
        let prevote = blackchpok_phase_test_certificate(blocks, &keys, 0, P::Prevote, value);
        let precommit = blackchpok_phase_test_certificate(blocks, &keys, 0, P::Precommit, value);
        assert!(host.blackchpok_publish(&proposal, 0, &prevote, &prevote).is_err());
        assert!(!archive.blackchpok_path(1).exists());
        assert!(!anchor.blackchpok_path(2).exists());
        let receipt = host.blackchpok_publish(&proposal, 0, &prevote, &precommit).unwrap();
        let retained = receipt.block.identity;
        assert_eq!(host.blackchpok_identity(), Ok(retained));
        assert!(archive.blackchpok_path(1).exists());
        assert!(anchor.blackchpok_path(2).exists());
        drop(host);
        assert!(A::blackchpok_initialize(&archive.0, &anchor.0, blackchpok_chain(&actor, &keys)).is_err());
        let mut wrong = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(retained);
        wrong.record_digest[0] ^= 1;
        assert!(A::blackchpok_claim(&archive.0, &anchor.0, blackchpok_chain(&actor, &keys), wrong).is_err());
        let restored = A::blackchpok_claim(&archive.0, &anchor.0, blackchpok_chain(&actor, &keys), floor).unwrap();
        assert_eq!(restored.blackchpok_identity(), Ok(retained));
        assert_eq!(restored.blackchpok_blocks().unwrap().blackchpok_head(), retained.head);
    }

    #[test]
    fn blackchpok_phase_archive_authority_uncertain_anchor_preserves_both_records() {
        use crate::blackchpok_consensus_phases::{BlackChpokPhaseValue as V, BlackChpokVotePhase as P};
        use crate::blackchpok_storage_lease::blackchpok_phase_block_store::{
            BlackChpokPhaseArchiveAuthority as A, BlackChpokPhaseArchiveFloor, BlackChpokPhaseArchiveError as E};
        use blackchpok_chain_core::blackchpok_checkpoint_store::blackchpok_store_candidate;
        let archive = BlackChpokBlockTestRoot::blackchpok_new();
        let anchor = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let mut host = A::blackchpok_initialize(&archive.0, &anchor.0, blackchpok_chain(&actor, &keys)).unwrap();
        let floor = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(host.blackchpok_identity().unwrap());
        let blocks = host.blackchpok_blocks().unwrap();
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        let value = V::Block(blocks.blackchpok_validate(&proposal, 0).unwrap().block);
        let prevote = blackchpok_phase_test_certificate(blocks, &keys, 0, P::Prevote, value);
        let precommit = blackchpok_phase_test_certificate(blocks, &keys, 0, P::Precommit, value);
        // Synthetic noncooperating writer: retain the evidence, never replace.
        blackchpok_store_candidate(&anchor.0, 2, b"preserve").unwrap();
        assert_eq!(host.blackchpok_publish(&proposal, 0, &prevote, &precommit), Err(E::RetentionUncertain));
        assert_eq!(host.blackchpok_identity(), Err(E::Poisoned));
        assert!(matches!(host.blackchpok_blocks(), Err(E::Poisoned)));
        assert_eq!(host.blackchpok_publish(&proposal, 0, &prevote, &precommit), Err(E::Poisoned));
        let primary = std::fs::read(archive.blackchpok_path(1)).unwrap();
        drop(host);
        assert!(A::blackchpok_claim(&archive.0, &anchor.0, blackchpok_chain(&actor, &keys), floor).is_err());
        assert_eq!(std::fs::read(archive.blackchpok_path(1)).unwrap(), primary);
        assert_eq!(std::fs::read(anchor.blackchpok_path(2)).unwrap(), b"preserve");
    }

    #[test]
    fn blackchpok_phase_archive_authority_refuses_unretained_primary_suffix() {
        use crate::blackchpok_consensus_phases::{BlackChpokPhaseValue as V, BlackChpokVotePhase as P};
        use crate::blackchpok_storage_lease::blackchpok_phase_block_store::{
            BlackChpokPhaseArchiveAuthority as A, BlackChpokPhaseArchiveFloor, BlackChpokPhaseArchiveError as E,
            BlackChpokPhaseBlockStore as S, BlackChpokPhaseBlockStoreError as B};
        let archive = BlackChpokBlockTestRoot::blackchpok_new();
        let anchor = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let host = A::blackchpok_initialize(&archive.0, &anchor.0, blackchpok_chain(&actor, &keys)).unwrap();
        let initial = host.blackchpok_identity().unwrap();
        let floor = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(initial);
        drop(host);
        // Model interruption between primary sync and anchor retention.
        let mut store = S::blackchpok_claim(&archive.0, blackchpok_chain(&actor, &keys), initial).unwrap();
        let blocks = store.blackchpok_blocks(initial).unwrap();
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        let value = V::Block(blocks.blackchpok_validate(&proposal, 0).unwrap().block);
        let prevote = blackchpok_phase_test_certificate(blocks, &keys, 0, P::Prevote, value);
        let precommit = blackchpok_phase_test_certificate(blocks, &keys, 0, P::Precommit, value);
        store.blackchpok_publish(initial, &proposal, 0, &prevote, &precommit).unwrap();
        drop(store);
        let primary = std::fs::read(archive.blackchpok_path(1)).unwrap();
        assert!(matches!(A::blackchpok_claim(&archive.0, &anchor.0, blackchpok_chain(&actor, &keys), floor),
            Err(E::Archive(B::IdentityMismatch))));
        assert_eq!(std::fs::read(archive.blackchpok_path(1)).unwrap(), primary);
        assert!(!anchor.blackchpok_path(2).exists());
    }

    #[test]
    fn blackchpok_signer_authority_advances_only_through_retained_blocks() {
        use crate::blackchpok_consensus_phases::{BlackChpokPhaseValue as V, BlackChpokVotePhase as P,
            BlackChpokPhaseContext};
        use crate::blackchpok_storage_lease::{
            blackchpok_phase_block_store::{BlackChpokPhaseArchiveAuthority as A, BlackChpokPhaseArchiveFloor,
                BlackChpokPhaseSignerAuthority as S, BlackChpokPhaseSignerError as E},
            blackchpok_phase_lock::{BlackChpokPhaseAction as L, BlackChpokPhaseLockError},
        };
        let archive = BlackChpokBlockTestRoot::blackchpok_new();
        let anchor = BlackChpokBlockTestRoot::blackchpok_new();
        let signer_anchor = BlackChpokBlockTestRoot::blackchpok_new();
        let phase0 = BlackChpokBlockTestRoot::blackchpok_new();
        let phase1 = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let host = A::blackchpok_initialize(&archive.0, &anchor.0, blackchpok_chain(&actor, &keys)).unwrap();
        let calls = std::cell::Cell::new(0);
        let mut signer = S::blackchpok_initialize(host, 0, &signer_anchor.0, &phase0.0, |msg: &[u8]| {
            calls.set(calls.get()+1);
            Ok(blackchpok_sign(&keys[0], msg))
        }).unwrap();
        let initial = signer.blackchpok_floor().unwrap();
        assert!(matches!(signer.blackchpok_reserve(initial, &signer_anchor.0, L::PrevoteNil), Err(E::RootOverlap)));
        let reserved = signer.blackchpok_reserve(initial, &phase0.0, L::PrevoteNil).unwrap().floor;
        assert!(matches!(signer.blackchpok_sign_reserved(initial, &phase0.0), Err(E::FloorMismatch)));
        let vote = signer.blackchpok_sign_reserved(reserved, &phase0.0).unwrap();
        let blocks = signer.blackchpok_blocks().unwrap();
        let message = BlackChpokPhaseContext::blackchpok_new(blocks, 0, P::Prevote).unwrap()
            .blackchpok_message(V::Nil).unwrap();
        assert_eq!(vote.index, 0);
        assert!(crate::blackchpok_verify_mldsa65(&blocks.blackchpok_set().blackchpok_member(0).unwrap().public,
            &message, &vote.signature).is_ok());
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        let value = V::Block(blocks.blackchpok_validate(&proposal, 0).unwrap().block);
        let prevote = blackchpok_phase_test_certificate(blocks, &keys, 0, P::Prevote, value);
        let precommit = blackchpok_phase_test_certificate(blocks, &keys, 0, P::Precommit, value);
        let next = signer.blackchpok_advance(reserved, &phase0.0, &proposal, 0, &prevote, &precommit).unwrap().floor;
        assert_eq!(next.archive.head.height, 1);
        assert_eq!(next.phase.revision, 0);
        assert_eq!(next.revision, reserved.revision + 1);
        assert!(matches!(signer.blackchpok_sign_reserved(reserved, &phase0.0), Err(E::FloorMismatch)));
        assert!(matches!(signer.blackchpok_reserve(next, &phase0.0, L::PrevoteNil),
            Err(E::Lock(BlackChpokPhaseLockError::AnchorMismatch))));
        let next_vote = signer.blackchpok_reserve(next, &phase1.0, L::PrevoteNil).unwrap().floor;
        let vote = signer.blackchpok_sign_reserved(next_vote, &phase1.0).unwrap();
        let blocks = signer.blackchpok_blocks().unwrap();
        let new_message = BlackChpokPhaseContext::blackchpok_new(blocks, 0, P::Prevote).unwrap()
            .blackchpok_message(V::Nil).unwrap();
        assert_ne!(message, new_message);
        assert!(crate::blackchpok_verify_mldsa65(&blocks.blackchpok_set().blackchpok_member(0).unwrap().public,
            &message, &vote.signature).is_err());
        assert_eq!(calls.get(), 2);
        drop(signer);
        let archive_floor = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(next_vote.archive);
        let host = A::blackchpok_claim(&archive.0, &anchor.0, blackchpok_chain(&actor, &keys), archive_floor).unwrap();
        assert!(matches!(S::blackchpok_claim(host, 0, &signer_anchor.0, &phase1.0, next,
            |msg: &[u8]| Ok(blackchpok_sign(&keys[0], msg))), Err(E::FloorMismatch)));
        let host = A::blackchpok_claim(&archive.0, &anchor.0, blackchpok_chain(&actor, &keys), archive_floor).unwrap();
        let restored = S::blackchpok_claim(host, 0, &signer_anchor.0, &phase1.0, next_vote,
            |msg: &[u8]| Ok(blackchpok_sign(&keys[0], msg))).unwrap();
        assert_eq!(restored.blackchpok_floor(), Ok(next_vote));
    }

    #[test]
    fn blackchpok_signer_authority_refuses_unretained_reservation() {
        use crate::blackchpok_storage_lease::{
            blackchpok_phase_block_store::{BlackChpokPhaseArchiveAuthority as A, BlackChpokPhaseArchiveFloor,
                BlackChpokPhaseSignerAuthority as S, BlackChpokPhaseSignerError as E},
            blackchpok_phase_lock::BlackChpokPhaseAction as L,
        };
        use blackchpok_chain_core::blackchpok_checkpoint_store::blackchpok_store_candidate;
        let archive = BlackChpokBlockTestRoot::blackchpok_new();
        let anchor = BlackChpokBlockTestRoot::blackchpok_new();
        let signer_anchor = BlackChpokBlockTestRoot::blackchpok_new();
        let phase = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let host = A::blackchpok_initialize(&archive.0, &anchor.0, blackchpok_chain(&actor, &keys)).unwrap();
        let mut signer = S::blackchpok_initialize(host, 0, &signer_anchor.0, &phase.0,
            |_: &[u8]| -> Result<[u8;crate::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES], ()> {
                panic!("unretained reservation reached signer")
            }).unwrap();
        let floor = signer.blackchpok_floor().unwrap();
        blackchpok_store_candidate(&signer_anchor.0, 2, b"preserve").unwrap();
        assert_eq!(signer.blackchpok_reserve(floor, &phase.0, L::PrevoteNil), Err(E::RetentionUncertain));
        assert_eq!(signer.blackchpok_floor(), Err(E::Poisoned));
        assert!(matches!(signer.blackchpok_sign_reserved(floor, &phase.0), Err(E::Poisoned)));
        let preserved = std::fs::read(phase.blackchpok_path(1)).unwrap();
        drop(signer);
        let host = A::blackchpok_claim(&archive.0, &anchor.0, blackchpok_chain(&actor, &keys),
            BlackChpokPhaseArchiveFloor::blackchpok_from_identity(floor.archive)).unwrap();
        assert!(S::blackchpok_claim(host, 0, &signer_anchor.0, &phase.0, floor,
            |msg: &[u8]| Ok(blackchpok_sign(&keys[0], msg))).is_err());
        assert_eq!(std::fs::read(phase.blackchpok_path(1)).unwrap(), preserved);
        assert_eq!(std::fs::read(signer_anchor.blackchpok_path(2)).unwrap(), b"preserve");
    }

    #[test]
    fn blackchpok_mixed_precommits_restore_round_progress_without_unlocking() {
        use crate::blackchpok_consensus_phases::{BlackChpokPhaseValue as V, BlackChpokVotePhase as P,
            BlackChpokPhaseContext, BlackChpokPhaseVotes, BlackChpokPhaseError};
        use crate::blackchpok_storage_lease::blackchpok_phase_lock::{BlackChpokPhaseLock, BlackChpokPhaseAction as A,
            BlackChpokPhaseLockError as L, blackchpok_phase_proposal_message};
        use crate::blackchpok_consensus_quorum::BlackChpokQuorumError as Q;
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let blocks = blackchpok_chain(&actor, &keys);
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        let different = blocks.blackchpok_propose(&[&blackchpok_create(&actor)]).unwrap();
        let (_, value, message) = blackchpok_phase_proposal_message(&blocks, 0, &proposal, None).unwrap();
        let signature = blackchpok_sign(&keys[0], &message);
        let roots: Vec<_> = (0..3).map(|_| BlackChpokBlockTestRoot::blackchpok_new()).collect();
        let mut locks: Vec<_> = roots.iter().enumerate().map(|(i, root)| {
            let index = (i+1) as u16;
            let head = BlackChpokPhaseLock::blackchpok_initial(&blocks, index).unwrap();
            BlackChpokPhaseLock::blackchpok_claim(&root.0, &blocks, index, head).unwrap()
        }).collect();
        let mut prevotes = BlackChpokPhaseVotes::blackchpok_new(
            BlackChpokPhaseContext::blackchpok_new(&blocks, 0, P::Prevote).unwrap());
        for (i, lock) in locks.iter_mut().enumerate() {
            let head = lock.blackchpok_latest().unwrap().0;
            let head = lock.blackchpok_reserve(head, A::PrevoteBlock { proposal: &proposal,
                valid_round: None, proof: &[], proposer_signature: &signature }).unwrap().head;
            let vote = lock.blackchpok_sign_reserved(head, |msg| Ok(blackchpok_sign(&keys[i+1], msg))).unwrap();
            prevotes.blackchpok_submit(value, vote).unwrap();
        }
        let proof = prevotes.blackchpok_certificate(value).unwrap();
        let mut precommits = BlackChpokPhaseVotes::blackchpok_new(
            BlackChpokPhaseContext::blackchpok_new(&blocks, 0, P::Precommit).unwrap());
        for (i, lock) in locks.iter_mut().enumerate() {
            let head = lock.blackchpok_latest().unwrap().0;
            // Only one honest validator receives the block prevote quorum
            // before its timeout. Byzantine proposer stops sending.
            let (action, voted) = if i == 0 { (A::PrecommitBlock { proof: &proof }, value) }
                else { (A::PrecommitNil, V::Nil) };
            let head = lock.blackchpok_reserve(head, action).unwrap().head;
            let vote = lock.blackchpok_sign_reserved(head, |msg| Ok(blackchpok_sign(&keys[i+1], msg))).unwrap();
            precommits.blackchpok_submit(voted, vote).unwrap();
            if i == 1 {
                assert_eq!(precommits.blackchpok_mixed_precommits(),
                    Err(BlackChpokPhaseError::Quorum(Q::InsufficientVotes)));
            }
        }
        assert!(precommits.blackchpok_certificate(value).is_err());
        assert!(precommits.blackchpok_certificate(V::Nil).is_err());
        let mixed = precommits.blackchpok_mixed_precommits().unwrap();
        let context = BlackChpokPhaseContext::blackchpok_new(&blocks, 0, P::Precommit).unwrap();
        assert_eq!(context.blackchpok_verify_mixed_precommits(&mixed), Ok(3));
        let next_context = BlackChpokPhaseContext::blackchpok_new(&blocks, 1, P::Precommit).unwrap();
        assert!(next_context.blackchpok_verify_mixed_precommits(&mixed).is_err());
        let prevote_context = BlackChpokPhaseContext::blackchpok_new(&blocks, 0, P::Prevote).unwrap();
        assert!(prevote_context.blackchpok_verify_mixed_precommits(&mixed).is_err());
        let mut corrupt = mixed.clone();
        *corrupt.last_mut().unwrap() ^= 1;
        assert!(context.blackchpok_verify_mixed_precommits(&corrupt).is_err());
        let mut duplicate = mixed.clone();
        let entry = 2 + 1 + 48 + crate::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;
        let start = duplicate.len() - 3 * entry;
        let first_index = [duplicate[start], duplicate[start+1]];
        duplicate[start+entry..start+entry+2].copy_from_slice(&first_index);
        assert_eq!(context.blackchpok_verify_mixed_precommits(&duplicate),
            Err(BlackChpokPhaseError::Quorum(Q::InvalidSignerOrder)));
        let mut retained = Vec::new();
        for lock in &mut locks {
            let (head, before) = lock.blackchpok_latest().unwrap();
            assert!(lock.blackchpok_reserve(head, A::AdvanceNil { proof: &mixed }).is_err());
            assert_eq!(lock.blackchpok_latest().unwrap(), (head, before));
            let next = lock.blackchpok_reserve(head, A::AdvanceMixed { proof: &mixed }).unwrap().head;
            let state = lock.blackchpok_latest().unwrap().1;
            assert_eq!(state.round, 1);
            assert_eq!(state.locked, before.locked);
            retained.push((next, state));
        }
        drop(locks);
        let mut lock = BlackChpokPhaseLock::blackchpok_claim(&roots[0].0, &blocks, 1, retained[0].0).unwrap();
        assert_eq!(lock.blackchpok_latest().unwrap(), retained[0]);
        assert!(retained[0].1.locked.is_some());
        let (index, _, message) = blackchpok_phase_proposal_message(&blocks, 1, &different, None).unwrap();
        let signature = blackchpok_sign(&keys[index as usize], &message);
        assert_eq!(lock.blackchpok_reserve(retained[0].0, A::PrevoteBlock { proposal: &different,
            valid_round: None, proof: &[], proposer_signature: &signature }), Err(L::Locked));
        assert_eq!(blocks.blackchpok_head().height, 0);
    }

    #[test]
    fn blackchpok_partitioned_equivocation_never_counts_twice() {
        use crate::blackchpok_consensus_phases::{BlackChpokPhaseValue as V, BlackChpokVotePhase as P,
            BlackChpokPhaseContext, BlackChpokPhaseVotes, BlackChpokPhaseObservation as O};
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let mut left = BlackChpokPhaseReview::blackchpok_new(blackchpok_chain(&actor, &keys)).unwrap();
        let mut right = BlackChpokPhaseReview::blackchpok_new(blackchpok_chain(&actor, &keys)).unwrap();
        let blocks = left.blackchpok_blocks();
        let proposal_a = blocks.blackchpok_propose(&[]).unwrap();
        let proposal_b = blocks.blackchpok_propose(&[&blackchpok_create(&actor)]).unwrap();
        let a = V::Block(blocks.blackchpok_validate(&proposal_a, 0).unwrap().block);
        let b = V::Block(blocks.blackchpok_validate(&proposal_b, 0).unwrap().block);
        let context = BlackChpokPhaseContext::blackchpok_new(blocks, 0, P::Prevote).unwrap();
        let msg_a = context.blackchpok_message(a).unwrap();
        let msg_b = context.blackchpok_message(b).unwrap();
        let mut group_a = BlackChpokPhaseVotes::blackchpok_new(context);
        let mut group_b = BlackChpokPhaseVotes::blackchpok_new(
            BlackChpokPhaseContext::blackchpok_new(blocks, 0, P::Prevote).unwrap());
        let vote_a = blackchpok_sign(&keys[0], &msg_a);
        let vote_b = blackchpok_sign(&keys[0], &msg_b);
        // Same Byzantine identity sends different signed votes into
        // two delivery groups. Honest voters never equivocate.
        for index in [0,1] {
            group_a.blackchpok_submit(a, BlackChpokCommitVote { index,
                signature: blackchpok_sign(&keys[index as usize], &msg_a) }).unwrap();
        }
        for index in [0,2] {
            group_b.blackchpok_submit(b, BlackChpokCommitVote { index,
                signature: blackchpok_sign(&keys[index as usize], &msg_b) }).unwrap();
        }
        assert!(group_a.blackchpok_certificate(a).is_err());
        assert!(group_b.blackchpok_certificate(b).is_err());
        assert_eq!(group_a.blackchpok_submit(b, BlackChpokCommitVote { index: 0, signature: vote_b }), Ok(O::Equivocation));
        assert_eq!(group_b.blackchpok_submit(a, BlackChpokCommitVote { index: 0, signature: vote_a }), Ok(O::Equivocation));
        // Healing brings the third honest vote for B. A still lacks quorum.
        group_b.blackchpok_submit(b, BlackChpokCommitVote { index: 3,
            signature: blackchpok_sign(&keys[3], &msg_b) }).unwrap();
        assert!(group_a.blackchpok_certificate(a).is_err());
        let prevote = group_b.blackchpok_certificate(b).unwrap();
        let context = BlackChpokPhaseContext::blackchpok_new(blocks, 0, P::Precommit).unwrap();
        let msg = context.blackchpok_message(b).unwrap();
        let mut commits = BlackChpokPhaseVotes::blackchpok_new(context);
        for index in [0,2,3] {
            commits.blackchpok_submit(b, BlackChpokCommitVote { index,
                signature: blackchpok_sign(&keys[index as usize], &msg) }).unwrap();
        }
        let precommit = commits.blackchpok_certificate(b).unwrap();
        assert!(commits.blackchpok_mixed_precommits().is_err());
        drop(commits);
        drop(group_a);
        drop(group_b);
        assert!(left.blackchpok_accept(&proposal_a, 0, &prevote, &precommit).is_err());
        assert_eq!(left.blackchpok_blocks().blackchpok_head().height, 0);
        let head = left.blackchpok_accept(&proposal_b, 0, &prevote, &precommit).unwrap();
        assert_eq!(right.blackchpok_accept(&proposal_b, 0, &prevote, &precommit), Ok(head));
        assert_eq!(left.blackchpok_blocks().blackchpok_ledger(), right.blackchpok_blocks().blackchpok_ledger());
    }

    #[test]
    fn blackchpok_small_quorum_schedule_exhaustion() {
        // Exact finite abstract enumeration, not a distributed BFT proof.
        // NIL, A, B, absent for each honest validator; one Byzantine may
        // sign any subset. Test possible votes, not delivery timing.
        let mut cases = 0;
        let mut conflicts = 0;
        let mut mixed_only = 0;
        let mut below_quorum = 0;
        for a in 0..4 {
            for b in 0..4 {
                for c in 0..4 {
                    let honest = [a,b,c];
                    for mask in 0..8 {
                        let counts: Vec<_> = (0..3).map(|value|
                            honest.iter().filter(|&&vote| vote == value).count()
                            + ((mask >> value) & 1)).collect();
                        let distinct = honest.iter().filter(|&&vote| vote != 3).count()
                            + usize::from(mask != 0);
                        cases += 1;
                        if counts[1] >= 3 && counts[2] >= 3 { conflicts += 1; }
                        if distinct < 3 { below_quorum += 1; }
                        if distinct >= 3 && counts.iter().all(|&count| count < 3) { mixed_only += 1; }
                    }
                }
            }
        }
        assert_eq!((cases, conflicts, mixed_only, below_quorum), (512, 0, 273, 107));
    }

    #[test]
    fn blackchpok_scheduler_waits_for_each_phase_and_restarts_full_timeout() {
        use std::time::Duration;
        use crate::blackchpok_consensus_phases::{BlackChpokPhaseValue as V, BlackChpokVotePhase as P};
        use crate::blackchpok_storage_lease::{
            blackchpok_phase_block_store::{BlackChpokPhaseArchiveAuthority as A, BlackChpokPhaseArchiveFloor,
                BlackChpokPhaseSignerAuthority as S, BlackChpokPhaseScheduler as T,
                BlackChpokPhaseSchedulerError as E},
            blackchpok_phase_lock::{BlackChpokPhaseAction as L, BlackChpokPhaseStep},
        };
        let archive = BlackChpokBlockTestRoot::blackchpok_new();
        let anchor = BlackChpokBlockTestRoot::blackchpok_new();
        let signer_anchor = BlackChpokBlockTestRoot::blackchpok_new();
        let phase = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let host = A::blackchpok_initialize(&archive.0, &anchor.0, blackchpok_chain(&actor, &keys)).unwrap();
        let signer = S::blackchpok_initialize(host, 0, &signer_anchor.0, &phase.0,
            |msg: &[u8]| Ok(blackchpok_sign(&keys[0], msg))).unwrap();
        let mut timer = T::blackchpok_new(signer, &phase.0).unwrap();
        let initial = timer.blackchpok_floor().unwrap();
        let ms = Duration::from_millis;
        assert_eq!(timer.blackchpok_test_reserve_elapsed(initial, L::PrevoteNil, ms(999)), Err(E::TooEarly));
        assert!(!phase.blackchpok_path(1).exists());
        let first = timer.blackchpok_test_reserve_elapsed(initial, L::PrevoteNil, ms(1000)).unwrap().floor;
        assert_eq!(timer.blackchpok_state().unwrap().step, BlackChpokPhaseStep::Precommit);
        timer.blackchpok_sign_reserved(first).unwrap();
        assert_eq!(timer.blackchpok_test_reserve_elapsed(first, L::PrecommitNil, ms(999)), Err(E::TooEarly));
        let second = timer.blackchpok_test_reserve_elapsed(first, L::PrecommitNil, ms(1000)).unwrap().floor;
        let proof = blackchpok_phase_test_certificate(timer.blackchpok_blocks().unwrap(), &keys, 0, P::Precommit, V::Nil);
        assert_eq!(timer.blackchpok_test_reserve_elapsed(second, L::AdvanceNil { proof: &proof }, ms(999)), Err(E::TooEarly));
        assert!(timer.blackchpok_test_reserve_elapsed(second, L::AdvanceNil { proof: &[] }, ms(1000)).is_err());
        assert_eq!(timer.blackchpok_floor(), Ok(second));
        drop(timer);
        let host = A::blackchpok_claim(&archive.0, &anchor.0, blackchpok_chain(&actor, &keys),
            BlackChpokPhaseArchiveFloor::blackchpok_from_identity(second.archive)).unwrap();
        let signer = S::blackchpok_claim(host, 0, &signer_anchor.0, &phase.0, second,
            |msg: &[u8]| Ok(blackchpok_sign(&keys[0], msg))).unwrap();
        let mut timer = T::blackchpok_new(signer, &phase.0).unwrap();
        assert_eq!(timer.blackchpok_state().unwrap().step, BlackChpokPhaseStep::AwaitRound);
        assert_eq!(timer.blackchpok_test_reserve_elapsed(second, L::AdvanceNil { proof: &proof }, ms(999)), Err(E::TooEarly));
        let third = timer.blackchpok_test_reserve_elapsed(second, L::AdvanceNil { proof: &proof }, ms(1000)).unwrap().floor;
        assert_eq!(timer.blackchpok_state().unwrap().round, 1);
        assert_eq!(timer.blackchpok_test_reserve_elapsed(third, L::PrevoteNil, ms(1249)), Err(E::TooEarly));
        timer.blackchpok_test_reserve_elapsed(third, L::PrevoteNil, ms(1250)).unwrap();
        assert_eq!(timer.blackchpok_blocks().unwrap().blackchpok_head().height, 0);
    }

    #[test]
    fn blackchpok_scheduler_accepts_verified_block_without_waiting_and_preserves_old_root() {
        use crate::blackchpok_consensus_phases::{BlackChpokPhaseValue as V, BlackChpokVotePhase as P};
        use crate::blackchpok_storage_lease::{
            blackchpok_phase_block_store::{BlackChpokPhaseArchiveAuthority as A, BlackChpokPhaseSignerAuthority as S,
                BlackChpokPhaseScheduler as T, BlackChpokPhaseSchedulerError as E},
            blackchpok_phase_lock::{BlackChpokPhaseAction as L, BlackChpokPhaseStep},
        };
        let archive = BlackChpokBlockTestRoot::blackchpok_new();
        let anchor = BlackChpokBlockTestRoot::blackchpok_new();
        let signer_anchor = BlackChpokBlockTestRoot::blackchpok_new();
        let phase = BlackChpokBlockTestRoot::blackchpok_new();
        let next_phase = BlackChpokBlockTestRoot::blackchpok_new();
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let host = A::blackchpok_initialize(&archive.0, &anchor.0, blackchpok_chain(&actor, &keys)).unwrap();
        let signer = S::blackchpok_initialize(host, 0, &signer_anchor.0, &phase.0,
            |msg: &[u8]| Ok(blackchpok_sign(&keys[0], msg))).unwrap();
        let mut timer = T::blackchpok_new(signer, &phase.0).unwrap();
        let initial = timer.blackchpok_floor().unwrap();
        let first = timer.blackchpok_test_reserve_elapsed(initial, L::PrevoteNil,
            std::time::Duration::from_millis(1000)).unwrap().floor;
        let before = std::fs::read(phase.blackchpok_path(1)).unwrap();
        let blocks = timer.blackchpok_blocks().unwrap();
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        let value = V::Block(blocks.blackchpok_validate(&proposal, 0).unwrap().block);
        let prevote = blackchpok_phase_test_certificate(blocks, &keys, 0, P::Prevote, value);
        let precommit = blackchpok_phase_test_certificate(blocks, &keys, 0, P::Precommit, value);
        assert_eq!(timer.blackchpok_advance(first, &phase.0, &proposal, 0, &prevote, &precommit), Err(E::NextRoot));
        assert_eq!(timer.blackchpok_floor(), Ok(first));
        let next = timer.blackchpok_advance(first, &next_phase.0, &proposal, 0, &prevote, &precommit).unwrap().floor;
        assert_eq!(next.archive.head.height, 1);
        assert_eq!(timer.blackchpok_state().unwrap().step, BlackChpokPhaseStep::Prevote);
        assert_eq!(timer.blackchpok_state().unwrap().round, 0);
        assert_eq!(timer.blackchpok_test_reserve_elapsed(next, L::PrevoteNil,
            std::time::Duration::from_millis(999)), Err(E::TooEarly));
        assert_eq!(std::fs::read(phase.blackchpok_path(1)).unwrap(), before);
        assert!(!next_phase.blackchpok_path(1).exists());
    }

    fn blackchpok_vote_ingress_limits() -> blackchpok_chain_core::blackchpok_adaptive_shield::BlackChpokShieldLimits {
        use blackchpok_chain_core::blackchpok_adaptive_shield::BlackChpokShieldLimits;
        BlackChpokShieldLimits { sessions: 2, frame_bytes: 65536, global_burst: 8, session_burst: 4,
            faults: 2, fault_window_ms: 1000, cooldown_ms: 2000 }
    }

    #[test]
    fn blackchpok_phase_ingress_exact_scope_and_distinct_quorums() {
        use crate::blackchpok_consensus_phases::*;
        use BlackChpokVotePhase as P;
        use BlackChpokPhaseValue as V;
        use BlackChpokPhaseIngressError as I;
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let blocks = blackchpok_chain(&actor, &keys);
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        let value = V::Block(blocks.blackchpok_validate(&proposal, 0).unwrap().block);
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(&blocks, 0).unwrap();
        let mut ingress = BlackChpokPhaseIngress::blackchpok_new(blackchpok_vote_ingress_limits(), 0).unwrap();
        ingress.blackchpok_register([1;32], 0).unwrap();
        for (number, phase) in [P::Prevote, P::Precommit].into_iter().enumerate() {
            let context = BlackChpokPhaseContext::blackchpok_new(&blocks, 0, phase).unwrap();
            let msg = context.blackchpok_message(value).unwrap();
            for index in [1usize,2,3] {
                let vote = BlackChpokCommitVote { index: index as u16, signature: blackchpok_sign(&keys[index], &msg) };
                let frame = blackchpok_phase_frame(&context, value, &vote).unwrap();
                assert_eq!(frame.len(), BLACKCHPOK_PHASE_FRAME_BYTES);
                assert_eq!(ingress.blackchpok_submit(&mut inbox, [1;32], &frame, number as u64 * 1000),
                    Ok(BlackChpokPhaseObservation::Accepted));
                if index == 1 {
                    assert_eq!(ingress.blackchpok_submit(&mut inbox, [1;32], &frame, number as u64 * 1000),
                        Ok(BlackChpokPhaseObservation::Duplicate));
                }
            }
            assert_eq!(inbox.blackchpok_count(phase, value), 3);
            let cert = inbox.blackchpok_certificate(phase, value).unwrap();
            assert_eq!(context.blackchpok_verify_certificate(value, &cert), Ok(3));
        }
        let context = BlackChpokPhaseContext::blackchpok_new(&blocks, 1, P::Prevote).unwrap();
        let msg = context.blackchpok_message(value).unwrap();
        let vote = BlackChpokCommitVote { index: 0, signature: blackchpok_sign(&keys[0], &msg) };
        let frame = blackchpok_phase_frame(&context, value, &vote).unwrap();
        assert_eq!(ingress.blackchpok_submit(&mut inbox, [1;32], &frame, 2000), Err(I::Scope));
        assert_eq!(inbox.blackchpok_count(P::Prevote, value), 3);
    }

    #[test]
    fn blackchpok_phase_ingress_budgets_survive_round_and_session_changes() {
        use crate::blackchpok_consensus_phases::*;
        use blackchpok_chain_core::blackchpok_adaptive_shield::BlackChpokShieldError as S;
        use BlackChpokPhaseIngressError as I;
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let blocks = blackchpok_chain(&actor, &keys);
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(&blocks, 0).unwrap();
        let mut ingress = BlackChpokPhaseIngress::blackchpok_new(blackchpok_vote_ingress_limits(), 0).unwrap();
        let context = BlackChpokPhaseContext::blackchpok_new(&blocks, 0, BlackChpokVotePhase::Prevote).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let msg = context.blackchpok_message(value).unwrap();
        let frame = blackchpok_phase_frame(&context, value,
            &BlackChpokCommitVote { index: 0, signature: blackchpok_sign(&keys[0], &msg) }).unwrap();
        for i in 1u32..=100_000 {
            let mut id = [0;32];
            id[..4].copy_from_slice(&i.to_be_bytes());
            assert_eq!(ingress.blackchpok_submit(&mut inbox, id, &frame, 0), Err(I::Shield(S::UnknownSession)));
        }
        assert_eq!(ingress.blackchpok_session_count(), 0);
        for session in [[1;32],[2;32]] {
            ingress.blackchpok_register(session, 0).unwrap();
            for _ in 0..4 { ingress.blackchpok_submit(&mut inbox, session, &frame, 0).unwrap(); }
            assert_eq!(ingress.blackchpok_submit(&mut inbox, session, &frame, 0), Err(I::Shield(S::SessionRate)));
        }
        assert!(ingress.blackchpok_unregister([2;32]));
        ingress.blackchpok_register([3;32], 0).unwrap();
        let mut next = BlackChpokPhaseInbox::blackchpok_new(&blocks, 1).unwrap();
        assert_eq!(ingress.blackchpok_submit(&mut next, [3;32], &frame, 0), Err(I::Shield(S::GlobalRate)));
        assert_eq!(ingress.blackchpok_submit(&mut next, [3;32], &frame, 125), Err(I::Scope));
        assert_eq!(next.blackchpok_count(BlackChpokVotePhase::Prevote, value), 0);
        assert_eq!(ingress.blackchpok_submit(&mut next, [3;32], &frame, 124), Err(I::Shield(S::ClockRegressed)));
    }

    #[test]
    fn blackchpok_phase_ingress_rejects_bad_signature_and_framing() {
        use crate::blackchpok_consensus_phases::*;
        use BlackChpokPhaseIngressError as I;
        let actor = blackchpok_key();
        let keys = [blackchpok_key(),blackchpok_key()];
        let blocks = blackchpok_chain(&actor, &keys);
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(&blocks, 0).unwrap();
        let mut ingress = BlackChpokPhaseIngress::blackchpok_new(blackchpok_vote_ingress_limits(), 0).unwrap();
        ingress.blackchpok_register([1;32], 0).unwrap();
        let context = BlackChpokPhaseContext::blackchpok_new(&blocks, 0, BlackChpokVotePhase::Prevote).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let msg = context.blackchpok_message(value).unwrap();
        let frame = blackchpok_phase_frame(&context, value,
            &BlackChpokCommitVote { index: 0, signature: blackchpok_sign(&keys[0], &msg) }).unwrap();
        let mut invalid = frame.clone();
        *invalid.last_mut().unwrap() ^= 1;
        assert!(matches!(ingress.blackchpok_submit(&mut inbox, [1;32], &invalid, 0), Err(I::Phase(_))));
        assert_eq!(inbox.blackchpok_count(BlackChpokVotePhase::Prevote, value), 0);
        invalid = frame.clone();
        invalid[0] ^= 1;
        assert_eq!(ingress.blackchpok_submit(&mut inbox, [1;32], &invalid, 0), Err(I::Framing));
        assert_eq!(ingress.blackchpok_submit(&mut inbox, [1;32], &frame[..frame.len()-1], 0), Err(I::Framing));
        assert_eq!(ingress.blackchpok_submit(&mut inbox, [1;32], &frame, 0), Ok(BlackChpokPhaseObservation::Accepted));
        assert_eq!(inbox.blackchpok_count(BlackChpokVotePhase::Prevote, value), 1);
        let other = BlackChpokPhaseValue::Block([8;48]);
        let msg = context.blackchpok_message(other).unwrap();
        let conflict = blackchpok_phase_frame(&context, other,
            &BlackChpokCommitVote { index: 0, signature: blackchpok_sign(&keys[0], &msg) }).unwrap();
        assert_eq!(ingress.blackchpok_submit(&mut inbox, [1;32], &conflict, 1000), Ok(BlackChpokPhaseObservation::Equivocation));
        assert_eq!(inbox.blackchpok_count(BlackChpokVotePhase::Prevote, other), 0);
    }

    #[test]
    fn blackchpok_phase_stream_fragments_charge_once_and_dispatch_once() {
        use crate::blackchpok_consensus_phases::*;
        use blackchpok_chain_core::blackchpok_adaptive_shield::{BlackChpokShieldError, BlackChpokShieldLimits};
        use BlackChpokPhaseStreamError as S;
        use BlackChpokPhaseStreamProgress as P;
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let blocks = blackchpok_chain(&actor, &keys);
        let context = BlackChpokPhaseContext::blackchpok_new(&blocks, 0, BlackChpokVotePhase::Prevote).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let msg = context.blackchpok_message(value).unwrap();
        let frame = blackchpok_phase_frame(&context, value, &BlackChpokCommitVote {
            index: 0, signature: blackchpok_sign(&keys[0], &msg) }).unwrap();
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(&blocks, 0).unwrap();
        let limits = BlackChpokShieldLimits { global_burst: 1, session_burst: 1, ..blackchpok_vote_ingress_limits() };
        let mut lane = BlackChpokPhaseStreamIngress::blackchpok_new(limits, 2, 5000, 0).unwrap();
        let session = [1;32];
        lane.blackchpok_register(session, 0).unwrap();
        lane.blackchpok_begin(session, frame.len(), 0).unwrap();
        assert_eq!(lane.blackchpok_begin(session, frame.len(), 0), Err(S::Busy));
        assert_eq!(lane.blackchpok_next_deadline(), Some(5000));
        for (i, chunk) in frame.chunks(1).enumerate() {
            let result = lane.blackchpok_push(&mut inbox, session, chunk, 0).unwrap();
            if i+1 == frame.len() {
                assert_eq!(result, P::Complete(BlackChpokPhaseObservation::Accepted));
            } else {
                assert_eq!(result, P::Pending { remaining: frame.len()-i-1 });
                assert_eq!(inbox.blackchpok_count(BlackChpokVotePhase::Prevote, value), 0);
            }
        }
        assert_eq!(lane.blackchpok_pending_count(), 0);
        assert_eq!(lane.blackchpok_next_deadline(), None);
        assert_eq!(lane.blackchpok_push(&mut inbox, session, &frame, 0), Err(S::NoPendingFrame));
        assert_eq!(inbox.blackchpok_count(BlackChpokVotePhase::Prevote, value), 1);
        assert_eq!(lane.blackchpok_begin(session, frame.len(), 999),
            Err(S::Ingress(BlackChpokPhaseIngressError::Shield(BlackChpokShieldError::SessionRate))));
        lane.blackchpok_begin(session, frame.len(), 1000).unwrap();
        assert_eq!(lane.blackchpok_push(&mut inbox, session, &frame, 1000),
            Ok(P::Complete(BlackChpokPhaseObservation::Duplicate)));
    }

    #[test]
    fn blackchpok_phase_stream_absolute_timeout_and_capacity() {
        use crate::blackchpok_consensus_phases::*;
        use blackchpok_chain_core::blackchpok_adaptive_shield::BlackChpokShieldError;
        use BlackChpokPhaseStreamError as S;
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let blocks = blackchpok_chain(&actor, &keys);
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(&blocks, 0).unwrap();
        let limits = blackchpok_vote_ingress_limits();
        assert!(matches!(BlackChpokPhaseStreamIngress::blackchpok_new(limits, 3, 10, 0), Err(S::InvalidLimits)));
        let mut lane = BlackChpokPhaseStreamIngress::blackchpok_new(limits, 1, 10, 0).unwrap();
        let a = [1;32];
        let b = [2;32];
        lane.blackchpok_register(a, 0).unwrap();
        lane.blackchpok_register(b, 0).unwrap();
        lane.blackchpok_begin(a, BLACKCHPOK_PHASE_FRAME_BYTES, 0).unwrap();
        assert_eq!(lane.blackchpok_begin(b, BLACKCHPOK_PHASE_FRAME_BYTES, 0), Err(S::Capacity));
        assert_eq!(lane.blackchpok_pending_count(), 1);
        lane.blackchpok_push(&mut inbox, a, &[1], 9).unwrap();
        assert_eq!(lane.blackchpok_next_deadline(), Some(10));
        assert_eq!(lane.blackchpok_expire(8), Err(S::ClockRegressed));
        assert!(lane.blackchpok_expire(9).unwrap().is_empty());
        assert_eq!(lane.blackchpok_push(&mut inbox, a, &[1], 10), Err(S::Expired));
        assert_eq!(lane.blackchpok_pending_count(), 0);
        assert_eq!(lane.blackchpok_begin(a, BLACKCHPOK_PHASE_FRAME_BYTES, 10),
            Err(S::Ingress(BlackChpokPhaseIngressError::Shield(BlackChpokShieldError::UnknownSession))));
        lane.blackchpok_begin(b, BLACKCHPOK_PHASE_FRAME_BYTES, 10).unwrap();
        assert_eq!(lane.blackchpok_expire(20).unwrap(), vec![b]);
        assert_eq!(lane.blackchpok_next_deadline(), None);
        assert_eq!(lane.blackchpok_push(&mut inbox, b, &[1], 20), Err(S::NoPendingFrame));
        lane.blackchpok_register([3;32], 20).unwrap();
        assert_eq!(lane.blackchpok_begin([3;32], BLACKCHPOK_PHASE_FRAME_BYTES, u64::MAX),
            Err(S::DeadlineOverflow));
    }

    #[test]
    fn blackchpok_phase_stream_rejects_unknown_overrun_and_stale_context() {
        use crate::blackchpok_consensus_phases::*;
        use blackchpok_chain_core::blackchpok_adaptive_shield::BlackChpokShieldError;
        use BlackChpokPhaseStreamError as S;
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let blocks = blackchpok_chain(&actor, &keys);
        let context = BlackChpokPhaseContext::blackchpok_new(&blocks, 0, BlackChpokVotePhase::Prevote).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let msg = context.blackchpok_message(value).unwrap();
        let frame = blackchpok_phase_frame(&context, value, &BlackChpokCommitVote {
            index: 0, signature: blackchpok_sign(&keys[0], &msg) }).unwrap();
        let mut lane = BlackChpokPhaseStreamIngress::blackchpok_new(blackchpok_vote_ingress_limits(), 2, 100, 0).unwrap();
        for i in 1u32..=100_000 {
            let mut session = [0;32];
            session[..4].copy_from_slice(&i.to_be_bytes());
            assert_eq!(lane.blackchpok_begin(session, frame.len(), 0),
                Err(S::Ingress(BlackChpokPhaseIngressError::Shield(BlackChpokShieldError::UnknownSession))));
        }
        assert_eq!(lane.blackchpok_pending_count(), 0);
        let a = [1;32];
        lane.blackchpok_register(a, 0).unwrap();
        assert_eq!(lane.blackchpok_begin(a, frame.len()-1, 0),
            Err(S::Ingress(BlackChpokPhaseIngressError::Framing)));
        assert_eq!(lane.blackchpok_pending_count(), 0);
        lane.blackchpok_begin(a, frame.len(), 0).unwrap();
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(&blocks, 0).unwrap();
        lane.blackchpok_push(&mut inbox, a, &frame[..1], 0).unwrap();
        assert_eq!(lane.blackchpok_push(&mut inbox, a, &frame, 0), Err(S::InvalidChunk));
        assert_eq!(lane.blackchpok_pending_count(), 0);
        assert_eq!(inbox.blackchpok_count(BlackChpokVotePhase::Prevote, value), 0);
        let b = [2;32];
        lane.blackchpok_register(b, 0).unwrap();
        lane.blackchpok_begin(b, frame.len(), 0).unwrap();
        lane.blackchpok_push(&mut inbox, b, &frame[..1], 0).unwrap();
        let mut next = BlackChpokPhaseInbox::blackchpok_new(&blocks, 1).unwrap();
        assert_eq!(lane.blackchpok_push(&mut next, b, &frame[1..], 1),
            Err(S::Ingress(BlackChpokPhaseIngressError::Scope)));
        assert_eq!(next.blackchpok_count(BlackChpokVotePhase::Prevote, value), 0);
        assert_eq!(lane.blackchpok_pending_count(), 0);
        lane.blackchpok_begin(b, frame.len(), 1).unwrap();
        assert!(lane.blackchpok_unregister(b));
        assert_eq!(lane.blackchpok_pending_count(), 0);
        assert_eq!(lane.blackchpok_push(&mut next, b, &frame, 1), Err(S::NoPendingFrame));
    }

    #[test]
    fn blackchpok_transport_reads_coalesced_votes_without_crossing_frame_boundary() {
        use crate::blackchpok_consensus_phases::*;
        use crate::blackchpok_phase_transport::*;
        use std::io::Cursor;
        use BlackChpokTransportProgress as P;
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let blocks = blackchpok_chain(&actor, &keys);
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(&blocks, 0).unwrap();
        let mut bytes = Vec::new();
        for phase in [BlackChpokVotePhase::Prevote, BlackChpokVotePhase::Precommit] {
            let context = BlackChpokPhaseContext::blackchpok_new(&blocks, 0, phase).unwrap();
            let value = BlackChpokPhaseValue::Nil;
            let message = context.blackchpok_message(value).unwrap();
            bytes.extend_from_slice(&blackchpok_phase_frame(&context, value, &BlackChpokCommitVote {
                index: 0, signature: blackchpok_sign(&keys[0], &message) }).unwrap());
        }
        let mut transport = BlackChpokPhaseTransport::blackchpok_new(blackchpok_vote_ingress_limits(), 30_000).unwrap();
        let session = transport.blackchpok_attach_authenticated(Cursor::new(bytes)).unwrap();
        let mut complete = 0;
        for _ in 0..12 {
            match transport.blackchpok_read_ready(&mut inbox, session).unwrap() {
                P::Complete(BlackChpokPhaseObservation::Accepted) => complete += 1,
                P::Pending { remaining } => assert!(remaining > 0 && remaining < BLACKCHPOK_PHASE_FRAME_BYTES),
                P::Closed => break,
                other => panic!("unexpected progress: {other:?}"),
            }
        }
        assert_eq!(complete, 2);
        assert_eq!(transport.blackchpok_session_count(), 0);
        assert_eq!(transport.blackchpok_wait_ms(), Ok(None));
        for phase in [BlackChpokVotePhase::Prevote, BlackChpokVotePhase::Precommit] {
            assert_eq!(inbox.blackchpok_count(phase, BlackChpokPhaseValue::Nil), 1);
        }
        let next = transport.blackchpok_attach_authenticated(Cursor::new(Vec::new())).unwrap();
        assert_ne!(session, next);
        assert_eq!(transport.blackchpok_read_ready(&mut inbox, session), Err(BlackChpokTransportError::UnknownSession));
    }

    #[test]
    fn blackchpok_transport_idle_and_interrupted_do_not_charge_or_spin() {
        use crate::blackchpok_consensus_phases::*;
        use crate::blackchpok_phase_transport::*;
        use std::io::{self, Read, Cursor};
        struct BlackChpokTestReader {
            calls: usize,
            data: Cursor<Vec<u8>>,
        }
        impl Read for BlackChpokTestReader {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
                self.calls += 1;
                match self.calls {
                    1..=4 => Err(io::ErrorKind::WouldBlock.into()),
                    5 => Err(io::ErrorKind::Interrupted.into()),
                    _ => self.data.read(out),
                }
            }
        }
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let blocks = blackchpok_chain(&actor, &keys);
        let context = BlackChpokPhaseContext::blackchpok_new(&blocks, 0, BlackChpokVotePhase::Prevote).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let msg = context.blackchpok_message(value).unwrap();
        let frame = blackchpok_phase_frame(&context, value, &BlackChpokCommitVote {
            index: 0, signature: blackchpok_sign(&keys[0], &msg) }).unwrap();
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(&blocks, 0).unwrap();
        let mut limits = blackchpok_vote_ingress_limits();
        limits.global_burst = 1;
        limits.session_burst = 1;
        let mut transport = BlackChpokPhaseTransport::blackchpok_new(limits, 30_000).unwrap();
        let session = transport.blackchpok_attach_authenticated(BlackChpokTestReader { calls: 0, data: Cursor::new(frame) }).unwrap();
        for _ in 0..5 {
            assert_eq!(transport.blackchpok_read_ready(&mut inbox, session), Ok(BlackChpokTransportProgress::Idle));
            assert_eq!(transport.blackchpok_wait_ms(), Ok(None));
        }
        for _ in 0..5 {
            transport.blackchpok_read_ready(&mut inbox, session).unwrap();
        }
        assert_eq!(inbox.blackchpok_count(BlackChpokVotePhase::Prevote, value), 1);
        assert_eq!(transport.blackchpok_wait_ms(), Ok(None));
    }

    #[test]
    fn blackchpok_transport_closes_truncated_stream_without_counting_and_bounds_sessions() {
        use crate::blackchpok_consensus_phases::*;
        use crate::blackchpok_phase_transport::*;
        use std::io::Cursor;
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let blocks = blackchpok_chain(&actor, &keys);
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(&blocks, 0).unwrap();
        let mut transport = BlackChpokPhaseTransport::blackchpok_new(blackchpok_vote_ingress_limits(), 30_000).unwrap();
        let a = transport.blackchpok_attach_authenticated(Cursor::new(vec![1])).unwrap();
        let b = transport.blackchpok_attach_authenticated(Cursor::new(Vec::new())).unwrap();
        assert_eq!(transport.blackchpok_attach_authenticated(Cursor::new(Vec::new())), Err(BlackChpokTransportError::Capacity));
        assert_eq!(transport.blackchpok_read_ready(&mut inbox, a),
            Ok(BlackChpokTransportProgress::Pending { remaining: BLACKCHPOK_PHASE_FRAME_BYTES-1 }));
        assert!(transport.blackchpok_wait_ms().unwrap().is_some());
        assert_eq!(transport.blackchpok_read_ready(&mut inbox, a), Err(BlackChpokTransportError::Truncated));
        assert_eq!(transport.blackchpok_session_count(), 1);
        assert_eq!(transport.blackchpok_wait_ms(), Ok(None));
        assert_eq!(inbox.blackchpok_count(BlackChpokVotePhase::Prevote, BlackChpokPhaseValue::Nil), 0);
        assert_eq!(transport.blackchpok_read_ready(&mut inbox, b), Ok(BlackChpokTransportProgress::Closed));
        assert_eq!(transport.blackchpok_session_count(), 0);
    }

    #[test]
    fn blackchpok_transport_expiry_reports_owned_handle_and_drops_partial_reader() {
        use crate::blackchpok_consensus_phases::*;
        use crate::blackchpok_phase_transport::*;
        use std::{io::{self, Read, Cursor}, rc::Rc, cell::Cell};
        struct BlackChpokDropReader {
            data: Cursor<Vec<u8>>,
            dropped: Rc<Cell<usize>>,
        }
        impl Read for BlackChpokDropReader {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> { self.data.read(out) }
        }
        impl Drop for BlackChpokDropReader {
            fn drop(&mut self) { self.dropped.set(self.dropped.get()+1); }
        }
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let blocks = blackchpok_chain(&actor, &keys);
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(&blocks, 0).unwrap();
        let dropped = Rc::new(Cell::new(0));
        let mut transport = BlackChpokPhaseTransport::blackchpok_new(blackchpok_vote_ingress_limits(), 30_000).unwrap();
        let a = transport.blackchpok_attach_authenticated(BlackChpokDropReader {
            data: Cursor::new(vec![1]), dropped: dropped.clone() }).unwrap();
        let b = transport.blackchpok_attach_authenticated(BlackChpokDropReader {
            data: Cursor::new(vec![]), dropped: dropped.clone() }).unwrap();
        assert!(matches!(transport.blackchpok_read_ready(&mut inbox, a), Ok(BlackChpokTransportProgress::Pending { .. })));
        let deadline = transport.blackchpok_next_deadline().unwrap();
        assert!(transport.blackchpok_test_expire_at(deadline-1).unwrap().is_empty());
        assert_eq!(transport.blackchpok_test_expire_at(deadline).unwrap(), vec![a]);
        assert_eq!(dropped.get(), 1);
        assert_eq!(transport.blackchpok_session_count(), 1);
        assert_eq!(transport.blackchpok_next_deadline(), None);
        assert!(transport.blackchpok_close(b));
        assert_eq!(dropped.get(), 2);
    }

    struct BlackChpokTransportTestWriter {
        bytes: std::rc::Rc<std::cell::RefCell<Vec<u8>>>,
        calls: usize,
        flushes: usize,
        fail: bool,
    }

    impl std::io::Read for BlackChpokTransportTestWriter {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::WouldBlock.into())
        }
    }

    impl std::io::Write for BlackChpokTransportTestWriter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.calls += 1;
            if self.fail { return Ok(0); }
            if self.calls == 1 { return Err(std::io::ErrorKind::WouldBlock.into()); }
            if self.calls == 2 { return Err(std::io::ErrorKind::Interrupted.into()); }
            assert!(bytes.len() <= 1024);
            let count = bytes.len().min(511);
            self.bytes.borrow_mut().extend_from_slice(&bytes[..count]);
            Ok(count)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            self.flushes += 1;
            if self.flushes == 1 { Err(std::io::ErrorKind::WouldBlock.into()) } else { Ok(()) }
        }
    }

    #[test]
    fn blackchpok_transport_outbound_preserves_exact_bytes_and_backpressure() {
        use crate::blackchpok_consensus_phases::*;
        use crate::blackchpok_phase_transport::*;
        use BlackChpokTransportSendProgress as P;
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let blocks = blackchpok_chain(&actor, &keys);
        let context = BlackChpokPhaseContext::blackchpok_new(&blocks, 0, BlackChpokVotePhase::Prevote).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let message = context.blackchpok_message(value).unwrap();
        let vote = BlackChpokCommitVote { index: 0, signature: blackchpok_sign(&keys[0], &message) };
        let expected = blackchpok_phase_frame(&context, value, &vote).unwrap();
        let bytes = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut transport = BlackChpokPhaseTransport::blackchpok_new(blackchpok_vote_ingress_limits(), 30_000).unwrap();
        let session = transport.blackchpok_attach_authenticated(BlackChpokTransportTestWriter {
            bytes: bytes.clone(), calls: 0, flushes: 0, fail: false }).unwrap();
        assert_eq!(transport.blackchpok_write_ready(session), Ok(P::Idle));
        transport.blackchpok_queue_vote(session, &context, value, &vote).unwrap();
        let deadline = transport.blackchpok_next_deadline();
        assert!(transport.blackchpok_wants_write(session));
        assert_eq!(transport.blackchpok_queue_vote(session, &context, value, &vote), Err(BlackChpokTransportError::SendBusy));
        for _ in 0..2 { assert_eq!(transport.blackchpok_write_ready(session), Ok(P::Idle)); }
        assert!(bytes.borrow().is_empty());
        let mut flushed = false;
        for _ in 0..20 {
            let result = transport.blackchpok_write_ready(session).unwrap();
            if result == P::Flushed { flushed = true; break; }
            assert_eq!(transport.blackchpok_next_deadline(), deadline);
            assert!(transport.blackchpok_wants_write(session));
        }
        assert!(flushed);
        assert_eq!(bytes.borrow().as_slice(), expected.as_slice());
        assert!(!transport.blackchpok_wants_write(session));
        assert_eq!(transport.blackchpok_next_deadline(), None);
        assert_eq!(transport.blackchpok_write_ready(session), Ok(P::Idle));
    }

    #[test]
    fn blackchpok_transport_outbound_expiry_closes_partial_stream_and_preserves_other_session() {
        use crate::blackchpok_consensus_phases::*;
        use crate::blackchpok_phase_transport::*;
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let blocks = blackchpok_chain(&actor, &keys);
        let context = BlackChpokPhaseContext::blackchpok_new(&blocks, 0, BlackChpokVotePhase::Prevote).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let message = context.blackchpok_message(value).unwrap();
        let vote = BlackChpokCommitVote { index: 0, signature: blackchpok_sign(&keys[0], &message) };
        let bytes = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut transport = BlackChpokPhaseTransport::blackchpok_new(blackchpok_vote_ingress_limits(), 30_000).unwrap();
        let a = transport.blackchpok_attach_authenticated(BlackChpokTransportTestWriter {
            bytes: bytes.clone(), calls: 2, flushes: 0, fail: false }).unwrap();
        let b = transport.blackchpok_attach_authenticated(BlackChpokTransportTestWriter {
            bytes: bytes.clone(), calls: 0, flushes: 0, fail: true }).unwrap();
        transport.blackchpok_queue_vote(a, &context, value, &vote).unwrap();
        assert!(matches!(transport.blackchpok_write_ready(a), Ok(BlackChpokTransportSendProgress::Pending { .. })));
        let deadline = transport.blackchpok_next_deadline().unwrap();
        assert_eq!(bytes.borrow().len(), 511);
        assert!(transport.blackchpok_test_expire_at(deadline-1).unwrap().is_empty());
        assert_eq!(transport.blackchpok_test_expire_at(deadline).unwrap(), vec![a]);
        assert_eq!(transport.blackchpok_session_count(), 1);
        assert!(!transport.blackchpok_wants_write(a));
        assert_eq!(transport.blackchpok_next_deadline(), None);
        assert_eq!(transport.blackchpok_write_ready(a), Err(BlackChpokTransportError::UnknownSession));
        assert!(transport.blackchpok_close(b));
        assert_eq!(bytes.borrow().len(), 511);
    }

    #[test]
    fn blackchpok_transport_write_zero_closes_channel_without_requeue() {
        use crate::blackchpok_consensus_phases::*;
        use crate::blackchpok_phase_transport::*;
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let blocks = blackchpok_chain(&actor, &keys);
        let context = BlackChpokPhaseContext::blackchpok_new(&blocks, 0, BlackChpokVotePhase::Prevote).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let message = context.blackchpok_message(value).unwrap();
        let vote = BlackChpokCommitVote { index: 0, signature: blackchpok_sign(&keys[0], &message) };
        let bytes = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut transport = BlackChpokPhaseTransport::blackchpok_new(blackchpok_vote_ingress_limits(), 30_000).unwrap();
        let session = transport.blackchpok_attach_authenticated(BlackChpokTransportTestWriter {
            bytes: bytes.clone(), calls: 0, flushes: 0, fail: true }).unwrap();
        transport.blackchpok_queue_vote(session, &context, value, &vote).unwrap();
        assert_eq!(transport.blackchpok_write_ready(session), Err(BlackChpokTransportError::Io(std::io::ErrorKind::WriteZero)));
        assert_eq!(transport.blackchpok_session_count(), 0);
        assert!(bytes.borrow().is_empty());
        assert_eq!(transport.blackchpok_next_deadline(), None);
    }

    struct BlackChpokDispatchTestChannel {
        input: std::io::Cursor<Vec<u8>>,
        reads: std::rc::Rc<std::cell::Cell<usize>>,
        writes: std::rc::Rc<std::cell::Cell<usize>>,
        fail_read: bool,
    }

    impl std::io::Read for BlackChpokDispatchTestChannel {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            self.reads.set(self.reads.get()+1);
            if self.fail_read { return Err(std::io::ErrorKind::ConnectionReset.into()); }
            std::io::Read::read(&mut self.input, out)
        }
    }

    impl std::io::Write for BlackChpokDispatchTestChannel {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.writes.set(self.writes.get()+1);
            assert!(bytes.len() <= 1024);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    }

    #[test]
    fn blackchpok_dispatch_coalesces_readiness_and_bounds_each_channel_work() {
        use crate::blackchpok_consensus_phases::*;
        use crate::blackchpok_phase_transport::*;
        use std::{rc::Rc, cell::Cell, io::Cursor};
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let blocks = blackchpok_chain(&actor, &keys);
        let context = BlackChpokPhaseContext::blackchpok_new(&blocks, 0, BlackChpokVotePhase::Prevote).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let message = context.blackchpok_message(value).unwrap();
        let vote = BlackChpokCommitVote { index: 0, signature: blackchpok_sign(&keys[0], &message) };
        let frame = blackchpok_phase_frame(&context, value, &vote).unwrap();
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(&blocks, 0).unwrap();
        let mut transport = BlackChpokPhaseTransport::blackchpok_new(blackchpok_vote_ingress_limits(), 30_000).unwrap();
        let reads = Rc::new(Cell::new(0));
        let writes = Rc::new(Cell::new(0));
        let session = transport.blackchpok_attach_authenticated(BlackChpokDispatchTestChannel {
            input: Cursor::new(frame), reads: reads.clone(), writes: writes.clone(), fail_read: false }).unwrap();
        transport.blackchpok_queue_vote(session, &context, value, &vote).unwrap();
        let ready = BlackChpokTransportReady { session, readable: true, writable: true };
        let oversized = vec![ready; 2 * BLACKCHPOK_TRANSPORT_MAX_SESSIONS + 1];
        assert_eq!(transport.blackchpok_service_ready(&mut inbox, &oversized),
            Err(BlackChpokTransportBatchFailure {
                cause: BlackChpokTransportError::ReadyBatchCapacity,
                batch: BlackChpokTransportBatch { expired: Vec::new(), events: Vec::new() },
            }));
        assert_eq!((reads.get(), writes.get()), (0,0));
        let batch = transport.blackchpok_service_ready(&mut inbox, &[
            ready, BlackChpokTransportReady { session, readable: true, writable: false },
            BlackChpokTransportReady { session: [99;32], readable: true, writable: true },
            BlackChpokTransportReady { session, readable: false, writable: true },
        ]).unwrap();
        assert_eq!(batch.events.len(), 1);
        assert!(batch.expired.is_empty());
        assert_eq!((reads.get(), writes.get()), (1,1));
        assert!(matches!(batch.events[0].read, Some(Ok(BlackChpokTransportProgress::Pending { .. }))));
        assert!(matches!(batch.events[0].write, Some(Ok(BlackChpokTransportSendProgress::Pending { .. }))));
        assert!(!batch.events[0].closed);
        for _ in 0..4 {
            transport.blackchpok_service_ready(&mut inbox, &[ready,ready]).unwrap();
        }
        assert_eq!((reads.get(), writes.get()), (5,4));
        assert_eq!(inbox.blackchpok_count(BlackChpokVotePhase::Prevote, value), 1);
        assert!(!transport.blackchpok_wants_write(session));
        assert!(transport.blackchpok_service_ready(&mut inbox, &[]).unwrap().events.is_empty());
        assert!(transport.blackchpok_close(session));
        assert!(transport.blackchpok_service_ready(&mut inbox, &[ready]).unwrap().events.is_empty());
    }

    #[test]
    fn blackchpok_dispatch_preserves_accepted_vote_on_final_expiry_failure() {
        use crate::blackchpok_consensus_phases::*;
        use crate::blackchpok_phase_transport::*;
        use std::{rc::Rc, cell::Cell, io::Cursor};
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let blocks = blackchpok_chain(&actor, &keys);
        let context = BlackChpokPhaseContext::blackchpok_new(&blocks, 0, BlackChpokVotePhase::Prevote).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let message = context.blackchpok_message(value).unwrap();
        let vote = BlackChpokCommitVote { index: 0, signature: blackchpok_sign(&keys[0], &message) };
        let frame = blackchpok_phase_frame(&context, value, &vote).unwrap();
        let frame_len = frame.len();
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(&blocks, 0).unwrap();
        let mut transport = BlackChpokPhaseTransport::blackchpok_new(blackchpok_vote_ingress_limits(), 30_000).unwrap();
        let reads = Rc::new(Cell::new(0));
        let writes = Rc::new(Cell::new(0));
        let session = transport.blackchpok_attach_authenticated(BlackChpokDispatchTestChannel {
            input: Cursor::new(frame), reads: reads.clone(), writes: writes.clone(), fail_read: false,
        }).unwrap();
        let ready = BlackChpokTransportReady { session, readable: true, writable: false };
        // An initial clock error is returned without touching the stream.
        let early = transport.blackchpok_test_service_ready_with_expiry(&mut inbox, &[ready],
            |_| Err(BlackChpokTransportError::Clock)).unwrap_err();
        assert_eq!(early.cause, BlackChpokTransportError::Clock);
        assert!(early.batch.events.is_empty() && early.batch.expired.is_empty());
        assert_eq!(reads.get(), 0);
        // Stop immediately before the last bounded fragment.
        let mut remaining = frame_len;
        for _ in 0..frame_len.div_ceil(1024) + 1 {
            if remaining <= 1024 { break; }
            let batch = transport.blackchpok_service_ready(&mut inbox, &[ready]).unwrap();
            match batch.events[0].read {
                Some(Ok(BlackChpokTransportProgress::Pending { remaining: next })) => {
                    assert!(next < remaining);
                    remaining = next;
                }
                other => panic!("Unexpected fragment outcome: {other:?}"),
            }
        }
        assert!(remaining > 0 && remaining <= 1024);
        assert_eq!(inbox.blackchpok_count(BlackChpokVotePhase::Prevote, value), 0);
        let mut expiry_calls = 0;
        let before = reads.get();
        let failure = transport.blackchpok_test_service_ready_with_expiry(&mut inbox, &[ready],
            |transport| {
                expiry_calls += 1;
                if expiry_calls == 1 { transport.blackchpok_expire() }
                else { Err(BlackChpokTransportError::Clock) }
            }).unwrap_err();
        assert_eq!(expiry_calls, 2);
        assert_eq!(reads.get(), before + 1);
        assert_eq!(writes.get(), 0);
        assert_eq!(failure.cause, BlackChpokTransportError::Clock);
        assert!(failure.batch.expired.is_empty());
        assert_eq!(failure.batch.events.len(), 1);
        let event = &failure.batch.events[0];
        assert_eq!(event.session, session);
        assert_eq!(event.read, Some(Ok(BlackChpokTransportProgress::Complete(BlackChpokPhaseObservation::Accepted))));
        assert!(event.write.is_none());
        assert!(!event.closed);
        assert_eq!(inbox.blackchpok_count(BlackChpokVotePhase::Prevote, value), 1);
        // The owner closes the transport, not the already accepted inbox.
        assert!(transport.blackchpok_close(session));
        assert_eq!(transport.blackchpok_session_count(), 0);
        assert_eq!(inbox.blackchpok_count(BlackChpokVotePhase::Prevote, value), 1);
    }

    #[test]
    fn blackchpok_dispatch_isolates_failed_channel_without_writing_after_close() {
        use crate::blackchpok_consensus_phases::*;
        use crate::blackchpok_phase_transport::*;
        use std::{rc::Rc, cell::Cell, io::{Cursor, ErrorKind}};
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let blocks = blackchpok_chain(&actor, &keys);
        let context = BlackChpokPhaseContext::blackchpok_new(&blocks, 0, BlackChpokVotePhase::Prevote).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let message = context.blackchpok_message(value).unwrap();
        let vote = BlackChpokCommitVote { index: 0, signature: blackchpok_sign(&keys[0], &message) };
        let frame = blackchpok_phase_frame(&context, value, &vote).unwrap();
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(&blocks, 0).unwrap();
        let mut transport = BlackChpokPhaseTransport::blackchpok_new(blackchpok_vote_ingress_limits(), 30_000).unwrap();
        let bad_writes = Rc::new(Cell::new(0));
        let good_writes = Rc::new(Cell::new(0));
        let bad = transport.blackchpok_attach_authenticated(BlackChpokDispatchTestChannel {
            input: Cursor::new(Vec::new()), reads: Rc::new(Cell::new(0)), writes: bad_writes.clone(), fail_read: true }).unwrap();
        let good = transport.blackchpok_attach_authenticated(BlackChpokDispatchTestChannel {
            input: Cursor::new(frame), reads: Rc::new(Cell::new(0)), writes: good_writes.clone(), fail_read: false }).unwrap();
        for session in [bad, good] { transport.blackchpok_queue_vote(session, &context, value, &vote).unwrap(); }
        let ready = [bad, good].map(|session| BlackChpokTransportReady { session, readable: true, writable: true });
        let batch = transport.blackchpok_service_ready(&mut inbox, &ready).unwrap();
        assert_eq!(batch.events.len(), 2);
        let failed = batch.events.iter().find(|event| event.session == bad).unwrap();
        assert_eq!(failed.read, Some(Err(BlackChpokTransportError::Io(ErrorKind::ConnectionReset))));
        assert_eq!(failed.write, None);
        assert!(failed.closed);
        let healthy = batch.events.iter().find(|event| event.session == good).unwrap();
        assert!(!healthy.closed);
        assert!(matches!(healthy.read, Some(Ok(BlackChpokTransportProgress::Pending { .. }))));
        assert!(matches!(healthy.write, Some(Ok(BlackChpokTransportSendProgress::Pending { .. }))));
        assert_eq!((bad_writes.get(), good_writes.get()), (0,1));
        assert_eq!(transport.blackchpok_session_count(), 1);
    }

    #[test]
    fn blackchpok_dispatch_late_read_cannot_count_vote_after_outbound_deadline() {
        use crate::blackchpok_consensus_phases::*;
        use crate::blackchpok_phase_transport::*;
        use std::{rc::Rc, cell::Cell, io::Cursor};
        let actor = blackchpok_key();
        let keys = [blackchpok_key()];
        let blocks = blackchpok_chain(&actor, &keys);
        let context = BlackChpokPhaseContext::blackchpok_new(&blocks, 0, BlackChpokVotePhase::Prevote).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let message = context.blackchpok_message(value).unwrap();
        let vote = BlackChpokCommitVote { index: 0, signature: blackchpok_sign(&keys[0], &message) };
        let frame = blackchpok_phase_frame(&context, value, &vote).unwrap();
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(&blocks, 0).unwrap();
        let mut transport = BlackChpokPhaseTransport::blackchpok_new(blackchpok_vote_ingress_limits(), 30_000).unwrap();
        let session = transport.blackchpok_attach_authenticated(BlackChpokDispatchTestChannel {
            input: Cursor::new(frame), reads: Rc::new(Cell::new(0)), writes: Rc::new(Cell::new(0)), fail_read: false }).unwrap();
        transport.blackchpok_queue_vote(session, &context, value, &vote).unwrap();
        let deadline = transport.blackchpok_next_deadline().unwrap();
        // Begin the inbound frame one millisecond before the already
        // queued outbound deadline, so inbound expiry is strictly later.
        for _ in 0..4 {
            assert!(matches!(transport.blackchpok_test_read_at(&mut inbox, session, deadline-1, deadline-1),
                Ok(BlackChpokTransportProgress::Pending { .. })));
        }
        assert_eq!(inbox.blackchpok_count(BlackChpokVotePhase::Prevote, value), 0);
        assert_eq!(transport.blackchpok_test_read_at(&mut inbox, session, deadline-1, deadline),
            Ok(BlackChpokTransportProgress::Closed));
        assert_eq!(inbox.blackchpok_count(BlackChpokVotePhase::Prevote, value), 0);
        assert_eq!(transport.blackchpok_session_count(), 0);
        assert_eq!(transport.blackchpok_next_deadline(), None);
    }

    // Test-only bounded duplex channels. No sockets, TLS, or simulated
    // authentication claims: endpoints are wired by this trusted fixture.
    type BlackChpokTestPipe = std::rc::Rc<std::cell::RefCell<std::collections::VecDeque<u8>>>;
    const BLACKCHPOK_TEST_PIPE_CAPACITY: usize = 257;

    struct BlackChpokMeshTestChannel {
        input: BlackChpokTestPipe,
        output: BlackChpokTestPipe,
    }

    impl std::io::Read for BlackChpokMeshTestChannel {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            let mut input = self.input.borrow_mut();
            let count = out.len().min(input.len());
            if count == 0 { return Err(std::io::ErrorKind::WouldBlock.into()); }
            for byte in &mut out[..count] { *byte = input.pop_front().unwrap(); }
            Ok(count)
        }
    }

    impl std::io::Write for BlackChpokMeshTestChannel {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            let mut output = self.output.borrow_mut();
            let count = bytes.len().min(BLACKCHPOK_TEST_PIPE_CAPACITY - output.len());
            if count == 0 { return Err(std::io::ErrorKind::WouldBlock.into()); }
            output.extend(bytes[..count].iter().copied());
            Ok(count)
        }
        fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    }

    #[test]
    fn blackchpok_mesh_dispatch_recovers_mixed_round_and_accepts_same_block() {
        use crate::blackchpok_consensus_phases::{
            BlackChpokPhaseInbox, BlackChpokPhaseContext, BlackChpokPhaseValue as V,
            BlackChpokVotePhase as P, BlackChpokPhaseObservation,
        };
        use crate::blackchpok_phase_transport::{
            BlackChpokPhaseTransport, BlackChpokTransportReady, BlackChpokTransportProgress,
        };
        use crate::blackchpok_storage_lease::blackchpok_phase_lock::{
            BlackChpokPhaseLock, BlackChpokPhaseAction as A, blackchpok_phase_proposal_message,
        };
        const BLACKCHPOK_ACTIVE: usize = 3;
        let actor = blackchpok_key();
        let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
        let mut reviews: Vec<_> = (0..BLACKCHPOK_ACTIVE).map(|_|
            BlackChpokPhaseReview::blackchpok_new(blackchpok_chain(&actor, &keys)).unwrap()).collect();
        let roots: Vec<_> = (0..BLACKCHPOK_ACTIVE).map(|_| BlackChpokBlockTestRoot::blackchpok_new()).collect();
        let blocks: Vec<_> = reviews.iter().map(|review| review.blackchpok_blocks()).collect();
        let proposal = blocks[0].blackchpok_propose(&[&blackchpok_create(&actor)]).unwrap();
        let (proposer, value, message) = blackchpok_phase_proposal_message(blocks[0], 0, &proposal, None).unwrap();
        assert_eq!(proposer, 0);
        // Validator zero supplies the initial proposal, then goes silent.
        // Its key is never used to generate a prevote or precommit here.
        let signature = blackchpok_sign(&keys[0], &message);
        let mut locks: Vec<_> = blocks.iter().enumerate().map(|(i, blocks)| {
            let index = (i+1) as u16;
            let head = BlackChpokPhaseLock::blackchpok_initial(blocks, index).unwrap();
            BlackChpokPhaseLock::blackchpok_claim(&roots[i].0, blocks, index, head).unwrap()
        }).collect();

        let pipes: Vec<Vec<BlackChpokTestPipe>> = (0..BLACKCHPOK_ACTIVE).map(|_|
            (0..BLACKCHPOK_ACTIVE).map(|_| Default::default()).collect()).collect();
        let mut limits = blackchpok_vote_ingress_limits();
        limits.sessions = BLACKCHPOK_ACTIVE as u32;
        limits.global_burst = 32;
        limits.session_burst = 16;
        let mut transports: Vec<_> = (0..BLACKCHPOK_ACTIVE).map(|_|
            BlackChpokPhaseTransport::blackchpok_new(limits, 30_000).unwrap()).collect();
        let mut handles = Vec::new();
        for i in 0..BLACKCHPOK_ACTIVE {
            let mut sessions = Vec::new();
            for j in 0..BLACKCHPOK_ACTIVE {
                // Self loopback uses the same bounded path as peer votes.
                sessions.push(transports[i].blackchpok_attach_authenticated(BlackChpokMeshTestChannel {
                    input: pipes[j][i].clone(), output: pipes[i][j].clone(),
                }).unwrap());
            }
            handles.push(sessions);
        }

        let mut blackchpok_exchange = |round: u64, phase: P, votes: &[(V, BlackChpokCommitVote)]| {
            let mut inboxes: Vec<_> = blocks.iter().map(|blocks|
                BlackChpokPhaseInbox::blackchpok_new(*blocks, round).unwrap()).collect();
            for i in 0..BLACKCHPOK_ACTIVE {
                let context = BlackChpokPhaseContext::blackchpok_new(blocks[i], round, phase).unwrap();
                for session in &handles[i] {
                    transports[i].blackchpok_queue_vote(*session, &context, votes[i].0, &votes[i].1).unwrap();
                }
            }
            let mut accepted = 0;
            for _ in 0..64 {
                for i in 0..BLACKCHPOK_ACTIVE {
                    let ready: Vec<_> = handles[i].iter().map(|session| BlackChpokTransportReady {
                        session: *session, readable: true, writable: true,
                    }).collect();
                    let batch = transports[i].blackchpok_service_ready(&mut inboxes[i], &ready).unwrap();
                    assert!(batch.expired.is_empty());
                    assert_eq!(batch.events.len(), BLACKCHPOK_ACTIVE);
                    for event in batch.events {
                        assert!(!event.closed);
                        let read = event.read.unwrap().unwrap();
                        event.write.unwrap().unwrap();
                        if matches!(read, BlackChpokTransportProgress::Complete(BlackChpokPhaseObservation::Accepted)) {
                            accepted += 1;
                        }
                    }
                }
                if accepted == BLACKCHPOK_ACTIVE * BLACKCHPOK_ACTIVE &&
                    (0..BLACKCHPOK_ACTIVE).all(|i| handles[i].iter().all(|session|
                        !transports[i].blackchpok_wants_write(*session))) {
                    break;
                }
            }
            assert_eq!(accepted, BLACKCHPOK_ACTIVE * BLACKCHPOK_ACTIVE);
            assert!(pipes.iter().flatten().all(|pipe| pipe.borrow().is_empty()));
            assert!((0..BLACKCHPOK_ACTIVE).all(|i| handles[i].iter().all(|session|
                !transports[i].blackchpok_wants_write(*session))));
            // Return owned evidence, not references into the executors.
            inboxes.into_iter().map(|inbox| (
                inbox.blackchpok_count(phase, value),
                inbox.blackchpok_count(phase, V::Nil),
                inbox.blackchpok_certificate(phase, value),
                inbox.blackchpok_certificate(phase, V::Nil),
                inbox.blackchpok_mixed_precommits(),
            )).collect::<Vec<_>>()
        };

        let mut votes = Vec::new();
        for (i, lock) in locks.iter_mut().enumerate() {
            let head = lock.blackchpok_latest().unwrap().0;
            let head = lock.blackchpok_reserve(head, A::PrevoteBlock {
                proposal: &proposal, valid_round: None, proof: &[], proposer_signature: &signature,
            }).unwrap().head;
            votes.push((value, lock.blackchpok_sign_reserved(head, |msg| Ok(blackchpok_sign(&keys[i+1], msg))).unwrap()));
        }
        let first = blackchpok_exchange(0, P::Prevote, &votes);
        let certificates: Vec<_> = first.into_iter().map(|entry| entry.2.unwrap()).collect();
        assert!(certificates.iter().all(|cert| cert == &certificates[0]));
        votes.clear();
        for (i, lock) in locks.iter_mut().enumerate() {
            let head = lock.blackchpok_latest().unwrap().0;
            // Simulate withholding the quorum from two validators until
            // their timeout: only one precommits the block.
            let (action, voted) = if i == 0 {
                (A::PrecommitBlock { proof: &certificates[0] }, value)
            } else { (A::PrecommitNil, V::Nil) };
            let head = lock.blackchpok_reserve(head, action).unwrap().head;
            votes.push((voted, lock.blackchpok_sign_reserved(head, |msg| Ok(blackchpok_sign(&keys[i+1], msg))).unwrap()));
        }
        let mixed = blackchpok_exchange(0, P::Precommit, &votes);
        let mut retained = Vec::new();
        for (i, lock) in locks.iter_mut().enumerate() {
            assert_eq!(mixed[i].0, 1);
            assert_eq!(mixed[i].1, 2);
            assert!(mixed[i].2.is_err());
            assert!(mixed[i].3.is_err());
            let proof = mixed[i].4.as_ref().unwrap();
            let head = lock.blackchpok_latest().unwrap().0;
            let next = lock.blackchpok_reserve(head, A::AdvanceMixed { proof }).unwrap().head;
            assert_eq!(lock.blackchpok_latest().unwrap().1.round, 1);
            retained.push(next);
        }
        drop(mixed);
        // Reopen all durable per-parent locks, preserving the first lock.
        drop(locks);
        let mut locks: Vec<_> = blocks.iter().enumerate().map(|(i, blocks)|
            BlackChpokPhaseLock::blackchpok_claim(&roots[i].0, blocks, (i+1) as u16, retained[i]).unwrap()).collect();
        assert!(locks[0].blackchpok_latest().unwrap().1.locked.is_some());
        let (proposer, next_value, message) = blackchpok_phase_proposal_message(blocks[0], 1, &proposal, Some(0)).unwrap();
        assert_eq!(proposer, 1);
        assert_eq!(next_value, value);
        let signature = blackchpok_sign(&keys[1], &message);
        votes.clear();
        for (i, lock) in locks.iter_mut().enumerate() {
            let head = lock.blackchpok_reserve(retained[i], A::PrevoteBlock {
                proposal: &proposal, valid_round: Some(0), proof: &certificates[i], proposer_signature: &signature,
            }).unwrap().head;
            votes.push((value, lock.blackchpok_sign_reserved(head, |msg| Ok(blackchpok_sign(&keys[i+1], msg))).unwrap()));
        }
        let prevotes: Vec<_> = blackchpok_exchange(1, P::Prevote, &votes).into_iter()
            .map(|entry| entry.2.unwrap()).collect();
        votes.clear();
        for (i, lock) in locks.iter_mut().enumerate() {
            let head = lock.blackchpok_latest().unwrap().0;
            let head = lock.blackchpok_reserve(head, A::PrecommitBlock { proof: &prevotes[i] }).unwrap().head;
            votes.push((value, lock.blackchpok_sign_reserved(head, |msg| Ok(blackchpok_sign(&keys[i+1], msg))).unwrap()));
        }
        let commits: Vec<_> = blackchpok_exchange(1, P::Precommit, &votes).into_iter()
            .map(|entry| entry.2.unwrap()).collect();
        drop(locks);
        drop(blackchpok_exchange);
        drop(blocks);
        for (i, review) in reviews.iter_mut().enumerate() {
            assert!(review.blackchpok_accept(&proposal, 0, &prevotes[i], &commits[i]).is_err());
            assert_eq!(review.blackchpok_blocks().blackchpok_head().height, 0);
            assert_eq!(review.blackchpok_accept(&proposal, 1, &prevotes[i], &commits[i]).unwrap().height, 1);
        }
        assert!(reviews.iter().all(|review| review.blackchpok_blocks().blackchpok_head()
            == reviews[0].blackchpok_blocks().blackchpok_head()));
        assert!(reviews.iter().all(|review| review.blackchpok_blocks().blackchpok_ledger()
            == reviews[0].blackchpok_blocks().blackchpok_ledger()));
        assert_eq!(reviews[0].blackchpok_blocks().blackchpok_ledger()
            .blackchpok_balance(BLACKCHPOK_ASSET, BLACKCHPOK_ACTOR), 100);
    }
}
