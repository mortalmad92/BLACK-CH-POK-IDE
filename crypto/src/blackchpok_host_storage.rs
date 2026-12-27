//! First-party material under BCCL-1.0; see LICENSE.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-HOST-STORAGE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: one cooperative optional storage operation across native roles.
//! INVARIANT: no optional owner may share this host slot; never block primary role startup.
//! BOUNDARY: protected native host namespace; not a global physical RAM/disk quota.
//! HANDOFF: docs/blackchpok_handoff.md
#[cfg(windows)]
#[allow(unsafe_code)]
#[path="../../src/blackchpok_host_lease.rs"]
mod blackchpok_host_lease;
#[cfg(any(target_os="linux",target_os="macos"))]
#[path="../../src/blackchpok_unix_host_lease.rs"]
mod blackchpok_host_lease;

pub struct BlackChpokHostStorageLease{
    #[cfg(any(windows,target_os="linux",target_os="macos"))]
    _lease:blackchpok_host_lease::BlackChpokHostLease,
}
impl BlackChpokHostStorageLease{
    pub fn blackchpok_claim()->std::io::Result<Self>{
        #[cfg(any(windows,target_os="linux",target_os="macos"))]
        {
            use blackchpok_host_lease::{BlackChpokHostLease,BlackChpokHostRole};
            Ok(Self{_lease:BlackChpokHostLease::blackchpok_claim(BlackChpokHostRole::OptionalStorage)?})
        }
        #[cfg(not(any(windows,target_os="linux",target_os="macos")))]
        {Err(std::io::ErrorKind::Unsupported.into())}
    }
}
