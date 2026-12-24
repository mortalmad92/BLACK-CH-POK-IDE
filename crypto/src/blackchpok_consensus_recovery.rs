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
        use BlackChpokRecoveryError as E;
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
        let vote = BlackChpokVoteLock::blackchpok_claim_observing(
            &vote_root, &genesis, validator, expected.vote, |statement| statements.push(statement)
        ).map_err(E::Vote)?;
        if vote.blackchpok_latest().map_err(E::Vote)? != expected.vote {
            return Err(E::VoteIdentityMismatch);
        }
        let height = expected.block.head.height;
        let count = statements.len() as u64;
        if count < height || count.saturating_sub(height) > 1 {
            return Err(E::VoteHistoryMismatch { height });
        }
        let mut conflict = None;
        let mut parent = genesis.blackchpok_head().block;
        let blocks = BlackChpokBlockStore::blackchpok_claim_observing(
            &block_root, genesis, expected.block, |head, round| {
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
        let executor = blocks.blackchpok_blocks(expected.block).map_err(E::Block)?;
        if count > height {
            let pending = &statements[height as usize];
            if pending.parent != executor.blackchpok_head().block
                || pending.round != expected.round.round {
                return Err(E::VoteHistoryMismatch { height: pending.height });
            }
        }
        let rounds = BlackChpokRoundStore::blackchpok_claim(&round_root, executor, &vote, expected.round)
            .map_err(E::Round)?;
        Ok(Self { blocks, rounds, _vote: vote, identity: expected })
    }

    pub fn blackchpok_identity(&self) -> BlackChpokRecoveryIdentity { self.identity }

    pub fn blackchpok_blocks(&self) -> Result<&BlackChpokReviewBlocks, BlackChpokRecoveryError> {
        self.blocks.blackchpok_blocks(self.identity.block).map_err(BlackChpokRecoveryError::Block)
    }

    pub fn blackchpok_proposer(&self) -> Result<u16, BlackChpokRecoveryError> {
        self.rounds.blackchpok_proposer(self.blackchpok_blocks()?).map_err(BlackChpokRecoveryError::Round)
    }
}
