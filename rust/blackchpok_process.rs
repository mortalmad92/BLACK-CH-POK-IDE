//! Narrow OS-owned child-process lifetime boundary; GUI remains safe Rust.
#![deny(unsafe_op_in_unsafe_fn)]

/// Callers establish canonical absolute paths. This verifies installed layout
/// only; it does not verify binary integrity or authorize a wallet.
pub fn blackchpok_windows_release_executable_matches(root:&std::path::Path,exe:&std::path::Path)->bool{
    if !root.is_absolute()||!exe.is_absolute(){return false;}
    let release=root.join("rust/native_menu/target/release");
    ["blackchpok.exe","blackchpok_dx12.exe","blackchpok-menu.exe"].iter().any(|name|release.join(name)==exe)
}
pub fn blackchpok_release_executable_matches(root:&std::path::Path,exe:&std::path::Path)->bool{
    if cfg!(windows){blackchpok_windows_release_executable_matches(root,exe)}
    else{root.is_absolute()&&exe.is_absolute()&&root.join("rust/native_menu/target/release/blackchpok-menu")==exe}
}
#[cfg(test)]
mod blackchpok_release_path_tests{
    use super::*;
    #[test]
    fn blackchpok_release_aliases_require_exact_installation(){
        let root=std::env::temp_dir().canonicalize().unwrap();
        let release=root.join("rust/native_menu/target/release");
        for name in ["blackchpok.exe","blackchpok_dx12.exe","blackchpok-menu.exe"]{
            assert!(blackchpok_windows_release_executable_matches(&root,&release.join(name)));
            assert!(!blackchpok_windows_release_executable_matches(&root,&root.join(name)));
            assert_eq!(blackchpok_release_executable_matches(&root,&release.join(name)),cfg!(windows));
        }
        assert_eq!(blackchpok_release_executable_matches(&root,&release.join("blackchpok-menu")),!cfg!(windows));
        assert!(!blackchpok_windows_release_executable_matches(&root,&release.join("other.exe")));
        assert!(!blackchpok_windows_release_executable_matches(std::path::Path::new("relative"),std::path::Path::new("relative/rust/native_menu/target/release/blackchpok.exe")));
    }
}
// Windows owns the actual process handle, not a PID or executable-name
// search. A non-inheritable kill-on-close job releases the launched child
// even if the UI process terminates without running Rust destructors.
#[cfg(windows)]
pub mod process_job{
    use std::{ffi::c_void,io,mem::{size_of,zeroed},os::windows::io::AsRawHandle,process::Child,ptr};
    type Handle=*mut c_void;
    #[repr(C)]
    struct BasicLimits{
        process_time:i64,job_time:i64,flags:u32,min_working:usize,max_working:usize,
        active_processes:u32,affinity:usize,priority:u32,scheduling:u32,
    }
    #[repr(C)]
    struct ExtendedLimits{
        basic:BasicLimits,io:[u64;6],process_memory:usize,job_memory:usize,peak_process:usize,peak_job:usize,
    }
    #[link(name="kernel32")]
    extern "system"{
        fn CreateJobObjectW(attributes:*const c_void,name:*const u16)->Handle;
        fn SetInformationJobObject(job:Handle,class:i32,info:*const c_void,size:u32)->i32;
        fn AssignProcessToJobObject(job:Handle,process:Handle)->i32;
        fn CloseHandle(handle:Handle)->i32;
    }
    pub struct Job(Handle);
    impl Job{
        pub fn new()->io::Result<Self>{
            let h=unsafe{CreateJobObjectW(ptr::null(),ptr::null())};
            if h.is_null(){return Err(io::Error::last_os_error());}
            let job=Self(h);
            let mut limits:ExtendedLimits=unsafe{zeroed()};
            limits.basic.flags=0x2000; // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            if unsafe{SetInformationJobObject(job.0,9,(&limits as *const ExtendedLimits).cast(),size_of::<ExtendedLimits>() as u32)}==0{
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }
        pub fn attach(&self,child:&Child)->io::Result<()>{
            if unsafe{AssignProcessToJobObject(self.0,child.as_raw_handle().cast())}==0{
                Err(io::Error::last_os_error())
            }else{Ok(())}
        }
    }
    impl Drop for Job{fn drop(&mut self){unsafe{CloseHandle(self.0);}}}
}

// Windows-only alias preserves the same Job type and ownership.
#[cfg(windows)]
pub use self::process_job as blackchpok_process_job;
