//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-PUBLIC-ARCHIVE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded proof-bundle exchange and read-only verified archive projection.
//! INVARIANT: both exact phase certificates and deterministic execution before publication.
//! BOUNDARY: isolated fixed-membership review; trusted genesis and independently retained
//! archive floor required. No signer, wallet, network listener or production finality.
//! HANDOFF: docs/blackchpok_handoff.md

use std::path::Path;
use blackchpok_chain_core::{BlackChpokAccountId, BlackChpokAssetId, BlackChpokAsset};
use crate::{
    blackchpok_consensus_phases::BLACKCHPOK_PHASE_CERTIFICATE_MAX_BYTES,
    blackchpok_consensus_rounds::BLACKCHPOK_MAX_REVIEW_ROUND,
    blackchpok_review_block::{BlackChpokReviewBlocks, BLACKCHPOK_BLOCK_MAX_BYTES},
    blackchpok_storage_lease::blackchpok_phase_block_store::{
        BlackChpokPhaseArchiveAuthority, BlackChpokPhaseArchiveError,
        BlackChpokPhaseArchiveFloor, BlackChpokPhaseBlockIdentity,
    },
};

const BLACKCHPOK_PUBLIC_DOMAIN: &[u8] = b"BLACKCHPOK:CHAIN:PUBLIC-BUNDLE:v1\0";
pub const BLACKCHPOK_CATCHUP_MAX_BLOCKS: usize = 4;
pub const BLACKCHPOK_PUBLIC_HEADER_BYTES: usize = BLACKCHPOK_PUBLIC_DOMAIN.len() + 8 + 12;
pub const BLACKCHPOK_PUBLIC_MAX_BYTES: usize = BLACKCHPOK_PUBLIC_HEADER_BYTES
    + BLACKCHPOK_BLOCK_MAX_BYTES + 2 * BLACKCHPOK_PHASE_CERTIFICATE_MAX_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokPublicError {
    Framing,
    Capacity,
    Round,
    Archive(BlackChpokPhaseArchiveError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokPublicBundle<'a> {
    pub round: u64,
    pub proposal: &'a [u8],
    pub prevote: &'a [u8],
    pub precommit: &'a [u8],
}

fn blackchpok_public_lengths(header: &[u8]) -> Result<(u64, [usize; 3]), BlackChpokPublicError> {
    use BlackChpokPublicError as E;
    if header.len() != BLACKCHPOK_PUBLIC_HEADER_BYTES || !header.starts_with(BLACKCHPOK_PUBLIC_DOMAIN) {
        return Err(E::Framing);
    }
    let offset = BLACKCHPOK_PUBLIC_DOMAIN.len();
    let round = u64::from_be_bytes(header[offset..offset + 8].try_into().map_err(|_| E::Framing)?);
    if round > BLACKCHPOK_MAX_REVIEW_ROUND { return Err(E::Round); }
    let mut sizes = [0; 3];
    for (index, size) in sizes.iter_mut().enumerate() {
        let start = offset + 8 + index * 4;
        *size = usize::try_from(u32::from_be_bytes(header[start..start + 4].try_into()
            .map_err(|_| E::Framing)?)).map_err(|_| E::Capacity)?;
    }
    for (size, limit) in sizes.into_iter().zip([BLACKCHPOK_BLOCK_MAX_BYTES,
        BLACKCHPOK_PHASE_CERTIFICATE_MAX_BYTES, BLACKCHPOK_PHASE_CERTIFICATE_MAX_BYTES]) {
        if size == 0 { return Err(E::Framing); }
        if size > limit { return Err(E::Capacity); }
    }
    Ok((round, sizes))
}

/// Validate only the fixed header before allocating or reading the body.
/// The result includes the header. This is framing, not authentication.
pub fn blackchpok_public_frame_len(header: &[u8]) -> Result<usize, BlackChpokPublicError> {
    let (_, sizes) = blackchpok_public_lengths(header)?;
    Ok(BLACKCHPOK_PUBLIC_HEADER_BYTES + sizes.iter().sum::<usize>())
}

impl<'a> BlackChpokPublicBundle<'a> {
    pub fn blackchpok_encode(&self) -> Result<Vec<u8>, BlackChpokPublicError> {
        use BlackChpokPublicError as E;
        let mut bytes = BLACKCHPOK_PUBLIC_DOMAIN.to_vec();
        bytes.extend_from_slice(&self.round.to_be_bytes());
        for part in [self.proposal, self.prevote, self.precommit] {
            let size = u32::try_from(part.len()).map_err(|_| E::Capacity)?;
            bytes.extend_from_slice(&size.to_be_bytes());
        }
        let total = blackchpok_public_frame_len(&bytes)?;
        bytes.reserve_exact(total - bytes.len());
        for part in [self.proposal, self.prevote, self.precommit] {
            bytes.extend_from_slice(part);
        }
        Ok(bytes)
    }

    pub fn blackchpok_decode(bytes: &'a [u8]) -> Result<Self, BlackChpokPublicError> {
        use BlackChpokPublicError as E;
        if bytes.len() > BLACKCHPOK_PUBLIC_MAX_BYTES { return Err(E::Capacity); }
        let header = bytes.get(..BLACKCHPOK_PUBLIC_HEADER_BYTES).ok_or(E::Framing)?;
        let (round, sizes) = blackchpok_public_lengths(header)?;
        if bytes.len() != BLACKCHPOK_PUBLIC_HEADER_BYTES + sizes.iter().sum::<usize>() {
            return Err(E::Framing);
        }
        let start = BLACKCHPOK_PUBLIC_HEADER_BYTES;
        let a = start + sizes[0];
        let b = a + sizes[1];
        Ok(Self { round, proposal: &bytes[start..a], prevote: &bytes[a..b], precommit: &bytes[b..] })
    }
}

/// Ledger-scoped asset and account identifiers, not final public addresses.
/// A projection is a local verified observation, not a standalone proof.
/// Consumers must not infer current network freshness from the head alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlackChpokPublicBalance {
    pub identity: BlackChpokPhaseBlockIdentity,
    pub asset: BlackChpokAssetId,
    pub account: BlackChpokAccountId,
    pub metadata: BlackChpokAsset,
    pub amount: u128,
}

/// A non-signing replica that exposes only verified ingestion and bounded
/// queries. It owns its own archive/anchor; no mutable ledger or signer.
pub struct BlackChpokPublicObserver {
    archive: BlackChpokPhaseArchiveAuthority,
}

impl BlackChpokPublicObserver {
    pub fn blackchpok_initialize(root: &Path, anchor: &Path, genesis: BlackChpokReviewBlocks)
        -> Result<Self, BlackChpokPublicError> {
        Ok(Self { archive: BlackChpokPhaseArchiveAuthority::blackchpok_initialize(root, anchor, genesis)
            .map_err(BlackChpokPublicError::Archive)? })
    }

    pub fn blackchpok_claim(root: &Path, anchor: &Path, genesis: BlackChpokReviewBlocks,
        floor: BlackChpokPhaseArchiveFloor) -> Result<Self, BlackChpokPublicError> {
        let archive = BlackChpokPhaseArchiveAuthority::blackchpok_claim(root, anchor, genesis, floor)
            .map_err(BlackChpokPublicError::Archive)?;
        // The underlying recovery authority accepts a retained minimum.
        // Public consumers require the exact externally selected receipt,
        // not automatic adoption of a newer locally discovered revision.
        let identity = archive.blackchpok_identity().map_err(BlackChpokPublicError::Archive)?;
        if identity.head.height != floor.height || identity.record_digest != floor.record_digest {
            return Err(BlackChpokPublicError::Archive(BlackChpokPhaseArchiveError::AnchorMismatch));
        }
        Ok(Self { archive })
    }

    pub fn blackchpok_ingest(&mut self, bytes: &[u8])
        -> Result<BlackChpokPhaseBlockIdentity, BlackChpokPublicError> {
        let bundle = BlackChpokPublicBundle::blackchpok_decode(bytes)?;
        let receipt = self.archive.blackchpok_publish(bundle.proposal, bundle.round,
            bundle.prevote, bundle.precommit).map_err(BlackChpokPublicError::Archive)?;
        Ok(receipt.block.identity)
    }

    pub fn blackchpok_identity(&self) -> Result<BlackChpokPhaseBlockIdentity, BlackChpokPublicError> {
        self.archive.blackchpok_identity().map_err(BlackChpokPublicError::Archive)
    }

    /// Canonical proof bytes from the last independently retained archive head.
    pub fn blackchpok_export_latest(&self) -> Result<Vec<u8>, BlackChpokPublicError> {
        self.archive.blackchpok_export_latest().map_err(BlackChpokPublicError::Archive)
    }

    pub fn blackchpok_export_range(&self, prior: BlackChpokPhaseArchiveFloor, end: u64)
        -> Result<Vec<Vec<u8>>, BlackChpokPublicError> {
        self.archive.blackchpok_export_range(prior, end).map_err(BlackChpokPublicError::Archive)
    }

    /// Exact externally selected target; check all linked digests before
    /// mutation, then independently verify and durably publish each block.
    /// Not a multi-block transaction: a later storage/verification failure
    /// preserves any already retained prefix for explicit reconciliation.
    pub fn blackchpok_catch_up(&mut self, target: BlackChpokPhaseArchiveFloor, bundles: &[Vec<u8>])
        -> Result<BlackChpokPhaseBlockIdentity, BlackChpokPublicError> {
        self.archive.blackchpok_check_batch(target, bundles).map_err(BlackChpokPublicError::Archive)?;
        for bytes in bundles { self.blackchpok_ingest(bytes)?; }
        let identity = self.blackchpok_identity()?;
        if BlackChpokPhaseArchiveFloor::blackchpok_from_identity(identity) != target {
            return Err(BlackChpokPublicError::Archive(BlackChpokPhaseArchiveError::AnchorMismatch));
        }
        Ok(identity)
    }

    pub fn blackchpok_balance(&self, asset: BlackChpokAssetId, account: BlackChpokAccountId)
        -> Result<Option<BlackChpokPublicBalance>, BlackChpokPublicError> {
        let identity = self.blackchpok_identity()?;
        let ledger = self.archive.blackchpok_blocks().map_err(BlackChpokPublicError::Archive)?
            .blackchpok_ledger();
        Ok(ledger.blackchpok_asset(asset).map(|metadata| BlackChpokPublicBalance {
            identity, asset, account, metadata: metadata.clone(),
            amount: ledger.blackchpok_balance(asset, account),
        }))
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;

    #[test]
    fn blackchpok_public_bundle_exact_and_bounded() {
        use BlackChpokPublicError as E;
        let bundle = BlackChpokPublicBundle { round: 2, proposal: b"block",
            prevote: b"prevote", precommit: b"precommit" };
        let bytes = bundle.blackchpok_encode().unwrap();
        assert_eq!(blackchpok_public_frame_len(&bytes[..BLACKCHPOK_PUBLIC_HEADER_BYTES]), Ok(bytes.len()));
        assert_eq!(BlackChpokPublicBundle::blackchpok_decode(&bytes), Ok(bundle));
        for len in 0..bytes.len() {
            assert!(BlackChpokPublicBundle::blackchpok_decode(&bytes[..len]).is_err());
        }
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert_eq!(BlackChpokPublicBundle::blackchpok_decode(&trailing), Err(E::Framing));
        let mut huge = bytes.clone();
        let offset = BLACKCHPOK_PUBLIC_DOMAIN.len() + 8;
        huge[offset..offset + 4].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(blackchpok_public_frame_len(&huge[..BLACKCHPOK_PUBLIC_HEADER_BYTES]), Err(E::Capacity));
        huge[offset..offset + 4].copy_from_slice(&0u32.to_be_bytes());
        assert_eq!(blackchpok_public_frame_len(&huge[..BLACKCHPOK_PUBLIC_HEADER_BYTES]), Err(E::Framing));
        let mut wrong = bytes.clone();
        wrong[0] ^= 1;
        assert_eq!(BlackChpokPublicBundle::blackchpok_decode(&wrong), Err(E::Framing));
        let bad = BlackChpokPublicBundle { round: BLACKCHPOK_MAX_REVIEW_ROUND + 1, ..bundle };
        assert_eq!(bad.blackchpok_encode(), Err(E::Round));
    }
}
