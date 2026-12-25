//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-CONSENSUS-RECOVERY; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: recover a mutually consistent block, round and validator reservation bundle.
//! INVARIANT: exact independently confirmed identities and every prior vote match;
//! no partial recovery exposed, no automatic unlock or alternative history adoption.
//! BOUNDARY: protected cooperating local storage, bounded conservative review only.
//! HANDOFF: docs/blackchpok_handoff.md

use std::{io, path::Path};
use crate::blackchpok_review_block::BlackChpokReviewBlocks;
use super::{
    blackchpok_checked_root,
    blackchpok_block_store::{BlackChpokBlockStore, BlackChpokBlockIdentity, BlackChpokBlockStoreError},
    blackchpok_round_store::{BlackChpokRoundStore, BlackChpokRoundIdentity, BlackChpokRoundStoreError},
    blackchpok_vote_lock::{BlackChpokVoteLock, BlackChpokVoteIdentity, BlackChpokVoteLockError},
};

/// Provisioned by independent trusted authority, never inferred from local
/// latest filenames or candidate receipts. This is not a signed authority
/// token or an implementation of an external anti-rollback counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokRecoveryIdentity {
    pub block: BlackChpokBlockIdentity,
    pub round: BlackChpokRoundIdentity,
    pub vote: Option<BlackChpokVoteIdentity>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokRecoveryError {
    Io(io::ErrorKind),
    RootOverlap,
    Block(BlackChpokBlockStoreError),
    Round(BlackChpokRoundStoreError),
    Vote(BlackChpokVoteLockError),
    VoteIdentityMismatch,
    VoteHistoryMismatch { height: u64 },
    PrefixMismatch,
    PendingProposalMismatch,
    PendingBlock(crate::blackchpok_review_block::BlackChpokBlockError),
}

/// Read-only recovered session holds all three native leases until dropped.
/// No raw mutable store or signer access is exposed. Live coordination and
/// independent durable bundle publication remain separate gates.
pub struct BlackChpokRecoveredConsensus {
    blocks: BlackChpokBlockStore,
    rounds: BlackChpokRoundStore,
    _vote: BlackChpokVoteLock,
    identity: BlackChpokRecoveryIdentity,
}

impl BlackChpokRecoveredConsensus {
    /// Require three distinct protected existing roots. Reuse canonical
    /// record replay in each store, cross-check every reserved historical
    /// statement against the accepted block and round, and verify any
    /// pending reservation against the exact current parent and round.
    /// Retain only bounded vote metadata (at most 4096 statements), not
    /// historical block/certificate payloads. No second full ledger replay.
    /// Failure releases leases; records are never rewritten or removed.
    /// Lease acquisition may create permanent empty lock markers.
    pub fn blackchpok_recover(
        block_root: &Path, round_root: &Path, vote_root: &Path,
        genesis: BlackChpokReviewBlocks, validator: u16,
        expected: BlackChpokRecoveryIdentity,
    ) -> Result<Self, BlackChpokRecoveryError> {
        Self::blackchpok_recover_extending(block_root, round_root, vote_root,
            genesis, validator, expected, None)
    }

    // Reuse the complete bounded replay, comparing exact trusted prior
    // identities at their original positions rather than just heights.
    // Caller checks the permitted one-transition metadata policy.
    pub(super) fn blackchpok_recover_extending(
        block_root: &Path, round_root: &Path, vote_root: &Path,
        genesis: BlackChpokReviewBlocks, validator: u16,
        expected: BlackChpokRecoveryIdentity, prior: Option<BlackChpokRecoveryIdentity>,
    ) -> Result<Self, BlackChpokRecoveryError> {
        use BlackChpokRecoveryError as E;
        let initial = BlackChpokBlockStore::blackchpok_initial(&genesis).map_err(E::Block)?;
        if prior.is_some_and(|old| old.block.head.height > expected.block.head.height
            || (old.block.head.height == 0 && old.block != initial)) {
            return Err(E::PrefixMismatch);
        }
        let roots = [block_root, round_root, vote_root].map(|root| {
            blackchpok_checked_root(root).map_err(|error| E::Io(error.kind()))
        });
        let [block_root, round_root, vote_root] = roots;
        let (block_root, round_root, vote_root) = (block_root?, round_root?, vote_root?);
        for (left, right) in [
            (&block_root, &round_root), (&block_root, &vote_root), (&round_root, &vote_root)
        ] {
            if left.starts_with(right) || right.starts_with(left) { return Err(E::RootOverlap); }
        }
        let mut statements = Vec::new();
        let prior_vote = prior.and_then(|old| old.vote);
        let mut vote_prefix = prior_vote.is_none();
        let vote = BlackChpokVoteLock::blackchpok_claim_observing(
            &vote_root, &genesis, validator, expected.vote, |statement, identity| {
                statements.push(statement);
                if Some(identity) == prior_vote { vote_prefix = true; }
            }
        ).map_err(E::Vote)?;
        if !vote_prefix { return Err(E::PrefixMismatch); }
        if vote.blackchpok_latest().map_err(E::Vote)? != expected.vote {
            return Err(E::VoteIdentityMismatch);
        }
        let height = expected.block.head.height;
        let count = statements.len() as u64;
        if count < height || count.saturating_sub(height) > 1 {
            return Err(E::VoteHistoryMismatch { height });
        }
        let mut conflict = None;
        let mut block_prefix = prior.is_none_or(|old| old.block == initial);
        let mut committed_round = None;
        let mut parent = genesis.blackchpok_head().block;
        let blocks = BlackChpokBlockStore::blackchpok_claim_observing(
            &block_root, genesis, expected.block, |identity, round| {
                let head = identity.head;
                if prior.is_some_and(|old| old.block == identity) { block_prefix = true; }
                if prior.is_some_and(|old| old.block.head.height.checked_add(1) == Some(head.height)) {
                    committed_round = Some(round);
                }
                // Consecutive block replay starts at one and is bounded.
                let matches = statements.get((head.height - 1) as usize).is_some_and(|statement| {
                    statement.height == head.height && statement.parent == parent
                        && statement.block == head.block && statement.round == round
                });
                if !matches && conflict.is_none() {
                    conflict = Some(head.height);
                }
                parent = head.block;
            }
        ).map_err(E::Block)?;
        if let Some(height) = conflict { return Err(E::VoteHistoryMismatch { height }); }
        if !block_prefix { return Err(E::PrefixMismatch); }
        if let Some(old) = prior {
            if old.block != expected.block && committed_round != Some(old.round.round) {
                return Err(E::PrefixMismatch);
            }
        }
        let executor = blocks.blackchpok_blocks(expected.block).map_err(E::Block)?;
        if count > height {
            let pending = &statements[height as usize];
            if pending.parent != executor.blackchpok_head().block
                || pending.round != expected.round.round {
                return Err(E::VoteHistoryMismatch { height: pending.height });
            }
        }
        let round_prefix = prior.filter(|old| old.block == expected.block).map(|old| old.round);
        let rounds = BlackChpokRoundStore::blackchpok_claim_extending(
            &round_root, executor, &vote, expected.round, round_prefix).map_err(E::Round)?;
        Ok(Self { blocks, rounds, _vote: vote, identity: expected })
    }

    // For authority-side review, a pending reservation is not proof that
    // its proposal bytes are available. Revalidate that exact proposal.
    pub(super) fn blackchpok_check_pending(&self, proposal: Option<&[u8]>)
        -> Result<(), BlackChpokRecoveryError> {
        use BlackChpokRecoveryError as E;
        let pending = self.identity.vote.is_some_and(|vote| vote.height > self.identity.block.head.height);
        match (pending, proposal) {
            (false, None) => Ok(()),
            (true, Some(bytes)) => {
                let statement = self.blackchpok_blocks()?.blackchpok_validate(bytes, self.identity.round.round)
                    .map_err(E::PendingBlock)?;
                if self._vote.blackchpok_latest_statement().map_err(E::Vote)? != Some(statement) {
                    return Err(E::PendingProposalMismatch);
                }
                Ok(())
            }
            _ => Err(E::PendingProposalMismatch),
        }
    }

    pub fn blackchpok_identity(&self) -> BlackChpokRecoveryIdentity { self.identity }

    pub fn blackchpok_blocks(&self) -> Result<&BlackChpokReviewBlocks, BlackChpokRecoveryError> {
        self.blocks.blackchpok_blocks(self.identity.block).map_err(BlackChpokRecoveryError::Block)
    }

    pub fn blackchpok_proposer(&self) -> Result<u16, BlackChpokRecoveryError> {
        self.rounds.blackchpok_proposer(self.blackchpok_blocks()?).map_err(BlackChpokRecoveryError::Round)
    }
}

// Independent signed recovery bundle. This is an authority boundary for
// the review validator, NOT a new user wallet key or consensus authority.
// The host must provision the authority independently and retain freshness.

pub const BLACKCHPOK_RECOVERY_CONFIRM_DOMAIN: &[u8] = b"BLACKCHPOK:CONSENSUS:REVIEW-RECOVERY-CONFIRM:v1\0";
const BLACKCHPOK_RECOVERY_SCOPE_DOMAIN: &[u8] = b"BLACKCHPOK:CONSENSUS:REVIEW-RECOVERY-SCOPE:v1\0";
const BLACKCHPOK_RECOVERY_MESSAGE_BYTES: usize = BLACKCHPOK_RECOVERY_CONFIRM_DOMAIN.len()
    + 48 + 8 + 8 + 48 * 3 + 8 + 48 + 1 + 8 + 48;
pub const BLACKCHPOK_RECOVERY_CERTIFICATE_BYTES: usize =
    BLACKCHPOK_RECOVERY_MESSAGE_BYTES + crate::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;

pub struct BlackChpokRecoveryScope<'a> {
    pub journal: [u8;32],
    pub validator: u16,
    pub authority: &'a [u8; crate::BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
}

/// The complete expected identity and revision are independently retained.
/// A valid old signature, local file or authority response alone is not
/// a freshness guarantee.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokRecoveryConfirmation {
    pub revision: u64,
    pub identity: BlackChpokRecoveryIdentity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokRecoveryCertificateError {
    Scope,
    InvalidIdentity,
    Framing,
    ConfirmationMismatch,
    SignatureRejected,
    Recovery(BlackChpokRecoveryError),
}

pub(super) fn blackchpok_recovery_scope(genesis: &BlackChpokReviewBlocks, scope: &BlackChpokRecoveryScope<'_>)
    -> Result<[u8;48], BlackChpokRecoveryCertificateError> {
    use BlackChpokRecoveryCertificateError as E;
    use aws_lc_rs::digest::{Context, SHA384};
    if genesis.blackchpok_head() != genesis.blackchpok_genesis()
        || scope.journal == [0;32] || scope.authority.iter().all(|&b| b == 0) {
        return Err(E::Scope);
    }
    let set = genesis.blackchpok_set();
    let member = set.blackchpok_member(scope.validator).map_err(|_| E::Scope)?;
    // A review recovery authority must not be any pinned validator key.
    // Distinct keys do not establish distinct devices/operators; provisioning
    // must also separate account keys and enforce independent custody.
    for index in 0..set.blackchpok_member_count() {
        if &set.blackchpok_member(index as u16).map_err(|_| E::Scope)?.public == scope.authority {
            return Err(E::Scope);
        }
    }
    let head = genesis.blackchpok_genesis();
    let mut context = Context::new(&SHA384);
    context.update(BLACKCHPOK_RECOVERY_SCOPE_DOMAIN);
    context.update(&scope.journal);
    context.update(&set.blackchpok_network());
    context.update(&set.blackchpok_commitment());
    context.update(&head.block);
    context.update(&head.state);
    context.update(&scope.validator.to_be_bytes());
    context.update(&member.id);
    context.update(scope.authority);
    let mut output = [0;48];
    output.copy_from_slice(context.finish().as_ref());
    Ok(output)
}

/// Canonical message for a separately controlled authority. Encoding is
/// not authorization; the authority must verify the complete recovery
/// evidence and maintain an independent monotonic acceptance policy.
pub fn blackchpok_recovery_message(genesis: &BlackChpokReviewBlocks,
    scope: &BlackChpokRecoveryScope<'_>, expected: BlackChpokRecoveryConfirmation)
    -> Result<Vec<u8>, BlackChpokRecoveryCertificateError> {
    use BlackChpokRecoveryCertificateError as E;
    use super::{blackchpok_block_store::BLACKCHPOK_BLOCK_STORE_MAX_HEIGHT,
        blackchpok_vote_lock::BLACKCHPOK_MAX_LOCK_HEIGHT};
    use crate::blackchpok_consensus_rounds::BLACKCHPOK_MAX_REVIEW_ROUND;
    let scope_hash = blackchpok_recovery_scope(genesis, scope)?;
    let id = expected.identity;
    let height = id.block.head.height;
    if expected.revision == 0 || height > BLACKCHPOK_BLOCK_STORE_MAX_HEIGHT
        || id.round.round > BLACKCHPOK_MAX_REVIEW_ROUND
        || id.block.head.block == [0;48] || id.block.head.state == [0;48]
        || id.block.record_digest == [0;48] || id.round.digest == [0;48] {
        return Err(E::InvalidIdentity);
    }
    if height == 0 {
        if id.block != BlackChpokBlockStore::blackchpok_initial(genesis).map_err(|_| E::Scope)? {
            return Err(E::InvalidIdentity);
        }
        if id.round.round == 0 && id.round != BlackChpokRoundStore::blackchpok_initial(genesis)
            .map_err(|_| E::Scope)? {
            return Err(E::InvalidIdentity);
        }
    }
    match id.vote {
        None if height != 0 => return Err(E::InvalidIdentity),
        Some(vote) if vote.height == 0 || vote.height > BLACKCHPOK_MAX_LOCK_HEIGHT
            || vote.height < height || vote.height > height + 1 || vote.digest == [0;48] => {
            return Err(E::InvalidIdentity);
        }
        _ => {}
    }
    let mut message = Vec::with_capacity(BLACKCHPOK_RECOVERY_MESSAGE_BYTES);
    message.extend_from_slice(BLACKCHPOK_RECOVERY_CONFIRM_DOMAIN);
    message.extend_from_slice(&scope_hash);
    message.extend_from_slice(&expected.revision.to_be_bytes());
    message.extend_from_slice(&height.to_be_bytes());
    message.extend_from_slice(&id.block.head.block);
    message.extend_from_slice(&id.block.head.state);
    message.extend_from_slice(&id.block.record_digest);
    message.extend_from_slice(&id.round.round.to_be_bytes());
    message.extend_from_slice(&id.round.digest);
    match id.vote {
        None => message.extend_from_slice(&[0;57]),
        Some(vote) => {
            message.push(1);
            message.extend_from_slice(&vote.height.to_be_bytes());
            message.extend_from_slice(&vote.digest);
        }
    }
    Ok(message)
}

pub fn blackchpok_recovery_envelope(genesis: &BlackChpokReviewBlocks,
    scope: &BlackChpokRecoveryScope<'_>, expected: BlackChpokRecoveryConfirmation,
    signature: &[u8; crate::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])
    -> Result<Vec<u8>, BlackChpokRecoveryCertificateError> {
    let mut bytes = blackchpok_recovery_message(genesis, scope, expected)?;
    bytes.extend_from_slice(signature);
    Ok(bytes)
}

/// Compare the entire signed statement to independent expected state,
/// before invoking the approved verifier. No parsing of attacker-controlled
/// lengths, key discovery, automatic acceptance or signature fallback.
pub fn blackchpok_verify_recovery_confirmation(genesis: &BlackChpokReviewBlocks,
    scope: &BlackChpokRecoveryScope<'_>, expected: BlackChpokRecoveryConfirmation, certificate: &[u8])
    -> Result<(), BlackChpokRecoveryCertificateError> {
    use BlackChpokRecoveryCertificateError as E;
    if certificate.len() != BLACKCHPOK_RECOVERY_CERTIFICATE_BYTES
        || !certificate.starts_with(BLACKCHPOK_RECOVERY_CONFIRM_DOMAIN) {
        return Err(E::Framing);
    }
    let message = blackchpok_recovery_message(genesis, scope, expected)?;
    if message.as_slice() != &certificate[..BLACKCHPOK_RECOVERY_MESSAGE_BYTES] {
        return Err(E::ConfirmationMismatch);
    }
    let signature = certificate[BLACKCHPOK_RECOVERY_MESSAGE_BYTES..].try_into().map_err(|_| E::Framing)?;
    crate::blackchpok_verify_mldsa65(scope.authority, &message, signature)
        .map_err(|_| E::SignatureRejected)
}

impl BlackChpokRecoveredConsensus {
    /// Authenticate an independently provisioned exact recovery confirmation
    /// before touching any archive path, then reuse all three existing
    /// replay and exclusive lease checks. No production activation.
    pub fn blackchpok_recover_confirmed(block_root: &Path, round_root: &Path, vote_root: &Path,
        genesis: BlackChpokReviewBlocks, scope: &BlackChpokRecoveryScope<'_>,
        expected: BlackChpokRecoveryConfirmation, certificate: &[u8])
        -> Result<Self, BlackChpokRecoveryCertificateError> {
        blackchpok_verify_recovery_confirmation(&genesis, scope, expected, certificate)?;
        Self::blackchpok_recover(block_root, round_root, vote_root, genesis,
            scope.validator, expected.identity).map_err(BlackChpokRecoveryCertificateError::Recovery)
    }
}

/// Decode only the existing fixed-width confirmation format, then verify
/// the entire canonical statement and independently pinned signature.
pub(super) fn blackchpok_decode_recovery_confirmation(
    genesis: &BlackChpokReviewBlocks, scope: &BlackChpokRecoveryScope<'_>, certificate: &[u8],
) -> Result<BlackChpokRecoveryConfirmation, BlackChpokRecoveryCertificateError> {
    use BlackChpokRecoveryCertificateError as E;
    use crate::blackchpok_review_block::BlackChpokBlockHead;
    if certificate.len() != BLACKCHPOK_RECOVERY_CERTIFICATE_BYTES
        || !certificate.starts_with(BLACKCHPOK_RECOVERY_CONFIRM_DOMAIN) {
        return Err(E::Framing);
    }
    let mut bytes = &certificate[BLACKCHPOK_RECOVERY_CONFIRM_DOMAIN.len()+48
        ..BLACKCHPOK_RECOVERY_MESSAGE_BYTES];
    fn blackchpok_take<const N: usize>(bytes: &mut &[u8])
        -> Result<[u8;N], BlackChpokRecoveryCertificateError> {
        if bytes.len() < N { return Err(BlackChpokRecoveryCertificateError::Framing); }
        let (part, rest) = bytes.split_at(N);
        *bytes = rest;
        part.try_into().map_err(|_| BlackChpokRecoveryCertificateError::Framing)
    }
    let revision = u64::from_be_bytes(blackchpok_take(&mut bytes)?);
    let height = u64::from_be_bytes(blackchpok_take(&mut bytes)?);
    let block = BlackChpokBlockIdentity { head: BlackChpokBlockHead {
        height, block: blackchpok_take(&mut bytes)?, state: blackchpok_take(&mut bytes)? },
        record_digest: blackchpok_take(&mut bytes)? };
    let round = BlackChpokRoundIdentity { round: u64::from_be_bytes(blackchpok_take(&mut bytes)?),
        digest: blackchpok_take(&mut bytes)? };
    let [tag] = blackchpok_take::<1>(&mut bytes)?;
    let vote_height = u64::from_be_bytes(blackchpok_take(&mut bytes)?);
    let vote_digest = blackchpok_take::<48>(&mut bytes)?;
    let vote = match tag {
        0 if vote_height == 0 && vote_digest == [0;48] => None,
        1 => Some(BlackChpokVoteIdentity { height: vote_height, digest: vote_digest }),
        _ => return Err(E::Framing),
    };
    if !bytes.is_empty() { return Err(E::Framing); }
    let confirmation = BlackChpokRecoveryConfirmation { revision,
        identity: BlackChpokRecoveryIdentity { block, round, vote } };
    blackchpok_verify_recovery_confirmation(genesis, scope, confirmation, certificate)?;
    Ok(confirmation)
}
