//! Event-driven Discovery. Standalone audit is synthetic-only; continuous
//! reviewed free routes may start with exact authorized public work.
//! Every eligible model is queued once. The trusted operator supplies actual
//! provider concurrency and pacing limits; a quota/auth failure stops that
//! endpoint for the remainder of this audit, not other providers.
#![forbid(unsafe_code)]
use crate::native_migration::{Endpoint,CatalogRule,Pool,ModelKey,Lane,Admission,
    catalog_models,synthetic_probe_payload,verify_synthetic_reply,knowledge_probe_payload,score_knowledge_reply};
use std::{collections::{BTreeMap,BTreeSet,VecDeque},sync::{Mutex,Condvar},thread,time::{Instant,Duration}};

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Route {
    pub endpoint:Endpoint,
    pub rule:CatalogRule,
    pub parallel:usize,
    pub spacing_ms:u64,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Failure { CatalogStopped, Quota, QuotaRetry(u64), Authorization, Dns, Tls, UnsafeTarget, Unavailable, Timeout, Rejected, HttpRejected(u16), HttpTemporary(u16), Worker }
impl Failure {
    pub(crate) fn retry_floor_ms(self)->u64{
        match self{
            Self::QuotaRetry(ms)=>ms.max(120_000),
            Self::Dns=>120_000,
            Self::Tls=>900_000,
            Self::UnsafeTarget=>1_800_000,
            _=>0,
        }
    }
    fn fences(self)->bool{matches!(self,Self::Quota|Self::QuotaRetry(_)|Self::Authorization|Self::Dns|Self::Tls|Self::UnsafeTarget|Self::Unavailable|Self::Worker)}
    // Preserve the strongest observed provider fence. An unknown quota or
    // authorization failure must never be replaced by a timed retry.
    fn merge(self,old:Option<Self>)->Option<Self>{
        if !self.fences(){return old;}
        Some(match (old,self){
            (Some(Self::Authorization),_)|(_,Self::Authorization)=>Self::Authorization,
            (Some(Self::Worker),_)|(_,Self::Worker)=>Self::Worker,
            (Some(Self::Quota),_)|(_,Self::Quota)=>Self::Quota,
            (Some(previous),current) if previous.retry_floor_ms()>current.retry_floor_ms()=>previous,
            _=>self,
        })
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum AuditError { InvalidManifest, DuplicateHost, Worker }
/// The transport MUST enforce vetted public DNS/TLS, no redirects, real
/// provider terms, response bounds and timeouts. It only receives a fixed
/// synthetic request from this module.
pub trait Transport:Sync {
    fn catalog(&self,endpoint:&Endpoint)->Result<Vec<u8>,Failure>;
    fn probe(&self,endpoint:&Endpoint,payload:&str)->Result<Vec<u8>,Failure>;
    // Only a trusted configured-provider adapter can establish this grant.
    // A manifest entry, model response, or generic Curl never grants it.
    fn configured_public_route(&self,_:&Endpoint)->bool{false}
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Event {
    Catalog{endpoint:String,models:usize},
    CatalogModel{endpoint:String,model:String},
    RequestStarted{endpoint:String,model:String},
    RequestMeasured{endpoint:String,model:String,latency_ms:u64,usage:Option<(u64,u64)>},
    Started{endpoint:String,model:String},
    Verified{endpoint:String,model:String,latency_ms:u64},
    KnowledgeScore{endpoint:String,model:String,passed:usize,total:usize,missed:u16,latency_ms:u64},
    Failed{endpoint:String,model:Option<String>,reason:Failure},
    Held{endpoint:String,model:String},
    /// No eligible public task was found, without a model request.
    PublicExhausted{endpoint:String,model:String},
    ModelCooldown{endpoint:String,model:String,retry_ms:u64,streak:u32},
    PublicSaved{endpoint:String,model:String},
    PublicPointSaved{endpoint:String,model:String},
    PublicCalibrated{endpoint:String,model:String,score:Option<crate::native_migration_knowledge::KnowledgeScore>},
    PublicFailed{endpoint:String,model:String,reason:Failure},
    Finished(Summary),
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Summary {
    pub endpoint:String,
    pub eligible:usize,
    pub attempted:usize,
    pub verified:usize,
    pub available:usize,
    pub rejected:usize,
    pub held:usize,
    pub fenced:Option<Failure>,
}
/// TSV: HTTPS base, suffix|billing|anonymous, authorized max simultaneous
/// requests, minimum interval between starts in ms. A single quota group
/// per host in this diagnostic. No hidden defaults that guess quota rights.
pub fn blackchpok_parse_manifest(raw:&[u8])->Result<Vec<Route>,AuditError>{
    if raw.len()>1024*1024{return Err(AuditError::InvalidManifest);}
    let text=std::str::from_utf8(raw).map_err(|_|AuditError::InvalidManifest)?;
    let mut routes=Vec::new();let mut hosts=BTreeSet::new();
    for line in text.lines(){
        if line.trim().is_empty()||line.starts_with('#'){continue;}
        let cols:Vec<_>=line.split('\t').collect();
        if cols.len()!=4{return Err(AuditError::InvalidManifest);}
        let endpoint=Endpoint::parse(cols[0]).map_err(|_|AuditError::InvalidManifest)?;
        let rule=match cols[1]{"suffix"=>CatalogRule::FreeSuffix,"billing"=>CatalogRule::FreeBilling,
            "anonymous"=>CatalogRule::AnonymousSynthetic,_=>return Err(AuditError::InvalidManifest)};
        let parallel=cols[2].parse::<usize>().map_err(|_|AuditError::InvalidManifest)?;
        let spacing_ms=cols[3].parse::<u64>().map_err(|_|AuditError::InvalidManifest)?;
        if parallel==0||spacing_ms>86_400_000||endpoint.horde(){return Err(AuditError::InvalidManifest);}
        if !hosts.insert(endpoint.host().to_owned()){return Err(AuditError::DuplicateHost);}
        routes.push(Route{endpoint,rule,parallel,spacing_ms});
    }
    if routes.is_empty(){return Err(AuditError::InvalidManifest);}
    Ok(routes)
}
/// Candidates from the existing repository reference registry. A candidate
/// is never an approved route, a confirmed free model, or permission to call.
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct RouteCandidate{pub endpoint:String,pub rule:String,pub docs:String}
pub fn blackchpok_reference_candidates()->Result<Vec<RouteCandidate>,AuditError>{
    use crate::native_migration::decode_json;
    let data=decode_json(include_bytes!("../docs/free_ai_providers.json")).map_err(|_|AuditError::InvalidManifest)?;
    let entries=data.field("providers").and_then(|v|v.rows()).ok_or(AuditError::InvalidManifest)?;
    let mut hosts=BTreeSet::new();let mut out=Vec::new();
    for item in entries{
        let get=|key:&str|item.field(key).and_then(|v|v.text()).ok_or(AuditError::InvalidManifest);
        let endpoint=Endpoint::parse(&format!("https://{}{}",get("host")?,get("base")?)).map_err(|_|AuditError::InvalidManifest)?;
        let rule=get("rule")?;
        let docs=get("docs")?;
        if endpoint.horde()||!hosts.insert(endpoint.host().to_owned())||!matches!(rule,"suffix"|"billing"|"anonymous")||
            !docs.starts_with("https://")||docs.chars().any(char::is_control){return Err(AuditError::InvalidManifest);}
        out.push(RouteCandidate{endpoint:endpoint.url(),rule:rule.into(),docs:docs.into()});
    }
    Ok(out)
}
/// Owner-supplied discovery seeds, not permissions.
pub const DISCOVERY_SEEDS:[&str;8]=[
    "https://api-inference.modelscope.cn/v1","https://api.groq.com/openai/v1",
    "https://api.llm7.io/v1","https://api.sambanova.ai/v1",
    "https://integrate.api.nvidia.com/v1","https://oai.endpoints.kepler.ai.cloud.ovh.net/v1",
    "https://openrouter.ai/api/v1","https://synap402.com/v1",
];
/// Provider-published free access only; directory claims and old manifests
/// are not authority. No credentials harvested from third-party pages.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum FreeAccess{DocumentedAnonymous,KeyRequired,Paid,Unverified}
impl FreeAccess{
    pub fn label(self)->&'static str{match self{
        Self::DocumentedAnonymous=>"documented-anonymous-live-proof-required",
        Self::KeyRequired=>"rejected-key-required",
        Self::Paid=>"rejected-paid",
        Self::Unverified=>"rejected-unverified-free-access",
    }}
}
pub const KILO_FREE_BASE:&str="https://ai-gateway.kilo.ai/api/v1";
pub const GEMINI_BASE:&str="https://generativelanguage.googleapis.com/v1beta";

const GENERATION_TIMEOUT_SECONDS:u32=75;
pub fn blackchpok_request_timeout_seconds(payload:Option<&str>)->u32{
    use crate::native_migration::{decode_json,Json};
    let Some(body)=payload.and_then(|s|decode_json(s.as_bytes()).ok()) else{return 25};
    match body.field("max_tokens"){
        Some(Json::Number(limit)) if limit=="4096"=>GENERATION_TIMEOUT_SECONDS,
        _=>25,
    }
}
// Exact Python cloud_agents.py reviewed allowlist. Live catalog intersection
// remains mandatory; neither an ID nor a successful request proves billing.
pub const GEMINI_FREE_TEXT_MODELS:[&str;2]=["gemini-3.8-flash","gemini-3.5-flash-lite"];

/// Existing Python config.py/cloud_agents.py contract. Read only the encrypted
/// configured key and its owner Free Tier attestation, not arbitrary secrets.
/// No Debug implementation or plaintext fallback.
#[derive(PartialEq,Eq)]
pub struct GeminiConfig{cipher:Vec<u8>,attestation:String}
impl GeminiConfig{
    /// Shared by DPAPI attestation and the curl stdin header writer.
    /// Dotted credentials are valid. Never accept curl quoting or separators.
    pub fn valid_key_format(key:&str)->bool{
        (1..=256).contains(&key.len())&&key.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'|b'.'))
    }
    pub fn load(path:&std::path::Path)->Result<Self,Failure>{
        use std::io::Read;
        if !path.is_absolute()||!crate::native_queue::plain_file(path).unwrap_or(false){return Err(Failure::Authorization);}
        let mut raw=Vec::new();
        std::fs::File::open(path).and_then(|f|f.take(4*1024*1024+1).read_to_end(&mut raw)).map_err(|_|Failure::Authorization)?;
        Self::parse(&raw)
    }
    pub fn parse(raw:&[u8])->Result<Self,Failure>{
        use crate::native_migration::{decode_json,Json};
        let j=decode_json(raw).map_err(|_|Failure::Authorization)?;
        let cloud=j.field("cloud").ok_or(Failure::Authorization)?;
        if cloud.field("provider").and_then(Json::text)!=Some("gemini"){return Err(Failure::Authorization);}
        let enc=cloud.field("api_key_enc").and_then(Json::text).and_then(|s|s.strip_prefix("dpapi:v1:")).ok_or(Failure::Authorization)?;
        let attestation=cloud.field("gemini_free_key").and_then(Json::text).filter(|s|s.len()==64&&s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))).ok_or(Failure::Authorization)?;
        Ok(Self{cipher:blackchpok_strict_base64(enc).ok_or(Failure::Authorization)?,attestation:attestation.into()})
    }
    /// Explicit owner opt-in only. Never import a legacy Python key silently.
    pub fn owner_path(profile:&std::path::Path)->std::io::Result<std::path::PathBuf>{
        use std::{fs,io};
        let m=fs::symlink_metadata(profile)?;
        if !profile.is_absolute()||!m.is_dir()||m.file_type().is_symlink(){return Err(io::Error::other("Invalid private credential profile"));}
        #[cfg(windows)]{use std::os::windows::fs::MetadataExt;if m.file_attributes()&0x400!=0{return Err(io::Error::other("Invalid private credential profile"));}}
        Ok(profile.join("native-gemini-free.json"))
    }
    pub fn load_owner(profile:&std::path::Path)->Result<Self,Failure>{
        Self::load(&Self::owner_path(profile).map_err(|_|Failure::Authorization)?)
    }
    /// Explicit Free Tier save action is owner attestation, not a billing lookup.
    pub fn save_owner_key(profile:&std::path::Path,key:&str)->std::io::Result<()>{
        use std::io;
        if !Self::valid_key_format(key){return Err(io::Error::other("Invalid API key format"));}
        let path=Self::owner_path(profile)?;
        let _lease=crate::native_queue::WriterLease::acquire_named(profile,"native-gemini.writer")?;
        let _=crate::native_queue::plain_file(&path)?;
        let cipher=crate::native_durable::protect_user_secret(key.as_bytes())?;
        let mut input=b"gemini-free-migration:".to_vec();input.extend_from_slice(key.as_bytes());
        let hash=crate::native_migration_compiler::sha256(&input);input.fill(0);
        let raw=format!(r#"{{"cloud":{{"provider":"gemini","api_key_enc":"dpapi:v1:{}","gemini_free_key":"{}"}}}}"#,blackchpok_encode_base64(&cipher),hash);
        let checked=Self::parse(raw.as_bytes()).map_err(|_|io::Error::other("Credential encoding failed"))?;
        if !checked.confirms(key){return Err(io::Error::other("Credential confirmation failed"));}
        let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(io::Error::other)?.as_nanos();
        let staged=profile.join(format!("native-gemini-{}-{stamp}.tmp",std::process::id()));
        crate::native_migration_drafts::write_new(&staged,raw.as_bytes())?;
        crate::native_durable::publish_replace(&staged,&path)?;
        crate::native_durable::sync_directory(profile)?;
        if Self::load_owner(profile).ok().as_ref()!=Some(&checked){return Err(io::Error::other("Credential verification failed"));}
        Ok(())
    }
    pub fn remove_owner_key(profile:&std::path::Path)->std::io::Result<()>{
        let path=Self::owner_path(profile)?;
        let _lease=crate::native_queue::WriterLease::acquire_named(profile,"native-gemini.writer")?;
        if crate::native_queue::plain_file(&path)?{std::fs::remove_file(&path)?;crate::native_durable::sync_directory(profile)?;}
        Ok(())
    }
    pub fn ciphertext(&self)->&[u8]{&self.cipher}
    pub fn confirms(&self,key:&str)->bool{
        if !Self::valid_key_format(key){return false;}
        let mut input=b"gemini-free-migration:".to_vec();input.extend_from_slice(key.as_bytes());
        let matched=crate::native_migration_compiler::sha256(&input)==self.attestation;
        input.fill(0);matched
    }
}
pub(crate) fn blackchpok_encode_base64(bytes:&[u8])->String{
    const ABC:&[u8]=b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out=String::with_capacity(bytes.len().div_ceil(3)*4);
    for p in bytes.chunks(3){
        let a=p[0];let b=p.get(1).copied().unwrap_or(0);let c=p.get(2).copied().unwrap_or(0);
        out.push(ABC[(a>>2) as usize] as char);
        out.push(ABC[(((a&3)<<4)|(b>>4)) as usize] as char);
        out.push(if p.len()>1{ABC[(((b&15)<<2)|(c>>6)) as usize] as char}else{'='});
        out.push(if p.len()>2{ABC[(c&63) as usize] as char}else{'='});
    }
    out
}
fn blackchpok_walk_base64(s:&str,mut emit:impl FnMut(u8))->Option<()>{
    if s.is_empty()||s.len()>1024*1024||s.len()%4!=0{return None;}
    let val=|b:u8|match b{b'A'..=b'Z'=>Some(b-b'A'),b'a'..=b'z'=>Some(b-b'a'+26),b'0'..=b'9'=>Some(b-b'0'+52),b'+'=>Some(62),b'/'=>Some(63),_=>None};
    for (i,p) in s.as_bytes().chunks_exact(4).enumerate(){
        let last=i+1==s.len()/4;let a=val(p[0])?;let b=val(p[1])?;
        emit((a<<2)|(b>>4));
        if p[2]==b'='{if !last||p[3]!=b'='||b&15!=0{return None;}continue;}
        let c=val(p[2])?;emit((b<<4)|(c>>2));
        if p[3]==b'='{if !last||c&3!=0{return None;}continue;}
        emit((c<<6)|val(p[3])?);
    }
    Some(())
}
pub(crate) fn blackchpok_strict_base64(s:&str)->Option<Vec<u8>>{
    if s.is_empty()||s.len()>1024*1024||s.len()%4!=0{return None;}
    let mut out=Vec::with_capacity(s.len()/4*3);
    blackchpok_walk_base64(s,|byte|out.push(byte))?;
    Some(out)
}
#[cfg(any(windows,test))]
pub(crate) fn blackchpok_base64_decoded_len(s:&str)->Option<usize>{
    let mut len=0;
    blackchpok_walk_base64(s,|_|len+=1)?;
    Some(len)
}
/// Python web_ai.py gemini_free_catalog: exact generateContent capabilities,
/// limited pagination, never infer billing. Return escaped continuation only.
pub fn blackchpok_gemini_catalog_page(raw:&[u8])->Result<(Vec<String>,Option<String>),Failure>{
    use crate::native_migration::{decode_json,Json};
    let j=decode_json(raw).map_err(|_|Failure::Rejected)?;
    let rows=j.field("models").and_then(Json::rows).ok_or(Failure::Rejected)?;
    let mut found=BTreeSet::new();
    for row in rows{
        if let Some(model)=row.field("name").and_then(Json::text).and_then(|s|s.strip_prefix("models/")){
            if GEMINI_FREE_TEXT_MODELS.contains(&model)&&row.field("supportedGenerationMethods").and_then(Json::rows).is_some_and(|v|v.iter().any(|m|m.text()==Some("generateContent"))){found.insert(model.to_owned());}
        }
    }
    let token=match j.field("nextPageToken"){
        None|Some(Json::Null)=>None,
        Some(Json::String(s)) if s.is_empty()=>None,
        Some(Json::String(s))=>{
            use std::fmt::Write;
            let mut escaped=String::new();
            for b in s.bytes(){
                if b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'|b'.'|b'~'){escaped.push(b as char);}
                else{let _=write!(escaped,"%{b:02X}");}
                if escaped.len()>512{return Err(Failure::Rejected);}
            }
            Some(escaped)
        },
        _=>return Err(Failure::Rejected),
    };
    Ok((found.into_iter().collect(),token))
}
pub fn blackchpok_gemini_catalog_wire(models:&BTreeSet<String>)->Vec<u8>{
    use crate::native_local_model::quote;
    let rows=models.iter().filter(|m|GEMINI_FREE_TEXT_MODELS.contains(&m.as_str()))
        .map(|m|format!(r#"{{"id":{}}}"#,quote(m))).collect::<Vec<_>>().join(",");
    format!(r#"{{"data":[{rows}]}}"#).into_bytes()
}
/// Reuse the existing public migration prompt, model identity and output
/// budget; translate only the transport envelope, never add private context.
pub fn blackchpok_gemini_payload(body:&str)->Result<(String,String),Failure>{
    use crate::{native_migration::{decode_json,Json},native_local_model::quote};
    let j=decode_json(body.as_bytes()).map_err(|_|Failure::Rejected)?;
    let Json::Object(fields)=&j else{return Err(Failure::Rejected);};
    if fields.len()!=4||j.field("stream")!=Some(&Json::Bool(false)){return Err(Failure::Rejected);}
    let model=j.field("model").and_then(Json::text).filter(|m|GEMINI_FREE_TEXT_MODELS.contains(m)).ok_or(Failure::Rejected)?;
    let rows=j.field("messages").and_then(Json::rows).ok_or(Failure::Rejected)?;
    let tokens=match j.field("max_tokens"){Some(Json::Number(n))=>n.parse::<u32>().ok().filter(|v|(1..=4096).contains(v)).ok_or(Failure::Rejected)?,_=>return Err(Failure::Rejected)};
    let mut system=None;let mut user=None;
    for row in rows{
        let Json::Object(fields)=row else{return Err(Failure::Rejected);};
        if fields.len()!=2{return Err(Failure::Rejected);}
        let content=row.field("content").and_then(Json::text).ok_or(Failure::Rejected)?;
        match row.field("role").and_then(Json::text){
            Some("system") if system.is_none()&&user.is_none()=>system=Some(content),
            Some("user") if user.is_none()=>user=Some(content),
            _=>return Err(Failure::Rejected),
        }
    }
    let system=system.map(|s|format!(r#""systemInstruction":{{"parts":[{{"text":{}}}]}},"#,quote(s))).unwrap_or_default();
    let user=user.ok_or(Failure::Rejected)?;
    let format=if tokens==4096&&user.contains("Return only JSON {\"base_sha256\""){
        r#","responseMimeType":"application/json""#
    }else{""};
    Ok((model.into(),format!(r#"{{{system}"contents":[{{"role":"user","parts":[{{"text":{}}}]}}],"generationConfig":{{"maxOutputTokens":{tokens},"temperature":0{format}}}}}"#,quote(user))))
}
/// Normalize only a complete text response for the existing Guardian and
/// immutable draft validator. Never promote tools or provider thoughts.
pub fn blackchpok_gemini_reply(raw:&[u8],model:&str)->Result<Vec<u8>,Failure>{
    use crate::{native_migration::{decode_json,Json},native_local_model::quote};
    if !GEMINI_FREE_TEXT_MODELS.contains(&model){return Err(Failure::Rejected);}
    let j=decode_json(raw).map_err(|_|Failure::Rejected)?;
    if let Some(version)=j.field("modelVersion"){
        if version.text()!=Some(model){return Err(Failure::Rejected);}
    }
    let rows=j.field("candidates").and_then(Json::rows).filter(|r|r.len()==1).ok_or(Failure::Rejected)?;
    if rows[0].field("finishReason").and_then(Json::text)!=Some("STOP"){return Err(Failure::Rejected);}
    let parts=rows[0].field("content").and_then(|v|v.field("parts")).and_then(Json::rows).ok_or(Failure::Rejected)?;
    let mut text=String::new();
    for p in parts{
        if ["functionCall","functionResponse","executableCode","codeExecutionResult","inlineData","fileData"].iter().any(|k|p.field(k).is_some()){return Err(Failure::Rejected);}
        if p.field("thought")==Some(&Json::Bool(true)){continue;}
        text.push_str(p.field("text").and_then(Json::text).ok_or(Failure::Rejected)?);
        if text.len()>12000{return Err(Failure::Rejected);}
    }
    if text.trim().is_empty(){return Err(Failure::Rejected);}
    let usage=j.field("usageMetadata");
    let count=|k:&str|match usage?.field(k)?{Json::Number(n)=>n.parse::<u64>().ok(),_=>None};
    let usage=match (count("promptTokenCount"),count("candidatesTokenCount")){
        (Some(p),Some(o))=>format!(r#","usage":{{"prompt_tokens":{p},"completion_tokens":{o}}}"#),_=>String::new()
    };
    Ok(format!(r#"{{"model":{},"choices":[{{"finish_reason":"stop","message":{{"content":{}}}}}]{usage}}}"#,quote(model),quote(&text)).into_bytes())
}

pub fn blackchpok_free_access(e:&Endpoint)->FreeAccess{
    match e.host(){
        "api-inference.modelscope.cn"|"api.groq.com"|"api.sambanova.ai"|"integrate.api.nvidia.com"|"openrouter.ai"|"api.llm7.io"|"generativelanguage.googleapis.com"=>FreeAccess::KeyRequired,
        "synap402.com"=>FreeAccess::Paid,
        "oai.endpoints.kepler.ai.cloud.ovh.net" if e.url()==DISCOVERY_SEEDS[5]=>FreeAccess::DocumentedAnonymous,
        "ai-gateway.kilo.ai" if e.url()==KILO_FREE_BASE=>FreeAccess::DocumentedAnonymous,
        _=>FreeAccess::Unverified,
    }
}
pub fn blackchpok_free_rule(e:&Endpoint)->Option<CatalogRule>{
    if free_access(e)!=FreeAccess::DocumentedAnonymous{return None;}
    Some(if e.url()==KILO_FREE_BASE{CatalogRule::FreeSuffix}else{CatalogRule::AnonymousSynthetic})
}
// OVH anonymous quota is per IP AND model. Other reviewed gateways
// keep their shared IP clock. Limit local OS thread use by host capacity.
fn model_clock(route:&Route)->bool{
    route.endpoint.url()==DISCOVERY_SEEDS[5]&&route.rule==CatalogRule::AnonymousSynthetic&&route.parallel>1
}
fn model_workers()->usize{thread::available_parallelism().map_or(2,usize::from).max(2)}
pub fn blackchpok_route_policy(route:&Route)->Option<Route>{
    if free_rule(&route.endpoint)!=Some(route.rule){return None;}
    let mut route=route.clone();
    // OVH: documented 2 RPM/IP/model. Kilo: shared IP allowance;
    // 31 seconds is conservative local pacing, not a published Kilo limit.
    route.spacing_ms=route.spacing_ms.max(31000);
    // Kilo shares one IP budget. Only overlap the tail of long requests;
    // each new start still reserves the same shared spacing window.
    let workers=if route.endpoint.url()==KILO_FREE_BASE{
        (u64::from(GENERATION_TIMEOUT_SECONDS)*1000).div_ceil(route.spacing_ms) as usize
    }else{model_workers()};
    route.parallel=route.parallel.min(workers);
    Some(route)
}
/// Merge verified defaults with stricter existing settings, never restore
/// an unsafe route or change the durable provider disable/hold records.
pub fn blackchpok_automatic_free_manifest(existing:Option<&[u8]>)->Result<Vec<u8>,AuditError>{
    let mut routes=parse_manifest(documented_route_manifest(true,false).ok_or(AuditError::InvalidManifest)?)?;
    // SM-11: only upgrade the exact former auto-generated two-route profile.
    // Preserve custom serial limits, extra pacing and endpoint grants.
    let legacy=b"https://oai.endpoints.kepler.ai.cloud.ovh.net/v1\tanonymous\t1\t31000\nhttps://ai-gateway.kilo.ai/api/v1\tsuffix\t1\t31000\n";
    for r in &mut routes{
        r.parallel=usize::MAX; // policy below computes the host / quota bound
        *r=route_policy(r).ok_or(AuditError::InvalidManifest)?;
    }
    if let Some(raw)=existing{
        for old in parse_manifest(raw)?.iter().filter_map(route_policy){
            if let Some(current)=routes.iter_mut().find(|r|r.endpoint==old.endpoint){
                current.spacing_ms=current.spacing_ms.max(old.spacing_ms);
                if raw!=legacy{current.parallel=current.parallel.min(old.parallel);}
            }
        }
    }
    let mut out=String::new();
    for r in routes{
        let rule=if r.rule==CatalogRule::FreeSuffix{"suffix"}else{"anonymous"};
        out.push_str(&format!("{}\t{rule}\t{}\t{}\n",r.endpoint.url(),r.parallel,r.spacing_ms));
    }
    Ok(out.into_bytes())
}
/// Exact documented anonymous route, not inferred from directory metadata.
/// https://docs.ovhcloud.com/en/guides/public-cloud/ai-machine-learning/ai-endpoints-capabilities
/// https://docs.ovhcloud.com/en/guides/public-cloud/ai-machine-learning/ai-endpoints-function-calling
/// 2 RPM/IP/model; conservative existing host-wide scheduler, 31 s gap.
/// Actual admission still requires a fresh successful synthetic response.
pub fn blackchpok_documented_route_manifest(opt_in:bool,existing:bool)->Option<&'static [u8]>{
    if !opt_in||existing{return None;}
    Some(b"# Anonymous access; live proof required\nhttps://oai.endpoints.kepler.ai.cloud.ovh.net/v1\tanonymous\t1\t31000\nhttps://ai-gateway.kilo.ai/api/v1\tsuffix\t1\t31000\n")
}
/// Public directory hints only; no request to candidate endpoints and no
/// permission or quota inference from third-party metadata.
// Public search metadata is discovery evidence only, never authorization.
pub const BLACKCHPOK_SEARCH_SOURCES:[(&str,&str);2]=[
    ("api.github.com","https://api.github.com/search/repositories?q=free%20llm%20api%20openai%20compatible&sort=updated&order=desc&per_page=10"),
    ("html.duckduckgo.com","https://html.duckduckgo.com/html/?q=free%20LLM%20API%20OpenAI%20compatible%20no%20API%20key%20documentation"),
];
fn blackchpok_explicit_api_mentions(text:&str)->BTreeSet<String>{
    let mut found=BTreeSet::new();
    for token in text.split(|c:char|c.is_whitespace()||matches!(c,'\u{60}'|'"'|'\''|'<'|'>'|'('|')'|'['|']'|'|'|',')){
        let url=token.trim_end_matches(['.',';','/']);
        if !url.starts_with("https://")||url.contains(['?','#','@','{','}']){continue;}
        if let Ok(e)=Endpoint::parse(url){
            if !e.horde()&&e.url().ends_with("/v1"){found.insert(e.url());}
        }
    }
    found
}
fn blackchpok_repository_name(name:&str)->bool{
    let Some((owner,repo))=name.split_once('/')else{return false;};
    let part=|s:&str,max:usize|!s.is_empty()&&s.len()<=max&&!matches!(s,"."|"..")
        &&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'|b'.'));
    part(owner,80)&&part(repo,100)
}
#[derive(Default,Debug)]
pub struct BlackchpokSearchHints{pub endpoints:BTreeSet<String>,pub repositories:Vec<String>}
pub fn blackchpok_github_search_hints(raw:&[u8])->Result<BlackchpokSearchHints,AuditError>{
    use crate::native_migration::{decode_json,Json};
    if raw.len()>1024*1024{return Err(AuditError::InvalidManifest);}
    let data=decode_json(raw).map_err(|_|AuditError::InvalidManifest)?;
    let rows=data.field("items").and_then(|v|v.rows()).ok_or(AuditError::InvalidManifest)?;
    let mut out=BlackchpokSearchHints::default();
    for row in rows.iter().take(10){
        if !matches!(row.field("private"),Some(Json::Bool(false))){continue;}
        let Some(name)=row.field("full_name").and_then(|v|v.text()).filter(|n|blackchpok_repository_name(n))else{continue;};
        if !out.repositories.iter().any(|n|n==name){out.repositories.push(name.to_owned());}
        for key in ["homepage","description"]{
            if let Some(value)=row.field(key).and_then(|v|v.text()){
                out.endpoints.extend(blackchpok_explicit_api_mentions(value));
            }
        }
    }
    Ok(out)
}
pub fn blackchpok_readme_hints(raw:&[u8])->Result<Vec<String>,AuditError>{
    if raw.len()>131072{return Err(AuditError::InvalidManifest);}
    let text=std::str::from_utf8(raw).map_err(|_|AuditError::InvalidManifest)?;
    Ok(blackchpok_explicit_api_mentions(text).into_iter().collect())
}
// Invalid markup is ignored. A search result anchor is only a hint.
fn blackchpok_html_attr<'a>(tag:&'a str,wanted:&str)->Option<&'a str>{
    let mut rest=tag;
    while !rest.is_empty(){
        rest=rest.trim_start_matches(|c:char|c.is_ascii_whitespace());
        if rest.is_empty(){break;}
        let end=rest.find(|c:char|c.is_ascii_whitespace()||c=='=').unwrap_or(rest.len());
        if end==0{return None;}
        let name=&rest[..end];
        rest=rest[end..].trim_start_matches(|c:char|c.is_ascii_whitespace());
        if let Some(value)=rest.strip_prefix('='){
            rest=value.trim_start_matches(|c:char|c.is_ascii_whitespace());
            let quote=rest.chars().next()?;
            if matches!(quote,'"'|'\''){
                let body=&rest[1..];
                let end=body.find(quote)?;
                if name.eq_ignore_ascii_case(wanted){return Some(&body[..end]);}
                rest=&body[end+1..];
            }else{
                let end=rest.find(|c:char|c.is_ascii_whitespace()).unwrap_or(rest.len());
                if name.eq_ignore_ascii_case(wanted){return None;}
                rest=&rest[end..];
            }
        }else if name.eq_ignore_ascii_case(wanted){return None;}
    }
    None
}
fn blackchpok_percent_decode(value:&str)->Option<String>{
    if value.len()>6144{return None;}
    let hex=|b:u8|match b{b'0'..=b'9'=>Some(b-b'0'),b'a'..=b'f'=>Some(b-b'a'+10),b'A'..=b'F'=>Some(b-b'A'+10),_=>None};
    let bytes=value.as_bytes();let mut out=Vec::new();let mut i=0;
    while i<bytes.len(){
        if bytes[i]==b'%'{
            out.push(hex(*bytes.get(i+1)?)?*16+hex(*bytes.get(i+2)?)?);i+=3;
        }else{out.push(bytes[i]);i+=1;}
    }
    String::from_utf8(out).ok()
}
pub fn blackchpok_web_search_hints(raw:&[u8])->Result<Vec<String>,AuditError>{
    if raw.len()>1024*1024{return Err(AuditError::InvalidManifest);}
    let html=std::str::from_utf8(raw).map_err(|_|AuditError::InvalidManifest)?;
    let mut hints=BTreeSet::new();let mut results=0usize;
    for part in html.split('<'){
        let Some(tag)=part.strip_prefix("a ").and_then(|s|s.split_once('>').map(|(a,_)|a))else{continue;};
        if !blackchpok_html_attr(tag,"class").is_some_and(|v|v.split_ascii_whitespace().any(|c|c=="result__a")){continue;}
        results+=1;if results>100{break;}
        let Some(href)=blackchpok_html_attr(tag,"href")else{continue;};
        let href=href.replace("&amp;","&");
        let target=if let Some(query)=["/l/?","//duckduckgo.com/l/?","https://duckduckgo.com/l/?","https://html.duckduckgo.com/l/?"]
            .iter().find_map(|prefix|href.strip_prefix(*prefix)){
            let Some(encoded)=query.split('&').find_map(|part|part.strip_prefix("uddg="))else{continue;};
            let Some(url)=blackchpok_percent_decode(encoded)else{continue;};url
        }else{href};
        // Never fetch a result URL or redirect. Keep only explicit API bases.
        if let Ok(e)=Endpoint::parse(&target){
            if !e.horde()&&e.url().ends_with("/v1"){hints.insert(e.url());}
        }
    }
    if results==0{return Err(AuditError::InvalidManifest);}
    Ok(hints.into_iter().collect())
}

pub const DIRECTORY_SOURCES:[(&str,&str);3]=[
    ("raw.githubusercontent.com","https://raw.githubusercontent.com/mnfst/awesome-free-llm-apis/main/README.md"),
    ("llms.free","https://llms.free/api/v1/providers?status=verified&noCard=true&openai=true"),
    ("freeinference.dev","https://freeinference.dev/data/providers.json"),
];
pub fn blackchpok_directory_candidates(host:&str,raw:&[u8])->Result<Vec<String>,AuditError>{
    use crate::native_migration::{decode_json,Json};
    if host=="raw.githubusercontent.com"{
        // A curated README is untrusted directory data, not authority.
        // Extract explicit HTTPS API bases only; never rewrite a website
        // into /v1, follow a link, harvest a key or probe unknown hosts.
        if raw.len()>1024*1024{return Err(AuditError::InvalidManifest);}
        let text=std::str::from_utf8(raw).map_err(|_|AuditError::InvalidManifest)?;
        let found=blackchpok_explicit_api_mentions(text);
        return Ok(found.into_iter().collect());
    }
    if !matches!(host,"llms.free"|"freeinference.dev"){return Err(AuditError::InvalidManifest);}
    let data=decode_json(raw).map_err(|_|AuditError::InvalidManifest)?;
    let rows=data.field("providers").and_then(|v|v.rows()).ok_or(AuditError::InvalidManifest)?;
    let mut found=BTreeSet::new();
    for row in rows{
        let text=|key:&str|row.field(key).and_then(|v|v.text());
        let flag=|key:&str,want:bool|matches!(row.field(key),Some(Json::Bool(v)) if *v==want);
        let url=match host{
            "llms.free" if text("status")==Some("verified")&&flag("noCardRequired",true)&&flag("openaiCompatible",true)=>text("baseUrl"),
            "freeinference.dev" if text("status")==Some("active")&&text("channel")==Some("api")&&flag("card_required",false)&&!matches!(text("access_method"),Some("login"|"bundled"))=>text("base_url"),
            "llms.free"|"freeinference.dev"=>None,
            _=>return Err(AuditError::InvalidManifest),
        };
        if let Some(e)=url.and_then(|v|Endpoint::parse(v).ok()).filter(|e|!e.horde()){
            found.insert(e.url());
        }
    }
    Ok(found.into_iter().collect())
}

/// Owner-reviewed route manifest. No overwrite, no guessed quota fields.
pub fn blackchpok_create_reviewed_manifest(profile:&std::path::Path,raw:&[u8])->std::io::Result<std::path::PathBuf>{
    use std::{fs::{self,OpenOptions},io::{self,Write},time::{SystemTime,UNIX_EPOCH}};
    use crate::{native_durable::{publish_staged,sync_directory},native_queue::plain_file};
    let invalid=||io::Error::new(io::ErrorKind::InvalidInput,"Invalid reviewed route manifest");
    parse_manifest(raw).map_err(|_|invalid())?;
    let profile=fs::canonicalize(profile)?;
    if !profile.is_dir(){return Err(invalid());}
    let stamp=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_|invalid())?.as_nanos();
    let name=format!("approved-routes-{}-{stamp}",std::process::id());
    let path=profile.join(format!("{name}.tsv"));let stage=profile.join(format!("{name}.stage"));
    if plain_file(&path)?{return Err(invalid());}
    let mut opts=OpenOptions::new();opts.write(true).create_new(true);
    #[cfg(unix)]{use std::os::unix::fs::OpenOptionsExt;opts.mode(0o600);}
    let mut file=opts.open(&stage)?;file.write_all(raw)?;file.sync_all()?;drop(file);
    publish_staged(&stage,&path,false)?;sync_directory(&profile)?;
    if fs::read(&path)?!=raw{return Err(invalid());}
    Ok(path)
}

/// Trusted adapter for public source work, sharing probe quotas.
/// RejectedCompleted consumes a distinct immutable request identity but
/// produced no candidate. It permits scheduling another source, never replay.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum PublicStep{Saved,PointSaved,Calibrated(Option<crate::native_migration_knowledge::KnowledgeScore>),Exhausted,RejectedCompleted}
pub trait PublicWork:Sync{
    fn allowed(&self,e:&Endpoint)->bool;
    fn work_first(&self,_:&Endpoint)->bool{false}
    fn useful_step(&self,e:&Endpoint,model:&str,transport:&impl Transport,stop:&(impl Fn()->bool+Sync))->Result<PublicStep,Failure>{self.run_step(e,model,transport,stop)}
    fn run(&self,e:&Endpoint,model:&str,transport:&impl Transport,stop:&(impl Fn()->bool+Sync))->Result<bool,Failure>;
    fn run_step(&self,e:&Endpoint,model:&str,transport:&impl Transport,stop:&(impl Fn()->bool+Sync))->Result<PublicStep,Failure>{
        self.run(e,model,transport,stop).map(|saved|if saved{PublicStep::Saved}else{PublicStep::Exhausted})
    }
}
pub(crate) struct NoWork;
impl PublicWork for NoWork{
    fn allowed(&self,_:&Endpoint)->bool{true}
    fn run(&self,_:&Endpoint,_:&str,_:&impl Transport,_:&(impl Fn()->bool+Sync))->Result<bool,Failure>{Ok(false)}
}
struct State {
    pool:Pool, pending:VecDeque<(ModelKey,bool)>, next:Instant, summary:Summary,
}
fn millis(start:Instant)->u64{
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}
fn route_audit(route:&Route,transport:&impl Transport,emit:&(impl Fn(Event)+Sync))->Result<Summary,AuditError>{
    route_audit_until(route,transport,emit,&||false)
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum ProbeKind{Health,Knowledge}
pub(crate) fn blackchpok_route_audit_until(route:&Route,transport:&impl Transport,emit:&(impl Fn(Event)+Sync),
    stop:&(impl Fn()->bool+Sync))->Result<Summary,AuditError>{
    route_audit_kind(route,transport,emit,stop,ProbeKind::Health)
}
pub(crate) fn blackchpok_route_audit_kind(route:&Route,transport:&impl Transport,emit:&(impl Fn(Event)+Sync),
    stop:&(impl Fn()->bool+Sync),kind:ProbeKind)->Result<Summary,AuditError>{
    route_audit_work(route,transport,emit,stop,kind,&NoWork,false)
}
// Observe real transport calls without retaining prompts or response bodies.
fn measured_usage(raw:&[u8],model:&str)->Option<(u64,u64)>{
    use crate::native_migration::{decode_json,Json};
    let j=decode_json(raw).ok()?;
    if j.field("model")?.text()?!=model{return None;}
    let usage=j.field("usage")?;
    // Match Python migration_telemetry::usage_fields: untrusted token counts
    // outside the diagnostic range remain unknown, never inflate model speed.
    let count=|key:&str|match usage.field(key)?{Json::Number(n)=>n.parse::<u64>().ok().filter(|&v|v<=10_000_000),_=>None};
    Some((count("prompt_tokens")?,count("completion_tokens")?))
}
struct Metered<'a,T,F>{permit:&'a (dyn Fn()->Result<(),Failure>+Sync),inner:&'a T,emit:&'a F,model:&'a str}
impl<T:Transport,F:Fn(Event)+Sync> Transport for Metered<'_,T,F>{
    fn catalog(&self,e:&Endpoint)->Result<Vec<u8>,Failure>{self.inner.catalog(e)}
    fn probe(&self,e:&Endpoint,body:&str)->Result<Vec<u8>,Failure>{
        (self.permit)()?;
        let endpoint=e.url();let model=self.model.to_owned();
        (self.emit)(Event::RequestStarted{endpoint:endpoint.clone(),model:model.clone()});
        let began=Instant::now();
        let result=self.inner.probe(e,body);
        let latency_ms=millis(began);
        let usage=result.as_ref().ok().and_then(|raw|measured_usage(raw,&model));
        (self.emit)(Event::RequestMeasured{endpoint,model,latency_ms,usage});
        result
    }
}

pub(crate) fn blackchpok_route_audit_work(route:&Route,transport:&impl Transport,emit:&(impl Fn(Event)+Sync),
    stop:&(impl Fn()->bool+Sync),kind:ProbeKind,work:&impl PublicWork,public:bool)->Result<Summary,AuditError>{
    route_audit_cycle(route,transport,emit,stop,kind,work,public,None)
}
/// Python web_ai.py consult_model_health / eligible_text_models parity:
/// model-local malformed/removed replies cool down independently. A
/// successful useful reply clears the streak, never provider quota fences.
/// This session-local health is not durable authorization.
#[derive(Default)]
struct BlackchpokUsefulHistory{
    last_cycle:u64,saved:u32,rejected:u32,
}
#[derive(Default)]
pub(crate) struct ModelRecovery{
    next_request:BTreeMap<String,Instant>,models:BTreeMap<String,(u32,Instant)>,
    // Host-side routing observations, never additional prompt content.
    // Saved drafts are not equivalent to compiled or accepted modules.
    useful:BTreeMap<String,BlackchpokUsefulHistory>,
    // Adaptive concurrency is session-local performance policy, never
    // authorization or a replacement for the durable provider quota fence.
    capacity:Option<usize>,capacity_successes:usize,
}
impl ModelRecovery{
    fn remaining(&self,model:&str,now:Instant)->Option<(u64,u32)>{
        let &(streak,due)=self.models.get(model)?;
        (due>now).then(||((due-now).as_millis().try_into().unwrap_or(u64::MAX),streak))
    }
    fn failed(&mut self,model:&str,now:Instant)->(u64,u32){
        let streak=self.models.get(model).map_or(1,|(n,_)|n.saturating_add(1).min(16));
        let ms=(60_000u64<<((streak-1).min(5))).min(1_800_000);
        self.models.insert(model.to_owned(),(streak,now+Duration::from_millis(ms)));
        (ms,streak)
    }
    fn success(&mut self,model:&str){self.models.remove(model);}
    fn blackchpok_useful_outcome(&mut self,model:&str,cycle:u64,result:&Result<PublicStep,Failure>){
        let row=self.useful.entry(model.to_owned()).or_default();
        row.last_cycle=cycle;
        match result{
            Ok(PublicStep::Saved|PublicStep::PointSaved)=>row.saved=row.saved.saturating_add(1),
            Ok(PublicStep::RejectedCompleted)|Err(Failure::Rejected|Failure::HttpRejected(_)|Failure::Timeout)=>
                row.rejected=row.rejected.saturating_add(1),
            // Shared quotas, outages, storage, security and cancellation
            // are not evidence of a model's code generation quality.
            _=>(),
        }
    }
    fn blackchpok_useful_priority(&self,model:&str)->(bool,Option<u64>,u32,std::cmp::Reverse<u64>){
        let prior=self.useful.get(model);
        let (saved,rejected)=prior.map_or((0,0),|row|(u64::from(row.saved),u64::from(row.rejected)));
        let reliability=(saved+1)*1_000_000/(saved+rejected+2);
        // Recovery and exploration precede the smoothed draft yield.
        // Stable sorting keeps the existing rotation for identical ranks.
        (!self.models.contains_key(model),prior.map(|row|row.last_cycle),
            self.models.get(model).map_or(0,|(streak,_)|*streak),std::cmp::Reverse(reliability))
    }
    fn blackchpok_capacity(&self,ceiling:usize)->usize{
        self.capacity.unwrap_or(ceiling).min(ceiling)
    }
    fn blackchpok_capacity_feedback(&mut self,ceiling:usize,verified:usize,fenced:Option<Failure>){
        let capacity=self.blackchpok_capacity(ceiling);
        if capacity==0{return;}
        // Python migration_mesh: halve on quota, increase after useful
        // success. One reduction per completed provider cycle, never per
        // late response. A permanent hold is still owned by History.
        if matches!(fenced,Some(Failure::Quota|Failure::QuotaRetry(_))){
            self.capacity=Some((capacity/2).max(1));
            self.capacity_successes=0;
        }else if fenced.is_some(){
            self.capacity_successes=0;
        }else if verified>0{
            self.capacity_successes=self.capacity_successes.saturating_add(verified);
            if self.capacity_successes>=capacity{
                self.capacity=Some(capacity.saturating_add(1).min(ceiling));
                self.capacity_successes=0;
            }
        }
    }
}
fn model_failure(reason:Failure)->bool{matches!(reason,Failure::Rejected|Failure::HttpRejected(_))}
fn cooldown(health:Option<&Mutex<ModelRecovery>>,endpoint:&str,model:&str,emit:&(impl Fn(Event)+Sync))->Result<(),AuditError>{
    if let Some(health)=health{
        let (retry_ms,streak)=health.lock().map_err(|_|AuditError::Worker)?.failed(model,Instant::now());
        emit(Event::ModelCooldown{endpoint:endpoint.to_owned(),model:model.to_owned(),retry_ms,streak});
    }
    Ok(())
}
fn recovered(health:Option<&Mutex<ModelRecovery>>,model:&str)->Result<(),AuditError>{
    if let Some(health)=health{health.lock().map_err(|_|AuditError::Worker)?.success(model);}
    Ok(())
}
fn fence_for_cycle(reason:Failure,old:Option<Failure>,continuous:bool)->Option<Failure>{
    // A timed-out or 5xx request may still have consumed provider quota.
    // Python connection_recovery treats these as endpoint reconnect faults.
    // Preserve any stronger quota/auth/storage fence.
    if continuous&&matches!(reason,Failure::Timeout|Failure::HttpTemporary(_)){old.or(Some(reason))}
    else{reason.merge(old)}
}
pub(crate) fn blackchpok_route_audit_cycle(route:&Route,transport:&impl Transport,emit:&(impl Fn(Event)+Sync),
    stop:&(impl Fn()->bool+Sync),kind:ProbeKind,work:&impl PublicWork,public:bool,cycle:Option<u64>)->Result<Summary,AuditError>{
    route_audit_recovering(route,transport,emit,stop,kind,work,public,cycle,None)
}
pub(crate) fn blackchpok_route_audit_recovering(route:&Route,transport:&impl Transport,emit:&(impl Fn(Event)+Sync),
    stop:&(impl Fn()->bool+Sync),kind:ProbeKind,work:&impl PublicWork,public:bool,cycle:Option<u64>,health:Option<&Mutex<ModelRecovery>>)->Result<Summary,AuditError>{
    let endpoint=route.endpoint.url();
    let mut summary=Summary{endpoint:endpoint.clone(),eligible:0,attempted:0,verified:0,available:0,rejected:0,held:0,fenced:None};
    if stop()||(public&&!work.allowed(&route.endpoint)){emit(Event::Finished(summary.clone()));return Ok(summary);}
    let catalog=match transport.catalog(&route.endpoint).and_then(|raw|
        catalog_models(&raw,route.rule).map_err(|_|Failure::Rejected).and_then(|v|if v.is_empty(){Err(Failure::Rejected)}else{Ok(v)})){
        Ok(models)=>models,
        Err(Failure::CatalogStopped)=>{
            // No probe started. A paused catalog is not a rejection or quota event.
            emit(Event::Finished(summary.clone()));return Ok(summary);
        }
        Err(reason)=>{
            summary.fenced=Some(reason);
            emit(Event::Failed{endpoint,model:None,reason});
            emit(Event::Finished(summary.clone()));return Ok(summary);
        }
    };
    summary.eligible=catalog.len();
    emit(Event::Catalog{endpoint:endpoint.clone(),models:catalog.len()});
    let mut pool=Pool::default();let mut pending=VecDeque::new();
    if let Some(health)=health{
        let present:BTreeSet<_>=catalog.iter().map(String::as_str).collect();
        let mut health=health.lock().map_err(|_|AuditError::Worker)?;
        health.models.retain(|model,_|present.contains(model.as_str()));
        health.useful.retain(|model,_|present.contains(model.as_str()));
    }
    for model in catalog{
        emit(Event::CatalogModel{endpoint:endpoint.clone(),model:model.clone()});
        if let Some(health)=health{
            if let Some((retry_ms,streak))=health.lock().map_err(|_|AuditError::Worker)?.remaining(&model,Instant::now()){
                summary.held+=1;
                emit(Event::ModelCooldown{endpoint:endpoint.clone(),model,retry_ms,streak});
                continue;
            }
        }
        let key=ModelKey{endpoint:endpoint.clone(),model};
        pool.register(key.clone(),Lane::Cloud).map_err(|_|AuditError::InvalidManifest)?;
        pool.set_allowed(&key,true).map_err(|_|AuditError::InvalidManifest)?;
        pending.push_back((key,false));
    }
    // Rotate the first probe across persisted watch cycles. A fixed prefix
    // must not consume the provider quota forever. Admission is still fresh.
    let interleave=public&&kind==ProbeKind::Health&&cycle.is_some();
    // Only documented anonymous free routes with explicit public-work permission.
    let work_first=interleave&&(route_policy(route).is_some()||transport.configured_public_route(&route.endpoint))&&work.work_first(&route.endpoint);
    if interleave&&!pending.is_empty(){
        pending.rotate_left((cycle.unwrap_or_default()%pending.len() as u64) as usize);
    }
    if work_first{
        if let Some(health)=health{
            let health=health.lock().map_err(|_|AuditError::Worker)?;
            pending.make_contiguous().sort_by_key(|(key,_)|health.blackchpok_useful_priority(&key.model));
        }
    }
    let independent=model_clock(route);
    let shared=endpoint==KILO_FREE_BASE&&route.rule==CatalogRule::FreeSuffix;
    let session=Mutex::new(ModelRecovery::default());
    let clocks=health.unwrap_or(&session);
    // SM-11: only a model request may rotate on timeout. Catalog, auth,
    // 429 and service-level failures still use the endpoint recovery path.
    let transient_model=|reason:Failure|(independent||shared)&&matches!(reason,Failure::Timeout);
    let count=clocks.lock().map_err(|_|AuditError::Worker)?.blackchpok_capacity(route.parallel).min(pending.len());
    let start=Instant::now();
    let state=Mutex::new(State{pool,pending,next:start,summary});
    let wake=Condvar::new();
    let worker=||->Result<(),AuditError>{
        loop{
            let (key,lease)={
                let mut s=state.lock().map_err(|_|AuditError::Worker)?;
                loop{
                    if stop()||s.summary.fenced.is_some()||s.pending.is_empty()||(public&&!work.allowed(&route.endpoint)){return Ok(());}
                    let now=Instant::now();
                    if independent{
                        let mut clock=clocks.lock().map_err(|_|AuditError::Worker)?;
                        clock.next_request.retain(|_,due|*due>now);
                        let ready=s.pending.iter().position(|(key,_)|!clock.next_request.contains_key(&key.model));
                        drop(clock);
                        if let Some(index)=ready{s.pending.rotate_left(index);}
                        else{
                            let (guard,_)=wake.wait_timeout(s,Duration::from_millis(100)).map_err(|_|AuditError::Worker)?;
                            s=guard;continue;
                        }
                    }else if !shared&&now<s.next{
                        let delay=(s.next-now).min(Duration::from_millis(200));
                        let (guard,_)=wake.wait_timeout(s,delay).map_err(|_|AuditError::Worker)?;
                        s=guard;continue;
                    }
                    let (key,translate)=s.pending.pop_front().ok_or(AuditError::Worker)?;
                    // Kilo already reserves its shared clock at the actual
                    // network boundary. A second queue clock delayed even
                    // exhausted/cached jobs that never made a request.
                    if !independent&&!shared{
                        s.next=now.checked_add(Duration::from_millis(route.spacing_ms)).ok_or(AuditError::Worker)?;
                    }
                    let lease=if translate{None}else{
                        let lease=s.pool.reserve_probe(&key,millis(start),true).map_err(|_|AuditError::Worker)?;
                        if !work_first{s.summary.attempted+=1;emit(Event::Started{endpoint:endpoint.clone(),model:key.model.clone()});}Some(lease)
                    };
                    break (key,lease);
                }
            };
            // Reserve at the actual network boundary, not when preparing a
            // candidate. No queue/health lock is held while waiting or doing I/O.
            let permit=||{
                if !independent&&!shared{return Ok(());}
                let slot=if shared{""}else{key.model.as_str()};
                loop{
                    if stop()||(public&&!work.allowed(&route.endpoint))||state.lock().map_err(|_|Failure::Worker)?.summary.fenced.is_some(){
                        return Err(Failure::CatalogStopped);
                    }
                    let mut clock=clocks.lock().map_err(|_|Failure::Worker)?;
                    let now=Instant::now();
                    if let Some(due)=clock.next_request.get(slot).copied().filter(|due|*due>now){
                        drop(clock);thread::sleep((due-now).min(Duration::from_millis(100)));continue;
                    }
                    let due=now.checked_add(Duration::from_millis(route.spacing_ms)).ok_or(Failure::Worker)?;
                    clock.next_request.insert(slot.to_owned(),due);
                    return Ok(());
                }
            };
            let Some(lease)=lease else{
                use std::sync::atomic::{AtomicBool,Ordering};
                let called=AtomicBool::new(false);
                let observe=|event:Event|{
                    if matches!(&event,Event::RequestStarted{..}){called.store(true,Ordering::Relaxed);}
                    emit(event);
                };
                let metered=Metered{permit:&permit,inner:transport,emit:&observe,model:&key.model};
                let cancelled=||stop()||!work.allowed(&route.endpoint)||state.lock().map(|s|s.summary.fenced.is_some()).unwrap_or(true);
                let result=if work_first{work.useful_step(&route.endpoint,&key.model,&metered,&cancelled)}else{work.run_step(&route.endpoint,&key.model,&metered,&cancelled)};
                let mut s=state.lock().map_err(|_|AuditError::Worker)?;
                if work_first&&called.load(Ordering::Relaxed){
                    if let (Some(health),Some(cycle))=(health,cycle){
                        health.lock().map_err(|_|AuditError::Worker)?.blackchpok_useful_outcome(&key.model,cycle,&result);
                    }
                }
                // SM-11: a successful new useful request can restore the
                // previously reviewed slot, but never grant new route authority.
                if matches!(result,Ok(PublicStep::Saved|PublicStep::PointSaved))
                    &&called.load(Ordering::Relaxed)&&s.summary.fenced.is_none()&&!stop()&&work.allowed(&route.endpoint){
                    let admission=if work_first{Admission::PublicMigration}else{Admission::SyntheticOnly};
                    s.pool.probe(&key,admission,true,millis(start),0).map_err(|_|AuditError::Worker)?;
                }
                match result{
                    Ok(PublicStep::Saved)=>{
                        recovered(health,&key.model)?;
                        emit(Event::PublicSaved{endpoint:endpoint.clone(),model:key.model.clone()});
                        // Finite distinct source/model identities are
                        // consumed one at a time; no arbitrary task ceiling.
                        // Queue at the tail so other models get their turn.
                        s.pending.push_back((key,true));
                    },
                    Ok(PublicStep::PointSaved)=>{
                        recovered(health,&key.model)?;
                        emit(Event::PublicPointSaved{endpoint:endpoint.clone(),model:key.model.clone()});
                        s.pending.push_back((key,true));
                    },
                    Ok(PublicStep::Calibrated(score))=>{
                        emit(Event::PublicCalibrated{endpoint:endpoint.clone(),model:key.model.clone(),score});
                        // Calibration is not a translation. Give this model
                        // its first source turn before probing the next one.
                        if interleave{s.pending.push_front((key,true));}
                        else{s.pending.push_back((key,true));}
                    },
                    Ok(PublicStep::Exhausted)=>{
                        if work_first&&!called.load(Ordering::Relaxed)&&!stop()
                            &&work.allowed(&route.endpoint)&&s.summary.fenced.is_none(){
                            emit(Event::PublicExhausted{endpoint:endpoint.clone(),model:key.model});
                        }
                    },
                    Ok(PublicStep::RejectedCompleted)=>{
                        s.pool.probe(&key,Admission::Unknown,false,millis(start),u64::MAX).map_err(|_|AuditError::Worker)?;
                        emit(Event::PublicFailed{endpoint:endpoint.clone(),model:key.model.clone(),reason:Failure::Rejected});
                        // The exact request already has an immutable intent.
                        // The next turn observes provider spacing and may
                        // only choose another source identity.
                        if health.is_some(){cooldown(health,&endpoint,&key.model,emit)?;}
                        else{s.pending.push_back((key,true));}
                    },
                    Err(reason)=>{
                        s.pool.probe(&key,Admission::Unknown,false,millis(start),u64::MAX).map_err(|_|AuditError::Worker)?;
                        s.summary.fenced=fence_for_cycle(reason,s.summary.fenced,health.is_some()&&!transient_model(reason));
                        if s.summary.fenced.is_some(){wake.notify_all();}
                        emit(Event::PublicFailed{endpoint:endpoint.clone(),model:key.model.clone(),reason});
                        if model_failure(reason)||transient_model(reason){cooldown(health,&endpoint,&key.model,emit)?;}
                    }
                }
                continue;
            };
            let began=Instant::now();
            if work_first{
                use std::sync::atomic::{AtomicBool,Ordering};
                let called=AtomicBool::new(false);
                let observe=|event:Event|{
                    if matches!(&event,Event::RequestStarted{..}){called.store(true,Ordering::Relaxed);}
                    emit(event);
                };
                let metered=Metered{permit:&permit,inner:transport,emit:&observe,model:&key.model};
                let cancelled=||stop()||!work.allowed(&route.endpoint)||state.lock().map(|s|s.summary.fenced.is_some()).unwrap_or(true);
                let result=work.useful_step(&route.endpoint,&key.model,&metered,&cancelled);
                let elapsed=millis(began);
                let called=called.load(Ordering::Relaxed);
                let mut s=state.lock().map_err(|_|AuditError::Worker)?;
                if called{
                    s.summary.attempted+=1;
                    if let (Some(health),Some(cycle))=(health,cycle){
                        health.lock().map_err(|_|AuditError::Worker)?.blackchpok_useful_outcome(&key.model,cycle,&result);
                    }
                }
                match result{
                    Ok(step @ (PublicStep::Saved|PublicStep::PointSaved)) if called=>{
                        if s.summary.fenced.is_none()&&!stop()&&work.allowed(&route.endpoint){
                            s.pool.finish_probe(&lease,Admission::PublicMigration,true,millis(start),0).map_err(|_|AuditError::Worker)?;
                            s.summary.verified+=1;
                            recovered(health,&key.model)?;
                            emit(Event::Verified{endpoint:endpoint.clone(),model:key.model.clone(),latency_ms:elapsed});
                            s.pending.push_back((key.clone(),true));
                        }else{
                            s.pool.finish_probe(&lease,Admission::Unknown,false,millis(start),u64::MAX).map_err(|_|AuditError::Worker)?;
                            s.summary.held+=1;
                        }
                        emit(if step==PublicStep::Saved{Event::PublicSaved{endpoint:endpoint.clone(),model:key.model}}
                            else{Event::PublicPointSaved{endpoint:endpoint.clone(),model:key.model}});
                    },
                    Ok(PublicStep::Exhausted)=>{
                        s.pool.finish_probe(&lease,Admission::Unknown,false,millis(start),u64::MAX).map_err(|_|AuditError::Worker)?;
                        s.summary.held+=1;
                        if !called&&!stop()&&work.allowed(&route.endpoint)&&s.summary.fenced.is_none(){
                            emit(Event::PublicExhausted{endpoint:endpoint.clone(),model:key.model});
                        }else{
                            emit(Event::Held{endpoint:endpoint.clone(),model:key.model});
                        }
                    },
                    other=>{
                        let reason=match other{Err(reason)=>reason,Ok(PublicStep::Saved|PublicStep::PointSaved)=>Failure::Worker,_=>Failure::Rejected};
                        s.summary.fenced=fence_for_cycle(reason,s.summary.fenced,health.is_some()&&!transient_model(reason));
                        if s.summary.fenced.is_some(){wake.notify_all();}
                        s.pool.finish_probe(&lease,Admission::Unknown,false,millis(start),u64::MAX).map_err(|_|AuditError::Worker)?;
                        if called{s.summary.rejected+=1;}else{s.summary.held+=1;}
                        emit(Event::Failed{endpoint:endpoint.clone(),model:Some(key.model.clone()),reason});
                        if called&&(model_failure(reason)||transient_model(reason)){cooldown(health,&endpoint,&key.model,emit)?;}
                    }
                }
                continue;
            }
            let metered=Metered{permit:&permit,inner:transport,emit,model:&key.model};
            let payload=match kind{ProbeKind::Health=>synthetic_probe_payload(&key.model),ProbeKind::Knowledge=>knowledge_probe_payload(&key.model)};
            let result=payload.map_err(|_|Failure::Rejected)
                .and_then(|body|metered.probe(&route.endpoint,&body))
                .and_then(|raw|match kind{
                    ProbeKind::Health=>verify_synthetic_reply(&raw,&key.model),
                    ProbeKind::Knowledge=>score_knowledge_reply(&raw,&key.model).and_then(|score|{
                        emit(Event::KnowledgeScore{endpoint:endpoint.clone(),model:key.model.clone(),passed:score.passed,total:score.total,missed:score.missed,latency_ms:millis(began)});
                        if score.all_passed(){Ok(())}else{Err(crate::native_migration::Error::InvalidResponse)}
                    }),
                }.map_err(|_|Failure::Rejected));
            let elapsed=millis(began);
            let mut s=state.lock().map_err(|_|AuditError::Worker)?;
            // A simultaneous late success is still a real response, but it
            // cannot undo a provider-wide quota/authorization fence.
            if let Err(reason)=result{
                s.summary.fenced=fence_for_cycle(reason,s.summary.fenced,health.is_some()&&!transient_model(reason));
                if s.summary.fenced.is_some(){wake.notify_all();}
                s.summary.rejected+=1;
                s.pool.finish_probe(&lease,Admission::Unknown,false,millis(start),u64::MAX)
                    .map_err(|_|AuditError::Worker)?;
                emit(Event::Failed{endpoint:endpoint.clone(),model:Some(key.model.clone()),reason});
                if model_failure(reason)||transient_model(reason){cooldown(health,&endpoint,&key.model,emit)?;}
            }else if s.summary.fenced.is_some(){
                s.summary.held+=1;
                s.pool.finish_probe(&lease,Admission::Unknown,false,millis(start),u64::MAX)
                    .map_err(|_|AuditError::Worker)?;
                emit(Event::Held{endpoint:endpoint.clone(),model:key.model});
            }else{
                s.pool.finish_probe(&lease,Admission::SyntheticOnly,true,millis(start),0)
                    .map_err(|_|AuditError::Worker)?;
                s.summary.verified+=1;
                recovered(health,&key.model)?;
                emit(Event::Verified{endpoint:endpoint.clone(),model:key.model.clone(),latency_ms:elapsed});
                if interleave{s.pending.push_front((key,true));}
                else if public&&kind==ProbeKind::Health{s.pending.push_back((key,true));}
            }
        }
    };
    thread::scope(|scope|->Result<(),AuditError>{
        let mut workers=Vec::new();
        // Actual OS resources are the final bound. If spawning fails, the
        // already started workers drain the queue, not drop unstarted models.
        for _ in 0..count{
            match thread::Builder::new().spawn_scoped(scope,&worker){
                Ok(handle)=>workers.push(handle),
                Err(_)=>break,
            }
        }
        if count!=0&&workers.is_empty(){return Err(AuditError::Worker);}
        for handle in workers{handle.join().map_err(|_|AuditError::Worker)??;}
        Ok(())
    })?;
    let mut s=state.into_inner().map_err(|_|AuditError::Worker)?;
    while let Some((key,translate))=s.pending.pop_front(){
        if translate{continue;}
        s.summary.held+=1;
        emit(Event::Held{endpoint:endpoint.clone(),model:key.model});
    }
    // SM-11: historical successful probes stay in verified; later public
    // failure revokes only the affected slot, while endpoint fences win.
    s.summary.available=if s.summary.fenced.is_none()&&!stop()&&(!public||work.allowed(&route.endpoint)){
        s.pool.available_count()
    }else{0};
    // Adapt only after all outstanding requests have returned, keeping
    // the strongest provider fence and the exact configured upper bound.
    // Only work-first verified admissions represent saved useful results.
    if work_first{
        clocks.lock().map_err(|_|AuditError::Worker)?.blackchpok_capacity_feedback(
            route.parallel,s.summary.verified,s.summary.fenced);
    }
    emit(Event::Finished(s.summary.clone()));
    Ok(s.summary)
}
/// All endpoints get independent catalog and probe workers. The event sink
/// is called from worker threads; it must be fast, thread-safe and must not
/// re-enter this audit. A slow sibling route never gates a fast reply.
pub fn blackchpok_audit(routes:&[Route],transport:&impl Transport,emit:impl Fn(Event)+Sync)
    ->Result<Vec<Summary>,AuditError>
{
    let mut hosts=BTreeSet::new();
    for route in routes{
        if route.parallel==0||route.spacing_ms>86_400_000||route.endpoint.horde(){return Err(AuditError::InvalidManifest);}
        if !hosts.insert(route.endpoint.host()){return Err(AuditError::DuplicateHost);}
    }
    if routes.is_empty(){return Err(AuditError::InvalidManifest);}
    thread::scope(|scope|{
        let mut workers=Vec::new();let mut spawn_failed=false;
        for route in routes{
            let sink=&emit;
            match thread::Builder::new().spawn_scoped(scope,move||route_audit(route,transport,sink)){
                Ok(worker)=>workers.push(worker),
                Err(_)=>{spawn_failed=true;break;}
            }
        }
        let mut out=Vec::new();
        for worker in workers{out.push(worker.join().map_err(|_|AuditError::Worker)??);}
        if spawn_failed{return Err(AuditError::Worker);}
        Ok(out)
    })
}
#[cfg(test)]
mod tests{
    use super::*;
    use std::sync::{atomic::{AtomicUsize,Ordering},mpsc};
    fn routes()->Vec<Route>{parse_manifest(b"https://a.example.org/v1\tanonymous\t2\t0\nhttps://b.example.org/v1\tanonymous\t1\t0\n").unwrap()}
    struct Fixture { count:AtomicUsize, quota:bool }
    impl Transport for Fixture{
        fn catalog(&self,_:&Endpoint)->Result<Vec<u8>,Failure>{Ok(br#"{"data":[{"id":"fast"},{"id":"slow"},{"id":"fast"},{"id":"other"}]}"#.to_vec())}
        fn probe(&self,_:&Endpoint,body:&str)->Result<Vec<u8>,Failure>{
            self.count.fetch_add(1,Ordering::SeqCst);
            if self.quota{return Err(Failure::Quota);}
            let model=body.split('"').nth(3).unwrap();
            Ok(format!(r#"{{"model":"{model}","choices":[{{"finish_reason":"stop","message":{{"content":"CHPOK_OK"}}}}]}}"#).into_bytes())
        }
    }
    #[test]
    fn migration_generation_has_time_beyond_health_check(){
        assert_eq!(request_timeout_seconds(None),25);
        assert_eq!(request_timeout_seconds(Some(r#"{"max_tokens":128}"#)),25);
        assert_eq!(request_timeout_seconds(Some(r#"{"max_tokens":4096}"#)),75);
    }
    #[test]
    fn owner_credential_encoding_and_curated_directory_are_bounded(){
        for data in [b"a".as_slice(),b"ab",b"abc",b"\0\xff\x01\x02"]{
            assert_eq!(blackchpok_strict_base64(&blackchpok_encode_base64(data)).as_deref(),Some(data));
        }
        let raw=b"`https://api.groq.com/openai/v1` https://api.groq.com/openai/v1 https://example.org https://example.org/v1?key=secret http://other.example/v1 https://user@other.example/v1";
        let hints=directory_candidates("raw.githubusercontent.com",raw).unwrap();
        assert_eq!(hints,vec!["https://api.groq.com/openai/v1".to_owned()]);
        assert_eq!(free_access(&Endpoint::parse(&hints[0]).unwrap()),FreeAccess::KeyRequired);
        assert!(directory_candidates("raw.githubusercontent.com",&[0xff]).is_err());
    }
    #[test]
    fn blackchpok_base64_length_and_decoder_share_canonical_contract(){
        for (encoded,len) in [("YQ==",1),("YWI=",2),("YWJj",3),("AAH//w==",4)]{
            assert_eq!(blackchpok_base64_decoded_len(encoded),Some(len));
            assert_eq!(blackchpok_strict_base64(encoded).map(|v|v.len()),Some(len));
        }
        for invalid in ["","YQ=","YR==","YWJ=","YQ=A","YQ==AAAA","YQ==\n","!!!!"]{
            assert_eq!(blackchpok_base64_decoded_len(invalid),None);
            assert!(blackchpok_strict_base64(invalid).is_none());
        }
    }
    #[test]
    fn gemini_reference_config_catalog_and_wire(){
        use crate::native_migration::{decode_json,verify_synthetic_reply,synthetic_probe_payload,Json};
        let key="fixture_key.segment-2";
        let hash=crate::native_migration_compiler::sha256(format!("gemini-free-migration:{key}").as_bytes());
        let raw=format!(r#"{{"cloud":{{"provider":"gemini","api_key_enc":"dpapi:v1:YQ==","gemini_free_key":"{hash}"}}}}"#);
        let c=GeminiConfig::parse(raw.as_bytes()).unwrap();
        assert_eq!(c.ciphertext(),b"a");assert!(c.confirms(key));assert!(!c.confirms("other"));
        assert!(GeminiConfig::parse(raw.replace("dpapi:v1:YQ==","plaintext").as_bytes()).is_err());
        assert!(GeminiConfig::parse(raw.replace("YQ==","YR==").as_bytes()).is_err());
        assert!(GeminiConfig::parse(raw.replace("gemini\"","other\"").as_bytes()).is_err());
        let (models,next)=gemini_catalog_page(br#"{"models":[{"name":"models/gemini-3.8-flash","supportedGenerationMethods":["generateContent"]},{"name":"models/paid","supportedGenerationMethods":["generateContent"]},{"name":"models/gemini-3.5-flash-lite","supportedGenerationMethods":["embedContent"]}],"nextPageToken":"a&b"}"#).unwrap();
        assert_eq!(models,["gemini-3.8-flash"]);assert_eq!(next.as_deref(),Some("a%26b"));
        let model=models[0].as_str();
        let (id,body)=gemini_payload(&synthetic_probe_payload(model).unwrap()).unwrap();
        assert_eq!(id,model);assert!(decode_json(body.as_bytes()).is_ok());
        assert!(!body.contains("responseMimeType"));
        let payload=gemini_payload(r#"{"model":"gemini-3.8-flash","messages":[{"role":"system","content":"rule"},{"role":"user","content":"Return only JSON {\"base_sha256\":\"fixture\"}"}],"max_tokens":4096,"stream":false}"#).unwrap().1;
        let envelope=decode_json(payload.as_bytes()).unwrap();
        assert_eq!(envelope.field("generationConfig").unwrap().field("responseMimeType").and_then(Json::text),Some("application/json"));
        let reply=br#"{"modelVersion":"gemini-3.8-flash","candidates":[{"finishReason":"STOP","content":{"parts":[{"thought":true,"text":"ignore"},{"text":"CHPOK_OK"}]}}],"usageMetadata":{"promptTokenCount":5,"candidatesTokenCount":2}}"#;
        let normalized=gemini_reply(reply,model).unwrap();
        assert!(verify_synthetic_reply(&normalized,model).is_ok());assert_eq!(measured_usage(&normalized,model),Some((5,2)));
        let oversized=br#"{"modelVersion":"gemini-3.8-flash","candidates":[{"finishReason":"STOP","content":{"parts":[{"text":"CHPOK_OK"}]}}],"usageMetadata":{"promptTokenCount":5,"candidatesTokenCount":10000001}}"#;
        let normalized=gemini_reply(oversized,model).unwrap();
        assert!(verify_synthetic_reply(&normalized,model).is_ok());
        assert_eq!(measured_usage(&normalized,model),None);
        for bad in [br#"{"candidates":[{"finishReason":"MAX_TOKENS"}]}"#.as_slice(),br#"{"candidates":[{"finishReason":"STOP","content":{"parts":[{"functionCall":{},"text":"CHPOK_OK"}]}}]}"#.as_slice(),br#"{"modelVersion":"paid","candidates":[]}"#.as_slice()]{assert!(gemini_reply(bad,model).is_err());}
        let endpoint=Endpoint::parse(GEMINI_BASE).unwrap();
        assert_eq!(free_access(&endpoint),FreeAccess::KeyRequired);
        assert!(free_rule(&endpoint).is_none());
        assert!(route_policy(&Route{endpoint,rule:CatalogRule::AnonymousSynthetic,parallel:1,spacing_ms:60000}).is_none());
        assert!(Endpoint::parse("https://other.example/v1beta").is_err());
    }
    #[test]
    fn blackchpok_adaptive_capacity_respects_quota_and_configured_ceiling(){
        let mut h=ModelRecovery::default();
        assert_eq!(h.blackchpok_capacity(6),6);
        h.blackchpok_capacity_feedback(6,5,Some(Failure::QuotaRetry(120_000)));
        assert_eq!(h.blackchpok_capacity(6),3);
        h.blackchpok_capacity_feedback(6,2,None);
        assert_eq!(h.blackchpok_capacity(6),3);
        h.blackchpok_capacity_feedback(6,1,None);
        assert_eq!(h.blackchpok_capacity(6),4);
        h.blackchpok_capacity_feedback(6,99,Some(Failure::Authorization));
        assert_eq!(h.blackchpok_capacity(6),4);
        h.blackchpok_capacity_feedback(6,4,None);
        assert_eq!(h.blackchpok_capacity(6),5);
        h.blackchpok_capacity_feedback(6,99,None);
        assert_eq!(h.blackchpok_capacity(6),6);
        h.blackchpok_capacity_feedback(6,99,None);
        assert_eq!(h.blackchpok_capacity(6),6);
        assert_eq!(h.blackchpok_capacity(1),1);
        h.blackchpok_capacity_feedback(1,0,Some(Failure::Quota));
        assert_eq!(h.blackchpok_capacity(1),1);
    }
    #[test]
    fn blackchpok_kilo_exhausted_tasks_do_not_reserve_network_spacing(){
        struct T(Mutex<Vec<String>>);
        impl Transport for T{
            fn catalog(&self,_:&Endpoint)->Result<Vec<u8>,Failure>{
                Ok(br#"{"data":[{"id":"a:free"},{"id":"b:free"},{"id":"c:free"}]}"#.to_vec())
            }
            fn probe(&self,_:&Endpoint,model:&str)->Result<Vec<u8>,Failure>{
                self.0.lock().unwrap().push(model.into());Ok(vec![])
            }
        }
        struct W(Mutex<BTreeSet<String>>);
        impl PublicWork for W{
            fn allowed(&self,_:&Endpoint)->bool{true}
            fn work_first(&self,_:&Endpoint)->bool{true}
            fn run(&self,e:&Endpoint,m:&str,t:&impl Transport,_:&(impl Fn()->bool+Sync))->Result<bool,Failure>{
                if m!="c:free"||!self.0.lock().unwrap().insert(m.to_owned()){return Ok(false);}
                t.probe(e,m)?;Ok(true)
            }
        }
        let r=parse_manifest(format!("{KILO_FREE_BASE}\tsuffix\t1\t31000\n").as_bytes()).unwrap().remove(0);
        let t=T(Mutex::new(vec![]));let h=Mutex::new(ModelRecovery::default());
        let start=Instant::now();
        let events=Mutex::new(Vec::new());
        let out=route_audit_recovering(&r,&t,&|event|events.lock().unwrap().push(event),&||start.elapsed()>Duration::from_secs(2),
            ProbeKind::Health,&W(Mutex::new(BTreeSet::new())),true,Some(0),Some(&h)).unwrap();
        assert_eq!((out.attempted,out.verified),(1,1));
        let exhausted=events.into_inner().unwrap().into_iter().filter_map(|event|match event{
            Event::PublicExhausted{model,..}=>Some(model),_=>None
        }).collect::<BTreeSet<_>>();
        assert_eq!(exhausted,["a:free".to_owned(),"b:free".to_owned(),"c:free".to_owned()].into_iter().collect());
        assert_eq!(t.0.into_inner().unwrap(),["c:free"]);
        assert!(start.elapsed()<Duration::from_secs(2));
    }
    #[test]
    fn kilo_timeout_rotates_public_work_and_keeps_the_shared_clock(){
        let mut route=parse_manifest(&automatic_free_manifest(None).unwrap()).unwrap().remove(1);
        let normal=route_policy(&route).unwrap();
        assert_eq!(normal.spacing_ms,31000);
        assert!(!model_clock(&normal));
        route.spacing_ms=30; // deterministic local transport only
        struct Test(Mutex<Vec<(String,Instant)>>);
        impl Transport for Test{
            fn catalog(&self,_:&Endpoint)->Result<Vec<u8>,Failure>{
                Ok(br#"{"data":[{"id":"a:free"},{"id":"b:free"},{"id":"c:free"}]}"#.to_vec())
            }
            fn probe(&self,_:&Endpoint,model:&str)->Result<Vec<u8>,Failure>{
                self.0.lock().unwrap().push((model.into(),Instant::now()));
                if model=="a:free"{thread::sleep(Duration::from_millis(180));Err(Failure::Timeout)}
                else{Ok(vec![])}
            }
        }
        struct Public(Mutex<BTreeSet<String>>);
        impl PublicWork for Public{
            fn allowed(&self,_:&Endpoint)->bool{true}
            fn work_first(&self,_:&Endpoint)->bool{true}
            fn run(&self,e:&Endpoint,model:&str,t:&impl Transport,_:&(impl Fn()->bool+Sync))->Result<bool,Failure>{
                if !self.0.lock().unwrap().insert(model.to_owned()){return Ok(false);}
                t.probe(e,model)?;Ok(true)
            }
        }
        let health=Mutex::new(ModelRecovery::default());
        let t=Test(Mutex::new(vec![]));let start=Instant::now();
        let out=route_audit_recovering(&route,&t,&|_|{},&||start.elapsed()>Duration::from_secs(3),ProbeKind::Health,
            &Public(Mutex::new(BTreeSet::new())),true,Some(0),Some(&health)).unwrap();
        assert_eq!((out.verified,out.fenced),(2,None));
        assert!(health.lock().unwrap().remaining("a:free",Instant::now()).is_some());
        let calls=t.0.lock().unwrap();
        assert_eq!(calls.len(),3);
        assert!(calls.windows(2).all(|w|w[1].1.duration_since(w[0].1)>=Duration::from_millis(29)));
        assert!(calls[1].1.duration_since(calls[0].1)<Duration::from_millis(180));
    }
    #[test]
    fn ovh_distinct_models_overlap_without_sharing_a_request_clock(){
        let legacy=b"https://oai.endpoints.kepler.ai.cloud.ovh.net/v1\tanonymous\t1\t31000\nhttps://ai-gateway.kilo.ai/api/v1\tsuffix\t1\t31000\n";
        let r=parse_manifest(&automatic_free_manifest(Some(legacy)).unwrap()).unwrap();
        let route=route_policy(&r[0]).unwrap();
        assert!(route.parallel>=2);
        assert_eq!(route.spacing_ms,31000);
        assert_eq!(route_policy(&r[1]).unwrap().parallel,3);
        struct Concurrent(AtomicUsize,AtomicUsize);
        impl Transport for Concurrent{
            fn catalog(&self,e:&Endpoint)->Result<Vec<u8>,Failure>{
                Fixture{count:AtomicUsize::new(0),quota:false}.catalog(e)
            }
            fn probe(&self,e:&Endpoint,body:&str)->Result<Vec<u8>,Failure>{
                let n=self.0.fetch_add(1,Ordering::SeqCst)+1;
                self.1.fetch_max(n,Ordering::SeqCst);
                let start=Instant::now();
                while self.1.load(Ordering::SeqCst)<2&&start.elapsed()<Duration::from_secs(2){
                    thread::sleep(Duration::from_millis(2));
                }
                self.0.fetch_sub(1,Ordering::SeqCst);
                if body.contains("\"slow\""){return Err(Failure::Timeout);}
                Fixture{count:AtomicUsize::new(0),quota:false}.probe(e,body)
            }
        }
        let transport=Concurrent(AtomicUsize::new(0),AtomicUsize::new(0));
        let health=Mutex::new(ModelRecovery::default());
        let begin=Instant::now();
        let result=route_audit_recovering(&route,&transport,&|_|{},&||begin.elapsed()>Duration::from_secs(4),
            ProbeKind::Health,&NoWork,false,Some(0),Some(&health)).unwrap();
        assert!(transport.1.load(Ordering::SeqCst)>=2);
        assert_eq!((result.verified,result.fenced),(2,None));
        assert!(health.lock().unwrap().remaining("slow",Instant::now()).is_some());
        let before=Instant::now();
        let second=route_audit_recovering(&route,&transport,&|_|{},&||before.elapsed()>Duration::from_millis(120),
            ProbeKind::Health,&NoWork,false,Some(1),Some(&health)).unwrap();
        assert_eq!(second.attempted,0,"same model cannot restart before its window");
        assert!(before.elapsed()<Duration::from_secs(2));
    }
    #[test]
    fn strict_free_manifest_excludes_key_paid_unknown_and_clamps_quota(){
        let raw=DISCOVERY_SEEDS.iter().map(|e|format!("{e}\tanonymous\t999\t0\n")).collect::<String>();
        let routes=parse_manifest(raw.as_bytes()).unwrap();
        assert_eq!(routes.iter().filter_map(route_policy).count(),1);
        assert_eq!(free_access(&routes[2].endpoint),FreeAccess::KeyRequired);
        assert_eq!(free_access(&routes[7].endpoint),FreeAccess::Paid);
        let merged=parse_manifest(&automatic_free_manifest(Some(raw.as_bytes())).unwrap()).unwrap();
        assert_eq!(merged.len(),2);
        assert!(merged.iter().all(|r|r.parallel==if model_clock(r){model_workers()}else{3}
            &&r.spacing_ms>=31000&&route_policy(r).is_some()));
        for base in ["https://example.org/v1","https://ai-gateway.kilo.ai/v1","https://oai.endpoints.kepler.ai.cloud.ovh.net.example.org/v1",KILO_FREE_BASE]{
            let row=format!("{base}\tanonymous\t1\t0\n");
            assert!(route_policy(&parse_manifest(row.as_bytes()).unwrap()[0]).is_none());
        }
        let stricter=format!("{KILO_FREE_BASE}\tsuffix\t1\t90000\n");
        let merged=parse_manifest(&automatic_free_manifest(Some(stricter.as_bytes())).unwrap()).unwrap();
        let strict=merged.iter().find(|r|r.endpoint.url()==KILO_FREE_BASE).unwrap();
        assert_eq!((strict.parallel,strict.spacing_ms),(1,90000));
    }
    #[test]
    fn documented_route_roles_require_opt_in_and_live_proof(){
        assert_eq!(DISCOVERY_SEEDS.iter().map(|v|Endpoint::parse(v).unwrap().url()).collect::<BTreeSet<_>>().len(),8);
        assert!(documented_route_manifest(false,false).is_none());
        assert!(documented_route_manifest(true,true).is_none());
        let mut r=parse_manifest(documented_route_manifest(true,false).unwrap()).unwrap();
        assert_eq!(r.len(),2);assert_eq!(r[0].endpoint.url(),DISCOVERY_SEEDS[5]);
        r.truncate(1);
        assert_eq!((r[0].parallel,r[0].spacing_ms),(1,31000));
        r[0].spacing_ms=0; // fixture only
        let good=Fixture{count:AtomicUsize::new(0),quota:false};
        assert_eq!(audit(&r,&good,|_|{}).unwrap()[0].verified,3);
        let bad=Fixture{count:AtomicUsize::new(0),quota:true};
        let result=audit(&r,&bad,|_|{}).unwrap();
        assert_eq!(result[0].available,0);assert_eq!(result[0].fenced,Some(Failure::Quota));
    }
    #[test]
    fn blackchpok_search_roles_find_explicit_hints_without_granting_inference(){
        let raw=br#"{"items":[{"private":false,"full_name":"owner/project","homepage":"https://api.example.org/v1/models","description":"Use https://other.example.org/openai/v1/chat/completions."},{"private":false,"full_name":"owner/project","homepage":"https://api.example.org/v1"},{"private":true,"full_name":"private/project","homepage":"https://private.example.org/v1"},{"private":false,"full_name":"../project","homepage":"https://unsafe.example.org/v1"},{"private":false,"full_name":"owner/../project","homepage":"https://unsafe.example.org/v1"}]}"#;
        let out=blackchpok_github_search_hints(raw).unwrap();
        assert_eq!(out.repositories,vec!["owner/project"]);
        assert_eq!(out.endpoints.into_iter().collect::<Vec<_>>(),vec!["https://api.example.org/v1","https://other.example.org/openai/v1"]);
        assert!(blackchpok_github_search_hints(br#"{"message":"API rate limit exceeded"}"#).is_err());
        let html=br#"<a href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fapi.example.org%2Fv1%2Fmodels&amp;rut=abc" class="result__a other">API</a>
<a class='result__a' href='https://other.example.org/api/v1/chat/completions'>API</a>
<a class="result__a" href="https://user:secret@example.org/v1">credential</a>
<a class="result__a" href="https://api.example.org/v1?key=secret">query</a>
<a class="result__a" href="https://docs.example.org/">not an endpoint</a>
<a class="result__a" href="/l/?uddg=%GG">invalid encoding</a>
<a class="unrelated" href="https://not-a-result.example.org/v1">ignore</a>"#;
        let hints=blackchpok_web_search_hints(html).unwrap();
        assert_eq!(hints,vec!["https://api.example.org/v1","https://other.example.org/api/v1"]);
        for hint in hints{
            let endpoint=Endpoint::parse(&hint).unwrap();
            assert!(free_rule(&endpoint).is_none());
        }
        assert!(blackchpok_web_search_hints(b"<html>challenge</html>").is_err());
        assert_eq!(blackchpok_readme_hints(b"URL: https://api.example.org/v1/models. Never https://api.example.org/v1?key=secret").unwrap(),vec!["https://api.example.org/v1"]);
        assert!(blackchpok_readme_hints(&vec![b'x';131073]).is_err());
    }
    #[test]
    fn directory_role_rehearsal_deduplicates_and_never_admits(){
        let raw=br#"{"providers":[{"status":"verified","noCardRequired":true,"openaiCompatible":true,"baseUrl":"https://example.org/v1/models","apiKey":"ignore"},{"status":"verified","noCardRequired":true,"openaiCompatible":true,"baseUrl":"https://example.org/v1"},{"status":"verified","noCardRequired":false,"openaiCompatible":true,"baseUrl":"https://paid.example.org/v1"},{"status":"verified","noCardRequired":true,"openaiCompatible":true,"baseUrl":"http://unsafe.example.org/v1"}]}"#;
        let found=directory_candidates("llms.free",raw).unwrap();
        assert_eq!(found,vec!["https://example.org/v1"]);
        let raw=br#"{"providers":[{"status":"active","channel":"api","card_required":false,"access_method":"anonymous","base_url":"https://other.example.org/api/v1"},{"status":"active","channel":"api","card_required":false,"access_method":"login","base_url":"https://login.example.org/v1"}]}"#;
        assert_eq!(directory_candidates("freeinference.dev",raw).unwrap(),vec!["https://other.example.org/api/v1"]);
        assert!(directory_candidates("unknown",raw).is_err());
        assert!(directory_candidates("llms.free",b"invalid").is_err());
        assert!(parse_manifest(found.join("\n").as_bytes()).is_err());
    }
    #[test]
    fn candidate_registry_and_explicit_manifest_do_not_invent_permissions(){
        let c=reference_candidates().unwrap();
        assert!(!c.is_empty());assert!(c.iter().all(|v|v.endpoint.starts_with("https://")));
        let root=std::env::temp_dir().join(format!("bc-reviewed-routes-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&root).unwrap();
        let missing_quota=format!("{}\t{}\t\t",c[0].endpoint,c[0].rule);
        assert!(create_reviewed_manifest(&root,missing_quota.as_bytes()).is_err());
        assert_eq!(std::fs::read_dir(&root).unwrap().count(),0);
        let raw=b"https://example.org/v1\tanonymous\t2\t1000\n";
        let path=create_reviewed_manifest(&root,raw).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(),raw);
        let other=create_reviewed_manifest(&root,b"https://other.example.org/v1\tanonymous\t1\t0\n").unwrap();
        assert_ne!(path,other);assert_eq!(std::fs::read(&path).unwrap(),raw);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn usage_is_provider_reported_and_bound_to_model(){
        assert_eq!(measured_usage(br#"{"model":"a","usage":{"prompt_tokens":12,"completion_tokens":3}}"#,"a"),Some((12,3)));
        assert_eq!(measured_usage(br#"{"model":"a","usage":{"prompt_tokens":12,"completion_tokens":3}}"#,"b"),None);
        assert_eq!(measured_usage(br#"{"model":"a"}"#,"a"),None);
        assert_eq!(measured_usage(br#"{"model":"a","usage":{"prompt_tokens":-1,"completion_tokens":3}}"#,"a"),None);
        assert_eq!(measured_usage(br#"{"model":"a","usage":{"prompt_tokens":0,"completion_tokens":0}}"#,"a"),Some((0,0)));
        assert_eq!(measured_usage(br#"{"model":"a","usage":{"prompt_tokens":10000000,"completion_tokens":10000000}}"#,"a"),Some((10_000_000,10_000_000)));
        for invalid in [
            br#"{"model":"a","usage":{"prompt_tokens":10000001,"completion_tokens":3}}"#.as_slice(),
            br#"{"model":"a","usage":{"prompt_tokens":12,"completion_tokens":10000001}}"#.as_slice(),
            br#"{"model":"a","usage":{"prompt_tokens":18446744073709551615,"completion_tokens":3}}"#.as_slice(),
            br#"{"model":"a","usage":{"prompt_tokens":true,"completion_tokens":3}}"#.as_slice(),
            br#"{"model":"a","usage":{"prompt_tokens":1.5,"completion_tokens":3}}"#.as_slice(),
            br#"{"model":"a","usage":{"prompt_tokens":"12","completion_tokens":3}}"#.as_slice(),
            br#"{"model":"a","usage":{"prompt_tokens":null,"completion_tokens":3}}"#.as_slice(),
            br#"{"model":"a","usage":{"prompt_tokens":12}}"#.as_slice(),
        ]{assert_eq!(measured_usage(invalid,"a"),None);}
        let f=Fixture{count:AtomicUsize::new(0),quota:false};
        let events=Mutex::new(vec![]);
        audit(&routes(),&f,|e|events.lock().unwrap().push(e)).unwrap();
        let events=events.into_inner().unwrap();
        assert_eq!(events.iter().filter(|e|matches!(e,Event::RequestMeasured{usage:None,..})).count(),6);
        assert_eq!(events.iter().filter(|e|matches!(e,Event::CatalogModel{..})).count(),6);
    }
    #[test]
    fn every_unique_model_runs_and_manifest_rejects_ambiguous_quota_groups(){
        let f=Fixture{count:AtomicUsize::new(0),quota:false};
        let out=audit(&routes(),&f,|_|{}).unwrap();
        assert_eq!(f.count.load(Ordering::SeqCst),6);
        assert!(out.iter().all(|s|s.eligible==3&&s.verified==3&&s.held==0));
        assert_eq!(parse_manifest(b"https://a.example.org/v1\tanonymous\t1\t0\nhttps://A.example.org/api/v1\tanonymous\t1\t0\n"),Err(AuditError::DuplicateHost));
        assert!(parse_manifest(b"https://a.example.org/v1\tanonymous\t0\t0").is_err());
    }
    #[test]
    fn timeout_is_model_local_and_endpoint_fence_revokes_readiness(){
        struct Mixed{calls:AtomicUsize,late_quota:bool}
        impl Transport for Mixed{
            fn catalog(&self,_:&Endpoint)->Result<Vec<u8>,Failure>{
                Ok(br#"{"data":[{"id":"a"},{"id":"b"},{"id":"c"}]}"#.to_vec())
            }
            fn probe(&self,_:&Endpoint,body:&str)->Result<Vec<u8>,Failure>{
                self.calls.fetch_add(1,Ordering::SeqCst);
                let model=body.split('"').nth(3).unwrap();
                if model=="b"{return Err(if self.late_quota{Failure::Quota}else{Failure::Timeout});}
                Ok(format!(r#"{{"model":"{model}","choices":[{{"finish_reason":"stop","message":{{"content":"CHPOK_OK"}}}}]}}"#).into_bytes())
            }
        }
        let mut r=routes();r.truncate(1);r[0].parallel=1;
        let f=Mixed{calls:AtomicUsize::new(0),late_quota:false};
        let out=audit(&r,&f,|_|{}).unwrap();
        assert_eq!((out[0].attempted,out[0].verified,out[0].available,out[0].rejected),(3,2,2,1));
        let f=Mixed{calls:AtomicUsize::new(0),late_quota:true};
        let out=audit(&r,&f,|_|{}).unwrap();
        assert_eq!((out[0].attempted,out[0].verified,out[0].available,out[0].held),(2,1,0,1));
    }
    #[test]
    fn http_model_failures_do_not_fence_healthy_siblings(){
        struct Mixed;
        impl Transport for Mixed{
            fn catalog(&self,_:&Endpoint)->Result<Vec<u8>,Failure>{
                Ok(br#"{"data":[{"id":"a"},{"id":"b"},{"id":"c"}]}"#.to_vec())
            }
            fn probe(&self,_:&Endpoint,body:&str)->Result<Vec<u8>,Failure>{
                let model=body.split('"').nth(3).unwrap();
                match model{
                    "a"=>Err(Failure::HttpRejected(404)),
                    "b"=>Err(Failure::HttpTemporary(503)),
                    _=>Ok(format!(r#"{{"model":"{model}","choices":[{{"finish_reason":"stop","message":{{"content":"CHPOK_OK"}}}}]}}"#).into_bytes()),
                }
            }
        }
        let r=routes();let events=Mutex::new(vec![]);
        let out=route_audit_work(&r[0],&Mixed,&|e|events.lock().unwrap().push(e),&||false,ProbeKind::Health,&NoWork,false).unwrap();
        assert_eq!((out.attempted,out.verified,out.available,out.rejected),(3,1,1,2));
        assert_eq!(out.fenced,None);
        let events=events.into_inner().unwrap();
        assert!(events.iter().any(|e|matches!(e,Event::Failed{reason:Failure::HttpRejected(404),..})));
        assert!(events.iter().any(|e|matches!(e,Event::Failed{reason:Failure::HttpTemporary(503),..})));
    }
    #[test]
    fn quota_stops_new_requests_and_counts_held_models(){
        let mut r=routes();r.truncate(1);r[0].parallel=1;
        let f=Fixture{count:AtomicUsize::new(0),quota:true};
        let out=audit(&r,&f,|_|{}).unwrap();
        assert_eq!(f.count.load(Ordering::SeqCst),1);
        assert_eq!((out[0].attempted,out[0].rejected,out[0].held),(1,1,2));
        assert_eq!(out[0].fenced,Some(Failure::Quota));
    }
    #[test]
    fn fast_model_publishes_before_blocked_sibling_and_other_catalog(){
        struct Blocking{release:Mutex<mpsc::Receiver<()>>,catalog_release:Mutex<mpsc::Receiver<()>>}
        impl Transport for Blocking{
            fn catalog(&self,e:&Endpoint)->Result<Vec<u8>,Failure>{
                if e.host()=="b.example.org"{self.catalog_release.lock().unwrap().recv_timeout(Duration::from_secs(5)).unwrap();}
                Ok(br#"{"data":[{"id":"fast"},{"id":"slow"}]}"#.to_vec())
            }
            fn probe(&self,e:&Endpoint,body:&str)->Result<Vec<u8>,Failure>{
                let model=body.split('"').nth(3).unwrap();
                if e.host()=="a.example.org"&&model=="slow"{self.release.lock().unwrap().recv_timeout(Duration::from_secs(5)).unwrap();}
                Ok(format!(r#"{{"model":"{model}","choices":[{{"finish_reason":"stop","message":{{"content":"CHPOK_OK"}}}}]}}"#).into_bytes())
            }
        }
        let (tx,rx)=mpsc::channel();let (ct,cr)=mpsc::channel();let (et,er)=mpsc::channel();
        let f=Blocking{release:Mutex::new(rx),catalog_release:Mutex::new(cr)};let r=routes();
        thread::scope(|scope|{
            let h=scope.spawn(||audit(&r,&f,|e|{et.send(e).unwrap();}));
            loop{match er.recv_timeout(Duration::from_secs(3)).unwrap(){
                Event::Verified{endpoint,model,..}=>{assert_eq!(endpoint,"https://a.example.org/v1");assert_eq!(model,"fast");break;},
                _=>(),
            }}
            tx.send(()).unwrap();ct.send(()).unwrap();
            assert_eq!(h.join().unwrap().unwrap().iter().map(|s|s.verified).sum::<usize>(),4);
        });
    }
    #[test]
    fn knowledge_exercise_uses_all_models_and_does_not_accept_health_marker(){
        struct KnowledgeFixture;
        impl Transport for KnowledgeFixture{
            fn catalog(&self,_:&Endpoint)->Result<Vec<u8>,Failure>{Ok(br#"{"data":[{"id":"good"},{"id":"marker"}]}"#.to_vec())}
            fn probe(&self,_:&Endpoint,body:&str)->Result<Vec<u8>,Failure>{
                assert!(body.contains("migration-reasoning-v2")&&body.contains("Synthetic exercise"));
                let model=body.split('"').nth(3).unwrap();
                let answer=if model=="good"{"BABABBBBBB"}else{"CHPOK_OK"};
                Ok(format!(r#"{{"model":"{model}","choices":[{{"finish_reason":"stop","message":{{"content":"{answer}"}}}}]}}"#).into_bytes())
            }
        }
        let r=routes();
        let out=route_audit_kind(&r[0],&KnowledgeFixture,&|_|{},&||false,ProbeKind::Knowledge).unwrap();
        assert_eq!((out.attempted,out.verified,out.rejected),(2,1,1));
    }

    #[test]
    fn parallel_failures_keep_longest_endpoint_pause(){
        use Failure::*;
        for (a,b,want) in [(QuotaRetry(2_000_000),UnsafeTarget,QuotaRetry(2_000_000)),
            (QuotaRetry(180_000),Tls,Tls),(Tls,Dns,Tls),(Dns,Unavailable,Dns),(Quota,Tls,Quota)]{
            assert_eq!(a.merge(Some(b)),Some(want));
            assert_eq!(b.merge(Some(a)),Some(want));
        }
    }
    #[test]
    fn python_model_recovery_isolated_and_rechecked_after_cooldown(){
        let start=Instant::now();let mut health=ModelRecovery::default();
        assert_eq!(health.failed("bad",start),(60_000,1));
        assert_eq!(health.remaining("bad",start),Some((60_000,1)));
        assert_eq!(health.remaining("good",start),None);
        let due=start+Duration::from_secs(60);
        assert_eq!(health.remaining("bad",due),None);
        assert_eq!(health.failed("bad",due),(120_000,2));
        health.success("bad");assert_eq!(health.remaining("bad",due),None);
        assert_eq!(health.failed("bad",due),(60_000,1));
        assert_eq!(fence_for_cycle(Failure::Timeout,None,true),Some(Failure::Timeout));
        assert_eq!(fence_for_cycle(Failure::HttpTemporary(503),Some(Failure::Quota),true),Some(Failure::Quota));
        assert_eq!(fence_for_cycle(Failure::HttpRejected(404),None,true),None);
        struct T(Mutex<Vec<String>>);
        impl Transport for T{
            fn catalog(&self,_:&Endpoint)->Result<Vec<u8>,Failure>{Ok(br#"{"data":[{"id":"bad:free"},{"id":"good:free"}]}"#.to_vec())}
            fn probe(&self,_:&Endpoint,model:&str)->Result<Vec<u8>,Failure>{self.0.lock().unwrap().push(model.into());Ok(vec![])}
        }
        struct W(Mutex<BTreeSet<String>>);
        impl PublicWork for W{
            fn allowed(&self,_:&Endpoint)->bool{true}
            fn work_first(&self,_:&Endpoint)->bool{true}
            fn run(&self,_:&Endpoint,_:&str,_:&impl Transport,_:&(impl Fn()->bool+Sync))->Result<bool,Failure>{unreachable!()}
            fn useful_step(&self,e:&Endpoint,m:&str,t:&impl Transport,_:&(impl Fn()->bool+Sync))->Result<PublicStep,Failure>{
                if m=="good:free"&&!self.0.lock().unwrap().insert(m.into()){return Ok(PublicStep::Exhausted);}
                t.probe(e,m)?;
                Ok(if m=="bad:free"{PublicStep::RejectedCompleted}else{PublicStep::Saved})
            }
        }
        let r=parse_manifest(format!("{KILO_FREE_BASE}\tsuffix\t1\t0\n").as_bytes()).unwrap().remove(0);
        let health=Mutex::new(ModelRecovery::default());
        let t=T(Mutex::new(vec![]));let events=Mutex::new(vec![]);
        let w=W(Mutex::new(BTreeSet::new()));
        let out=route_audit_recovering(&r,&t,&|e|events.lock().unwrap().push(e),&||false,ProbeKind::Health,&w,true,Some(0),Some(&health)).unwrap();
        assert_eq!((out.attempted,out.verified,out.rejected),(2,1,1));
        assert!(events.lock().unwrap().iter().any(|e|matches!(e,Event::ModelCooldown{model,streak:1,..} if model=="bad:free")));
        let w=W(Mutex::new(BTreeSet::new()));
        let out=route_audit_recovering(&r,&t,&|_|{},&||false,ProbeKind::Health,&w,true,Some(1),Some(&health)).unwrap();
        assert_eq!((out.attempted,out.verified,out.held),(1,1,1));
        assert_eq!(t.0.into_inner().unwrap(),["bad:free","good:free","good:free"]);
    }
    #[test]
    fn blackchpok_useful_routing_preserves_recovery_exploration_and_quota_fences(){
        let mut health=ModelRecovery::default();
        for (model,result) in [
            ("saved",Ok(PublicStep::Saved)),("quota",Err(Failure::QuotaRetry(120_000))),
            ("outage",Err(Failure::HttpTemporary(503))),("rejected",Ok(PublicStep::RejectedCompleted)),
            ("timeout",Err(Failure::Timeout))]{
            health.blackchpok_useful_outcome(model,0,&result);
        }
        assert!(health.blackchpok_useful_priority("untried")<health.blackchpok_useful_priority("saved"));
        assert!(health.blackchpok_useful_priority("saved")<health.blackchpok_useful_priority("quota"));
        assert_eq!(health.blackchpok_useful_priority("quota"),health.blackchpok_useful_priority("outage"));
        assert!(health.blackchpok_useful_priority("quota")<health.blackchpok_useful_priority("rejected"));
        assert_eq!(health.blackchpok_useful_priority("rejected"),health.blackchpok_useful_priority("timeout"));
        health.blackchpok_useful_outcome("saved",1,&Ok(PublicStep::PointSaved));
        assert!(health.blackchpok_useful_priority("quota")<health.blackchpok_useful_priority("saved"));
        let now=Instant::now();
        health.failed("rejected",now);
        assert!(health.remaining("rejected",now).is_some());
        assert!(health.remaining("rejected",now+Duration::from_secs(60)).is_none());
        assert!(health.blackchpok_useful_priority("rejected")<health.blackchpok_useful_priority("untried"));
        health.success("rejected");
        assert!(health.blackchpok_useful_priority("untried")<health.blackchpok_useful_priority("rejected"));
        struct T(Mutex<Vec<String>>);
        impl Transport for T{
            fn catalog(&self,_:&Endpoint)->Result<Vec<u8>,Failure>{
                Ok(br#"{"data":[{"id":"a:free"},{"id":"b:free"},{"id":"c:free"},{"id":"d:free"}]}"#.to_vec())
            }
            fn probe(&self,_:&Endpoint,model:&str)->Result<Vec<u8>,Failure>{
                self.0.lock().unwrap().push(model.into());Ok(vec![])
            }
        }
        struct W{first:bool,seen:Mutex<BTreeSet<String>>}
        impl PublicWork for W{
            fn allowed(&self,_:&Endpoint)->bool{true}
            fn work_first(&self,_:&Endpoint)->bool{true}
            fn run(&self,_:&Endpoint,_:&str,_:&impl Transport,_:&(impl Fn()->bool+Sync))->Result<bool,Failure>{unreachable!()}
            fn useful_step(&self,e:&Endpoint,m:&str,t:&impl Transport,_:&(impl Fn()->bool+Sync))->Result<PublicStep,Failure>{
                if !self.seen.lock().unwrap().insert(m.to_owned()){return Ok(PublicStep::Exhausted);}
                t.probe(e,m)?;
                if self.first{
                    match m{
                        "b:free"=>return Ok(PublicStep::RejectedCompleted),
                        "c:free"=>return Err(Failure::QuotaRetry(120_000)),
                        _=>(),
                    }
                }
                Ok(PublicStep::PointSaved)
            }
        }
        let route=parse_manifest(format!("{KILO_FREE_BASE}\tsuffix\t1\t0\n").as_bytes()).unwrap().remove(0);
        let health=Mutex::new(ModelRecovery::default());let t=T(Mutex::new(vec![]));
        let w=W{first:true,seen:Mutex::new(BTreeSet::new())};
        let first=route_audit_recovering(&route,&t,&|_|{},&||false,ProbeKind::Health,&w,true,Some(0),Some(&health)).unwrap();
        assert_eq!((first.attempted,first.verified,first.rejected,first.fenced),(3,1,2,Some(Failure::QuotaRetry(120_000))));
        assert_eq!(*t.0.lock().unwrap(),["a:free","b:free","c:free"]);
        // A later allowed cycle; durable provider deadlines are tested in discovery_state.
        let w=W{first:false,seen:Mutex::new(BTreeSet::new())};
        let second=route_audit_recovering(&route,&t,&|_|{},&||false,ProbeKind::Health,&w,true,Some(1),Some(&health)).unwrap();
        assert_eq!((second.attempted,second.verified,second.held),(3,3,1));
        assert_eq!(*t.0.lock().unwrap(),["a:free","b:free","c:free","d:free","a:free","c:free"]);
        let health=health.lock().unwrap();
        assert_eq!(health.useful["a:free"].saved,2);
        assert_eq!(health.useful["c:free"].rejected,0);
        assert_eq!(health.useful["b:free"].rejected,1);
    }
    #[test]
    fn documented_continuous_first_request_is_useful_work(){
        struct T(Mutex<Vec<String>>);
        impl Transport for T{
            fn catalog(&self,_:&Endpoint)->Result<Vec<u8>,Failure>{Ok(br#"{"data":[{"id":"a:free"},{"id":"b:free"},{"id":"paid"}]}"#.to_vec())}
            fn probe(&self,_:&Endpoint,payload:&str)->Result<Vec<u8>,Failure>{self.0.lock().unwrap().push(payload.into());Ok(vec![])}
        }
        struct W(Mutex<Vec<String>>,bool);
        impl PublicWork for W{
            fn allowed(&self,_:&Endpoint)->bool{self.1}
            fn work_first(&self,_:&Endpoint)->bool{true}
            fn run(&self,_:&Endpoint,_:&str,_:&impl Transport,_:&(impl Fn()->bool+Sync))->Result<bool,Failure>{panic!("unexpected legacy request")}
            fn useful_step(&self,e:&Endpoint,m:&str,t:&impl Transport,stop:&(impl Fn()->bool+Sync))->Result<PublicStep,Failure>{
                assert!(!stop());let mut seen=self.0.lock().unwrap();seen.push(m.to_owned());
                if seen.len()>2{return Ok(PublicStep::Exhausted);}
                t.probe(e,m)?;
                Ok(if seen.len()==1{PublicStep::PointSaved}else{PublicStep::RejectedCompleted})
            }
        }
        let r=parse_manifest(format!("{KILO_FREE_BASE}\tsuffix\t1\t0\n").as_bytes()).unwrap().remove(0);
        let t=T(Mutex::new(vec![]));let w=W(Mutex::new(vec![]),true);
        let out=route_audit_cycle(&r,&t,&|_|{},&||false,ProbeKind::Health,&w,true,Some(0)).unwrap();
        assert_eq!(w.0.into_inner().unwrap(),["a:free","b:free","a:free"]);
        assert_eq!(t.0.into_inner().unwrap(),["a:free","b:free"]);
        assert_eq!((out.verified,out.rejected,out.attempted),(1,1,2));
        let t=T(Mutex::new(vec![]));let w=W(Mutex::new(vec![]),false);
        assert_eq!(route_audit_cycle(&r,&t,&|_|{},&||false,ProbeKind::Health,&w,true,Some(0)).unwrap().attempted,0);
        assert!(t.0.into_inner().unwrap().is_empty());
    }
    #[test]
    fn useful_failure_revokes_only_its_current_slot_and_verified_is_historical(){
        struct T;
        impl Transport for T{
            fn catalog(&self,_:&Endpoint)->Result<Vec<u8>,Failure>{Ok(br#"{"data":[{"id":"a"},{"id":"b"}]}"#.to_vec())}
            fn probe(&self,_:&Endpoint,body:&str)->Result<Vec<u8>,Failure>{
                let m=body.split('"').nth(3).unwrap();
                Ok(format!(r#"{{"model":"{m}","choices":[{{"finish_reason":"stop","message":{{"content":"CHPOK_OK"}}}}]}}"#).into_bytes())
            }
        }
        struct W;
        impl PublicWork for W{
            fn allowed(&self,_:&Endpoint)->bool{true}
            fn run(&self,_:&Endpoint,m:&str,_:&impl Transport,_:&(impl Fn()->bool+Sync))->Result<bool,Failure>{
                if m=="a"{Err(Failure::Rejected)}else{Ok(false)}
            }
        }
        let mut r=routes();r[0].parallel=1;
        let out=route_audit_work(&r[0],&T,&|_|{},&||false,ProbeKind::Health,&W,true).unwrap();
        assert_eq!((out.verified,out.available,out.fenced),(2,1,None));
        // A subsequent measured successful request may restore a slot.
        struct Recover(std::sync::atomic::AtomicUsize);
        impl PublicWork for Recover{
            fn allowed(&self,_:&Endpoint)->bool{true}
            fn run(&self,_:&Endpoint,_:&str,_:&impl Transport,_:&(impl Fn()->bool+Sync))->Result<bool,Failure>{unreachable!()}
            fn run_step(&self,e:&Endpoint,m:&str,t:&impl Transport,_:&(impl Fn()->bool+Sync))->Result<PublicStep,Failure>{
                if m!="a"{return Ok(PublicStep::Exhausted);}
                match self.0.fetch_add(1,std::sync::atomic::Ordering::SeqCst){
                    0=>Ok(PublicStep::RejectedCompleted),
                    1=>{t.probe(e,&synthetic_probe_payload(m).unwrap())?;Ok(PublicStep::Saved)},
                    _=>Ok(PublicStep::Exhausted),
                }
            }
        }
        let recovery=Recover(std::sync::atomic::AtomicUsize::new(0));
        let out=route_audit_work(&r[0],&T,&|_|{},&||false,ProbeKind::Health,&recovery,true).unwrap();
        assert_eq!((out.verified,out.available,out.fenced),(2,2,None));
        assert_eq!(recovery.0.load(std::sync::atomic::Ordering::SeqCst),3);
    }
    #[test]
    fn public_jobs_follow_probe_and_share_quota_fence(){
        struct T;
        impl Transport for T{
            fn catalog(&self,_:&Endpoint)->Result<Vec<u8>,Failure>{Ok(br#"{"data":[{"id":"a"},{"id":"b"}]}"#.to_vec())}
            fn probe(&self,_:&Endpoint,body:&str)->Result<Vec<u8>,Failure>{
                let m=body.split('"').nth(3).unwrap();
                Ok(format!(r#"{{"model":"{m}","choices":[{{"finish_reason":"stop","message":{{"content":"CHPOK_OK"}}}}]}}"#).into_bytes())
            }
        }
        struct W(std::sync::atomic::AtomicUsize);
        impl PublicWork for W{
            fn allowed(&self,_:&Endpoint)->bool{true}
            fn run(&self,_:&Endpoint,m:&str,_:&impl Transport,_:&(impl Fn()->bool+Sync))->Result<bool,Failure>{
                assert_eq!(m,"a");self.0.fetch_add(1,std::sync::atomic::Ordering::SeqCst);Err(Failure::Quota)
            }
        }
        let w=W(std::sync::atomic::AtomicUsize::new(0));let mut r=routes();r[0].parallel=1;
        let out=route_audit_work(&r[0],&T,&|_|{},&||false,ProbeKind::Health,&w,true).unwrap();
        // All catalog probes get their turn before queued public jobs;
        // quota on the first job prevents the second job from dispatching.
        assert_eq!((out.attempted,out.verified,out.held,out.available),(2,2,0,0));
        assert_eq!(out.fenced,Some(Failure::Quota));assert_eq!(w.0.load(std::sync::atomic::Ordering::SeqCst),1);
        // In continuous mode a quota-limited route must not always give
        // its first public work turn to the same model after restart.
        for (cycle,expected) in [(0,"a"),(1,"b"),(2,"a")]{
            let seen=Mutex::new(Vec::new());
            struct Limited<'a>(&'a Mutex<Vec<String>>);
            impl PublicWork for Limited<'_>{
                fn allowed(&self,_:&Endpoint)->bool{true}
                fn run(&self,_:&Endpoint,m:&str,_:&impl Transport,_:&(impl Fn()->bool+Sync))->Result<bool,Failure>{
                    self.0.lock().unwrap().push(m.to_owned());Err(Failure::Quota)
                }
            }
            let out=route_audit_cycle(&r[0],&T,&|_|{},&||false,ProbeKind::Health,&Limited(&seen),true,Some(cycle)).unwrap();
            assert_eq!(seen.into_inner().unwrap(),[expected]);
            assert_eq!((out.attempted,out.verified,out.held,out.available,out.fenced),(1,1,1,0,Some(Failure::Quota)));
        }
    }

}

// Legacy Rust API names refer to the same function items.
pub use self::blackchpok_parse_manifest as parse_manifest;
pub use self::blackchpok_reference_candidates as reference_candidates;
pub use self::blackchpok_request_timeout_seconds as request_timeout_seconds;
pub use self::blackchpok_gemini_catalog_page as gemini_catalog_page;
pub use self::blackchpok_gemini_catalog_wire as gemini_catalog_wire;
pub use self::blackchpok_gemini_payload as gemini_payload;
pub use self::blackchpok_gemini_reply as gemini_reply;
pub use self::blackchpok_free_access as free_access;
pub use self::blackchpok_free_rule as free_rule;
pub use self::blackchpok_route_policy as route_policy;
pub use self::blackchpok_automatic_free_manifest as automatic_free_manifest;
pub use self::blackchpok_documented_route_manifest as documented_route_manifest;
pub use self::blackchpok_directory_candidates as directory_candidates;
pub use self::blackchpok_create_reviewed_manifest as create_reviewed_manifest;
pub(crate) use self::blackchpok_route_audit_until as route_audit_until;
pub(crate) use self::blackchpok_route_audit_kind as route_audit_kind;
pub(crate) use self::blackchpok_route_audit_work as route_audit_work;
pub(crate) use self::blackchpok_route_audit_cycle as route_audit_cycle;
pub(crate) use self::blackchpok_route_audit_recovering as route_audit_recovering;
pub use self::blackchpok_audit as audit;
