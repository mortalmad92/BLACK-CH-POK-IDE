//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-HOST-LEASE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: fixed cross-user role lease on a protected local Unix filesystem.
//! INVARIANT: never create, write, unlink or replace the provisioned marker.
//! BOUNDARY: trusted administrator, stable local mount namespace; no fallback.
//! HANDOFF: docs/blackchpok_handoff.md
#[path = "blackchpok_unix_lock.rs"]
pub(crate) mod blackchpok_unix_lock;
use std::{fs::{self, File, Metadata}, io, os::unix::fs::MetadataExt, path::Path};

#[derive(Clone, Copy)]
pub(crate) enum BlackChpokHostRole { Ide, Chain, LightNode, OptionalStorage }

impl BlackChpokHostRole {
    fn blackchpok_name(self) -> &'static str {
        match self {
            Self::Ide => "blackchpok_ide.lock",
            Self::Chain => "blackchpok_chain.lock",
            Self::LightNode => "blackchpok_light_node.lock",
            Self::OptionalStorage => "blackchpok_optional_storage.lock",
        }
    }
}

pub(crate) struct BlackChpokHostLease { _file: File }

fn blackchpok_invalid() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "BlackChpok host lease requires protected system provisioning")
}

fn blackchpok_marker(meta: &Metadata) -> io::Result<()> {
    if !meta.is_file() || meta.uid() != 0 || meta.nlink() != 1
        || meta.mode() & 0o7777 != 0o444 || meta.len() != 0 {
        return Err(blackchpok_invalid());
    }
    Ok(())
}

impl BlackChpokHostLease {
    pub(crate) fn blackchpok_claim(role: BlackChpokHostRole) -> io::Result<Self> {
        #[cfg(target_os = "linux")]
        let root = Path::new("/run/blackchpok");
        #[cfg(target_os = "macos")]
        let root = Path::new("/private/etc/blackchpok");
        // Fixed canonical system path, no environment or profile override.
        // Reject symlinks and writable/non-root-owned ancestors.
        for ancestor in root.ancestors() {
            let meta = fs::symlink_metadata(ancestor)?;
            if !meta.is_dir() || meta.uid() != 0 || meta.mode() & 0o022 != 0 {
                return Err(blackchpok_invalid());
            }
        }
        if root.canonicalize()? != root { return Err(blackchpok_invalid()); }
        let path = root.join(role.blackchpok_name());
        let before = fs::symlink_metadata(&path)?;
        blackchpok_marker(&before)?;
        let file = File::open(&path)?;
        let actual = file.metadata()?;
        blackchpok_marker(&actual)?;
        if (before.dev(), before.ino()) != (actual.dev(), actual.ino()) {
            return Err(blackchpok_invalid());
        }
        blackchpok_unix_lock::blackchpok_lock(&file)?;
        let after = fs::symlink_metadata(&path)?;
        blackchpok_marker(&after)?;
        if (after.dev(), after.ino()) != (actual.dev(), actual.ino()) {
            return Err(blackchpok_invalid());
        }
        Ok(Self { _file: file })
    }
}

impl Drop for BlackChpokHostLease {
    fn drop(&mut self){blackchpok_unix_lock::blackchpok_unlock(&self._file);}
}
