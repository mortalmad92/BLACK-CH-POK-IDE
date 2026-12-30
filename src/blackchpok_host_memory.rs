//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-HOST-MEMORY; STATE=IMPLEMENTED_UNVERIFIED
//! Provenance: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, rust/blackchpok_resources.rs.
//! Read-only host observation, not cgroup/quota/allocator admission.
//! Reuse bounded platform observations and historical pacing policy; no Python or process execution.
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

    #[repr(C)]
    struct BlackChpokFileTime{low:u32,high:u32}
    impl BlackChpokFileTime{
        fn blackchpok_ticks(&self)->u64{(u64::from(self.high)<<32)|u64::from(self.low)}
    }
    #[link(name="kernel32")]
    extern "system" {
        fn GetSystemTimes(idle:*mut BlackChpokFileTime,kernel:*mut BlackChpokFileTime,user:*mut BlackChpokFileTime)->i32;
        fn GlobalMemoryStatusEx(status: *mut BlackChpokMemoryStatusEx) -> i32;
    }
    pub(super) fn blackchpok_cpu_times()->Option<super::BlackChpokCpuTimes>{
        let zero=||BlackChpokFileTime{low:0,high:0};
        let (mut idle,mut kernel,mut user)=(zero(),zero(),zero());
        // SAFETY: documented FILETIME ABI; three distinct initialized
        // writable stack outputs; kernel includes idle time.
        if unsafe{GetSystemTimes(&mut idle,&mut kernel,&mut user)}==0{return None;}
        let total=kernel.blackchpok_ticks().checked_add(user.blackchpok_ticks())?;
        let idle=idle.blackchpok_ticks();
        if idle>total{return None;}
        Some(super::BlackChpokCpuTimes{total,idle})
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


/// Aggregate CPU counters. Do not treat a single sample as utilization.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokCpuTimes{total:u64,idle:u64}
impl BlackChpokCpuTimes{
    pub fn blackchpok_detect()->Option<Self>{
        #[cfg(windows)]{blackchpok_windows::blackchpok_cpu_times()}
        #[cfg(target_os="linux")]{
            use std::io::Read;
            let file=std::fs::File::open("/proc/stat").ok()?;
            let mut line=String::new();
            let mut reader=std::io::BufReader::new(file).take(4096);
            use std::io::BufRead;
            reader.read_line(&mut line).ok()?;
            if !line.ends_with('\n'){return None;}
            blackchpok_linux_cpu_times(&line)
        }
        #[cfg(not(any(windows,target_os="linux")))]{None}
    }
    /// Counter reset, zero elapsed time or malformed samples are unknown.
    pub fn blackchpok_busy_percent(self,previous:Self)->Option<u8>{
        let total=self.total.checked_sub(previous.total)?;
        let idle=self.idle.checked_sub(previous.idle)?;
        if total==0||idle>total{return None;}
        Some(((u128::from(total-idle)*100)/u128::from(total)) as u8)
    }
}
#[cfg(any(target_os="linux",test))]
fn blackchpok_linux_cpu_times(line:&str)->Option<BlackChpokCpuTimes>{
    let mut words=line.split_whitespace();
    if words.next()? != "cpu"{return None;}
    // user nice system idle iowait irq softirq steal; guest and guest_nice
    // are already included in user/nice and must not be counted twice.
    let mut counters=[0u64;8];
    for n in &mut counters{*n=words.next()?.parse().ok()?;}
    let total=counters.iter().try_fold(0u64,|sum,n|sum.checked_add(*n))?;
    let idle=counters[3].checked_add(counters[4])?;
    if idle>total{return None;}
    Some(BlackChpokCpuTimes{total,idle})
}
/// Three consecutive samples before switching. Unknown is not a low-load
/// sample and cannot remove an already active protective pacing state.
#[derive(Clone,Copy,Debug,Default)]
pub struct BlackChpokCpuPacer{high:bool,streak:u8}
impl BlackChpokCpuPacer{
    pub fn blackchpok_observe(&mut self,busy:Option<u8>)->bool{
        let Some(busy)=busy.filter(|n|*n<=100)else{self.streak=0;return self.high;};
        let qualifies=if self.high{busy<=80}else{busy>=95};
        self.streak=if qualifies{self.streak.saturating_add(1)}else{0};
        if self.streak>=3{self.high=!self.high;self.streak=0;}
        self.high
    }
}
#[cfg(test)]
mod blackchpok_cpu_pressure_tests{
    use super::*;
    #[test]
    fn blackchpok_counters_and_hysteresis(){
        let a=blackchpok_linux_cpu_times("cpu 100 0 20 100 0 0 0 0 10 0").unwrap();
        let b=blackchpok_linux_cpu_times("cpu 180 0 20 120 0 0 0 0 20 0").unwrap();
        assert_eq!(b.blackchpok_busy_percent(a),Some(80));
        assert_eq!(a.blackchpok_busy_percent(b),None);
        assert_eq!(a.blackchpok_busy_percent(a),None);
        assert!(blackchpok_linux_cpu_times("cpu0 1 2 3 4 5 6 7 8").is_none());
        let mut p=BlackChpokCpuPacer::default();
        assert!(!p.blackchpok_observe(Some(99)));assert!(!p.blackchpok_observe(Some(99)));assert!(p.blackchpok_observe(Some(99)));
        assert!(p.blackchpok_observe(None));assert!(p.blackchpok_observe(Some(70)));assert!(p.blackchpok_observe(Some(70)));
        assert!(!p.blackchpok_observe(Some(70)));assert!(!p.blackchpok_observe(Some(90)));
    }
}

// Admission leaves the high watermark available to the OS, IDE and
// independent roles. Resident monitoring keeps the existing lower
// threshold and hysteresis.
fn blackchpok_memory_watermarks(total:u64)->Option<(u64,u64)>{
    const BLACKCHPOK_GIB:u64=1024*1024*1024;
    if total==0{return None;}
    let low=(total/16).clamp(256*1024*1024,4*BLACKCHPOK_GIB).min(total/4);
    let high=low.saturating_add(low/2).min(total);
    Some((low,high))
}
impl BlackChpokHostMemory{
    pub(crate) fn blackchpok_model_ram_budget(self)->Option<u64>{
        let (total,available)=(self.total_bytes?,self.available_bytes?);
        if available>total{return None;}
        let (_,reserve)=blackchpok_memory_watermarks(total)?;
        Some(available.saturating_sub(reserve))
    }
    pub(crate) fn blackchpok_model_ram_reserve(self)->Option<u64>{
        let total=self.total_bytes?;
        if self.available_bytes?>total{return None;}
        blackchpok_memory_watermarks(total).map(|(_,high)|high)
    }
    // Fresh observation after actual allocation; never treat total RAM
    // or unknown availability as evidence of a successful safe load.
    pub(crate) fn blackchpok_resident_headroom(self)->bool{
        let (Some(total),Some(available))=(self.total_bytes,self.available_bytes)else{return false;};
        available<=total&&blackchpok_memory_watermarks(total).is_some_and(|(low,_)|available>=low)
    }
}
/// Host RAM pressure with hysteresis. The reserve scales with detected
/// capacity, keeping 4–6 GiB free on the owner's 64 GiB machine.
/// Unknown measurements never invent a safe capacity or clear a prior hold.
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub enum BlackChpokMemoryPressure{#[default] Unknown,Normal,Hold}
#[derive(Clone,Copy,Debug,Default)]
pub struct BlackChpokMemoryGovernor{held:bool}
impl BlackChpokMemoryGovernor{
    pub fn blackchpok_observe(&mut self,m:BlackChpokHostMemory)->BlackChpokMemoryPressure{
        let (Some(total),Some(available))=(m.total_bytes,m.available_bytes)else{
            return if self.held{BlackChpokMemoryPressure::Hold}else{BlackChpokMemoryPressure::Unknown};
        };
        if total==0||available>total{return if self.held{BlackChpokMemoryPressure::Hold}else{BlackChpokMemoryPressure::Unknown};}
        let Some((low,high))=blackchpok_memory_watermarks(total)else{return BlackChpokMemoryPressure::Unknown;};
        self.held=if self.held{available<high}else{available<low};
        if self.held{BlackChpokMemoryPressure::Hold}else{BlackChpokMemoryPressure::Normal}
    }
}
#[cfg(test)]
mod blackchpok_pressure_tests{
    use super::*;
    #[test]
    fn blackchpok_pressure_hysteresis_and_unknown_cannot_clear_hold(){
        let mut g=BlackChpokMemoryGovernor::default();
        let gib=1024*1024*1024;
        let m=|n|BlackChpokHostMemory{total_bytes:Some(64*gib),available_bytes:Some(n*gib)};
        assert_eq!(g.blackchpok_observe(BlackChpokHostMemory::default()),BlackChpokMemoryPressure::Unknown);
        assert_eq!(g.blackchpok_observe(m(12)),BlackChpokMemoryPressure::Normal);
        assert_eq!(g.blackchpok_observe(m(3)),BlackChpokMemoryPressure::Hold);
        assert_eq!(g.blackchpok_observe(m(5)),BlackChpokMemoryPressure::Hold);
        assert_eq!(g.blackchpok_observe(BlackChpokHostMemory::default()),BlackChpokMemoryPressure::Hold);
        assert_eq!(g.blackchpok_observe(m(6)),BlackChpokMemoryPressure::Normal);
        assert_eq!(g.blackchpok_observe(m(5)),BlackChpokMemoryPressure::Normal);
    }
    #[test]
    fn blackchpok_smaller_hosts_scale_reserve(){
        let gib=1024*1024*1024;let mut g=BlackChpokMemoryGovernor::default();
        assert_eq!(g.blackchpok_observe(BlackChpokHostMemory{total_bytes:Some(8*gib),available_bytes:Some(gib)}),BlackChpokMemoryPressure::Normal);
        assert_eq!(g.blackchpok_observe(BlackChpokHostMemory{total_bytes:Some(8*gib),available_bytes:Some(gib/4)}),BlackChpokMemoryPressure::Hold);
    }
}

// A stale or generous host estimate cannot expand a live RAM budget.
// Missing or malformed live measurements never authorize loading.
pub(crate) fn blackchpok_effective_admitted_ram(admitted:u64,live:BlackChpokHostMemory)->Option<u64>{
    if admitted==0{return None;}
    Some(admitted.min(live.blackchpok_model_ram_budget()?))
}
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
    fn blackchpok_live_budget_never_expands_admitted_capacity(){
        let m=|total,available|BlackChpokHostMemory{total_bytes:total,available_bytes:available};
        let gib=1024*1024*1024;
        let memory=|available|m(Some(64*gib),Some(available));
        assert_eq!(memory(12*gib).blackchpok_model_ram_reserve(),Some(6*gib));
        assert_eq!(memory(12*gib).blackchpok_model_ram_budget(),Some(6*gib));
        assert_eq!(blackchpok_effective_admitted_ram(5*gib,memory(12*gib)),Some(5*gib));
        assert_eq!(blackchpok_effective_admitted_ram(10*gib,memory(12*gib)),Some(6*gib));
        assert_eq!(blackchpok_effective_admitted_ram(10*gib,memory(6*gib)),Some(0));
        assert_eq!(blackchpok_effective_admitted_ram(10*gib,memory(4*gib)),Some(0));
        assert!(memory(4*gib).blackchpok_resident_headroom());
        assert!(!memory(4*gib-1).blackchpok_resident_headroom());
        assert!(!BlackChpokHostMemory::default().blackchpok_resident_headroom());
        assert_eq!(m(Some(8*gib),Some(2*gib)).blackchpok_model_ram_reserve(),Some(3*gib/4));
        assert_eq!(m(Some(8*gib),Some(2*gib)).blackchpok_model_ram_budget(),Some(5*gib/4));
        assert_eq!(blackchpok_effective_admitted_ram(10,m(Some(100),None)),None);
        assert_eq!(blackchpok_effective_admitted_ram(10,m(Some(100),Some(101))),None);
        assert_eq!(blackchpok_effective_admitted_ram(0,m(Some(100),Some(40))),None);
    }
    #[test]
    fn blackchpok_live_memory_observation_is_conservative(){
        let m=BlackChpokHostMemory::blackchpok_detect();
        if let Some(available)=m.available_bytes{
            assert!(m.total_bytes.is_some_and(|total|available<=total));
        }
    }
}
