//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-CHAIN-CRYPTO; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: connect the approved shared verifier to isolated Chain review admission.
//! INVARIANT: no alternative algorithm or fake success; no live service.
//! HANDOFF: docs/blackchpok_handoff.md

use blackchpok_chain_core::blackchpok_chain_admission::{
    BlackChpokReviewVerifier, BlackChpokVerificationError,
    BLACKCHPOK_ML_DSA_PUBLIC_BYTES, BLACKCHPOK_ML_DSA_SIGNATURE_BYTES,
};
use super::blackchpok_verify_mldsa65;

#[derive(Clone, Copy, Debug, Default)]
pub struct BlackChpokMldsa65Verifier;

impl BlackChpokReviewVerifier for BlackChpokMldsa65Verifier {
    fn blackchpok_verify(
        &self, public: &[u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
        message: &[u8], signature: &[u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],
    ) -> Result<(), BlackChpokVerificationError> {
        blackchpok_verify_mldsa65(public, message, signature)
            .map_err(|_| BlackChpokVerificationError::RejectedOrUnavailable)
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use crate::blackchpok_tests::{blackchpok_key, blackchpok_public, blackchpok_sign};
    use blackchpok_chain_core::{
        BlackChpokAssetId, BlackChpokExecutionRequest, BlackChpokLedgerError,
        BlackChpokLedgerLimits, BlackChpokOperation, BlackChpokSupplyPolicy,
        blackchpok_chain_admission::{blackchpok_review_envelope, blackchpok_review_message,
            BlackChpokAdmissionError, BlackChpokReviewAdmission},
    };

    const BLACKCHPOK_NET: [u8; 32] = [9;32];
    const BLACKCHPOK_ACTOR: [u8; 32] = [1;32];

    fn blackchpok_limits() -> BlackChpokLedgerLimits {
        BlackChpokLedgerLimits { assets: 4, balances: 8, actors: 2 }
    }
    fn blackchpok_request() -> BlackChpokExecutionRequest {
        BlackChpokExecutionRequest {
            network: BLACKCHPOK_NET, actor: BLACKCHPOK_ACTOR, nonce: 0,
            operation: BlackChpokOperation::CreateAsset {
                symbol: "TEST".into(), decimals: 2, initial: 100,
                policy: BlackChpokSupplyPolicy::Fixed,
            },
        }
    }

    #[test]
    fn blackchpok_real_signed_admission_and_atomic_rejection() {
        let key = blackchpok_key();
        let request = blackchpok_request();
        let message = blackchpok_review_message(&request).unwrap();
        let signature = blackchpok_sign(&key, &message);
        let envelope = blackchpok_review_envelope(&request, &signature).unwrap();
        let mut admission = BlackChpokReviewAdmission::blackchpok_new(
            BLACKCHPOK_NET, 8, blackchpok_limits(),
            &[(BLACKCHPOK_ACTOR, blackchpok_public(&key))], BlackChpokMldsa65Verifier,
        ).unwrap();
        let mut changed = request.clone();
        if let BlackChpokOperation::CreateAsset { initial, .. } = &mut changed.operation { *initial = 101; }
        let bad = blackchpok_review_envelope(&changed, &signature).unwrap();
        assert_eq!(admission.blackchpok_submit(&bad),
            Err(BlackChpokAdmissionError::Verification(BlackChpokVerificationError::RejectedOrUnavailable)));
        assert_eq!(admission.blackchpok_ledger().blackchpok_next_nonce(BLACKCHPOK_ACTOR), 0);
        assert!(admission.blackchpok_ledger().blackchpok_asset(
            BlackChpokAssetId::Issued { creator: BLACKCHPOK_ACTOR, nonce: 0 }).is_none());
        admission.blackchpok_ledger().blackchpok_audit().unwrap();

        let receipt = admission.blackchpok_submit(&envelope).unwrap();
        assert_eq!(admission.blackchpok_ledger().blackchpok_balance(receipt.asset, BLACKCHPOK_ACTOR), 100);
        assert_eq!(admission.blackchpok_submit(&envelope), Err(BlackChpokAdmissionError::Ledger(BlackChpokLedgerError::InvalidNonce)));
        admission.blackchpok_ledger().blackchpok_audit().unwrap();
    }

    #[test]
    fn blackchpok_real_wrong_key_and_native_supply_lock() {
        let key = blackchpok_key();
        let wrong = blackchpok_key();
        let mut admission = BlackChpokReviewAdmission::blackchpok_new(
            BLACKCHPOK_NET, 8, blackchpok_limits(),
            &[(BLACKCHPOK_ACTOR, blackchpok_public(&key))], BlackChpokMldsa65Verifier,
        ).unwrap();
        let request = blackchpok_request();
        let invalid = blackchpok_sign(&wrong, &blackchpok_review_message(&request).unwrap());
        assert_eq!(admission.blackchpok_submit(&blackchpok_review_envelope(&request, &invalid).unwrap()),
            Err(BlackChpokAdmissionError::Verification(BlackChpokVerificationError::RejectedOrUnavailable)));
        let mut mint = request;
        mint.operation = BlackChpokOperation::Mint { asset: BlackChpokAssetId::Native, recipient: BLACKCHPOK_ACTOR, amount: 1 };
        let signature = blackchpok_sign(&key, &blackchpok_review_message(&mint).unwrap());
        assert_eq!(admission.blackchpok_submit(&blackchpok_review_envelope(&mint, &signature).unwrap()),
            Err(BlackChpokAdmissionError::Ledger(BlackChpokLedgerError::NativeSupplyLocked)));
        assert_eq!(admission.blackchpok_ledger().blackchpok_next_nonce(BLACKCHPOK_ACTOR), 0);
        admission.blackchpok_ledger().blackchpok_audit().unwrap();
    }
}
