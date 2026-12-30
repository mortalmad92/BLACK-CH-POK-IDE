//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-EXPLORER-CACHE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded immutable local public snapshot cache, exact independent pin.
//! INVARIANT: no latest selection, overwrite, deletion, fallback or live assertion.
//! BOUNDARY: trusted dedicated local directory, existing cooperating storage lease;
//! Windows ACLs and independent pin retention are operator responsibilities.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]

use std::{io, path::Path};
use aws_lc_rs::digest::{digest, SHA384};
use blackchpok_chain_core::blackchpok_checkpoint_store::{
    blackchpok_store_candidate, blackchpok_read_candidate_bounded,
    blackchpok_resync_candidate, BlackChpokCheckpointError,
};
use blackchpok_crypto::blackchpok_storage_lease::{
    BlackChpokStorageLease,
    blackchpok_phase_block_store::BLACKCHPOK_PHASE_STORE_MAX_HEIGHT,
};

pub const BLACKCHPOK_EXPLORER_CACHE_MAX: usize = 1024;
const BLACKCHPOK_CACHE_SCOPE: &[u8] = b"BLACKCHPOK:EXPLORER:CACHE:v1\0";

// Height zero also has a snapshot. Cache records are independent of the
// archive journal, and have at most MAX_HEIGHT + 1 possible names.
fn blackchpok_revision(height: u64) -> io::Result<u64> {
    if height > BLACKCHPOK_PHASE_STORE_MAX_HEIGHT {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(height + 2)
}

fn blackchpok_storage_error(error: BlackChpokCheckpointError) -> io::Error {
    // Preserve I/O categories without leaking local paths or raw data.
    let kind = match error {
        BlackChpokCheckpointError::Io(kind) | BlackChpokCheckpointError::Uncertain(kind) => kind,
        BlackChpokCheckpointError::AlreadyExists => io::ErrorKind::AlreadyExists,
        _ => io::ErrorKind::InvalidData,
    };
    kind.into()
}

pub fn blackchpok_check_paths(root: &Path, archive: &Path, anchor: &Path, config: &Path) -> io::Result<()> {
    if ![root, archive, anchor, config].iter().all(|p| p.is_absolute()) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let root = root.canonicalize()?;
    for path in [archive, anchor, config] {
        let path = path.canonicalize()?;
        if root.starts_with(&path) || path.starts_with(&root) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
    }
    Ok(())
}

// Reserve immutable record 1 for the cache domain and exact public genesis.
// Never initialize a nonempty foreign store or change the pinned scope.
fn blackchpok_scope(root: &Path, genesis: &[u8;48], initialize: bool) -> io::Result<()> {
    if *genesis == [0;48] { return Err(io::ErrorKind::InvalidInput.into()); }
    let mut expected = BLACKCHPOK_CACHE_SCOPE.to_vec();
    expected.extend_from_slice(genesis);
    match blackchpok_read_candidate_bounded(root, 1, expected.len()) {
        Ok(actual) if actual == expected => Ok(()),
        Err(BlackChpokCheckpointError::Io(io::ErrorKind::NotFound)) if initialize => {
            for entry in std::fs::read_dir(root)? {
                if entry?.file_name() != std::ffi::OsStr::new("blackchpok_storage.lock") {
                    return Err(io::ErrorKind::InvalidData.into());
                }
            }
            blackchpok_store_candidate(root, 1, &expected).map_err(blackchpok_storage_error)?;
            Ok(())
        }
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}

fn blackchpok_check_header(bytes: &[u8], genesis: &[u8;48], height: u64) -> io::Result<()> {
    use std::fmt::Write as _;
    let mut hash = String::with_capacity(96);
    for byte in genesis { write!(&mut hash, "{byte:02x}").map_err(|_| io::ErrorKind::InvalidData)?; }
    let prefix = format!(concat!(
        "{{\"schema\":\"blackchpok-explorer-review-v1\",",
        "\"freshness\":\"retained-only\",\"live\":false,",
        "\"genesis_sha384\":\"{}\",\"height\":{},"),
        hash, height);
    if !bytes.starts_with(prefix.as_bytes()) { return Err(io::ErrorKind::InvalidData.into()); }
    Ok(())
}

/// Internal native producer only: bytes are generated directly from the
/// verified observer, never accepted as a peer-provided cache write.
/// Duplicate exact bytes may be re-synced, not rewritten. A conflict or
/// partial file is retained untouched for explicit operator reconciliation.
pub fn blackchpok_publish(root: &Path, archive: &Path, anchor: &Path, config: &Path,
    genesis: &[u8;48], height: u64, bytes: &[u8]) -> io::Result<()> {
    let revision = blackchpok_revision(height)?;
    if bytes.is_empty() || bytes.len() > BLACKCHPOK_EXPLORER_CACHE_MAX {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    blackchpok_check_header(bytes, genesis, height)?;
    blackchpok_check_paths(root, archive, anchor, config)?;
    let _lease = blackchpok_claim_cache(root,true)?;
    blackchpok_scope(root, genesis, true)?;
    match blackchpok_store_candidate(root, revision, bytes) {
        Ok(_) => {}
        Err(BlackChpokCheckpointError::AlreadyExists) => {
            blackchpok_resync_candidate(root, revision, bytes).map_err(blackchpok_storage_error)?;
        }
        Err(error) => return Err(blackchpok_storage_error(error)),
    }
    let actual = blackchpok_read_candidate_bounded(root, revision, BLACKCHPOK_EXPLORER_CACHE_MAX)
        .map_err(blackchpok_storage_error)?;
    if actual != bytes { return Err(io::ErrorKind::InvalidData.into()); }
    Ok(())
}

/// Offline read: the full snapshot digest must have been independently
/// retained from a trusted producer. It is not taken from the cache or
/// a network response. An old deliberately selected pin remains historical.
pub fn blackchpok_read(root: &Path, genesis: [u8;48], height: u64, expected: [u8;48]) -> io::Result<Vec<u8>> {
    let revision = blackchpok_revision(height)?;
    if !root.is_absolute() || expected == [0;48] {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // A read of an unprovisioned cache must not create a lock marker.
    let _lease = blackchpok_claim_cache(root,false)?;
    blackchpok_scope(root, &genesis, false)?;
    let bytes = blackchpok_read_candidate_bounded(root, revision, BLACKCHPOK_EXPLORER_CACHE_MAX)
        .map_err(blackchpok_storage_error)?;
    if digest(&SHA384, &bytes).as_ref() != expected.as_slice() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    blackchpok_check_header(&bytes, &genesis, height)?;
    Ok(bytes)
}


// Verify an already published exact view without any write, resync or
// repair. A concurrent cooperating reader can briefly own the cache
// lease. Retry only that native lock contention, never bad data or a
// missing record. The bounded wait also applies at cooperative shutdown.
pub(crate) fn blackchpok_verify_published(root:&Path,genesis:[u8;48],height:u64,bytes:&[u8])->io::Result<()>{
    if bytes.is_empty()||bytes.len()>BLACKCHPOK_EXPLORER_CACHE_MAX{
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let expected:[u8;48]=digest(&SHA384,bytes).as_ref().try_into()
        .map_err(|_|io::ErrorKind::InvalidData)?;
    let actual=blackchpok_read(root,genesis,height,expected)?;
    if actual!=bytes{return Err(io::ErrorKind::InvalidData.into());}
    Ok(())
}

// Only retry acquisition of the cache lease, before any snapshot
// read or write. In particular an uncertain publication or failed
// validation is never converted into a retry. Consensus and archive
// leases retain their original fail-fast behavior.
fn blackchpok_claim_cache(root:&Path,provision:bool)->io::Result<BlackChpokStorageLease>{
    blackchpok_retry_cache_claim(||if provision{BlackChpokStorageLease::blackchpok_claim(root)}
        else{BlackChpokStorageLease::blackchpok_claim_existing(root)},
        ||std::thread::sleep(std::time::Duration::from_millis(25)))
}
fn blackchpok_retry_cache_claim<T>(mut claim:impl FnMut()->io::Result<T>,mut wait:impl FnMut())->io::Result<T>{
    for attempt in 0..=10{
        match claim(){
            Err(error) if attempt<10&&blackchpok_cache_contended(&error)=>wait(),
            result=>return result,
        }
    }
    unreachable!("bounded cache acquisition")
}

fn blackchpok_cache_contended(error:&io::Error)->bool{
    if error.kind()==io::ErrorKind::WouldBlock{return true;}
    // Windows exclusive share-mode-zero cache marker. Do not retry
    // AccessDenied, missing files, invalid data, or other I/O failures.
    #[cfg(windows)]
    if matches!(error.raw_os_error(),Some(32|33)){return true;}
    false
}

#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    use std::cell::Cell;
    #[test]
    fn blackchpok_cache_contention_retries_only_before_acquisition(){
        let attempts=Cell::new(0);
        let waits=Cell::new(0);
        let result=blackchpok_retry_cache_claim(||{
            attempts.set(attempts.get()+1);
            if attempts.get()<3{Err(io::ErrorKind::WouldBlock.into())}else{Ok(7)}
        },||waits.set(waits.get()+1)).unwrap();
        assert_eq!((result,attempts.get(),waits.get()),(7,3,2));
        attempts.set(0);waits.set(0);
        let error=blackchpok_retry_cache_claim(||{
            attempts.set(attempts.get()+1);
            Err::<(),_>(io::ErrorKind::WouldBlock.into())
        },||waits.set(waits.get()+1)).unwrap_err();
        assert_eq!(error.kind(),io::ErrorKind::WouldBlock);
        assert_eq!((attempts.get(),waits.get()),(11,10));
        for kind in [io::ErrorKind::InvalidData,io::ErrorKind::PermissionDenied,io::ErrorKind::NotFound]{
            attempts.set(0);waits.set(0);
            let error=blackchpok_retry_cache_claim(||{
                attempts.set(attempts.get()+1);Err::<(),_>(kind.into())
            },||waits.set(waits.get()+1)).unwrap_err();
            assert_eq!(error.kind(),kind);
            assert_eq!((attempts.get(),waits.get()),(1,0));
        }
    }
}
