//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-BLOCK-STORE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: create-only quorum block archive and exact signed replay from genesis.
//! INVARIANT: validate complete block before sync, sync before logical state swap.
//! BOUNDARY: fixed-membership review, independently confirmed exact identity,
//! private local storage; not BFT finality, network service or production authority.
//! HANDOFF: docs/blackchpok_handoff.md

use std::{io, path::Path};
use aws_lc_rs::digest::{Context, digest, SHA384};
use blackchpok_chain_core::blackchpok_checkpoint_store::{
    blackchpok_read_candidate_bounded, blackchpok_store_candidate,
    BlackChpokCheckpointError, BlackChpokCheckpointSync,
};
use crate::{
    blackchpok_consensus_quorum::BLACKCHPOK_QUORUM_MAX_BYTES,
    blackchpok_review_block::{BlackChpokReviewBlocks, BlackChpokBlockHead,
        BlackChpokBlockError, BLACKCHPOK_BLOCK_MAX_BYTES},
};
use super::{BlackChpokStorageLease, BlackChpokRevisionError, blackchpok_candidate_count};

const BLACKCHPOK_BLOCK_STORE_DOMAIN: &[u8] = b"BLACKCHPOK:CHAIN:REVIEW-BLOCK-STORE:v1\0";
const BLACKCHPOK_BLOCK_SCOPE_DOMAIN: &[u8] = b"BLACKCHPOK:CHAIN:REVIEW-BLOCK-SCOPE:v1\0";
pub const BLACKCHPOK_BLOCK_STORE_MAX_HEIGHT: u64 = 4096;
const BLACKCHPOK_BLOCK_RECORD_HEADER: usize = BLACKCHPOK_BLOCK_STORE_DOMAIN.len() + 48 + 8 + 48 + 8 + 4 + 4;
pub const BLACKCHPOK_BLOCK_RECORD_MAX: usize = BLACKCHPOK_BLOCK_RECORD_HEADER
    + BLACKCHPOK_BLOCK_MAX_BYTES + BLACKCHPOK_QUORUM_MAX_BYTES + 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokBlockIdentity {
    pub head: BlackChpokBlockHead,
    pub record_digest: [u8;48],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokBlockReceipt {
    pub identity: BlackChpokBlockIdentity,
    pub sync: BlackChpokCheckpointSync,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokBlockStoreError {
    Io(io::ErrorKind),
    Directory(BlackChpokRevisionError),
    Storage(BlackChpokCheckpointError),
    Block(BlackChpokBlockError),
    Scope,
    Layout,
    IdentityMismatch,
    Capacity,
    Poisoned,
}

impl From<BlackChpokBlockError> for BlackChpokBlockStoreError {
    fn from(error: BlackChpokBlockError) -> Self { Self::Block(error) }
}

/// Owns both the exclusive archive lease and the private replay executor.
/// Never exposes mutable ledger access. New receipts require separate
/// independent confirmation before use as a trusted opening identity.
pub struct BlackChpokBlockStore {
    lease: BlackChpokStorageLease,
    blocks: BlackChpokReviewBlocks,
    scope: [u8;48],
    identity: BlackChpokBlockIdentity,
    poisoned: bool,
}

fn blackchpok_record_digest(bytes: &[u8]) -> [u8;48] {
    let mut result = [0;48];
    result.copy_from_slice(digest(&SHA384, bytes).as_ref());
    result
}

fn blackchpok_block_scope(blocks: &BlackChpokReviewBlocks) -> [u8;48] {
    let genesis = blocks.blackchpok_genesis();
    let set = blocks.blackchpok_set();
    let mut context = Context::new(&SHA384);
    context.update(BLACKCHPOK_BLOCK_SCOPE_DOMAIN);
    context.update(&set.blackchpok_network());
    context.update(&set.blackchpok_commitment());
    context.update(&genesis.block);
    context.update(&genesis.state);
    let mut result = [0;48];
    result.copy_from_slice(context.finish().as_ref());
    result
}

fn blackchpok_record(scope: [u8;48], prior: BlackChpokBlockIdentity,
    round: u64, block: &[u8], certificate: &[u8])
    -> Result<(Vec<u8>, [u8;48]), BlackChpokBlockStoreError> {
    use BlackChpokBlockStoreError as E;
    if prior.head.height >= BLACKCHPOK_BLOCK_STORE_MAX_HEIGHT
        || block.len() > BLACKCHPOK_BLOCK_MAX_BYTES
        || certificate.len() > BLACKCHPOK_QUORUM_MAX_BYTES { return Err(E::Capacity); }
    if block.is_empty() || certificate.is_empty() { return Err(E::Layout); }
    let mut bytes = Vec::with_capacity(BLACKCHPOK_BLOCK_RECORD_HEADER + block.len() + certificate.len() + 48);
    bytes.extend_from_slice(BLACKCHPOK_BLOCK_STORE_DOMAIN);
    bytes.extend_from_slice(&scope);
    bytes.extend_from_slice(&(prior.head.height + 1).to_be_bytes());
    bytes.extend_from_slice(&prior.record_digest);
    bytes.extend_from_slice(&round.to_be_bytes());
    bytes.extend_from_slice(&(block.len() as u32).to_be_bytes());
    bytes.extend_from_slice(&(certificate.len() as u32).to_be_bytes());
    bytes.extend_from_slice(block);
    bytes.extend_from_slice(certificate);
    let hash = blackchpok_record_digest(&bytes);
    bytes.extend_from_slice(&hash);
    Ok((bytes, hash))
}

struct BlackChpokStoredBlock<'a> {
    round: u64,
    block: &'a [u8],
    certificate: &'a [u8],
    digest: [u8;48],
}

fn blackchpok_decode_record(scope: [u8;48], prior: BlackChpokBlockIdentity, bytes: &[u8])
    -> Result<BlackChpokStoredBlock<'_>, BlackChpokBlockStoreError> {
    use BlackChpokBlockStoreError as E;
    if bytes.len() > BLACKCHPOK_BLOCK_RECORD_MAX { return Err(E::Capacity); }
    if bytes.len() <= BLACKCHPOK_BLOCK_RECORD_HEADER + 48 { return Err(E::Layout); }
    let offset = BLACKCHPOK_BLOCK_STORE_DOMAIN.len() + 48 + 8 + 48;
    let round = u64::from_be_bytes(bytes[offset..offset+8].try_into().map_err(|_| E::Layout)?);
    let block_len = u32::from_be_bytes(bytes[offset+8..offset+12].try_into().map_err(|_| E::Layout)?) as usize;
    let cert_len = u32::from_be_bytes(bytes[offset+12..offset+16].try_into().map_err(|_| E::Layout)?) as usize;
    if block_len > BLACKCHPOK_BLOCK_MAX_BYTES || cert_len > BLACKCHPOK_QUORUM_MAX_BYTES {
        return Err(E::Capacity);
    }
    let split = BLACKCHPOK_BLOCK_RECORD_HEADER + block_len;
    let end = split + cert_len;
    if bytes.len() != end + 48 { return Err(E::Layout); }
    let block = &bytes[BLACKCHPOK_BLOCK_RECORD_HEADER..split];
    let certificate = &bytes[split..end];
    let (canonical, digest) = blackchpok_record(scope, prior, round, block, certificate)?;
    if canonical.as_slice() != bytes { return Err(E::Layout); }
    Ok(BlackChpokStoredBlock { round, block, certificate, digest })
}

impl BlackChpokBlockStore {
    /// Explicit trusted genesis configuration, not a freshness proof.
    pub fn blackchpok_initial(blocks: &BlackChpokReviewBlocks)
        -> Result<BlackChpokBlockIdentity, BlackChpokBlockStoreError> {
        if blocks.blackchpok_head() != blocks.blackchpok_genesis() {
            return Err(BlackChpokBlockStoreError::Scope);
        }
        Ok(BlackChpokBlockIdentity { head: blocks.blackchpok_genesis(),
            record_digest: blackchpok_block_scope(blocks) })
    }

    /// Consume a freshly provisioned genesis executor and recover exactly
    /// the independently authorized archive identity. No latest selection,
    /// suffix adoption or fallback. Reverify every certificate and operation.
    /// Bound each file before allocation; keep only one record at a time.
    pub fn blackchpok_claim(root: &Path, blocks: BlackChpokReviewBlocks,
        expected: BlackChpokBlockIdentity) -> Result<Self, BlackChpokBlockStoreError> {
        Self::blackchpok_claim_observing(root, blocks, expected, |_, _| {})
    }

    // Internal observation during the existing verified replay. No public
    // callback or partially recovered executor escapes this operation.
    pub(super) fn blackchpok_claim_observing(root: &Path, mut blocks: BlackChpokReviewBlocks,
        expected: BlackChpokBlockIdentity, mut observe: impl FnMut(BlackChpokBlockIdentity, u64))
        -> Result<Self, BlackChpokBlockStoreError> {
        use BlackChpokBlockStoreError as E;
        if expected.head.height > BLACKCHPOK_BLOCK_STORE_MAX_HEIGHT { return Err(E::Capacity); }
        let mut identity = Self::blackchpok_initial(&blocks)?;
        let scope = identity.record_digest;
        let lease = BlackChpokStorageLease::blackchpok_claim(root).map_err(|e| E::Io(e.kind()))?;
        let count = blackchpok_candidate_count(&lease.root, BLACKCHPOK_BLOCK_STORE_MAX_HEIGHT).map_err(E::Directory)?;
        if count != expected.head.height { return Err(E::IdentityMismatch); }
        for height in 1..=count {
            let bytes = blackchpok_read_candidate_bounded(&lease.root, height, BLACKCHPOK_BLOCK_RECORD_MAX)
                .map_err(E::Storage)?;
            let record = blackchpok_decode_record(scope, identity, &bytes)?;
            let head = blocks.blackchpok_accept_review(record.block, record.round, record.certificate)?;
            if head.height != height { return Err(E::Layout); }
            identity = BlackChpokBlockIdentity { head, record_digest: record.digest };
            observe(identity, record.round);
        }
        if identity != expected { return Err(E::IdentityMismatch); }
        Ok(Self { lease, blocks, scope, identity, poisoned: false })
    }

    /// Candidate identity is evidence only, not independent acceptance.
    pub fn blackchpok_identity(&self) -> Result<BlackChpokBlockIdentity, BlackChpokBlockStoreError> {
        if self.poisoned { Err(BlackChpokBlockStoreError::Poisoned) } else { Ok(self.identity) }
    }

    /// Immutable executor for proposal, vote-lock and round integration.
    /// Requires independent exact confirmation, not merely local recency.
    pub fn blackchpok_blocks(&self, confirmed: BlackChpokBlockIdentity)
        -> Result<&BlackChpokReviewBlocks, BlackChpokBlockStoreError> {
        if self.blackchpok_identity()? != confirmed { return Err(BlackChpokBlockStoreError::IdentityMismatch); }
        Ok(&self.blocks)
    }

    /// Verify full block and exact quorum via the shared executor, then
    /// persist its canonical record before publishing the logical state.
    /// Any uncertain storage result poisons this instance. No automatic
    /// retry, truncate, repair or new accepted identity publication.
    pub fn blackchpok_publish(&mut self, confirmed: BlackChpokBlockIdentity,
        block: &[u8], round: u64, certificate: &[u8])
        -> Result<BlackChpokBlockReceipt, BlackChpokBlockStoreError> {
        use BlackChpokBlockStoreError as E;
        let prior = self.blackchpok_identity()?;
        if confirmed != prior { return Err(E::IdentityMismatch); }
        let (record, record_digest) = blackchpok_record(self.scope, prior, round, block, certificate)?;
        let root = &self.lease.root;
        let mut sync = None;
        let result = self.blocks.blackchpok_accept_after(block, round, certificate, |head| {
            let stored = blackchpok_store_candidate(root, head.height, &record).map_err(E::Storage)?;
            sync = Some(stored);
            Ok(())
        });
        match result {
            Ok(head) => {
                // The private callback is called exactly once on success.
                let Some(sync) = sync else { self.poisoned = true; return Err(E::Layout); };
                self.identity = BlackChpokBlockIdentity { head, record_digest };
                Ok(BlackChpokBlockReceipt { identity: self.identity, sync })
            }
            Err(error) => {
                if matches!(error, E::Storage(_)) { self.poisoned = true; }
                Err(error)
            }
        }
    }
}
