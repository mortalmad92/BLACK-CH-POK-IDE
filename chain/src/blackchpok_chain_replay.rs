//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-CHAIN-REPLAY; STATE=TESTED
//! PURPOSE: bounded canonical review-history framing and isolated full replay.
//! INVARIANT: no partially recovered ledger is returned on any error.
//! BOUNDARY: caller must authenticate the entire ordered history and configuration;
//! individual signatures alone do not prove completeness, order or finality.
//! HANDOFF: docs/blackchpok_handoff.md

use super::{
    BlackChpokAccountId, BlackChpokLedgerError, BlackChpokLedgerLimits,
    BlackChpokNetworkId,
    blackchpok_chain_admission::{BlackChpokAdmissionError, BlackChpokReviewAdmission,
        BlackChpokReviewVerifier, BLACKCHPOK_ML_DSA_PUBLIC_BYTES,
        BLACKCHPOK_SIGNED_REVIEW_MAX_BYTES, BLACKCHPOK_PROTECTED_REVIEW_MAX_BYTES,
        BlackChpokApprovalPin},
};

pub const BLACKCHPOK_REPLAY_DOMAIN: &[u8] = b"BLACKCHPOK:CHAIN:REVIEW-REPLAY:v1\0";
pub const BLACKCHPOK_PROTECTED_REPLAY_DOMAIN: &[u8] = b"BLACKCHPOK:CHAIN:PROTECTED-REPLAY:v1\0";
pub const BLACKCHPOK_REPLAY_MAX_RECORDS: usize = 4096;
pub const BLACKCHPOK_REPLAY_MAX_BYTES: usize =
    BLACKCHPOK_REPLAY_DOMAIN.len() + 32 + 1 + 4
    + BLACKCHPOK_REPLAY_MAX_RECORDS * (2 + BLACKCHPOK_SIGNED_REVIEW_MAX_BYTES);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokReplayError {
    Scope,
    Capacity,
    Allocation,
    Framing,
    Admission(BlackChpokAdmissionError),
    Record { index: u32, error: BlackChpokAdmissionError },
    Audit(BlackChpokLedgerError),
}

/// Frame exact signed review envelopes in caller-supplied order.
/// This is encoding only, not authorization, a durable receipt or a
/// production checkpoint. Zero records represent empty review history.
pub fn blackchpok_encode_replay(
    network: BlackChpokNetworkId,
    decimals: u8,
    frames: &[&[u8]],
) -> Result<Vec<u8>, BlackChpokReplayError> {
    use BlackChpokReplayError as E;
    if network == [0;32] || super::blackchpok_native_cap(decimals).is_err() {
        return Err(E::Scope);
    }
    if frames.len() > BLACKCHPOK_REPLAY_MAX_RECORDS { return Err(E::Capacity); }
    let mut size = BLACKCHPOK_REPLAY_DOMAIN.len() + 32 + 1 + 4;
    for frame in frames {
        if frame.is_empty() || frame.len() > BLACKCHPOK_SIGNED_REVIEW_MAX_BYTES {
            return Err(E::Framing);
        }
        size = size.checked_add(2 + frame.len()).ok_or(E::Capacity)?;
    }
    if size > BLACKCHPOK_REPLAY_MAX_BYTES { return Err(E::Capacity); }
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(size).map_err(|_| E::Allocation)?;
    bytes.extend_from_slice(BLACKCHPOK_REPLAY_DOMAIN);
    bytes.extend_from_slice(&network);
    bytes.push(decimals);
    bytes.extend_from_slice(&(frames.len() as u32).to_be_bytes());
    for frame in frames {
        bytes.extend_from_slice(&(frame.len() as u16).to_be_bytes());
        bytes.extend_from_slice(frame);
    }
    Ok(bytes)
}

fn blackchpok_take<'a>(rest: &mut &'a [u8], n: usize) -> Result<&'a [u8], BlackChpokReplayError> {
    if n > rest.len() { return Err(BlackChpokReplayError::Framing); }
    let (part, tail) = rest.split_at(n);
    *rest = tail;
    Ok(part)
}

fn blackchpok_frame<'a>(rest: &mut &'a [u8], maximum: usize) -> Result<&'a [u8], BlackChpokReplayError> {
    use BlackChpokReplayError as E;
    let n = u16::from_be_bytes(blackchpok_take(rest, 2)?.try_into().map_err(|_| E::Framing)?) as usize;
    if n == 0 || n > maximum { return Err(E::Framing); }
    blackchpok_take(rest, n)
}

/// Reconstruct an entirely fresh isolated review admission. The trusted
/// caller must independently authenticate the exact ordered byte stream,
/// its expected revision, network, precision and pins before treating it
/// as a candidate checkpoint. Use the approved crypto adapter for digest
/// comparison. This function performs no file I/O, rollback selection,
/// live-state replacement, or consensus authorization.
pub fn blackchpok_replay_review<V: BlackChpokReviewVerifier>(
    network: BlackChpokNetworkId,
    decimals: u8,
    limits: BlackChpokLedgerLimits,
    pins: &[(BlackChpokAccountId, [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES])],
    verifier: V,
    bytes: &[u8],
) -> Result<BlackChpokReviewAdmission<V>, BlackChpokReplayError> {
    use BlackChpokReplayError as E;
    if bytes.len() > BLACKCHPOK_REPLAY_MAX_BYTES { return Err(E::Capacity); }
    let mut rest = bytes.strip_prefix(BLACKCHPOK_REPLAY_DOMAIN).ok_or(E::Framing)?;
    if blackchpok_take(&mut rest, 32)? != network.as_slice()
        || blackchpok_take(&mut rest, 1)? != [decimals].as_slice() {
        return Err(E::Scope);
    }
    let count = u32::from_be_bytes(blackchpok_take(&mut rest, 4)?.try_into().map_err(|_| E::Framing)?);
    if count > BLACKCHPOK_REPLAY_MAX_RECORDS as u32 { return Err(E::Capacity); }
    // Preflight all framing before any signature verification or ledger allocation.
    let mut probe = rest;
    for _ in 0..count { blackchpok_frame(&mut probe, BLACKCHPOK_SIGNED_REVIEW_MAX_BYTES)?; }
    if !probe.is_empty() { return Err(E::Framing); }
    let mut admission = BlackChpokReviewAdmission::blackchpok_new(
        network, decimals, limits, pins, verifier).map_err(E::Admission)?;
    for index in 0..count {
        admission.blackchpok_submit(blackchpok_frame(&mut rest, BLACKCHPOK_SIGNED_REVIEW_MAX_BYTES)?)
            .map_err(|error| E::Record { index, error })?;
    }
    admission.blackchpok_ledger().blackchpok_audit().map_err(E::Audit)?;
    Ok(admission)
}

/// BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-PROTECTED-REPLAY; STATE=IMPLEMENTED_UNVERIFIED
/// Canonical protected history framing. Retain the existing aggregate
/// checkpoint byte limit; larger dual-signature frames reduce the number
/// of records that fit. Encoding is not signature or finality validation.
pub fn blackchpok_encode_protected_replay(
    network: BlackChpokNetworkId, decimals: u8, scope: [u8;48], frames: &[&[u8]],
) -> Result<Vec<u8>, BlackChpokReplayError> {
    use BlackChpokReplayError as E;
    if network == [0;32] || scope == [0;48] || super::blackchpok_native_cap(decimals).is_err() {
        return Err(E::Scope);
    }
    if frames.len() > BLACKCHPOK_REPLAY_MAX_RECORDS { return Err(E::Capacity); }
    let mut size = BLACKCHPOK_PROTECTED_REPLAY_DOMAIN.len() + 32 + 1 + 48 + 4;
    for frame in frames {
        if frame.is_empty() || frame.len() > BLACKCHPOK_PROTECTED_REVIEW_MAX_BYTES {
            return Err(E::Framing);
        }
        size = size.checked_add(2 + frame.len()).ok_or(E::Capacity)?;
        if size > BLACKCHPOK_REPLAY_MAX_BYTES { return Err(E::Capacity); }
    }
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(size).map_err(|_| E::Allocation)?;
    bytes.extend_from_slice(BLACKCHPOK_PROTECTED_REPLAY_DOMAIN);
    bytes.extend_from_slice(&network);
    bytes.push(decimals);
    bytes.extend_from_slice(&scope);
    bytes.extend_from_slice(&(frames.len() as u32).to_be_bytes());
    for frame in frames {
        let length = u16::try_from(frame.len()).map_err(|_| E::Capacity)?;
        bytes.extend_from_slice(&length.to_be_bytes());
        bytes.extend_from_slice(frame);
    }
    Ok(bytes)
}

/// Fresh isolated protected replay. Never fall back to single-signature
/// admission. The trusted caller must retain the exact genesis configuration,
/// history digest and resulting state independently; use the crypto adapter
/// to verify the latter two. No file selection, finality or live mutation.
pub fn blackchpok_replay_protected<V: BlackChpokReviewVerifier>(
    network: BlackChpokNetworkId, decimals: u8, limits: BlackChpokLedgerLimits,
    scope: [u8;48], policies: &[BlackChpokApprovalPin], verifier: V, bytes: &[u8],
) -> Result<BlackChpokReviewAdmission<V>, BlackChpokReplayError> {
    use BlackChpokReplayError as E;
    if bytes.len() > BLACKCHPOK_REPLAY_MAX_BYTES { return Err(E::Capacity); }
    if network == [0;32] || scope == [0;48] || super::blackchpok_native_cap(decimals).is_err() {
        return Err(E::Scope);
    }
    let mut rest = bytes.strip_prefix(BLACKCHPOK_PROTECTED_REPLAY_DOMAIN).ok_or(E::Framing)?;
    if blackchpok_take(&mut rest, 32)? != network.as_slice()
        || blackchpok_take(&mut rest, 1)? != [decimals].as_slice()
        || blackchpok_take(&mut rest, 48)? != scope.as_slice() {
        return Err(E::Scope);
    }
    let count = u32::from_be_bytes(blackchpok_take(&mut rest, 4)?.try_into().map_err(|_| E::Framing)?);
    if count > BLACKCHPOK_REPLAY_MAX_RECORDS as u32 { return Err(E::Capacity); }
    let mut probe = rest;
    for _ in 0..count { blackchpok_frame(&mut probe, BLACKCHPOK_PROTECTED_REVIEW_MAX_BYTES)?; }
    if !probe.is_empty() { return Err(E::Framing); }
    let mut admission = BlackChpokReviewAdmission::blackchpok_new_protected(
        network, decimals, limits, scope, policies, verifier).map_err(E::Admission)?;
    for index in 0..count {
        admission.blackchpok_submit(blackchpok_frame(&mut rest, BLACKCHPOK_PROTECTED_REVIEW_MAX_BYTES)?)
            .map_err(|error| E::Record { index, error })?;
    }
    admission.blackchpok_ledger().blackchpok_audit().map_err(E::Audit)?;
    Ok(admission)
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use super::super::{BlackChpokAssetId, BlackChpokExecutionRequest, BlackChpokOperation,
        BlackChpokSupplyPolicy, blackchpok_chain_admission::{
        blackchpok_review_message, blackchpok_review_envelope, BlackChpokVerificationError,
        BLACKCHPOK_ML_DSA_SIGNATURE_BYTES}};
    const BLACKCHPOK_NET: BlackChpokNetworkId = [9;32];
    const BLACKCHPOK_ACTOR: BlackChpokAccountId = [1;32];
    const BLACKCHPOK_RECIPIENT: BlackChpokAccountId = [2;32];
    const BLACKCHPOK_KEY: [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES] = [3;BLACKCHPOK_ML_DSA_PUBLIC_BYTES];
    const BLACKCHPOK_SIG: [u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES] = [4;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES];
    const BLACKCHPOK_LIMITS: BlackChpokLedgerLimits = BlackChpokLedgerLimits { assets: 4, balances: 4, actors: 2 };

    // Test fixture oracle only. No real cryptographic claims.
    struct BlackChpokFixture(Vec<Vec<u8>>);
    impl BlackChpokReviewVerifier for BlackChpokFixture {
        fn blackchpok_verify(&self, key: &[u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES], message: &[u8],
            signature: &[u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES]) -> Result<(), BlackChpokVerificationError> {
            if key == &BLACKCHPOK_KEY && signature == &BLACKCHPOK_SIG
                && self.0.iter().any(|allowed| allowed.as_slice() == message) { Ok(()) }
            else { Err(BlackChpokVerificationError::InvalidSignature) }
        }
    }
    fn blackchpok_requests() -> [BlackChpokExecutionRequest;2] {
        [
            BlackChpokExecutionRequest { network: BLACKCHPOK_NET, actor: BLACKCHPOK_ACTOR, nonce: 0,
                operation: BlackChpokOperation::CreateAsset { symbol: "TEST".into(), decimals: 2,
                    initial: 100, policy: BlackChpokSupplyPolicy::Fixed }},
            BlackChpokExecutionRequest { network: BLACKCHPOK_NET, actor: BLACKCHPOK_ACTOR, nonce: 1,
                operation: BlackChpokOperation::Transfer {
                    asset: BlackChpokAssetId::Issued { creator: BLACKCHPOK_ACTOR, nonce: 0 },
                    recipient: BLACKCHPOK_RECIPIENT, amount: 30 }},
        ]
    }
    fn blackchpok_fixture() -> ([Vec<u8>;2], BlackChpokFixture) {
        let requests = blackchpok_requests();
        let frames = requests.each_ref().map(|r| blackchpok_review_envelope(r, &BLACKCHPOK_SIG).unwrap());
        let verifier = BlackChpokFixture(requests.iter().map(|r| blackchpok_review_message(r).unwrap()).collect());
        (frames, verifier)
    }
    fn blackchpok_recover(bytes: &[u8], verifier: BlackChpokFixture)
        -> Result<BlackChpokReviewAdmission<BlackChpokFixture>, BlackChpokReplayError> {
        blackchpok_replay_review(BLACKCHPOK_NET, 8, BLACKCHPOK_LIMITS,
            &[(BLACKCHPOK_ACTOR, BLACKCHPOK_KEY)], verifier, bytes)
    }

    #[test]
    fn blackchpok_protected_replay_rejects_noncanonical_history_and_downgrade() {
        use super::super::blackchpok_chain_admission::blackchpok_protected_envelope;
        use BlackChpokReplayError as E;
        let scope = [8;48];
        let policies = [BlackChpokApprovalPin { actor: BLACKCHPOK_ACTOR, epoch: 1,
            primary: BLACKCHPOK_KEY, approval: [7; BLACKCHPOK_ML_DSA_PUBLIC_BYTES] }];
        let recover = |bytes: &[u8]| blackchpok_replay_protected(BLACKCHPOK_NET, 8,
            BLACKCHPOK_LIMITS, scope, &policies, BlackChpokFixture(Vec::new()), bytes);
        let empty = blackchpok_encode_protected_replay(BLACKCHPOK_NET, 8, scope, &[]).unwrap();
        recover(&empty).unwrap();
        for cut in 0..empty.len() { assert!(recover(&empty[..cut]).is_err()); }
        let mut trailing = empty.clone();
        trailing.push(0);
        assert!(matches!(recover(&trailing), Err(E::Framing)));
        let other = blackchpok_encode_protected_replay(BLACKCHPOK_NET, 8, [9;48], &[]).unwrap();
        assert!(matches!(recover(&other), Err(E::Scope)));
        let legacy = blackchpok_encode_replay(BLACKCHPOK_NET, 8, &[]).unwrap();
        assert!(matches!(recover(&legacy), Err(E::Framing)));
        let (legacy_frames, _) = blackchpok_fixture();
        let mixed = blackchpok_encode_protected_replay(BLACKCHPOK_NET, 8, scope, &[&legacy_frames[0]]).unwrap();
        assert!(matches!(recover(&mixed), Err(E::Record { index: 0, error: BlackChpokAdmissionError::InvalidEnvelope })));
        let protected = blackchpok_protected_envelope(scope, &blackchpok_requests()[0], 1,
            &BLACKCHPOK_SIG, &BLACKCHPOK_SIG).unwrap();
        let stream = blackchpok_encode_protected_replay(BLACKCHPOK_NET, 8, scope, &[&protected]).unwrap();
        assert!(matches!(blackchpok_recover(&stream, BlackChpokFixture(Vec::new())), Err(E::Framing)));
        for cut in 0..stream.len() { assert!(recover(&stream[..cut]).is_err()); }
        let largest = vec![0u8; BLACKCHPOK_PROTECTED_REVIEW_MAX_BYTES];
        let too_large = vec![largest.as_slice(); BLACKCHPOK_REPLAY_MAX_RECORDS];
        assert_eq!(blackchpok_encode_protected_replay(BLACKCHPOK_NET, 8, scope, &too_large), Err(E::Capacity));
    }

    #[test]
    fn blackchpok_replay_matches_live_review_execution() {
        let (frames, verifier) = blackchpok_fixture();
        let bytes = blackchpok_encode_replay(BLACKCHPOK_NET, 8, &[&frames[0], &frames[1]]).unwrap();
        let recovered = blackchpok_recover(&bytes, verifier).unwrap();
        let (_, live_verifier) = blackchpok_fixture();
        let mut live = BlackChpokReviewAdmission::blackchpok_new(BLACKCHPOK_NET, 8, BLACKCHPOK_LIMITS,
            &[(BLACKCHPOK_ACTOR, BLACKCHPOK_KEY)], live_verifier).unwrap();
        for frame in &frames { live.blackchpok_submit(frame).unwrap(); }
        assert_eq!(recovered.blackchpok_ledger(), live.blackchpok_ledger());
        assert_eq!(recovered.blackchpok_ledger().blackchpok_next_nonce(BLACKCHPOK_ACTOR), 2);
    }

    #[test]
    fn blackchpok_empty_review_recovery() {
        let bytes = blackchpok_encode_replay(BLACKCHPOK_NET, 8, &[]).unwrap();
        let recovered = blackchpok_recover(&bytes, BlackChpokFixture(Vec::new())).unwrap();
        assert_eq!(recovered.blackchpok_ledger().blackchpok_next_nonce(BLACKCHPOK_ACTOR), 0);
        recovered.blackchpok_ledger().blackchpok_audit().unwrap();
    }

    #[test]
    fn blackchpok_all_truncated_frames_and_trailing_bytes_rejected() {
        let (frames, _) = blackchpok_fixture();
        let mut bytes = blackchpok_encode_replay(BLACKCHPOK_NET, 8, &[&frames[0], &frames[1]]).unwrap();
        // An empty verifier proves the structural preflight rejects every prefix
        // before any record can reach signature verification.
        for cut in 0..bytes.len() {
            assert!(matches!(blackchpok_recover(&bytes[..cut], BlackChpokFixture(Vec::new())),
                Err(BlackChpokReplayError::Framing)));
        }
        bytes.push(0);
        assert!(matches!(blackchpok_recover(&bytes, BlackChpokFixture(Vec::new())),
            Err(BlackChpokReplayError::Framing)));
    }

    #[test]
    fn blackchpok_replay_rejects_scope_capacity_and_invalid_lengths() {
        use BlackChpokReplayError as E;
        let (frames, _) = blackchpok_fixture();
        let bytes = blackchpok_encode_replay(BLACKCHPOK_NET, 8, &[&frames[0]]).unwrap();
        let mut wrong = bytes.clone();
        wrong[BLACKCHPOK_REPLAY_DOMAIN.len()] ^= 1;
        assert!(matches!(blackchpok_recover(&wrong, BlackChpokFixture(Vec::new())), Err(E::Scope)));
        let mut excessive = bytes.clone();
        let offset = BLACKCHPOK_REPLAY_DOMAIN.len() + 33;
        excessive[offset..offset+4].copy_from_slice(&4097u32.to_be_bytes());
        assert!(matches!(blackchpok_recover(&excessive, BlackChpokFixture(Vec::new())), Err(E::Capacity)));
        let mut bad_length = bytes;
        bad_length[offset+4..offset+6].copy_from_slice(&0u16.to_be_bytes());
        assert!(matches!(blackchpok_recover(&bad_length, BlackChpokFixture(Vec::new())), Err(E::Framing)));
        assert_eq!(blackchpok_encode_replay(BLACKCHPOK_NET, 8, &[&[]]), Err(E::Framing));
        assert_eq!(blackchpok_encode_replay(BLACKCHPOK_NET, 8, &vec![&frames[0][..];4097]), Err(E::Capacity));
    }

    #[test]
    fn blackchpok_reordered_duplicate_and_tampered_records_fail() {
        use BlackChpokReplayError as E;
        let (frames, verifier) = blackchpok_fixture();
        let reordered = blackchpok_encode_replay(BLACKCHPOK_NET, 8, &[&frames[1], &frames[0]]).unwrap();
        assert!(matches!(blackchpok_recover(&reordered, verifier),
            Err(E::Record { index: 0, error: BlackChpokAdmissionError::Ledger(BlackChpokLedgerError::InvalidNonce) })));
        let (_, verifier) = blackchpok_fixture();
        let duplicate = blackchpok_encode_replay(BLACKCHPOK_NET, 8, &[&frames[0], &frames[0]]).unwrap();
        assert!(matches!(blackchpok_recover(&duplicate, verifier),
            Err(E::Record { index: 1, error: BlackChpokAdmissionError::Ledger(BlackChpokLedgerError::InvalidNonce) })));
        let (_, verifier) = blackchpok_fixture();
        let mut tampered = frames[1].clone();
        *tampered.last_mut().unwrap() ^= 1;
        let stream = blackchpok_encode_replay(BLACKCHPOK_NET, 8, &[&frames[0], &tampered]).unwrap();
        assert!(matches!(blackchpok_recover(&stream, verifier),
            Err(E::Record { index: 1, error: BlackChpokAdmissionError::Verification(BlackChpokVerificationError::InvalidSignature) })));
    }
}
