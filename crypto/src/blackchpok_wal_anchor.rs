//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-WAL-ANCHOR; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: independently signed, scope-bound review WAL head certificate.
//! INVARIANT: local history never supplies its own trust key or expected revision.
//! BOUNDARY: externally provisioned review authority, not consensus or finality;
//! durable freshness/anti-equivocation and host storage ownership remain separate.
//! HANDOFF: docs/blackchpok_handoff.md

use std::{collections::BTreeSet, fs::File};
use aws_lc_rs::digest::{Context, SHA384};
use blackchpok_chain_core::{
    BlackChpokAccountId, BlackChpokLedger, BlackChpokLedgerLimits, BlackChpokNetworkId,
};
use crate::{
    blackchpok_verify_mldsa65, BLACKCHPOK_ML_DSA_PUBLIC_BYTES, BLACKCHPOK_ML_DSA_SIGNATURE_BYTES,
    blackchpok_review_wal::{BlackChpokReviewWal, BlackChpokWalError, BlackChpokWalHead,
        BLACKCHPOK_WAL_MAX_RECORDS, BLACKCHPOK_WAL_DIGEST_BYTES},
};

pub const BLACKCHPOK_ANCHOR_DOMAIN: &[u8] = b"BLACKCHPOK:CHAIN:REVIEW-WAL-ANCHOR:v1\0";
const BLACKCHPOK_CONFIG_DOMAIN: &[u8] = b"BLACKCHPOK:CHAIN:REVIEW-WAL-CONFIG:v1\0";
pub const BLACKCHPOK_ANCHOR_MAX_PINS: usize = 4096;
const BLACKCHPOK_ANCHOR_MESSAGE_BYTES: usize = BLACKCHPOK_ANCHOR_DOMAIN.len() + 32 + 48 + 8 + 48;
pub const BLACKCHPOK_ANCHOR_BYTES: usize = BLACKCHPOK_ANCHOR_MESSAGE_BYTES + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;

pub type BlackChpokAnchorPin = (BlackChpokAccountId, [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES]);

/// All fields are trusted host provisioning, never derived from the WAL or
/// its accompanying certificate. The journal ID distinguishes review
/// instances; the authority key must not be a transaction actor's key.
pub struct BlackChpokAnchorScope<'a> {
    pub journal: [u8;32],
    pub network: BlackChpokNetworkId,
    pub decimals: u8,
    pub limits: BlackChpokLedgerLimits,
    pub pins: &'a [BlackChpokAnchorPin],
    pub authority: &'a [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokAnchorError {
    InvalidScope,
    InvalidHead,
    Framing,
    RevisionMismatch,
    ScopeMismatch,
    VerificationRejected,
    Wal(BlackChpokWalError),
}

fn blackchpok_config_digest(scope: &BlackChpokAnchorScope<'_>)
    -> Result<[u8; BLACKCHPOK_WAL_DIGEST_BYTES], BlackChpokAnchorError> {
    use BlackChpokAnchorError as E;
    if scope.journal == [0;32] || scope.authority.iter().all(|&b| b == 0)
        || scope.pins.is_empty() || scope.pins.len() > BLACKCHPOK_ANCHOR_MAX_PINS
        || scope.pins.len() > scope.limits.actors as usize {
        return Err(E::InvalidScope);
    }
    // Reuse the canonical ledger constructor for scope/precision/limit rules.
    BlackChpokLedger::blackchpok_new(scope.network, scope.decimals, scope.limits)
        .map_err(|_| E::InvalidScope)?;
    let mut sorted: Vec<&BlackChpokAnchorPin> = scope.pins.iter().collect();
    sorted.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let mut keys = BTreeSet::new();
    let mut previous = None;
    let mut context = Context::new(&SHA384);
    context.update(BLACKCHPOK_CONFIG_DOMAIN);
    context.update(&scope.journal);
    context.update(&scope.network);
    context.update(&[scope.decimals]);
    context.update(&scope.limits.assets.to_be_bytes());
    context.update(&scope.limits.balances.to_be_bytes());
    context.update(&scope.limits.actors.to_be_bytes());
    context.update(scope.authority);
    context.update(&(sorted.len() as u32).to_be_bytes());
    for pin in sorted {
        let (actor, key) = pin;
        if *actor == [0;32] || previous == Some(*actor) || key == scope.authority
            || key.iter().all(|&b| b == 0) || !keys.insert(key) {
            return Err(E::InvalidScope);
        }
        previous = Some(*actor);
        context.update(actor);
        context.update(key);
    }
    let mut output = [0; BLACKCHPOK_WAL_DIGEST_BYTES];
    output.copy_from_slice(context.finish().as_ref());
    Ok(output)
}

/// Canonical bytes for an independently authorized signer. No signing key,
/// signing operation, automated signing or network authority is provided.
pub fn blackchpok_anchor_message(scope: &BlackChpokAnchorScope<'_>, head: BlackChpokWalHead)
    -> Result<Vec<u8>, BlackChpokAnchorError> {
    if head.sequence > BLACKCHPOK_WAL_MAX_RECORDS
        || (head.sequence == 0) != (head.digest == [0;48]) {
        return Err(BlackChpokAnchorError::InvalidHead);
    }
    let config = blackchpok_config_digest(scope)?;
    let mut bytes = Vec::with_capacity(BLACKCHPOK_ANCHOR_MESSAGE_BYTES);
    bytes.extend_from_slice(BLACKCHPOK_ANCHOR_DOMAIN);
    bytes.extend_from_slice(&scope.journal);
    bytes.extend_from_slice(&config);
    bytes.extend_from_slice(&head.sequence.to_be_bytes());
    bytes.extend_from_slice(&head.digest);
    Ok(bytes)
}

/// Serialize an externally supplied signature; encoding is not verification.
pub fn blackchpok_anchor_envelope(scope: &BlackChpokAnchorScope<'_>, head: BlackChpokWalHead,
    signature: &[u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES]) -> Result<Vec<u8>, BlackChpokAnchorError> {
    let mut bytes = blackchpok_anchor_message(scope, head)?;
    bytes.extend_from_slice(signature);
    Ok(bytes)
}

/// Exact externally trusted sequence is required, including zero only for
/// explicitly authorized empty history. A valid old certificate is not
/// sufficient. This cannot protect against a compromised/equivocating
/// authority or rollback of the host's independent freshness state.
pub fn blackchpok_verify_anchor(scope: &BlackChpokAnchorScope<'_>, expected_sequence: u64,
    bytes: &[u8]) -> Result<BlackChpokWalHead, BlackChpokAnchorError> {
    use BlackChpokAnchorError as E;
    if bytes.len() != BLACKCHPOK_ANCHOR_BYTES || !bytes.starts_with(BLACKCHPOK_ANCHOR_DOMAIN) {
        return Err(E::Framing);
    }
    let offset = BLACKCHPOK_ANCHOR_DOMAIN.len();
    let sequence = u64::from_be_bytes(bytes[offset+80..offset+88].try_into().map_err(|_| E::Framing)?);
    if sequence != expected_sequence { return Err(E::RevisionMismatch); }
    let head = BlackChpokWalHead {
        sequence,
        digest: bytes[offset+88..offset+136].try_into().map_err(|_| E::Framing)?,
    };
    let canonical = blackchpok_anchor_message(scope, head)?;
    if canonical.as_slice() != &bytes[..BLACKCHPOK_ANCHOR_MESSAGE_BYTES] {
        return Err(E::ScopeMismatch);
    }
    let signature: &[u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES] =
        bytes[BLACKCHPOK_ANCHOR_MESSAGE_BYTES..].try_into().map_err(|_| E::Framing)?;
    blackchpok_verify_mldsa65(scope.authority, &canonical, signature)
        .map_err(|_| E::VerificationRejected)?;
    Ok(head)
}

/// Verify the independent certificate before reading/replaying the journal.
/// Returned WAL is an isolated review candidate, not a live committed state.
/// Any later append creates a new candidate head, not a signed certificate.
/// Caller must hold an exclusive trusted file handle and independent
/// durable revision/authority state. No automatic re-sign or tail adoption.
pub fn blackchpok_open_anchored_wal(file: File, scope: &BlackChpokAnchorScope<'_>,
    expected_sequence: u64, certificate: &[u8]) -> Result<BlackChpokReviewWal, BlackChpokAnchorError> {
    let head = blackchpok_verify_anchor(scope, expected_sequence, certificate)?;
    BlackChpokReviewWal::blackchpok_open(file, scope.network, scope.decimals,
        scope.limits, scope.pins, head).map_err(BlackChpokAnchorError::Wal)
}

/// Authenticate the exact logical history before replaying the host-selected
/// segment layout. A certificate does not authenticate filenames, directory
/// durability or the host's segment inventory. Full replay remains mandatory.
pub fn blackchpok_open_anchored_segments(segments: Vec<(File, u64)>,
    scope: &BlackChpokAnchorScope<'_>, expected_sequence: u64,
    certificate: &[u8], segment_limit: u64) -> Result<BlackChpokReviewWal, BlackChpokAnchorError> {
    let head = blackchpok_verify_anchor(scope, expected_sequence, certificate)?;
    BlackChpokReviewWal::blackchpok_open_segments(segments, scope.network,
        scope.decimals, scope.limits, scope.pins, head, segment_limit)
        .map_err(BlackChpokAnchorError::Wal)
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use crate::blackchpok_tests::{blackchpok_key, blackchpok_public, blackchpok_sign};
    use blackchpok_chain_core::{BlackChpokExecutionRequest, BlackChpokOperation, BlackChpokSupplyPolicy,
        blackchpok_chain_admission::{blackchpok_review_message, blackchpok_review_envelope}};
    use std::{fs::{self, OpenOptions}, path::PathBuf, sync::atomic::{AtomicUsize, Ordering}};
    use BlackChpokAnchorError as E;

    fn blackchpok_scope<'a>(pins: &'a [BlackChpokAnchorPin],
        authority: &'a [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES]) -> BlackChpokAnchorScope<'a> {
        BlackChpokAnchorScope { journal: [7;32], network: [9;32], decimals: 8,
            limits: BlackChpokLedgerLimits { assets: 4, balances: 8, actors: 4 }, pins, authority }
    }

    fn blackchpok_head() -> BlackChpokWalHead {
        BlackChpokWalHead { sequence: 2, digest: [42;48] }
    }

    #[test]
    fn blackchpok_anchor_exact_signature_and_revision() {
        let key = blackchpok_key();
        let authority = blackchpok_public(&key);
        let pins = [([1;32], blackchpok_public(&blackchpok_key()))];
        let scope = blackchpok_scope(&pins, &authority);
        let head = blackchpok_head();
        let sig = blackchpok_sign(&key, &blackchpok_anchor_message(&scope, head).unwrap());
        let cert = blackchpok_anchor_envelope(&scope, head, &sig).unwrap();
        assert_eq!(cert.len(), BLACKCHPOK_ANCHOR_BYTES);
        assert_eq!(blackchpok_verify_anchor(&scope, 2, &cert), Ok(head));
        for expected in [0,1,3,u64::MAX] {
            assert_eq!(blackchpok_verify_anchor(&scope, expected, &cert), Err(E::RevisionMismatch));
        }
        for cut in 0..cert.len() {
            assert_eq!(blackchpok_verify_anchor(&scope, 2, &cert[..cut]), Err(E::Framing));
        }
        let mut extended = cert.clone();
        extended.push(0);
        assert_eq!(blackchpok_verify_anchor(&scope, 2, &extended), Err(E::Framing));
        // A changed head and a changed signature must both fail.
        for index in [BLACKCHPOK_ANCHOR_MESSAGE_BYTES-1, cert.len()-1] {
            let mut bad = cert.clone();
            bad[index] ^= 1;
            assert_eq!(blackchpok_verify_anchor(&scope, 2, &bad), Err(E::VerificationRejected));
        }
    }

    #[test]
    fn blackchpok_scope_bound_and_pin_order_canonical() {
        let key = blackchpok_key();
        let authority = blackchpok_public(&key);
        let pins = [([1;32], blackchpok_public(&blackchpok_key())), ([2;32], blackchpok_public(&blackchpok_key()))];
        let reversed = [pins[1], pins[0]];
        let scope = blackchpok_scope(&pins, &authority);
        let head = blackchpok_head();
        let message = blackchpok_anchor_message(&scope, head).unwrap();
        assert_eq!(message, blackchpok_anchor_message(&blackchpok_scope(&reversed, &authority), head).unwrap());
        let cert = blackchpok_anchor_envelope(&scope, head, &blackchpok_sign(&key, &message)).unwrap();
        let other_authority = blackchpok_public(&blackchpok_key());
        let other_pins = [([1;32], blackchpok_public(&blackchpok_key())), pins[1]];
        for other in [
            BlackChpokAnchorScope { journal: [8;32], ..blackchpok_scope(&pins, &authority) },
            BlackChpokAnchorScope { network: [8;32], ..blackchpok_scope(&pins, &authority) },
            BlackChpokAnchorScope { decimals: 7, ..blackchpok_scope(&pins, &authority) },
            BlackChpokAnchorScope { limits: BlackChpokLedgerLimits { assets: 5, balances: 8, actors: 4 }, ..blackchpok_scope(&pins, &authority) },
            blackchpok_scope(&other_pins, &authority),
            blackchpok_scope(&pins, &other_authority),
        ] {
            assert_eq!(blackchpok_verify_anchor(&other, 2, &cert), Err(E::ScopeMismatch));
        }
    }

    #[test]
    fn blackchpok_authority_separation_and_invalid_scope() {
        let authority = blackchpok_public(&blackchpok_key());
        let actor = blackchpok_public(&blackchpok_key());
        let head = blackchpok_head();
        for pins in [
            vec![],
            vec![([1;32], authority)],
            vec![([0;32], actor)],
            vec![([1;32], [0;BLACKCHPOK_ML_DSA_PUBLIC_BYTES])],
            vec![([1;32], actor), ([2;32], actor)],
            vec![([1;32], actor), ([1;32], blackchpok_public(&blackchpok_key()))],
        ] {
            assert_eq!(blackchpok_anchor_message(&blackchpok_scope(&pins, &authority), head), Err(E::InvalidScope));
        }
        let pins = [([1;32], actor)];
        let scope = blackchpok_scope(&pins, &authority);
        for invalid in [
            BlackChpokWalHead { sequence: 0, digest: [1;48] },
            BlackChpokWalHead { sequence: 1, digest: [0;48] },
            BlackChpokWalHead { sequence: BLACKCHPOK_WAL_MAX_RECORDS+1, digest: [1;48] },
        ] {
            assert_eq!(blackchpok_anchor_message(&scope, invalid), Err(E::InvalidHead));
        }
    }

    #[test]
    fn blackchpok_wrong_signer_and_explicit_empty_anchor() {
        let key = blackchpok_key();
        let wrong = blackchpok_key();
        let authority = blackchpok_public(&key);
        let pins = [([1;32], blackchpok_public(&wrong))];
        let scope = blackchpok_scope(&pins, &authority);
        let empty = BlackChpokWalHead::blackchpok_empty();
        let message = blackchpok_anchor_message(&scope, empty).unwrap();
        let forged = blackchpok_anchor_envelope(&scope, empty, &blackchpok_sign(&wrong, &message)).unwrap();
        assert_eq!(blackchpok_verify_anchor(&scope, 0, &forged), Err(E::VerificationRejected));
        let cert = blackchpok_anchor_envelope(&scope, empty, &blackchpok_sign(&key, &message)).unwrap();
        assert_eq!(blackchpok_verify_anchor(&scope, 0, &cert), Ok(empty));
        assert_eq!(blackchpok_verify_anchor(&scope, 1, &cert), Err(E::RevisionMismatch));
    }

    static BLACKCHPOK_TEST_SEQ: AtomicUsize = AtomicUsize::new(0);
    struct BlackChpokTestDir(PathBuf);
    impl BlackChpokTestDir {
        fn blackchpok_new() -> Self {
            let base = std::env::temp_dir().canonicalize().unwrap();
            for _ in 0..128 {
                let n = BLACKCHPOK_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
                let path = base.join(format!("blackchpok_anchor_test_{}_{n}", std::process::id()));
                let mut builder = fs::DirBuilder::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    builder.mode(0o700);
                }
                match builder.create(&path) {
                    Ok(()) => return Self(path),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => panic!("synthetic anchor directory: {e}"),
                }
            }
            panic!("synthetic anchor directory exhausted")
        }
    }
    impl Drop for BlackChpokTestDir {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn blackchpok_real_wal_anchor_reopen_and_refuse_unapproved_tail() {
        let root = BlackChpokTestDir::blackchpok_new();
        let path = root.0.join("blackchpok_test.wal");
        let authority_key = blackchpok_key();
        let authority = blackchpok_public(&authority_key);
        let actor_key = blackchpok_key();
        let pins = [([1;32], blackchpok_public(&actor_key))];
        let scope = blackchpok_scope(&pins, &authority);
        let empty = BlackChpokWalHead::blackchpok_empty();
        let certificate = |head| {
            let message = blackchpok_anchor_message(&scope, head).unwrap();
            blackchpok_anchor_envelope(&scope, head, &blackchpok_sign(&authority_key, &message)).unwrap()
        };
        let initial = certificate(empty);
        let file = OpenOptions::new().read(true).write(true).create_new(true).open(&path).unwrap();
        let mut wal = blackchpok_open_anchored_wal(file, &scope, 0, &initial).unwrap();
        let request = BlackChpokExecutionRequest { network: scope.network, actor: [1;32], nonce: 0,
            operation: BlackChpokOperation::CreateAsset { symbol: "TEST".into(), decimals: 2,
                initial: 100, policy: BlackChpokSupplyPolicy::Fixed } };
        let message = blackchpok_review_message(&request).unwrap();
        let envelope = blackchpok_review_envelope(&request, &blackchpok_sign(&actor_key, &message)).unwrap();
        let receipt = wal.blackchpok_append(&envelope).unwrap();
        let head = wal.blackchpok_head().unwrap();
        assert_eq!(head.sequence, 1);
        drop(wal);
        assert!(matches!(blackchpok_open_anchored_wal(File::open(&path).unwrap(), &scope, 0, &initial),
            Err(E::Wal(BlackChpokWalError::HeadMismatch))));
        assert!(matches!(blackchpok_open_anchored_wal(File::open(&path).unwrap(), &scope, 1, &initial),
            Err(E::RevisionMismatch)));
        let cert = certificate(head);
        let restored = blackchpok_open_anchored_wal(OpenOptions::new().read(true).write(true).open(&path).unwrap(),
            &scope, 1, &cert).unwrap();
        assert_eq!(restored.blackchpok_ledger().unwrap().blackchpok_balance(receipt.asset, [1;32]), 100);
        assert_eq!(restored.blackchpok_head().unwrap(), head);
        drop(restored);
        let mut wrong_head = head;
        wrong_head.digest[0] ^= 1;
        assert!(matches!(blackchpok_open_anchored_wal(File::open(&path).unwrap(), &scope, 1, &certificate(wrong_head)),
            Err(E::Wal(BlackChpokWalError::HeadMismatch))));
    }

    #[test]
    fn blackchpok_anchored_segments_keep_exact_history() {
        let root = BlackChpokTestDir::blackchpok_new();
        let first = root.0.join("blackchpok_first.wal");
        let second = root.0.join("blackchpok_second.wal");
        let key = blackchpok_key();
        let authority = blackchpok_public(&key);
        let actor = blackchpok_key();
        let pins = [([1;32], blackchpok_public(&actor))];
        let scope = blackchpok_scope(&pins, &authority);
        let certificate = |head| {
            let message = blackchpok_anchor_message(&scope, head).unwrap();
            blackchpok_anchor_envelope(&scope, head, &blackchpok_sign(&key, &message)).unwrap()
        };
        let empty = BlackChpokWalHead::blackchpok_empty();
        let create = |path: &PathBuf| OpenOptions::new().read(true).write(true).create_new(true).open(path).unwrap();
        let mut wal = blackchpok_open_anchored_segments(vec![(create(&first), 0)],
            &scope, 0, &certificate(empty), 1).unwrap();
        let request = BlackChpokExecutionRequest { network: scope.network, actor: [1;32], nonce: 0,
            operation: BlackChpokOperation::CreateAsset { symbol: "TEST".into(), decimals: 2,
                initial: 100, policy: BlackChpokSupplyPolicy::Fixed } };
        let message = blackchpok_review_message(&request).unwrap();
        let envelope = blackchpok_review_envelope(&request, &blackchpok_sign(&actor, &message)).unwrap();
        let receipt = wal.blackchpok_append(&envelope).unwrap();
        let head = wal.blackchpok_head().unwrap();
        wal.blackchpok_rotate(create(&second)).unwrap();
        drop(wal);
        let cert = certificate(head);
        let files = || vec![(File::open(&first).unwrap(), 1), (File::open(&second).unwrap(), 1)];
        assert!(matches!(blackchpok_open_anchored_segments(files(), &scope, 1, &certificate(empty), 1),
            Err(E::RevisionMismatch)));
        let restored = blackchpok_open_anchored_segments(files(), &scope, 1, &cert, 1).unwrap();
        assert_eq!(restored.blackchpok_head().unwrap(), head);
        assert_eq!(restored.blackchpok_ledger().unwrap().blackchpok_balance(receipt.asset, [1;32]), 100);
    }
}
