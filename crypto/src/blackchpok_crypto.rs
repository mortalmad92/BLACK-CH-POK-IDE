//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-CRYPTO; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: shared local ML-DSA-65 verification through the approved AWS-LC library.
//! INVARIANT: exact message and raw fixed-width key/signature; no fallback.
//! BOUNDARY: verification is not identity provisioning, ledger authorization or signing.
//! HANDOFF: docs/blackchpok_handoff.md
#![deny(unsafe_code)]
// Single scoped native file-lock exception in shared src/blackchpok_unix_lock.rs.
// Additional scoped read-only Windows storage API boundary in shared native media.
// All other first-party unsafe code remains denied.

use aws_lc_rs::signature::{UnparsedPublicKey, ML_DSA_65};

pub const BLACKCHPOK_ML_DSA_PUBLIC_BYTES: usize = 1952;
pub const BLACKCHPOK_ML_DSA_SIGNATURE_BYTES: usize = 3309;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokCryptoError {
    // The upstream error is deliberately opaque. Do not invent a cause or
    // attribute an infrastructure failure to a peer as a confirmed attack.
    RejectedOrUnavailable,
}

/// Pure ML-DSA-65, empty context, raw public key, exact message, no prehash.
/// Callers must bound their message size and establish the trusted key.
/// The approved provider supplies all cryptographic operations.
pub fn blackchpok_verify_mldsa65(
    public: &[u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
    message: &[u8],
    signature: &[u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],
) -> Result<(), BlackChpokCryptoError> {
    UnparsedPublicKey::new(&ML_DSA_65, public.as_slice())
        .verify(message, signature)
        .map_err(|_| BlackChpokCryptoError::RejectedOrUnavailable)
}

#[cfg(feature = "chain-admission")]
pub mod blackchpok_chain_crypto;

#[cfg(feature = "chain-admission")]
pub mod blackchpok_replay_crypto;

#[cfg(feature = "chain-admission")]
pub mod blackchpok_checkpoint_crypto;

#[cfg(feature = "chain-admission")]
pub mod blackchpok_review_wal;

#[cfg(feature = "chain-admission")]
pub mod blackchpok_wal_anchor;

#[cfg(feature = "chain-admission")]
pub mod blackchpok_wal_inventory;

#[cfg(feature = "chain-admission")]
pub mod blackchpok_storage_lease;

pub mod blackchpok_consensus_quorum;

pub mod blackchpok_discovery_hint;
pub mod blackchpok_code_mesh;
pub mod blackchpok_chunk_fabric;
pub mod blackchpok_resource_gate;
#[cfg(feature = "chain-admission")]
pub mod blackchpok_host_storage;
#[cfg(feature = "chain-admission")]
#[path = "../../src/blackchpok_native_media.rs"]
pub mod blackchpok_native_media;

#[cfg(feature = "chain-admission")]
pub mod blackchpok_review_block;

#[cfg(feature = "chain-admission")]
pub mod blackchpok_consensus_rounds;

#[cfg(feature = "chain-admission")]
pub mod blackchpok_consensus_phases;

#[cfg(feature = "chain-admission")]
pub mod blackchpok_phase_transport;

#[cfg(feature = "chain-admission")]
pub mod blackchpok_public_archive;

// Shared native role wire code is also compiled by the separate bins.
#[cfg(feature = "chain-admission")]
extern crate self as blackchpok_crypto;
#[cfg(feature = "chain-admission")]
pub mod blackchpok_role_process;
#[cfg(feature = "chain-admission")]
pub mod blackchpok_history_exchange;
#[cfg(feature = "chain-admission")]
pub mod blackchpok_explorer_cache;
#[cfg(feature = "chain-admission")]
#[allow(unsafe_code)] // Narrow native service-control FFI, no transport or storage authority.
pub mod blackchpok_service_control;

#[cfg(all(feature="chain-admission",any(windows,target_os="linux",target_os="macos")))]
pub mod blackchpok_native_role_service;

#[cfg(all(feature="chain-admission",any(windows,target_os="linux",target_os="macos")))]
pub mod blackchpok_tls_channel;
#[cfg(all(feature="chain-admission",any(windows,target_os="linux",target_os="macos")))]
pub mod blackchpok_history_transport;
#[cfg(all(feature="chain-admission",any(windows,target_os="linux",target_os="macos")))]
pub mod blackchpok_tls_identity;

#[cfg(feature = "chain-admission")]
pub mod blackchpok_explorer_attestation;

#[cfg(feature = "chain-admission")]
pub mod blackchpok_proposal_exchange;

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use aws_lc_rs::signature::{KeyPair, PqdsaKeyPair, ML_DSA_65_SIGNING};

    // Synthetic ephemeral keys only. No production signing API or key export.
    pub(super) fn blackchpok_key() -> PqdsaKeyPair {
        PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).expect("ML-DSA-65 test key generation")
    }

    pub(super) fn blackchpok_public(key: &PqdsaKeyPair) -> [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES] {
        key.public_key().as_ref().try_into().expect("raw ML-DSA-65 public length")
    }

    pub(super) fn blackchpok_sign(key: &PqdsaKeyPair, message: &[u8]) -> [u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES] {
        let mut signature = [0; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES];
        let written = key.sign(message, &mut signature).expect("ML-DSA-65 test signing");
        assert_eq!(written, signature.len());
        signature
    }

    #[test]
    fn blackchpok_real_signature_accepts_exact_message_only() {
        let key = blackchpok_key();
        let public = blackchpok_public(&key);
        let message = b"BLACKCHPOK:CRYPTO:TEST:v1\0independent-message";
        let signature = blackchpok_sign(&key, message);
        assert_eq!(blackchpok_verify_mldsa65(&public, message, &signature), Ok(()));
        let mut modified = message.to_vec();
        modified[0] ^= 1;
        assert_eq!(blackchpok_verify_mldsa65(&public, &modified, &signature), Err(BlackChpokCryptoError::RejectedOrUnavailable));
        let mut changed = signature;
        changed[0] ^= 1;
        assert!(blackchpok_verify_mldsa65(&public, message, &changed).is_err());
        assert!(blackchpok_verify_mldsa65(&blackchpok_public(&blackchpok_key()), message, &signature).is_err());
        assert!(blackchpok_verify_mldsa65(&public, &[], &signature).is_err());
        assert_eq!(blackchpok_verify_mldsa65(&public, message, &signature), Ok(()));
    }

    #[test]
    fn blackchpok_empty_or_corrupt_signature_rejected() {
        let key = blackchpok_key();
        let public = blackchpok_public(&key);
        assert!(blackchpok_verify_mldsa65(&public, b"test", &[0; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES]).is_err());
        let signature = blackchpok_sign(&key, b"test");
        let mut changed_public = public;
        changed_public[0] ^= 1;
        assert!(blackchpok_verify_mldsa65(&changed_public, b"test", &signature).is_err());
    }
}
