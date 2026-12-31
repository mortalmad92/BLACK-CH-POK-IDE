//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-NATIVE-PROFILE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: Historical native model memory and placement policy, review only.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, rust/blackchpok_embedded_runtime.rs.
#![forbid(unsafe_code)]
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum BlackChpokEngineError {InvalidConfig,ContextFull}
/// Stable adapter option codes, not GGML enum numbers.
#[repr(u32)]
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum BlackChpokNativeCache{F16=0,Q8=1,Q4=2}
impl BlackChpokNativeCache{
    fn blackchpok_parse(s:&str)->Result<Self,BlackChpokEngineError>{match s{"f16"=>Ok(Self::F16),"q8_0"=>Ok(Self::Q8),"q4_0"=>Ok(Self::Q4),_=>Err(BlackChpokEngineError::InvalidConfig)}}
}
#[repr(u32)]
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum BlackChpokNativeMapping{Read=0,Mmap=1}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) struct BlackChpokNativeOptions{pub context:u32,pub layers:i32,pub k:BlackChpokNativeCache,pub v:BlackChpokNativeCache,pub mapping:BlackChpokNativeMapping,pub kv_gpu:bool,pub flash:i32,pub cpu_moe:bool,pub threads:u32}
impl BlackChpokNativeOptions{
    fn blackchpok_read(get:impl Fn(&str)->Option<String>)->Result<Self,BlackChpokEngineError>{
        let value=|name:&str,default:&str|get(name).unwrap_or_else(||default.into());
        let boolean=|name:&str,default:&str|match value(name,default).as_str(){"0"=>Ok(false),"1"=>Ok(true),_=>Err(BlackChpokEngineError::InvalidConfig)};
        let o=Self{
            context:value("BLACKCHPOK_NATIVE_CONTEXT","32768").parse().map_err(|_|BlackChpokEngineError::InvalidConfig)?,
            layers:value("BLACKCHPOK_NATIVE_GPU_LAYERS","0").parse().map_err(|_|BlackChpokEngineError::InvalidConfig)?,
            k:BlackChpokNativeCache::blackchpok_parse(&value("BLACKCHPOK_NATIVE_CACHE_K","q8_0"))?,
            v:BlackChpokNativeCache::blackchpok_parse(&value("BLACKCHPOK_NATIVE_CACHE_V","q8_0"))?,
            mapping:match value("BLACKCHPOK_NATIVE_MAPPING","mmap").as_str(){"mmap"=>BlackChpokNativeMapping::Mmap,"read"=>BlackChpokNativeMapping::Read,_=>return Err(BlackChpokEngineError::InvalidConfig)},
            kv_gpu:boolean("BLACKCHPOK_NATIVE_KV_GPU","0")?,
            flash:match value("BLACKCHPOK_NATIVE_FLASH","auto").as_str(){"auto"=>-1,"off"=>0,"on"=>1,_=>return Err(BlackChpokEngineError::InvalidConfig)},
            cpu_moe:boolean("BLACKCHPOK_NATIVE_CPU_MOE","0")?,
            threads:value("BLACKCHPOK_NATIVE_THREADS","0").parse().map_err(|_|BlackChpokEngineError::InvalidConfig)?,
        };
        if !(512..=131072).contains(&o.context)||!(-1..=65536).contains(&o.layers)||o.threads>1024||
            (o.layers==0&&(o.kv_gpu||o.cpu_moe))||(o.v!=BlackChpokNativeCache::F16&&o.flash==0)||
            ((o.k==BlackChpokNativeCache::Q4||o.v==BlackChpokNativeCache::Q4)&&o.flash!=1){return Err(BlackChpokEngineError::InvalidConfig);}
        Ok(o)
    }
    /// Automatic defaults are recalculated for every selected GGUF.
    /// Explicit numeric/format requests are never silently changed.
    pub(crate) fn blackchpok_for_model(get:impl Fn(&str)->Option<String>,m:&crate::blackchpok_gguf::BlackChpokModelMetadata,
        weights:u64,expert_bytes:u64,ram:Option<u64>,gpu:Option<u64>,caps:u32)->Result<Self,BlackChpokEngineError>{
        use crate::blackchpok_context::{blackchpok_estimate_kv,BlackChpokKvFormat};
        const BLACKCHPOK_GIB:u64=1024*1024*1024;
        let ceiling=m.context_length.ok_or(BlackChpokEngineError::InvalidConfig)?.min(131072);
        if ceiling<512{return Err(BlackChpokEngineError::InvalidConfig);}
        let context_auto=get("BLACKCHPOK_NATIVE_CONTEXT").is_none_or(|v|v=="auto");
        let layers_auto=get("BLACKCHPOK_NATIVE_GPU_LAYERS").is_none_or(|v|v=="auto");
        let moe_auto=get("BLACKCHPOK_NATIVE_CPU_MOE").is_none_or(|v|v=="auto");
        let mut o=Self::blackchpok_read(|name|match name{
            "BLACKCHPOK_NATIVE_CONTEXT" if context_auto=>Some(ceiling.min(32768).to_string()),
            "BLACKCHPOK_NATIVE_GPU_LAYERS" if layers_auto=>Some("-1".into()),
            "BLACKCHPOK_NATIVE_CPU_MOE" if moe_auto=>Some("0".into()),
            "BLACKCHPOK_NATIVE_KV_GPU" if layers_auto=>Some("0".into()),
            _=>get(name),
        })?;
        let fits=|payload:u64,budget:Option<u64>|budget.is_some_and(|n|payload.checked_add(2*BLACKCHPOK_GIB).is_some_and(|need|need<=n));
        let full_gpu=fits(weights,gpu);
        let hybrid=expert_bytes>0&&expert_bytes<weights&&m.experts.is_some_and(|n|n>1)&&caps&1!=0&&
            fits(weights-expert_bytes,gpu)&&fits(expert_bytes,ram);
        if layers_auto{
            // Prefer full GPU when it fits; otherwise use exact expert
            // payload evidence if a reviewed CPU buffer override exists.
            // Do not infer partial layer counts from average layer sizes.
            if o.cpu_moe{if !hybrid{return Err(BlackChpokEngineError::InvalidConfig);}o.layers=-1;}
            else if full_gpu{o.layers=-1;}
            else if moe_auto&&hybrid{o.layers=-1;o.cpu_moe=true;}
            else{o.layers=0;}
        }else if moe_auto&&o.layers==-1&&!full_gpu&&hybrid{o.cpu_moe=true;}
        if let Some(v)=get("BLACKCHPOK_NATIVE_KV_GPU"){
            o.kv_gpu=match v.as_str(){"0"=>false,"1"=>true,_=>return Err(BlackChpokEngineError::InvalidConfig)};
        }
        if o.layers==0&&(o.kv_gpu||o.cpu_moe){return Err(BlackChpokEngineError::InvalidConfig);}
        if context_auto{
            let fmt=|c|match c{BlackChpokNativeCache::F16=>BlackChpokKvFormat::F16,BlackChpokNativeCache::Q8=>BlackChpokKvFormat::Q8_0,BlackChpokNativeCache::Q4=>BlackChpokKvFormat::Q4_0};
            // Known uniform geometry only. Unknown placement uses the full
            // weight payload as a conservative RAM reservation.
            let reserve=if o.layers==-1&&!o.cpu_moe&&gpu.is_some_and(|n|weights.checked_add(2*BLACKCHPOK_GIB).is_some_and(|need|need<=n)){2*BLACKCHPOK_GIB}
                else{weights.saturating_add(2*BLACKCHPOK_GIB)};
            let budget=if o.kv_gpu{gpu.map(|n|n.saturating_sub(weights.saturating_add(2*BLACKCHPOK_GIB)))}
                else{ram.map(|n|n.saturating_sub(reserve))};
            if let (Some(shape),Some(budget))=(m.blackchpok_uniform_kv_shape(1),budget){
                let estimate=blackchpok_estimate_kv(shape,fmt(o.k),fmt(o.v),o.context,budget).ok_or(BlackChpokEngineError::InvalidConfig)?;
                let limit=estimate.max_context_by_payload.min(o.context);
                if limit<512{return Err(BlackChpokEngineError::ContextFull);}
                o.context=limit/512*512;
                // Automatic dense CUDA migration only. Keep the existing
                // full-weight admission check and leave room for transient
                // compute buffers and the desktop after allocating Q8 KV.
                if layers_auto && o.layers==-1 && !o.cpu_moe && m.experts.is_none()
                    && o.k==BlackChpokNativeCache::Q8 && o.v==BlackChpokNativeCache::Q8
                    && get("BLACKCHPOK_NATIVE_REQUIRE_GPU").as_deref()==Some("1")
                    && get("BLACKCHPOK_NATIVE_KV_GPU").is_none(){
                    let room=gpu.unwrap_or(0).saturating_sub(weights).saturating_sub(1408*1024*1024);
                    let tokens=room/estimate.bytes_per_token_all_slots;
                    if let Some(n)=[32768,24576,16384,12288,10240].into_iter()
                        .find(|&n|n<=o.context && u64::from(n)<=tokens){
                        o.context=n;
                        o.kv_gpu=true;
                    }
                }
            }
        }
        o.blackchpok_validate(m,caps)?;
        Ok(o)
    }
    fn blackchpok_validate(self,m:&crate::blackchpok_gguf::BlackChpokModelMetadata,caps:u32)->Result<(),BlackChpokEngineError>{
        if m.context_length.is_none_or(|n|self.context>n)||m.split_count.is_some_and(|n|n>1)||
            (self.cpu_moe&&(!m.experts.is_some_and(|n|n>1)||caps&1==0))||
            ((self.k==BlackChpokNativeCache::Q4||self.v==BlackChpokNativeCache::Q4)&&caps&2==0){return Err(BlackChpokEngineError::InvalidConfig);}
        Ok(())
    }
}
/// Exact continuation identity of the independently admitted V5 CPU lane.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) struct BlackChpokV5SessionIdentity{
    pub(crate) bundle_digest:[u8;32],
    pub(crate) model_digest:[u8;32],
    pub(crate) context:u32,
    pub(crate) allow_embeddings:bool,
}
impl BlackChpokV5SessionIdentity{
    pub(crate) fn blackchpok_matches_pair(&self,bundle:[u8;32],model:[u8;32])->bool{
        self.bundle_digest==bundle&&self.model_digest==model
    }
}
/// Necessary CPU features of the exact static Windows x64 V5 lane.
/// Check before DLL loading, not after executing native instructions.
pub(crate) fn blackchpok_v5_cpu_supported()->bool{
    #[cfg(all(windows,target_arch="x86_64"))]{
        std::is_x86_feature_detected!("avx")&&std::is_x86_feature_detected!("avx2")
            &&std::is_x86_feature_detected!("bmi2")&&std::is_x86_feature_detected!("fma")
            &&std::is_x86_feature_detected!("f16c")&&std::is_x86_feature_detected!("sse4.2")
    }
    #[cfg(not(all(windows,target_arch="x86_64")))]{false}
}
fn blackchpok_v5_threads_for(logical:usize)->u32{
    logical.saturating_sub((logical/4).max(1)).clamp(1,32) as u32
}
pub(crate) fn blackchpok_v5_threads()->u32{
    blackchpok_v5_threads_for(std::thread::available_parallelism().map_or(1,|n|n.get()))
}
#[test]
fn blackchpok_v5_threads_preserve_host_capacity(){
    for (available,expected) in [(0,1),(1,1),(2,1),(4,3),(8,6),(12,9),(16,12),(64,32),(usize::MAX,32)]{
        assert_eq!(blackchpok_v5_threads_for(available),expected);
    }
    #[cfg(not(all(windows,target_arch="x86_64")))]
    assert!(!blackchpok_v5_cpu_supported());
}

/// Shared conservative CPU/F16 requirements for the first V5 lane.
pub(crate) const BLACKCHPOK_V5_REVIEW_CONTEXT:u32=2048;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) struct BlackChpokV5Budget{
    pub(crate) context:u32,
    pub(crate) kv_bytes:u64,
    pub(crate) generation_bytes:u64,
    pub(crate) embedding_bytes:u64,
}
pub(crate) fn blackchpok_v5_cpu_budget(layout:&crate::blackchpok_gguf::BlackChpokTensorLayout,context:u32)
    ->Result<BlackChpokV5Budget,crate::blackchpok_agent::BlackChpokModelError>{
    use crate::{blackchpok_agent::BlackChpokModelError as E,
        blackchpok_context::{blackchpok_estimate_kv,BlackChpokKvFormat}};
    if !(512..=131072).contains(&context)||layout.metadata.context_length.is_none_or(|n|context>n)
        ||layout.metadata.split_count.is_some_and(|n|n>1){return Err(E::ContextUnavailable);}
    let shape=layout.metadata.blackchpok_uniform_kv_shape(1).ok_or(E::Unavailable)?;
    let kv=blackchpok_estimate_kv(shape,BlackChpokKvFormat::F16,BlackChpokKvFormat::F16,context,0)
        .ok_or(E::Unavailable)?.payload_bytes;
    let generation=layout.tensor_data_bytes.checked_add(kv).and_then(|n|n.checked_add(2*1024*1024*1024))
        .ok_or(E::Unavailable)?;
    let embedding=kv.checked_mul(2).and_then(|n|n.checked_add(2*1024*1024*1024))
        .and_then(|n|n.checked_add(generation)).ok_or(E::Unavailable)?;
    Ok(BlackChpokV5Budget{context,kv_bytes:kv,generation_bytes:generation,embedding_bytes:embedding})
}
impl BlackChpokV5Budget{
    pub(crate) fn blackchpok_fits(&self,available:u64,embeddings:bool)->bool{
        available>=if embeddings{self.embedding_bytes}else{self.generation_bytes}
    }
    pub(crate) fn blackchpok_live_fits(&self,admitted:u64,live:crate::blackchpok_host_memory::BlackChpokHostMemory,embeddings:bool)->bool{
        crate::blackchpok_host_memory::blackchpok_effective_admitted_ram(admitted,live)
            .is_some_and(|available|self.blackchpok_fits(available,embeddings))
    }
}
/// Review-only automatic sizing, adapted from the historical embedded
/// runtime's 512-token context steps and 32768-token default ceiling.
/// Never infer GPU fit, reserve memory, or admit a runtime from this value.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum BlackChpokV5ContextEstimate{
    Unknown,Unsupported,Insufficient,Fits(u32),
}
pub(crate) fn blackchpok_v5_context_estimate(
    layout:&crate::blackchpok_gguf::BlackChpokTensorLayout,available:Option<u64>,embeddings:bool)
    ->BlackChpokV5ContextEstimate{
    use BlackChpokV5ContextEstimate as E;
    let Some(ceiling)=layout.metadata.context_length else{return E::Unsupported;};
    let ceiling=ceiling.min(32768)/512;
    let Ok(minimum)=blackchpok_v5_cpu_budget(layout,512) else{return E::Unsupported;};
    let Some(available)=available else{return E::Unknown;};
    if !minimum.blackchpok_fits(available,embeddings){return E::Insufficient;}
    // The shared exact CPU/F16 budget increases monotonically with context.
    // A checked arithmetic error is not a fit; binary search is bounded.
    let(mut lo,mut hi)=(1,ceiling);
    while lo<hi{
        let mid=lo+(hi-lo+1)/2;
        if blackchpok_v5_cpu_budget(layout,mid*512).is_ok_and(|b|b.blackchpok_fits(available,embeddings)){
            lo=mid;
        }else{hi=mid-1;}
    }
    E::Fits(lo*512)
}
/// Resolve an initial trusted-host request once. Zero is automatic,
/// never an exact continuation identity. Explicit requests are not reduced.
pub(crate) fn blackchpok_v5_select_initial_context(layout:&crate::blackchpok_gguf::BlackChpokTensorLayout,
    admitted:u64,live:crate::blackchpok_host_memory::BlackChpokHostMemory,requested:u32,embeddings:bool)->std::io::Result<u32>{
    use std::io::ErrorKind as I;
    if requested!=0{
        let budget=blackchpok_v5_cpu_budget(layout,requested).map_err(|_|I::InvalidInput)?;
        if !budget.blackchpok_live_fits(admitted,live,embeddings){return Err(I::WouldBlock.into());}
        return Ok(requested);
    }
    let available=crate::blackchpok_host_memory::blackchpok_effective_admitted_ram(admitted,live);
    match blackchpok_v5_context_estimate(layout,available,embeddings){
        BlackChpokV5ContextEstimate::Fits(context)=>Ok(context),
        BlackChpokV5ContextEstimate::Unsupported=>Err(I::InvalidInput.into()),
        _=>Err(I::WouldBlock.into()),
    }
}
#[test]
fn blackchpok_v5_context_estimate_uses_exact_shared_budget(){
    use BlackChpokV5ContextEstimate as E;
    let root=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_context_estimate_{}_{}",
        std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir(&root).unwrap();
    struct BlackChpokContextTemp(std::path::PathBuf);
    impl Drop for BlackChpokContextTemp{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
    let temp=BlackChpokContextTemp(root);
    let file=temp.0.join("model.gguf");
    std::fs::write(&file,crate::blackchpok_gguf::blackchpok_tests::blackchpok_review_fixture_bytes()).unwrap();
    let mut layout=crate::blackchpok_gguf::blackchpok_inspect_layout(&file).unwrap();
    assert_eq!(blackchpok_v5_context_estimate(&layout,None,false),E::Unknown);
    for embeddings in [false,true]{
        let budget=blackchpok_v5_cpu_budget(&layout,512).unwrap();
        let min=if embeddings{budget.embedding_bytes}else{budget.generation_bytes};
        assert_eq!(blackchpok_v5_context_estimate(&layout,Some(min-1),embeddings),E::Insufficient);
        assert_eq!(blackchpok_v5_context_estimate(&layout,Some(min),embeddings),E::Fits(512));
        use crate::blackchpok_host_memory::BlackChpokHostMemory;
        let memory=|available|BlackChpokHostMemory{total_bytes:Some(64*1024*1024*1024),available_bytes:Some(available)};
        let reserve=memory(min).blackchpok_model_ram_reserve().unwrap();
        assert!(budget.blackchpok_live_fits(min,memory(min+reserve),embeddings));
        assert!(!budget.blackchpok_live_fits(min-1,memory(min+reserve),embeddings));
        assert!(!budget.blackchpok_live_fits(min,memory(min+reserve-1),embeddings));
        assert!(!budget.blackchpok_live_fits(min,memory(min),embeddings));
        assert!(!budget.blackchpok_live_fits(min,BlackChpokHostMemory::default(),embeddings));
        assert_eq!(blackchpok_v5_select_initial_context(&layout,min,memory(min+reserve),0,embeddings).unwrap(),512);
        assert_eq!(blackchpok_v5_select_initial_context(&layout,min,memory(min+reserve),1024,embeddings).unwrap_err().kind(),std::io::ErrorKind::WouldBlock);
        assert!(blackchpok_v5_select_initial_context(&layout,min,BlackChpokHostMemory::default(),0,embeddings).is_err());
        assert!(blackchpok_v5_select_initial_context(&layout,0,memory(min+reserve),0,embeddings).is_err());
        for tokens in [1024,2048,8192]{
            let budget=blackchpok_v5_cpu_budget(&layout,tokens).unwrap();
            let bytes=if embeddings{budget.embedding_bytes}else{budget.generation_bytes};
            assert_eq!(blackchpok_v5_context_estimate(&layout,Some(bytes),embeddings),E::Fits(tokens));
            assert_eq!(blackchpok_v5_context_estimate(&layout,Some(bytes-1),embeddings),E::Fits(tokens-512));
        }
        assert_eq!(blackchpok_v5_context_estimate(&layout,Some(u64::MAX),embeddings),E::Fits(32768));
    }
    layout.metadata.context_length=Some(1234);
    assert_eq!(blackchpok_v5_context_estimate(&layout,Some(u64::MAX),false),E::Fits(1024));
    layout.metadata.split_count=Some(2);
    assert_eq!(blackchpok_v5_context_estimate(&layout,Some(u64::MAX),false),E::Unsupported);
}
/// Report file storage types, not a promise of native kernel support.
fn blackchpok_iq_counts(types:&std::collections::BTreeMap<u32,u64>)->(u64,u64){
    let sum=|ids:&[u32]|ids.iter().filter_map(|id|types.get(id)).fold(0u64,|a,b|a.saturating_add(*b));
    (sum(&[16,17,22]),sum(&[18,21]))
}
#[test]
fn blackchpok_direct_profile_defaults_and_explicit_low_memory_options(){
    let base=BlackChpokNativeOptions::blackchpok_read(|_|None).unwrap();
    assert_eq!((base.k,base.v,base.mapping,base.kv_gpu,base.cpu_moe),(BlackChpokNativeCache::Q8,BlackChpokNativeCache::Q8,BlackChpokNativeMapping::Mmap,false,false));
    let get=|key:&str|match key{
        "BLACKCHPOK_NATIVE_GPU_LAYERS"=>Some("-1".into()),
        "BLACKCHPOK_NATIVE_CACHE_K"|"BLACKCHPOK_NATIVE_CACHE_V"=>Some("q4_0".into()),
        "BLACKCHPOK_NATIVE_FLASH"=>Some("on".into()),
        "BLACKCHPOK_NATIVE_CPU_MOE"=>Some("1".into()),
        _=>None};
    let o=BlackChpokNativeOptions::blackchpok_read(get).unwrap();assert_eq!((o.layers,o.k,o.v,o.flash,o.cpu_moe),(-1,BlackChpokNativeCache::Q4,BlackChpokNativeCache::Q4,1,true));
    assert!(BlackChpokNativeOptions::blackchpok_read(|k|(k=="BLACKCHPOK_NATIVE_CACHE_V").then(||"q4_0".into())).is_err());
    assert!(BlackChpokNativeOptions::blackchpok_read(|k|(k=="BLACKCHPOK_NATIVE_CPU_MOE").then(||"1".into())).is_err());
    assert!(BlackChpokNativeOptions::blackchpok_read(|k|(k=="BLACKCHPOK_NATIVE_MAPPING").then(||"unknown".into())).is_err());
    assert!(BlackChpokNativeOptions::blackchpok_read(|k|(k=="BLACKCHPOK_NATIVE_KV_GPU").then(||"yes".into())).is_err());
    assert_eq!(blackchpok_iq_counts(&[(16,2),(17,3),(22,1),(18,4),(21,2),(12,100)].into_iter().collect()),(6,6));
}

#[test]
fn blackchpok_automatic_profile_is_model_and_memory_specific(){
    use crate::blackchpok_gguf::BlackChpokModelMetadata;
    let mut m=BlackChpokModelMetadata{file_bytes:1000,version:3,tensor_count:1,metadata_count:1,architecture:"qwen2".into(),
        file_type:None,alignment:32,layers:Some(48),context_length:Some(8192),embedding_length:Some(5120),heads:Some(40),kv_heads:Some(8),
        key_length:None,value_length:None,experts:None,experts_used:None,split_count:None,complex_geometry:false};
    let gib=1024*1024*1024u64;
    let small=BlackChpokNativeOptions::blackchpok_for_model(|_|None,&m,4*gib,0,Some(32*gib),Some(10*gib),3).unwrap();
    assert_eq!((small.context,small.layers),(8192,-1));
    let large=BlackChpokNativeOptions::blackchpok_for_model(|_|None,&m,20*gib,0,Some(32*gib),Some(10*gib),3).unwrap();
    assert_eq!(large.layers,0);
    let explicit=BlackChpokNativeOptions::blackchpok_for_model(|k|(k=="BLACKCHPOK_NATIVE_GPU_LAYERS").then(||"0".into()),&m,4*gib,0,Some(32*gib),Some(10*gib),3).unwrap();
    assert_eq!(explicit.layers,0);
    m.context_length=Some(32768);
    let auto=|k:&str|(k=="BLACKCHPOK_NATIVE_REQUIRE_GPU").then(||"1".to_string());
    let choose=|free|BlackChpokNativeOptions::blackchpok_for_model(auto,&m,8982142976,0,Some(32*gib),Some(free),3).unwrap();
    let measured=choose(11801722880);
    assert_eq!((measured.context,measured.layers,measured.kv_gpu),(12288,-1,true));
    assert_eq!(choose(16*gib).context,32768);
    assert!(choose(16*gib).kv_gpu);
    assert!(!choose(8982142976+2*gib).kv_gpu);
    for (key,value) in [("BLACKCHPOK_NATIVE_CONTEXT","32768"),("BLACKCHPOK_NATIVE_KV_GPU","0")]{
        let fixed=BlackChpokNativeOptions::blackchpok_for_model(|k|if k==key{Some(value.into())}else{auto(k)},&m,8982142976,0,Some(32*gib),Some(11801722880),3).unwrap();
        assert_eq!((fixed.context,fixed.kv_gpu),(32768,false));
    }
    let constrained=BlackChpokNativeOptions::blackchpok_for_model(|_|None,&m,4*gib,0,Some(7*gib),None,3).unwrap();
    assert!(constrained.context<32768&&constrained.context>=512);
    let moe=|k:&str|match k{"BLACKCHPOK_NATIVE_GPU_LAYERS"=>Some("-1".into()),"BLACKCHPOK_NATIVE_CPU_MOE"=>Some("1".into()),_=>None};
    assert!(BlackChpokNativeOptions::blackchpok_for_model(moe,&m,4*gib,0,None,None,3).is_err());
    m.experts=Some(8);m.experts_used=Some(2);
    assert!(BlackChpokNativeOptions::blackchpok_for_model(moe,&m,4*gib,0,None,None,0).is_err());
    assert!(BlackChpokNativeOptions::blackchpok_for_model(moe,&m,4*gib,0,None,None,1).unwrap().cpu_moe);
    let hybrid=BlackChpokNativeOptions::blackchpok_for_model(|_|None,&m,20*gib,14*gib,Some(32*gib),Some(10*gib),1).unwrap();
    assert_eq!((hybrid.layers,hybrid.cpu_moe),(-1,true));
    let unsupported=BlackChpokNativeOptions::blackchpok_for_model(|_|None,&m,20*gib,14*gib,Some(32*gib),Some(10*gib),0).unwrap();
    assert_eq!((unsupported.layers,unsupported.cpu_moe),(0,false));
}
