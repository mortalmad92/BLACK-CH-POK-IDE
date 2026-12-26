//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-REPLAY-CRYPTO; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: exact SHA-384 history binding and real ML-DSA-65 replay.
//! INVARIANT: digest mismatch fails before ledger reconstruction.
//! BOUNDARY: expected digest, revision and pins must come from trusted authority.
//! HANDOFF: docs/blackchpok_handoff.md

use aws_lc_rs::digest::{digest, Context, SHA384};
use blackchpok_chain_core::{
    BlackChpokAccountId, BlackChpokLedgerLimits, BlackChpokNetworkId,
    blackchpok_chain_admission::{BlackChpokReviewAdmission, BLACKCHPOK_ML_DSA_PUBLIC_BYTES, BlackChpokApprovalPin},
    blackchpok_chain_replay::{blackchpok_replay_review, blackchpok_replay_protected,
        BlackChpokReplayError, BLACKCHPOK_REPLAY_MAX_BYTES},
};
use crate::blackchpok_chain_crypto::BlackChpokMldsa65Verifier;

pub const BLACKCHPOK_REPLAY_DIGEST_BYTES: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokRecoveryError {
    Capacity,
    DigestMismatch,
    Replay(BlackChpokReplayError),
}

/// Digest an exact bounded candidate stream. This does not authenticate it.
pub fn blackchpok_replay_digest(bytes: &[u8]) -> Result<[u8; BLACKCHPOK_REPLAY_DIGEST_BYTES], BlackChpokRecoveryError> {
    if bytes.len() > BLACKCHPOK_REPLAY_MAX_BYTES { return Err(BlackChpokRecoveryError::Capacity); }
    digest(&SHA384, bytes).as_ref().try_into().map_err(|_| BlackChpokRecoveryError::DigestMismatch)
}

/// Recover only from the exact externally trusted candidate history.
/// Expected digest is NOT obtained from the candidate file or its untrusted
/// metadata. No finality, latest-revision or durable-storage proof is implied.
pub fn blackchpok_recover_review(
    network: BlackChpokNetworkId,
    decimals: u8,
    limits: BlackChpokLedgerLimits,
    pins: &[(BlackChpokAccountId, [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES])],
    expected: &[u8; BLACKCHPOK_REPLAY_DIGEST_BYTES],
    bytes: &[u8],
) -> Result<BlackChpokReviewAdmission<BlackChpokMldsa65Verifier>, BlackChpokRecoveryError> {
    if &blackchpok_replay_digest(bytes)? != expected { return Err(BlackChpokRecoveryError::DigestMismatch); }
    blackchpok_replay_review(network, decimals, limits, pins, BlackChpokMldsa65Verifier, bytes)
        .map_err(BlackChpokRecoveryError::Replay)
}

/// Hash the canonical full review state, including all authority pins.
/// The digest is not a proof of consensus or an independently retained floor.
pub fn blackchpok_review_state_digest(
    admission: &BlackChpokReviewAdmission<BlackChpokMldsa65Verifier>,
) -> Result<[u8; BLACKCHPOK_REPLAY_DIGEST_BYTES], BlackChpokRecoveryError> {
    let mut context = Context::new(&SHA384);
    admission.blackchpok_visit_review_state(|bytes| context.update(bytes))
        .map_err(|error| BlackChpokRecoveryError::Replay(BlackChpokReplayError::Audit(error)))?;
    context.finish().as_ref().try_into().map_err(|_| BlackChpokRecoveryError::DigestMismatch)
}

/// The history and resulting state digests must both be independently
/// retained. The second comparison also fences wrong keys/limits even for
/// empty history. No partial ledger, local newest selection or legacy fallback.
pub fn blackchpok_recover_protected(
    network: BlackChpokNetworkId, decimals: u8, limits: BlackChpokLedgerLimits,
    scope: [u8;48], policies: &[BlackChpokApprovalPin],
    expected_history: &[u8;48], expected_state: &[u8;48], bytes: &[u8],
) -> Result<BlackChpokReviewAdmission<BlackChpokMldsa65Verifier>, BlackChpokRecoveryError> {
    if &blackchpok_replay_digest(bytes)? != expected_history {
        return Err(BlackChpokRecoveryError::DigestMismatch);
    }
    let admission = blackchpok_replay_protected(network, decimals, limits, scope, policies,
        BlackChpokMldsa65Verifier, bytes).map_err(BlackChpokRecoveryError::Replay)?;
    if &blackchpok_review_state_digest(&admission)? != expected_state {
        return Err(BlackChpokRecoveryError::DigestMismatch);
    }
    Ok(admission)
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use crate::blackchpok_tests::{blackchpok_key, blackchpok_public, blackchpok_sign};
    use blackchpok_chain_core::{BlackChpokAssetId, BlackChpokExecutionRequest, BlackChpokOperation,
        BlackChpokSupplyPolicy, blackchpok_chain_admission::{blackchpok_review_envelope, blackchpok_review_message,
            BlackChpokAdmissionError, BlackChpokVerificationError},
        blackchpok_chain_replay::blackchpok_encode_replay};

    #[test]
    fn blackchpok_protected_recovery_checks_two_signatures_and_independent_state() {
        use blackchpok_chain_core::{
            blackchpok_chain_admission::{blackchpok_protected_message, blackchpok_protected_envelope},
            blackchpok_chain_replay::blackchpok_encode_protected_replay,
        };
        let network = [9;32];
        let scope = [8;48];
        let actor = [1;32];
        let recipient = [2;32];
        let limits = BlackChpokLedgerLimits { assets: 4, balances: 4, actors: 2 };
        let primary = blackchpok_key();
        let approval = blackchpok_key();
        let policy = BlackChpokApprovalPin { actor, epoch: 1, primary: blackchpok_public(&primary),
            approval: blackchpok_public(&approval) };
        let asset = BlackChpokAssetId::Issued { creator: actor, nonce: 0 };
        let requests = [
            BlackChpokExecutionRequest { network, actor, nonce: 0,
                operation: BlackChpokOperation::CreateAsset { symbol: "TEST".into(), decimals: 2,
                    initial: 100, policy: BlackChpokSupplyPolicy::Fixed }},
            BlackChpokExecutionRequest { network, actor, nonce: 1,
                operation: BlackChpokOperation::Transfer { asset, recipient, amount: 30 }},
        ];
        let frames = requests.each_ref().map(|r| {
            let message = blackchpok_protected_message(scope, r, 1).unwrap();
            blackchpok_protected_envelope(scope, r, 1, &blackchpok_sign(&primary, &message),
                &blackchpok_sign(&approval, &message)).unwrap()
        });
        let mut live = BlackChpokReviewAdmission::blackchpok_new_protected(
            network, 8, limits, scope, &[policy], BlackChpokMldsa65Verifier).unwrap();
        let empty_state = blackchpok_review_state_digest(&live).unwrap();
        let empty = blackchpok_encode_protected_replay(network, 8, scope, &[]).unwrap();
        let empty_hash = blackchpok_replay_digest(&empty).unwrap();
        let wrong_policy = BlackChpokApprovalPin { approval: blackchpok_public(&blackchpok_key()), ..policy };
        assert!(matches!(blackchpok_recover_protected(network, 8, limits, scope, &[wrong_policy],
            &empty_hash, &empty_state, &empty), Err(BlackChpokRecoveryError::DigestMismatch)));
        assert!(matches!(blackchpok_recover_protected(network, 8,
            BlackChpokLedgerLimits { balances: 5, ..limits }, scope, &[policy], &empty_hash,
            &empty_state, &empty), Err(BlackChpokRecoveryError::DigestMismatch)));
        for frame in &frames { live.blackchpok_submit(frame).unwrap(); }
        let expected_state = blackchpok_review_state_digest(&live).unwrap();
        let bytes = blackchpok_encode_protected_replay(network, 8, scope, &[&frames[0], &frames[1]]).unwrap();
        let expected = blackchpok_replay_digest(&bytes).unwrap();
        let recovered = blackchpok_recover_protected(network, 8, limits, scope, &[policy],
            &expected, &expected_state, &bytes).unwrap();
        assert_eq!(recovered.blackchpok_ledger(), live.blackchpok_ledger());
        assert_eq!(recovered.blackchpok_ledger().blackchpok_balance(asset, actor), 70);
        assert_eq!(recovered.blackchpok_ledger().blackchpok_balance(asset, recipient), 30);
        assert_eq!(recovered.blackchpok_ledger().blackchpok_next_nonce(actor), 2);
        assert!(matches!(blackchpok_recover_protected(network, 8, limits, scope, &[policy],
            &expected, &empty_state, &bytes), Err(BlackChpokRecoveryError::DigestMismatch)));
        assert!(matches!(blackchpok_recover_protected(network, 8, limits, scope, &[policy],
            &expected, &expected_state, &empty), Err(BlackChpokRecoveryError::DigestMismatch)));
        let mut bad = frames[1].clone();
        *bad.last_mut().unwrap() ^= 1;
        let forged = blackchpok_encode_protected_replay(network, 8, scope, &[&frames[0], &bad]).unwrap();
        let forged_hash = blackchpok_replay_digest(&forged).unwrap();
        assert!(matches!(blackchpok_recover_protected(network, 8, limits, scope, &[policy],
            &forged_hash, &expected_state, &forged),
            Err(BlackChpokRecoveryError::Replay(BlackChpokReplayError::Record {
                index: 1, error: BlackChpokAdmissionError::Verification(BlackChpokVerificationError::RejectedOrUnavailable)
            }))));
        let duplicate = blackchpok_encode_protected_replay(network, 8, scope, &[&frames[0], &frames[0]]).unwrap();
        let duplicate_hash = blackchpok_replay_digest(&duplicate).unwrap();
        assert!(matches!(blackchpok_recover_protected(network, 8, limits, scope, &[policy],
            &duplicate_hash, &expected_state, &duplicate),
            Err(BlackChpokRecoveryError::Replay(BlackChpokReplayError::Record { index: 1, .. }))));
    }

    #[test]
    fn blackchpok_sha384_known_answer() {
        let actual = blackchpok_replay_digest(b"abc").unwrap();
        let hex = actual.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(hex, "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7");
    }

    #[test]
    fn blackchpok_real_signed_recovery_and_digest_binding() {
        let network = [9;32];
        let actor = [1;32];
        let recipient = [2;32];
        let limits = BlackChpokLedgerLimits { assets: 4, balances: 4, actors: 2 };
        let key = blackchpok_key();
        let pins = [(actor, blackchpok_public(&key))];
        let asset = BlackChpokAssetId::Issued { creator: actor, nonce: 0 };
        let requests = [
            BlackChpokExecutionRequest { network, actor, nonce: 0,
                operation: BlackChpokOperation::CreateAsset { symbol: "TEST".into(), decimals: 2,
                    initial: 100, policy: BlackChpokSupplyPolicy::Fixed }},
            BlackChpokExecutionRequest { network, actor, nonce: 1,
                operation: BlackChpokOperation::Transfer { asset, recipient, amount: 30 }},
        ];
        let frames = requests.each_ref().map(|r| {
            let sig = blackchpok_sign(&key, &blackchpok_review_message(r).unwrap());
            blackchpok_review_envelope(r, &sig).unwrap()
        });
        let bytes = blackchpok_encode_replay(network, 8, &[&frames[0], &frames[1]]).unwrap();
        let expected = blackchpok_replay_digest(&bytes).unwrap();
        let restored = blackchpok_recover_review(network, 8, limits, &pins, &expected, &bytes).unwrap();
        assert_eq!(restored.blackchpok_ledger().blackchpok_balance(asset, actor), 70);
        assert_eq!(restored.blackchpok_ledger().blackchpok_balance(asset, recipient), 30);
        assert_eq!(restored.blackchpok_ledger().blackchpok_next_nonce(actor), 2);
        let shorter = blackchpok_encode_replay(network, 8, &[&frames[0]]).unwrap();
        assert!(matches!(blackchpok_recover_review(network, 8, limits, &pins, &expected, &shorter),
            Err(BlackChpokRecoveryError::DigestMismatch)));
        let mut bad_frame = frames[1].clone();
        *bad_frame.last_mut().unwrap() ^= 1;
        let tampered = blackchpok_encode_replay(network, 8, &[&frames[0], &bad_frame]).unwrap();
        assert!(matches!(blackchpok_recover_review(network, 8, limits, &pins, &expected, &tampered),
            Err(BlackChpokRecoveryError::DigestMismatch)));
        // Even a matching digest is insufficient if a signed record is invalid.
        let bad_digest = blackchpok_replay_digest(&tampered).unwrap();
        assert!(matches!(blackchpok_recover_review(network, 8, limits, &pins, &bad_digest, &tampered),
            Err(BlackChpokRecoveryError::Replay(BlackChpokReplayError::Record {
                index: 1, error: BlackChpokAdmissionError::Verification(BlackChpokVerificationError::RejectedOrUnavailable)
            }))));
    }
}
