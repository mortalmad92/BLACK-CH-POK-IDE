//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-PUBLIC-ARCHIVE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded proof-bundle exchange and read-only verified archive projection.
//! INVARIANT: both exact phase certificates and deterministic execution before publication.
//! BOUNDARY: isolated fixed-membership review; trusted genesis and independently retained
//! archive floor required. No signer, wallet, network listener or production finality.
//! HANDOFF: docs/blackchpok_handoff.md

use std::path::Path;
use blackchpok_chain_core::{BlackChpokAccountId, BlackChpokAssetId, BlackChpokAsset,
    blackchpok_chain_admission::{BlackChpokEconomicReview,BlackChpokFeeReview}};
use crate::{
    blackchpok_consensus_phases::BLACKCHPOK_PHASE_CERTIFICATE_MAX_BYTES,
    blackchpok_consensus_rounds::BLACKCHPOK_MAX_REVIEW_ROUND,
    blackchpok_review_block::{BlackChpokReviewBlocks, BLACKCHPOK_BLOCK_MAX_BYTES},
    blackchpok_storage_lease::blackchpok_phase_block_store::{
        BlackChpokPhaseArchiveAuthority, BlackChpokPhaseArchiveError,
        BlackChpokPhaseArchiveFloor, BlackChpokPhaseBlockIdentity, BLACKCHPOK_PHASE_STORE_MAX_HEIGHT,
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

/// BLACKCHPOK_AI: MODULE=BLACKCHPOK-SYNC-PLAN; STATE=IMPLEMENTED_UNVERIFIED
/// A bounded schedule of independently provisioned exact checkpoints.
/// A plan is not a proof, freshness oracle or permission to mutate storage.
/// The caller must reopen the actual consumer at each exact checkpoint.
/// A failed/ambiguous publication must stop until independently reconciled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokSyncPlanError { Layout, Scope }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokSyncRange {
    pub prior: BlackChpokPhaseArchiveFloor,
    pub target: BlackChpokPhaseArchiveFloor,
}

pub struct BlackChpokSyncPlan<'a> {
    checkpoints: &'a [BlackChpokPhaseArchiveFloor],
}
impl<'a> BlackChpokSyncPlan<'a> {
    pub fn blackchpok_new(checkpoints: &'a [BlackChpokPhaseArchiveFloor])
        -> Result<Self, BlackChpokSyncPlanError> {
        use BlackChpokSyncPlanError as E;
        // One checkpoint is a valid already-complete plan.
        if checkpoints.is_empty() || checkpoints.len() > BLACKCHPOK_PHASE_STORE_MAX_HEIGHT as usize + 1
            || checkpoints.iter().any(|floor| floor.height > BLACKCHPOK_PHASE_STORE_MAX_HEIGHT) {
            return Err(E::Layout);
        }
        for pair in checkpoints.windows(2) {
            let count = pair[1].height.checked_sub(pair[0].height).ok_or(E::Layout)?;
            if count == 0 || count > BLACKCHPOK_CATCHUP_MAX_BLOCKS as u64
                || pair[0].record_digest == pair[1].record_digest {
                return Err(E::Layout);
            }
        }
        Ok(Self { checkpoints })
    }

    /// Resume only from an exact, independently verified plan checkpoint.
    /// Never choose a newer revision by height alone.
    pub fn blackchpok_next(&self, retained: BlackChpokPhaseArchiveFloor)
        -> Result<Option<BlackChpokSyncRange>, BlackChpokSyncPlanError> {
        use BlackChpokSyncPlanError as E;
        let index = self.checkpoints.binary_search_by_key(&retained.height, |floor| floor.height)
            .map_err(|_| E::Scope)?;
        if self.checkpoints[index] != retained { return Err(E::Scope); }
        Ok(self.checkpoints.get(index + 1).copied().map(|target|
            BlackChpokSyncRange { prior: retained, target }))
    }

    /// Do not advance a range on a success flag or an asserted height.
    /// The actual retained receipt must equal the provisioned target.
    pub fn blackchpok_confirm(&self, range: BlackChpokSyncRange, retained: BlackChpokPhaseArchiveFloor)
        -> Result<(), BlackChpokSyncPlanError> {
        if self.blackchpok_next(range.prior)? != Some(range) || range.target != retained {
            return Err(BlackChpokSyncPlanError::Scope);
        }
        Ok(())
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

    /// Retained native services may only reopen explicitly provisioned
    /// roots. In particular, an empty genesis directory is not an archive.
    pub fn blackchpok_claim_existing(root:&Path,anchor:&Path,genesis:BlackChpokReviewBlocks,
        floor:BlackChpokPhaseArchiveFloor)->Result<Self,BlackChpokPublicError>{
        let checked=|path:&Path|crate::blackchpok_storage_lease::blackchpok_require_existing_root(path)
            .map_err(|error|BlackChpokPublicError::Archive(BlackChpokPhaseArchiveError::Root(error.kind())));
        let root=checked(root)?;
        let anchor=checked(anchor)?;
        Self::blackchpok_claim(&root,&anchor,genesis,floor)
    }

    pub(crate) fn blackchpok_recover_public_target(root:&Path,anchor:&Path,genesis:BlackChpokReviewBlocks,
        prior:BlackChpokPhaseArchiveFloor,target:BlackChpokPhaseArchiveFloor,allow_repair:bool)
        ->Result<Self,BlackChpokPublicError>{
        Ok(Self{archive:BlackChpokPhaseArchiveAuthority::blackchpok_recover_public_target(
            root,anchor,genesis,prior,target,allow_repair).map_err(BlackChpokPublicError::Archive)?})
    }

    pub(crate) fn blackchpok_resume_public_transition(root:&Path,anchor:&Path,genesis:BlackChpokReviewBlocks,
        prior:BlackChpokPhaseArchiveFloor,target:BlackChpokPhaseArchiveFloor)->Result<Self,BlackChpokPublicError>{
        Ok(Self{archive:BlackChpokPhaseArchiveAuthority::blackchpok_resume_public_transition(
            root,anchor,genesis,prior,target).map_err(BlackChpokPublicError::Archive)?})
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

    pub fn blackchpok_floor_at(&self,height:u64)->Result<BlackChpokPhaseArchiveFloor,BlackChpokPublicError>{
        self.archive.blackchpok_floor_at(height).map_err(BlackChpokPublicError::Archive)
    }

    pub fn blackchpok_export_range(&self, prior: BlackChpokPhaseArchiveFloor, end: u64)
        -> Result<Vec<Vec<u8>>, BlackChpokPublicError> {
        self.archive.blackchpok_export_range(prior, end).map_err(BlackChpokPublicError::Archive)
    }

    /// Exact externally selected target; check all linked digests before
    /// mutation, then independently verify and durably publish each block.
    /// Not a multi-block transaction: a later storage/verification failure
    /// preserves any already retained prefix for explicit reconciliation.
    pub fn blackchpok_check_history_range(&self,target:BlackChpokPhaseArchiveFloor,bundles:&[Vec<u8>])
        ->Result<(),BlackChpokPublicError>{
        self.archive.blackchpok_check_batch(target,bundles).map_err(BlackChpokPublicError::Archive)
    }

    pub fn blackchpok_catch_up(&mut self, target: BlackChpokPhaseArchiveFloor, bundles: &[Vec<u8>])
        -> Result<BlackChpokPhaseBlockIdentity, BlackChpokPublicError> {
        self.blackchpok_check_history_range(target,bundles)?;
        for bytes in bundles { self.blackchpok_ingest(bytes)?; }
        let identity = self.blackchpok_identity()?;
        if BlackChpokPhaseArchiveFloor::blackchpok_from_identity(identity) != target {
            return Err(BlackChpokPublicError::Archive(BlackChpokPhaseArchiveError::AnchorMismatch));
        }
        Ok(identity)
    }

    /// Public native-asset metadata at the same independently retained head.
    /// No account selector or signer state is exposed to the Explorer.
    pub fn blackchpok_native_asset(&self) -> Result<Option<BlackChpokAsset>, BlackChpokPublicError> {
        self.blackchpok_identity()?;
        let ledger = self.archive.blackchpok_blocks().map_err(BlackChpokPublicError::Archive)?
            .blackchpok_ledger();
        Ok(ledger.blackchpok_asset(BlackChpokAssetId::Native).cloned())
    }

    /// Read-only policy view at the independently retained archive floor.
    pub fn blackchpok_fee_review(&self) -> Result<Option<BlackChpokFeeReview>, BlackChpokPublicError> {
        self.blackchpok_identity()?;
        Ok(self.archive.blackchpok_blocks().map_err(BlackChpokPublicError::Archive)?.blackchpok_fee_review())
    }

    pub fn blackchpok_economic_review(&self) -> Result<Option<BlackChpokEconomicReview>, BlackChpokPublicError> {
        self.blackchpok_identity()?;
        Ok(self.archive.blackchpok_blocks().map_err(BlackChpokPublicError::Archive)?
            .blackchpok_economic_review())
    }

    pub fn blackchpok_locked(&self,account:BlackChpokAccountId)->Result<u128,BlackChpokPublicError>{
        self.blackchpok_identity()?;
        Ok(self.archive.blackchpok_blocks().map_err(BlackChpokPublicError::Archive)?.blackchpok_ledger().blackchpok_locked(account))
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

    fn blackchpok_plan_floor(height: u64) -> BlackChpokPhaseArchiveFloor {
        let mut record_digest = [0; 48];
        record_digest[..8].copy_from_slice(&height.to_be_bytes());
        BlackChpokPhaseArchiveFloor { height, record_digest }
    }

    #[test]
    fn blackchpok_sync_plan_exact_resume_and_confirmation() {
        use BlackChpokSyncPlanError as E;
        let checkpoints = [0, 4, 8, 9, 13].map(blackchpok_plan_floor);
        let plan = BlackChpokSyncPlan::blackchpok_new(&checkpoints).unwrap();
        let mut floor = checkpoints[0];
        for target in checkpoints.iter().copied().skip(1) {
            let range = plan.blackchpok_next(floor).unwrap().unwrap();
            assert_eq!(range, BlackChpokSyncRange { prior: floor, target });
            assert_eq!(plan.blackchpok_confirm(range, floor), Err(E::Scope));
            assert_eq!(plan.blackchpok_confirm(range, target), Ok(()));
            floor = target;
        }
        assert_eq!(plan.blackchpok_next(floor), Ok(None));
        assert_eq!(plan.blackchpok_next(blackchpok_plan_floor(6)), Err(E::Scope));
        let mut wrong = checkpoints[2];
        wrong.record_digest[47] ^= 1;
        assert_eq!(plan.blackchpok_next(wrong), Err(E::Scope));
        let range = plan.blackchpok_next(checkpoints[2]).unwrap().unwrap();
        assert_eq!(range.target, checkpoints[3]);
        assert_eq!(plan.blackchpok_confirm(range, wrong), Err(E::Scope));
        assert_eq!(plan.blackchpok_confirm(BlackChpokSyncRange { prior: checkpoints[2],
            target: checkpoints[4] }, checkpoints[4]), Err(E::Scope));
    }

    #[test]
    fn blackchpok_sync_plan_refuses_invalid_layout_and_bounds() {
        let zero = blackchpok_plan_floor(0);
        let one = blackchpok_plan_floor(1);
        let five = blackchpok_plan_floor(5);
        assert!(BlackChpokSyncPlan::blackchpok_new(&[]).is_err());
        assert!(BlackChpokSyncPlan::blackchpok_new(&[zero, zero]).is_err());
        assert!(BlackChpokSyncPlan::blackchpok_new(&[one, zero]).is_err());
        assert!(BlackChpokSyncPlan::blackchpok_new(&[zero, five]).is_err());
        assert!(BlackChpokSyncPlan::blackchpok_new(&[zero,
            BlackChpokPhaseArchiveFloor { height: 1, ..zero }]).is_err());
        assert!(BlackChpokSyncPlan::blackchpok_new(&[blackchpok_plan_floor(
            BLACKCHPOK_PHASE_STORE_MAX_HEIGHT + 1)]).is_err());
        let complete = [zero];
        assert_eq!(BlackChpokSyncPlan::blackchpok_new(&complete).unwrap().blackchpok_next(zero), Ok(None));
        let full: Vec<_> = (0..=BLACKCHPOK_PHASE_STORE_MAX_HEIGHT).map(blackchpok_plan_floor).collect();
        let plan = BlackChpokSyncPlan::blackchpok_new(&full).unwrap();
        assert_eq!(plan.blackchpok_next(*full.last().unwrap()), Ok(None));
        let mut excess = full.clone();
        excess.push(*full.last().unwrap());
        assert!(BlackChpokSyncPlan::blackchpok_new(&excess).is_err());
    }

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
