//! First-party material under BCCL-1.0; see LICENSE.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-MEDIA-EVENTS; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: opt-in native volume-change hints for read-only cabinet refresh.
//! INVARIANT: events never authorize storage, reconnect, eject or spending.
//! BOUNDARY: one cooperating IDE watch, no hardware attestation, no device writes.
//! HANDOFF: docs/blackchpok_handoff.md
use std::io;
pub(crate) use blackchpok_platform::BlackChpokMediaEvents;

#[cfg(windows)]
#[allow(unsafe_code)]
mod blackchpok_platform{
    #![deny(unsafe_op_in_unsafe_fn)]
    use super::*;
    use std::{ffi::c_void,sync::atomic::{AtomicBool,Ordering}};
    // Static callback state has process lifetime even if unregister fails.
    static BLACKCHPOK_WATCH_OWNED:AtomicBool=AtomicBool::new(false);
    static BLACKCHPOK_CHANGED:AtomicBool=AtomicBool::new(false);
    #[repr(C)]
    struct BlackChpokNotifyFilter{size:u32,flags:u32,kind:u32,reserved:u32,body:[u32;100]}
    #[link(name="cfgmgr32")]
    extern "system"{
        fn CM_Register_Notification(filter:*const BlackChpokNotifyFilter,context:*mut c_void,
            callback:extern "system" fn(*mut c_void,*mut c_void,u32,*const c_void,u32)->u32,
            handle:*mut *mut c_void)->u32;
        fn CM_Unregister_Notification(handle:*mut c_void)->u32;
    }
    extern "system" fn blackchpok_changed(_: *mut c_void,_:*mut c_void,action:u32,_:*const c_void,_:u32)->u32{
        // Interface arrival/removal, no dereferencing of untrusted pointers,
        // allocation, blocking, GUI or IO from PnP callback.
        if action<=1{BLACKCHPOK_CHANGED.store(true,Ordering::Release);}
        0
    }
    pub(crate) struct BlackChpokMediaEvents{handle:*mut c_void}
    impl BlackChpokMediaEvents{
        pub(crate) fn blackchpok_open()->io::Result<Self>{
            if BLACKCHPOK_WATCH_OWNED.swap(true,Ordering::AcqRel){return Err(io::ErrorKind::AlreadyExists.into());}
            // CM_NOTIFY_FILTER union is MAX_DEVICE_ID_LEN WCHAR (200),
            // DWORD-aligned; GUID_DEVINTERFACE_VOLUME occupies first 16 bytes.
            let mut filter=BlackChpokNotifyFilter{size:std::mem::size_of::<BlackChpokNotifyFilter>() as u32,
                flags:0,kind:0,reserved:0,body:[0;100]};
            filter.body[..4].copy_from_slice(&[0x53f5630d,0x11d0b6bf,0xa000f294,0x8bfb1ec9]);
            let mut handle=std::ptr::null_mut();
            BLACKCHPOK_CHANGED.store(false,Ordering::Release);
            // SAFETY: initialized documented C filter, static callback,
            // null context, writable handle, synchronous registration.
            if unsafe{CM_Register_Notification(&filter,std::ptr::null_mut(),blackchpok_changed,&mut handle)}!=0{
                BLACKCHPOK_WATCH_OWNED.store(false,Ordering::Release);
                return Err(io::ErrorKind::Other.into());
            }
            if handle.is_null(){return Err(io::ErrorKind::Other.into());}
            Ok(Self{handle})
        }
        pub(crate) fn blackchpok_take(&mut self)->io::Result<bool>{
            Ok(BLACKCHPOK_CHANGED.swap(false,Ordering::AcqRel))
        }
    }
    impl Drop for BlackChpokMediaEvents{
        fn drop(&mut self){
            // SAFETY: owned registration, outside callback; static state
            // remains valid on failure and prevents a second registration.
            if unsafe{CM_Unregister_Notification(self.handle)}==0{
                BLACKCHPOK_WATCH_OWNED.store(false,Ordering::Release);
            }
        }
    }
}
#[cfg(target_os="linux")]
#[allow(unsafe_code)]
mod blackchpok_platform{
    #![deny(unsafe_op_in_unsafe_fn)]
    use super::*;
    use std::{fs::File,io::{Read,Seek,SeekFrom},os::fd::AsRawFd};
    #[repr(C)]
    struct BlackChpokPollFd{fd:i32,events:i16,revents:i16}
    extern "C"{fn poll(fds:*mut BlackChpokPollFd,count:usize,timeout:i32)->i32;}
    pub(crate) struct BlackChpokMediaEvents{file:File}
    impl BlackChpokMediaEvents{
        fn blackchpok_ack(&mut self)->io::Result<()>{
            self.file.seek(SeekFrom::Start(0))?;
            let mut bytes=Vec::new();
            (&mut self.file).take(1_048_577).read_to_end(&mut bytes)?;
            if bytes.len()>1_048_576{return Err(io::ErrorKind::InvalidData.into());}
            Ok(())
        }
        pub(crate) fn blackchpok_open()->io::Result<Self>{
            let mut watch=Self{file:File::open("/proc/self/mounts")?};
            watch.blackchpok_ack()?;Ok(watch)
        }
        pub(crate) fn blackchpok_take(&mut self)->io::Result<bool>{
            let mut fd=BlackChpokPollFd{fd:self.file.as_raw_fd(),events:2,revents:0};
            // SAFETY: one initialized pollfd, live owned descriptor, zero timeout.
            let rc=unsafe{poll(&mut fd,1,0)};
            if rc<0{return Err(io::Error::last_os_error());}
            if rc==0{return Ok(false);}
            if fd.revents&0x30!=0{return Err(io::ErrorKind::Other.into());}
            if fd.revents&0x0a!=0{self.blackchpok_ack()?;return Ok(true);}
            Ok(false)
        }
    }
}
#[cfg(target_os="macos")]
#[allow(unsafe_code)]
mod blackchpok_platform{
    #![deny(unsafe_op_in_unsafe_fn)]
    use super::*;
    use std::{ffi::c_void,sync::atomic::{AtomicBool,Ordering}};
    static BLACKCHPOK_WATCH_OWNED:AtomicBool=AtomicBool::new(false);
    static BLACKCHPOK_CHANGED:AtomicBool=AtomicBool::new(false);
    type BlackChpokSession=*mut c_void;
    type BlackChpokRef=*const c_void;
    type BlackChpokContext=*mut c_void;
    type BlackChpokDiskCallback=extern "C" fn(BlackChpokRef,BlackChpokContext);
    type BlackChpokDescriptionCallback=extern "C" fn(BlackChpokRef,BlackChpokRef,BlackChpokContext);
    #[link(name="DiskArbitration",kind="framework")]
    extern "C"{
        fn DASessionCreate(allocator:BlackChpokRef)->BlackChpokSession;
        fn DASessionSetDispatchQueue(session:BlackChpokSession,queue:*mut c_void);
        fn DARegisterDiskAppearedCallback(session:BlackChpokSession,matching:BlackChpokRef,
            callback:BlackChpokDiskCallback,context:BlackChpokContext);
        fn DARegisterDiskDisappearedCallback(session:BlackChpokSession,matching:BlackChpokRef,
            callback:BlackChpokDiskCallback,context:BlackChpokContext);
        fn DARegisterDiskDescriptionChangedCallback(session:BlackChpokSession,matching:BlackChpokRef,
            watch:BlackChpokRef,callback:BlackChpokDescriptionCallback,context:BlackChpokContext);
    }
    #[link(name="CoreFoundation",kind="framework")]
    extern "C"{fn CFRelease(object:BlackChpokRef);}
    extern "C"{fn dispatch_get_global_queue(identifier:isize,flags:usize)->*mut c_void;}
    extern "C" fn blackchpok_disk_changed(_:BlackChpokRef,_:BlackChpokContext){
        BLACKCHPOK_CHANGED.store(true,Ordering::Release);
    }
    extern "C" fn blackchpok_description_changed(_:BlackChpokRef,_:BlackChpokRef,_:BlackChpokContext){
        BLACKCHPOK_CHANGED.store(true,Ordering::Release);
    }
    pub(crate) struct BlackChpokMediaEvents{session:BlackChpokSession}
    impl BlackChpokMediaEvents{
        pub(crate) fn blackchpok_open()->io::Result<Self>{
            if BLACKCHPOK_WATCH_OWNED.swap(true,Ordering::AcqRel){return Err(io::ErrorKind::AlreadyExists.into());}
            // SAFETY: default allocator, newly owned session. The global
            // dispatch queue is borrowed for process lifetime; no release.
            let session=unsafe{DASessionCreate(std::ptr::null())};
            let queue=unsafe{dispatch_get_global_queue(0,0)};
            if session.is_null()||queue.is_null(){
                if !session.is_null(){unsafe{CFRelease(session.cast_const());}}
                BLACKCHPOK_WATCH_OWNED.store(false,Ordering::Release);
                return Err(io::ErrorKind::Other.into());
            }
            BLACKCHPOK_CHANGED.store(false,Ordering::Release);
            // SAFETY: live session, process-lifetime callbacks and null
            // context; notification only, no approval/claim/eject callback.
            unsafe{
                DARegisterDiskAppearedCallback(session,std::ptr::null(),blackchpok_disk_changed,std::ptr::null_mut());
                DARegisterDiskDisappearedCallback(session,std::ptr::null(),blackchpok_disk_changed,std::ptr::null_mut());
                DARegisterDiskDescriptionChangedCallback(session,std::ptr::null(),std::ptr::null(),
                    blackchpok_description_changed,std::ptr::null_mut());
                DASessionSetDispatchQueue(session,queue);
            }
            Ok(Self{session})
        }
        pub(crate) fn blackchpok_take(&mut self)->io::Result<bool>{
            Ok(BLACKCHPOK_CHANGED.swap(false,Ordering::AcqRel))
        }
    }
    impl Drop for BlackChpokMediaEvents{
        fn drop(&mut self){
            // SAFETY: owned live session, unschedule before release.
            // In-flight callbacks use only static atomics; a late hint
            // cannot authorize any action or dereference freed state.
            unsafe{DASessionSetDispatchQueue(self.session,std::ptr::null_mut());CFRelease(self.session.cast_const());}
            BLACKCHPOK_WATCH_OWNED.store(false,Ordering::Release);
        }
    }
}
#[cfg(not(any(windows,target_os="linux",target_os="macos")))]
mod blackchpok_platform{
    use super::*;
    pub(crate) struct BlackChpokMediaEvents;
    impl BlackChpokMediaEvents{
        pub(crate) fn blackchpok_open()->io::Result<Self>{Err(io::ErrorKind::Unsupported.into())}
        pub(crate) fn blackchpok_take(&mut self)->io::Result<bool>{Err(io::ErrorKind::Unsupported.into())}
    }
}
