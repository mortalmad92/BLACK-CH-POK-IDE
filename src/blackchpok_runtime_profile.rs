//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-RUNTIME-PROFILE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: Review-only exact model and KV budget profile. Never execute generated options.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, rust/blackchpok_runtime_profile.rs.
//! Review-only native llama-server configuration candidates.
//! Help output is untrusted data; never copied into argv, executed or treated
//! as proof of a compatible backend. No process start, downloads or activation.
#![forbid(unsafe_code)]
use crate::{blackchpok_context::{blackchpok_estimate_kv,BlackChpokKvEstimate,BlackChpokKvFormat},blackchpok_gguf::BlackChpokTensorLayout};
use std::collections::BTreeSet;

const BLACKCHPOK_MAX_HELP:usize=1024*1024;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackChpokProfileError { InvalidHelp, Geometry, Budget, Unsupported(&'static str), SplitModel }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackChpokCacheChoice { F16,Q8,Q4 }
impl BlackChpokCacheChoice {
    fn blackchpok_name(self)->&'static str{match self{Self::F16=>"f16",Self::Q8=>"q8_0",Self::Q4=>"q4_0"}}
    fn blackchpok_format(self)->BlackChpokKvFormat{match self{Self::F16=>BlackChpokKvFormat::F16,Self::Q8=>BlackChpokKvFormat::Q8_0,Self::Q4=>BlackChpokKvFormat::Q4_0}}
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackChpokLoading { Default,Mmap,LazyMmap }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackChpokPlacement { Default,Cpu,Fit{reserve_mib:u32} }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokProfileRequest {
    pub context:u32,
    pub kv_budget_bytes:u64, // after weights, scratch, overhead, other workloads
    pub cache:BlackChpokCacheChoice,
    pub loading:BlackChpokLoading,
    pub placement:BlackChpokPlacement,
    pub flash_attention:bool,
    pub ngram:bool,
    pub cpu_moe:bool,
}
/// A declaration is a leading option token (or alias), not arbitrary prose.
/// Values are checked within the declaration's own line/indented continuation.
#[derive(Debug)]
pub struct BlackChpokHelpCaps { rows:Vec<(BTreeSet<String>,String)> }
impl BlackChpokHelpCaps {
    pub fn blackchpok_parse(help:&str)->Result<Self,BlackChpokProfileError>{
        if help.is_empty()||help.len()>BLACKCHPOK_MAX_HELP||help.chars().any(|c|c.is_control()&&!matches!(c,'\n'|'\r'|'\t')){
            return Err(BlackChpokProfileError::InvalidHelp);
        }
        let mut rows:Vec<(BTreeSet<String>,String)>=Vec::new();
        for line in help.lines(){
            let line=line.trim();
            if line.starts_with('-'){
                let mut names=BTreeSet::new();
                for token in line.split_whitespace(){
                    let t=token.trim_end_matches(',');
                    if t.len()<2||!t.starts_with('-')||!t.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_'){break;}
                    names.insert(t.to_owned());
                    if !token.ends_with(','){break;}
                }
                if !names.is_empty(){rows.push((names,line.to_owned()));}
                else if let Some((_,body))=rows.last_mut(){body.push('\n');body.push_str(line);}
            }else if let Some((_,body))=rows.last_mut(){
                body.push('\n');body.push_str(line);
            }
        }
        if rows.is_empty(){return Err(BlackChpokProfileError::InvalidHelp);}
        Ok(Self{rows})
    }
    fn blackchpok_has(&self,flag:&str)->bool{self.rows.iter().any(|(names,_)|names.contains(flag))}
    fn blackchpok_value(&self,flag:&str,value:&str)->bool{
        self.rows.iter().any(|(names,body)|names.contains(flag)&&body.split(|c:char|!c.is_ascii_alphanumeric()&&c!='_'&&c!='-').any(|v|v==value))
    }
    fn blackchpok_require(&self,flag:&'static str)->Result<(),BlackChpokProfileError>{
        if self.blackchpok_has(flag){Ok(())}else{Err(BlackChpokProfileError::Unsupported(flag))}
    }
    fn blackchpok_require_value(&self,flag:&'static str,value:&str)->Result<(),BlackChpokProfileError>{
        if self.blackchpok_value(flag,value){Ok(())}else{Err(BlackChpokProfileError::Unsupported(flag))}
    }
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct BlackChpokProfileCandidate {
    /// Only typed, allowlisted option/value tokens. No executable, path,
    /// network binding, model download, environment variable or shell syntax.
    pub args:Vec<String>,
    pub kv:BlackChpokKvEstimate,
    pub weight_payload_bytes:u64,
}
fn blackchpok_arg(args:&mut Vec<String>,flag:&str,value:impl ToString){args.push(flag.to_owned());args.push(value.to_string());}
pub fn blackchpok_candidate(layout:&BlackChpokTensorLayout,req:BlackChpokProfileRequest,help:&BlackChpokHelpCaps)->Result<BlackChpokProfileCandidate,BlackChpokProfileError>{
    let meta=&layout.metadata;
    if meta.split_count.is_some_and(|n|n>1){return Err(BlackChpokProfileError::SplitModel);}
    if req.context==0||meta.context_length.is_none_or(|n|req.context>n){return Err(BlackChpokProfileError::Geometry);}
    // Current estimate is deliberately limited to known uniform dense models.
    // MoE offloading is not admitted via this estimate; separate geometry needed.
    let shape=meta.blackchpok_uniform_kv_shape(1).ok_or(BlackChpokProfileError::Geometry)?;
    let kv=blackchpok_estimate_kv(shape,req.cache.blackchpok_format(),req.cache.blackchpok_format(),req.context,req.kv_budget_bytes).ok_or(BlackChpokProfileError::Geometry)?;
    if !kv.fits_payload_budget{return Err(BlackChpokProfileError::Budget);}
    if req.cpu_moe{return Err(BlackChpokProfileError::Geometry);}
    let mut args=Vec::new();
    for flag in ["--ctx-size","--parallel","--cache-type-k","--cache-type-v"]{help.blackchpok_require(flag)?;}
    blackchpok_arg(&mut args,"--ctx-size",req.context);blackchpok_arg(&mut args,"--parallel",1);
    help.blackchpok_require_value("--cache-type-k",req.cache.blackchpok_name())?;
    help.blackchpok_require_value("--cache-type-v",req.cache.blackchpok_name())?;
    blackchpok_arg(&mut args,"--cache-type-k",req.cache.blackchpok_name());blackchpok_arg(&mut args,"--cache-type-v",req.cache.blackchpok_name());
    // Quantized V has backend-specific Flash Attention prerequisites. Do not
    // silently enable it or propose quantized V without explicit FA.
    if req.cache!=BlackChpokCacheChoice::F16&&!req.flash_attention{return Err(BlackChpokProfileError::Unsupported("quantized V requires reviewed Flash Attention profile"));}
    let flash=if req.flash_attention{"on"}else{"off"};
    help.blackchpok_require_value("--flash-attn",flash)?;
    blackchpok_arg(&mut args,"--flash-attn",flash);
    match req.loading{
        BlackChpokLoading::Default=>(),
        BlackChpokLoading::Mmap|BlackChpokLoading::LazyMmap=>{
            if help.blackchpok_value("--load-mode","mmap"){blackchpok_arg(&mut args,"--load-mode","mmap");}
            else{help.blackchpok_require("--mmap")?;args.push("--mmap".into());}
            if req.loading==BlackChpokLoading::LazyMmap{
                help.blackchpok_require_value("--lazy-mode","on")?;blackchpok_arg(&mut args,"--lazy-mode","on");
            }
        }
    }
    match req.placement{
        BlackChpokPlacement::Default=>(),
        BlackChpokPlacement::Cpu=>{help.blackchpok_require("--n-gpu-layers")?;blackchpok_arg(&mut args,"--n-gpu-layers",0);}
        BlackChpokPlacement::Fit{reserve_mib}=>{
            if reserve_mib==0{return Err(BlackChpokProfileError::Budget);}
            help.blackchpok_require_value("--fit","on")?;help.blackchpok_require("--fit-target")?;
            help.blackchpok_require("--fit-ctx")?;help.blackchpok_require_value("--n-gpu-layers","auto")?;
            blackchpok_arg(&mut args,"--n-gpu-layers","auto");blackchpok_arg(&mut args,"--fit","on");
            blackchpok_arg(&mut args,"--fit-target",reserve_mib);blackchpok_arg(&mut args,"--fit-ctx",req.context);
        }
    }
    if req.ngram{
        help.blackchpok_require_value("--spec-type","ngram-simple")?;blackchpok_arg(&mut args,"--spec-type","ngram-simple");
    }else if help.blackchpok_has("--spec-type"){
        help.blackchpok_require_value("--spec-type","none")?;blackchpok_arg(&mut args,"--spec-type","none");
    }
    Ok(BlackChpokProfileCandidate{args,kv,weight_payload_bytes:layout.tensor_data_bytes})
}
/// Enumerate the explicitly allowed feature choices, keeping the same
/// model, context and KV budget. This is planning, not admission or activation.
/// False/default choices never opt a user into an experimental feature.
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct BlackChpokCatalogEntry {
    pub request:BlackChpokProfileRequest,
    pub result:Result<BlackChpokProfileCandidate,BlackChpokProfileError>,
}
pub fn blackchpok_catalog(layout:&BlackChpokTensorLayout,allowed:BlackChpokProfileRequest,help:&BlackChpokHelpCaps)->Vec<BlackChpokCatalogEntry>{
    // A rejected explicit request remains visible, not silently weakened.
    if allowed.cpu_moe{return vec![BlackChpokCatalogEntry{request:allowed,result:blackchpok_candidate(layout,allowed,help)}];}
    let caches:&[BlackChpokCacheChoice]=match allowed.cache{
        BlackChpokCacheChoice::F16=>&[BlackChpokCacheChoice::F16],
        BlackChpokCacheChoice::Q8=>&[BlackChpokCacheChoice::F16,BlackChpokCacheChoice::Q8],
        BlackChpokCacheChoice::Q4=>&[BlackChpokCacheChoice::F16,BlackChpokCacheChoice::Q8,BlackChpokCacheChoice::Q4],
    };
    let loads:&[BlackChpokLoading]=match allowed.loading{
        BlackChpokLoading::Default=>&[BlackChpokLoading::Default],
        BlackChpokLoading::Mmap=>&[BlackChpokLoading::Default,BlackChpokLoading::Mmap],
        BlackChpokLoading::LazyMmap=>&[BlackChpokLoading::Default,BlackChpokLoading::Mmap,BlackChpokLoading::LazyMmap],
    };
    // CPU-only is a hard preference, not permission to try default GPU loading.
    // Fit is likewise kept as explicitly reserved; do not bypass its margin.
    let flashes:&[bool]=if allowed.flash_attention{&[false,true]}else{&[false]};
    let ngrams:&[bool]=if allowed.ngram{&[false,true]}else{&[false]};
    let mut out=Vec::new();
    for &cache in caches{
        for &loading in loads{
            for &flash_attention in flashes{
                for &ngram in ngrams{
                    let request=BlackChpokProfileRequest{cache,loading,flash_attention,ngram,..allowed};
                    out.push(BlackChpokCatalogEntry{request,result:blackchpok_candidate(layout,request,help)});
                }
            }
        }
    }
    out
}
#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    use crate::blackchpok_gguf::BlackChpokModelMetadata;
    fn blackchpok_layout()->BlackChpokTensorLayout{
        BlackChpokTensorLayout{metadata:BlackChpokModelMetadata{file_bytes:1000,version:3,tensor_count:1,metadata_count:1,
            architecture:"qwen2".into(),file_type:Some(15),alignment:32,layers:Some(48),
            context_length:Some(32768),embedding_length:Some(5120),heads:Some(40),kv_heads:Some(8),
            key_length:None,value_length:None,experts:None,experts_used:None,split_count:None,complex_geometry:false},
            data_start:32,tensor_data_bytes:500,data_span_bytes:500,storage_type_counts:Default::default(),expert_tensor_bytes:0}
    }
    const BLACKCHPOK_HELP:&str="  -c, --ctx-size N\n  -np, --parallel N\n  -ctk, --cache-type-k TYPE\n    allowed values: f16, q8_0, q4_0\n  -ctv, --cache-type-v TYPE\n    allowed values: f16, q8_0, q4_0\n  -fa, --flash-attn [on|off|auto]\n  -lm, --load-mode MODE\n    mmap or none\n  --lazy-mode MODE\n    on or off\n  -ngl, --n-gpu-layers N\n    auto or all\n  --fit [on|off]\n  --fit-target MiB\n  --fit-ctx N\n  --spec-type none,ngram-simple\n";
    fn blackchpok_req()->BlackChpokProfileRequest{BlackChpokProfileRequest{context:16384,kv_budget_bytes:2*1024*1024*1024,cache:BlackChpokCacheChoice::Q8,
        loading:BlackChpokLoading::Mmap,placement:BlackChpokPlacement::Fit{reserve_mib:1024},flash_attention:true,ngram:true,cpu_moe:false}}
    #[test]
    fn blackchpok_candidate_uses_only_reviewed_tokens_and_budget(){
        let h=BlackChpokHelpCaps::blackchpok_parse(BLACKCHPOK_HELP).unwrap();let p=blackchpok_candidate(&blackchpok_layout(),blackchpok_req(),&h).unwrap();
        assert!(p.kv.fits_payload_budget);
        assert_eq!(p.args,["--ctx-size","16384","--parallel","1","--cache-type-k","q8_0","--cache-type-v","q8_0",
            "--flash-attn","on","--load-mode","mmap","--n-gpu-layers","auto","--fit","on",
            "--fit-target","1024","--fit-ctx","16384","--spec-type","ngram-simple"].map(str::to_owned));
        let mut r=blackchpok_req();r.loading=BlackChpokLoading::LazyMmap;
        assert!(blackchpok_candidate(&blackchpok_layout(),r,&h).unwrap().args.windows(2).any(|a|a[0]=="--lazy-mode"&&a[1]=="on"));
        r.kv_budget_bytes=1;assert_eq!(blackchpok_candidate(&blackchpok_layout(),r,&h),Err(BlackChpokProfileError::Budget));
        let mut r=blackchpok_req();r.flash_attention=false;assert!(blackchpok_candidate(&blackchpok_layout(),r,&h).is_err());
        let mut model=blackchpok_layout();model.metadata.split_count=Some(2);assert_eq!(blackchpok_candidate(&model,blackchpok_req(),&h),Err(BlackChpokProfileError::SplitModel));
    }
    #[test]
    fn blackchpok_catalog_keeps_explicit_placement_context_budget_and_opt_in(){
        let h=BlackChpokHelpCaps::blackchpok_parse(BLACKCHPOK_HELP).unwrap();
        let mut r=blackchpok_req();r.cache=BlackChpokCacheChoice::Q4;r.loading=BlackChpokLoading::LazyMmap;
        let entries=blackchpok_catalog(&blackchpok_layout(),r,&h);
        assert_eq!(entries.len(),36);
        assert!(entries.iter().all(|e|e.request.placement==r.placement&&e.request.context==r.context&&e.request.kv_budget_bytes==r.kv_budget_bytes));
        assert!(entries.iter().any(|e|e.result.is_ok()&&e.request.cache==BlackChpokCacheChoice::Q4));
        assert!(entries.iter().any(|e|e.result==Err(BlackChpokProfileError::Budget)&&e.request.cache==BlackChpokCacheChoice::F16));
        assert!(entries.iter().all(|e|e.request.cache==BlackChpokCacheChoice::F16||e.request.flash_attention||e.result.is_err()));
        let r=BlackChpokProfileRequest{cache:BlackChpokCacheChoice::F16,loading:BlackChpokLoading::Default,placement:BlackChpokPlacement::Cpu,
            flash_attention:false,ngram:false,context:8192,..r};
        let entries=blackchpok_catalog(&blackchpok_layout(),r,&h);
        assert_eq!(entries.len(),1);
        assert_eq!(entries[0].request,r);
        assert!(entries[0].result.as_ref().unwrap().args.windows(2).any(|a|a[0]=="--n-gpu-layers"&&a[1]=="0"));
        let denied=BlackChpokProfileRequest{cpu_moe:true,..r};
        assert_eq!(blackchpok_catalog(&blackchpok_layout(),denied,&h)[0].result,Err(BlackChpokProfileError::Geometry));
    }
    #[test]
    fn blackchpok_legacy_mmap_and_unknown_options_fail_closed(){
        let modern=BlackChpokHelpCaps::blackchpok_parse(&BLACKCHPOK_HELP.replace("    mmap or none","    - auto: mmap unless unsupported\n    - mmap: memory map\n    - none: no special mode")).unwrap();
        assert!(blackchpok_candidate(&blackchpok_layout(),blackchpok_req(),&modern).is_ok());
        let mut base=blackchpok_req();base.cache=BlackChpokCacheChoice::F16;base.context=8192;base.flash_attention=false;base.ngram=false;
        let args=blackchpok_candidate(&blackchpok_layout(),base,&modern).unwrap().args;
        assert!(args.windows(2).any(|a|a[0]=="--flash-attn"&&a[1]=="off"));
        assert!(args.windows(2).any(|a|a[0]=="--spec-type"&&a[1]=="none"));
        let h=BlackChpokHelpCaps::blackchpok_parse(&BLACKCHPOK_HELP.replace("  -lm, --load-mode MODE\n    mmap or none","  --mmap, --no-mmap")).unwrap();
        assert!(blackchpok_candidate(&blackchpok_layout(),blackchpok_req(),&h).unwrap().args.contains(&"--mmap".into()));
        let h=BlackChpokHelpCaps::blackchpok_parse(&BLACKCHPOK_HELP.replace("--spec-type none,ngram-simple","--unrelated mentions --spec-type ngram-simple")).unwrap();
        assert_eq!(blackchpok_candidate(&blackchpok_layout(),blackchpok_req(),&h),Err(BlackChpokProfileError::Unsupported("--spec-type")));
        assert!(BlackChpokHelpCaps::blackchpok_parse("not a help declaration").is_err());
        assert!(BlackChpokHelpCaps::blackchpok_parse("--ctx-size \u{1b}[31m").is_err());
    }
}


/// Process-visible CPU capabilities only; never infer GPU fit or backend support.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) struct BlackChpokHostCpu{pub threads:Option<usize>,pub avx2:bool,pub avx512f:bool,pub neon:bool}
impl BlackChpokHostCpu{
    pub(crate) fn blackchpok_detect()->Self{
        #[cfg(any(target_arch="x86",target_arch="x86_64"))]
        let (avx2,avx512f)=(std::arch::is_x86_feature_detected!("avx2"),std::arch::is_x86_feature_detected!("avx512f"));
        #[cfg(not(any(target_arch="x86",target_arch="x86_64")))]
        let (avx2,avx512f)=(false,false);
        #[cfg(target_arch="aarch64")]
        let neon=std::arch::is_aarch64_feature_detected!("neon");
        #[cfg(not(target_arch="aarch64"))]
        let neon=false;
        Self{threads:std::thread::available_parallelism().ok().map(|n|n.get()),avx2,avx512f,neon}
    }
}
