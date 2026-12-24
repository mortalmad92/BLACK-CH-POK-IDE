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

// Rust 1.88 predates stable std File locking. This is the only permitted
// unsafe operation in this crate: the historical native flock contract,
// restricted to the two verified ABI families. No custom crypto or pointers.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[allow(unsafe_code)]
fn blackchpok_lock(file: &File) -> io::Result<()> {
    use std::{os::fd::AsRawFd, os::raw::c_int};
    extern "C" { fn flock(fd: c_int, operation: c_int) -> c_int; }
    const BLACKCHPOK_LOCK_EX: c_int = 2;
    const BLACKCHPOK_LOCK_NB: c_int = 4;
    // SAFETY: owned live descriptor, documented Linux/macOS flock ABI.
    // No pointer, buffer or transferred ownership; File closes on drop.
    if unsafe { flock(file.as_raw_fd(), BLACKCHPOK_LOCK_EX | BLACKCHPOK_LOCK_NB) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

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

/// Private WAL handle with an exclusive mutable borrow of its lease. No raw
/// File or WAL accessor escapes; drop the session before releasing the lease.
pub struct BlackChpokLeasedWal<'a> {
    wal: BlackChpokReviewWal,
    _lease: &'a mut BlackChpokStorageLease,
}

impl BlackChpokStorageLease {
    pub fn blackchpok_claim(root: &Path) -> io::Result<Self> {
        if !cfg!(any(windows, target_os = "linux", target_os = "macos")) {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "native storage lease unavailable"));
        }
        let root = blackchpok_checked_root(root)?;
        let path = root.join(BLACKCHPOK_LEASE_NAME);
        let before = match fs::symlink_metadata(&path) {
            Ok(info) => { blackchpok_regular(&info)?; Some(info) }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        let mut options = blackchpok_options(true);
        // Never truncate. Concurrent cooperating first opens share one inode
        // on Unix; only the winner can acquire the nonblocking kernel lock.
        options.create(true);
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
    struct BlackChpokTestRoot(PathBuf);
    impl BlackChpokTestRoot {
        fn blackchpok_new() -> Self {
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
}
