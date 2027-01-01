//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-NATIVE-BRIDGE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: Windows exact approved statically linked C ABI session; no automatic loading.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: 40d155931fb66121775cc0b65c0cdcb255c8cdd8 rust/blackchpok_embedded_runtime.rs.
#![deny(unsafe_op_in_unsafe_fn)]
use crate::{blackchpok_agent::BlackChpokModelError,
    blackchpok_native_engine::BlackChpokNativeSession,
    blackchpok_native_model::BlackChpokNativeModel,
    blackchpok_runtime_bundle::{BlackChpokVerifiedBundle,BlackChpokVerifiedModel},
    blackchpok_rag::{BlackChpokLocalEmbedder,BlackChpokRagError},
    blackchpok_os_sha256::blackchpok_hex_sha256};
use std::{ffi::{c_void,c_char,CString},path::Path,sync::atomic::{AtomicBool,Ordering}};
type BlackChpokResult<T>=Result<T,BlackChpokModelError>;
static BLACKCHPOK_SESSION_ACTIVE:AtomicBool=AtomicBool::new(false);
struct BlackChpokSessionLease;
impl BlackChpokSessionLease{
    fn blackchpok_claim()->BlackChpokResult<Self>{
        BLACKCHPOK_SESSION_ACTIVE.compare_exchange(false,true,Ordering::AcqRel,Ordering::Acquire)
            .map(|_|Self).map_err(|_|BlackChpokModelError::Unavailable)
    }
}
impl Drop for BlackChpokSessionLease{fn drop(&mut self){BLACKCHPOK_SESSION_ACTIVE.store(false,Ordering::Release);}}
#[link(name="kernel32")]
extern "system"{
    fn LoadLibraryExW(path:*const u16,file:*mut c_void,flags:u32)->*mut c_void;
    fn GetProcAddress(module:*mut c_void,name:*const c_char)->*mut c_void;
    fn FreeLibrary(module:*mut c_void)->i32;
}
struct BlackChpokLibrary(*mut c_void);
impl BlackChpokLibrary{
    // SAFETY contract is enforced by the caller's independent admission.
    unsafe fn blackchpok_open(path:&Path)->BlackChpokResult<Self>{
        use std::os::windows::ffi::OsStrExt;
        let wide:Vec<u16>=path.as_os_str().encode_wide().chain(Some(0)).collect();
        if wide[..wide.len()-1].contains(&0){return Err(BlackChpokModelError::InvalidResponse);}
        // System32 only for imports. Do not search current directory,
        // PATH, or the bundle for other DLLs. Already-loaded modules and
        // transitive system/driver trust still need independent acceptance.
        let p=unsafe{LoadLibraryExW(wide.as_ptr(),std::ptr::null_mut(),0x800)};
        if p.is_null(){Err(BlackChpokModelError::Unavailable)}else{Ok(Self(p))}
    }
    fn blackchpok_symbol(&self,name:&[u8])->BlackChpokResult<*mut c_void>{
        let p=unsafe{GetProcAddress(self.0,name.as_ptr().cast())};
        if p.is_null(){Err(BlackChpokModelError::InvalidResponse)}else{Ok(p)}
    }
}
impl Drop for BlackChpokLibrary{fn drop(&mut self){unsafe{FreeLibrary(self.0);}}}
type BlackChpokHandle=*mut c_void;
type BlackChpokAbort=unsafe extern "C" fn(*mut c_void)->bool;
struct BlackChpokApi{
    open:unsafe extern "C" fn(*const c_char,*const c_char,u32,i32,u32,u32,u32,bool,i32,bool,u32)->BlackChpokHandle,
    capabilities:unsafe extern "C" fn()->u32,
    gpu_free:unsafe extern "C" fn(*const c_char)->u64,
    close:unsafe extern "C" fn(BlackChpokHandle),
    context:unsafe extern "C" fn(BlackChpokHandle)->u32,
    template:unsafe extern "C" fn(BlackChpokHandle,*const *const c_char,*const *const c_char,usize,*mut c_char,i32)->i32,
    tokenize:unsafe extern "C" fn(BlackChpokHandle,*const c_char,i32,*mut i32,i32)->i32,
    clear:unsafe extern "C" fn(BlackChpokHandle),
    trim:unsafe extern "C" fn(BlackChpokHandle,i32)->bool,
    pos_max:unsafe extern "C" fn(BlackChpokHandle)->i32,
    decode:unsafe extern "C" fn(BlackChpokHandle,*const i32,i32,i32,bool,BlackChpokAbort,*mut c_void)->i32,
    sampler:unsafe extern "C" fn()->BlackChpokHandle,
    sampler_free:unsafe extern "C" fn(BlackChpokHandle),
    sample:unsafe extern "C" fn(BlackChpokHandle,BlackChpokHandle)->i32,
    eog:unsafe extern "C" fn(BlackChpokHandle,i32)->bool,
    piece:unsafe extern "C" fn(BlackChpokHandle,i32,*mut c_char,i32)->i32,
    embed:unsafe extern "C" fn(BlackChpokHandle,*const c_char,i32,*mut f32,i32,BlackChpokAbort,*mut c_void)->i32,
}
impl BlackChpokApi{
    fn blackchpok_bind(l:&BlackChpokLibrary)->Result<Self,BlackChpokModelError>{
        // All casts are confined to the stable adapter's named V5 exports;
        // no llama by-value ABI structures cross the Rust boundary.
        macro_rules! sym{($n:literal,$t:ty)=>{unsafe{std::mem::transmute::<*mut c_void,$t>(l.blackchpok_symbol(concat!($n,"\0").as_bytes())?)}}}
        let version=sym!("bc_engine_abi",unsafe extern "C" fn()->u32);
        if unsafe{version()}!=5{return Err(BlackChpokModelError::InvalidResponse);}
        Ok(Self{
            open:sym!("bc_open",unsafe extern "C" fn(*const c_char,*const c_char,u32,i32,u32,u32,u32,bool,i32,bool,u32)->BlackChpokHandle),
            capabilities:sym!("bc_capabilities",unsafe extern "C" fn()->u32),
            gpu_free:sym!("bc_gpu_free",unsafe extern "C" fn(*const c_char)->u64),
            close:sym!("bc_close",unsafe extern "C" fn(BlackChpokHandle)),
            context:sym!("bc_context",unsafe extern "C" fn(BlackChpokHandle)->u32),
            template:sym!("bc_template",unsafe extern "C" fn(BlackChpokHandle,*const *const c_char,*const *const c_char,usize,*mut c_char,i32)->i32),
            tokenize:sym!("bc_tokenize",unsafe extern "C" fn(BlackChpokHandle,*const c_char,i32,*mut i32,i32)->i32),
            clear:sym!("bc_clear",unsafe extern "C" fn(BlackChpokHandle)),
            trim:sym!("bc_trim",unsafe extern "C" fn(BlackChpokHandle,i32)->bool),
            pos_max:sym!("bc_pos_max",unsafe extern "C" fn(BlackChpokHandle)->i32),
            decode:sym!("bc_decode",unsafe extern "C" fn(BlackChpokHandle,*const i32,i32,i32,bool,BlackChpokAbort,*mut c_void)->i32),
            sampler:sym!("bc_sampler",unsafe extern "C" fn()->BlackChpokHandle),
            sampler_free:sym!("bc_sampler_free",unsafe extern "C" fn(BlackChpokHandle)),
            sample:sym!("bc_sample",unsafe extern "C" fn(BlackChpokHandle,BlackChpokHandle)->i32),
            eog:sym!("bc_eog",unsafe extern "C" fn(BlackChpokHandle,i32)->bool),
            piece:sym!("bc_piece",unsafe extern "C" fn(BlackChpokHandle,i32,*mut c_char,i32)->i32),
            embed:sym!("bc_embed",unsafe extern "C" fn(BlackChpokHandle,*const c_char,i32,*mut f32,i32,BlackChpokAbort,*mut c_void)->i32),
        })
    }
}

unsafe extern "C" fn blackchpok_aborted(data:*mut c_void)->bool{
    data.is_null()||unsafe{&*data.cast::<AtomicBool>()}.load(Ordering::Acquire)
}
fn blackchpok_check(stop:&AtomicBool)->BlackChpokResult<()>{
    if stop.load(Ordering::Acquire){Err(BlackChpokModelError::Cancelled)}else{Ok(())}
}
fn blackchpok_cstr(s:&str)->BlackChpokResult<CString>{CString::new(s).map_err(|_|BlackChpokModelError::InvalidResponse)}
pub(crate) struct BlackChpokBridgeSession{
    api:BlackChpokApi,handle:BlackChpokHandle,sampler:BlackChpokHandle,window:u32,scope:[u8;48],
    embedding_identity:String,embedding_allowed:bool,
    _library:BlackChpokLibrary,_bundle:BlackChpokVerifiedBundle,_model:BlackChpokVerifiedModel,_lease:BlackChpokSessionLease,
}
impl Drop for BlackChpokBridgeSession{
    fn drop(&mut self){
        self.blackchpok_end_sampling();
        unsafe{(self.api.close)(self.handle);}
    }
}
/// Opens the real historical adapter only for a host that has independently
/// reviewed the exact bundle, its import table, loaded system modules, ACLs,
/// provenance/license and backend build. Hashes alone are not authorization.
/// No UI or model call site is permitted until this gate is accepted.
/// SAFETY: the V5 exports must obey their synchronous ABI, never retain
/// borrowed pointers or load unapproved code. Caller guarantees exclusive
/// process/runtime use and trusted non-adversarial storage. RAM is a measured
/// host budget, not an arbitrary model-supplied number.
pub(crate) unsafe fn blackchpok_open_admitted_model(bundle:BlackChpokVerifiedBundle,
    model:BlackChpokVerifiedModel,available_ram:u64,context:u32,allow_embeddings:bool,
    stop:&AtomicBool)->BlackChpokResult<BlackChpokNativeModel<BlackChpokBridgeSession>>{
    let session=unsafe{blackchpok_open_admitted_session(bundle,model,available_ram,context,allow_embeddings,stop)}?;
    BlackChpokNativeModel::blackchpok_new(session)
}
/// Transfer independently admitted file handles to the real worker, not a
/// loaded DLL/session. The non-Send model is created, used and destroyed
/// on that worker. Model Hub review alone must never call this constructor.
/// SAFETY: identical independent ABI, provenance, dependency, ACL and
/// measured resource requirements as blackchpok_open_admitted_model.
/// Admission must remain valid through invocation and session teardown.
pub(crate) unsafe fn blackchpok_admitted_model_factory(bundle:BlackChpokVerifiedBundle,
    model:BlackChpokVerifiedModel,available_ram:u64,context:u32,allow_embeddings:bool)
    ->impl FnOnce(&AtomicBool)->BlackChpokResult<BlackChpokNativeModel<BlackChpokBridgeSession>>+Send+'static{
    move|stop|{
        // SAFETY: the trusted caller has independently admitted this
        // exact bundle/model pair, including execution on this worker.
        unsafe{blackchpok_open_admitted_model(bundle,model,available_ram,context,allow_embeddings,stop)}
    }
}

// A cheap, read-only host preparation check before the queue is handed
// to the worker. No native code executes here. The worker still rehashes
// and rechecks live RAM before load; later failures retain existing fences.
fn blackchpok_check_host_model_budget(bundle:&BlackChpokVerifiedBundle,model:&mut BlackChpokVerifiedModel,
    available_ram:u64,context:u32,allow_embeddings:bool)->std::io::Result<()>{
    if model.blackchpok_path().starts_with(bundle.blackchpok_root()){
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    let layout=model.blackchpok_inspect_layout()?;
    let budget=crate::blackchpok_native_profile::blackchpok_v5_cpu_budget(&layout,context)
        .map_err(|_|std::io::ErrorKind::InvalidInput)?;
    if !budget.blackchpok_live_fits(available_ram,crate::blackchpok_host_memory::BlackChpokHostMemory::blackchpok_detect(),allow_embeddings){
        return Err(std::io::ErrorKind::WouldBlock.into());
    }
    Ok(())
}
// Initial host preparation may request automatic context (0). Freeze
// the resolved value into both the factory and exact session identity;
// resume paths still require the previous explicit identity.
fn blackchpok_select_initial_model_context(bundle:&BlackChpokVerifiedBundle,model:&mut BlackChpokVerifiedModel,
    available_ram:u64,context:u32,allow_embeddings:bool)->std::io::Result<u32>{
    if model.blackchpok_path().starts_with(bundle.blackchpok_root()){
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    let layout=model.blackchpok_inspect_layout()?;
    crate::blackchpok_native_profile::blackchpok_v5_select_initial_context(&layout,available_ram,
        crate::blackchpok_host_memory::BlackChpokHostMemory::blackchpok_detect(),context,allow_embeddings)
}
/// Read-only continuous native IDE entry, without a compiler or workspace
/// effect grant. It uses the same verified pair, resource and worker gates.
/// SAFETY: identical independent admission requirements as the admitted
/// model factory. This is not a Model Hub review-to-execution conversion.
pub(crate) unsafe fn blackchpok_start_admitted_readonly_agent(
    panel:&mut crate::blackchpok_queue_panel::BlackChpokQueuePanel,workspace:std::path::PathBuf,chat:String,
    bundle:BlackChpokVerifiedBundle,mut model:BlackChpokVerifiedModel,available_ram:u64,context:u32,allow_embeddings:bool)
    ->std::io::Result<()>{
    let context=blackchpok_select_initial_model_context(&bundle,&mut model,available_ram,context,allow_embeddings)?;
    let identity=crate::blackchpok_native_profile::BlackChpokV5SessionIdentity{
        bundle_digest:bundle.blackchpok_digest(),model_digest:model.blackchpok_digest(),context,allow_embeddings};
    let factory=unsafe{blackchpok_admitted_model_factory(bundle,model,available_ram,context,allow_embeddings)};
    panel.blackchpok_start_readonly_identified(workspace,chat,factory,identity)
}

/// Fresh host admission is required even after a clean read-only Stop.
/// The panel supplies the retained workspace/chat; no implicit fallback.
/// SAFETY: same independently reviewed native pair and resource admission
/// requirements as the initial read-only start.
pub(crate) unsafe fn blackchpok_resume_admitted_readonly_agent(
    panel:&mut crate::blackchpok_queue_panel::BlackChpokQueuePanel,
    bundle:BlackChpokVerifiedBundle,mut model:BlackChpokVerifiedModel,available_ram:u64,context:u32,allow_embeddings:bool)
    ->std::io::Result<()>{
    blackchpok_check_host_model_budget(&bundle,&mut model,available_ram,context,allow_embeddings)?;
    let identity=crate::blackchpok_native_profile::BlackChpokV5SessionIdentity{
        bundle_digest:bundle.blackchpok_digest(),model_digest:model.blackchpok_digest(),context,allow_embeddings};
    let factory=unsafe{blackchpok_admitted_model_factory(bundle,model,available_ram,context,allow_embeddings)};
    panel.blackchpok_resume_readonly_agent(factory,identity)
}

/// Prepare an independently admitted native read-only session for the
/// real IDE Start control. Budget/layout work runs on the trusted host
/// preparation path; the worker opens the model only after Start.
/// SAFETY: identical independent V5 admission requirements, valid through
/// the entire staged lifetime, invocation and teardown. No UI-derived grant.
pub(crate) unsafe fn blackchpok_prepare_admitted_readonly_agent(
    panel:&mut crate::blackchpok_queue_panel::BlackChpokQueuePanel,workspace:std::path::PathBuf,chat:String,
    bundle:BlackChpokVerifiedBundle,mut model:BlackChpokVerifiedModel,available_ram:u64,context:u32,allow_embeddings:bool)
    ->std::io::Result<()>{
    let context=blackchpok_select_initial_model_context(&bundle,&mut model,available_ram,context,allow_embeddings)?;
    let identity=crate::blackchpok_native_profile::BlackChpokV5SessionIdentity{
        bundle_digest:bundle.blackchpok_digest(),model_digest:model.blackchpok_digest(),context,allow_embeddings};
    let factory=unsafe{blackchpok_admitted_model_factory(bundle,model,available_ram,context,allow_embeddings)};
    panel.blackchpok_stage_agent(workspace,chat,identity,factory,None,None)
}

/// Prepare the same independently admitted Guardian lane for Start.
/// SAFETY: exact model, compiler and optional research admission must
/// already exist and remain valid while staged. Nothing is loaded here.
pub(crate) unsafe fn blackchpok_prepare_admitted_guardian_agent(
    panel:&mut crate::blackchpok_queue_panel::BlackChpokQueuePanel,workspace:std::path::PathBuf,chat:String,
    bundle:BlackChpokVerifiedBundle,mut model:BlackChpokVerifiedModel,available_ram:u64,context:u32,allow_embeddings:bool,
    compiler:crate::blackchpok_agent_worker::BlackChpokWorkerCompiler,
    research:Option<crate::blackchpok_public_research::BlackChpokPublicResearch>)->std::io::Result<()>{
    let context=blackchpok_select_initial_model_context(&bundle,&mut model,available_ram,context,allow_embeddings)?;
    let identity=crate::blackchpok_native_profile::BlackChpokV5SessionIdentity{
        bundle_digest:bundle.blackchpok_digest(),model_digest:model.blackchpok_digest(),context,allow_embeddings};
    let factory=unsafe{blackchpok_admitted_model_factory(bundle,model,available_ram,context,allow_embeddings)};
    panel.blackchpok_stage_agent(workspace,chat,identity,factory,Some(compiler),research)
}

/// Stage a fresh independently admitted pair for the retained session.
/// SAFETY: same independent ABI, provenance, host and resource gates as
/// initial preparation. Neither the retained scope nor a matching hash
/// authorizes execution. Optional compiler/research remain host-admitted.
pub(crate) unsafe fn blackchpok_prepare_admitted_resume(
    panel:&mut crate::blackchpok_queue_panel::BlackChpokQueuePanel,
    bundle:BlackChpokVerifiedBundle,mut model:BlackChpokVerifiedModel,available_ram:u64,context:u32,allow_embeddings:bool,
    compiler:Option<crate::blackchpok_agent_worker::BlackChpokWorkerCompiler>,
    research:Option<crate::blackchpok_public_research::BlackChpokPublicResearch>)->std::io::Result<()>{
    blackchpok_check_host_model_budget(&bundle,&mut model,available_ram,context,allow_embeddings)?;
    let identity=crate::blackchpok_native_profile::BlackChpokV5SessionIdentity{
        bundle_digest:bundle.blackchpok_digest(),model_digest:model.blackchpok_digest(),context,allow_embeddings};
    let factory=unsafe{blackchpok_admitted_model_factory(bundle,model,available_ram,context,allow_embeddings)};
    panel.blackchpok_stage_resume(identity,factory,compiler,research)
}

/// Unified trusted-host entry to the actual native model + continuous
/// Guardian queue panel, optionally with independently admitted public
/// research. It transfers verified file handles and existing compiler
/// authority; the UI and model cannot construct this admission.
/// SAFETY: same independent V5 ABI, provenance, dependency, ACL, runtime
/// and measured resource admission as blackchpok_admitted_model_factory.
/// Compiler and research must already be independently admitted for this
/// workspace/session. This does not turn a matching digest into approval.
pub(crate) unsafe fn blackchpok_start_admitted_guardian_agent(
    panel:&mut crate::blackchpok_queue_panel::BlackChpokQueuePanel,workspace:std::path::PathBuf,chat:String,
    bundle:BlackChpokVerifiedBundle,mut model:BlackChpokVerifiedModel,available_ram:u64,context:u32,allow_embeddings:bool,
    compiler:crate::blackchpok_agent_worker::BlackChpokWorkerCompiler,
    research:Option<crate::blackchpok_public_research::BlackChpokPublicResearch>)->std::io::Result<()>{
    let context=blackchpok_select_initial_model_context(&bundle,&mut model,available_ram,context,allow_embeddings)?;
    let identity=crate::blackchpok_native_profile::BlackChpokV5SessionIdentity{
        bundle_digest:bundle.blackchpok_digest(),model_digest:model.blackchpok_digest(),context,allow_embeddings};
    let factory=unsafe{blackchpok_admitted_model_factory(bundle,model,available_ram,context,allow_embeddings)};
    panel.blackchpok_start_guardian_identified(workspace,chat,factory,compiler,research,identity)
}

/// Trusted host resume with freshly independently admitted handles and
/// compiler, no model, workspace or chat inferred from GUI text.
/// SAFETY: identical independent admission requirements to the initial
/// start; a retained scope and matching digests grant no authority.
/// Call on a trusted preparation path, not the GUI render loop.
pub(crate) unsafe fn blackchpok_resume_admitted_guardian_agent(
    panel:&mut crate::blackchpok_queue_panel::BlackChpokQueuePanel,
    bundle:BlackChpokVerifiedBundle,mut model:BlackChpokVerifiedModel,available_ram:u64,context:u32,allow_embeddings:bool,
    compiler:crate::blackchpok_agent_worker::BlackChpokWorkerCompiler,
    research:Option<crate::blackchpok_public_research::BlackChpokPublicResearch>)->std::io::Result<()>{
    blackchpok_check_host_model_budget(&bundle,&mut model,available_ram,context,allow_embeddings)?;
    let identity=crate::blackchpok_native_profile::BlackChpokV5SessionIdentity{
        bundle_digest:bundle.blackchpok_digest(),model_digest:model.blackchpok_digest(),context,allow_embeddings};
    let factory=unsafe{blackchpok_admitted_model_factory(bundle,model,available_ram,context,allow_embeddings)};
    panel.blackchpok_resume_guardian_agent(factory,compiler,research,Some(identity))
}

// Same trusted-host gate and exclusive lease for the physical ABI rehearsal.
// Private: no new caller authority, unchecked constructor or second model load.
unsafe fn blackchpok_open_admitted_session(bundle:BlackChpokVerifiedBundle,
    model:BlackChpokVerifiedModel,available_ram:u64,context:u32,allow_embeddings:bool,
    stop:&AtomicBool)->BlackChpokResult<BlackChpokBridgeSession>{
    // SAFETY: independent product admission remains the caller's obligation.
    unsafe{blackchpok_open_checked_session(bundle,model,available_ram,context,allow_embeddings,stop)}
}
// Private shared execution path. All product callers must pass through
// admitted_session. The separately compiled test harness can exercise the
// same loader in an isolated disposable review environment, without
// creating an admission record or granting authority to a product build.
unsafe fn blackchpok_open_checked_session(mut bundle:BlackChpokVerifiedBundle,
    mut model:BlackChpokVerifiedModel,available_ram:u64,context:u32,allow_embeddings:bool,
    stop:&AtomicBool)->BlackChpokResult<BlackChpokBridgeSession>{
    blackchpok_check(stop)?;
    if !crate::blackchpok_native_profile::blackchpok_v5_cpu_supported(){
        return Err(BlackChpokModelError::Unavailable);
    }
    let lease=BlackChpokSessionLease::blackchpok_claim()?;
    let blackchpok_hash_error=|error:std::io::Error|if error.kind()==std::io::ErrorKind::Interrupted&&stop.load(Ordering::Acquire){
        BlackChpokModelError::Cancelled
    }else{BlackChpokModelError::Unavailable};
    bundle.blackchpok_recheck_cancellable(stop).map_err(blackchpok_hash_error)?;
    blackchpok_check(stop)?;
    model.blackchpok_recheck_cancellable(stop).map_err(blackchpok_hash_error)?;
    blackchpok_check(stop)?;
    if model.blackchpok_path().starts_with(bundle.blackchpok_root()){return Err(BlackChpokModelError::Unavailable);}
    let layout=model.blackchpok_inspect_layout().map_err(|_|BlackChpokModelError::Unavailable)?;
    // The Model Hub review uses this exact same conservative budget.
    // A budget match alone never authorizes a library or model.
    let budget=crate::blackchpok_native_profile::blackchpok_v5_cpu_budget(&layout,context)?;
    // A verified host budget can become stale during hashing or queue
    // residence. Clamp it to a fresh OS observation; never increase it.
    let blackchpok_live_fits=||{
        budget.blackchpok_live_fits(available_ram,crate::blackchpok_host_memory::BlackChpokHostMemory::blackchpok_detect(),allow_embeddings)
    };
    if !blackchpok_live_fits(){return Err(BlackChpokModelError::Unavailable);}
    let folder=blackchpok_cstr(bundle.blackchpok_root().to_str().ok_or(BlackChpokModelError::Unavailable)?)?;
    let model_name=blackchpok_cstr(model.blackchpok_path().to_str().ok_or(BlackChpokModelError::Unavailable)?)?;
    // The GGUF hash may take minutes. Fence the complete originally
    // admitted bundle again immediately before entering the native ABI.
    bundle.blackchpok_check_inventory_revision(Some(stop)).map_err(blackchpok_hash_error)?;
    model.blackchpok_check_revision().map_err(blackchpok_hash_error)?;
    blackchpok_check(stop)?;
    let library=unsafe{BlackChpokLibrary::blackchpok_open(&bundle.blackchpok_bridge())}?;
    let api=BlackChpokApi::blackchpok_bind(&library)?;
    // Binding may have taken time. Do not begin another blocking model
    // load if cancellation was requested while the library was opening.
    blackchpok_check(stop)?;
    if !blackchpok_live_fits(){return Err(BlackChpokModelError::Unavailable);}
    bundle.blackchpok_check_inventory_revision(Some(stop)).map_err(blackchpok_hash_error)?;
    model.blackchpok_check_revision().map_err(blackchpok_hash_error)?;
    blackchpok_check(stop)?;
    let threads=crate::blackchpok_native_profile::blackchpok_v5_threads();
    let handle=unsafe{(api.open)(folder.as_ptr(),model_name.as_ptr(),context,0,0,0,1,false,0,false,threads)};
    if handle.is_null(){return Err(BlackChpokModelError::Unavailable);}
    let window=unsafe{(api.context)(handle)};
    let mut scope=[0u8;48];scope[..32].copy_from_slice(&model.blackchpok_digest());scope[32..].copy_from_slice(&bundle.blackchpok_digest()[..16]);
    let embedding_identity=format!("blackchpok-v5-mean-l2:{}:{}:{}",blackchpok_hex_sha256(bundle.blackchpok_digest()),blackchpok_hex_sha256(model.blackchpok_digest()),window);
    let session=BlackChpokBridgeSession{api,handle,sampler:std::ptr::null_mut(),window,scope,embedding_identity,embedding_allowed:allow_embeddings,
        _library:library,_bundle:bundle,_model:model,_lease:lease};
    if window<512||window>context{return Err(BlackChpokModelError::Unavailable);}
    // Native model allocation is another potentially long call. The
    // session owns the model, bundle, DLL and process lease before these
    // checks, so any failure closes the native handle on the same thread.
    blackchpok_check(stop)?;
    session._bundle.blackchpok_check_inventory_revision(Some(stop)).map_err(blackchpok_hash_error)?;
    session._model.blackchpok_check_revision().map_err(blackchpok_hash_error)?;
    blackchpok_check(stop)?;
    // The pre-load budget is an estimate, not measured allocation.
    // Release the owned native handle before reserving any task if the
    // actual allocation consumed the protected host headroom.
    if !crate::blackchpok_host_memory::BlackChpokHostMemory::blackchpok_detect().blackchpok_resident_headroom(){
        return Err(BlackChpokModelError::Unavailable);
    }
    Ok(session)
}
impl BlackChpokNativeSession for BlackChpokBridgeSession{
    fn blackchpok_local_embedding_identity(&self)->Option<&str>{
        self.embedding_allowed.then_some(self.embedding_identity.as_str())
    }
    fn blackchpok_local_embedding(&mut self,text:&str,stop:&AtomicBool)->Result<Vec<f64>,BlackChpokRagError>{
        self.blackchpok_embed_with_stop(text,stop)
    }
    fn blackchpok_window(&self)->u32{self.window}
    fn blackchpok_cache_scope(&self)->[u8;48]{self.scope}
    fn blackchpok_tokenize(&mut self,system:&str,user:&str,stop:&AtomicBool)->BlackChpokResult<Vec<u32>>{
        blackchpok_check(stop)?;
        let roles=[blackchpok_cstr("system")?,blackchpok_cstr("user")?];
        let contents=[blackchpok_cstr(system)?,blackchpok_cstr(user)?];
        let roles=roles.each_ref().map(|s|s.as_ptr());let contents=contents.each_ref().map(|s|s.as_ptr());
        let size=system.len().saturating_add(user.len());
        let mut prompt=vec![0u8;size.saturating_add(1024).min(4*1024*1024)];
        let mut n=unsafe{(self.api.template)(self.handle,roles.as_ptr(),contents.as_ptr(),2,prompt.as_mut_ptr().cast(),prompt.len() as i32)};
        blackchpok_check(stop)?;
        if n<=0||n as usize>=4*1024*1024{return Err(BlackChpokModelError::InvalidResponse);}
        if n as usize>=prompt.len(){
            prompt.resize(n as usize+1,0);
            blackchpok_check(stop)?;
            n=unsafe{(self.api.template)(self.handle,roles.as_ptr(),contents.as_ptr(),2,prompt.as_mut_ptr().cast(),prompt.len() as i32)};
        }
        blackchpok_check(stop)?;
        if n<=0||n as usize>=prompt.len(){return Err(BlackChpokModelError::InvalidResponse);}
        prompt.truncate(n as usize);
        let mut ids=vec![0i32;self.window as usize];
        blackchpok_check(stop)?;
        let n=unsafe{(self.api.tokenize)(self.handle,prompt.as_ptr().cast(),prompt.len() as i32,ids.as_mut_ptr(),ids.len() as i32)};
        blackchpok_check(stop)?;
        if n<=0||n as usize>ids.len(){return Err(BlackChpokModelError::ContextUnavailable);}
        ids.truncate(n as usize);blackchpok_check(stop)?;
        ids.into_iter().map(|v|u32::try_from(v).map_err(|_|BlackChpokModelError::InvalidResponse)).collect()
    }
    fn blackchpok_position(&self)->BlackChpokResult<usize>{
        let pos=unsafe{(self.api.pos_max)(self.handle)};
        if pos< -1||pos>=self.window as i32{return Err(BlackChpokModelError::InvalidResponse);}
        Ok((pos+1) as usize)
    }
    fn blackchpok_clear(&mut self)->BlackChpokResult<()>{unsafe{(self.api.clear)(self.handle);}Ok(())}
    fn blackchpok_trim(&mut self,keep:usize)->BlackChpokResult<()>{
        if keep>self.window as usize||!unsafe{(self.api.trim)(self.handle,keep as i32)}{return Err(BlackChpokModelError::Unavailable);}Ok(())
    }
    fn blackchpok_decode(&mut self,ids:&[u32],position:usize,last:bool,stop:&AtomicBool)->BlackChpokResult<()>{
        blackchpok_check(stop)?;
        if ids.is_empty()||ids.len()>512||position.checked_add(ids.len()).is_none_or(|n|n>self.window as usize){return Err(BlackChpokModelError::ContextUnavailable);}
        let ids=ids.iter().map(|v|i32::try_from(*v).map_err(|_|BlackChpokModelError::InvalidResponse)).collect::<Result<Vec<_>,_>>()?;
        let rc=unsafe{(self.api.decode)(self.handle,ids.as_ptr(),ids.len() as i32,position as i32,last,blackchpok_aborted,(stop as *const AtomicBool).cast_mut().cast())};
        if rc==2||stop.load(Ordering::Acquire){return Err(BlackChpokModelError::Cancelled);}
        if rc!=0{return Err(BlackChpokModelError::Unavailable);}Ok(())
    }
    fn blackchpok_begin_sampling(&mut self)->BlackChpokResult<()>{
        if !self.sampler.is_null(){return Err(BlackChpokModelError::Unavailable);}
        self.sampler=unsafe{(self.api.sampler)()};
        if self.sampler.is_null(){Err(BlackChpokModelError::Unavailable)}else{Ok(())}
    }
    fn blackchpok_sample(&mut self)->BlackChpokResult<Option<u32>>{
        if self.sampler.is_null(){return Err(BlackChpokModelError::Unavailable);}
        let token=unsafe{(self.api.sample)(self.handle,self.sampler)};
        if token<0{return Err(BlackChpokModelError::InvalidResponse);}
        if unsafe{(self.api.eog)(self.handle,token)}{Ok(None)}else{Ok(Some(token as u32))}
    }
    fn blackchpok_piece(&mut self,token:u32)->BlackChpokResult<Vec<u8>>{
        let token=i32::try_from(token).map_err(|_|BlackChpokModelError::InvalidResponse)?;
        let mut piece=vec![0u8;256];
        let mut n=unsafe{(self.api.piece)(self.handle,token,piece.as_mut_ptr().cast(),piece.len() as i32)};
        if n<0{
            let need=n.checked_neg().ok_or(BlackChpokModelError::InvalidResponse)? as usize;
            if need>65536{return Err(BlackChpokModelError::InvalidResponse);}
            piece.resize(need,0);n=unsafe{(self.api.piece)(self.handle,token,piece.as_mut_ptr().cast(),piece.len() as i32)};
        }
        if n<0||n as usize>piece.len(){return Err(BlackChpokModelError::InvalidResponse);}
        piece.truncate(n as usize);Ok(piece)
    }
    fn blackchpok_end_sampling(&mut self){
        if !self.sampler.is_null(){unsafe{(self.api.sampler_free)(self.sampler);}self.sampler=std::ptr::null_mut();}
    }
}
impl BlackChpokBridgeSession{
    fn blackchpok_embed_with_stop(&mut self,text:&str,stop:&AtomicBool)->Result<Vec<f64>,BlackChpokRagError>{
        if stop.load(Ordering::Acquire)||!self.embedding_allowed||!self.sampler.is_null()||text.trim().is_empty()||text.len()>65536||text.contains('\0'){
            return Err(BlackChpokRagError::Embedding);
        }
        let before=self.blackchpok_position().map_err(|_|BlackChpokRagError::Embedding)?;
        let mut out=vec![0f32;crate::blackchpok_vector_rank::BLACKCHPOK_MAX_DIM];
        let n=unsafe{(self.api.embed)(self.handle,text.as_ptr().cast(),text.len() as i32,out.as_mut_ptr(),out.len() as i32,
            blackchpok_aborted,(stop as *const AtomicBool).cast_mut().cast())};
        if stop.load(Ordering::Acquire)||n<=0||n as usize>out.len()||self.blackchpok_position().ok()!=Some(before){return Err(BlackChpokRagError::Embedding);}
        out.truncate(n as usize);
        let mut values=out.into_iter().map(f64::from).collect::<Vec<_>>();
        let norm=values.iter().map(|v|v*v).sum::<f64>().sqrt();
        if !norm.is_finite()||norm<=0.0{return Err(BlackChpokRagError::Embedding);}
        for v in &mut values{*v/=norm;}
        Ok(values)
    }
}
impl BlackChpokLocalEmbedder for BlackChpokBridgeSession{
    fn blackchpok_identity(&self)->&str{&self.embedding_identity}
    fn blackchpok_embed(&mut self,text:&str)->Result<Vec<f64>,BlackChpokRagError>{
        self.blackchpok_embed_with_stop(text,&AtomicBool::new(false))
    }
}

#[cfg(test)]
mod blackchpok_acceptance_tests{
    use super::*;
    use crate::{blackchpok_agent::{BlackChpokAgentAction,BlackChpokAgentPrompt,BlackChpokLocalModel},
        blackchpok_verification::BlackChpokPermissionMode,
        blackchpok_runtime_bundle::{blackchpok_verify_bundle,blackchpok_verify_model}};
    // Validate the real first-party lease without loading any DLL or
    // reading a model. Physical inference remains a separate gate.
    #[test]
    fn blackchpok_v5_exclusive_session_lease_releases(){
        let lease=BlackChpokSessionLease::blackchpok_claim().unwrap();
        assert!(matches!(BlackChpokSessionLease::blackchpok_claim(),Err(BlackChpokModelError::Unavailable)));
        drop(lease);
        let _next=BlackChpokSessionLease::blackchpok_claim().unwrap();
    }
    #[test]
    fn blackchpok_v5_abort_callback_observes_host_stop(){
        let stop=AtomicBool::new(false);
        let data=(&stop as *const AtomicBool).cast_mut().cast();
        assert!(!unsafe{blackchpok_aborted(data)});
        stop.store(true,Ordering::Release);
        assert!(unsafe{blackchpok_aborted(data)});
        assert!(unsafe{blackchpok_aborted(std::ptr::null_mut())});
    }
    // The independent CPU acceptance lane must exercise a callback invoked
    // by the native decode, not just a pre-cancelled Rust generation.
    unsafe extern "C" fn blackchpok_acceptance_abort(data:*mut c_void)->bool{
        if data.is_null(){return true;}
        unsafe{&*data.cast::<AtomicBool>()}.store(true,Ordering::Release);
        true
    }
    // Real model/native ABI review on a fresh disposable public CI
    // runner, not an independent admission or owner-PC acceptance.
    // This test cannot issue a product host profile or change its pins.
    #[test]
    #[ignore="isolated hosted build and exact public GGUF fixture only"]
    fn blackchpok_v5_hosted_cpu_inference_review(){
        use std::{path::PathBuf,time::Instant};
        assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(),Ok("true"));
        assert_eq!(std::env::var("RUNNER_OS").as_deref(),Ok("Windows"));
        assert_eq!(std::env::var("RUNNER_ARCH").as_deref(),Ok("X64"));
        let root=PathBuf::from(std::env::var_os("RUNNER_TEMP").unwrap()).canonicalize().unwrap()
            .join("blackchpok_v5_review");
        let bundle_path=root.join("runtime-bundle");
        let model_path=root.join("blackchpok_review_model.gguf");
        let manifest_pin=std::env::var("BLACKCHPOK_REVIEW_BUNDLE_SHA256").unwrap();
        let model_pin=std::env::var("BLACKCHPOK_REVIEW_MODEL_SHA256").expect("pinned hosted model SHA-256");
        let bundle=blackchpok_verify_bundle(&bundle_path,&manifest_pin).unwrap();
        let model=blackchpok_verify_model(&model_path,&model_pin).unwrap();
        let ram=crate::blackchpok_host_memory::BlackChpokHostMemory::blackchpok_detect()
            .available_bytes.expect("measured available memory");
        let stop=AtomicBool::new(false);
        // SAFETY: test executable only, isolated runner; exact locally
        // built DLL after existing static ABI/PE/import/CFG gates, exact
        // public model bytes, retained handles and the same checked loader.
        // This is executable review evidence, NOT a product trust grant.
        let mut session=unsafe{blackchpok_open_checked_session(bundle,model,ram,512,true,&stop)}.unwrap();
        assert_eq!(session.blackchpok_window(),512);
        let ids=session.blackchpok_tokenize("You are a concise assistant.","Complete this sentence: The sky is",&stop).unwrap();
        assert!(!ids.is_empty()&&ids.len()+16<512);
        let native_ids=ids.iter().map(|&v|i32::try_from(v).unwrap()).collect::<Vec<_>>();
        let called=AtomicBool::new(false);
        let rc=unsafe{(session.api.decode)(session.handle,native_ids.as_ptr(),native_ids.len() as i32,0,true,
            blackchpok_acceptance_abort,(&called as *const AtomicBool).cast_mut().cast())};
        assert!(called.load(Ordering::Acquire),"actual decode did not call abort");
        assert_eq!(rc,2,"actual decode did not abort");
        session.blackchpok_clear().unwrap();
        assert_eq!(session.blackchpok_position().unwrap(),0);
        session.blackchpok_decode(&ids,0,true,&stop).unwrap();
        assert_eq!(session.blackchpok_position().unwrap(),ids.len());
        let started=Instant::now();
        let mut generated=0usize;let mut bytes=0usize;
        session.blackchpok_begin_sampling().unwrap();
        for _ in 0..8{
            let Some(token)=session.blackchpok_sample().unwrap()else{break;};
            bytes+=session.blackchpok_piece(token).unwrap().len();
            session.blackchpok_decode(&[token],ids.len()+generated,true,&stop).unwrap();
            generated+=1;
        }
        session.blackchpok_end_sampling();
        assert!(generated>0&&bytes>0,"no real sampled output");
        assert_eq!(session.blackchpok_position().unwrap(),ids.len()+generated);
        let elapsed=started.elapsed();
        let before=session.blackchpok_position().unwrap();
        let embedded=session.blackchpok_embed_with_stop("BlackChpok isolated inference review",&stop).unwrap();
        assert!(!embedded.is_empty()&&embedded.iter().all(|v|v.is_finite()));
        assert!((embedded.iter().map(|v|v*v).sum::<f64>()-1.0).abs()<1e-6);
        assert_eq!(session.blackchpok_position().unwrap(),before);
        session.blackchpok_trim(ids.len()).unwrap();
        assert_eq!(session.blackchpok_position().unwrap(),ids.len());
        session.blackchpok_clear().unwrap();
        assert_eq!(session.blackchpok_position().unwrap(),0);
        session.blackchpok_decode(&ids,0,true,&stop).unwrap();
        assert_eq!(session.blackchpok_position().unwrap(),ids.len());
        drop(session);
        let _released=BlackChpokSessionLease::blackchpok_claim().unwrap();
        println!("BLACKCHPOK_V5_HOSTED_CPU_INFERENCE_REVIEW_OK tokens={generated} bytes={bytes} elapsed_ms={} embedding_dim={}",
            elapsed.as_millis(),embedded.len());
    }
    #[cfg(target_arch="x86_64")]
    #[test]
    #[ignore="disposable hosted model and LPAC compiler fixture only"]
    fn blackchpok_v5_hosted_guardian_integration(){
        use crate::{blackchpok_agent_worker::{BlackChpokWorkerCompiler,BlackChpokAgentWorker,BlackChpokWorkerStatus},
            blackchpok_queue::{BlackChpokNativeQueue,BlackChpokNewTask},
            blackchpok_windows_compiler::BlackChpokHostedCompilerFixture,
            blackchpok_autonomous_policy::BlackChpokTaskStatus};
        use std::{fs,path::PathBuf,time::{Duration,Instant}};
        assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(),Ok("true"));
        assert_eq!(std::env::var("RUNNER_OS").as_deref(),Ok("Windows"));
        assert_eq!(std::env::var("RUNNER_ARCH").as_deref(),Ok("X64"));
        let root=PathBuf::from(std::env::var_os("RUNNER_TEMP").unwrap()).canonicalize().unwrap().join("blackchpok_v5_review");
        let bundle=blackchpok_verify_bundle(&root.join("runtime-bundle"),
            &std::env::var("BLACKCHPOK_REVIEW_BUNDLE_SHA256").unwrap()).unwrap();
        let model_pin=std::env::var("BLACKCHPOK_REVIEW_MODEL_SHA256").expect("pinned hosted model SHA-256");
        let model=blackchpok_verify_model(&root.join("blackchpok_review_model.gguf"),&model_pin).unwrap();
        let ram=crate::blackchpok_host_memory::BlackChpokHostMemory::blackchpok_detect().available_bytes.unwrap();
        let (fixture,compiler,profile)=BlackChpokHostedCompilerFixture::blackchpok_create();
        let compiler=BlackChpokWorkerCompiler::blackchpok_new(profile,compiler).unwrap();
        let file=fixture.workspace.join("sample.rs");
        fs::write(&file,b"pub fn f()->u32{1}").unwrap();
        let mut queue=BlackChpokNativeQueue::blackchpok_open_indexed(&fixture.queue).unwrap();
        queue.blackchpok_enqueue(BlackChpokNewTask{id:"hosted-guardian".into(),chat_id:"hosted-guardian".into(),
            workspace:fixture.workspace.to_str().unwrap().into(),from_user:true,dependencies:vec![],
            goal:r#"Change sample.rs from pub fn f()->u32{1} to pub fn f()->u32{2}. First output {"action":"read","path":"sample.rs"}. Then output {"action":"edit_exact","path":"sample.rs","old":"{1}","new":"{2}","replace_all":false}. After approved edit output {"action":"final","text":"BLACKCHPOK_HOSTED_OK"}. Return one action at a time."#.into()}).unwrap();
        // SAFETY: exact public CI fixture after the existing native
        // static/ABI review, actual isolated LPAC compiler; the private
        // checked loader is compiled here only for the hosted test.
        let factory=move|stop:&AtomicBool|{
            let session=unsafe{blackchpok_open_checked_session(bundle,model,ram,2048,false,stop)}?;
            BlackChpokNativeModel::blackchpok_new(session)
        };
        let mut worker=BlackChpokAgentWorker::blackchpok_start_guardian(queue,fixture.workspace.clone(),
            "hosted-guardian".into(),factory,compiler).unwrap();
        let wait=|worker:&mut BlackChpokAgentWorker,condition:fn(&BlackChpokAgentWorker)->bool|{
            let deadline=Instant::now()+Duration::from_secs(180);
            loop{
                if let Some(exit)=worker.blackchpok_poll(){panic!("Real hosted agent exited: {:?}",exit.result);}
                if condition(worker){return;}
                assert!(Instant::now()<deadline,"Real hosted agent deadline");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        wait(&mut worker,|w|w.blackchpok_review().is_some());
        assert!(worker.blackchpok_review_is_edit());
        assert_eq!(worker.blackchpok_review(),Some("Path: \"sample.rs\"\nCompiler receipt: verified\nBefore: \"pub fn f()->u32{1}\"\nAfter: \"pub fn f()->u32{2}\""));
        assert_eq!(fs::read(&file).unwrap(),b"pub fn f()->u32{1}");
        assert!(worker.blackchpok_accept());
        wait(&mut worker,|w|w.blackchpok_review().is_some());
        assert!(!worker.blackchpok_review_is_edit());
        assert_eq!(worker.blackchpok_review(),Some("BLACKCHPOK_HOSTED_OK"));
        assert_eq!(fs::read(&file).unwrap(),b"pub fn f()->u32{2}");
        assert!(worker.blackchpok_accept());
        wait(&mut worker,|w|w.blackchpok_idle());
        let stats=worker.blackchpok_metrics().unwrap();
        assert_eq!((stats.model_loads,stats.accepted_tasks),(1,1));
        assert!(stats.model.is_some());
        worker.blackchpok_stop();
        let deadline=Instant::now()+Duration::from_secs(30);
        let exit=loop{
            if let Some(exit)=worker.blackchpok_poll(){break exit;}
            assert!(Instant::now()<deadline,"Real hosted worker stop deadline");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(exit.result,Ok(BlackChpokWorkerStatus::Stopped));
        drop(exit.queue.unwrap());
        assert!(!BLACKCHPOK_SESSION_ACTIVE.load(Ordering::Acquire));
        let queue=BlackChpokNativeQueue::blackchpok_open_indexed(&fixture.queue).unwrap();
        assert_eq!(queue.blackchpok_tasks()[0].status,BlackChpokTaskStatus::Done);
        assert_eq!(queue.blackchpok_tasks()[0].result,"BLACKCHPOK_HOSTED_OK");
        assert!(!queue.blackchpok_tasks()[0].blackchpok_receipts().unwrap().is_empty());
        println!("BLACKCHPOK_HOSTED_REAL_MODEL_GUARDIAN_DURABLE_EDIT_OK");
    }
    // Explicit physical-host acceptance only. This cannot be run by
    // ordinary CI, Model Hub discovery or an AI-generated tool action.
    #[test]
    #[ignore="requires independently reviewed immutable V5 bundle, model, OS imports and measured RAM budget"]
    fn blackchpok_v5_admitted_physical_rehearsal(){
        assert_eq!(std::env::var("BLACKCHPOK_TEST_V5_ADMITTED").as_deref(),Ok("explicit-host-review"));
        let root=std::path::PathBuf::from(std::env::var_os("BLACKCHPOK_TEST_V5_BUNDLE").expect("reviewed bundle path required"));
        let path=std::path::PathBuf::from(std::env::var_os("BLACKCHPOK_TEST_V5_MODEL").expect("reviewed model path required"));
        let bundle_pin=std::env::var("BLACKCHPOK_TEST_V5_BUNDLE_SHA256").expect("independent bundle pin required");
        let model_pin=std::env::var("BLACKCHPOK_TEST_V5_MODEL_SHA256").expect("independent model pin required");
        let ram=std::env::var("BLACKCHPOK_TEST_V5_RAM_BYTES").expect("measured host budget required").parse::<u64>().unwrap();
        let bundle=blackchpok_verify_bundle(&root,&bundle_pin).unwrap();
        let model=blackchpok_verify_model(&path,&model_pin).unwrap();
        let stop=AtomicBool::new(false);
        // SAFETY: This ignored test is only for a host that has already
        // independently accepted the complete V5 ABI and its dependencies.
        // The environment opt-in is a test interlock, NOT an attestation.
        let mut session=unsafe{blackchpok_open_admitted_session(bundle,model,ram,
            crate::blackchpok_native_profile::BLACKCHPOK_V5_REVIEW_CONTEXT,true,&stop)}.unwrap();
        let ids=session.blackchpok_tokenize("Synthetic CPU abort rehearsal.","Return a short test response.",&stop).unwrap();
        assert!(!ids.is_empty()&&ids.len()<=512);
        let native_ids=ids.iter().map(|v|i32::try_from(*v).unwrap()).collect::<Vec<_>>();
        assert_eq!(session.blackchpok_position().unwrap(),0);
        let called=AtomicBool::new(false);
        // Upstream exact reviewed CPU ABI returns 2 on aborted decode; the
        // callback is synchronous and may be invoked by worker threads.
        // Its stack data lives through the entire call.
        let rc=unsafe{(session.api.decode)(session.handle,native_ids.as_ptr(),
            native_ids.len() as i32,0,true,blackchpok_acceptance_abort,
            (&called as *const AtomicBool).cast_mut().cast())};
        assert!(called.load(Ordering::Acquire),"native abort callback was not called");
        assert_eq!(rc,2,"native decode did not report abort");
        session.blackchpok_clear().unwrap();
        assert_eq!(session.blackchpok_position().unwrap(),0);
        // Successful decode with the ordinary non-cancelled callback
        // demonstrates that the aborted context can be cleared and reused.
        session.blackchpok_decode(&ids,0,true,&stop).unwrap();
        assert_eq!(session.blackchpok_position().unwrap(),ids.len());
        session.blackchpok_clear().unwrap();
        assert_eq!(session.blackchpok_position().unwrap(),0);
        println!("BLACKCHPOK_V5_NATIVE_ABORT_CALLBACK_OK");
        let mut native=BlackChpokNativeModel::blackchpok_new(session).unwrap();
        let prompt=BlackChpokAgentPrompt{
            goal:"Return only a final action JSON object with the text BLACKCHPOK_V5_PROBE. Do not read or edit files.",
            events:&[],mode:BlackChpokPermissionMode::ReadOnly,
        };
        let first=native.blackchpok_embed("BlackChpok native embedding probe").unwrap();
        assert!(!first.is_empty()&&first.iter().all(|v|v.is_finite()));
        assert!((first.iter().map(|v|v*v).sum::<f64>()-1.0).abs()<1e-6);
        let tokens=native.blackchpok_prompt_tokens_for(&prompt,128).unwrap();
        assert!(tokens>0&&tokens+128<=native.blackchpok_context_window());
        stop.store(true,Ordering::Release);
        assert!(matches!(native.blackchpok_generate(&prompt,128,&stop),Err(BlackChpokModelError::Cancelled)));
        stop.store(false,Ordering::Release);
        for _ in 0..2{
            native.blackchpok_prompt_tokens_for(&prompt,128).unwrap();
            assert!(matches!(native.blackchpok_generate(&prompt,128,&stop),
                Ok(BlackChpokAgentAction::Final{text}) if text=="BLACKCHPOK_V5_PROBE"));
        }
        let after=native.blackchpok_embed("BlackChpok native embedding probe").unwrap();
        assert_eq!(first.len(),after.len());
        assert!(first.iter().zip(&after).map(|(a,b)|a*b).sum::<f64>()>0.999);
        println!("BLACKCHPOK_V5_PHYSICAL_MODEL_AND_EMBEDDING_OK");

        // Same admitted session, actual native model and durable agent. The
        // acceptance fixture creates only an isolated synthetic profile.
        use crate::{blackchpok_agent::BlackChpokAgent,
            blackchpok_agent_worker::{blackchpok_execute_host_review,BlackChpokWorkerStatus},
            blackchpok_queue::BlackChpokNativeQueue,
            blackchpok_autonomous_policy::BlackChpokTaskStatus};
        use std::{fs,path::PathBuf};
        struct BlackChpokProbeRoot(PathBuf);
        impl Drop for BlackChpokProbeRoot{
            fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}
        }
        let root=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_v5_agent_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&root).unwrap();
        let root=BlackChpokProbeRoot(root);
        let profile=root.0.join("profile");
        let workspace=root.0.join("workspace");
        fs::create_dir(&profile).unwrap();
        fs::create_dir(&workspace).unwrap();
        let mut agent=BlackChpokAgent::blackchpok_open(&profile,&workspace,BlackChpokPermissionMode::ReadOnly).unwrap();
        agent.blackchpok_enqueue("native-probe".into(),"native-review".into(),prompt.goal.into(),true,vec![]).unwrap();
        assert!(agent.blackchpok_start_next("native-review").unwrap());
        // Same host review boundary as the background IDE worker. Keep
        // this already-admitted non-Send native session on its own thread.
        assert_eq!(blackchpok_execute_host_review(&mut agent,&mut native,128,8,&stop,|agent,text|{
            assert_eq!(text,"BLACKCHPOK_V5_PROBE");
            assert_eq!(agent.blackchpok_tasks()[0].status,BlackChpokTaskStatus::Active);
            assert!(agent.blackchpok_events().is_empty());
            true // synthetic host accepts only the exact known result
        }),Ok(BlackChpokWorkerStatus::Accepted));
        let queue=agent.blackchpok_release_queue().unwrap();
        drop(queue);
        let queue=BlackChpokNativeQueue::blackchpok_open(&profile).unwrap();
        assert_eq!(queue.blackchpok_tasks()[0].status,BlackChpokTaskStatus::Done);
        assert_eq!(queue.blackchpok_tasks()[0].result,"BLACKCHPOK_V5_PROBE");
        assert!(queue.blackchpok_tasks()[0].blackchpok_receipts().unwrap().is_empty());
        assert!(fs::read_dir(&workspace).unwrap().next().is_none());
        drop(queue);
        println!("BLACKCHPOK_V5_PHYSICAL_AGENT_QUEUE_OK");
    }

    // Deliberately ignored: this joins three independent physical
    // admissions on a dedicated fixture host. Never provisions an LPAC,
    // installs software, edits real data or accepts arbitrary model effects.
    #[cfg(target_arch="x86_64")]
    #[test]
    #[ignore="requires independently admitted V5, LPAC and public HTTPS fixture"]
    fn blackchpok_v5_guardian_public_https_physical_rehearsal(){
        use crate::{blackchpok_agent_worker::{BlackChpokAgentWorker,BlackChpokWorkerCompiler,BlackChpokWorkerStatus},
            blackchpok_queue::{BlackChpokNativeQueue,BlackChpokNewTask,BlackChpokOperationState},
            blackchpok_windows_compiler::BlackChpokWindowsCompiler,
            blackchpok_public_research::blackchpok_physical_https_fixture,
            blackchpok_autonomous_policy::BlackChpokTaskStatus,
            blackchpok_os_sha256::blackchpok_parse_sha256};
        use std::{fs,io::Write,path::PathBuf,time::{Duration,Instant}};
        for name in ["BLACKCHPOK_TEST_V5_ADMITTED","BLACKCHPOK_TEST_LPAC_ADMITTED","BLACKCHPOK_TEST_HTTPS_ADMITTED"]{
            assert_eq!(std::env::var(name).as_deref(),Ok("explicit-host-review"));
        }
        let env=|name:&str|std::env::var(name).expect("explicit independently reviewed fixture configuration required");
        let dir=|name:&str|{
            let path=PathBuf::from(env(name));
            assert!(path.is_absolute()&&path.canonicalize().unwrap()==path&&path.is_dir()&&path.parent().is_some());
            path
        };
        let root=dir("BLACKCHPOK_TEST_LPAC_ROOT");
        let workspace=dir("BLACKCHPOK_TEST_LPAC_WORKSPACE");
        let queue_root=dir("BLACKCHPOK_TEST_LPAC_QUEUE");
        let scratch=dir("BLACKCHPOK_TEST_LPAC_SCRATCH");
        let sysroot=dir("BLACKCHPOK_TEST_LPAC_SYSROOT");
        let dirs=[&root,&workspace,&queue_root,&scratch,&sysroot];
        for (i,a) in dirs.iter().enumerate(){for other in &dirs[i+1..]{
            // Same case-insensitive lexical fence as the Windows compiler,
            // in addition to canonical directory checks above.
            let a=PathBuf::from(a.to_string_lossy().to_ascii_lowercase());
            let other=PathBuf::from(other.to_string_lossy().to_ascii_lowercase());
            assert!(!a.starts_with(&other)&&!other.starts_with(&a));
        }}
        for path in [&root,&workspace,&queue_root,&scratch]{assert!(fs::read_dir(path).unwrap().next().is_none());}
        let bundle=blackchpok_verify_bundle(&PathBuf::from(env("BLACKCHPOK_TEST_V5_BUNDLE")),&env("BLACKCHPOK_TEST_V5_BUNDLE_SHA256")).unwrap();
        let mut model=blackchpok_verify_model(&PathBuf::from(env("BLACKCHPOK_TEST_V5_MODEL")),&env("BLACKCHPOK_TEST_V5_MODEL_SHA256")).unwrap();
        let ram=env("BLACKCHPOK_TEST_V5_RAM_BYTES").parse::<u64>().unwrap();
        assert!(!model.blackchpok_path().starts_with(bundle.blackchpok_root()));
        let layout=model.blackchpok_inspect_layout().unwrap();
        let budget=crate::blackchpok_native_profile::blackchpok_v5_cpu_budget(&layout,
            crate::blackchpok_native_profile::BLACKCHPOK_V5_REVIEW_CONTEXT).unwrap();
        assert!(budget.blackchpok_fits(ram,false),"Insufficient independently measured host RAM budget");
        // Reject missing or mismatched HTTPS prerequisites before the
        // compiler opens its control lease or any fixture is written.
        let (research,body_pin)=blackchpok_physical_https_fixture().unwrap();
        let profile=env("BLACKCHPOK_TEST_LPAC_PROFILE");
        let pin=blackchpok_parse_sha256(&env("BLACKCHPOK_TEST_LPAC_RUSTC_SHA256")).unwrap();
        // SAFETY: independently reviewed pre-existing native sandbox,
        // exact compiler pin and dedicated synthetic directories.
        let compiler=unsafe{BlackChpokWindowsCompiler::blackchpok_open(&root,&workspace,&sysroot,&scratch,pin,&profile)}.unwrap();
        let compiler=BlackChpokWorkerCompiler::blackchpok_new(profile,compiler).unwrap();
        let file=workspace.join("sample.rs");
        fs::OpenOptions::new().write(true).create_new(true).open(&file).unwrap()
            .write_all(b"pub fn f()->u32{1}").unwrap();
        let mut queue=BlackChpokNativeQueue::blackchpok_open_indexed(&queue_root).unwrap();
        queue.blackchpok_enqueue(BlackChpokNewTask{id:"joint-fixture".into(),chat_id:"joint-fixture".into(),
            workspace:workspace.to_str().unwrap().into(),from_user:true,dependencies:vec![],
            goal:"Read sample.rs, then propose an exact edit replacing {1} with {2}. After the host approves, return final text BLACKCHPOK_JOINT_OK. No other changes.".into()}).unwrap();
        // SAFETY: exact independently admitted native pair and measured
        // budget, same dedicated host gate as the existing V5 rehearsal.
        let mut panel=crate::blackchpok_queue_panel::BlackChpokQueuePanel::blackchpok_physical_fixture(queue);
        unsafe{blackchpok_prepare_admitted_guardian_agent(&mut panel,workspace.clone(),"joint-fixture".into(),
            bundle,model,ram,crate::blackchpok_native_profile::BLACKCHPOK_V5_REVIEW_CONTEXT,false,compiler,Some(research))}.unwrap();
        assert!(panel.blackchpok_has_prepared_agent());
        assert!(!BLACKCHPOK_SESSION_ACTIVE.load(Ordering::Acquire));
        panel.blackchpok_start_prepared_agent().unwrap();
        let mut worker=panel.blackchpok_take_physical_fixture_worker();
        let wait=|worker:&mut BlackChpokAgentWorker,condition:fn(&BlackChpokAgentWorker)->bool|{
            let deadline=Instant::now()+Duration::from_secs(300);
            loop{
                if let Some(exit)=worker.blackchpok_poll(){panic!("Joint fixture exited: {:?}",exit.result);}
                if condition(worker){return;}
                assert!(Instant::now()<deadline,"Joint fixture deadline");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        assert!(!worker.blackchpok_accept());
        wait(&mut worker,|w|w.blackchpok_review().is_some());
        assert!(worker.blackchpok_review_is_edit());
        let review=worker.blackchpok_review().unwrap();
        // The synthetic host approves only the entire known review,
        // not substrings that a proposed extra effect could also contain.
        assert_eq!(review,"Path: \"sample.rs\"\nCompiler receipt: verified\nBefore: \"pub fn f()->u32{1}\"\nAfter: \"pub fn f()->u32{2}\"");
        assert_eq!(fs::read(&file).unwrap(),b"pub fn f()->u32{1}");
        assert_eq!(worker.blackchpok_metrics().unwrap().research_documents,1);
        assert!(worker.blackchpok_accept());
        wait(&mut worker,|w|w.blackchpok_review().is_some());
        assert!(!worker.blackchpok_review_is_edit());
        assert_eq!(worker.blackchpok_review(),Some("BLACKCHPOK_JOINT_OK"));
        assert_eq!(fs::read(&file).unwrap(),b"pub fn f()->u32{2}");
        assert!(worker.blackchpok_accept());
        wait(&mut worker,|w|w.blackchpok_idle());
        let stats=worker.blackchpok_metrics().unwrap();
        assert_eq!((stats.model_loads,stats.accepted_tasks,stats.research_documents),(1,1,1));
        assert!(stats.model.is_some());
        worker.blackchpok_stop();
        let deadline=Instant::now()+Duration::from_secs(30);
        let exit=loop{
            if let Some(exit)=worker.blackchpok_poll(){break exit;}
            assert!(Instant::now()<deadline,"Joint fixture stop deadline");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(exit.result,Ok(BlackChpokWorkerStatus::Stopped));
        assert!(!BLACKCHPOK_SESSION_ACTIVE.load(Ordering::Acquire));
        panel.blackchpok_return_physical_fixture_exit(exit);
        panel.blackchpok_physical_fixture_enqueue_resume(
            "Return only a final action JSON object with text BLACKCHPOK_JOINT_RESUME_OK. Do not read or edit files.".into()).unwrap();
        // Fresh exact pair and compiler admission under the same independent
        // physical gate. No reuse of the consumed factory or HTTPS grant.
        let (bundle,model)=crate::blackchpok_runtime_bundle::blackchpok_verify_v5_pair_cancellable(
            &PathBuf::from(env("BLACKCHPOK_TEST_V5_BUNDLE")),&env("BLACKCHPOK_TEST_V5_BUNDLE_SHA256"),
            &PathBuf::from(env("BLACKCHPOK_TEST_V5_MODEL")),&env("BLACKCHPOK_TEST_V5_MODEL_SHA256"),
            &AtomicBool::new(false)).unwrap();
        let profile=env("BLACKCHPOK_TEST_LPAC_PROFILE");
        let compiler=unsafe{BlackChpokWindowsCompiler::blackchpok_open(&root,&workspace,&sysroot,&scratch,pin,&profile)}.unwrap();
        let compiler=BlackChpokWorkerCompiler::blackchpok_new(profile,compiler).unwrap();
        // SAFETY: exact same independently reviewed physical runtime and
        // sandbox, freshly verified handles; no implicit re-admission.
        unsafe{blackchpok_prepare_admitted_resume(&mut panel,bundle,model,ram,
            crate::blackchpok_native_profile::BLACKCHPOK_V5_REVIEW_CONTEXT,false,Some(compiler),None)}.unwrap();
        assert!(panel.blackchpok_has_prepared_agent());
        assert!(!BLACKCHPOK_SESSION_ACTIVE.load(Ordering::Acquire));
        panel.blackchpok_start_prepared_agent().unwrap();
        let mut worker=panel.blackchpok_take_physical_fixture_worker();
        wait(&mut worker,|w|w.blackchpok_review().is_some());
        assert!(!worker.blackchpok_review_is_edit());
        assert_eq!(worker.blackchpok_review(),Some("BLACKCHPOK_JOINT_RESUME_OK"));
        assert!(worker.blackchpok_accept());
        wait(&mut worker,|w|w.blackchpok_idle());
        let resumed=worker.blackchpok_metrics().unwrap();
        assert_eq!((resumed.model_loads,resumed.accepted_tasks,resumed.research_documents),(1,1,0));
        worker.blackchpok_stop();
        let deadline=Instant::now()+Duration::from_secs(30);
        let exit=loop{
            if let Some(exit)=worker.blackchpok_poll(){break exit;}
            assert!(Instant::now()<deadline,"Joint resumed fixture stop deadline");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(exit.result,Ok(BlackChpokWorkerStatus::Stopped));
        assert!(exit.resume.is_some());
        drop(exit.queue.unwrap());
        let queue=BlackChpokNativeQueue::blackchpok_open(&queue_root).unwrap();
        assert_eq!(queue.blackchpok_task_count(),2);
        assert_eq!(queue.blackchpok_tasks()[1].result,"BLACKCHPOK_JOINT_RESUME_OK");
        assert!(queue.blackchpok_tasks()[1].blackchpok_receipts().unwrap().is_empty());
        assert!(queue.blackchpok_tasks().iter().all(|t|t.status==BlackChpokTaskStatus::Done&&!t.recovery_required));
        assert_eq!(fs::read(&file).unwrap(),b"pub fn f()->u32{2}");
        println!("BLACKCHPOK_V5_GUARDIAN_RESUME_PHYSICAL_OK sessions=2 tasks=2");
        let task=&queue.blackchpok_tasks()[0];
        assert_eq!(task.status,BlackChpokTaskStatus::Done);
        assert_eq!(task.result,"BLACKCHPOK_JOINT_OK");
        let receipts=task.blackchpok_receipts().unwrap();
        assert_eq!(receipts.len(),1);
        assert_eq!(receipts[0].state,BlackChpokOperationState::ConfirmedEffect);
        assert!(receipts[0].evidence_sha256.is_some());
        assert!(!BLACKCHPOK_SESSION_ACTIVE.load(Ordering::Acquire));
        println!("BLACKCHPOK_V5_GUARDIAN_PUBLIC_HTTPS_PHYSICAL_OK body_sha256={} model_loads={} accepted_tasks={}",
            blackchpok_hex_sha256(body_pin),stats.model_loads,stats.accepted_tasks);
    }

    // Separate acceptance gate for the actual continuous worker. Ordinary
    // CI cannot load a user-selected DLL or model. Run only on an admitted
    // physical host; one native session is retained across both goals.
    #[test]
    #[ignore="requires independently reviewed V5 native pair and measured RAM budget"]
    fn blackchpok_v5_admitted_continuous_worker_rehearsal(){
        use crate::{blackchpok_agent_worker::{BlackChpokAgentWorker,BlackChpokWorkerStatus},
            blackchpok_queue::{BlackChpokNativeQueue,BlackChpokNewTask},
            blackchpok_autonomous_policy::BlackChpokTaskStatus};
        use std::{fs,path::PathBuf,time::{Duration,Instant}};
        assert_eq!(std::env::var("BLACKCHPOK_TEST_V5_ADMITTED").as_deref(),Ok("explicit-host-review"));
        let bundle_path=PathBuf::from(std::env::var_os("BLACKCHPOK_TEST_V5_BUNDLE").unwrap());
        let model_path=PathBuf::from(std::env::var_os("BLACKCHPOK_TEST_V5_MODEL").unwrap());
        let bundle_pin=std::env::var("BLACKCHPOK_TEST_V5_BUNDLE_SHA256").unwrap();
        let model_pin=std::env::var("BLACKCHPOK_TEST_V5_MODEL_SHA256").unwrap();
        let ram=std::env::var("BLACKCHPOK_TEST_V5_RAM_BYTES").unwrap().parse::<u64>().unwrap();
        let bundle=blackchpok_verify_bundle(&bundle_path,&bundle_pin).unwrap();
        let model=blackchpok_verify_model(&model_path,&model_pin).unwrap();
        struct BlackChpokProbeRoot(PathBuf);
        impl Drop for BlackChpokProbeRoot{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let root=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_v5_continuous_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&root).unwrap();
        let root=BlackChpokProbeRoot(root);
        let profile=root.0.join("profile");
        let workspace=root.0.join("workspace");
        fs::create_dir(&profile).unwrap();
        fs::create_dir(&workspace).unwrap();
        let workspace=workspace.canonicalize().unwrap();
        let mut queue=BlackChpokNativeQueue::blackchpok_open_paged(&profile).unwrap();
        queue.blackchpok_enqueue(BlackChpokNewTask{id:"native-worker-first".into(),chat_id:"native-worker".into(),
            workspace:workspace.to_str().unwrap().into(),
            goal:"Return only a final action JSON object with text BLACKCHPOK_WORKER_FIRST. Do not read or edit files.".into(),
            from_user:true,dependencies:vec![]}).unwrap();
        // SAFETY: this ignored physical test requires independently
        // reviewed exact ABI and dependency admission, not hash matching
        // or the environment interlock alone.
        let context=crate::blackchpok_native_profile::BLACKCHPOK_V5_REVIEW_CONTEXT;
        let identity=crate::blackchpok_native_profile::BlackChpokV5SessionIdentity{
            bundle_digest:bundle.blackchpok_digest(),model_digest:model.blackchpok_digest(),context,allow_embeddings:false};
        let mut panel=crate::blackchpok_queue_panel::BlackChpokQueuePanel::blackchpok_physical_fixture(queue);
        unsafe{blackchpok_prepare_admitted_readonly_agent(&mut panel,workspace.clone(),"native-worker".into(),
            bundle,model,ram,context,false)}.unwrap();
        assert!(panel.blackchpok_has_prepared_agent());
        assert!(!BLACKCHPOK_SESSION_ACTIVE.load(Ordering::Acquire));
        panel.blackchpok_start_prepared_agent().unwrap();
        let mut worker=panel.blackchpok_take_physical_fixture_worker();
        fn blackchpok_wait(worker:&mut BlackChpokAgentWorker,condition:impl Fn(&BlackChpokAgentWorker)->bool){
            let deadline=Instant::now()+Duration::from_secs(300);
            loop{
                if let Some(exit)=worker.blackchpok_poll(){panic!("Native worker exited: {:?}",exit.result);}
                if condition(worker){return;}
                assert!(Instant::now()<deadline,"Native worker physical acceptance deadline");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        assert!(!worker.blackchpok_accept());
        blackchpok_wait(&mut worker,|w|w.blackchpok_review().is_some());
        assert!(!worker.blackchpok_review_is_edit());
        assert_eq!(worker.blackchpok_review(),Some("BLACKCHPOK_WORKER_FIRST"));
        assert!(worker.blackchpok_accept());
        assert!(!worker.blackchpok_accept());
        blackchpok_wait(&mut worker,|w|w.blackchpok_idle());
        assert!(worker.blackchpok_submit_goal("Return only a final action JSON object with text BLACKCHPOK_WORKER_SECOND. Do not read or edit files."));
        blackchpok_wait(&mut worker,|w|w.blackchpok_review().is_some());
        assert_eq!(worker.blackchpok_take_goal_ack(),Some(Ok(())));
        assert_eq!(worker.blackchpok_review(),Some("BLACKCHPOK_WORKER_SECOND"));
        assert!(worker.blackchpok_accept());
        blackchpok_wait(&mut worker,|w|w.blackchpok_idle());
        let stats=worker.blackchpok_metrics().unwrap();
        assert_eq!(stats.model_loads,1);
        assert_eq!(stats.accepted_tasks,2);
        assert_eq!(stats.review_count,2);
        assert!(stats.model.is_some());
        worker.blackchpok_stop();
        let deadline=Instant::now()+Duration::from_secs(30);
        let exit=loop{
            if let Some(exit)=worker.blackchpok_poll(){break exit;}
            assert!(Instant::now()<deadline,"Native worker stop deadline");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(exit.result,Ok(BlackChpokWorkerStatus::Stopped));
        assert_eq!(exit.resume.as_ref().expect("clean Stop retains scope").blackchpok_model_identity(),Some(identity));
        assert_eq!(exit.queue.as_ref().unwrap().blackchpok_task_count(),2);
        assert!(!BLACKCHPOK_SESSION_ACTIVE.load(Ordering::Acquire));
        panel.blackchpok_return_physical_fixture_exit(exit);
        panel.blackchpok_physical_fixture_enqueue_resume(
            "Return only a final action JSON object with text BLACKCHPOK_WORKER_RESTART. Do not read or edit files.".into()).unwrap();
        // Fresh exact pins and fresh host RAM, still under the independently
        // reviewed physical fixture gate. The old factory is consumed.
        let (bundle,model)=crate::blackchpok_runtime_bundle::blackchpok_verify_v5_pair_cancellable(
            &bundle_path,&bundle_pin,&model_path,&model_pin,&AtomicBool::new(false)).unwrap();
        let available=crate::blackchpok_host_memory::blackchpok_effective_admitted_ram(
            ram,crate::blackchpok_host_memory::BlackChpokHostMemory::blackchpok_detect()).unwrap();
        // SAFETY: the dedicated ignored fixture requires independent
        // exact native and host admission to remain valid for both opens.
        unsafe{blackchpok_prepare_admitted_resume(&mut panel,bundle,model,available,context,false,None,None)}.unwrap();
        assert!(panel.blackchpok_has_prepared_agent());
        assert!(!BLACKCHPOK_SESSION_ACTIVE.load(Ordering::Acquire));
        panel.blackchpok_start_prepared_agent().unwrap();
        let mut worker=panel.blackchpok_take_physical_fixture_worker();
        blackchpok_wait(&mut worker,|w|w.blackchpok_review().is_some());
        assert!(!worker.blackchpok_review_is_edit());
        assert_eq!(worker.blackchpok_review(),Some("BLACKCHPOK_WORKER_RESTART"));
        assert!(worker.blackchpok_accept());
        blackchpok_wait(&mut worker,|w|w.blackchpok_idle());
        let stats=worker.blackchpok_metrics().unwrap();
        assert_eq!((stats.model_loads,stats.accepted_tasks),(1,1));
        worker.blackchpok_stop();
        let deadline=Instant::now()+Duration::from_secs(30);
        let exit=loop{
            if let Some(exit)=worker.blackchpok_poll(){break exit;}
            assert!(Instant::now()<deadline,"Native restarted worker stop deadline");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(exit.result,Ok(BlackChpokWorkerStatus::Stopped));
        assert_eq!(exit.resume.as_ref().unwrap().blackchpok_model_identity(),Some(identity));
        drop(exit.queue.unwrap());
        assert!(!BLACKCHPOK_SESSION_ACTIVE.load(Ordering::Acquire));
        let queue=BlackChpokNativeQueue::blackchpok_open(&profile).unwrap();
        assert_eq!(queue.blackchpok_tasks().len(),3);
        for task in queue.blackchpok_tasks(){
            assert_eq!(task.status,BlackChpokTaskStatus::Done);
            assert!(!task.recovery_required);
            assert!(task.blackchpok_receipts().unwrap().is_empty());
        }
        assert_eq!(queue.blackchpok_tasks()[0].result,"BLACKCHPOK_WORKER_FIRST");
        assert_eq!(queue.blackchpok_tasks()[1].result,"BLACKCHPOK_WORKER_SECOND");
        assert_eq!(queue.blackchpok_tasks()[2].result,"BLACKCHPOK_WORKER_RESTART");
        assert!(fs::read_dir(&workspace).unwrap().next().is_none());
        println!("BLACKCHPOK_V5_PHYSICAL_CONTINUOUS_WORKER_OK");
        println!("BLACKCHPOK_V5_PHYSICAL_WORKER_RESTART_OK sessions=2 tasks=3");
    }
}
