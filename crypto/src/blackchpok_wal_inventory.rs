//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-WAL-INVENTORY; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: signed segment layout and create-only inventory candidates.
//! INVARIANT: independent exact revision/head, authenticate before resolving files.
//! BOUNDARY: trusted host lease, resolver, private storage and freshness required.
//! HANDOFF: docs/blackchpok_handoff.md

use std::{fs::File, io, path::Path};
use aws_lc_rs::digest::{digest, SHA384};
use blackchpok_chain_core::blackchpok_checkpoint_store::{
    blackchpok_read_candidate, blackchpok_store_candidate,
    BlackChpokCheckpointError, BlackChpokCheckpointSync,
};
use crate::{
    blackchpok_verify_mldsa65, BLACKCHPOK_ML_DSA_SIGNATURE_BYTES,
    blackchpok_wal_anchor::{blackchpok_anchor_message, BlackChpokAnchorScope, BlackChpokAnchorError},
    blackchpok_review_wal::{BlackChpokReviewWal, BlackChpokWalHead, BlackChpokWalError,
        BLACKCHPOK_WAL_MAX_RECORDS, BLACKCHPOK_WAL_MAX_SEGMENTS, BLACKCHPOK_WAL_MAX_BYTES},
};

pub const BLACKCHPOK_INVENTORY_DOMAIN: &[u8] = b"BLACKCHPOK:CHAIN:REVIEW-WAL-INVENTORY:v1\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokSegmentDescriptor {
    pub id: u64,
    pub end_sequence: u64,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlackChpokWalInventory {
    pub revision: u64,
    pub head: BlackChpokWalHead,
    pub segment_limit: u64,
    pub segments: Vec<BlackChpokSegmentDescriptor>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokInventoryError {
    InvalidLayout,
    Framing,
    ScopeMismatch,
    VerificationRejected,
    Anchor(BlackChpokAnchorError),
    Storage(BlackChpokCheckpointError),
    Resolve { id: u64, kind: io::ErrorKind },
    FileMismatch { id: u64 },
    Wal(BlackChpokWalError),
    CertificateMismatch,
    InvalidSuccessor,
}

fn blackchpok_validate_layout(value: &BlackChpokWalInventory) -> Result<(), BlackChpokInventoryError> {
    use BlackChpokInventoryError as E;
    if value.revision == 0 || value.segment_limit == 0
        || value.segment_limit > BLACKCHPOK_WAL_MAX_RECORDS
        || value.segments.is_empty() || value.segments.len() > BLACKCHPOK_WAL_MAX_SEGMENTS
        || value.head.sequence > BLACKCHPOK_WAL_MAX_RECORDS {
        return Err(E::InvalidLayout);
    }
    let (mut id, mut end, mut total) = (0u64, 0u64, 0u64);
    for (index, segment) in value.segments.iter().enumerate() {
        let records = segment.end_sequence.checked_sub(end).ok_or(E::InvalidLayout)?;
        if segment.id <= id || segment.end_sequence > value.head.sequence
            || records > value.segment_limit
            || (records == 0 && index + 1 != value.segments.len())
            || (records == 0) != (segment.bytes == 0) {
            return Err(E::InvalidLayout);
        }
        total = total.checked_add(segment.bytes).ok_or(E::InvalidLayout)?;
        if total > BLACKCHPOK_WAL_MAX_BYTES { return Err(E::InvalidLayout); }
        id = segment.id;
        end = segment.end_sequence;
    }
    if end != value.head.sequence { return Err(E::InvalidLayout); }
    Ok(())
}

fn blackchpok_prefix(scope: &BlackChpokAnchorScope<'_>, revision: u64, head: BlackChpokWalHead)
    -> Result<Vec<u8>, BlackChpokInventoryError> {
    if revision == 0 { return Err(BlackChpokInventoryError::InvalidLayout); }
    let anchor = blackchpok_anchor_message(scope, head).map_err(BlackChpokInventoryError::Anchor)?;
    let mut bytes = BLACKCHPOK_INVENTORY_DOMAIN.to_vec();
    bytes.extend_from_slice(&revision.to_be_bytes());
    bytes.extend_from_slice(&anchor);
    Ok(bytes)
}

/// Canonical external signing bytes; not authorization or a signing API.
pub fn blackchpok_inventory_message(scope: &BlackChpokAnchorScope<'_>, value: &BlackChpokWalInventory)
    -> Result<Vec<u8>, BlackChpokInventoryError> {
    blackchpok_validate_layout(value)?;
    let mut bytes = blackchpok_prefix(scope, value.revision, value.head)?;
    bytes.extend_from_slice(&value.segment_limit.to_be_bytes());
    bytes.extend_from_slice(&(value.segments.len() as u16).to_be_bytes());
    for entry in &value.segments {
        bytes.extend_from_slice(&entry.id.to_be_bytes());
        bytes.extend_from_slice(&entry.end_sequence.to_be_bytes());
        bytes.extend_from_slice(&entry.bytes.to_be_bytes());
    }
    Ok(bytes)
}

pub fn blackchpok_inventory_envelope(scope: &BlackChpokAnchorScope<'_>,
    value: &BlackChpokWalInventory, signature: &[u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])
    -> Result<Vec<u8>, BlackChpokInventoryError> {
    let mut bytes = blackchpok_inventory_message(scope, value)?;
    bytes.extend_from_slice(signature);
    Ok(bytes)
}

fn blackchpok_u64(bytes: &[u8]) -> Result<u64, BlackChpokInventoryError> {
    Ok(u64::from_be_bytes(bytes.try_into().map_err(|_| BlackChpokInventoryError::Framing)?))
}

/// Revision, head and authority must originate outside candidate storage.
/// Does not establish durable freshness or resolve authority equivocation.
pub fn blackchpok_verify_inventory(scope: &BlackChpokAnchorScope<'_>, revision: u64,
    head: BlackChpokWalHead, bytes: &[u8]) -> Result<BlackChpokWalInventory, BlackChpokInventoryError> {
    use BlackChpokInventoryError as E;
    let prefix = blackchpok_prefix(scope, revision, head)?;
    let offset = prefix.len();
    if bytes.len() < offset + 34 + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES
        || bytes.len() > offset + 10 + 24 * BLACKCHPOK_WAL_MAX_SEGMENTS + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES {
        return Err(E::Framing);
    }
    if !bytes.starts_with(&prefix) { return Err(E::ScopeMismatch); }
    let segment_limit = blackchpok_u64(&bytes[offset..offset+8])?;
    let count = u16::from_be_bytes(bytes[offset+8..offset+10].try_into().map_err(|_| E::Framing)?) as usize;
    if count == 0 || count > BLACKCHPOK_WAL_MAX_SEGMENTS { return Err(E::Framing); }
    let end = offset + 10 + 24 * count;
    if bytes.len() != end + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES { return Err(E::Framing); }
    let mut segments = Vec::with_capacity(count);
    for entry in bytes[offset+10..end].chunks_exact(24) {
        segments.push(BlackChpokSegmentDescriptor {
            id: blackchpok_u64(&entry[..8])?,
            end_sequence: blackchpok_u64(&entry[8..16])?,
            bytes: blackchpok_u64(&entry[16..])?,
        });
    }
    let value = BlackChpokWalInventory { revision, head, segment_limit, segments };
    blackchpok_validate_layout(&value)?;
    let signature: &[u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES] =
        bytes[end..].try_into().map_err(|_| E::Framing)?;
    blackchpok_verify_mldsa65(scope.authority, &bytes[..end], signature)
        .map_err(|_| E::VerificationRejected)?;
    Ok(value)
}

/// Trusted resolver supplies distinct protected regular files and maintains
/// exclusive ownership. The active flag selects the writable final segment.
pub fn blackchpok_open_inventory(scope: &BlackChpokAnchorScope<'_>, revision: u64,
    head: BlackChpokWalHead, certificate: &[u8],
    resolve: impl FnMut(u64, bool) -> io::Result<File>)
    -> Result<BlackChpokReviewWal, BlackChpokInventoryError> {
    let value = blackchpok_verify_inventory(scope, revision, head, certificate)?;
    blackchpok_open_verified_inventory(scope, &value, None, resolve)
}

fn blackchpok_open_verified_inventory(scope: &BlackChpokAnchorScope<'_>,
    value: &BlackChpokWalInventory, prefix: Option<BlackChpokWalHead>,
    mut resolve: impl FnMut(u64, bool) -> io::Result<File>)
    -> Result<BlackChpokReviewWal, BlackChpokInventoryError> {
    use BlackChpokInventoryError as E;
    let mut files = Vec::with_capacity(value.segments.len());
    for (index, entry) in value.segments.iter().enumerate() {
        let file = resolve(entry.id, index + 1 == value.segments.len())
            .map_err(|error| E::Resolve { id: entry.id, kind: error.kind() })?;
        let metadata = file.metadata()
            .map_err(|error| E::Resolve { id: entry.id, kind: error.kind() })?;
        if !metadata.is_file() || metadata.len() != entry.bytes {
            return Err(E::FileMismatch { id: entry.id });
        }
        files.push((file, entry.end_sequence));
    }
    BlackChpokReviewWal::blackchpok_open_segments_extending(files, scope.network, scope.decimals,
        scope.limits, scope.pins, value.head, value.segment_limit, prefix).map_err(E::Wal)
}

/// Host must have synced all segments and provisioned a dedicated private
/// inventory directory. Validate complete history before create-only save.
/// No trusted pointer publication, automatic signing or deletion.
pub fn blackchpok_save_inventory(root: &Path, scope: &BlackChpokAnchorScope<'_>, revision: u64,
    head: BlackChpokWalHead, certificate: &[u8],
    resolve: impl FnMut(u64, bool) -> io::Result<File>)
    -> Result<BlackChpokCheckpointSync, BlackChpokInventoryError> {
    let _candidate = blackchpok_open_inventory(scope, revision, head, certificate, resolve)?;
    blackchpok_store_candidate(root, revision, certificate).map_err(BlackChpokInventoryError::Storage)
}

/// Select exactly the independently trusted revision; no fallback.
pub fn blackchpok_restore_inventory(root: &Path, scope: &BlackChpokAnchorScope<'_>, revision: u64,
    head: BlackChpokWalHead, resolve: impl FnMut(u64, bool) -> io::Result<File>)
    -> Result<BlackChpokReviewWal, BlackChpokInventoryError> {
    let certificate = blackchpok_read_candidate(root, revision).map_err(BlackChpokInventoryError::Storage)?;
    blackchpok_open_inventory(scope, revision, head, &certificate, resolve)
}

/// Exact certificate identity. A trusted host must obtain these fields
/// independently of the candidate directory. This is data, not an authority
/// token, and does not implement a persistent monotonic counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokInventoryIdentity {
    pub revision: u64,
    pub head: BlackChpokWalHead,
    pub certificate_digest: [u8;48],
}

fn blackchpok_certificate_digest(certificate: &[u8]) -> [u8;48] {
    let mut result = [0;48];
    result.copy_from_slice(digest(&SHA384, certificate).as_ref());
    result
}

/// Compute the exact identity of a bounded, signature-verified certificate.
/// The result is only candidate evidence; it is not independently accepted
/// until a separate trusted authority records it.
pub fn blackchpok_identify_inventory(scope: &BlackChpokAnchorScope<'_>, revision: u64,
    head: BlackChpokWalHead, certificate: &[u8])
    -> Result<BlackChpokInventoryIdentity, BlackChpokInventoryError> {
    blackchpok_verify_inventory(scope, revision, head, certificate)?;
    Ok(BlackChpokInventoryIdentity { revision, head,
        certificate_digest: blackchpok_certificate_digest(certificate) })
}

fn blackchpok_verify_exact_inventory(scope: &BlackChpokAnchorScope<'_>,
    expected: BlackChpokInventoryIdentity, certificate: &[u8])
    -> Result<BlackChpokWalInventory, BlackChpokInventoryError> {
    let value = blackchpok_verify_inventory(scope, expected.revision, expected.head, certificate)?;
    if blackchpok_certificate_digest(certificate) != expected.certificate_digest {
        return Err(BlackChpokInventoryError::CertificateMismatch);
    }
    Ok(value)
}

fn blackchpok_validate_successor(previous: &BlackChpokWalInventory, next: &BlackChpokWalInventory)
    -> Result<(), BlackChpokInventoryError> {
    use BlackChpokInventoryError as E;
    // Both inputs have already passed canonical layout and signature checks.
    if previous.revision.checked_add(1) != Some(next.revision)
        || next.head.sequence < previous.head.sequence
        || next.segment_limit != previous.segment_limit
        || next.segments.len() < previous.segments.len() {
        return Err(E::InvalidSuccessor);
    }
    let active = previous.segments.len() - 1;
    if previous.segments[..active] != next.segments[..active] {
        return Err(E::InvalidSuccessor);
    }
    let old = previous.segments[active];
    let new = next.segments[active];
    if new.id != old.id || new.end_sequence < old.end_sequence || new.bytes < old.bytes
        || (new.end_sequence == old.end_sequence) != (new.bytes == old.bytes) {
        return Err(E::InvalidSuccessor);
    }
    // A revision without new operations must be a real rotation, not
    // arbitrary re-signing, a rewritten partition, or revision inflation.
    if next.head.sequence == previous.head.sequence
        && (next.head != previous.head || next.segments.len() == previous.segments.len()) {
        return Err(E::InvalidSuccessor);
    }
    Ok(())
}

/// Validate a successor against the independently accepted exact prior
/// certificate and full logical prefix, then create a new disk candidate.
/// Prior inventory may describe a shorter active file; never try to restore
/// that stale length or modify history. Both expected identities come from
/// outside this directory. A receipt is NOT publication of a trusted head.
/// On uncertain storage error, preserve evidence and reconcile externally.
pub fn blackchpok_save_inventory_successor(root: &Path, scope: &BlackChpokAnchorScope<'_>,
    previous: BlackChpokInventoryIdentity, next: BlackChpokInventoryIdentity,
    certificate: &[u8], resolve: impl FnMut(u64, bool) -> io::Result<File>)
    -> Result<BlackChpokCheckpointSync, BlackChpokInventoryError> {
    blackchpok_check_inventory_successor(root, scope, previous, next, certificate, resolve)?;
    blackchpok_store_candidate(root, next.revision, certificate).map_err(BlackChpokInventoryError::Storage)
}

/// Shared read-only prefix verification for publication and explicit recovery.
pub(crate) fn blackchpok_check_inventory_successor(root: &Path, scope: &BlackChpokAnchorScope<'_>,
    previous: BlackChpokInventoryIdentity, next: BlackChpokInventoryIdentity,
    certificate: &[u8], resolve: impl FnMut(u64, bool) -> io::Result<File>)
    -> Result<(), BlackChpokInventoryError> {
    use BlackChpokInventoryError as E;
    let old_certificate = blackchpok_read_candidate(root, previous.revision).map_err(E::Storage)?;
    let old = blackchpok_verify_exact_inventory(scope, previous, &old_certificate)?;
    let new = blackchpok_verify_exact_inventory(scope, next, certificate)?;
    blackchpok_validate_successor(&old, &new)?;
    let _candidate = blackchpok_open_verified_inventory(scope, &new, Some(old.head), resolve)?;
    Ok(())
}

/// Require the exact accepted certificate, not just a valid signature for
/// a revision/head. A differently signed layout for the same head cannot
/// silently replace the expected certificate.
pub fn blackchpok_restore_exact_inventory(root: &Path, scope: &BlackChpokAnchorScope<'_>,
    expected: BlackChpokInventoryIdentity, resolve: impl FnMut(u64, bool) -> io::Result<File>)
    -> Result<BlackChpokReviewWal, BlackChpokInventoryError> {
    use BlackChpokInventoryError as E;
    let certificate = blackchpok_read_candidate(root, expected.revision).map_err(E::Storage)?;
    let value = blackchpok_verify_exact_inventory(scope, expected, &certificate)?;
    blackchpok_open_verified_inventory(scope, &value, None, resolve)
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use crate::{BLACKCHPOK_ML_DSA_PUBLIC_BYTES, blackchpok_tests::{blackchpok_key, blackchpok_public, blackchpok_sign},
        blackchpok_wal_anchor::BlackChpokAnchorPin};
    use blackchpok_chain_core::BlackChpokLedgerLimits;
    use BlackChpokInventoryError as E;

    fn blackchpok_scope<'a>(pins: &'a [BlackChpokAnchorPin],
        authority: &'a [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES]) -> BlackChpokAnchorScope<'a> {
        BlackChpokAnchorScope { journal: [7;32], network: [9;32], decimals: 8,
            limits: BlackChpokLedgerLimits { assets: 4, balances: 8, actors: 4 }, pins, authority }
    }
    fn blackchpok_layout() -> BlackChpokWalInventory {
        BlackChpokWalInventory { revision: 2, head: BlackChpokWalHead { sequence: 3, digest: [5;48] },
            segment_limit: 2, segments: vec![
                BlackChpokSegmentDescriptor { id: 1, end_sequence: 2, bytes: 7000 },
                BlackChpokSegmentDescriptor { id: 2, end_sequence: 3, bytes: 3500 },
            ] }
    }

    #[test]
    fn blackchpok_inventory_exact_signature_and_freshness() {
        let key = blackchpok_key();
        let authority = blackchpok_public(&key);
        let pins = [([1;32], blackchpok_public(&blackchpok_key()))];
        let scope = blackchpok_scope(&pins, &authority);
        let value = blackchpok_layout();
        let msg = blackchpok_inventory_message(&scope, &value).unwrap();
        let cert = blackchpok_inventory_envelope(&scope, &value, &blackchpok_sign(&key, &msg)).unwrap();
        assert_eq!(blackchpok_verify_inventory(&scope, 2, value.head, &cert), Ok(value.clone()));
        assert_eq!(blackchpok_verify_inventory(&scope, 1, value.head, &cert), Err(E::ScopeMismatch));
        let mut wrong = value.head;
        wrong.digest[0] ^= 1;
        assert_eq!(blackchpok_verify_inventory(&scope, 2, wrong, &cert), Err(E::ScopeMismatch));
        let mut bad = cert.clone();
        bad[msg.len()-1] ^= 1;
        assert_eq!(blackchpok_verify_inventory(&scope, 2, value.head, &bad), Err(E::VerificationRejected));
        for cut in 0..cert.len() {
            assert!(blackchpok_verify_inventory(&scope, 2, value.head, &cert[..cut]).is_err());
        }
        let mut extra = cert;
        extra.push(0);
        assert_eq!(blackchpok_verify_inventory(&scope, 2, value.head, &extra), Err(E::Framing));
    }

    #[test]
    fn blackchpok_inventory_rejects_invalid_layout() {
        let value = blackchpok_layout();
        assert_eq!(blackchpok_validate_layout(&value), Ok(()));
        let mut bad = value.clone();
        bad.segments[1].id = 1;
        assert_eq!(blackchpok_validate_layout(&bad), Err(E::InvalidLayout));
        bad = value.clone();
        bad.segments[1].end_sequence = 1;
        assert_eq!(blackchpok_validate_layout(&bad), Err(E::InvalidLayout));
        bad = value.clone();
        bad.segments[0].bytes = u64::MAX;
        assert_eq!(blackchpok_validate_layout(&bad), Err(E::InvalidLayout));
        bad = value.clone();
        bad.segment_limit = 1;
        assert_eq!(blackchpok_validate_layout(&bad), Err(E::InvalidLayout));
        let mut rotated = value;
        rotated.segments.push(BlackChpokSegmentDescriptor { id: 3, end_sequence: 3, bytes: 0 });
        assert_eq!(blackchpok_validate_layout(&rotated), Ok(()));
        rotated.segments.push(BlackChpokSegmentDescriptor { id: 4, end_sequence: 3, bytes: 0 });
        assert_eq!(blackchpok_validate_layout(&rotated), Err(E::InvalidLayout));
    }

    #[test]
    fn blackchpok_inventory_authentication_precedes_resolver() {
        let authority = blackchpok_public(&blackchpok_key());
        let pins = [([1;32], blackchpok_public(&blackchpok_key()))];
        let scope = blackchpok_scope(&pins, &authority);
        let value = blackchpok_layout();
        let cert = blackchpok_inventory_envelope(&scope, &value, &[0;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES]).unwrap();
        assert!(matches!(blackchpok_open_inventory(&scope, 2, value.head, &cert, |_,_| {
            panic!("unverified inventory reached resolver")
        }), Err(E::VerificationRejected)));
    }

    #[test]
    fn blackchpok_inventory_missing_segment_fails_closed() {
        let key = blackchpok_key();
        let authority = blackchpok_public(&key);
        let pins = [([1;32], blackchpok_public(&blackchpok_key()))];
        let scope = blackchpok_scope(&pins, &authority);
        let value = blackchpok_layout();
        let msg = blackchpok_inventory_message(&scope, &value).unwrap();
        let cert = blackchpok_inventory_envelope(&scope, &value, &blackchpok_sign(&key, &msg)).unwrap();
        let mut calls = 0;
        assert!(matches!(blackchpok_open_inventory(&scope, 2, value.head, &cert, |id,active| {
            calls += 1;
            assert_eq!(id, 1);
            assert!(!active);
            Err(io::ErrorKind::NotFound.into())
        }), Err(E::Resolve { id: 1, kind: io::ErrorKind::NotFound })));
        assert_eq!(calls, 1);
    }

    #[test]
    fn blackchpok_successor_layout_preserves_sealed_segments() {
        let previous = blackchpok_layout();
        let mut next = previous.clone();
        next.revision = 3;
        next.head = BlackChpokWalHead { sequence: 4, digest: [6;48] };
        next.segments[1].end_sequence = 4;
        next.segments[1].bytes += 3500;
        assert_eq!(blackchpok_validate_layout(&next), Ok(()));
        assert_eq!(blackchpok_validate_successor(&previous, &next), Ok(()));
        let mut bad = next.clone();
        bad.segments[0].bytes += 1;
        assert_eq!(blackchpok_validate_successor(&previous, &bad), Err(E::InvalidSuccessor));
        bad = next.clone();
        bad.segments[1].id = 3;
        assert_eq!(blackchpok_validate_successor(&previous, &bad), Err(E::InvalidSuccessor));
        bad = next.clone();
        bad.revision = 4;
        assert_eq!(blackchpok_validate_successor(&previous, &bad), Err(E::InvalidSuccessor));
        bad = previous.clone();
        bad.revision = 3;
        assert_eq!(blackchpok_validate_successor(&previous, &bad), Err(E::InvalidSuccessor));
        bad.segments.push(BlackChpokSegmentDescriptor { id: 3, end_sequence: 3, bytes: 0 });
        assert_eq!(blackchpok_validate_layout(&bad), Ok(()));
        assert_eq!(blackchpok_validate_successor(&previous, &bad), Ok(()));
    }

    #[test]
    fn blackchpok_exact_certificate_rejects_equivocating_layout() {
        let key = blackchpok_key();
        let authority = blackchpok_public(&key);
        let pins = [([1;32], blackchpok_public(&blackchpok_key()))];
        let scope = blackchpok_scope(&pins, &authority);
        let value = blackchpok_layout();
        let sign = |value: &BlackChpokWalInventory| {
            let message = blackchpok_inventory_message(&scope, value).unwrap();
            blackchpok_inventory_envelope(&scope, value, &blackchpok_sign(&key, &message)).unwrap()
        };
        let cert = sign(&value);
        let expected = blackchpok_identify_inventory(&scope, value.revision, value.head, &cert).unwrap();
        assert_eq!(blackchpok_verify_exact_inventory(&scope, expected, &cert), Ok(value.clone()));
        let mut other = value;
        other.segments[1].id += 1;
        let other_cert = sign(&other);
        assert_eq!(blackchpok_verify_inventory(&scope, expected.revision, expected.head, &other_cert), Ok(other));
        assert_eq!(blackchpok_verify_exact_inventory(&scope, expected, &other_cert), Err(E::CertificateMismatch));
    }
}
