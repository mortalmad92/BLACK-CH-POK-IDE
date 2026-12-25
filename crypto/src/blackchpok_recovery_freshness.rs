//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-RECOVERY-FRESHNESS; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded one-shot authenticated challenge for a recovery journal head.
//! INVARIANT: fresh random challenge and exact pinned scope, signature and local floor.
//! BOUNDARY: proof of a responding trusted key, not independent authority freshness,
//! archive ancestry, hardware monotonic storage, transaction approval or BFT finality.
//! HANDOFF: docs/blackchpok_handoff.md

use std::time::{Duration, Instant};
use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use crate::{blackchpok_verify_mldsa65, BLACKCHPOK_ML_DSA_PUBLIC_BYTES,
    BLACKCHPOK_ML_DSA_SIGNATURE_BYTES, blackchpok_review_block::BlackChpokReviewBlocks};
use super::{
    blackchpok_consensus_recovery::{BlackChpokRecoveryScope,
        BlackChpokRecoveryCertificateError, blackchpok_recovery_scope},
    blackchpok_recovery_journal::{BlackChpokRecoveryJournal, BlackChpokRecoveryJournalHead,
        BlackChpokRecoveryJournalError, BLACKCHPOK_RECOVERY_JOURNAL_MAX},
};

const BLACKCHPOK_REQUEST_DOMAIN: &[u8] = b"BLACKCHPOK:CONSENSUS:RECOVERY-FRESHNESS-REQUEST:v1\0";
const BLACKCHPOK_RESPONSE_DOMAIN: &[u8] = b"BLACKCHPOK:CONSENSUS:RECOVERY-FRESHNESS-RESPONSE:v1\0";
const BLACKCHPOK_CHALLENGE_BYTES: usize = 32;
const BLACKCHPOK_REQUEST_BYTES: usize = BLACKCHPOK_REQUEST_DOMAIN.len() + 48 + BLACKCHPOK_CHALLENGE_BYTES;
const BLACKCHPOK_RESPONSE_MESSAGE_BYTES: usize = BLACKCHPOK_RESPONSE_DOMAIN.len() + 48 + BLACKCHPOK_CHALLENGE_BYTES + 8 + 48;
pub const BLACKCHPOK_FRESHNESS_RESPONSE_BYTES: usize = BLACKCHPOK_RESPONSE_MESSAGE_BYTES + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;
const BLACKCHPOK_CHALLENGE_TTL: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokFreshnessError {
    Certificate(BlackChpokRecoveryCertificateError),
    Journal(BlackChpokRecoveryJournalError),
    RandomUnavailable,
    InvalidHead,
    Framing,
    ScopeMismatch,
    ChallengeMismatch,
    Expired,
    SignatureRejected,
    AnchorMismatch,
    Rollback,
    Conflict,
}

/// This is an observation, never a new recovery anchor or permission to sign.
/// Ahead means only that the trusted responder reports a higher revision;
/// the extension must still be fully verified against independent evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokFreshnessObservation {
    Matches(BlackChpokRecoveryJournalHead),
    Ahead(BlackChpokRecoveryJournalHead),
}

/// A single in-memory challenge. No Clone, Copy, deserialization, external
/// nonce constructor or reusable verify method. Each attempt consumes it,
/// even on error; a new attempt obtains new provider randomness.
pub struct BlackChpokFreshnessChallenge {
    scope: [u8;48],
    authority: [u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
    nonce: [u8;BLACKCHPOK_CHALLENGE_BYTES],
    floor: BlackChpokRecoveryJournalHead,
    initial: BlackChpokRecoveryJournalHead,
    issued: Instant,
}

fn blackchpok_valid_head(head: BlackChpokRecoveryJournalHead, initial: BlackChpokRecoveryJournalHead) -> bool {
    head.revision <= BLACKCHPOK_RECOVERY_JOURNAL_MAX
        && head.digest != [0;48]
        && (head.revision != 0 || head == initial)
}

/// Shared response framing. Called only by the pinned journal adapter.
/// A requester supplies a nonce, never the head to be attested.
pub(super) fn blackchpok_response_message(scope: [u8;48], head: BlackChpokRecoveryJournalHead,
    request: &[u8]) -> Result<Vec<u8>, BlackChpokFreshnessError> {
    use BlackChpokFreshnessError as E;
    if request.len() != BLACKCHPOK_REQUEST_BYTES || !request.starts_with(BLACKCHPOK_REQUEST_DOMAIN) {
        return Err(E::Framing);
    }
    let offset = BLACKCHPOK_REQUEST_DOMAIN.len();
    if request[offset..offset+48] != scope { return Err(E::ScopeMismatch); }
    let nonce = &request[offset+48..];
    if nonce.iter().all(|&byte| byte == 0) { return Err(E::ChallengeMismatch); }
    let mut message = Vec::with_capacity(BLACKCHPOK_RESPONSE_MESSAGE_BYTES);
    message.extend_from_slice(BLACKCHPOK_RESPONSE_DOMAIN);
    message.extend_from_slice(&scope);
    message.extend_from_slice(nonce);
    message.extend_from_slice(&head.revision.to_be_bytes());
    message.extend_from_slice(&head.digest);
    Ok(message)
}

impl BlackChpokFreshnessChallenge {
    /// Independently provision the exact trusted local floor and pinned
    /// scope. Use the existing provider's RNG; no timestamp-derived nonce.
    /// The local deadline is a resource/interaction limit, not signed time.
    pub fn blackchpok_new(genesis: &BlackChpokReviewBlocks, scope: &BlackChpokRecoveryScope<'_>,
        floor: BlackChpokRecoveryJournalHead) -> Result<Self, BlackChpokFreshnessError> {
        use BlackChpokFreshnessError as E;
        let initial = BlackChpokRecoveryJournal::blackchpok_initial(genesis, scope).map_err(E::Journal)?;
        if !blackchpok_valid_head(floor, initial) { return Err(E::InvalidHead); }
        let scoped = blackchpok_recovery_scope(genesis, scope).map_err(E::Certificate)?;
        let mut nonce = [0;BLACKCHPOK_CHALLENGE_BYTES];
        SystemRandom::new().fill(&mut nonce).map_err(|_| E::RandomUnavailable)?;
        if nonce == [0;BLACKCHPOK_CHALLENGE_BYTES] { return Err(E::RandomUnavailable); }
        Ok(Self { scope: scoped, authority: *scope.authority, nonce, floor, initial, issued: Instant::now() })
    }

    pub fn blackchpok_request(&self) -> Vec<u8> {
        let mut request = Vec::with_capacity(BLACKCHPOK_REQUEST_BYTES);
        request.extend_from_slice(BLACKCHPOK_REQUEST_DOMAIN);
        request.extend_from_slice(&self.scope);
        request.extend_from_slice(&self.nonce);
        request
    }

    /// Consume the challenge for any response attempt. Wire response is the
    /// exact canonical message plus the external ML-DSA-65 signature.
    /// Verify before reporting a stale/conflicting/advanced head.
    /// A live but compromised or rolled-back authority can still lie.
    pub fn blackchpok_verify(self, response: &[u8])
        -> Result<BlackChpokFreshnessObservation, BlackChpokFreshnessError> {
        self.blackchpok_verify_at(response, Instant::now())
    }

    fn blackchpok_verify_at(self, response: &[u8], now: Instant)
        -> Result<BlackChpokFreshnessObservation, BlackChpokFreshnessError> {
        use BlackChpokFreshnessError as E;
        let age = now.checked_duration_since(self.issued).ok_or(E::Expired)?;
        if age >= BLACKCHPOK_CHALLENGE_TTL { return Err(E::Expired); }
        if response.len() != BLACKCHPOK_FRESHNESS_RESPONSE_BYTES
            || !response.starts_with(BLACKCHPOK_RESPONSE_DOMAIN) { return Err(E::Framing); }
        let offset = BLACKCHPOK_RESPONSE_DOMAIN.len();
        if response[offset..offset+48] != self.scope { return Err(E::ScopeMismatch); }
        let offset = offset+48;
        if response[offset..offset+BLACKCHPOK_CHALLENGE_BYTES] != self.nonce {
            return Err(E::ChallengeMismatch);
        }
        let offset = offset+BLACKCHPOK_CHALLENGE_BYTES;
        let head = BlackChpokRecoveryJournalHead {
            revision: u64::from_be_bytes(response[offset..offset+8].try_into().map_err(|_| E::Framing)?),
            digest: response[offset+8..offset+56].try_into().map_err(|_| E::Framing)?,
        };
        if !blackchpok_valid_head(head, self.initial) { return Err(E::InvalidHead); }
        let signature = response[BLACKCHPOK_RESPONSE_MESSAGE_BYTES..].try_into().map_err(|_| E::Framing)?;
        blackchpok_verify_mldsa65(&self.authority, &response[..BLACKCHPOK_RESPONSE_MESSAGE_BYTES], signature)
            .map_err(|_| E::SignatureRejected)?;
        if head.revision < self.floor.revision { return Err(E::Rollback); }
        if head.revision == self.floor.revision {
            if head != self.floor { return Err(E::Conflict); }
            return Ok(BlackChpokFreshnessObservation::Matches(head));
        }
        Ok(BlackChpokFreshnessObservation::Ahead(head))
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use crate::blackchpok_tests::{blackchpok_key, blackchpok_public, blackchpok_sign};
    use BlackChpokFreshnessError as E;

    fn blackchpok_fixture(public: [u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES]) -> BlackChpokFreshnessChallenge {
        let initial = BlackChpokRecoveryJournalHead { revision: 0, digest: [2;48] };
        BlackChpokFreshnessChallenge { scope: [3;48], authority: public, nonce: [4;32],
            floor: initial, initial, issued: Instant::now() }
    }

    #[test]
    fn blackchpok_freshness_expiry_and_exact_framing() {
        let key = blackchpok_key();
        let public = blackchpok_public(&key);
        let challenge = blackchpok_fixture(public);
        let mut response = blackchpok_response_message(challenge.scope, challenge.initial,
            &challenge.blackchpok_request()).unwrap();
        let signature = blackchpok_sign(&key, &response);
        response.extend_from_slice(&signature);
        let expired = challenge.issued + BLACKCHPOK_CHALLENGE_TTL;
        assert_eq!(challenge.blackchpok_verify_at(&response, expired), Err(E::Expired));
        for cut in 0..response.len() {
            assert_eq!(blackchpok_fixture(public).blackchpok_verify(&response[..cut]), Err(E::Framing));
        }
        let challenge = blackchpok_fixture(public);
        let expected = challenge.initial;
        assert_eq!(challenge.blackchpok_verify(&response), Ok(BlackChpokFreshnessObservation::Matches(expected)));
        response.push(0);
        assert_eq!(blackchpok_fixture(public).blackchpok_verify(&response), Err(E::Framing));
    }

    #[test]
    fn blackchpok_freshness_conflicting_and_rolled_back_signed_heads() {
        let key = blackchpok_key();
        let public = blackchpok_public(&key);
        let floor = BlackChpokRecoveryJournalHead { revision: 2, digest: [5;48] };
        for (head, expected) in [
            (BlackChpokRecoveryJournalHead { revision: 1, digest: [6;48] }, Err(E::Rollback)),
            (BlackChpokRecoveryJournalHead { revision: 2, digest: [7;48] }, Err(E::Conflict)),
            (floor, Ok(BlackChpokFreshnessObservation::Matches(floor))),
            (BlackChpokRecoveryJournalHead { revision: 3, digest: [8;48] },
                Ok(BlackChpokFreshnessObservation::Ahead(BlackChpokRecoveryJournalHead { revision: 3, digest: [8;48] }))),
        ] {
            let mut challenge = blackchpok_fixture(public);
            challenge.floor = floor;
            let mut response = blackchpok_response_message(challenge.scope, head, &challenge.blackchpok_request()).unwrap();
            let signature = blackchpok_sign(&key, &response);
            response.extend_from_slice(&signature);
            assert_eq!(challenge.blackchpok_verify(&response), expected);
        }
    }
}
