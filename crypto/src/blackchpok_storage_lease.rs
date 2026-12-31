//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-STORAGE-LEASE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: exclusive cooperating review storage ownership and leased inventory recovery.
//! INVARIANT: marker never unlinked/truncated; WAL cannot outlive its borrowed lease.
//! BOUNDARY: trusted local filesystem, protected ancestors and Windows ACLs;
//! advisory locks do not protect against malicious same-user or administrator writes.
//! HANDOFF: docs/blackchpok_handoff.md

use std::{fs::{self, File, Metadata, OpenOptions}, io, path::{Path, PathBuf}};
use blackchpok_chain_core::{BlackChpokLedger, BlackChpokExecutionReceipt,
    blackchpok_checkpoint_store::BlackChpokCheckpointSync};
use crate::{
    blackchpok_review_wal::{BlackChpokReviewWal, BlackChpokWalError, BlackChpokWalHead},
    blackchpok_wal_anchor::BlackChpokAnchorScope,
    blackchpok_wal_inventory::{blackchpok_save_inventory, blackchpok_restore_inventory,
        blackchpok_save_inventory_successor, blackchpok_restore_exact_inventory,
        BlackChpokInventoryError, BlackChpokInventoryIdentity},
};

const BLACKCHPOK_LEASE_NAME: &str = "blackchpok_storage.lock";

// Shared bounded enumeration of canonical create-only records under a lease.
fn blackchpok_candidate_count(root: &Path, maximum_count: u64) -> Result<u64, BlackChpokRevisionError> {
    use BlackChpokRevisionError as E;
    let mut count = 0u64;
    let mut maximum = 0u64;
    for entry in fs::read_dir(root).map_err(|e| E::Io(e.kind()))? {
        let entry = entry.map_err(|e| E::Io(e.kind()))?;
        let name = entry.file_name();
        let name = name.to_str().ok_or(E::Layout)?;
        if name == BLACKCHPOK_LEASE_NAME { continue; }
        let hex = name.strip_prefix("blackchpok_review_").and_then(|s| s.strip_suffix(".bin")).ok_or(E::Layout)?;
        if hex.len() != 16 { return Err(E::Layout); }
        let revision = u64::from_str_radix(hex, 16).map_err(|_| E::Layout)?;
        if revision == 0 || revision > maximum_count
            || format!("{revision:016x}") != hex { return Err(E::Layout); }
        count += 1;
        if count > maximum_count { return Err(E::Layout); }
        maximum = maximum.max(revision);
    }
    if count != maximum { return Err(E::Layout); }
    Ok(count)
}

#[path = "blackchpok_vote_lock.rs"]
pub mod blackchpok_vote_lock;

#[path = "blackchpok_round_store.rs"]
pub mod blackchpok_round_store;

#[path = "blackchpok_block_store.rs"]
pub mod blackchpok_block_store;

#[path = "blackchpok_consensus_recovery.rs"]
pub mod blackchpok_consensus_recovery;

#[path = "blackchpok_recovery_journal.rs"]
pub mod blackchpok_recovery_journal;

#[path = "blackchpok_recovery_freshness.rs"]
pub mod blackchpok_recovery_freshness;

#[path = "blackchpok_recovery_anchor_store.rs"]
pub mod blackchpok_recovery_anchor_store;

#[path = "blackchpok_phase_lock.rs"]
pub mod blackchpok_phase_lock;

#[path = "blackchpok_phase_block_store.rs"]
pub mod blackchpok_phase_block_store;

#[path = "blackchpok_owner_policy_store.rs"]
pub mod blackchpok_owner_policy_store;

#[path = "blackchpok_mesh_disclosure_store.rs"]
pub mod blackchpok_mesh_disclosure_store;

#[path = "blackchpok_mesh_result_store.rs"]
pub mod blackchpok_mesh_result_store;

#[path = "blackchpok_chunk_cache.rs"]
pub mod blackchpok_chunk_cache;

#[path = "blackchpok_device_manager.rs"]
pub mod blackchpok_device_manager;

#[allow(unsafe_code)]
#[path = "blackchpok_device_key_vault.rs"]
pub mod blackchpok_device_key_vault;

/// The Rustls ML-DSA signer uses the OS vault directly. This narrow crate
/// boundary exposes signatures only; seed material never leaves the vault.
pub(crate) fn blackchpok_sign_tls_message(
    root: &std::path::Path,
    expected: &[u8; crate::BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
    message: &[u8],
) -> std::io::Result<[u8; crate::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES]> {
    blackchpok_device_key_vault::blackchpok_sign_device(root, expected, message)
}

#[path = "blackchpok_adaptive_archive.rs"]
pub mod blackchpok_adaptive_archive;

#[path = "blackchpok_public_media.rs"]
mod blackchpok_public_media;


fn blackchpok_invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid private storage object")
}

fn blackchpok_link(info: &Metadata) -> bool {
    if info.file_type().is_symlink() { return true; }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if info.file_attributes() & 0x400 != 0 { return true; }
    }
    false
}

fn blackchpok_private(info: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        info.mode() & 0o077 == 0
    }
    #[cfg(not(unix))]
    {
        // Provisioning must establish private ACLs independently.
        let _ = info;
        true
    }
}

fn blackchpok_regular(info: &Metadata) -> io::Result<()> {
    if !info.is_file() || blackchpok_link(info) || !blackchpok_private(info) {
        return Err(blackchpok_invalid());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if info.nlink() != 1 { return Err(blackchpok_invalid()); }
    }
    Ok(())
}

fn blackchpok_same_file(before: &Metadata, after: &Metadata) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if before.dev() != after.dev() || before.ino() != after.ino() {
            return Err(blackchpok_invalid());
        }
    }
    #[cfg(not(unix))]
    let _ = (before, after);
    Ok(())
}

fn blackchpok_checked_root(root: &Path) -> io::Result<PathBuf> {
    if !root.is_absolute() { return Err(blackchpok_invalid()); }
    let info = fs::symlink_metadata(root)?;
    if !info.is_dir() || blackchpok_link(&info) || !blackchpok_private(&info) {
        return Err(blackchpok_invalid());
    }
    root.canonicalize()
}

/// Ordinary retained service admission is never implicit provisioning.
/// The subsequent exclusive lease validates the existing marker itself.
pub(crate) fn blackchpok_require_existing_root(root:&Path)->io::Result<PathBuf>{
    let root=blackchpok_checked_root(root)?;
    let marker=fs::symlink_metadata(root.join(BLACKCHPOK_LEASE_NAME))?;
    blackchpok_regular(&marker)?;
    if marker.len()!=0{return Err(blackchpok_invalid());}
    Ok(root)
}

fn blackchpok_options(write: bool) -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true).write(write);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // No sharing, including deletion; inspect reparse point itself.
        options.share_mode(0).custom_flags(0x00200000);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[path = "../../src/blackchpok_unix_lock.rs"]
mod blackchpok_unix_lock;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use blackchpok_unix_lock::{blackchpok_lock, blackchpok_unlock};

#[cfg(windows)]
fn blackchpok_lock(_file: &File) -> io::Result<()> {
    // Only called with an exclusive share-mode-zero File.
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn blackchpok_lock(_file: &File) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "native storage lease unavailable"))
}

/// Owns the permanent empty lock marker's live handle. Only one cooperating
/// writer per private directory on a supported local filesystem. No timeout,
/// stale PID, forced unlock, background poll, marker deletion or lock stealing.
pub struct BlackChpokStorageLease {
    root: PathBuf,
    _marker: File,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Drop for BlackChpokStorageLease {
    fn drop(&mut self) { blackchpok_unlock(&self._marker); }
}

/// Private WAL handle with an exclusive mutable borrow of its lease. No raw
/// File or WAL accessor escapes; drop the session before releasing the lease.
pub struct BlackChpokLeasedWal<'a> {
    wal: BlackChpokReviewWal,
    _lease: &'a mut BlackChpokStorageLease,
}

impl BlackChpokStorageLease {
    pub fn blackchpok_claim(root: &Path) -> io::Result<Self> {
        Self::blackchpok_claim_mode(root,true)
    }

    /// Ordinary reopen never creates a missing marker, even if a
    /// preceding existence check succeeded. Keep the same exclusive
    /// handle validation and platform lock as explicit provisioning.
    pub fn blackchpok_claim_existing(root:&Path)->io::Result<Self>{
        Self::blackchpok_claim_mode(root,false)
    }

    fn blackchpok_claim_mode(root:&Path,create:bool)->io::Result<Self>{
        if !cfg!(any(windows, target_os = "linux", target_os = "macos")) {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "native storage lease unavailable"));
        }
        let root = blackchpok_checked_root(root)?;
        let path = root.join(BLACKCHPOK_LEASE_NAME);
        let before = match fs::symlink_metadata(&path) {
            Ok(info) => { blackchpok_regular(&info)?; Some(info) }
            Err(error) if create&&error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        let mut options = blackchpok_options(true);
        // Never truncate. Concurrent cooperating first opens share one inode
        // on Unix; only the winner can acquire the nonblocking kernel lock.
        options.create(create);
        let marker = options.open(&path)?;
        blackchpok_lock(&marker)?;
        let info = marker.metadata()?;
        blackchpok_regular(&info)?;
        if info.len() != 0 { return Err(blackchpok_invalid()); }
        if let Some(before) = before {
            blackchpok_same_file(&before, &info)?;
        }
        #[cfg(unix)]
        {
            let after = fs::symlink_metadata(&path)?;
            blackchpok_regular(&after)?;
            blackchpok_same_file(&after, &info)?;
        }
        Ok(Self { root, _marker: marker })
    }

    fn blackchpok_segment_path(&self, id: u64) -> io::Result<PathBuf> {
        if id == 0 { return Err(blackchpok_invalid()); }
        Ok(self.root.join(format!("blackchpok_segment_{id:016x}.wal")))
    }

    fn blackchpok_open_segment(&self, id: u64, active: bool) -> io::Result<File> {
        let path = self.blackchpok_segment_path(id)?;
        let before = fs::symlink_metadata(&path)?;
        blackchpok_regular(&before)?;
        let file = blackchpok_options(active).open(&path)?;
        let info = file.metadata()?;
        blackchpok_regular(&info)?;
        blackchpok_same_file(&before, &info)?;
        if info.len() != before.len() { return Err(blackchpok_invalid()); }
        Ok(file)
    }

    // Reconciliation requires the exact already verified bytes. This
    // handle is opened without create or truncate and only used to read/sync.
    fn blackchpok_sync_inventory(&self, revision: u64, certificate: &[u8])
        -> Result<BlackChpokCheckpointSync, BlackChpokRevisionError> {
        use BlackChpokRevisionError as E;
        use std::io::Read;
        let path = self.root.join(format!("blackchpok_review_{revision:016x}.bin"));
        let before = fs::symlink_metadata(&path).map_err(|e| E::Io(e.kind()))?;
        blackchpok_regular(&before).map_err(|e| E::Io(e.kind()))?;
        let mut file = blackchpok_options(true).open(&path).map_err(|e| E::Io(e.kind()))?;
        let info = file.metadata().map_err(|e| E::Io(e.kind()))?;
        blackchpok_regular(&info).map_err(|e| E::Io(e.kind()))?;
        blackchpok_same_file(&before, &info).map_err(|e| E::Io(e.kind()))?;
        if info.len() != certificate.len() as u64 || before.len() != info.len() {
            return Err(E::Inventory(BlackChpokInventoryError::CertificateMismatch));
        }
        let mut actual = vec![0u8; certificate.len()];
        file.read_exact(&mut actual).map_err(|e| E::Io(e.kind()))?;
        let mut extra = [0u8; 1];
        if actual != certificate || file.read(&mut extra).map_err(|e| E::Io(e.kind()))? != 0 {
            return Err(E::Inventory(BlackChpokInventoryError::CertificateMismatch));
        }
        file.sync_all().map_err(|e| E::Io(e.kind()))?;
        #[cfg(unix)]
        {
            File::open(&self.root).and_then(|dir| dir.sync_all()).map_err(|e| E::Io(e.kind()))?;
            Ok(BlackChpokCheckpointSync::FileAndDirectorySynced)
        }
        #[cfg(not(unix))]
        Ok(BlackChpokCheckpointSync::FileSyncedOnly)
    }

    /// Save an already independently signed inventory candidate. All named
    /// segments must be present and pass full replay before any candidate write.
    /// Host must have synced segment data and supplied independent freshness.
    pub fn blackchpok_save(&mut self, scope: &BlackChpokAnchorScope<'_>, revision: u64,
        head: BlackChpokWalHead, certificate: &[u8])
        -> Result<BlackChpokCheckpointSync, BlackChpokInventoryError> {
        blackchpok_save_inventory(&self.root, scope, revision, head, certificate,
            |id, active| self.blackchpok_open_segment(id, active))
    }

    /// Validate and persist a consecutive candidate against an independent
    /// prior certificate identity, retaining the same exclusive host lease.
    /// The host must separately publish the accepted exact next identity.
    pub fn blackchpok_save_successor(&mut self, scope: &BlackChpokAnchorScope<'_>,
        previous: BlackChpokInventoryIdentity, next: BlackChpokInventoryIdentity, certificate: &[u8])
        -> Result<BlackChpokCheckpointSync, BlackChpokInventoryError> {
        blackchpok_save_inventory_successor(&self.root, scope, previous, next, certificate,
            |id, active| self.blackchpok_open_segment(id, active))
    }

    /// Recover the exact independently selected certificate and history.
    pub fn blackchpok_restore_exact(&mut self, scope: &BlackChpokAnchorScope<'_>,
        expected: BlackChpokInventoryIdentity)
        -> Result<BlackChpokLeasedWal<'_>, BlackChpokInventoryError> {
        let wal = blackchpok_restore_exact_inventory(&self.root, scope, expected,
            |id, active| self.blackchpok_open_segment(id, active))?;
        Ok(BlackChpokLeasedWal { wal, _lease: self })
    }

    /// Authenticate independently selected inventory, resolve only canonical
    /// numeric segment names, and keep the lease borrowed until WAL close.
    pub fn blackchpok_restore(&mut self, scope: &BlackChpokAnchorScope<'_>, revision: u64,
        head: BlackChpokWalHead) -> Result<BlackChpokLeasedWal<'_>, BlackChpokInventoryError> {
        let wal = blackchpok_restore_inventory(&self.root, scope, revision, head,
            |id, active| self.blackchpok_open_segment(id, active))?;
        Ok(BlackChpokLeasedWal { wal, _lease: self })
    }
}

impl BlackChpokLeasedWal<'_> {
    pub fn blackchpok_head(&self) -> Result<BlackChpokWalHead, BlackChpokWalError> {
        self.wal.blackchpok_head()
    }
    pub fn blackchpok_ledger(&self) -> Result<&BlackChpokLedger, BlackChpokWalError> {
        self.wal.blackchpok_ledger()
    }
    /// Candidate append only. The old certificate is NOT automatically
    /// updated; independent publication/reconciliation is still required.
    pub fn blackchpok_append(&mut self, envelope: &[u8])
        -> Result<BlackChpokExecutionReceipt, BlackChpokWalError> {
        self.wal.blackchpok_append(envelope)
    }
}

// BLACKCHPOK_AI: MODULE=BLACKCHPOK-REVISION-STORE; STATE=IMPLEMENTED_UNVERIFIED
// Independent trusted local acceptance storage, not a hardware monotonic
// counter. Its directory must be provisioned/protected by separate authority.

const BLACKCHPOK_ACCEPT_DOMAIN: &[u8] = b"BLACKCHPOK:CHAIN:REVIEW-ACCEPT:v1\0";
const BLACKCHPOK_ACCEPT_MAX: u64 = 4096 + 64;
const BLACKCHPOK_ID_BYTES: usize = 112;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokRevisionError {
    Io(io::ErrorKind),
    Storage(blackchpok_chain_core::blackchpok_checkpoint_store::BlackChpokCheckpointError),
    Inventory(BlackChpokInventoryError),
    Scope,
    Layout,
    FloorMismatch,
    Poisoned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokPublicationReceipt {
    pub identity: BlackChpokInventoryIdentity,
    pub segment_sync: BlackChpokCheckpointSync,
    pub inventory_sync: BlackChpokCheckpointSync,
    pub authority_sync: BlackChpokCheckpointSync,
}

/// Trusted local acceptance log. Exclusive lease spans its whole lifetime.
/// A compromised/rolled-back authority root cannot establish freshness;
/// the independently supplied floor is a minimum, not a global finality proof.
pub struct BlackChpokRevisionStore {
    lease: BlackChpokStorageLease,
    scope: [u8;48],
    accepted: Option<BlackChpokInventoryIdentity>,
    poisoned: bool,
}

fn blackchpok_accept_digest(bytes: &[u8]) -> [u8;48] {
    let mut output = [0;48];
    output.copy_from_slice(aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA384, bytes).as_ref());
    output
}

fn blackchpok_accept_scope(scope: &BlackChpokAnchorScope<'_>) -> Result<[u8;48], BlackChpokRevisionError> {
    let bytes = crate::blackchpok_wal_anchor::blackchpok_anchor_message(scope, BlackChpokWalHead::blackchpok_empty())
        .map_err(|_| BlackChpokRevisionError::Scope)?;
    Ok(blackchpok_accept_digest(&bytes))
}

fn blackchpok_encode_identity(bytes: &mut Vec<u8>, value: Option<BlackChpokInventoryIdentity>) {
    match value {
        None => bytes.extend_from_slice(&[0; BLACKCHPOK_ID_BYTES]),
        Some(id) => {
            bytes.extend_from_slice(&id.revision.to_be_bytes());
            bytes.extend_from_slice(&id.head.sequence.to_be_bytes());
            bytes.extend_from_slice(&id.head.digest);
            bytes.extend_from_slice(&id.certificate_digest);
        }
    }
}

fn blackchpok_accept_record(scope: &[u8;48], previous: Option<BlackChpokInventoryIdentity>,
    next: BlackChpokInventoryIdentity) -> Result<Vec<u8>, BlackChpokRevisionError> {
    use BlackChpokRevisionError as E;
    let expected = previous.map_or(Some(1), |id| id.revision.checked_add(1));
    if expected != Some(next.revision) || next.revision > BLACKCHPOK_ACCEPT_MAX
        || next.head.sequence > crate::blackchpok_review_wal::BLACKCHPOK_WAL_MAX_RECORDS
        || (next.head.sequence == 0) != (next.head.digest == [0;48])
        || next.certificate_digest == [0;48] {
        return Err(E::Layout);
    }
    if let Some(old) = previous {
        if next.head.sequence < old.head.sequence
            || (next.head.sequence == old.head.sequence && next.head != old.head) {
            return Err(E::Layout);
        }
    }
    let mut bytes = BLACKCHPOK_ACCEPT_DOMAIN.to_vec();
    bytes.extend_from_slice(scope);
    blackchpok_encode_identity(&mut bytes, previous);
    blackchpok_encode_identity(&mut bytes, Some(next));
    let checksum = blackchpok_accept_digest(&bytes);
    bytes.extend_from_slice(&checksum);
    Ok(bytes)
}

fn blackchpok_decode_accept(scope: &[u8;48], previous: Option<BlackChpokInventoryIdentity>,
    bytes: &[u8]) -> Result<BlackChpokInventoryIdentity, BlackChpokRevisionError> {
    use BlackChpokRevisionError as E;
    let offset = BLACKCHPOK_ACCEPT_DOMAIN.len() + 48 + BLACKCHPOK_ID_BYTES;
    if bytes.len() != offset + BLACKCHPOK_ID_BYTES + 48 { return Err(E::Layout); }
    let raw = &bytes[offset..offset+BLACKCHPOK_ID_BYTES];
    let next = BlackChpokInventoryIdentity {
        revision: u64::from_be_bytes(raw[..8].try_into().map_err(|_| E::Layout)?),
        head: BlackChpokWalHead {
            sequence: u64::from_be_bytes(raw[8..16].try_into().map_err(|_| E::Layout)?),
            digest: raw[16..64].try_into().map_err(|_| E::Layout)?,
        },
        certificate_digest: raw[64..112].try_into().map_err(|_| E::Layout)?,
    };
    if blackchpok_accept_record(scope, previous, next)?.as_slice() != bytes { return Err(E::Layout); }
    Ok(next)
}

// Private observation points shared by the real publication path and
// synthetic interruption tests. No public fault hook or environment switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlackChpokPublicationBoundary {
    BeforeSegmentSync,
    SegmentsSynced,
    InventorySynced,
    AuthoritySynced,
}

impl BlackChpokRevisionStore {
    /// Dedicated existing authority directory: only its permanent lease and
    /// canonical numbered acceptance records. None authorizes EMPTY genesis
    /// only; reopening nonempty history requires an independently trusted floor.
    /// Reject every gap, unknown entry, malformed record and floor mismatch.
    pub fn blackchpok_claim(root: &Path, scope: &BlackChpokAnchorScope<'_>,
        floor: Option<BlackChpokInventoryIdentity>) -> Result<Self, BlackChpokRevisionError> {
        use BlackChpokRevisionError as E;
        use blackchpok_chain_core::blackchpok_checkpoint_store::blackchpok_read_candidate;
        let scope = blackchpok_accept_scope(scope)?;
        let lease = BlackChpokStorageLease::blackchpok_claim(root).map_err(|e| E::Io(e.kind()))?;
        let count = blackchpok_candidate_count(&lease.root, BLACKCHPOK_ACCEPT_MAX)?;
        match floor {
            None if count != 0 => return Err(E::FloorMismatch),
            Some(id) if id.revision == 0 || id.revision > count => return Err(E::FloorMismatch),
            _ => {}
        }
        let mut accepted = None;
        for revision in 1..=count {
            let bytes = blackchpok_read_candidate(&lease.root, revision).map_err(E::Storage)?;
            let next = blackchpok_decode_accept(&scope, accepted, &bytes)?;
            if next.revision != revision { return Err(E::Layout); }
            if let Some(id) = floor {
                if revision == id.revision && next != id { return Err(E::FloorMismatch); }
            }
            accepted = Some(next);
        }
        Ok(Self { lease, scope, accepted, poisoned: false })
    }

    pub fn blackchpok_accepted(&self) -> Result<Option<BlackChpokInventoryIdentity>, BlackChpokRevisionError> {
        if self.poisoned { Err(BlackChpokRevisionError::Poisoned) } else { Ok(self.accepted) }
    }

    /// Data and authority must be independently provisioned private roots.
    /// Order: verify scope/exact certificate, sync named segment data,
    /// validate and create inventory candidate, create acceptance record.
    /// No automatic retry/adoption of candidates, even if a crash leaves a
    /// complete candidate. Receipt distinguishes actual OS sync levels.
    /// The host must not treat FileSyncedOnly as directory durability.
    pub fn blackchpok_publish(&mut self, data: &mut BlackChpokStorageLease,
        scope: &BlackChpokAnchorScope<'_>, next: BlackChpokInventoryIdentity,
        certificate: &[u8]) -> Result<BlackChpokPublicationReceipt, BlackChpokRevisionError> {
        self.blackchpok_publish_inner(data, scope, next, certificate, false, |_| Ok(()))
    }

    /// Explicitly resume an interrupted publication after reacquiring both
    /// leases. The caller independently authorizes the exact next identity.
    /// Never infer approval from a local filename, certificate or sync time.
    /// Only an existing complete candidate may be reconciled. A damaged,
    /// missing or differently signed candidate is not repaired or replaced.
    pub fn blackchpok_reconcile_candidate(&mut self, data: &mut BlackChpokStorageLease,
        scope: &BlackChpokAnchorScope<'_>, next: BlackChpokInventoryIdentity)
        -> Result<BlackChpokPublicationReceipt, BlackChpokRevisionError> {
        use BlackChpokRevisionError as E;
        self.blackchpok_accepted()?;
        let certificate = blackchpok_chain_core::blackchpok_checkpoint_store::blackchpok_read_candidate(
            &data.root, next.revision).map_err(E::Storage)?;
        self.blackchpok_publish_inner(data, scope, next, &certificate, true, |_| Ok(()))
    }

    fn blackchpok_publish_inner(&mut self, data: &mut BlackChpokStorageLease,
        scope: &BlackChpokAnchorScope<'_>, next: BlackChpokInventoryIdentity,
        certificate: &[u8], reconcile: bool,
        mut boundary: impl FnMut(BlackChpokPublicationBoundary) -> Result<(), BlackChpokRevisionError>)
        -> Result<BlackChpokPublicationReceipt, BlackChpokRevisionError> {
        use BlackChpokRevisionError as E;
        use blackchpok_chain_core::blackchpok_checkpoint_store::blackchpok_store_candidate;
        use crate::blackchpok_wal_inventory::{blackchpok_identify_inventory, blackchpok_verify_inventory};
        let previous = self.blackchpok_accepted()?;
        if self.scope != blackchpok_accept_scope(scope)?
            || data.root.starts_with(&self.lease.root) || self.lease.root.starts_with(&data.root) {
            return Err(E::Scope);
        }
        let record = blackchpok_accept_record(&self.scope, previous, next)?;
        let actual = blackchpok_identify_inventory(scope, next.revision, next.head, certificate).map_err(E::Inventory)?;
        if actual != next { return Err(E::Inventory(BlackChpokInventoryError::CertificateMismatch)); }
        let layout = blackchpok_verify_inventory(scope, next.revision, next.head, certificate).map_err(E::Inventory)?;
        // After entering the persistence stage any error leaves this
        // instance unusable; callers must reconcile with independent state.
        let result = (|| {
            boundary(BlackChpokPublicationBoundary::BeforeSegmentSync)?;
            for entry in &layout.segments {
                // Write access is necessary for file flush on Windows.
                // No writes/truncation; refuse if the host cannot sync.
                let file = data.blackchpok_open_segment(entry.id, true).map_err(|e| E::Io(e.kind()))?;
                if file.metadata().map_err(|e| E::Io(e.kind()))?.len() != entry.bytes {
                    return Err(E::Inventory(BlackChpokInventoryError::FileMismatch { id: entry.id }));
                }
                file.sync_all().map_err(|e| E::Io(e.kind()))?;
            }
            #[cfg(unix)]
            let segment_sync = {
                File::open(&data.root).and_then(|dir| dir.sync_all()).map_err(|e| E::Io(e.kind()))?;
                BlackChpokCheckpointSync::FileAndDirectorySynced
            };
            #[cfg(not(unix))]
            let segment_sync = BlackChpokCheckpointSync::FileSyncedOnly;
            boundary(BlackChpokPublicationBoundary::SegmentsSynced)?;
            let inventory_sync = if reconcile {
                // Reuse full replay, including the previously accepted prefix.
                match previous {
                    None => {
                        let _wal = data.blackchpok_restore_exact(scope, next).map_err(E::Inventory)?;
                    }
                    Some(old) => crate::blackchpok_wal_inventory::blackchpok_check_inventory_successor(
                        &data.root, scope, old, next, certificate,
                        |id, active| data.blackchpok_open_segment(id, active)).map_err(E::Inventory)?,
                }
                // Sync the exact existing candidate without writing it.
                data.blackchpok_sync_inventory(next.revision, certificate)?
            } else {
                match previous {
                    None => data.blackchpok_save(scope, next.revision, next.head, certificate),
                    Some(old) => data.blackchpok_save_successor(scope, old, next, certificate),
                }.map_err(E::Inventory)?
            };
            boundary(BlackChpokPublicationBoundary::InventorySynced)?;
            let authority_sync = blackchpok_store_candidate(&self.lease.root, next.revision, &record).map_err(E::Storage)?;
            boundary(BlackChpokPublicationBoundary::AuthoritySynced)?;
            Ok(BlackChpokPublicationReceipt { identity: next, segment_sync, inventory_sync, authority_sync })
        })();
        match result {
            Ok(receipt) => { self.accepted = Some(next); Ok(receipt) }
            Err(error) => { self.poisoned = true; Err(error) }
        }
    }
}


#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use crate::{blackchpok_tests::{blackchpok_key, blackchpok_public, blackchpok_sign},
        blackchpok_wal_inventory::{blackchpok_inventory_message, blackchpok_inventory_envelope,
            BlackChpokWalInventory, BlackChpokSegmentDescriptor}};
    use blackchpok_chain_core::{
        BlackChpokLedgerLimits, BlackChpokExecutionRequest, BlackChpokOperation, BlackChpokSupplyPolicy,
        blackchpok_chain_admission::{blackchpok_review_message, blackchpok_review_envelope},
    };

    static BLACKCHPOK_SEQ: AtomicUsize = AtomicUsize::new(0);
    pub(super) struct BlackChpokTestRoot(pub(super) PathBuf);
    impl BlackChpokTestRoot {
        pub(super) fn blackchpok_new() -> Self {
            let base = std::env::temp_dir().canonicalize().unwrap();
            for _ in 0..128 {
                let n = BLACKCHPOK_SEQ.fetch_add(1, Ordering::Relaxed);
                let path = base.join(format!("blackchpok_storage_test_{}_{n}", std::process::id()));
                let mut builder = fs::DirBuilder::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    builder.mode(0o700);
                }
                match builder.create(&path) {
                    Ok(()) => return Self(path),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(e) => panic!("synthetic storage directory: {e}"),
                }
            }
            panic!("synthetic directory exhausted");
        }
    }
    impl Drop for BlackChpokTestRoot {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn blackchpok_owner_policy_disk_exact_revocation_no_rollback() {
        use aws_lc_rs::digest::{digest, SHA384};
        use crate::blackchpok_discovery_hint::{blackchpok_owner_policy_message, BlackChpokOwnerPolicyTrust,
            BlackChpokOwnerPolicyFloor, BlackChpokOwnerRoute, BlackChpokDiscoveryRole};
        use super::blackchpok_owner_policy_store::BlackChpokOwnerPolicyStore;
        let root = BlackChpokTestRoot::blackchpok_new();
        let owner = blackchpok_key();
        let device = blackchpok_key();
        let op = blackchpok_public(&owner);
        let dp = blackchpok_public(&device);
        let hash = |bytes: &[u8]| -> [u8;48] { digest(&SHA384, bytes).as_ref().try_into().unwrap() };
        let trust = BlackChpokOwnerPolicyTrust { network: [1;48], owner: &op, owner_pin: hash(&op),
            device: &dp, device_pin: hash(&dp) };
        let route = BlackChpokOwnerRoute { network: trust.network, transport: [2;48], publisher: [3;48],
            role: BlackChpokDiscoveryRole::Chain, endpoint: "127.0.0.1:1234".parse().unwrap(), revision: 1 };
        let sign = |revision, prior, routes: &[BlackChpokOwnerRoute]| {
            let mut bytes = blackchpok_owner_policy_message(&trust, revision, prior, routes).unwrap();
            let os = blackchpok_sign(&owner, &bytes);
            let ds = blackchpok_sign(&device, &bytes);
            bytes.extend_from_slice(&os); bytes.extend_from_slice(&ds);
            (BlackChpokOwnerPolicyFloor { revision, digest: hash(&bytes) }, bytes)
        };
        let (first, bytes) = sign(1, [0;48], &[route]);
        assert!(BlackChpokOwnerPolicyStore::blackchpok_open(&root.0, &trust, first).is_err());
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 0);
        let active = BlackChpokOwnerPolicyStore::blackchpok_publish(&root.0, &trust, None, first, &bytes).unwrap();
        assert_eq!(active.blackchpok_policy().blackchpok_route_count(), 1);
        assert!(BlackChpokOwnerPolicyStore::blackchpok_open(&root.0, &trust, first).is_err());
        drop(active);
        let (second, revoked) = sign(2, first.digest, &[]);
        assert!(BlackChpokOwnerPolicyStore::blackchpok_publish(&root.0, &trust, None, second, &revoked).is_err());
        let (wrong, wrong_bytes) = sign(2, [9;48], &[]);
        assert!(BlackChpokOwnerPolicyStore::blackchpok_publish(&root.0, &trust, Some(first), wrong, &wrong_bytes).is_err());
        let active = BlackChpokOwnerPolicyStore::blackchpok_publish(&root.0, &trust, Some(first), second, &revoked).unwrap();
        assert_eq!(active.blackchpok_policy().blackchpok_route_count(), 0);
        drop(active);
        assert!(BlackChpokOwnerPolicyStore::blackchpok_open(&root.0, &trust, first).is_err());
        assert!(BlackChpokOwnerPolicyStore::blackchpok_publish(&root.0, &trust, Some(first), second, &revoked).is_err());
        assert_eq!(BlackChpokOwnerPolicyStore::blackchpok_open(&root.0, &trust, second).unwrap()
            .blackchpok_policy().blackchpok_floor(), second);
        let path = root.0.join("blackchpok_review_0000000000000002.bin");
        let mut damaged = revoked.clone(); *damaged.last_mut().unwrap() ^= 1;
        fs::write(&path, &damaged).unwrap();
        assert!(BlackChpokOwnerPolicyStore::blackchpok_open(&root.0, &trust, second).is_err());
        assert!(BlackChpokOwnerPolicyStore::blackchpok_open(&root.0, &trust, first).is_err());
        assert_eq!(fs::read(path).unwrap(), damaged);
    }

    #[test]
    fn blackchpok_exclusive_claim_and_reopen() {
        let root = BlackChpokTestRoot::blackchpok_new();
        let lease = BlackChpokStorageLease::blackchpok_claim(&root.0).unwrap();
        assert!(BlackChpokStorageLease::blackchpok_claim(&root.0).is_err());
        drop(lease);
        assert_eq!(fs::metadata(root.0.join(BLACKCHPOK_LEASE_NAME)).unwrap().len(), 0);
        let next = BlackChpokStorageLease::blackchpok_claim(&root.0).unwrap();
        assert!(BlackChpokStorageLease::blackchpok_claim(&root.0).is_err());
        drop(next);
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 1);
    }

    #[test]
    fn blackchpok_existing_lease_never_recreates_missing_marker(){
        let root=BlackChpokTestRoot::blackchpok_new();
        let path=root.0.join(BLACKCHPOK_LEASE_NAME);
        assert!(matches!(BlackChpokStorageLease::blackchpok_claim_existing(&root.0),
            Err(error) if error.kind()==io::ErrorKind::NotFound));
        assert!(fs::read_dir(&root.0).unwrap().next().is_none());
        let provisioned=BlackChpokStorageLease::blackchpok_claim(&root.0).unwrap();
        assert!(BlackChpokStorageLease::blackchpok_claim_existing(&root.0).is_err());
        drop(provisioned);
        drop(BlackChpokStorageLease::blackchpok_claim_existing(&root.0).unwrap());
        // Disposable test directory only: simulate loss after the
        // old preflight check, before the actual exclusive open.
        blackchpok_require_existing_root(&root.0).unwrap();
        fs::remove_file(&path).unwrap();
        assert!(matches!(BlackChpokStorageLease::blackchpok_claim_existing(&root.0),
            Err(error) if error.kind()==io::ErrorKind::NotFound));
        assert!(!path.exists());
        assert!(fs::read_dir(&root.0).unwrap().next().is_none());
    }

    #[test]
    fn blackchpok_nonempty_marker_never_overwritten() {
        let root = BlackChpokTestRoot::blackchpok_new();
        let path = root.0.join(BLACKCHPOK_LEASE_NAME);
        let mut options = blackchpok_options(true);
        use std::io::Write;
        let mut marker = options.create_new(true).open(&path).unwrap();
        marker.write_all(b"preserve").unwrap();
        drop(marker);
        assert!(BlackChpokStorageLease::blackchpok_claim(&root.0).is_err());
        assert_eq!(fs::read(path).unwrap(), b"preserve");
    }

    #[test]
    fn blackchpok_signed_inventory_disk_roundtrip_under_lease() {
        let root = BlackChpokTestRoot::blackchpok_new();
        let mut lease = BlackChpokStorageLease::blackchpok_claim(&root.0).unwrap();
        let authority_key = blackchpok_key();
        let authority = blackchpok_public(&authority_key);
        let actor_key = blackchpok_key();
        let pins = [([1;32], blackchpok_public(&actor_key))];
        let scope = BlackChpokAnchorScope { journal: [7;32], network: [9;32], decimals: 8,
            limits: BlackChpokLedgerLimits { assets: 4, balances: 8, actors: 4 },
            pins: &pins, authority: &authority };
        let path = lease.blackchpok_segment_path(1).unwrap();
        let file = blackchpok_options(true).create_new(true).open(&path).unwrap();
        let mut wal = BlackChpokReviewWal::blackchpok_open(file, scope.network, scope.decimals,
            scope.limits, scope.pins, BlackChpokWalHead::blackchpok_empty()).unwrap();
        let request = BlackChpokExecutionRequest { network: scope.network, actor: [1;32], nonce: 0,
            operation: BlackChpokOperation::CreateAsset { symbol: "TEST".into(), decimals: 2,
                initial: 100, policy: BlackChpokSupplyPolicy::Fixed } };
        let message = blackchpok_review_message(&request).unwrap();
        let envelope = blackchpok_review_envelope(&request, &blackchpok_sign(&actor_key, &message)).unwrap();
        let receipt = wal.blackchpok_append(&envelope).unwrap();
        let head = wal.blackchpok_head().unwrap();
        drop(wal);
        let inventory = BlackChpokWalInventory { revision: 1, head, segment_limit: 4,
            segments: vec![BlackChpokSegmentDescriptor { id: 1, end_sequence: 1,
                bytes: fs::metadata(&path).unwrap().len() }] };
        let message = blackchpok_inventory_message(&scope, &inventory).unwrap();
        let cert = blackchpok_inventory_envelope(&scope, &inventory, &blackchpok_sign(&authority_key, &message)).unwrap();
        lease.blackchpok_save(&scope, 1, head, &cert).unwrap();
        assert!(lease.blackchpok_save(&scope, 1, head, &cert).is_err());
        drop(lease);
        let mut lease = BlackChpokStorageLease::blackchpok_claim(&root.0).unwrap();
        assert!(lease.blackchpok_restore(&scope, 2, head).is_err());
        let wal = lease.blackchpok_restore(&scope, 1, head).unwrap();
        assert_eq!(wal.blackchpok_head().unwrap(), head);
        assert_eq!(wal.blackchpok_ledger().unwrap().blackchpok_balance(receipt.asset, [1;32]), 100);
        assert!(BlackChpokStorageLease::blackchpok_claim(&root.0).is_err());
        drop(wal);
        drop(lease);
        let bytes = fs::read(&path).unwrap();
        let mut altered = bytes;
        *altered.last_mut().unwrap() ^= 1;
        fs::write(&path, &altered).unwrap();
        let mut lease = BlackChpokStorageLease::blackchpok_claim(&root.0).unwrap();
        assert!(lease.blackchpok_restore(&scope, 1, head).is_err());
        assert_eq!(fs::read(&path).unwrap(), altered);
    }

    #[cfg(unix)]
    #[test]
    fn blackchpok_link_marker_and_segment_refused() {
        use std::os::unix::fs::symlink;
        let root = BlackChpokTestRoot::blackchpok_new();
        let target = root.0.join("synthetic_target");
        let file = blackchpok_options(true).create_new(true).open(&target).unwrap();
        drop(file);
        symlink(&target, root.0.join(BLACKCHPOK_LEASE_NAME)).unwrap();
        assert!(BlackChpokStorageLease::blackchpok_claim(&root.0).is_err());
        // Test-owned marker only, not application data.
        fs::remove_file(root.0.join(BLACKCHPOK_LEASE_NAME)).unwrap();
        let lease = BlackChpokStorageLease::blackchpok_claim(&root.0).unwrap();
        let path = lease.blackchpok_segment_path(1).unwrap();
        symlink(&target, &path).unwrap();
        assert!(lease.blackchpok_open_segment(1, true).is_err());
        fs::remove_file(&path).unwrap();
        fs::hard_link(&target, &path).unwrap();
        assert!(lease.blackchpok_open_segment(1, true).is_err());
    }

    #[test]
    fn blackchpok_child_exit_without_destructors() {
        let Some(path) = std::env::var_os("BLACKCHPOK_SYNTHETIC_LEASE_CHILD") else { return; };
        let _lease = BlackChpokStorageLease::blackchpok_claim(Path::new(&path)).unwrap();
        println!("BLACKCHPOK_SYNTHETIC_LEASE_ACQUIRED");
        // Deliberately bypass Rust destructors in an isolated test subprocess.
        std::process::exit(0);
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn blackchpok_logical_lease_drop_releases_inherited_description() {
        let root = BlackChpokTestRoot::blackchpok_new();
        let lease = BlackChpokStorageLease::blackchpok_claim(&root.0).unwrap();
        // Duplicate descriptor models the open description temporarily
        // inherited by fork before exec, without spawning a racy process.
        let inherited = lease._marker.try_clone().unwrap();
        assert!(BlackChpokStorageLease::blackchpok_claim(&root.0).is_err());
        drop(lease);
        let next = BlackChpokStorageLease::blackchpok_claim(&root.0).unwrap();
        drop(inherited);
        assert!(BlackChpokStorageLease::blackchpok_claim(&root.0).is_err());
        drop(next);
        assert!(BlackChpokStorageLease::blackchpok_claim(&root.0).is_ok());
    }

    #[test]
    fn blackchpok_process_exit_releases_kernel_lease() {
        let root = BlackChpokTestRoot::blackchpok_new();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "blackchpok_storage_lease::blackchpok_tests::blackchpok_child_exit_without_destructors", "--nocapture"])
            .env("BLACKCHPOK_SYNTHETIC_LEASE_CHILD", &root.0).output().unwrap();
        assert!(result.status.success());
        assert!(String::from_utf8_lossy(&result.stdout).contains("BLACKCHPOK_SYNTHETIC_LEASE_ACQUIRED"));
        let lease = BlackChpokStorageLease::blackchpok_claim(&root.0).unwrap();
        drop(lease);
        assert!(root.0.join(BLACKCHPOK_LEASE_NAME).is_file());
    }

    #[test]
    fn blackchpok_consecutive_revision_preserves_history_and_rejects_signed_fork() {
        use crate::blackchpok_wal_inventory::blackchpok_identify_inventory;
        let root = BlackChpokTestRoot::blackchpok_new();
        let fork_root = BlackChpokTestRoot::blackchpok_new();
        let mut lease = BlackChpokStorageLease::blackchpok_claim(&root.0).unwrap();
        let authority_key = blackchpok_key();
        let authority = blackchpok_public(&authority_key);
        let actor_key = blackchpok_key();
        let pins = [([1;32], blackchpok_public(&actor_key))];
        let scope = BlackChpokAnchorScope { journal: [7;32], network: [9;32], decimals: 8,
            limits: BlackChpokLedgerLimits { assets: 4, balances: 8, actors: 4 },
            pins: &pins, authority: &authority };
        let sign = |request: &BlackChpokExecutionRequest| {
            let message = blackchpok_review_message(request).unwrap();
            blackchpok_review_envelope(request, &blackchpok_sign(&actor_key, &message)).unwrap()
        };
        let certificate = |revision: u64, head: BlackChpokWalHead, bytes: u64| {
            let value = BlackChpokWalInventory { revision, head, segment_limit: 4,
                segments: vec![BlackChpokSegmentDescriptor { id: 1, end_sequence: head.sequence, bytes }] };
            let message = blackchpok_inventory_message(&scope, &value).unwrap();
            let cert = blackchpok_inventory_envelope(&scope, &value, &blackchpok_sign(&authority_key, &message)).unwrap();
            let identity = blackchpok_identify_inventory(&scope, revision, head, &cert).unwrap();
            (identity, cert)
        };
        let path = lease.blackchpok_segment_path(1).unwrap();
        let file = blackchpok_options(true).create_new(true).open(&path).unwrap();
        let mut wal = BlackChpokReviewWal::blackchpok_open(file, scope.network, scope.decimals,
            scope.limits, scope.pins, BlackChpokWalHead::blackchpok_empty()).unwrap();
        let request = BlackChpokExecutionRequest { network: scope.network, actor: [1;32], nonce: 0,
            operation: BlackChpokOperation::CreateAsset { symbol: "TEST".into(), decimals: 2,
                initial: 100, policy: BlackChpokSupplyPolicy::Fixed } };
        let receipt = wal.blackchpok_append(&sign(&request)).unwrap();
        let first_head = wal.blackchpok_head().unwrap();
        drop(wal);
        let (first, first_cert) = certificate(1, first_head, fs::metadata(&path).unwrap().len());
        lease.blackchpok_save(&scope, first.revision, first.head, &first_cert).unwrap();
        let transfer = BlackChpokExecutionRequest { network: scope.network, actor: [1;32], nonce: 1,
            operation: BlackChpokOperation::Transfer { asset: receipt.asset, recipient: [2;32], amount: 30 } };
        let mut wal = lease.blackchpok_restore_exact(&scope, first).unwrap();
        wal.blackchpok_append(&sign(&transfer)).unwrap();
        let second_head = wal.blackchpok_head().unwrap();
        drop(wal);
        let original = fs::read(&path).unwrap();
        let (second, second_cert) = certificate(2, second_head, original.len() as u64);

        // Create a different valid, correctly signed history in an isolated
        // test directory; same actor/nonce/shape, different issuance amount.
        let fork_path = fork_root.0.join("blackchpok_fork.wal");
        let file = blackchpok_options(true).create_new(true).open(&fork_path).unwrap();
        let mut fork = BlackChpokReviewWal::blackchpok_open(file, scope.network, scope.decimals,
            scope.limits, scope.pins, BlackChpokWalHead::blackchpok_empty()).unwrap();
        let mut changed = request;
        changed.operation = BlackChpokOperation::CreateAsset { symbol: "TEST".into(), decimals: 2,
            initial: 101, policy: BlackChpokSupplyPolicy::Fixed };
        fork.blackchpok_append(&sign(&changed)).unwrap();
        fork.blackchpok_append(&sign(&transfer)).unwrap();
        let fork_head = fork.blackchpok_head().unwrap();
        drop(fork);
        let fork_bytes = fs::read(&fork_path).unwrap();
        assert_eq!(fork_bytes.len(), original.len());
        let (other, other_cert) = certificate(2, fork_head, fork_bytes.len() as u64);
        // Synthetic file alteration only, never production history.
        fs::write(&path, &fork_bytes).unwrap();
        assert!(matches!(lease.blackchpok_save_successor(&scope, first, other, &other_cert),
            Err(BlackChpokInventoryError::Wal(BlackChpokWalError::PrefixMismatch))));
        assert_eq!(fs::read(&path).unwrap(), fork_bytes);
        assert!(!root.0.join("blackchpok_review_0000000000000002.bin").exists());
        fs::write(&path, &original).unwrap();
        let mut wrong = first;
        wrong.certificate_digest[0] ^= 1;
        assert_eq!(lease.blackchpok_save_successor(&scope, wrong, second, &second_cert),
            Err(BlackChpokInventoryError::CertificateMismatch));
        lease.blackchpok_save_successor(&scope, first, second, &second_cert).unwrap();
        assert_eq!(fs::read(root.0.join("blackchpok_review_0000000000000001.bin")).unwrap(), first_cert);
        assert!(lease.blackchpok_restore_exact(&scope, first).is_err());
        drop(lease);
        let mut lease = BlackChpokStorageLease::blackchpok_claim(&root.0).unwrap();
        let wal = lease.blackchpok_restore_exact(&scope, second).unwrap();
        assert_eq!(wal.blackchpok_head().unwrap(), second.head);
        assert_eq!(wal.blackchpok_ledger().unwrap().blackchpok_balance(receipt.asset, [1;32]), 70);
        assert_eq!(wal.blackchpok_ledger().unwrap().blackchpok_balance(receipt.asset, [2;32]), 30);
    }

    #[test]
    fn blackchpok_revision_store_publish_restart_and_floor() {
        use crate::blackchpok_wal_inventory::blackchpok_identify_inventory;
        let data_root = BlackChpokTestRoot::blackchpok_new();
        let authority_root = BlackChpokTestRoot::blackchpok_new();
        let key = blackchpok_key();
        let authority = blackchpok_public(&key);
        let actor = blackchpok_key();
        let pins = [([1;32], blackchpok_public(&actor))];
        let scope = BlackChpokAnchorScope { journal: [7;32], network: [9;32], decimals: 8,
            limits: BlackChpokLedgerLimits { assets: 4, balances: 8, actors: 4 }, pins: &pins, authority: &authority };
        let mut data = BlackChpokStorageLease::blackchpok_claim(&data_root.0).unwrap();
        let mut store = BlackChpokRevisionStore::blackchpok_claim(&authority_root.0, &scope, None).unwrap();
        let path = data.blackchpok_segment_path(1).unwrap();
        drop(blackchpok_options(true).create_new(true).open(&path).unwrap());
        let certificate = |revision: u64, head: BlackChpokWalHead, bytes: u64| {
            let layout = BlackChpokWalInventory { revision, head, segment_limit: 4,
                segments: vec![BlackChpokSegmentDescriptor { id: 1, end_sequence: head.sequence, bytes }] };
            let msg = blackchpok_inventory_message(&scope, &layout).unwrap();
            let cert = blackchpok_inventory_envelope(&scope, &layout, &blackchpok_sign(&key, &msg)).unwrap();
            let id = blackchpok_identify_inventory(&scope, revision, head, &cert).unwrap();
            (id, cert)
        };
        let (first, cert) = certificate(1, BlackChpokWalHead::blackchpok_empty(), 0);
        let receipt = store.blackchpok_publish(&mut data, &scope, first, &cert).unwrap();
        assert_eq!(receipt.identity, first);
        #[cfg(unix)]
        assert_eq!(receipt.authority_sync, BlackChpokCheckpointSync::FileAndDirectorySynced);
        #[cfg(windows)]
        assert_eq!(receipt.authority_sync, BlackChpokCheckpointSync::FileSyncedOnly);
        assert_eq!(store.blackchpok_accepted(), Ok(Some(first)));
        let mut wal = data.blackchpok_restore_exact(&scope, first).unwrap();
        let request = BlackChpokExecutionRequest { network: scope.network, actor: [1;32], nonce: 0,
            operation: BlackChpokOperation::CreateAsset { symbol: "TEST".into(), decimals: 2,
                initial: 100, policy: BlackChpokSupplyPolicy::Fixed } };
        let msg = blackchpok_review_message(&request).unwrap();
        let envelope = blackchpok_review_envelope(&request, &blackchpok_sign(&actor, &msg)).unwrap();
        let receipt = wal.blackchpok_append(&envelope).unwrap();
        let head = wal.blackchpok_head().unwrap();
        drop(wal);
        let (second, cert) = certificate(2, head, fs::metadata(&path).unwrap().len());
        store.blackchpok_publish(&mut data, &scope, second, &cert).unwrap();
        assert_eq!(store.blackchpok_accepted(), Ok(Some(second)));
        drop(store);
        assert!(matches!(BlackChpokRevisionStore::blackchpok_claim(&authority_root.0, &scope, None),
            Err(BlackChpokRevisionError::FloorMismatch)));
        let mut wrong = first;
        wrong.certificate_digest[0] ^= 1;
        assert!(matches!(BlackChpokRevisionStore::blackchpok_claim(&authority_root.0, &scope, Some(wrong)),
            Err(BlackChpokRevisionError::FloorMismatch)));
        let store = BlackChpokRevisionStore::blackchpok_claim(&authority_root.0, &scope, Some(first)).unwrap();
        assert_eq!(store.blackchpok_accepted(), Ok(Some(second)));
        let wal = data.blackchpok_restore_exact(&scope, second).unwrap();
        assert_eq!(wal.blackchpok_ledger().unwrap().blackchpok_balance(receipt.asset, [1;32]), 100);
        drop(wal);
        drop(store);
        // Corrupt the synthetic authority receipt, never adopt an older head.
        let record = authority_root.0.join("blackchpok_review_0000000000000002.bin");
        let mut bytes = fs::read(&record).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(&record, &bytes).unwrap();
        assert!(matches!(BlackChpokRevisionStore::blackchpok_claim(&authority_root.0, &scope, Some(first)),
            Err(BlackChpokRevisionError::Layout)));
        assert_eq!(fs::read(record).unwrap(), bytes);
    }

    #[test]
    fn blackchpok_revision_store_failed_data_never_publishes() {
        use crate::blackchpok_wal_inventory::blackchpok_identify_inventory;
        let data_root = BlackChpokTestRoot::blackchpok_new();
        let authority_root = BlackChpokTestRoot::blackchpok_new();
        let key = blackchpok_key();
        let authority = blackchpok_public(&key);
        let pins = [([1;32], blackchpok_public(&blackchpok_key()))];
        let scope = BlackChpokAnchorScope { journal: [7;32], network: [9;32], decimals: 8,
            limits: BlackChpokLedgerLimits { assets: 4, balances: 8, actors: 4 }, pins: &pins, authority: &authority };
        let mut data = BlackChpokStorageLease::blackchpok_claim(&data_root.0).unwrap();
        let mut store = BlackChpokRevisionStore::blackchpok_claim(&authority_root.0, &scope, None).unwrap();
        let value = BlackChpokWalInventory { revision: 1, head: BlackChpokWalHead::blackchpok_empty(),
            segment_limit: 4, segments: vec![BlackChpokSegmentDescriptor { id: 1, end_sequence: 0, bytes: 0 }] };
        let msg = blackchpok_inventory_message(&scope, &value).unwrap();
        let cert = blackchpok_inventory_envelope(&scope, &value, &blackchpok_sign(&key, &msg)).unwrap();
        let id = blackchpok_identify_inventory(&scope, 1, value.head, &cert).unwrap();
        // Missing segment: no inventory or authority receipt may be created.
        assert!(matches!(store.blackchpok_publish(&mut data, &scope, id, &cert),
            Err(BlackChpokRevisionError::Io(io::ErrorKind::NotFound))));
        assert_eq!(store.blackchpok_accepted(), Err(BlackChpokRevisionError::Poisoned));
        assert_eq!(store.blackchpok_publish(&mut data, &scope, id, &cert), Err(BlackChpokRevisionError::Poisoned));
        assert_eq!(fs::read_dir(&data_root.0).unwrap().count(), 1);
        assert_eq!(fs::read_dir(&authority_root.0).unwrap().count(), 1);
    }

    #[test]
    fn blackchpok_accept_record_rejects_corruption_and_wrong_predecessor() {
        use BlackChpokRevisionError as E;
        let scope = [7;48];
        let first = BlackChpokInventoryIdentity { revision: 1, head: BlackChpokWalHead::blackchpok_empty(),
            certificate_digest: [1;48] };
        let next = BlackChpokInventoryIdentity { revision: 2, head: BlackChpokWalHead { sequence: 1, digest: [2;48] },
            certificate_digest: [3;48] };
        let record = blackchpok_accept_record(&scope, Some(first), next).unwrap();
        assert_eq!(blackchpok_decode_accept(&scope, Some(first), &record), Ok(next));
        assert_eq!(blackchpok_decode_accept(&[8;48], Some(first), &record), Err(E::Layout));
        let mut wrong = first;
        wrong.certificate_digest[0] ^= 1;
        assert_eq!(blackchpok_decode_accept(&scope, Some(wrong), &record), Err(E::Layout));
        for cut in 0..record.len() {
            assert_eq!(blackchpok_decode_accept(&scope, Some(first), &record[..cut]), Err(E::Layout));
        }
        for offset in 0..record.len() {
            let mut bad = record.clone();
            bad[offset] ^= 1;
            assert_eq!(blackchpok_decode_accept(&scope, Some(first), &bad), Err(E::Layout));
        }
    }

    #[test]
    fn blackchpok_explicit_orphan_reconciliation_preserves_candidate() {
        use crate::blackchpok_wal_inventory::blackchpok_identify_inventory;
        let data_root = BlackChpokTestRoot::blackchpok_new();
        let authority_root = BlackChpokTestRoot::blackchpok_new();
        let key = blackchpok_key();
        let authority = blackchpok_public(&key);
        let actor = blackchpok_key();
        let pins = [([1;32], blackchpok_public(&actor))];
        let scope = BlackChpokAnchorScope { journal: [7;32], network: [9;32], decimals: 8,
            limits: BlackChpokLedgerLimits { assets: 4, balances: 8, actors: 4 }, pins: &pins, authority: &authority };
        let mut data = BlackChpokStorageLease::blackchpok_claim(&data_root.0).unwrap();
        let segment = data.blackchpok_segment_path(1).unwrap();
        drop(blackchpok_options(true).create_new(true).open(&segment).unwrap());
        let sign = |revision: u64, head: BlackChpokWalHead, bytes: u64| {
            let layout = BlackChpokWalInventory { revision, head, segment_limit: 4,
                segments: vec![BlackChpokSegmentDescriptor { id: 1, end_sequence: head.sequence, bytes }] };
            let message = blackchpok_inventory_message(&scope, &layout).unwrap();
            let cert = blackchpok_inventory_envelope(&scope, &layout, &blackchpok_sign(&key, &message)).unwrap();
            (blackchpok_identify_inventory(&scope, revision, head, &cert).unwrap(), cert)
        };
        let (first, cert) = sign(1, BlackChpokWalHead::blackchpok_empty(), 0);
        // Model interruption after the data candidate, before authority publication.
        data.blackchpok_save(&scope, 1, first.head, &cert).unwrap();
        let mut store = BlackChpokRevisionStore::blackchpok_claim(&authority_root.0, &scope, None).unwrap();
        assert_eq!(store.blackchpok_accepted(), Ok(None));
        let mut wrong = first;
        wrong.certificate_digest[0] ^= 1;
        assert_eq!(store.blackchpok_reconcile_candidate(&mut data, &scope, wrong),
            Err(BlackChpokRevisionError::Inventory(BlackChpokInventoryError::CertificateMismatch)));
        assert_eq!(store.blackchpok_accepted(), Ok(None));
        store.blackchpok_reconcile_candidate(&mut data, &scope, first).unwrap();
        assert_eq!(fs::read(data_root.0.join("blackchpok_review_0000000000000001.bin")).unwrap(), cert);
        let mut wal = data.blackchpok_restore_exact(&scope, first).unwrap();
        let request = BlackChpokExecutionRequest { network: scope.network, actor: [1;32], nonce: 0,
            operation: BlackChpokOperation::CreateAsset { symbol: "TEST".into(), decimals: 2,
                initial: 100, policy: BlackChpokSupplyPolicy::Fixed }};
        let msg = blackchpok_review_message(&request).unwrap();
        let envelope = blackchpok_review_envelope(&request, &blackchpok_sign(&actor, &msg)).unwrap();
        let receipt = wal.blackchpok_append(&envelope).unwrap();
        let head = wal.blackchpok_head().unwrap();
        drop(wal);
        let (second, cert2) = sign(2, head, fs::metadata(&segment).unwrap().len());
        data.blackchpok_save_successor(&scope, first, second, &cert2).unwrap();
        drop(store);
        let mut store = BlackChpokRevisionStore::blackchpok_claim(&authority_root.0, &scope, Some(first)).unwrap();
        assert_eq!(store.blackchpok_accepted(), Ok(Some(first)));
        store.blackchpok_reconcile_candidate(&mut data, &scope, second).unwrap();
        assert_eq!(store.blackchpok_accepted(), Ok(Some(second)));
        assert_eq!(fs::read(data_root.0.join("blackchpok_review_0000000000000002.bin")).unwrap(), cert2);
        assert!(store.blackchpok_reconcile_candidate(&mut data, &scope, second).is_err());
        let wal = data.blackchpok_restore_exact(&scope, second).unwrap();
        assert_eq!(wal.blackchpok_ledger().unwrap().blackchpok_balance(receipt.asset, [1;32]), 100);
    }

    #[test]
    fn blackchpok_reconcile_refuses_missing_and_corrupt_candidate() {
        use crate::blackchpok_wal_inventory::blackchpok_identify_inventory;
        let data_root = BlackChpokTestRoot::blackchpok_new();
        let authority_root = BlackChpokTestRoot::blackchpok_new();
        let key = blackchpok_key();
        let authority = blackchpok_public(&key);
        let pins = [([1;32], blackchpok_public(&blackchpok_key()))];
        let scope = BlackChpokAnchorScope { journal: [7;32], network: [9;32], decimals: 8,
            limits: BlackChpokLedgerLimits { assets: 4, balances: 8, actors: 4 }, pins: &pins, authority: &authority };
        let mut data = BlackChpokStorageLease::blackchpok_claim(&data_root.0).unwrap();
        let mut store = BlackChpokRevisionStore::blackchpok_claim(&authority_root.0, &scope, None).unwrap();
        let value = BlackChpokWalInventory { revision: 1, head: BlackChpokWalHead::blackchpok_empty(),
            segment_limit: 4, segments: vec![BlackChpokSegmentDescriptor { id: 1, end_sequence: 0, bytes: 0 }] };
        let msg = blackchpok_inventory_message(&scope, &value).unwrap();
        let cert = blackchpok_inventory_envelope(&scope, &value, &blackchpok_sign(&key, &msg)).unwrap();
        let id = blackchpok_identify_inventory(&scope, 1, value.head, &cert).unwrap();
        assert!(store.blackchpok_reconcile_candidate(&mut data, &scope, id).is_err());
        assert_eq!(store.blackchpok_accepted(), Ok(None));
        let segment = data.blackchpok_segment_path(1).unwrap();
        drop(blackchpok_options(true).create_new(true).open(&segment).unwrap());
        data.blackchpok_save(&scope, 1, id.head, &cert).unwrap();
        let path = data_root.0.join("blackchpok_review_0000000000000001.bin");
        let torn = &cert[..cert.len()-1];
        fs::write(&path, torn).unwrap();
        assert!(store.blackchpok_reconcile_candidate(&mut data, &scope, id).is_err());
        assert_eq!(store.blackchpok_accepted(), Ok(None));
        assert_eq!(fs::read(path).unwrap(), torn);
        assert_eq!(fs::read_dir(&authority_root.0).unwrap().count(), 1);
    }

    // Exercise the real publication code with deterministic error returns
    // after completed I/O boundaries. These are not physical power-cut tests.
    #[test]
    fn blackchpok_publication_boundary_matrix_preserves_accepted_history() {
        use crate::blackchpok_wal_inventory::blackchpok_identify_inventory;
        use BlackChpokPublicationBoundary as B;
        use BlackChpokRevisionError as E;
        for stage in [B::BeforeSegmentSync, B::SegmentsSynced, B::InventorySynced, B::AuthoritySynced] {
            let data_root = BlackChpokTestRoot::blackchpok_new();
            let authority_root = BlackChpokTestRoot::blackchpok_new();
            let key = blackchpok_key();
            let authority = blackchpok_public(&key);
            let actor = blackchpok_key();
            let pins = [([1;32], blackchpok_public(&actor))];
            let scope = BlackChpokAnchorScope { journal: [7;32], network: [9;32], decimals: 8,
                limits: BlackChpokLedgerLimits { assets: 4, balances: 8, actors: 4 },
                pins: &pins, authority: &authority };
            let mut data = BlackChpokStorageLease::blackchpok_claim(&data_root.0).unwrap();
            let mut store = BlackChpokRevisionStore::blackchpok_claim(&authority_root.0, &scope, None).unwrap();
            let segment = data.blackchpok_segment_path(1).unwrap();
            drop(blackchpok_options(true).create_new(true).open(&segment).unwrap());
            let sign = |revision: u64, head: BlackChpokWalHead, bytes: u64| {
                let layout = BlackChpokWalInventory { revision, head, segment_limit: 4,
                    segments: vec![BlackChpokSegmentDescriptor { id: 1, end_sequence: head.sequence, bytes }] };
                let msg = blackchpok_inventory_message(&scope, &layout).unwrap();
                let cert = blackchpok_inventory_envelope(&scope, &layout, &blackchpok_sign(&key, &msg)).unwrap();
                (blackchpok_identify_inventory(&scope, revision, head, &cert).unwrap(), cert)
            };
            let (first, first_cert) = sign(1, BlackChpokWalHead::blackchpok_empty(), 0);
            store.blackchpok_publish(&mut data, &scope, first, &first_cert).unwrap();
            let old_authority_path = authority_root.0.join("blackchpok_review_0000000000000001.bin");
            let old_authority = fs::read(&old_authority_path).unwrap();
            let mut wal = data.blackchpok_restore_exact(&scope, first).unwrap();
            let request = BlackChpokExecutionRequest { network: scope.network, actor: [1;32], nonce: 0,
                operation: BlackChpokOperation::CreateAsset { symbol: "TEST".into(), decimals: 2,
                    initial: 100, policy: BlackChpokSupplyPolicy::Fixed }};
            let msg = blackchpok_review_message(&request).unwrap();
            let envelope = blackchpok_review_envelope(&request, &blackchpok_sign(&actor, &msg)).unwrap();
            let receipt = wal.blackchpok_append(&envelope).unwrap();
            let head = wal.blackchpok_head().unwrap();
            drop(wal);
            let history = fs::read(&segment).unwrap();
            let (second, second_cert) = sign(2, head, history.len() as u64);
            let mut visited = Vec::new();
            let result = store.blackchpok_publish_inner(&mut data, &scope, second, &second_cert, false, |point| {
                visited.push(point);
                if point == stage { Err(E::Io(io::ErrorKind::Interrupted)) } else { Ok(()) }
            });
            assert_eq!(result, Err(E::Io(io::ErrorKind::Interrupted)), "{stage:?}");
            assert_eq!(visited.last(), Some(&stage));
            assert_eq!(store.blackchpok_accepted(), Err(E::Poisoned));
            assert_eq!(store.blackchpok_publish(&mut data, &scope, second, &second_cert), Err(E::Poisoned));
            let candidate_path = data_root.0.join("blackchpok_review_0000000000000002.bin");
            let authority_path = authority_root.0.join("blackchpok_review_0000000000000002.bin");
            let candidate_exists = matches!(stage, B::InventorySynced | B::AuthoritySynced);
            assert_eq!(candidate_path.exists(), candidate_exists);
            assert_eq!(authority_path.exists(), stage == B::AuthoritySynced);
            assert_eq!(fs::read(&old_authority_path).unwrap(), old_authority);
            assert_eq!(fs::read(&segment).unwrap(), history);
            if candidate_exists { assert_eq!(fs::read(&candidate_path).unwrap(), second_cert); }
            drop(store);
            drop(data);
            let mut data = BlackChpokStorageLease::blackchpok_claim(&data_root.0).unwrap();
            let mut store = BlackChpokRevisionStore::blackchpok_claim(&authority_root.0, &scope, Some(first)).unwrap();
            if stage == B::AuthoritySynced {
                // A receipt may exist even when the caller observed an error.
                assert_eq!(store.blackchpok_accepted(), Ok(Some(second)));
                assert!(store.blackchpok_reconcile_candidate(&mut data, &scope, second).is_err());
            } else {
                assert_eq!(store.blackchpok_accepted(), Ok(Some(first)));
                if candidate_exists {
                    store.blackchpok_reconcile_candidate(&mut data, &scope, second).unwrap();
                } else {
                    // Explicitly re-authorized publication, never an automatic retry.
                    store.blackchpok_publish(&mut data, &scope, second, &second_cert).unwrap();
                }
            }
            assert_eq!(store.blackchpok_accepted(), Ok(Some(second)));
            let wal = data.blackchpok_restore_exact(&scope, second).unwrap();
            assert_eq!(wal.blackchpok_head().unwrap(), head);
            assert_eq!(wal.blackchpok_ledger().unwrap().blackchpok_balance(receipt.asset, [1;32]), 100);
            drop(wal);
            assert_eq!(fs::read(&old_authority_path).unwrap(), old_authority);
            assert_eq!(fs::read(&candidate_path).unwrap(), second_cert);
            assert_eq!(fs::read(&segment).unwrap(), history);
            assert_eq!(fs::read_dir(&authority_root.0).unwrap().count(), 3);
        }
    }

    #[test]
    fn blackchpok_torn_acceptance_record_never_selects_older_revision() {
        use BlackChpokRevisionError as E;
        use blackchpok_chain_core::blackchpok_checkpoint_store::blackchpok_store_candidate;
        let root = BlackChpokTestRoot::blackchpok_new();
        let authority = blackchpok_public(&blackchpok_key());
        let pins = [([1;32], blackchpok_public(&blackchpok_key()))];
        let scope = BlackChpokAnchorScope { journal: [7;32], network: [9;32], decimals: 8,
            limits: BlackChpokLedgerLimits { assets: 4, balances: 8, actors: 4 }, pins: &pins, authority: &authority };
        let hash = blackchpok_accept_scope(&scope).unwrap();
        let first = BlackChpokInventoryIdentity { revision: 1, head: BlackChpokWalHead::blackchpok_empty(),
            certificate_digest: [1;48] };
        let second = BlackChpokInventoryIdentity { revision: 2,
            head: BlackChpokWalHead { sequence: 1, digest: [2;48] }, certificate_digest: [3;48] };
        // Synthetic authority records only, never accepted live state.
        let lease = BlackChpokStorageLease::blackchpok_claim(&root.0).unwrap();
        let good = blackchpok_accept_record(&hash, None, first).unwrap();
        let complete = blackchpok_accept_record(&hash, Some(first), second).unwrap();
        let torn = &complete[..complete.len()-1];
        blackchpok_store_candidate(&root.0, 1, &good).unwrap();
        blackchpok_store_candidate(&root.0, 2, torn).unwrap();
        drop(lease);
        assert!(matches!(BlackChpokRevisionStore::blackchpok_claim(&root.0, &scope, Some(first)), Err(E::Layout)));
        assert_eq!(fs::read(root.0.join("blackchpok_review_0000000000000001.bin")).unwrap(), good);
        assert_eq!(fs::read(root.0.join("blackchpok_review_0000000000000002.bin")).unwrap(), torn);
    }
}
