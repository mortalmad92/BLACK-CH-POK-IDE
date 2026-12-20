//! Shared read-only hardware observations and conservative weight budgets.
//! Platform ABI calls isolated here; no process execution, network or allocation.
#![deny(unsafe_op_in_unsafe_fn)]

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostMemory {
    pub total_bytes: Option<u64>,
    pub available_bytes: Option<u64>,
}
impl HostMemory {
    /// Host observation, not a process/cgroup/quota allocation guarantee.
    pub fn detect() -> Self { platform_memory() }
    pub fn remaining_after(self, reserve: u64) -> Option<u64> {
        self.available_bytes.map(|n| n.saturating_sub(reserve))
    }
    fn checked(total: u64, available: Option<u64>) -> Self {
        if total == 0 { return Self::default(); }
        Self { total_bytes: Some(total), available_bytes: available.filter(|n| *n <= total) }
    }
}
#[cfg(any(target_os="linux",test))]
fn linux_memory(text: &str) -> HostMemory {
    fn field(text: &str, name: &str) -> Option<u64> {
        let mut values = text.lines().filter_map(|l| l.strip_prefix(name));
        let line = values.next()?;
        if values.next().is_some() { return None; }
        let mut parts = line.split_whitespace();
        let n = parts.next()?.parse::<u64>().ok()?;
        if parts.next()? != "kB" || parts.next().is_some() { return None; }
        n.checked_mul(1024)
    }
    let Some(total) = field(text, "MemTotal:") else { return HostMemory::default(); };
    // Never substitute MemFree or swap for MemAvailable.
    HostMemory::checked(total, field(text, "MemAvailable:"))
}
#[cfg(target_os="linux")]
fn platform_memory() -> HostMemory {
    use std::io::Read;
    let Ok(file) = std::fs::File::open("/proc/meminfo") else { return HostMemory::default(); };
    let mut text = String::new();
    if file.take(65537).read_to_string(&mut text).is_err() || text.len() > 65536 {
        return HostMemory::default();
    }
    linux_memory(&text)
}
#[cfg(windows)]
mod windows {
    #[repr(C)]
    struct MemoryStatusEx {
        length: u32, memory_load: u32,
        total_phys: u64, avail_phys: u64,
        total_page_file: u64, avail_page_file: u64,
        total_virtual: u64, avail_virtual: u64, avail_extended_virtual: u64,
    }
    #[link(name="kernel32")]
    extern "system" {
        fn GlobalMemoryStatusEx(status: *mut MemoryStatusEx) -> i32;
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn GetDiskFreeSpaceExW(root: *const u16, available: *mut u64, total: *mut u64, free: *mut u64) -> i32;
    }
    pub(super) fn memory() -> super::HostMemory {
        let mut s = MemoryStatusEx {
            length: std::mem::size_of::<MemoryStatusEx>() as u32, memory_load: 0,
            total_phys: 0, avail_phys: 0, total_page_file: 0, avail_page_file: 0,
            total_virtual: 0, avail_virtual: 0, avail_extended_virtual: 0,
        };
        // SAFETY: documented C layout, initialized writable stack object,
        // correct length; synchronous call does not retain the pointer.
        if unsafe { GlobalMemoryStatusEx(&mut s) } == 0 { return super::HostMemory::default(); }
        super::HostMemory::checked(s.total_phys, Some(s.avail_phys))
    }
    pub(super) fn disk(drive: u8) -> Option<super::StorageSpace> {
        if !drive.is_ascii_alphabetic() { return None; }
        let root = [u16::from(drive.to_ascii_uppercase()), 58, 92, 0];
        // SAFETY: fixed NUL-terminated UTF-16 drive root.
        if unsafe { GetDriveTypeW(root.as_ptr()) } != 3 { return None; }
        let (mut available, mut total, mut free) = (0u64, 0u64, 0u64);
        // SAFETY: root and distinct writable u64 outputs live for the call.
        if unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut available, &mut total, &mut free) } == 0 { return None; }
        if total == 0 || available > total || available > free { return None; }
        Some(super::StorageSpace { available_to_caller: available, total_to_caller: total })
    }
}
#[cfg(windows)]
fn platform_memory() -> HostMemory { windows::memory() }
#[cfg(target_os="macos")]
fn platform_memory() -> HostMemory {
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
    if rc != 0 || len != std::mem::size_of::<u64>() { return HostMemory::default(); }
    // Physical/unified total is not currently available memory.
    HostMemory::checked(total, None)
}
#[cfg(not(any(windows,target_os="linux",target_os="macos")))]
fn platform_memory() -> HostMemory { HostMemory::default() }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StorageSpace {
    pub available_to_caller: u64,
    pub total_to_caller: u64,
}
/// Explicit Windows fixed-drive root only, no UNC or arbitrary paths.
/// Capacity alone does not identify SSD/NVMe or establish performance.
pub fn fixed_drive_space(drive: u8) -> Option<StorageSpace> {
    #[cfg(windows)] { windows::disk(drive) }
    #[cfg(not(windows))] { let _ = drive; None }
}

/// Verified caller-supplied budgets AFTER KV, scratch, overhead and user reserve.
/// Never include swap or SSD; shared/unified memory is counted once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeightMemory {
    Discrete { cpu: Option<u64>, gpu: Option<u64> },
    Unified { shared: Option<u64> },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeightPlan {
    Gpu { bytes: u64 }, Cpu { bytes: u64 }, Split { gpu: u64, cpu: u64 },
    Shared { bytes: u64 }, Insufficient, Unknown,
}
/// Byte feasibility only; no tensor placement, loading or allocation authority.
pub fn plan_weights(bytes: u64, memory: WeightMemory) -> Option<WeightPlan> {
    if bytes == 0 { return None; }
    Some(match memory {
        WeightMemory::Unified { shared: Some(n) } =>
            if bytes <= n { WeightPlan::Shared { bytes } } else { WeightPlan::Insufficient },
        WeightMemory::Unified { shared: None } => WeightPlan::Unknown,
        WeightMemory::Discrete { cpu, gpu } => {
            if gpu.is_some_and(|n| n >= bytes) { WeightPlan::Gpu { bytes } }
            else if let (Some(c), Some(g)) = (cpu, gpu) {
                let remaining = bytes - g;
                if remaining > c { WeightPlan::Insufficient }
                else if g == 0 { WeightPlan::Cpu { bytes } }
                else { WeightPlan::Split { gpu: g, cpu: remaining } }
            } else if cpu.is_some_and(|n| n >= bytes) { WeightPlan::Cpu { bytes } }
            else { WeightPlan::Unknown }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn linux_memory_validates_units_duplicates_and_no_swap() {
        let m = linux_memory("MemTotal: 16384 kB\nMemFree: 9 kB\nMemAvailable: 8192 kB\nSwapFree: 999999 kB\n");
        assert_eq!(m.total_bytes, Some(16384*1024));
        assert_eq!(m.available_bytes, Some(8192*1024));
        assert_eq!(m.remaining_after(9000*1024), Some(0));
        assert_eq!(linux_memory("MemTotal: 2 kB\nMemFree: 1 kB\n").available_bytes, None);
        assert_eq!(linux_memory("MemTotal: 2 kB\nMemAvailable: 3 kB\n").available_bytes, None);
        assert_eq!(linux_memory("MemTotal: 2 kB\nMemTotal: 2 kB\n").total_bytes, None);
        assert_eq!(linux_memory("MemTotal: 18446744073709551615 kB\n").total_bytes, None);
        assert_eq!(linux_memory("MemTotal: 2 MB\n").total_bytes, None);
    }
    #[test]
    fn host_observation_and_fixed_drive_refuse_invalid_input() {
        let m = HostMemory::detect();
        if let Some(a) = m.available_bytes { assert!(a <= m.total_bytes.unwrap()); }
        assert_eq!(fixed_drive_space(b'/'), None);
        #[cfg(not(windows))] assert_eq!(fixed_drive_space(b'C'), None);
    }
    #[test]
    fn weight_budgets_distinguish_shared_unknown_and_discrete() {
        use WeightMemory::*;
        use WeightPlan::*;
        assert_eq!(plan_weights(12, Discrete { cpu: Some(8), gpu: Some(7) }), Some(Split { gpu:7,cpu:5 }));
        assert_eq!(plan_weights(12, Discrete { cpu: Some(8), gpu: Some(3) }), Some(Insufficient));
        assert_eq!(plan_weights(12, Discrete { cpu: Some(12), gpu: None }), Some(Cpu { bytes:12 }));
        assert_eq!(plan_weights(12, Discrete { cpu: None, gpu: Some(12) }), Some(Gpu { bytes:12 }));
        assert_eq!(plan_weights(12, Discrete { cpu: Some(8), gpu: None }), Some(Unknown));
        assert_eq!(plan_weights(12, Unified { shared: Some(8) }), Some(Insufficient));
        assert_eq!(plan_weights(12, Unified { shared: Some(12) }), Some(Shared { bytes:12 }));
        assert_eq!(plan_weights(12, Unified { shared: None }), Some(Unknown));
        assert_eq!(plan_weights(u64::MAX, Discrete { cpu: Some(u64::MAX), gpu: Some(u64::MAX-1) }),
                   Some(Split { gpu:u64::MAX-1,cpu:1 }));
        assert_eq!(plan_weights(0, Unified { shared: Some(12) }), None);
    }
}
