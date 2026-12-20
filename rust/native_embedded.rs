//! Direct native inference, using a narrow header-compiled C ABI adapter.
//! No HTTP, llama-server, Python, model installation or implicit fallback.
//! Only explicitly approved exact adapter/runtime bundles may be loaded.
#![deny(unsafe_op_in_unsafe_fn)]
use crate::{native_local_model::{BackendTimings,Completion,Error},native_queue::WriterLease,native_migration_compiler::sha256};
use std::{cell::RefCell,ffi::{c_void,c_char,CString},path::{Path,PathBuf},sync::atomic::{AtomicBool,Ordering}};
pub const ADDRESS:&str="native://blackchpok";
const MAX_PROMPT:usize=4*1024*1024;
const MAX_OUTPUT:usize=1024*1024;
/// Stable adapter option codes, not GGML enum numbers.
#[repr(u32)]
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Cache{F16=0,Q8=1,Q4=2}
impl Cache{
    fn parse(s:&str)->Result<Self,Error>{match s{"f16"=>Ok(Self::F16),"q8_0"=>Ok(Self::Q8),"q4_0"=>Ok(Self::Q4),_=>Err(Error::InvalidConfig)}}
}
#[repr(u32)]
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Mapping{Read=0,Mmap=1}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct Options{context:u32,layers:i32,k:Cache,v:Cache,mapping:Mapping,kv_gpu:bool,flash:i32,cpu_moe:bool,threads:u32}
impl Options{
    fn read(get:impl Fn(&str)->Option<String>)->Result<Self,Error>{
        let value=|name:&str,default:&str|get(name).unwrap_or_else(||default.into());
        let boolean=|name:&str,default:&str|match value(name,default).as_str(){"0"=>Ok(false),"1"=>Ok(true),_=>Err(Error::InvalidConfig)};
        let o=Self{
            context:value("BLACKCHPOK_NATIVE_CONTEXT","32768").parse().map_err(|_|Error::InvalidConfig)?,
            layers:value("BLACKCHPOK_NATIVE_GPU_LAYERS","0").parse().map_err(|_|Error::InvalidConfig)?,
            k:Cache::parse(&value("BLACKCHPOK_NATIVE_CACHE_K","q8_0"))?,
            v:Cache::parse(&value("BLACKCHPOK_NATIVE_CACHE_V","q8_0"))?,
            mapping:match value("BLACKCHPOK_NATIVE_MAPPING","mmap").as_str(){"mmap"=>Mapping::Mmap,"read"=>Mapping::Read,_=>return Err(Error::InvalidConfig)},
            kv_gpu:boolean("BLACKCHPOK_NATIVE_KV_GPU","0")?,
            flash:match value("BLACKCHPOK_NATIVE_FLASH","auto").as_str(){"auto"=>-1,"off"=>0,"on"=>1,_=>return Err(Error::InvalidConfig)},
            cpu_moe:boolean("BLACKCHPOK_NATIVE_CPU_MOE","0")?,
            threads:value("BLACKCHPOK_NATIVE_THREADS","0").parse().map_err(|_|Error::InvalidConfig)?,
        };
        if !(512..=131072).contains(&o.context)||!(-1..=65536).contains(&o.layers)||o.threads>1024||
            (o.layers==0&&(o.kv_gpu||o.cpu_moe))||(o.v!=Cache::F16&&o.flash==0)||
            ((o.k==Cache::Q4||o.v==Cache::Q4)&&o.flash!=1){return Err(Error::InvalidConfig);}
        Ok(o)
    }
    fn validate(self,m:&crate::native_gguf::ModelMetadata,caps:u32)->Result<(),Error>{
        if m.context_length.is_none_or(|n|self.context>n)||m.split_count.is_some_and(|n|n>1)||
            (self.cpu_moe&&(!m.experts.is_some_and(|n|n>1)||caps&1==0))||
            ((self.k==Cache::Q4||self.v==Cache::Q4)&&caps&2==0){return Err(Error::InvalidConfig);}
        Ok(())
    }
}
/// Report file storage types, not a promise of native kernel support.
fn iq_counts(types:&std::collections::BTreeMap<u32,u64>)->(u64,u64){
    let sum=|ids:&[u32]|ids.iter().filter_map(|id|types.get(id)).fold(0u64,|a,b|a.saturating_add(*b));
    (sum(&[16,17,22]),sum(&[18,21]))
}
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
    open:unsafe extern "C" fn(*const c_char,*const c_char,u32,i32,u32,u32,u32,bool,i32,bool,u32)->Handle,
    capabilities:unsafe extern "C" fn()->u32,
    close:unsafe extern "C" fn(Handle),
    context:unsafe extern "C" fn(Handle)->u32,
    template:unsafe extern "C" fn(Handle,*const *const c_char,*const *const c_char,usize,*mut c_char,i32)->i32,
    tokenize:unsafe extern "C" fn(Handle,*const c_char,i32,*mut i32,i32)->i32,
    clear:unsafe extern "C" fn(Handle),
    trim:unsafe extern "C" fn(Handle,i32)->bool,
    pos_max:unsafe extern "C" fn(Handle)->i32,
    decode:unsafe extern "C" fn(Handle,*const i32,i32,i32,bool,Abort,*mut c_void)->i32,
    sampler:unsafe extern "C" fn()->Handle,
    sampler_free:unsafe extern "C" fn(Handle),
    sample:unsafe extern "C" fn(Handle,Handle)->i32,
    eog:unsafe extern "C" fn(Handle,i32)->bool,
    piece:unsafe extern "C" fn(Handle,i32,*mut c_char,i32)->i32,
}
impl Api{
    fn bind(l:&loader::Library)->Result<Self,Error>{
        // All casts are confined to the stable adapter's named V3 exports;
        // no llama by-value ABI structures cross the Rust boundary.
        macro_rules! sym{($n:literal,$t:ty)=>{unsafe{std::mem::transmute::<*mut c_void,$t>(l.symbol(concat!($n,"\0").as_bytes())?)}}}
        let version=sym!("bc_engine_abi",unsafe extern "C" fn()->u32);
        if unsafe{version()}!=3{return Err(Error::InvalidConfig);}
        Ok(Self{
            open:sym!("bc_open",unsafe extern "C" fn(*const c_char,*const c_char,u32,i32,u32,u32,u32,bool,i32,bool,u32)->Handle),
            capabilities:sym!("bc_capabilities",unsafe extern "C" fn()->u32),
            close:sym!("bc_close",unsafe extern "C" fn(Handle)),
            context:sym!("bc_context",unsafe extern "C" fn(Handle)->u32),
            template:sym!("bc_template",unsafe extern "C" fn(Handle,*const *const c_char,*const *const c_char,usize,*mut c_char,i32)->i32),
            tokenize:sym!("bc_tokenize",unsafe extern "C" fn(Handle,*const c_char,i32,*mut i32,i32)->i32),
            clear:sym!("bc_clear",unsafe extern "C" fn(Handle)),
            trim:sym!("bc_trim",unsafe extern "C" fn(Handle,i32)->bool),
            pos_max:sym!("bc_pos_max",unsafe extern "C" fn(Handle)->i32),
            decode:sym!("bc_decode",unsafe extern "C" fn(Handle,*const i32,i32,i32,bool,Abort,*mut c_void)->i32),
            sampler:sym!("bc_sampler",unsafe extern "C" fn()->Handle),
            sampler_free:sym!("bc_sampler_free",unsafe extern "C" fn(Handle)),
            sample:sym!("bc_sample",unsafe extern "C" fn(Handle,Handle)->i32),
            eog:sym!("bc_eog",unsafe extern "C" fn(Handle,i32)->bool),
            piece:sym!("bc_piece",unsafe extern "C" fn(Handle,i32,*mut c_char,i32)->i32),
        })
    }
}
struct Session{api:Api,handle:Handle,_library:loader::Library,_lease:WriterLease,window:u32,cached:Vec<i32>}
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
pub struct Engine{session:RefCell<Session>,timings:RefCell<Option<BackendTimings>>}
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
        let options=Options::read(|name|std::env::var(name).ok())?;
        // Check metadata before loading any native code.
        options.validate(&report.metadata,3)?;
        let folder=bridge.parent().ok_or(Error::InvalidConfig)?;
        let lease=WriterLease::acquire_named(folder,"native-inference.writer").map_err(|_|Error::InvalidConfig)?;
        let before=stamp(&model)?;
        let model_c=cstr(model.to_str().ok_or(Error::InvalidConfig)?)?;
        let folder_c=cstr(folder.to_str().ok_or(Error::InvalidConfig)?)?;
        let lib=loader::Library::open(&bridge)?;
        let api=Api::bind(&lib)?;
        let caps=unsafe{(api.capabilities)()};
        options.validate(&report.metadata,caps)?;
        let (iq2,iq3)=iq_counts(&report.storage_type_counts);
        eprintln!("NATIVE_PROFILE_REQUEST\tcontext={}\tlayers={}\tk={:?}\tv={:?}\tmapping={:?}\tkv_gpu={}\tflash={}\tcpu_moe={}\tthreads={}\tiq2_tensors={iq2}\tiq3_tensors={iq3}\tweight_payload_bytes={}\tadapter_caps={caps}",
            options.context,options.layers,options.k,options.v,options.mapping,options.kv_gpu,options.flash,options.cpu_moe,options.threads,report.tensor_data_bytes);
        let handle=unsafe{(api.open)(folder_c.as_ptr(),model_c.as_ptr(),options.context,options.layers,
            options.k as u32,options.v as u32,options.mapping as u32,options.kv_gpu,options.flash,options.cpu_moe,options.threads)};
        if handle.is_null(){return Err(Error::Unavailable);}
        let window=unsafe{(api.context)(handle)};
        let session=Session{api,handle,_library:lib,_lease:lease,window,cached:Vec::new()};
        if window<512||window>options.context||stamp(&model)?!=before{return Err(Error::WrongModel);}
        checked(stop)?;
        Ok(Self{session:RefCell::new(session),timings:RefCell::new(None)})
    }
    pub fn window(&self)->u32{self.session.borrow().window}
    pub fn last_timings(&self)->Option<BackendTimings>{*self.timings.borrow()}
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
        let mut guard=self.session.try_borrow_mut().map_err(|_|Error::Unavailable)?;
        let s=&mut *guard;
        let used=u32::try_from(ids.len()).map_err(|_|Error::ContextFull)?;
        if used==0||max==0||used.checked_add(max).is_none_or(|n|n>s.window){return Err(Error::ContextFull);}
        let ids=ids.iter().map(|n|i32::try_from(*n).map_err(|_|Error::InvalidResponse)).collect::<Result<Vec<_>,_>>()?;
        *self.timings.borrow_mut()=None;
        let started=std::time::Instant::now();
        // Never trust an old cache label after interrupted/failed decode.
        // Reuse exact token prefix only; always regenerate final logits.
        let cached=std::mem::take(&mut s.cached);
        let mut prefix=common_prefix(&cached,&ids);
        if prefix==0||unsafe{(s.api.pos_max)(s.handle)}!=cached.len() as i32-1||
            !unsafe{(s.api.trim)(s.handle,prefix as i32)}||
            unsafe{(s.api.pos_max)(s.handle)}!=prefix as i32-1{
            unsafe{(s.api.clear)(s.handle);}
            prefix=0;
            if unsafe{(s.api.pos_max)(s.handle)}!=-1{return Err(Error::Unavailable);}
        }
        let decode=|ids:&[i32],pos:usize,last:bool|->Result<(),Error>{
            checked(stop)?;
            let result=unsafe{(s.api.decode)(s.handle,ids.as_ptr(),ids.len() as i32,pos as i32,last,aborted,(stop as *const AtomicBool).cast_mut().cast())};
            if result==2{return Err(Error::Cancelled);}
            if result!=0||unsafe{(s.api.pos_max)(s.handle)}!=(pos+ids.len()) as i32-1{return Err(Error::Unavailable);}
            checked(stop)
        };
        for (i,chunk) in ids[prefix..].chunks(512).enumerate(){
            let pos=prefix+i*512;
            decode(chunk,pos,pos+chunk.len()==ids.len())?;
        }
        let prefill_ms=started.elapsed().as_secs_f64()*1000.0;
        let decode_started=std::time::Instant::now();
        let mut committed=ids.clone();
        let handle=unsafe{(s.api.sampler)()};
        if handle.is_null(){return Err(Error::Unavailable);}
        let sampler=Sampler{api:&s.api,handle};
        let mut bytes=Vec::new();let mut emitted=0usize;
        for generated in 0..max{
            checked(stop)?;
            let token=unsafe{(s.api.sample)(s.handle,sampler.handle)};
            if token<0{return Err(Error::InvalidResponse);}
            if unsafe{(s.api.eog)(s.handle,token)}{
                let text=String::from_utf8(bytes).map_err(|_|Error::InvalidResponse)?;
                if generated==0||text.trim().is_empty()||text.contains('\0'){return Err(Error::InvalidResponse);}
                let decode_ms=decode_started.elapsed().as_secs_f64()*1000.0;
                if decode_ms>0.0{
                    *self.timings.borrow_mut()=Some(BackendTimings{prompt_processed:used-prefix as u32,prompt_cached:prefix as u32,prefill_ms,decode_ms,decode_tokens_per_second:f64::from(generated)*1000.0/decode_ms});
                }
                s.cached=committed;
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
            if generated+1<max{decode(&[token],used as usize+generated as usize,true)?;committed.push(token);}
        }
        Err(Error::Truncated)
    }
}

fn common_prefix(cached:&[i32],next:&[i32])->usize{
    cached.iter().zip(next).take_while(|(a,b)|a==b).count().min(next.len().saturating_sub(1))
}
#[test]
fn exact_cache_prefix_never_reuses_final_logits(){
    assert_eq!(common_prefix(&[1,2,3,4],&[1,2,3]),2);
    assert_eq!(common_prefix(&[1,2,3],&[1,2,4,5]),2);
    assert_eq!(common_prefix(&[1,2],&[9,2]),0);
    assert_eq!(common_prefix(&[1],&[1]),0);
    assert_eq!(common_prefix(&[1],&[]),0);
}

#[test]
fn direct_profile_defaults_and_explicit_low_memory_options(){
    let base=Options::read(|_|None).unwrap();
    assert_eq!((base.k,base.v,base.mapping,base.kv_gpu,base.cpu_moe),(Cache::Q8,Cache::Q8,Mapping::Mmap,false,false));
    let get=|key:&str|match key{
        "BLACKCHPOK_NATIVE_GPU_LAYERS"=>Some("-1".into()),
        "BLACKCHPOK_NATIVE_CACHE_K"|"BLACKCHPOK_NATIVE_CACHE_V"=>Some("q4_0".into()),
        "BLACKCHPOK_NATIVE_FLASH"=>Some("on".into()),
        "BLACKCHPOK_NATIVE_CPU_MOE"=>Some("1".into()),
        _=>None};
    let o=Options::read(get).unwrap();assert_eq!((o.layers,o.k,o.v,o.flash,o.cpu_moe),(-1,Cache::Q4,Cache::Q4,1,true));
    assert!(Options::read(|k|(k=="BLACKCHPOK_NATIVE_CACHE_V").then(||"q4_0".into())).is_err());
    assert!(Options::read(|k|(k=="BLACKCHPOK_NATIVE_CPU_MOE").then(||"1".into())).is_err());
    assert!(Options::read(|k|(k=="BLACKCHPOK_NATIVE_MAPPING").then(||"unknown".into())).is_err());
    assert!(Options::read(|k|(k=="BLACKCHPOK_NATIVE_KV_GPU").then(||"yes".into())).is_err());
    assert_eq!(iq_counts(&[(16,2),(17,3),(22,1),(18,4),(21,2),(12,100)].into_iter().collect()),(6,6));
}
