//! Direct native inference, using a narrow header-compiled C ABI adapter.
//! No HTTP, llama-server, Python, model installation or implicit fallback.
//! Only explicitly approved exact adapter/runtime bundles may be loaded.
#![deny(unsafe_op_in_unsafe_fn)]
use crate::{native_local_model::{Completion,Error},native_queue::WriterLease,native_migration_compiler::sha256};
use std::{cell::RefCell,ffi::{c_void,c_char,CString},path::{Path,PathBuf},sync::atomic::{AtomicBool,Ordering}};
pub const ADDRESS:&str="native://blackchpok";
const MAX_PROMPT:usize=4*1024*1024;
const MAX_OUTPUT:usize=1024*1024;
#[cfg(windows)]
mod loader{
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    #[link(name="kernel32")]
    extern "system"{
        fn LoadLibraryExW(path:*const u16,file:*mut c_void,flags:u32)->*mut c_void;
        fn GetProcAddress(module:*mut c_void,name:*const c_char)->*mut c_void;
        fn FreeLibrary(module:*mut c_void)->i32;
    }
    pub(super) struct Library(*mut c_void);
    impl Library{
        pub(super) fn open(path:&Path)->Result<Self,Error>{
            let wide=path.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<_>>();
            if wide[..wide.len()-1].contains(&0){return Err(Error::InvalidConfig);}
            let p=unsafe{LoadLibraryExW(wide.as_ptr(),std::ptr::null_mut(),0x100|0x800)};
            if p.is_null(){Err(Error::Unavailable)}else{Ok(Self(p))}
        }
        pub(super) fn symbol(&self,name:&[u8])->Result<*mut c_void,Error>{
            let p=unsafe{GetProcAddress(self.0,name.as_ptr().cast())};
            if p.is_null(){Err(Error::InvalidConfig)}else{Ok(p)}
        }
    }
    impl Drop for Library{fn drop(&mut self){unsafe{FreeLibrary(self.0);}}}
}
#[cfg(unix)]
mod loader{
    use super::*;
    use std::os::unix::ffi::OsStrExt;
    #[cfg_attr(not(target_os="macos"),link(name="dl"))]
    extern "C"{
        fn dlopen(path:*const c_char,flags:i32)->*mut c_void;
        fn dlsym(handle:*mut c_void,name:*const c_char)->*mut c_void;
        fn dlclose(handle:*mut c_void)->i32;
    }
    pub(super) struct Library(*mut c_void);
    impl Library{
        pub(super) fn open(path:&Path)->Result<Self,Error>{
            let p=CString::new(path.as_os_str().as_bytes()).map_err(|_|Error::InvalidConfig)?;
            let h=unsafe{dlopen(p.as_ptr(),2)};
            if h.is_null(){Err(Error::Unavailable)}else{Ok(Self(h))}
        }
        pub(super) fn symbol(&self,name:&[u8])->Result<*mut c_void,Error>{
            let p=unsafe{dlsym(self.0,name.as_ptr().cast())};
            if p.is_null(){Err(Error::InvalidConfig)}else{Ok(p)}
        }
    }
    impl Drop for Library{fn drop(&mut self){unsafe{dlclose(self.0);}}}
}
type Handle=*mut c_void;
type Abort=unsafe extern "C" fn(*mut c_void)->bool;
struct Api{
    open:unsafe extern "C" fn(*const c_char,*const c_char,u32,i32)->Handle,
    close:unsafe extern "C" fn(Handle),
    context:unsafe extern "C" fn(Handle)->u32,
    template:unsafe extern "C" fn(Handle,*const *const c_char,*const *const c_char,usize,*mut c_char,i32)->i32,
    tokenize:unsafe extern "C" fn(Handle,*const c_char,i32,*mut i32,i32)->i32,
    clear:unsafe extern "C" fn(Handle),
    decode:unsafe extern "C" fn(Handle,*const i32,i32,i32,bool,Abort,*mut c_void)->i32,
    sampler:unsafe extern "C" fn()->Handle,
    sampler_free:unsafe extern "C" fn(Handle),
    sample:unsafe extern "C" fn(Handle,Handle)->i32,
    eog:unsafe extern "C" fn(Handle,i32)->bool,
    piece:unsafe extern "C" fn(Handle,i32,*mut c_char,i32)->i32,
}
impl Api{
    fn bind(l:&loader::Library)->Result<Self,Error>{
        // All casts are confined to the stable adapter's named V1 exports;
        // no llama by-value ABI structures cross the Rust boundary.
        macro_rules! sym{($n:literal,$t:ty)=>{unsafe{std::mem::transmute::<*mut c_void,$t>(l.symbol(concat!($n,"\0").as_bytes())?)}}}
        let version=sym!("bc_engine_abi",unsafe extern "C" fn()->u32);
        if unsafe{version()}!=1{return Err(Error::InvalidConfig);}
        Ok(Self{
            open:sym!("bc_open",unsafe extern "C" fn(*const c_char,*const c_char,u32,i32)->Handle),
            close:sym!("bc_close",unsafe extern "C" fn(Handle)),
            context:sym!("bc_context",unsafe extern "C" fn(Handle)->u32),
            template:sym!("bc_template",unsafe extern "C" fn(Handle,*const *const c_char,*const *const c_char,usize,*mut c_char,i32)->i32),
            tokenize:sym!("bc_tokenize",unsafe extern "C" fn(Handle,*const c_char,i32,*mut i32,i32)->i32),
            clear:sym!("bc_clear",unsafe extern "C" fn(Handle)),
            decode:sym!("bc_decode",unsafe extern "C" fn(Handle,*const i32,i32,i32,bool,Abort,*mut c_void)->i32),
            sampler:sym!("bc_sampler",unsafe extern "C" fn()->Handle),
            sampler_free:sym!("bc_sampler_free",unsafe extern "C" fn(Handle)),
            sample:sym!("bc_sample",unsafe extern "C" fn(Handle,Handle)->i32),
            eog:sym!("bc_eog",unsafe extern "C" fn(Handle,i32)->bool),
            piece:sym!("bc_piece",unsafe extern "C" fn(Handle,i32,*mut c_char,i32)->i32),
        })
    }
}
struct Session{api:Api,handle:Handle,_library:loader::Library,_lease:WriterLease,window:u32}
impl Drop for Session{fn drop(&mut self){unsafe{(self.api.close)(self.handle);}}}
struct Sampler<'a>{api:&'a Api,handle:Handle}
impl Drop for Sampler<'_>{fn drop(&mut self){unsafe{(self.api.sampler_free)(self.handle);}}}
unsafe extern "C" fn aborted(data:*mut c_void)->bool{
    // The synchronous decoder installs and removes this borrowed callback
    // during the same call. No pointer is retained across requests.
    data.is_null()||unsafe{&*data.cast::<AtomicBool>()}.load(Ordering::Acquire)
}
fn checked(stop:&AtomicBool)->Result<(),Error>{if stop.load(Ordering::Acquire){Err(Error::Cancelled)}else{Ok(())}}
fn cstr(s:&str)->Result<CString,Error>{CString::new(s).map_err(|_|Error::InvalidConfig)}
fn exact_file(path:&Path)->Result<PathBuf,Error>{
    if !path.is_absolute()||!crate::native_queue::plain_file(path).map_err(|_|Error::InvalidConfig)?{return Err(Error::InvalidConfig);}
    path.canonicalize().map_err(|_|Error::InvalidConfig)
}
fn stamp(path:&Path)->Result<(u64,std::time::SystemTime),Error>{
    let m=std::fs::metadata(path).map_err(|_|Error::InvalidConfig)?;
    Ok((m.len(),m.modified().map_err(|_|Error::InvalidConfig)?))
}
/// The engine stays on its owning worker thread. The RefCell prohibits
/// reentrant inference; the cooperating process lease prevents duplicate
/// model loads from this approved runtime directory.
pub struct Engine{session:RefCell<Session>}
impl Engine{
    pub fn from_env(model:&Path,stop:&AtomicBool)->Result<Self,Error>{
        checked(stop)?;
        if std::env::var("BLACKCHPOK_NATIVE_ABI_APPROVED").as_deref()!=Ok("1"){return Err(Error::InvalidConfig);}
        let bridge=exact_file(Path::new(&std::env::var_os("BLACKCHPOK_NATIVE_BRIDGE").ok_or(Error::InvalidConfig)?))?;
        let expected=std::env::var("BLACKCHPOK_NATIVE_BRIDGE_SHA256").map_err(|_|Error::InvalidConfig)?;
        if expected.len()!=64||bridge.metadata().map_err(|_|Error::InvalidConfig)?.len()>16*1024*1024||
            sha256(&std::fs::read(&bridge).map_err(|_|Error::InvalidConfig)?)!=expected{return Err(Error::InvalidConfig);}
        let model=exact_file(model)?;
        if !model.extension().is_some_and(|s|s.eq_ignore_ascii_case("gguf")){return Err(Error::InvalidConfig);}
        let report=crate::native_gguf::inspect_layout(&model).map_err(|_|Error::InvalidConfig)?;
        let context=std::env::var("BLACKCHPOK_NATIVE_CONTEXT").unwrap_or_else(|_|"32768".into()).parse::<u32>().map_err(|_|Error::InvalidConfig)?;
        let layers=std::env::var("BLACKCHPOK_NATIVE_GPU_LAYERS").unwrap_or_else(|_|"0".into()).parse::<i32>().map_err(|_|Error::InvalidConfig)?;
        if !(512..=131072).contains(&context)||!(-1..=65536).contains(&layers)||
            !report.metadata.context_length.is_some_and(|n|u64::from(context)<=n){return Err(Error::InvalidConfig);}
        let folder=bridge.parent().ok_or(Error::InvalidConfig)?;
        let lease=WriterLease::acquire_named(folder,"native-inference.writer").map_err(|_|Error::InvalidConfig)?;
        let before=stamp(&model)?;
        let model_c=cstr(model.to_str().ok_or(Error::InvalidConfig)?)?;
        let folder_c=cstr(folder.to_str().ok_or(Error::InvalidConfig)?)?;
        let lib=loader::Library::open(&bridge)?;
        let api=Api::bind(&lib)?;
        let handle=unsafe{(api.open)(folder_c.as_ptr(),model_c.as_ptr(),context,layers)};
        if handle.is_null(){return Err(Error::Unavailable);}
        let window=unsafe{(api.context)(handle)};
        let session=Session{api,handle,_library:lib,_lease:lease,window};
        if window<512||window>context||stamp(&model)?!=before{return Err(Error::WrongModel);}
        checked(stop)?;
        Ok(Self{session:RefCell::new(session)})
    }
    pub fn window(&self)->u32{self.session.borrow().window}
    pub fn tokens(&self,system:&str,turns:&[(String,String)],user:&str,stop:&AtomicBool)->Result<Vec<u32>,Error>{
        checked(stop)?;
        let s=self.session.try_borrow().map_err(|_|Error::Unavailable)?;
        let mut messages=vec![("system",system)];
        for (q,a) in turns{messages.push(("user",q.as_str()));messages.push(("assistant",a.as_str()));}
        messages.push(("user",user));
        let size=messages.iter().try_fold(0usize,|a,(_,v)|a.checked_add(v.len())).ok_or(Error::ContextFull)?;
        if size>MAX_PROMPT||messages.len()>32{return Err(Error::ContextFull);}
        let roles=messages.iter().map(|(k,_)|cstr(k)).collect::<Result<Vec<_>,_>>()?;
        let content=messages.iter().map(|(_,v)|cstr(v)).collect::<Result<Vec<_>,_>>()?;
        let roles=roles.iter().map(|s|s.as_ptr()).collect::<Vec<_>>();
        let contents=content.iter().map(|s|s.as_ptr()).collect::<Vec<_>>();
        let mut prompt=vec![0u8;(size+1024).min(MAX_PROMPT)];
        let mut n=unsafe{(s.api.template)(s.handle,roles.as_ptr(),contents.as_ptr(),roles.len(),prompt.as_mut_ptr().cast(),prompt.len() as i32)};
        if n<0||n as usize>=MAX_PROMPT{return Err(Error::InvalidResponse);}
        if n as usize>=prompt.len(){
            prompt.resize(n as usize+1,0);
            n=unsafe{(s.api.template)(s.handle,roles.as_ptr(),contents.as_ptr(),roles.len(),prompt.as_mut_ptr().cast(),prompt.len() as i32)};
        }
        if n<=0||n as usize>=prompt.len(){return Err(Error::InvalidResponse);}
        prompt.truncate(n as usize);
        let mut ids=vec![0i32;s.window as usize];
        let n=unsafe{(s.api.tokenize)(s.handle,prompt.as_ptr().cast(),prompt.len() as i32,ids.as_mut_ptr(),ids.len() as i32)};
        if n<0{return Err(Error::ContextFull);}
        if n==0||n as usize>ids.len(){return Err(Error::InvalidResponse);}
        ids.truncate(n as usize);checked(stop)?;
        ids.into_iter().map(|n|u32::try_from(n).map_err(|_|Error::InvalidResponse)).collect()
    }
    pub fn generate(&self,ids:&[u32],max:u32,stop:&AtomicBool,mut emit:impl FnMut(&str))->Result<Completion,Error>{
        checked(stop)?;
        let s=self.session.try_borrow_mut().map_err(|_|Error::Unavailable)?;
        let used=u32::try_from(ids.len()).map_err(|_|Error::ContextFull)?;
        if used==0||max==0||used.checked_add(max).is_none_or(|n|n>s.window){return Err(Error::ContextFull);}
        let ids=ids.iter().map(|n|i32::try_from(*n).map_err(|_|Error::InvalidResponse)).collect::<Result<Vec<_>,_>>()?;
        // V1 is deliberately cold per request. Do not claim KV reuse yet.
        unsafe{(s.api.clear)(s.handle);}
        let decode=|ids:&[i32],pos:usize,last:bool|->Result<(),Error>{
            checked(stop)?;
            let result=unsafe{(s.api.decode)(s.handle,ids.as_ptr(),ids.len() as i32,pos as i32,last,aborted,(stop as *const AtomicBool).cast_mut().cast())};
            if result==2{return Err(Error::Cancelled);}
            if result!=0{return Err(Error::Unavailable);}
            checked(stop)
        };
        for (i,chunk) in ids.chunks(512).enumerate(){decode(chunk,i*512,(i+1)*512>=ids.len())?;}
        let sampler=Sampler{api:&s.api,handle:unsafe{(s.api.sampler)()}};
        if sampler.handle.is_null(){std::mem::forget(sampler);return Err(Error::Unavailable);}
        let mut bytes=Vec::new();let mut emitted=0usize;
        for generated in 0..max{
            checked(stop)?;
            let token=unsafe{(s.api.sample)(s.handle,sampler.handle)};
            if token<0{return Err(Error::InvalidResponse);}
            if unsafe{(s.api.eog)(s.handle,token)}{
                let text=String::from_utf8(bytes).map_err(|_|Error::InvalidResponse)?;
                if generated==0||text.trim().is_empty()||text.contains('\0'){return Err(Error::InvalidResponse);}
                return Ok(Completion{text,prompt_tokens:used,generated_tokens:generated,output_budget:max});
            }
            let mut piece=vec![0u8;256];
            let mut n=unsafe{(s.api.piece)(s.handle,token,piece.as_mut_ptr().cast(),piece.len() as i32)};
            if n<0{
                let need=n.checked_neg().ok_or(Error::InvalidResponse)? as usize;
                if need>65536{return Err(Error::InvalidResponse);}
                piece.resize(need,0);
                n=unsafe{(s.api.piece)(s.handle,token,piece.as_mut_ptr().cast(),piece.len() as i32)};
            }
            if n<0||n as usize>piece.len()||bytes.len().saturating_add(n as usize)>MAX_OUTPUT{return Err(Error::InvalidResponse);}
            bytes.extend_from_slice(&piece[..n as usize]);
            match std::str::from_utf8(&bytes[emitted..]){
                Ok(t)=>{emit(t);emitted=bytes.len();},
                Err(e) if e.error_len().is_none()=>{
                    let end=emitted+e.valid_up_to();
                    emit(std::str::from_utf8(&bytes[emitted..end]).map_err(|_|Error::InvalidResponse)?);emitted=end;
                },
                Err(_)=>return Err(Error::InvalidResponse),
            }
            if generated+1<max{decode(&[token],used as usize+generated as usize,true)?;}
        }
        Err(Error::Truncated)
    }
}
