//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-OWNER-POLICY-STORE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: immutable independently pinned owner-route policy retention.
//! BOUNDARY: private cooperating local store; independent exact floor required.
//! No plaintext addresses, automatic latest selection, deletion or rollback.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]

use std::path::Path;
use blackchpok_chain_core::blackchpok_checkpoint_store::{
    blackchpok_read_candidate_bounded, blackchpok_store_candidate, blackchpok_resync_candidate,
    BlackChpokCheckpointError,
};
use crate::blackchpok_discovery_hint::{
    BlackChpokDiscoveryError, BlackChpokOwnerPolicy, BlackChpokOwnerPolicyFloor, BlackChpokOwnerPolicyTrust,
    BLACKCHPOK_OWNER_POLICY_MAX_REVISION, BLACKCHPOK_OWNER_POLICY_MAX_BYTES,
};
use super::{BlackChpokStorageLease, BlackChpokRevisionError, blackchpok_candidate_count};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokOwnerPolicyStoreError {
    Io(std::io::ErrorKind), Layout(BlackChpokRevisionError), Storage(BlackChpokCheckpointError),
    Policy(BlackChpokDiscoveryError), Floor,
}

fn blackchpok_read_exact(lease: &BlackChpokStorageLease, trust: &BlackChpokOwnerPolicyTrust<'_>,
    floor: BlackChpokOwnerPolicyFloor) -> Result<BlackChpokOwnerPolicy, BlackChpokOwnerPolicyStoreError> {
    use BlackChpokOwnerPolicyStoreError as E;
    if floor.revision == 0 || blackchpok_candidate_count(&lease.root, BLACKCHPOK_OWNER_POLICY_MAX_REVISION)
        .map_err(E::Layout)? != floor.revision { return Err(E::Floor); }
    let bytes = blackchpok_read_candidate_bounded(&lease.root, floor.revision, BLACKCHPOK_OWNER_POLICY_MAX_BYTES)
        .map_err(E::Storage)?;
    let policy = BlackChpokOwnerPolicy::blackchpok_verify(trust, floor, &bytes).map_err(E::Policy)?;
    blackchpok_resync_candidate(&lease.root, floor.revision, &bytes).map_err(E::Storage)?;
    Ok(policy)
}

/// Hold the cooperating lease for the verified current policy's lifetime.
/// The consumer cannot reopen an older on-disk policy while newer records
/// exist. The caller still needs an independently retained current floor.
pub struct BlackChpokOwnerPolicyStore {
    _lease: BlackChpokStorageLease,
    policy: BlackChpokOwnerPolicy,
}
impl BlackChpokOwnerPolicyStore {
    pub fn blackchpok_open(root: &Path, trust: &BlackChpokOwnerPolicyTrust<'_>, floor: BlackChpokOwnerPolicyFloor)
        -> Result<Self, BlackChpokOwnerPolicyStoreError> {
        use BlackChpokOwnerPolicyStoreError as E;
        // Never create a lease marker for a missing/unprovisioned read.
        std::fs::symlink_metadata(root.join("blackchpok_storage.lock")).map_err(|e| E::Io(e.kind()))?;
        let lease = BlackChpokStorageLease::blackchpok_claim(root).map_err(|e| E::Io(e.kind()))?;
        let policy = blackchpok_read_exact(&lease, trust, floor)?;
        Ok(Self { _lease: lease, policy })
    }

    /// Explicit publication only. The new independently approved floor and
    /// both signatures must already exist. No guessed recovery or overwrite.
    /// After uncertain publication stop and independently reconcile.
    pub fn blackchpok_publish(root: &Path, trust: &BlackChpokOwnerPolicyTrust<'_>,
        prior: Option<BlackChpokOwnerPolicyFloor>, next: BlackChpokOwnerPolicyFloor, bytes: &[u8])
        -> Result<Self, BlackChpokOwnerPolicyStoreError> {
        use BlackChpokOwnerPolicyStoreError as E;
        let policy = BlackChpokOwnerPolicy::blackchpok_verify(trust, next, bytes).map_err(E::Policy)?;
        match prior {
            Some(floor) if floor.revision.checked_add(1) == Some(next.revision)
                && floor.digest == policy.blackchpok_prior() => {}
            None if next.revision == 1 && policy.blackchpok_prior() == [0;48] => {}
            _ => return Err(E::Floor),
        }
        let lease = BlackChpokStorageLease::blackchpok_claim(root).map_err(|e| E::Io(e.kind()))?;
        if let Some(floor) = prior {
            blackchpok_read_exact(&lease, trust, floor)?;
        } else if blackchpok_candidate_count(&lease.root, BLACKCHPOK_OWNER_POLICY_MAX_REVISION)
            .map_err(E::Layout)? != 0 { return Err(E::Floor); }
        blackchpok_store_candidate(&lease.root, next.revision, bytes).map_err(E::Storage)?;
        let policy = blackchpok_read_exact(&lease, trust, next)?;
        Ok(Self { _lease: lease, policy })
    }
    pub fn blackchpok_policy(&self) -> &BlackChpokOwnerPolicy { &self.policy }
}
