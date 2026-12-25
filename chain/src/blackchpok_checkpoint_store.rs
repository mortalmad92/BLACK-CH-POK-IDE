//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-CHECKPOINT-STORE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded create-only storage for isolated review-history candidates.
//! INVARIANT: never overwrite, truncate, remove or choose an existing revision.
//! BOUNDARY: trusted private directory and exclusive cooperating host ownership;
//! not a hostile filesystem sandbox, authenticated journal or finality proof.
//! HANDOFF: docs/blackchpok_handoff.md

use std::{fs::{self, File, Metadata, OpenOptions}, io::{self, Read, Write}, path::{Path, PathBuf}};
use super::blackchpok_chain_replay::BLACKCHPOK_REPLAY_MAX_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokCheckpointError {
    InvalidRoot,
    InvalidRevision,
    InvalidFile,
    Capacity,
    Allocation,
    AlreadyExists,
    Changed,
    Io(io::ErrorKind),
    /// A file may have been partially or completely written; never retry
    /// by replacing it. Preserve evidence and reconcile independently.
    Uncertain(io::ErrorKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokCheckpointSync {
    FileAndDirectorySynced,
    FileSyncedOnly,
}

fn blackchpok_link(metadata: &Metadata) -> bool {
    if metadata.file_type().is_symlink() { return true; }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 { return true; }
    }
    false
}

fn blackchpok_private(metadata: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        metadata.mode() & 0o077 == 0
    }
    #[cfg(not(unix))]
    {
        // On Windows the trusted setup must provision private ACLs.
        // This portable module does not establish or verify those ACLs.
        let _ = metadata;
        true
    }
}

fn blackchpok_root(root: &Path) -> Result<PathBuf, BlackChpokCheckpointError> {
    use BlackChpokCheckpointError as E;
    if !root.is_absolute() { return Err(E::InvalidRoot); }
    let info = fs::symlink_metadata(root).map_err(|e| E::Io(e.kind()))?;
    if !info.is_dir() || blackchpok_link(&info) || !blackchpok_private(&info) {
        return Err(E::InvalidRoot);
    }
    root.canonicalize().map_err(|e| E::Io(e.kind()))
}

fn blackchpok_path(root: &Path, revision: u64) -> Result<PathBuf, BlackChpokCheckpointError> {
    if revision == 0 { return Err(BlackChpokCheckpointError::InvalidRevision); }
    Ok(root.join(format!("blackchpok_review_{revision:016x}.bin")))
}

fn blackchpok_file(info: &Metadata) -> Result<(), BlackChpokCheckpointError> {
    use BlackChpokCheckpointError as E;
    if !info.is_file() || blackchpok_link(info) || !blackchpok_private(info) {
        return Err(E::InvalidFile);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if info.nlink() != 1 { return Err(E::InvalidFile); }
    }
    if info.len() == 0 || info.len() > BLACKCHPOK_REPLAY_MAX_BYTES as u64 {
        return Err(E::Capacity);
    }
    Ok(())
}

/// Store an immutable *candidate*, not an authenticated state. The caller
/// must already hold a trusted private directory and exclusive cooperating
/// storage lease. Validate the history and expected digest before calling.
/// No directory creation, rename, deletion, overwrite or automatic retry.
/// A create/write/sync failure must never lead to blind revision reuse.
pub fn blackchpok_store_candidate(
    root: &Path, revision: u64, bytes: &[u8],
) -> Result<BlackChpokCheckpointSync, BlackChpokCheckpointError> {
    use BlackChpokCheckpointError as E;
    if bytes.is_empty() || bytes.len() > BLACKCHPOK_REPLAY_MAX_BYTES {
        return Err(E::Capacity);
    }
    let root = blackchpok_root(root)?;
    let path = blackchpok_path(&root, revision)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0);
    }
    let mut file = options.open(&path).map_err(|e| {
        if e.kind() == io::ErrorKind::AlreadyExists { E::AlreadyExists }
        else { E::Uncertain(e.kind()) }
    })?;
    file.write_all(bytes).map_err(|e| E::Uncertain(e.kind()))?;
    file.sync_all().map_err(|e| E::Uncertain(e.kind()))?;
    // No success is reported before the requested sync operations return.
    // A successful OS sync does not prove physical power-loss durability.
    #[cfg(unix)]
    {
        File::open(&root).and_then(|dir| dir.sync_all())
            .map_err(|e| E::Uncertain(e.kind()))?;
        Ok(BlackChpokCheckpointSync::FileAndDirectorySynced)
    }
    #[cfg(not(unix))]
    {
        // The std-only path has no verified Windows directory flush.
        // Do not report a stronger persistence level than actually obtained.
        Ok(BlackChpokCheckpointSync::FileSyncedOnly)
    }
}

/// Read exactly one externally selected revision with a hard byte bound.
/// The returned bytes are untrusted until checked against an independent
/// digest and fully replayed. Never enumerate, select latest or fall back.
pub fn blackchpok_read_candidate(
    root: &Path, revision: u64,
) -> Result<Vec<u8>, BlackChpokCheckpointError> {
    blackchpok_read_candidate_bounded(root, revision, BLACKCHPOK_REPLAY_MAX_BYTES)
}

/// Apply a stricter caller-specific byte limit before allocation, retaining
/// the existing absolute replay limit and all file identity checks.
pub fn blackchpok_read_candidate_bounded(
    root: &Path, revision: u64, maximum: usize,
) -> Result<Vec<u8>, BlackChpokCheckpointError> {
    let (_, _, bytes) = blackchpok_open_candidate(root, revision, maximum, false)?;
    Ok(bytes)
}

fn blackchpok_open_candidate(root: &Path, revision: u64, maximum: usize, for_sync: bool)
    -> Result<(PathBuf, File, Vec<u8>), BlackChpokCheckpointError> {
    use BlackChpokCheckpointError as E;
    if maximum == 0 || maximum > BLACKCHPOK_REPLAY_MAX_BYTES { return Err(E::Capacity); }
    let root = blackchpok_root(root)?;
    let path = blackchpok_path(&root, revision)?;
    let before = fs::symlink_metadata(&path).map_err(|e| E::Io(e.kind()))?;
    blackchpok_file(&before)?;
    if before.len() > maximum as u64 { return Err(E::Capacity); }
    let mut options = OpenOptions::new();
    options.read(true).write(for_sync);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Exclusive handle for resync; read-sharing for ordinary inspection.
        // FILE_FLAG_OPEN_REPARSE_POINT.
        options.share_mode(if for_sync { 0 } else { 1 }).custom_flags(0x00200000);
    }
    let mut file = options.open(&path).map_err(|e| E::Io(e.kind()))?;
    let actual = file.metadata().map_err(|e| E::Io(e.kind()))?;
    blackchpok_file(&actual)?;
    if before.len() != actual.len() { return Err(E::Changed); }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if before.dev() != actual.dev() || before.ino() != actual.ino() {
            return Err(E::Changed);
        }
    }
    let len = usize::try_from(actual.len()).map_err(|_| E::Capacity)?;
    if len > maximum { return Err(E::Capacity); }
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(len).map_err(|_| E::Allocation)?;
    bytes.resize(len, 0);
    file.read_exact(&mut bytes).map_err(|e| E::Io(e.kind()))?;
    let mut extra = [0u8;1];
    if file.read(&mut extra).map_err(|e| E::Io(e.kind()))? != 0 {
        return Err(E::Changed);
    }
    let after = file.metadata().map_err(|e| E::Io(e.kind()))?;
    if after.len() != actual.len() { return Err(E::Changed); }
    Ok((root, file, bytes))
}

/// Re-sync an existing exact externally approved candidate under its
/// cooperating exclusive lease. No create, truncate, repair or write.
/// The same bounded checked handle is compared before synchronization.
pub fn blackchpok_resync_candidate(root: &Path, revision: u64, expected: &[u8])
    -> Result<BlackChpokCheckpointSync, BlackChpokCheckpointError> {
    use BlackChpokCheckpointError as E;
    let (root, file, bytes) = blackchpok_open_candidate(root, revision, expected.len(), true)?;
    if bytes != expected { return Err(E::Changed); }
    file.sync_all().map_err(|e| E::Uncertain(e.kind()))?;
    #[cfg(unix)]
    {
        File::open(&root).and_then(|dir| dir.sync_all()).map_err(|e| E::Uncertain(e.kind()))?;
        Ok(BlackChpokCheckpointSync::FileAndDirectorySynced)
    }
    #[cfg(not(unix))]
    {
        let _ = root;
        Ok(BlackChpokCheckpointSync::FileSyncedOnly)
    }
}

#[cfg(test)]
pub(crate) mod blackchpok_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static BLACKCHPOK_TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

    pub(crate) struct BlackChpokTestRoot(pub(crate) PathBuf);
    impl BlackChpokTestRoot {
        pub(crate) fn blackchpok_new() -> Self {
            let base = std::env::temp_dir().canonicalize().unwrap();
            for _ in 0..128 {
                let sequence = BLACKCHPOK_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
                let path = base.join(format!("blackchpok_checkpoint_test_{}_{sequence}", std::process::id()));
                let mut builder = fs::DirBuilder::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    builder.mode(0o700);
                }
                match builder.create(&path) {
                    Ok(()) => return Self(path),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(e) => panic!("create synthetic test root: {e}"),
                }
            }
            panic!("synthetic test root exhausted");
        }
    }
    impl Drop for BlackChpokTestRoot {
        fn drop(&mut self) {
            // Only this test-owned synthetic directory, never product data.
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn blackchpok_create_only_and_read_exact_revision() {
        let root = BlackChpokTestRoot::blackchpok_new();
        let receipt = blackchpok_store_candidate(&root.0, 1, b"first").unwrap();
        #[cfg(unix)]
        assert_eq!(receipt, BlackChpokCheckpointSync::FileAndDirectorySynced);
        #[cfg(not(unix))]
        assert_eq!(receipt, BlackChpokCheckpointSync::FileSyncedOnly);
        blackchpok_store_candidate(&root.0, 2, b"second").unwrap();
        assert_eq!(blackchpok_store_candidate(&root.0, 1, b"replacement"),
            Err(BlackChpokCheckpointError::AlreadyExists));
        assert_eq!(blackchpok_read_candidate(&root.0, 1).unwrap(), b"first");
        assert_eq!(blackchpok_read_candidate(&root.0, 2).unwrap(), b"second");
        assert!(matches!(blackchpok_read_candidate(&root.0, 3), Err(BlackChpokCheckpointError::Io(io::ErrorKind::NotFound))));
    }

    #[test]
    fn blackchpok_invalid_scope_and_bounds_do_not_create() {
        use BlackChpokCheckpointError as E;
        let root = BlackChpokTestRoot::blackchpok_new();
        assert_eq!(blackchpok_store_candidate(&root.0, 0, b"x"), Err(E::InvalidRevision));
        assert_eq!(blackchpok_store_candidate(&root.0, 1, b""), Err(E::Capacity));
        assert_eq!(blackchpok_store_candidate(Path::new("relative"), 1, b"x"), Err(E::InvalidRoot));
        assert!(blackchpok_store_candidate(&root.0.join("missing"), 1, b"x").is_err());
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 0);
    }

    #[test]
    fn blackchpok_oversized_and_empty_files_preserved() {
        use BlackChpokCheckpointError as E;
        let root = BlackChpokTestRoot::blackchpok_new();
        blackchpok_store_candidate(&root.0, 1, b"synthetic").unwrap();
        let path = blackchpok_path(&root.0, 1).unwrap();
        let file = OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(BLACKCHPOK_REPLAY_MAX_BYTES as u64 + 1).unwrap();
        drop(file);
        assert_eq!(blackchpok_read_candidate(&root.0, 1), Err(E::Capacity));
        assert_eq!(blackchpok_store_candidate(&root.0, 1, b"x"), Err(E::AlreadyExists));
        assert_eq!(fs::metadata(&path).unwrap().len(), BLACKCHPOK_REPLAY_MAX_BYTES as u64 + 1);
        let file = OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(0).unwrap();
        drop(file);
        assert_eq!(blackchpok_read_candidate(&root.0, 1), Err(E::Capacity));
        assert_eq!(blackchpok_store_candidate(&root.0, 1, b"x"), Err(E::AlreadyExists));
    }

    #[test]
    fn blackchpok_concurrent_create_has_single_winner() {
        let root = BlackChpokTestRoot::blackchpok_new();
        let results = std::thread::scope(|scope| {
            let handles: Vec<_> = (0u8..8).map(|i| {
                let path = &root.0;
                scope.spawn(move || blackchpok_store_candidate(path, 9, &[i]))
            }).collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect::<Vec<_>>()
        });
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        assert_eq!(results.iter().filter(|r| **r == Err(BlackChpokCheckpointError::AlreadyExists)).count(), 7);
        assert!(blackchpok_read_candidate(&root.0, 9).unwrap()[0] < 8);
    }

    #[cfg(unix)]
    #[test]
    fn blackchpok_refuse_symlinks_hardlinks_and_public_root() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        use BlackChpokCheckpointError as E;
        let root = BlackChpokTestRoot::blackchpok_new();
        blackchpok_store_candidate(&root.0, 1, b"original").unwrap();
        let first = blackchpok_path(&root.0, 1).unwrap();
        let second = blackchpok_path(&root.0, 2).unwrap();
        symlink(&first, &second).unwrap();
        assert_eq!(blackchpok_read_candidate(&root.0, 2), Err(E::InvalidFile));
        assert_eq!(blackchpok_store_candidate(&root.0, 2, b"x"), Err(E::AlreadyExists));
        let third = blackchpok_path(&root.0, 3).unwrap();
        fs::hard_link(&first, &third).unwrap();
        assert_eq!(blackchpok_read_candidate(&root.0, 1), Err(E::InvalidFile));
        let real_child = root.0.join("actual");
        fs::DirBuilder::new().create(&real_child).unwrap();
        fs::set_permissions(&real_child, fs::Permissions::from_mode(0o700)).unwrap();
        let alias = root.0.join("alias");
        symlink(&real_child, &alias).unwrap();
        assert_eq!(blackchpok_store_candidate(&alias, 4, b"x"), Err(E::InvalidRoot));
        fs::set_permissions(&real_child, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(blackchpok_store_candidate(&real_child, 4, b"x"), Err(E::InvalidRoot));
    }

    #[test]
    fn blackchpok_resync_only_exact_existing_candidate() {
        use BlackChpokCheckpointError as E;
        let root = BlackChpokTestRoot::blackchpok_new();
        let sync = blackchpok_store_candidate(&root.0, 1, b"approved").unwrap();
        assert_eq!(blackchpok_resync_candidate(&root.0, 1, b"approved"), Ok(sync));
        assert_eq!(blackchpok_resync_candidate(&root.0, 1, b"rejected"), Err(E::Changed));
        assert_eq!(blackchpok_resync_candidate(&root.0, 1, b"short"), Err(E::Capacity));
        assert_eq!(blackchpok_resync_candidate(&root.0, 2, b"approved"), Err(E::Io(io::ErrorKind::NotFound)));
        assert_eq!(blackchpok_read_candidate(&root.0, 1).unwrap(), b"approved");
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 1);
    }
}
