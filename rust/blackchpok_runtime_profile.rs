//! Review-only native llama-server configuration candidates.
//! Help output is untrusted data; never copied into argv, executed or treated
//! as proof of a compatible backend. No process start, downloads or activation.
#![forbid(unsafe_code)]
use crate::{context_policy::{estimate_kv,KvEstimate,KvFormat},native_gguf::TensorLayout};
use std::collections::BTreeSet;

const MAX_HELP:usize=1024*1024;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum ProfileError { InvalidHelp, Geometry, Budget, Unsupported(&'static str), SplitModel }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum CacheChoice { F16,Q8,Q4 }
impl CacheChoice {
    fn name(self)->&'static str{match self{Self::F16=>"f16",Self::Q8=>"q8_0",Self::Q4=>"q4_0"}}
    fn format(self)->KvFormat{match self{Self::F16=>KvFormat::F16,Self::Q8=>KvFormat::Q8_0,Self::Q4=>KvFormat::Q4_0}}
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Loading { Default,Mmap,LazyMmap }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Placement { Default,Cpu,Fit{reserve_mib:u32} }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Request {
    pub context:u32,
    pub kv_budget_bytes:u64, // after weights, scratch, overhead, other workloads
    pub cache:CacheChoice,
    pub loading:Loading,
    pub placement:Placement,
    pub flash_attention:bool,
    pub ngram:bool,
    pub cpu_moe:bool,
}
/// A declaration is a leading option token (or alias), not arbitrary prose.
/// Values are checked within the declaration's own line/indented continuation.
#[derive(Debug)]
pub struct HelpCaps { rows:Vec<(BTreeSet<String>,String)> }
impl HelpCaps {
    pub fn parse(help:&str)->Result<Self,ProfileError>{
        if help.is_empty()||help.len()>MAX_HELP||help.chars().any(|c|c.is_control()&&!matches!(c,'\n'|'\r'|'\t')){
            return Err(ProfileError::InvalidHelp);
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
        if rows.is_empty(){return Err(ProfileError::InvalidHelp);}
        Ok(Self{rows})
    }
    fn has(&self,flag:&str)->bool{self.rows.iter().any(|(names,_)|names.contains(flag))}
    fn value(&self,flag:&str,value:&str)->bool{
        self.rows.iter().any(|(names,body)|names.contains(flag)&&body.split(|c:char|!c.is_ascii_alphanumeric()&&c!='_'&&c!='-').any(|v|v==value))
    }
    fn require(&self,flag:&'static str)->Result<(),ProfileError>{
        if self.has(flag){Ok(())}else{Err(ProfileError::Unsupported(flag))}
    }
    fn require_value(&self,flag:&'static str,value:&str)->Result<(),ProfileError>{
        if self.value(flag,value){Ok(())}else{Err(ProfileError::Unsupported(flag))}
    }
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Candidate {
    /// Only typed, allowlisted option/value tokens. No executable, path,
    /// network binding, model download, environment variable or shell syntax.
    pub args:Vec<String>,
    pub kv:KvEstimate,
    pub weight_payload_bytes:u64,
}
fn arg(args:&mut Vec<String>,flag:&str,value:impl ToString){args.push(flag.to_owned());args.push(value.to_string());}
pub fn blackchpok_candidate(layout:&TensorLayout,req:Request,help:&HelpCaps)->Result<Candidate,ProfileError>{
    let meta=&layout.metadata;
    if meta.split_count.is_some_and(|n|n>1){return Err(ProfileError::SplitModel);}
    if req.context==0||meta.context_length.is_none_or(|n|req.context>n){return Err(ProfileError::Geometry);}
    // Current estimate is deliberately limited to known uniform dense models.
    // MoE offloading is not admitted via this estimate; separate geometry needed.
    let shape=meta.uniform_kv_shape(1).ok_or(ProfileError::Geometry)?;
    let kv=estimate_kv(shape,req.cache.format(),req.cache.format(),req.context,req.kv_budget_bytes).ok_or(ProfileError::Geometry)?;
    if !kv.fits_payload_budget{return Err(ProfileError::Budget);}
    if req.cpu_moe{return Err(ProfileError::Geometry);}
    let mut args=Vec::new();
    for flag in ["--ctx-size","--parallel","--cache-type-k","--cache-type-v"]{help.require(flag)?;}
    arg(&mut args,"--ctx-size",req.context);arg(&mut args,"--parallel",1);
    help.require_value("--cache-type-k",req.cache.name())?;
    help.require_value("--cache-type-v",req.cache.name())?;
    arg(&mut args,"--cache-type-k",req.cache.name());arg(&mut args,"--cache-type-v",req.cache.name());
    // Quantized V has backend-specific Flash Attention prerequisites. Do not
    // silently enable it or propose quantized V without explicit FA.
    if req.cache!=CacheChoice::F16&&!req.flash_attention{return Err(ProfileError::Unsupported("quantized V requires reviewed Flash Attention profile"));}
    let flash=if req.flash_attention{"on"}else{"off"};
    help.require_value("--flash-attn",flash)?;
    arg(&mut args,"--flash-attn",flash);
    match req.loading{
        Loading::Default=>(),
        Loading::Mmap|Loading::LazyMmap=>{
            if help.value("--load-mode","mmap"){arg(&mut args,"--load-mode","mmap");}
            else{help.require("--mmap")?;args.push("--mmap".into());}
            if req.loading==Loading::LazyMmap{
                help.require_value("--lazy-mode","on")?;arg(&mut args,"--lazy-mode","on");
            }
        }
    }
    match req.placement{
        Placement::Default=>(),
        Placement::Cpu=>{help.require("--n-gpu-layers")?;arg(&mut args,"--n-gpu-layers",0);}
        Placement::Fit{reserve_mib}=>{
            if reserve_mib==0{return Err(ProfileError::Budget);}
            help.require_value("--fit","on")?;help.require("--fit-target")?;
            help.require("--fit-ctx")?;help.require_value("--n-gpu-layers","auto")?;
            arg(&mut args,"--n-gpu-layers","auto");arg(&mut args,"--fit","on");
            arg(&mut args,"--fit-target",reserve_mib);arg(&mut args,"--fit-ctx",req.context);
        }
    }
    if req.ngram{
        help.require_value("--spec-type","ngram-simple")?;arg(&mut args,"--spec-type","ngram-simple");
    }else if help.has("--spec-type"){
        help.require_value("--spec-type","none")?;arg(&mut args,"--spec-type","none");
    }
    Ok(Candidate{args,kv,weight_payload_bytes:layout.tensor_data_bytes})
}
/// Enumerate the explicitly allowed feature choices, keeping the same
/// model, context and KV budget. This is planning, not admission or activation.
/// False/default choices never opt a user into an experimental feature.
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct CatalogEntry {
    pub request:Request,
    pub result:Result<Candidate,ProfileError>,
}
pub fn blackchpok_catalog(layout:&TensorLayout,allowed:Request,help:&HelpCaps)->Vec<CatalogEntry>{
    // A rejected explicit request remains visible, not silently weakened.
    if allowed.cpu_moe{return vec![CatalogEntry{request:allowed,result:candidate(layout,allowed,help)}];}
    let caches:&[CacheChoice]=match allowed.cache{
        CacheChoice::F16=>&[CacheChoice::F16],
        CacheChoice::Q8=>&[CacheChoice::F16,CacheChoice::Q8],
        CacheChoice::Q4=>&[CacheChoice::F16,CacheChoice::Q8,CacheChoice::Q4],
    };
    let loads:&[Loading]=match allowed.loading{
        Loading::Default=>&[Loading::Default],
        Loading::Mmap=>&[Loading::Default,Loading::Mmap],
        Loading::LazyMmap=>&[Loading::Default,Loading::Mmap,Loading::LazyMmap],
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
                    let request=Request{cache,loading,flash_attention,ngram,..allowed};
                    out.push(CatalogEntry{request,result:candidate(layout,request,help)});
                }
            }
        }
    }
    out
}
#[cfg(test)]
mod tests{
    use super::*;
    use crate::native_gguf::ModelMetadata;
    fn layout()->TensorLayout{
        TensorLayout{metadata:ModelMetadata{file_bytes:1000,version:3,tensor_count:1,metadata_count:1,
            architecture:"qwen2".into(),file_type:Some(15),alignment:32,layers:Some(48),
            context_length:Some(32768),embedding_length:Some(5120),heads:Some(40),kv_heads:Some(8),
            key_length:None,value_length:None,experts:None,experts_used:None,split_count:None,complex_geometry:false},
            data_start:32,tensor_data_bytes:500,data_span_bytes:500,storage_type_counts:Default::default(),expert_tensor_bytes:0}
    }
    const HELP:&str="  -c, --ctx-size N\n  -np, --parallel N\n  -ctk, --cache-type-k TYPE\n    allowed values: f16, q8_0, q4_0\n  -ctv, --cache-type-v TYPE\n    allowed values: f16, q8_0, q4_0\n  -fa, --flash-attn [on|off|auto]\n  -lm, --load-mode MODE\n    mmap or none\n  --lazy-mode MODE\n    on or off\n  -ngl, --n-gpu-layers N\n    auto or all\n  --fit [on|off]\n  --fit-target MiB\n  --fit-ctx N\n  --spec-type none,ngram-simple\n";
    fn req()->Request{Request{context:16384,kv_budget_bytes:2*1024*1024*1024,cache:CacheChoice::Q8,
        loading:Loading::Mmap,placement:Placement::Fit{reserve_mib:1024},flash_attention:true,ngram:true,cpu_moe:false}}
    #[test]
    fn candidate_uses_only_reviewed_tokens_and_budget(){
        let h=HelpCaps::parse(HELP).unwrap();let p=candidate(&layout(),req(),&h).unwrap();
        assert!(p.kv.fits_payload_budget);
        assert_eq!(p.args,["--ctx-size","16384","--parallel","1","--cache-type-k","q8_0","--cache-type-v","q8_0",
            "--flash-attn","on","--load-mode","mmap","--n-gpu-layers","auto","--fit","on",
            "--fit-target","1024","--fit-ctx","16384","--spec-type","ngram-simple"].map(str::to_owned));
        let mut r=req();r.loading=Loading::LazyMmap;
        assert!(candidate(&layout(),r,&h).unwrap().args.windows(2).any(|a|a[0]=="--lazy-mode"&&a[1]=="on"));
        r.kv_budget_bytes=1;assert_eq!(candidate(&layout(),r,&h),Err(ProfileError::Budget));
        let mut r=req();r.flash_attention=false;assert!(candidate(&layout(),r,&h).is_err());
        let mut model=layout();model.metadata.split_count=Some(2);assert_eq!(candidate(&model,req(),&h),Err(ProfileError::SplitModel));
    }
    #[test]
    fn catalog_keeps_explicit_placement_context_budget_and_opt_in(){
        let h=HelpCaps::parse(HELP).unwrap();
        let mut r=req();r.cache=CacheChoice::Q4;r.loading=Loading::LazyMmap;
        let entries=catalog(&layout(),r,&h);
        assert_eq!(entries.len(),36);
        assert!(entries.iter().all(|e|e.request.placement==r.placement&&e.request.context==r.context&&e.request.kv_budget_bytes==r.kv_budget_bytes));
        assert!(entries.iter().any(|e|e.result.is_ok()&&e.request.cache==CacheChoice::Q4));
        assert!(entries.iter().any(|e|e.result==Err(ProfileError::Budget)&&e.request.cache==CacheChoice::F16));
        assert!(entries.iter().all(|e|e.request.cache==CacheChoice::F16||e.request.flash_attention||e.result.is_err()));
        let r=Request{cache:CacheChoice::F16,loading:Loading::Default,placement:Placement::Cpu,
            flash_attention:false,ngram:false,context:8192,..r};
        let entries=catalog(&layout(),r,&h);
        assert_eq!(entries.len(),1);
        assert_eq!(entries[0].request,r);
        assert!(entries[0].result.as_ref().unwrap().args.windows(2).any(|a|a[0]=="--n-gpu-layers"&&a[1]=="0"));
        let denied=Request{cpu_moe:true,..r};
        assert_eq!(catalog(&layout(),denied,&h)[0].result,Err(ProfileError::Geometry));
    }
    #[test]
    fn legacy_mmap_and_unknown_options_fail_closed(){
        let modern=HelpCaps::parse(&HELP.replace("    mmap or none","    - auto: mmap unless unsupported\n    - mmap: memory map\n    - none: no special mode")).unwrap();
        assert!(candidate(&layout(),req(),&modern).is_ok());
        let mut base=req();base.cache=CacheChoice::F16;base.context=8192;base.flash_attention=false;base.ngram=false;
        let args=candidate(&layout(),base,&modern).unwrap().args;
        assert!(args.windows(2).any(|a|a[0]=="--flash-attn"&&a[1]=="off"));
        assert!(args.windows(2).any(|a|a[0]=="--spec-type"&&a[1]=="none"));
        let h=HelpCaps::parse(&HELP.replace("  -lm, --load-mode MODE\n    mmap or none","  --mmap, --no-mmap")).unwrap();
        assert!(candidate(&layout(),req(),&h).unwrap().args.contains(&"--mmap".into()));
        let h=HelpCaps::parse(&HELP.replace("--spec-type none,ngram-simple","--unrelated mentions --spec-type ngram-simple")).unwrap();
        assert_eq!(candidate(&layout(),req(),&h),Err(ProfileError::Unsupported("--spec-type")));
        assert!(HelpCaps::parse("not a help declaration").is_err());
        assert!(HelpCaps::parse("--ctx-size \u{1b}[31m").is_err());
    }
}

// Legacy Rust API names refer to the same function items.
pub use self::blackchpok_candidate as candidate;
pub use self::blackchpok_catalog as catalog;
