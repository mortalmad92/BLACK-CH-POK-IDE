//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-REVIEW-WAL; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded append-only signed review journal, sync before ledger commit.
//! INVARIANT: no append after an uncertain write; exact externally trusted head.
//! BOUNDARY: trusted exclusive pre-opened file, independent anchor and private
//! directory; not live consensus, host lease or power-loss certification.
//! HANDOFF: docs/blackchpok_handoff.md

use std::{fs::File, io::{self, Read, Seek, SeekFrom, Write}};
use aws_lc_rs::digest::{digest, SHA384};
use blackchpok_chain_core::{
    BlackChpokAccountId, BlackChpokExecutionReceipt, BlackChpokLedger,
    BlackChpokLedgerError, BlackChpokLedgerLimits, BlackChpokNetworkId,
    blackchpok_chain_admission::{BlackChpokAdmissionError, BlackChpokReviewAdmission,
        BLACKCHPOK_ML_DSA_PUBLIC_BYTES, BLACKCHPOK_SIGNED_REVIEW_MAX_BYTES},
};
use crate::blackchpok_chain_crypto::BlackChpokMldsa65Verifier;

pub const BLACKCHPOK_WAL_DOMAIN: &[u8] = b"BLACKCHPOK:CHAIN:REVIEW-WAL:v1\0";
pub const BLACKCHPOK_WAL_MAX_RECORDS: u64 = 4096;
pub const BLACKCHPOK_WAL_MAX_SEGMENTS: usize = 64;
pub const BLACKCHPOK_WAL_DIGEST_BYTES: usize = 48;
const BLACKCHPOK_WAL_HEADER_BYTES: usize = BLACKCHPOK_WAL_DOMAIN.len() + 32 + 8 + 48 + 2;
pub const BLACKCHPOK_WAL_MAX_BYTES: u64 = BLACKCHPOK_WAL_MAX_RECORDS *
    (BLACKCHPOK_WAL_HEADER_BYTES + BLACKCHPOK_SIGNED_REVIEW_MAX_BYTES + BLACKCHPOK_WAL_DIGEST_BYTES) as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokWalHead {
    pub sequence: u64,
    pub digest: [u8; BLACKCHPOK_WAL_DIGEST_BYTES],
}
impl BlackChpokWalHead {
    pub const fn blackchpok_empty() -> Self { Self { sequence: 0, digest: [0;48] } }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokWalError {
    InvalidFile,
    Capacity,
    Framing,
    Scope,
    HeadMismatch,
    DigestMismatch,
    Changed,
    Admission(BlackChpokAdmissionError),
    Audit(BlackChpokLedgerError),
    Io(io::ErrorKind),
    Uncertain(io::ErrorKind),
    Poisoned,
    RotationRequired,
    InvalidSegments,
    PrefixMismatch,
}

pub struct BlackChpokReviewWal {
    file: File,
    admission: BlackChpokReviewAdmission<BlackChpokMldsa65Verifier>,
    network: BlackChpokNetworkId,
    head: BlackChpokWalHead,
    length: u64,
    segment_start: u64,
    segment_limit: u64,
    segment_count: usize,
    poisoned: bool,
}

fn blackchpok_digest(bytes: &[u8]) -> [u8; BLACKCHPOK_WAL_DIGEST_BYTES] {
    let mut result = [0; BLACKCHPOK_WAL_DIGEST_BYTES];
    result.copy_from_slice(digest(&SHA384, bytes).as_ref());
    result
}

fn blackchpok_record(network: BlackChpokNetworkId, previous: BlackChpokWalHead, envelope: &[u8])
    -> Result<(Vec<u8>, BlackChpokWalHead), BlackChpokWalError> {
    use BlackChpokWalError as E;
    if previous.sequence >= BLACKCHPOK_WAL_MAX_RECORDS { return Err(E::Capacity); }
    if envelope.is_empty() || envelope.len() > BLACKCHPOK_SIGNED_REVIEW_MAX_BYTES { return Err(E::Framing); }
    let sequence = previous.sequence + 1;
    let mut bytes = Vec::with_capacity(BLACKCHPOK_WAL_HEADER_BYTES + envelope.len() + BLACKCHPOK_WAL_DIGEST_BYTES);
    bytes.extend_from_slice(BLACKCHPOK_WAL_DOMAIN);
    bytes.extend_from_slice(&network);
    bytes.extend_from_slice(&sequence.to_be_bytes());
    bytes.extend_from_slice(&previous.digest);
    bytes.extend_from_slice(&(envelope.len() as u16).to_be_bytes());
    bytes.extend_from_slice(envelope);
    let digest = blackchpok_digest(&bytes);
    bytes.extend_from_slice(&digest);
    Ok((bytes, BlackChpokWalHead { sequence, digest }))
}

fn blackchpok_read(file: &mut File, bytes: &mut [u8]) -> Result<(), BlackChpokWalError> {
    file.read_exact(bytes).map_err(|e| if e.kind() == io::ErrorKind::UnexpectedEof {
        BlackChpokWalError::Framing
    } else { BlackChpokWalError::Io(e.kind()) })
}

// Replay one explicitly selected segment into a private candidate. The
// final external anchor authenticates the complete ordered record chain,
// not the physical file partition. No candidate escapes on failure.
fn blackchpok_replay_segment(
    file: &mut File,
    admission: &mut BlackChpokReviewAdmission<BlackChpokMldsa65Verifier>,
    network: BlackChpokNetworkId, start: BlackChpokWalHead, end_sequence: u64,
    prefix: Option<BlackChpokWalHead>,
) -> Result<(BlackChpokWalHead, u64), BlackChpokWalError> {
    use BlackChpokWalError as E;
    let metadata = file.metadata().map_err(|e| E::Io(e.kind()))?;
    if !metadata.is_file() { return Err(E::InvalidFile); }
    let length = metadata.len();
    if length > BLACKCHPOK_WAL_MAX_BYTES { return Err(E::Capacity); }
    file.seek(SeekFrom::Start(0)).map_err(|e| E::Io(e.kind()))?;
    let mut head = start;
    let mut consumed = 0u64;
    for _ in start.sequence..end_sequence {
        let mut header = [0u8; BLACKCHPOK_WAL_HEADER_BYTES];
        blackchpok_read(file, &mut header)?;
        let offset = BLACKCHPOK_WAL_DOMAIN.len();
        if &header[..offset] != BLACKCHPOK_WAL_DOMAIN { return Err(E::Framing); }
        if &header[offset..offset+32] != network.as_slice() { return Err(E::Scope); }
        let sequence = u64::from_be_bytes(header[offset+32..offset+40].try_into().map_err(|_| E::Framing)?);
        if sequence != head.sequence + 1 || &header[offset+40..offset+88] != head.digest.as_slice() {
            return Err(E::HeadMismatch);
        }
        let n = u16::from_be_bytes(header[offset+88..offset+90].try_into().map_err(|_| E::Framing)?) as usize;
        if n == 0 || n > BLACKCHPOK_SIGNED_REVIEW_MAX_BYTES { return Err(E::Framing); }
        let record_len = (BLACKCHPOK_WAL_HEADER_BYTES + n + BLACKCHPOK_WAL_DIGEST_BYTES) as u64;
        consumed = consumed.checked_add(record_len).ok_or(E::Capacity)?;
        if consumed > length { return Err(E::Framing); }
        let mut bytes = Vec::with_capacity(BLACKCHPOK_WAL_HEADER_BYTES + n);
        bytes.extend_from_slice(&header);
        bytes.resize(BLACKCHPOK_WAL_HEADER_BYTES + n, 0);
        blackchpok_read(file, &mut bytes[BLACKCHPOK_WAL_HEADER_BYTES..])?;
        let mut stored = [0u8; BLACKCHPOK_WAL_DIGEST_BYTES];
        blackchpok_read(file, &mut stored)?;
        if blackchpok_digest(&bytes) != stored { return Err(E::DigestMismatch); }
        admission.blackchpok_submit(&bytes[BLACKCHPOK_WAL_HEADER_BYTES..]).map_err(E::Admission)?;
        head = BlackChpokWalHead { sequence, digest: stored };
        if let Some(prefix) = prefix {
            if sequence == prefix.sequence && head != prefix { return Err(E::PrefixMismatch); }
        }
    }
    if head.sequence != end_sequence || consumed != length { return Err(E::HeadMismatch); }
    let mut extra = [0u8;1];
    if file.read(&mut extra).map_err(|e| E::Io(e.kind()))? != 0
        || file.metadata().map_err(|e| E::Io(e.kind()))?.len() != length { return Err(E::Changed); }
    Ok((head, length))
}

impl BlackChpokReviewWal {
    /// Caller owns a trusted, exclusive, regular file opened for reading and
    /// writing, with no concurrent handles or untrusted path/ACL races.
    /// The expected exact head, config and pins must be independently
    /// authenticated. An empty head is valid only for explicitly authorized
    /// empty review history; never use it as an automatic recovery fallback.
    /// Reads never truncate, repair, select another file or adopt a tail.
    pub fn blackchpok_open(file: File, network: BlackChpokNetworkId, decimals: u8,
        limits: BlackChpokLedgerLimits,
        pins: &[(BlackChpokAccountId, [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES])],
        expected: BlackChpokWalHead) -> Result<Self, BlackChpokWalError> {
        Self::blackchpok_open_segments(vec![(file, expected.sequence)], network, decimals,
            limits, pins, expected, BLACKCHPOK_WAL_MAX_RECORDS)
    }

    /// Replay all explicitly supplied, ordered segments from genesis.
    /// Each tuple gives a file and its inclusive final global sequence;
    /// only the last (active) segment may contain zero records.
    /// The complete exact head must come from independent trusted authority.
    /// Segment boundaries are layout hints, not authorization. The host
    /// supplies protected distinct files, exclusive ownership, and retains
    /// all sealed files. No filesystem discovery or automatic fallback.
    /// Total records remain bounded by the original review limit.
    pub fn blackchpok_open_segments(
        segments: Vec<(File, u64)>, network: BlackChpokNetworkId, decimals: u8,
        limits: BlackChpokLedgerLimits,
        pins: &[(BlackChpokAccountId, [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES])],
        expected: BlackChpokWalHead, segment_limit: u64,
    ) -> Result<Self, BlackChpokWalError> {
        Self::blackchpok_open_segments_extending(segments, network, decimals, limits,
            pins, expected, segment_limit, None)
    }

    /// Internal shared replay gate. In addition to the exact final head,
    /// check an independently accepted historical head at its sequence.
    /// This proves logical prefix continuity, not durable external freshness.
    pub(crate) fn blackchpok_open_segments_extending(
        segments: Vec<(File, u64)>, network: BlackChpokNetworkId, decimals: u8,
        limits: BlackChpokLedgerLimits,
        pins: &[(BlackChpokAccountId, [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES])],
        expected: BlackChpokWalHead, segment_limit: u64,
        prefix: Option<BlackChpokWalHead>,
    ) -> Result<Self, BlackChpokWalError> {
        use BlackChpokWalError as E;
        if let Some(prefix) = prefix {
            if prefix.sequence > expected.sequence
                || (prefix.sequence == 0 && prefix != BlackChpokWalHead::blackchpok_empty()) {
                return Err(E::PrefixMismatch);
            }
        }
        if expected.sequence > BLACKCHPOK_WAL_MAX_RECORDS
            || segment_limit == 0 || segment_limit > BLACKCHPOK_WAL_MAX_RECORDS
            || segments.len() > BLACKCHPOK_WAL_MAX_SEGMENTS { return Err(E::Capacity); }
        let count = segments.len();
        if count == 0 { return Err(E::InvalidSegments); }
        let mut previous = 0u64;
        for (index, (_, end)) in segments.iter().enumerate() {
            let records = end.checked_sub(previous).ok_or(E::InvalidSegments)?;
            if *end > expected.sequence || records > segment_limit
                || (records == 0 && index + 1 != count) { return Err(E::InvalidSegments); }
            previous = *end;
        }
        if previous != expected.sequence { return Err(E::HeadMismatch); }
        let mut admission = BlackChpokReviewAdmission::blackchpok_new(
            network, decimals, limits, pins, BlackChpokMldsa65Verifier).map_err(E::Admission)?;
        let mut head = BlackChpokWalHead::blackchpok_empty();
        let mut segments = segments.into_iter();
        let mut total_bytes = 0u64;
        // Release historical handles after verification; retain only the active file.
        for index in 0..count {
            let (mut file, end) = segments.next().ok_or(E::InvalidSegments)?;
            let segment_start = head.sequence;
            let (next, length) = blackchpok_replay_segment(&mut file, &mut admission, network, head, end, prefix)?;
            total_bytes = total_bytes.checked_add(length).ok_or(E::Capacity)?;
            if total_bytes > BLACKCHPOK_WAL_MAX_BYTES { return Err(E::Capacity); }
            head = next;
            if index + 1 == count {
                if head != expected { return Err(E::HeadMismatch); }
                admission.blackchpok_ledger().blackchpok_audit().map_err(E::Audit)?;
                return Ok(Self { file, admission, network, head, length, segment_start,
                    segment_limit, segment_count: count, poisoned: false });
            }
        }
        Err(E::InvalidSegments)
    }

    /// Select a newly provisioned, empty regular file for subsequent records.
    /// The host must create it exclusively, protect its path and persist the
    /// ordered file list/directory entry independently. This does not create,
    /// rename, delete or rewrite any file, nor authenticate a new head.
    /// No empty sealed segment; an uncertain sync poisons this WAL.
    pub fn blackchpok_rotate(&mut self, next: File) -> Result<(), BlackChpokWalError> {
        use BlackChpokWalError as E;
        self.blackchpok_head()?;
        if self.segment_count >= BLACKCHPOK_WAL_MAX_SEGMENTS
            || self.head.sequence >= BLACKCHPOK_WAL_MAX_RECORDS { return Err(E::Capacity); }
        if self.head.sequence == self.segment_start { return Err(E::InvalidSegments); }
        let metadata = next.metadata().map_err(|e| E::Io(e.kind()))?;
        if !metadata.is_file() || metadata.len() != 0 { return Err(E::InvalidFile); }
        let result = (|| {
            if self.file.metadata().map_err(|e| E::Io(e.kind()))?.len() != self.length {
                return Err(E::Changed);
            }
            self.file.sync_all().map_err(|e| E::Uncertain(e.kind()))?;
            next.sync_all().map_err(|e| E::Uncertain(e.kind()))?;
            if self.file.metadata().map_err(|e| E::Uncertain(e.kind()))?.len() != self.length
                || next.metadata().map_err(|e| E::Uncertain(e.kind()))?.len() != 0 {
                return Err(E::Changed);
            }
            Ok(())
        })();
        if let Err(error) = result { self.poisoned = true; return Err(error); }
        self.file = next;
        self.segment_start = self.head.sequence;
        self.segment_count += 1;
        self.length = 0;
        Ok(())
    }

    pub fn blackchpok_head(&self) -> Result<BlackChpokWalHead, BlackChpokWalError> {
        if self.poisoned { Err(BlackChpokWalError::Poisoned) } else { Ok(self.head) }
    }

    pub fn blackchpok_ledger(&self) -> Result<&BlackChpokLedger, BlackChpokWalError> {
        self.blackchpok_head()?;
        Ok(self.admission.blackchpok_ledger())
    }

    /// Append only a valid signed operation. Accounting is prepared once;
    /// the trusted hook writes and syncs the record before in-memory commit.
    /// Any hook error poisons this instance, including a detected length
    /// change. No blind retry, truncation or implicit latest-head selection.
    /// File sync is OS-level evidence; directory creation and independent
    /// durable head publication are the caller's responsibility.
    pub fn blackchpok_append(&mut self, envelope: &[u8])
        -> Result<BlackChpokExecutionReceipt, BlackChpokWalError> {
        use BlackChpokWalError as E;
        self.blackchpok_head()?;
        if self.head.sequence >= BLACKCHPOK_WAL_MAX_RECORDS { return Err(E::Capacity); }
        if self.head.sequence - self.segment_start >= self.segment_limit {
            return Err(E::RotationRequired);
        }
        let (record, next) = blackchpok_record(self.network, self.head, envelope)?;
        let previous_len = self.length;
        let new_len = previous_len.checked_add(record.len() as u64).ok_or(E::Capacity)?;
        if new_len > BLACKCHPOK_WAL_MAX_BYTES { return Err(E::Capacity); }
        let file = &mut self.file;
        let result = self.admission.blackchpok_submit_after(envelope, || {
            if file.metadata().map_err(|e| E::Io(e.kind()))?.len() != previous_len
                || file.seek(SeekFrom::End(0)).map_err(|e| E::Io(e.kind()))? != previous_len {
                return Err(E::Changed);
            }
            file.write_all(&record).map_err(|e| E::Uncertain(e.kind()))?;
            file.sync_all().map_err(|e| E::Uncertain(e.kind()))?;
            if file.metadata().map_err(|e| E::Uncertain(e.kind()))?.len() != new_len {
                return Err(E::Changed);
            }
            Ok(())
        });
        match result {
            Err(error) => Err(E::Admission(error)),
            Ok(Err(error)) => { self.poisoned = true; Err(error) }
            Ok(Ok(receipt)) => {
                self.head = next;
                self.length = new_len;
                Ok(receipt)
            }
        }
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use std::{fs::{self, OpenOptions}, path::PathBuf, sync::atomic::{AtomicUsize, Ordering}};
    use crate::blackchpok_tests::{blackchpok_key, blackchpok_public, blackchpok_sign};
    use blackchpok_chain_core::{BlackChpokAssetId, BlackChpokExecutionRequest, BlackChpokOperation,
        BlackChpokSupplyPolicy, blackchpok_chain_admission::{blackchpok_review_message, blackchpok_review_envelope}};
    static BLACKCHPOK_SEQ: AtomicUsize = AtomicUsize::new(0);
    const BLACKCHPOK_NET: [u8;32] = [9;32];
    const BLACKCHPOK_ACTOR: [u8;32] = [1;32];
    const BLACKCHPOK_RECIPIENT: [u8;32] = [2;32];
    const BLACKCHPOK_LIMITS: BlackChpokLedgerLimits = BlackChpokLedgerLimits { assets: 4, balances: 4, actors: 2 };
    type BlackChpokPin = (BlackChpokAccountId, [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES]);
    struct BlackChpokTestDir(PathBuf);
    impl BlackChpokTestDir {
        fn blackchpok_new() -> Self {
            let base = std::env::temp_dir().canonicalize().unwrap();
            for _ in 0..128 {
                let n = BLACKCHPOK_SEQ.fetch_add(1, Ordering::Relaxed);
                let p = base.join(format!("blackchpok_wal_test_{}_{n}", std::process::id()));
                let mut builder = fs::DirBuilder::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    builder.mode(0o700);
                }
                match builder.create(&p) {
                    Ok(()) => return Self(p),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(e) => panic!("synthetic WAL directory: {e}"),
                }
            }
            panic!("synthetic WAL directory exhausted")
        }
        fn blackchpok_file(&self) -> PathBuf { self.0.join("blackchpok_test.wal") }
    }
    impl Drop for BlackChpokTestDir {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }
    fn blackchpok_fixture() -> ([Vec<u8>;2], [BlackChpokPin;1]) {
        let key = blackchpok_key();
        let requests = [
            BlackChpokExecutionRequest { network: BLACKCHPOK_NET, actor: BLACKCHPOK_ACTOR, nonce: 0,
                operation: BlackChpokOperation::CreateAsset { symbol: "TEST".into(), decimals: 2,
                    initial: 100, policy: BlackChpokSupplyPolicy::Fixed }},
            BlackChpokExecutionRequest { network: BLACKCHPOK_NET, actor: BLACKCHPOK_ACTOR, nonce: 1,
                operation: BlackChpokOperation::Transfer {
                    asset: BlackChpokAssetId::Issued { creator: BLACKCHPOK_ACTOR, nonce: 0 },
                    recipient: BLACKCHPOK_RECIPIENT, amount: 30 }},
        ];
        let frames = requests.each_ref().map(|request| {
            let sig = blackchpok_sign(&key, &blackchpok_review_message(request).unwrap());
            blackchpok_review_envelope(request, &sig).unwrap()
        });
        (frames, [(BLACKCHPOK_ACTOR, blackchpok_public(&key))])
    }
    fn blackchpok_open(file: File, pins: &[BlackChpokPin], head: BlackChpokWalHead)
        -> Result<BlackChpokReviewWal, BlackChpokWalError> {
        BlackChpokReviewWal::blackchpok_open(file, BLACKCHPOK_NET, 8, BLACKCHPOK_LIMITS, pins, head)
    }
    fn blackchpok_create(root: &BlackChpokTestDir) -> File {
        OpenOptions::new().read(true).write(true).create_new(true).open(root.blackchpok_file()).unwrap()
    }

    #[test]
    fn blackchpok_signed_append_and_restart() {
        let root = BlackChpokTestDir::blackchpok_new();
        let (frames, pins) = blackchpok_fixture();
        let mut wal = blackchpok_open(blackchpok_create(&root), &pins, BlackChpokWalHead::blackchpok_empty()).unwrap();
        wal.blackchpok_append(&frames[0]).unwrap();
        let first = wal.blackchpok_head().unwrap();
        wal.blackchpok_append(&frames[1]).unwrap();
        let head = wal.blackchpok_head().unwrap();
        assert_eq!(head.sequence, 2);
        assert_ne!(first.digest, head.digest);
        let len = fs::metadata(root.blackchpok_file()).unwrap().len();
        drop(wal);
        let mut wal = blackchpok_open(OpenOptions::new().read(true).write(true).open(root.blackchpok_file()).unwrap(), &pins, head).unwrap();
        let asset = BlackChpokAssetId::Issued { creator: BLACKCHPOK_ACTOR, nonce: 0 };
        assert_eq!(wal.blackchpok_ledger().unwrap().blackchpok_balance(asset, BLACKCHPOK_ACTOR), 70);
        assert_eq!(wal.blackchpok_ledger().unwrap().blackchpok_balance(asset, BLACKCHPOK_RECIPIENT), 30);
        assert!(matches!(wal.blackchpok_append(&frames[1]), Err(BlackChpokWalError::Admission(_))));
        assert_eq!(wal.blackchpok_head().unwrap(), head);
        assert_eq!(fs::metadata(root.blackchpok_file()).unwrap().len(), len);
    }

    #[test]
    fn blackchpok_invalid_signature_and_nonce_never_write() {
        let root = BlackChpokTestDir::blackchpok_new();
        let (frames, pins) = blackchpok_fixture();
        let mut wal = blackchpok_open(blackchpok_create(&root), &pins, BlackChpokWalHead::blackchpok_empty()).unwrap();
        let mut bad = frames[0].clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(matches!(wal.blackchpok_append(&bad), Err(BlackChpokWalError::Admission(_))));
        assert!(matches!(wal.blackchpok_append(&frames[1]), Err(BlackChpokWalError::Admission(_))));
        assert_eq!(wal.blackchpok_head().unwrap(), BlackChpokWalHead::blackchpok_empty());
        assert_eq!(fs::metadata(root.blackchpok_file()).unwrap().len(), 0);
        wal.blackchpok_append(&frames[0]).unwrap();
    }

    #[test]
    fn blackchpok_tampered_truncated_and_unexpected_tail_refused() {
        let root = BlackChpokTestDir::blackchpok_new();
        let (frames, pins) = blackchpok_fixture();
        let mut wal = blackchpok_open(blackchpok_create(&root), &pins, BlackChpokWalHead::blackchpok_empty()).unwrap();
        wal.blackchpok_append(&frames[0]).unwrap();
        let first = wal.blackchpok_head().unwrap();
        wal.blackchpok_append(&frames[1]).unwrap();
        let expected = wal.blackchpok_head().unwrap();
        drop(wal);
        let path = root.blackchpok_file();
        let original = fs::read(&path).unwrap();
        assert!(matches!(blackchpok_open(File::open(&path).unwrap(), &pins, first), Err(BlackChpokWalError::HeadMismatch)));
        let mut tampered = original.clone();
        *tampered.last_mut().unwrap() ^= 1;
        fs::write(&path, &tampered).unwrap();
        assert!(matches!(blackchpok_open(File::open(&path).unwrap(), &pins, expected), Err(BlackChpokWalError::DigestMismatch)));
        assert_eq!(fs::read(&path).unwrap(), tampered);
        fs::write(&path, &original[..original.len()-1]).unwrap();
        assert!(matches!(blackchpok_open(File::open(&path).unwrap(), &pins, expected), Err(BlackChpokWalError::Framing)));
        assert_eq!(fs::metadata(&path).unwrap().len(), (original.len()-1) as u64);
    }

    #[test]
    fn blackchpok_read_only_write_failure_poisoned_without_commit() {
        let root = BlackChpokTestDir::blackchpok_new();
        let (frames, pins) = blackchpok_fixture();
        drop(blackchpok_create(&root));
        let mut wal = blackchpok_open(File::open(root.blackchpok_file()).unwrap(), &pins, BlackChpokWalHead::blackchpok_empty()).unwrap();
        assert!(matches!(wal.blackchpok_append(&frames[0]), Err(BlackChpokWalError::Uncertain(_))));
        assert!(matches!(wal.blackchpok_ledger(), Err(BlackChpokWalError::Poisoned)));
        assert_eq!(wal.blackchpok_head(), Err(BlackChpokWalError::Poisoned));
        assert_eq!(wal.blackchpok_append(&frames[0]), Err(BlackChpokWalError::Poisoned));
        assert_eq!(fs::metadata(root.blackchpok_file()).unwrap().len(), 0);
    }

    #[test]
    fn blackchpok_exact_anchor_and_record_limit() {
        let root = BlackChpokTestDir::blackchpok_new();
        let (_, pins) = blackchpok_fixture();
        let file = blackchpok_create(&root);
        let wrong = BlackChpokWalHead { sequence: 0, digest: [1;48] };
        assert!(matches!(blackchpok_open(file, &pins, wrong), Err(BlackChpokWalError::HeadMismatch)));
        let excessive = BlackChpokWalHead { sequence: BLACKCHPOK_WAL_MAX_RECORDS + 1, digest: [0;48] };
        assert!(matches!(blackchpok_open(File::open(root.blackchpok_file()).unwrap(), &pins, excessive), Err(BlackChpokWalError::Capacity)));
        assert!(matches!(blackchpok_record(BLACKCHPOK_NET,
            BlackChpokWalHead { sequence: BLACKCHPOK_WAL_MAX_RECORDS, digest: [0;48] }, b"x"),
            Err(BlackChpokWalError::Capacity)));
    }

    fn blackchpok_next_file(root: &BlackChpokTestDir) -> File {
        OpenOptions::new().read(true).write(true).create_new(true)
            .open(root.0.join("blackchpok_next.wal")).unwrap()
    }

    #[test]
    fn blackchpok_rotation_preserves_global_head_and_accounting() {
        let root = BlackChpokTestDir::blackchpok_new();
        let (frames, pins) = blackchpok_fixture();
        let mut wal = BlackChpokReviewWal::blackchpok_open_segments(
            vec![(blackchpok_create(&root), 0)], BLACKCHPOK_NET, 8, BLACKCHPOK_LIMITS,
            &pins, BlackChpokWalHead::blackchpok_empty(), 1).unwrap();
        wal.blackchpok_append(&frames[0]).unwrap();
        let first = wal.blackchpok_head().unwrap();
        let sealed = fs::read(root.blackchpok_file()).unwrap();
        assert_eq!(wal.blackchpok_append(&frames[1]), Err(BlackChpokWalError::RotationRequired));
        assert_eq!(wal.blackchpok_head().unwrap(), first);
        wal.blackchpok_rotate(blackchpok_next_file(&root)).unwrap();
        assert_eq!(wal.blackchpok_head().unwrap(), first);
        // Recover the explicitly selected empty active segment after rotation.
        drop(wal);
        let next = root.0.join("blackchpok_next.wal");
        let mut wal = BlackChpokReviewWal::blackchpok_open_segments(
            vec![(File::open(root.blackchpok_file()).unwrap(), 1),
                (OpenOptions::new().read(true).write(true).open(&next).unwrap(), 1)],
            BLACKCHPOK_NET, 8, BLACKCHPOK_LIMITS, &pins, first, 1).unwrap();
        wal.blackchpok_append(&frames[1]).unwrap();
        let head = wal.blackchpok_head().unwrap();
        assert_eq!(head.sequence, 2);
        assert_eq!(fs::read(root.blackchpok_file()).unwrap(), sealed);
        // Physical partition must not alter the canonical record chain.
        let (expected_bytes, expected_head) = blackchpok_record(BLACKCHPOK_NET, first, &frames[1]).unwrap();
        assert_eq!(head, expected_head);
        assert_eq!(fs::read(&next).unwrap(), expected_bytes);
        drop(wal);
        let restored = BlackChpokReviewWal::blackchpok_open_segments(
            vec![(File::open(root.blackchpok_file()).unwrap(), 1), (File::open(&next).unwrap(), 2)],
            BLACKCHPOK_NET, 8, BLACKCHPOK_LIMITS, &pins, head, 1).unwrap();
        let asset = BlackChpokAssetId::Issued { creator: BLACKCHPOK_ACTOR, nonce: 0 };
        assert_eq!(restored.blackchpok_ledger().unwrap().blackchpok_balance(asset, BLACKCHPOK_ACTOR), 70);
        assert_eq!(restored.blackchpok_ledger().unwrap().blackchpok_balance(asset, BLACKCHPOK_RECIPIENT), 30);
        assert_eq!(restored.blackchpok_ledger().unwrap().blackchpok_next_nonce(BLACKCHPOK_ACTOR), 2);
    }

    #[test]
    fn blackchpok_missing_reordered_duplicate_and_tampered_segments_refused() {
        let root = BlackChpokTestDir::blackchpok_new();
        let (frames, pins) = blackchpok_fixture();
        let mut wal = blackchpok_open(blackchpok_create(&root), &pins, BlackChpokWalHead::blackchpok_empty()).unwrap();
        wal.blackchpok_append(&frames[0]).unwrap();
        wal.blackchpok_rotate(blackchpok_next_file(&root)).unwrap();
        wal.blackchpok_append(&frames[1]).unwrap();
        let head = wal.blackchpok_head().unwrap();
        drop(wal);
        let first = root.blackchpok_file();
        let second = root.0.join("blackchpok_next.wal");
        let open = |paths: &[(&std::path::Path, u64)]| {
            BlackChpokReviewWal::blackchpok_open_segments(
                paths.iter().map(|(path, end)| (File::open(path).unwrap(), *end)).collect(),
                BLACKCHPOK_NET, 8, BLACKCHPOK_LIMITS, &pins, head, 2)
        };
        assert!(open(&[(&second, 2)]).is_err());
        assert!(open(&[(&first, 1)]).is_err());
        assert!(open(&[(&second, 1), (&first, 2)]).is_err());
        assert!(open(&[(&first, 1), (&first, 2)]).is_err());
        assert!(matches!(open(&[(&first, 1), (&second, 0)]), Err(BlackChpokWalError::InvalidSegments)));
        let mut changed = fs::read(&first).unwrap();
        *changed.last_mut().unwrap() ^= 1;
        fs::write(&first, &changed).unwrap();
        assert!(matches!(open(&[(&first, 1), (&second, 2)]), Err(BlackChpokWalError::DigestMismatch)));
        assert_eq!(fs::read(&first).unwrap(), changed);
    }

    #[test]
    fn blackchpok_rotation_rejects_nonempty_target_and_empty_sealed_segment() {
        let root = BlackChpokTestDir::blackchpok_new();
        let (frames, pins) = blackchpok_fixture();
        let mut wal = blackchpok_open(blackchpok_create(&root), &pins, BlackChpokWalHead::blackchpok_empty()).unwrap();
        let next = root.0.join("blackchpok_next.wal");
        assert_eq!(wal.blackchpok_rotate(blackchpok_next_file(&root)), Err(BlackChpokWalError::InvalidSegments));
        wal.blackchpok_append(&frames[0]).unwrap();
        fs::write(&next, b"preserve").unwrap();
        let head = wal.blackchpok_head().unwrap();
        assert_eq!(wal.blackchpok_rotate(OpenOptions::new().read(true).write(true).open(&next).unwrap()),
            Err(BlackChpokWalError::InvalidFile));
        assert_eq!(wal.blackchpok_head().unwrap(), head);
        assert_eq!(fs::read(&next).unwrap(), b"preserve");
        wal.blackchpok_append(&frames[1]).unwrap();
    }

    #[test]
    fn blackchpok_rotation_limits_and_uncertain_source_change() {
        let root = BlackChpokTestDir::blackchpok_new();
        let (frames, pins) = blackchpok_fixture();
        let mut wal = blackchpok_open(blackchpok_create(&root), &pins, BlackChpokWalHead::blackchpok_empty()).unwrap();
        wal.blackchpok_append(&frames[0]).unwrap();
        let path = root.0.join("blackchpok_next.wal");
        // Exercise boundary without writing 64 synthetic segments.
        wal.segment_count = BLACKCHPOK_WAL_MAX_SEGMENTS;
        assert_eq!(wal.blackchpok_rotate(blackchpok_next_file(&root)), Err(BlackChpokWalError::Capacity));
        wal.segment_count = 1;
        let mut writer = OpenOptions::new().append(true).open(root.blackchpok_file()).unwrap();
        writer.write_all(b"unexpected").unwrap();
        drop(writer);
        assert_eq!(wal.blackchpok_rotate(OpenOptions::new().read(true).write(true).open(&path).unwrap()),
            Err(BlackChpokWalError::Changed));
        assert_eq!(wal.blackchpok_head(), Err(BlackChpokWalError::Poisoned));
        assert_eq!(wal.blackchpok_append(&frames[1]), Err(BlackChpokWalError::Poisoned));
        assert_eq!(fs::metadata(&path).unwrap().len(), 0);
    }
}
