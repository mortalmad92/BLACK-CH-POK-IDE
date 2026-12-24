//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-CHECKPOINT-CRYPTO; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: validate an immutable review checkpoint before writing or returning it.
//! INVARIANT: expected digest and revision originate outside candidate storage.
//! BOUNDARY: review only; host owns storage lease, pins, revision and expected digest.
//! HANDOFF: docs/blackchpok_handoff.md

use std::path::Path;
use blackchpok_chain_core::{
    BlackChpokAccountId, BlackChpokLedgerLimits, BlackChpokNetworkId,
    blackchpok_chain_admission::{BlackChpokReviewAdmission, BLACKCHPOK_ML_DSA_PUBLIC_BYTES},
    blackchpok_checkpoint_store::{blackchpok_read_candidate, blackchpok_store_candidate,
        BlackChpokCheckpointError, BlackChpokCheckpointSync},
};
use crate::{
    blackchpok_chain_crypto::BlackChpokMldsa65Verifier,
    blackchpok_replay_crypto::{blackchpok_recover_review, BlackChpokRecoveryError, BLACKCHPOK_REPLAY_DIGEST_BYTES},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokCheckpointReviewError {
    Storage(BlackChpokCheckpointError),
    Recovery(BlackChpokRecoveryError),
}

/// Trusted evaluation configuration. The caller must independently bind
/// revision, expected digest, pins, network and precision to the intended
/// history. Never populate these fields from untrusted checkpoint metadata.
pub struct BlackChpokCheckpointAuthority<'a> {
    pub revision: u64,
    pub network: BlackChpokNetworkId,
    pub decimals: u8,
    pub limits: BlackChpokLedgerLimits,
    pub pins: &'a [(BlackChpokAccountId, [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES])],
    pub expected: &'a [u8; BLACKCHPOK_REPLAY_DIGEST_BYTES],
}

impl BlackChpokCheckpointAuthority<'_> {
    fn blackchpok_validate(&self, bytes: &[u8])
        -> Result<BlackChpokReviewAdmission<BlackChpokMldsa65Verifier>, BlackChpokCheckpointReviewError> {
        if self.revision == 0 {
            return Err(BlackChpokCheckpointReviewError::Storage(BlackChpokCheckpointError::InvalidRevision));
        }
        blackchpok_recover_review(self.network, self.decimals, self.limits, self.pins, self.expected, bytes)
            .map_err(BlackChpokCheckpointReviewError::Recovery)
    }

    /// Validate complete history before touching disk. This stores a review
    /// candidate only. A sync receipt is not a committed chain revision.
    pub fn blackchpok_save(&self, root: &Path, bytes: &[u8])
        -> Result<BlackChpokCheckpointSync, BlackChpokCheckpointReviewError> {
        let _candidate = self.blackchpok_validate(bytes)?;
        blackchpok_store_candidate(root, self.revision, bytes).map_err(BlackChpokCheckpointReviewError::Storage)
    }

    /// Do not select a different revision after any failure. Full signature,
    /// digest, network, nonce and accounting checks precede returning state.
    pub fn blackchpok_restore(&self, root: &Path)
        -> Result<BlackChpokReviewAdmission<BlackChpokMldsa65Verifier>, BlackChpokCheckpointReviewError> {
        let bytes = blackchpok_read_candidate(root, self.revision).map_err(BlackChpokCheckpointReviewError::Storage)?;
        self.blackchpok_validate(&bytes)
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use crate::blackchpok_tests::{blackchpok_key, blackchpok_public, blackchpok_sign};
    use crate::blackchpok_replay_crypto::blackchpok_replay_digest;
    use blackchpok_chain_core::{
        BlackChpokAssetId, BlackChpokExecutionRequest, BlackChpokOperation, BlackChpokSupplyPolicy,
        blackchpok_chain_admission::{blackchpok_review_envelope, blackchpok_review_message},
        blackchpok_chain_replay::blackchpok_encode_replay,
    };
    use std::{fs, path::PathBuf, sync::atomic::{AtomicUsize, Ordering}};
    static BLACKCHPOK_SEQ: AtomicUsize = AtomicUsize::new(0);

    struct BlackChpokTestDir(PathBuf);
    impl BlackChpokTestDir {
        fn blackchpok_new() -> Self {
            let base = std::env::temp_dir().canonicalize().unwrap();
            for _ in 0..128 {
                let n = BLACKCHPOK_SEQ.fetch_add(1, Ordering::Relaxed);
                let path = base.join(format!("blackchpok_crypto_checkpoint_{}_{n}", std::process::id()));
                let mut builder = fs::DirBuilder::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    builder.mode(0o700);
                }
                match builder.create(&path) {
                    Ok(()) => return Self(path),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => panic!("create synthetic checkpoint root: {e}"),
                }
            }
            panic!("synthetic checkpoint root exhausted");
        }
    }
    impl Drop for BlackChpokTestDir {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    const BLACKCHPOK_NET: [u8;32] = [9;32];
    const BLACKCHPOK_ACTOR: [u8;32] = [1;32];
    type BlackChpokPin = (BlackChpokAccountId, [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES]);

    fn blackchpok_fixture() -> (Vec<u8>, [BlackChpokPin;1]) {
        let key = blackchpok_key();
        let request = BlackChpokExecutionRequest { network: BLACKCHPOK_NET, actor: BLACKCHPOK_ACTOR, nonce: 0,
            operation: BlackChpokOperation::CreateAsset { symbol: "TEST".into(), decimals: 2,
                initial: 100, policy: BlackChpokSupplyPolicy::Fixed }};
        let signature = blackchpok_sign(&key, &blackchpok_review_message(&request).unwrap());
        let frame = blackchpok_review_envelope(&request, &signature).unwrap();
        (blackchpok_encode_replay(BLACKCHPOK_NET, 8, &[&frame]).unwrap(),
            [(BLACKCHPOK_ACTOR, blackchpok_public(&key))])
    }

    fn blackchpok_authority<'a>(revision: u64, pins: &'a [BlackChpokPin],
        expected: &'a [u8; BLACKCHPOK_REPLAY_DIGEST_BYTES]) -> BlackChpokCheckpointAuthority<'a> {
        BlackChpokCheckpointAuthority { revision, network: BLACKCHPOK_NET, decimals: 8,
            limits: BlackChpokLedgerLimits { assets: 4, balances: 4, actors: 2 }, pins, expected }
    }

    #[test]
    fn blackchpok_real_signed_disk_roundtrip_and_no_overwrite() {
        let root = BlackChpokTestDir::blackchpok_new();
        let (bytes, pins) = blackchpok_fixture();
        let expected = blackchpok_replay_digest(&bytes).unwrap();
        let authority = blackchpok_authority(1, &pins, &expected);
        authority.blackchpok_save(&root.0, &bytes).unwrap();
        let recovered = authority.blackchpok_restore(&root.0).unwrap();
        let asset = BlackChpokAssetId::Issued { creator: BLACKCHPOK_ACTOR, nonce: 0 };
        assert_eq!(recovered.blackchpok_ledger().blackchpok_balance(asset, BLACKCHPOK_ACTOR), 100);
        assert_eq!(recovered.blackchpok_ledger().blackchpok_next_nonce(BLACKCHPOK_ACTOR), 1);
        assert_eq!(authority.blackchpok_save(&root.0, &bytes),
            Err(BlackChpokCheckpointReviewError::Storage(BlackChpokCheckpointError::AlreadyExists)));
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 1);
    }

    #[test]
    fn blackchpok_wrong_digest_never_creates_and_torn_file_never_restores() {
        use BlackChpokCheckpointReviewError as E;
        let root = BlackChpokTestDir::blackchpok_new();
        let (bytes, pins) = blackchpok_fixture();
        let expected = blackchpok_replay_digest(&bytes).unwrap();
        let bad = [0u8; BLACKCHPOK_REPLAY_DIGEST_BYTES];
        assert_eq!(blackchpok_authority(1, &pins, &bad).blackchpok_save(&root.0, &bytes),
            Err(E::Recovery(BlackChpokRecoveryError::DigestMismatch)));
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 0);
        let authority = blackchpok_authority(1, &pins, &expected);
        authority.blackchpok_save(&root.0, &bytes).unwrap();
        // Synthetic torn-write fixture, not a physical power-cut test.
        let path = root.0.join("blackchpok_review_0000000000000001.bin");
        let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len((bytes.len()-1) as u64).unwrap();
        drop(file);
        assert!(matches!(authority.blackchpok_restore(&root.0), Err(E::Recovery(BlackChpokRecoveryError::DigestMismatch))));
        assert_eq!(authority.blackchpok_save(&root.0, &bytes),
            Err(E::Storage(BlackChpokCheckpointError::AlreadyExists)));
        assert_eq!(fs::metadata(&path).unwrap().len(), (bytes.len()-1) as u64);
    }

    #[test]
    fn blackchpok_no_automatic_rollback_to_older_revision() {
        let root = BlackChpokTestDir::blackchpok_new();
        let (bytes, pins) = blackchpok_fixture();
        let expected = blackchpok_replay_digest(&bytes).unwrap();
        blackchpok_authority(1, &pins, &expected).blackchpok_save(&root.0, &bytes).unwrap();
        assert!(matches!(blackchpok_authority(2, &pins, &expected).blackchpok_restore(&root.0),
            Err(BlackChpokCheckpointReviewError::Storage(BlackChpokCheckpointError::Io(std::io::ErrorKind::NotFound)))));
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 1);
    }
}
