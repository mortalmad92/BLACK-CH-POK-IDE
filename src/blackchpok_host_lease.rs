//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-HOST-LEASE; STATE=IMPLEMENTED_UNVERIFIED
//! BLACKCHPOK_AI: PURPOSE=Enforce one cooperating process per application role in Windows.
//! BLACKCHPOK_AI: INVARIANT=Fixed global names; no disk lock, process killing or authority grant.
//! BLACKCHPOK_AI: BOUNDARY=WINDOWS_KERNEL_OBJECT; not hardware attestation or Sybil resistance.
//! BLACKCHPOK_AI: HANDOFF=docs/blackchpok_handoff.md

use std::{ffi::c_void, io, os::windows::io::{FromRawHandle, OwnedHandle}, ptr};

const BLACKCHPOK_ERROR_ALREADY_EXISTS: u32 = 183;

// Names remain stable across versions, profiles, networks and installation paths.
#[derive(Clone, Copy)]
pub(crate) enum BlackChpokHostRole {
    Ide,
    #[allow(dead_code)]
    Chain,
    #[allow(dead_code)]
    LightNode,
    #[allow(dead_code)]
    OptionalStorage,
}

impl BlackChpokHostRole {
    fn blackchpok_name(self) -> &'static str {
        match self {
            Self::Ide => r"Global\BlackChpok.HostLease.IDE",
            Self::Chain => r"Global\BlackChpok.HostLease.Chain",
            Self::LightNode => r"Global\BlackChpok.HostLease.LightNode",
            Self::OptionalStorage => r"Global\BlackChpok.HostLease.OptionalStorage",
        }
    }
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateMutexW(attributes: *const c_void, initial_owner: i32, name: *const u16) -> *mut c_void;
    fn GetLastError() -> u32;
    fn SetLastError(code: u32);
}

// The object lifetime, not thread ownership, is the lease. No wait or ReleaseMutex.
pub(crate) struct BlackChpokHostLease {
    _handle: OwnedHandle,
}

impl BlackChpokHostLease {
    pub(crate) fn blackchpok_claim(role: BlackChpokHostRole) -> io::Result<Self> {
        Self::blackchpok_claim_named(role.blackchpok_name())
    }

    fn blackchpok_claim_named(name: &str) -> io::Result<Self> {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: wide is NUL terminated and live throughout the call. Null security
        // attributes use the default OS DACL and create a non-inheritable handle.
        // Read last error immediately, before any other OS call.
        let (handle, code) = unsafe {
            SetLastError(0);
            let handle = CreateMutexW(ptr::null(), 0, wide.as_ptr());
            (handle, GetLastError())
        };
        if handle.is_null() {
            return Err(io::Error::from_raw_os_error(code as i32));
        }
        // SAFETY: CreateMutexW returned a non-null owned kernel handle, transferred
        // exactly once. OwnedHandle closes it on every return path.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
        if code == BLACKCHPOK_ERROR_ALREADY_EXISTS {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "BlackChpok application role is already running"));
        }
        if code != 0 {
            return Err(io::Error::from_raw_os_error(code as i32));
        }
        Ok(Self { _handle: handle })
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static BLACKCHPOK_TEST_SEQUENCE: AtomicU64 = AtomicU64::new(0);

    fn blackchpok_test_name() -> String {
        format!(r"Global\BlackChpok.HostLease.Test.{}.{}", std::process::id(),
            BLACKCHPOK_TEST_SEQUENCE.fetch_add(1, Ordering::Relaxed))
    }

    #[test]
    fn blackchpok_roles_have_distinct_stable_global_names() {
        let names = [BlackChpokHostRole::Ide, BlackChpokHostRole::Chain, BlackChpokHostRole::LightNode]
            .map(BlackChpokHostRole::blackchpok_name);
        assert_eq!(names, [r"Global\BlackChpok.HostLease.IDE", r"Global\BlackChpok.HostLease.Chain",
            r"Global\BlackChpok.HostLease.LightNode"]);
    }

    #[test]
    fn blackchpok_duplicate_refused_and_release_allows_restart() {
        let name = blackchpok_test_name();
        let first = BlackChpokHostLease::blackchpok_claim_named(&name).unwrap();
        assert!(matches!(BlackChpokHostLease::blackchpok_claim_named(&name),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists));
        drop(first);
        assert!(BlackChpokHostLease::blackchpok_claim_named(&name).is_ok());
    }

    #[test]
    fn blackchpok_independent_leases_can_coexist() {
        let first = blackchpok_test_name();
        let second = blackchpok_test_name();
        let _one = BlackChpokHostLease::blackchpok_claim_named(&first).unwrap();
        let _two = BlackChpokHostLease::blackchpok_claim_named(&second).unwrap();
    }
}
