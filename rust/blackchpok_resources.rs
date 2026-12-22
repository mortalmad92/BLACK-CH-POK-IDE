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
/// Aggregate CPU counters. Do not treat a single sample as utilization.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct CpuTimes{total:u64,idle:u64}
impl CpuTimes{
    pub fn detect()->Option<Self>{
        #[cfg(windows)]{windows::cpu_times()}
        #[cfg(target_os="linux")]{
            use std::io::Read;
            let file=std::fs::File::open("/proc/stat").ok()?;
            let mut line=String::new();
            let mut reader=std::io::BufReader::new(file).take(4096);
            use std::io::BufRead;
            reader.read_line(&mut line).ok()?;
            linux_cpu_times(&line)
        }
        #[cfg(not(any(windows,target_os="linux")))]{None}
    }
    /// Counter reset, zero elapsed time or malformed samples are unknown.
    pub fn busy_percent(self,previous:Self)->Option<u8>{
        let total=self.total.checked_sub(previous.total)?;
        let idle=self.idle.checked_sub(previous.idle)?;
        if total==0||idle>total{return None;}
        Some(((u128::from(total-idle)*100)/u128::from(total)) as u8)
    }
}
#[cfg(any(target_os="linux",test))]
fn linux_cpu_times(line:&str)->Option<CpuTimes>{
    let mut words=line.split_whitespace();
    if words.next()? != "cpu"{return None;}
    // user nice system idle iowait irq softirq steal; guest and guest_nice
    // are already included in user/nice and must not be counted twice.
    let mut counters=[0u64;8];
    for n in &mut counters{*n=words.next()?.parse().ok()?;}
    let total=counters.iter().try_fold(0u64,|sum,n|sum.checked_add(*n))?;
    let idle=counters[3].checked_add(counters[4])?;
    if idle>total{return None;}
    Some(CpuTimes{total,idle})
}
/// Three consecutive samples before switching. Unknown is not a low-load
/// sample and cannot remove an already active protective pacing state.
#[derive(Clone,Copy,Debug,Default)]
pub struct CpuPacer{high:bool,streak:u8}
impl CpuPacer{
    pub fn observe(&mut self,busy:Option<u8>)->bool{
        let Some(busy)=busy.filter(|n|*n<=100)else{self.streak=0;return self.high;};
        let qualifies=if self.high{busy<=80}else{busy>=95};
        self.streak=if qualifies{self.streak.saturating_add(1)}else{0};
        if self.streak>=3{self.high=!self.high;self.streak=0;}
        self.high
    }
}
#[cfg(test)]
mod cpu_pressure_tests{
    use super::*;
    #[test]
    fn counters_and_hysteresis(){
        let a=linux_cpu_times("cpu 100 0 20 100 0 0 0 0 10 0").unwrap();
        let b=linux_cpu_times("cpu 180 0 20 120 0 0 0 0 20 0").unwrap();
        assert_eq!(b.busy_percent(a),Some(80));
        assert_eq!(a.busy_percent(b),None);
        assert_eq!(a.busy_percent(a),None);
        assert!(linux_cpu_times("cpu0 1 2 3 4 5 6 7 8").is_none());
        let mut p=CpuPacer::default();
        assert!(!p.observe(Some(99)));assert!(!p.observe(Some(99)));assert!(p.observe(Some(99)));
        assert!(p.observe(None));assert!(p.observe(Some(70)));assert!(p.observe(Some(70)));
        assert!(!p.observe(Some(70)));assert!(!p.observe(Some(90)));
    }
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
    #[repr(C)]
    struct FileTime{low:u32,high:u32}
    impl FileTime{fn ticks(&self)->u64{(u64::from(self.high)<<32)|u64::from(self.low)}}
    #[link(name="kernel32")]
    extern "system" {
        fn GetSystemTimes(idle:*mut FileTime,kernel:*mut FileTime,user:*mut FileTime)->i32;
        fn GlobalMemoryStatusEx(status: *mut MemoryStatusEx) -> i32;
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn GetDiskFreeSpaceExW(root: *const u16, available: *mut u64, total: *mut u64, free: *mut u64) -> i32;
    }
    pub(super) fn cpu_times()->Option<super::CpuTimes>{
        let zero=||FileTime{low:0,high:0};
        let (mut idle,mut kernel,mut user)=(zero(),zero(),zero());
        // SAFETY: documented FILETIME ABI; three distinct initialized
        // writable stack outputs; kernel includes idle time.
        if unsafe{GetSystemTimes(&mut idle,&mut kernel,&mut user)}==0{return None;}
        let total=kernel.ticks().checked_add(user.ticks())?;
        let idle=idle.ticks();
        if idle>total{return None;}
        Some(super::CpuTimes{total,idle})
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
pub fn blackchpok_fixed_drive_space(drive: u8) -> Option<StorageSpace> {
    #[cfg(windows)] { windows::disk(drive) }
    #[cfg(not(windows))] { let _ = drive; None }
}

/// Use the actual canonical profile volume, not an assumed C: drive.
/// Unknown for UNC, non-fixed volumes and currently unsupported platforms.
pub fn blackchpok_profile_storage(path:&std::path::Path)->Option<StorageSpace>{
    #[cfg(windows)] {
        use std::path::{Component,Prefix};
        let Component::Prefix(prefix)=path.components().next()? else{return None;};
        let drive=match prefix.kind(){Prefix::Disk(d)|Prefix::VerbatimDisk(d)=>d,_=>return None};
        fixed_drive_space(drive.to_ascii_uppercase())
    }
    #[cfg(not(windows))] {let _=path;None}
}
/// A known low capacity is a staging admission hold, not a model failure.
/// Unknown remains unknown, not an invented measurement.
pub fn blackchpok_storage_below_reserve(space:Option<StorageSpace>,reserve:u64)->Option<bool>{
    space.map(|s|s.available_to_caller<reserve)
}
#[cfg(test)]
mod staging_storage_tests{
    use super::*;
    #[test]
    fn known_capacity_and_unknown_are_distinct(){
        let s=|n|Some(StorageSpace{available_to_caller:n,total_to_caller:100});
        assert_eq!(storage_below_reserve(s(9),10),Some(true));
        assert_eq!(storage_below_reserve(s(10),10),Some(false));
        assert_eq!(storage_below_reserve(None,10),None);
    }
}
/// Host RAM pressure with hysteresis. The reserve scales with detected
/// capacity, keeping 4–6 GiB free on the owner's 64 GiB machine.
/// Unknown measurements never invent a safe capacity or clear a prior hold.
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub enum MemoryPressure{#[default] Unknown,Normal,Hold}
#[derive(Clone,Copy,Debug,Default)]
pub struct MemoryGovernor{held:bool}
impl MemoryGovernor{
    pub fn observe(&mut self,m:HostMemory)->MemoryPressure{
        const GIB:u64=1024*1024*1024;
        let (Some(total),Some(available))=(m.total_bytes,m.available_bytes)else{
            return if self.held{MemoryPressure::Hold}else{MemoryPressure::Unknown};
        };
        if total==0||available>total{return if self.held{MemoryPressure::Hold}else{MemoryPressure::Unknown};}
        let low=(total/16).clamp(256*1024*1024,4*GIB).min(total/4);
        let high=low.saturating_add(low/2).min(total);
        self.held=if self.held{available<high}else{available<low};
        if self.held{MemoryPressure::Hold}else{MemoryPressure::Normal}
    }
}
#[cfg(test)]
mod pressure_tests{
    use super::*;
    #[test]
    fn pressure_hysteresis_and_unknown_cannot_clear_hold(){
        let mut g=MemoryGovernor::default();
        let gib=1024*1024*1024;
        let m=|n|HostMemory{total_bytes:Some(64*gib),available_bytes:Some(n*gib)};
        assert_eq!(g.observe(HostMemory::default()),MemoryPressure::Unknown);
        assert_eq!(g.observe(m(12)),MemoryPressure::Normal);
        assert_eq!(g.observe(m(3)),MemoryPressure::Hold);
        assert_eq!(g.observe(m(5)),MemoryPressure::Hold);
        assert_eq!(g.observe(HostMemory::default()),MemoryPressure::Hold);
        assert_eq!(g.observe(m(6)),MemoryPressure::Normal);
        assert_eq!(g.observe(m(5)),MemoryPressure::Normal);
    }
    #[test]
    fn smaller_hosts_scale_reserve(){
        let gib=1024*1024*1024;let mut g=MemoryGovernor::default();
        assert_eq!(g.observe(HostMemory{total_bytes:Some(8*gib),available_bytes:Some(gib)}),MemoryPressure::Normal);
        assert_eq!(g.observe(HostMemory{total_bytes:Some(8*gib),available_bytes:Some(gib/4)}),MemoryPressure::Hold);
    }
}
/// Read-only aggregate NVIDIA telemetry; not a per-process budget.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct NvidiaSample{pub hottest_c:u8,pub devices:usize,pub min_free_mib:Option<u64>,pub max_busy_percent:Option<u8>}
pub fn blackchpok_parse_nvidia_sample(raw:&[u8])->Option<NvidiaSample>{
    if raw.len()>4096{return None;}
    let mut hottest=0;let mut devices=0;let mut free=Some(u64::MAX);let mut busy=Some(0u8);
    for line in std::str::from_utf8(raw).ok()?.lines(){
        let mut fields=line.split(',').map(str::trim);
        // Some NVIDIA drivers emit fractional Celsius. Round up so a
        // fractional reading never releases a thermal hold prematurely.
        let raw_temp=fields.next()?;
        let (whole,extra)=match raw_temp.split_once('.') {
            Some((whole,frac)) if !frac.is_empty() && frac.bytes().all(|c|c.is_ascii_digit()) =>
                (whole,u8::from(frac.bytes().any(|c|c!=b'0'))),
            Some(_)=>return None,
            None=>(raw_temp,0),
        };
        let temperature=whole.parse::<u8>().ok()?.checked_add(extra).filter(|v|*v<=125)?;
        let mib=fields.next()?.parse::<u64>().ok().filter(|v|*v<=16*1024*1024);
        let utilization=fields.next()?.parse::<u8>().ok().filter(|v|*v<=100);
        if fields.next().is_some(){return None;}
        free=free.zip(mib).map(|(a,b)|a.min(b));busy=busy.zip(utilization).map(|(a,b)|a.max(b));
        hottest=hottest.max(temperature);devices+=1;
        if devices>64{return None;}
    }
    if devices==0{return None;}
    Some(NvidiaSample{hottest_c:hottest,devices,min_free_mib:free,max_busy_percent:busy})
}
/// Starting policy, not a manufacturer limit. Missing samples never clear
/// a hot hold. Require three consecutive cool observations to resume.
#[derive(Default,Debug)]
pub struct ThermalGovernor{held:bool,cool:u8}
impl ThermalGovernor{
    pub fn observe(&mut self,sample:Option<NvidiaSample>)->bool{
        match sample{
            Some(s) if s.hottest_c>=82=>{self.held=true;self.cool=0;},
            Some(s) if self.held&&s.hottest_c<=75=>{
                self.cool=self.cool.saturating_add(1);
                if self.cool>=3{self.held=false;self.cool=0;}
            },
            _=>self.cool=0,
        }
        self.held
    }
}
#[cfg(test)]
mod thermal_tests{
    #[test]
    fn fractional_driver_temperature_keeps_gpu_metrics_and_rounds_up(){
        let sample=super::parse_nvidia_sample(b"49.12, 2394, 71\r\n").unwrap();
        assert_eq!((sample.hottest_c,sample.min_free_mib,sample.max_busy_percent),(50,Some(2394),Some(71)));
        let mut governor=super::ThermalGovernor::default();
        for (t,held) in [("82.00",true),("75.01",true),("74.90",true),("75.00",true),("74.99",false)]{
            assert_eq!(governor.observe(super::parse_nvidia_sample(format!("{t}, 2394, 71").as_bytes())),held);
        }
        assert_eq!(super::parse_nvidia_sample(b"49.99, 4096, 10\n81.00, 2000, 80").unwrap().hottest_c,81);
        for bad in ["125.01","49.","49.1.2","NaN","-1.2","4e1",".1"]{
            assert!(super::parse_nvidia_sample(format!("{bad}, 2394, 71").as_bytes()).is_none());
        }
    }
    use super::*;
    #[test]
    fn parse_and_hold(){
        let s=parse_nvidia_sample(b"71, 2048, 90\r\n82, 512, 99\r\n").unwrap();
        assert_eq!(s,NvidiaSample{hottest_c:82,devices:2,min_free_mib:Some(512),max_busy_percent:Some(99)});
        assert!(parse_nvidia_sample(b"bad, 1, 2").is_none());
        assert!(parse_nvidia_sample(b"126, 1, 2").is_none());
        assert_eq!(parse_nvidia_sample(b"72, [N/A], [N/A]").unwrap().min_free_mib,None);
        let mut g=ThermalGovernor::default();
        let s=|t|Some(NvidiaSample{hottest_c:t,devices:1,min_free_mib:None,max_busy_percent:None});
        assert!(!g.observe(None));assert!(g.observe(s(82)));assert!(g.observe(s(75)));assert!(g.observe(None));
        assert!(g.observe(s(74)));assert!(g.observe(s(76)));
        assert!(g.observe(s(75)));assert!(g.observe(s(74)));assert!(!g.observe(s(73)));
    }
}
/// Hardware observation, not a CUDA/ROCm/Vulkan/Metal capability or allocation receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuObservation {
    pub vendor_id: u32, pub device_id: u32,
    pub dedicated_bytes: Option<u64>,
    /// Device-reported unused VRAM; not a per-process budget.
    pub unused_device_bytes: Option<u64>,
}
pub fn blackchpok_gpu_observations() -> Option<Vec<GpuObservation>> {
    #[cfg(windows)] { dxgi::observe() }
    #[cfg(target_os="linux")] { linux_gpus() }
    #[cfg(not(any(windows,target_os="linux")))] { None }
}
#[cfg(any(target_os="linux",test))]
fn pci_hex(s: &str) -> Option<u32> {
    u32::from_str_radix(s.trim().strip_prefix("0x")?, 16).ok()
}
#[cfg(any(target_os="linux",test))]
fn unused_vram(total: Option<u64>, used: Option<u64>) -> Option<u64> {
    total?.checked_sub(used?)
}
#[cfg(target_os="linux")]
fn linux_gpus() -> Option<Vec<GpuObservation>> {
    use std::{io::Read,path::Path};
    fn value(path: &Path) -> Option<String> {
        let mut s = String::new();
        std::fs::File::open(path).ok()?.take(257).read_to_string(&mut s).ok()?;
        if s.len() > 256 { None } else { Some(s) }
    }
    let mut out = Vec::new();
    for entry in std::fs::read_dir("/sys/bus/pci/devices").ok()? {
        let path = entry.ok()?.path();
        let Some(class) = value(&path.join("class")).and_then(|s| pci_hex(&s)) else { continue; };
        if class >> 16 != 3 { continue; }
        let vendor_id = value(&path.join("vendor")).and_then(|s| pci_hex(&s))?;
        let device_id = value(&path.join("device")).and_then(|s| pci_hex(&s))?;
        let amd = vendor_id == 0x1002 && std::fs::read_link(path.join("driver")).ok()
            .and_then(|p|p.file_name().map(|n|n == "amdgpu")).unwrap_or(false);
        let (total,used) = if amd {
            let read = |name| value(&path.join(name)).and_then(|s|s.trim().parse::<u64>().ok());
            (read("mem_info_vram_total").filter(|n|*n>0), read("mem_info_vram_used"))
        } else { (None,None) };
        out.push(GpuObservation { vendor_id, device_id, dedicated_bytes:total,
            unused_device_bytes:unused_vram(total,used) });
        if out.len()>128 { return None; }
    }
    out.sort_by_key(|g|(g.vendor_id,g.device_id));
    Some(out)
}
#[cfg(windows)]
mod dxgi {
    use super::GpuObservation;
    use std::{ffi::c_void,ptr};
    #[repr(C)]
    struct Guid { a:u32,b:u16,c:u16,d:[u8;8] }
    const FACTORY1:Guid=Guid {a:0x770aae78,b:0xf26f,c:0x4dba,d:[0xa8,0x29,0x25,0x3c,0x83,0xd1,0xb3,0x87]};
    #[repr(C)]
    struct Desc {
        description:[u16;128],vendor:u32,device:u32,subsystem:u32,revision:u32,
        dedicated_video:usize,dedicated_system:usize,shared_system:usize,
        luid_low:u32,luid_high:i32,flags:u32,
    }
    #[repr(C)]
    struct Com { vtable:*const *const c_void }
    #[link(name="dxgi")]
    extern "system" {fn CreateDXGIFactory1(iid:*const Guid,out:*mut *mut Com)->i32;}
    struct Owned(*mut Com);
    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: successful DXGI interface acquisition owns one reference.
            // IUnknown::Release is vtable slot 2 on both interfaces.
            unsafe {
                let release:extern "system" fn(*mut Com)->u32 =
                    std::mem::transmute(*(*self.0).vtable.add(2));
                release(self.0);
            }
        }
    }
    pub(super) fn observe()->Option<Vec<GpuObservation>> {
        let mut raw=ptr::null_mut();
        // SAFETY: fixed IID of IDXGIFactory1, live output pointer.
        if unsafe { CreateDXGIFactory1(&FACTORY1,&mut raw) }<0 || raw.is_null(){return None;}
        let factory=Owned(raw);
        // SAFETY: IDXGIFactory1::EnumAdapters1 is slot 12, after inherited
        // IUnknown, IDXGIObject, IDXGIFactory methods. Exact system ABI.
        let enumerate:extern "system" fn(*mut Com,u32,*mut *mut Com)->i32=unsafe{
            std::mem::transmute(*(*factory.0).vtable.add(12))
        };
        let mut out=Vec::new();
        for i in 0..128 {
            let mut raw=ptr::null_mut();
            let rc=enumerate(factory.0,i,&mut raw);
            if rc == 0x887a0002u32 as i32 {return Some(out);} // DXGI_ERROR_NOT_FOUND
            if rc<0||raw.is_null(){return None;}
            let adapter=Owned(raw);
            // SAFETY: IDXGIAdapter1::GetDesc1 is slot 10. All descriptor
            // fields are integer types, zero initialization is valid.
            let get:extern "system" fn(*mut Com,*mut Desc)->i32=unsafe{
                std::mem::transmute(*(*adapter.0).vtable.add(10))
            };
            let mut desc:Desc=unsafe{std::mem::zeroed()};
            if get(adapter.0,&mut desc)<0{return None;}
            if desc.flags&3!=0{continue;} // remote/software adapters not hardware candidates
            out.push(GpuObservation{vendor_id:desc.vendor,device_id:desc.device,
                dedicated_bytes:(desc.dedicated_video>0).then_some(desc.dedicated_video as u64),
                unused_device_bytes:None});
        }
        None // incomplete enumeration is not a complete inventory
    }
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
pub fn blackchpok_plan_weights(bytes: u64, memory: WeightMemory) -> Option<WeightPlan> {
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
    fn gpu_observations_are_not_allocation_authority() {
        assert_eq!(pci_hex("0x10de\n"),Some(0x10de));
        assert_eq!(pci_hex("invalid"),None);
        assert_eq!(unused_vram(Some(12),Some(7)),Some(5));
        assert_eq!(unused_vram(Some(7),Some(12)),None);
        assert_eq!(unused_vram(Some(7),None),None);
        if let Some(gpus)=gpu_observations(){
            assert!(gpus.len()<=128);
            for gpu in gpus {
                if let Some(unused)=gpu.unused_device_bytes {
                    assert!(unused<=gpu.dedicated_bytes.unwrap());
                }
            }
        }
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

// Legacy Rust API names refer to the same function items.
pub use self::blackchpok_fixed_drive_space as fixed_drive_space;
pub use self::blackchpok_profile_storage as profile_storage;
pub use self::blackchpok_storage_below_reserve as storage_below_reserve;
pub use self::blackchpok_parse_nvidia_sample as parse_nvidia_sample;
pub use self::blackchpok_gpu_observations as gpu_observations;
pub use self::blackchpok_plan_weights as plan_weights;
