//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-HOST-MEMORY; STATE=IMPLEMENTED_UNVERIFIED
//! Provenance: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, rust/blackchpok_resources.rs.
//! Read-only host observation, not cgroup/quota/allocator admission.
//! Reuse the bounded parser and platform ABI; no polling, Python or process execution.
#![deny(unsafe_op_in_unsafe_fn)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlackChpokHostMemory {
    pub total_bytes: Option<u64>,
    pub available_bytes: Option<u64>,
}
impl BlackChpokHostMemory {
    /// Host observation, not a process/cgroup/quota allocation guarantee.
    pub fn blackchpok_detect() -> Self { blackchpok_platform_memory() }
    pub fn blackchpok_remaining_after(self, reserve: u64) -> Option<u64> {
        self.available_bytes.map(|n| n.saturating_sub(reserve))
    }
    fn blackchpok_checked(total: u64, available: Option<u64>) -> Self {
        if total == 0 { return Self::default(); }
        Self { total_bytes: Some(total), available_bytes: available.filter(|n| *n <= total) }
    }
}
#[cfg(any(target_os="linux",test))]
fn blackchpok_linux_memory(text: &str) -> BlackChpokHostMemory {
    fn blackchpok_field(text: &str, name: &str) -> Option<u64> {
        let mut values = text.lines().filter_map(|l| l.strip_prefix(name));
        let line = values.next()?;
        if values.next().is_some() { return None; }
        let mut parts = line.split_whitespace();
        let n = parts.next()?.parse::<u64>().ok()?;
        if parts.next()? != "kB" || parts.next().is_some() { return None; }
        n.checked_mul(1024)
    }
    let Some(total) = blackchpok_field(text, "MemTotal:") else { return BlackChpokHostMemory::default(); };
    // Never substitute MemFree or swap for MemAvailable.
    BlackChpokHostMemory::blackchpok_checked(total, blackchpok_field(text, "MemAvailable:"))
}
#[cfg(target_os="linux")]
fn blackchpok_platform_memory() -> BlackChpokHostMemory {
    use std::io::Read;
    let Ok(file) = std::fs::File::open("/proc/meminfo") else { return BlackChpokHostMemory::default(); };
    let mut text = String::new();
    if file.take(65537).read_to_string(&mut text).is_err() || text.len() > 65536 {
        return BlackChpokHostMemory::default();
    }
    blackchpok_linux_memory(&text)
}

#[cfg(windows)]
mod blackchpok_windows {
    #[repr(C)]
    struct BlackChpokMemoryStatusEx {
        length: u32, memory_load: u32,
        total_phys: u64, avail_phys: u64,
        total_page_file: u64, avail_page_file: u64,
        total_virtual: u64, avail_virtual: u64, avail_extended_virtual: u64,
    }

    #[link(name="kernel32")]
    extern "system" {
        fn GlobalMemoryStatusEx(status: *mut BlackChpokMemoryStatusEx) -> i32;
    }
    pub(super) fn blackchpok_memory() -> super::BlackChpokHostMemory {
        let mut s = BlackChpokMemoryStatusEx {
            length: std::mem::size_of::<BlackChpokMemoryStatusEx>() as u32, memory_load: 0,
            total_phys: 0, avail_phys: 0, total_page_file: 0, avail_page_file: 0,
            total_virtual: 0, avail_virtual: 0, avail_extended_virtual: 0,
        };
        // SAFETY: documented C layout, initialized writable stack object,
        // correct length; synchronous call does not retain the pointer.
        if unsafe { GlobalMemoryStatusEx(&mut s) } == 0 { return super::BlackChpokHostMemory::default(); }
        super::BlackChpokHostMemory::blackchpok_checked(s.total_phys, Some(s.avail_phys))
    }

}
#[cfg(windows)]
fn blackchpok_platform_memory() -> BlackChpokHostMemory { blackchpok_windows::blackchpok_memory() }
#[cfg(target_os="macos")]
fn blackchpok_platform_memory() -> BlackChpokHostMemory {
    use std::ffi::{c_char, c_int, c_void};
    extern "C" {
        fn sysctlbyname(name: *const c_char, oldp: *mut c_void, oldlenp: *mut usize,
                        newp: *mut c_void, newlen: usize) -> c_int;
    }
    let mut total = 0u64;
    let mut len = std::mem::size_of::<u64>();
    // SAFETY: fixed NUL-terminated key, initialized u64 and its size;
    // null write pointer and zero write length make this read-only.
    let rc = unsafe { sysctlbyname(c"hw.memsize".as_ptr(), (&mut total as *mut u64).cast(),
                                  &mut len, std::ptr::null_mut(), 0) };
    if rc != 0 || len != std::mem::size_of::<u64>() { return BlackChpokHostMemory::default(); }
    // Physical/unified total is not currently available memory.
    BlackChpokHostMemory::blackchpok_checked(total, None)
}
#[cfg(not(any(windows,target_os="linux",target_os="macos")))]
fn blackchpok_platform_memory() -> BlackChpokHostMemory { BlackChpokHostMemory::default() }


#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    #[test]
    fn blackchpok_linux_memory_validates_units_duplicates_and_no_swap() {
        let m = blackchpok_linux_memory("MemTotal: 16384 kB\nMemFree: 9 kB\nMemAvailable: 8192 kB\nSwapFree: 999999 kB\n");
        assert_eq!(m.total_bytes, Some(16384*1024));
        assert_eq!(m.available_bytes, Some(8192*1024));
        assert_eq!(m.blackchpok_remaining_after(9000*1024), Some(0));
        assert_eq!(blackchpok_linux_memory("MemTotal: 2 kB\nMemFree: 1 kB\n").available_bytes, None);
        assert_eq!(blackchpok_linux_memory("MemTotal: 2 kB\nMemAvailable: 3 kB\n").available_bytes, None);
        assert_eq!(blackchpok_linux_memory("MemTotal: 2 kB\nMemTotal: 2 kB\n").total_bytes, None);
        assert_eq!(blackchpok_linux_memory("MemTotal: 18446744073709551615 kB\n").total_bytes, None);
        assert_eq!(blackchpok_linux_memory("MemTotal: 2 MB\n").total_bytes, None);
    }

    #[test]
    fn blackchpok_live_memory_observation_is_conservative(){
        let m=BlackChpokHostMemory::blackchpok_detect();
        if let Some(available)=m.available_bytes{
            assert!(m.total_bytes.is_some_and(|total|available<=total));
        }
    }
}
