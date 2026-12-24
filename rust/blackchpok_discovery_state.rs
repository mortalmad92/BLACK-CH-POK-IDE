//! Private local discovery history and independently recurring endpoint lanes.
//! Persist intent before a catalog/request cycle. Never restore live admission
//! from disk, infer provider quota rights, or retry an uncertain request cycle.
//! Store only canonical endpoint, counters and typed failures; no raw replies,
//! credentials, IP addresses, project data or model prompts.
//! Separate bounded display-only activity contains canonical model IDs and
//! typed request metrics. It never changes the authoritative quota record.
#![forbid(unsafe_code)]
use crate::{native_discovery::{Route,Transport,Event,Summary,Failure,route_audit_recovering,ModelRecovery,ProbeKind,PublicWork,NoWork},
    native_migration::Endpoint,native_durable::{publish_replace,sync_directory},
    native_queue::{WriterLease,plain_file,checksum}};
use std::{fs::{self,File,OpenOptions},io::{self,Read,Write},path::{Path,PathBuf},
    collections::{BTreeSet,VecDeque},sync::Mutex,thread,time::{Duration,SystemTime,UNIX_EPOCH}};

const MAX_BYTES:usize=16384;
const MARKER:&str="BC-DISCOVERY-1";
const LOCK:&str="native-discovery.writer";
fn invalid()->io::Error{io::Error::new(io::ErrorKind::InvalidData,"Discovery state invalid or requires review")}
fn other()->io::Error{io::Error::other("Discovery worker failed")}
fn now_ms()->io::Result<u64>{
    u64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_|invalid())?.as_millis())
        .map_err(|_|invalid())
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Hold { Interrupted, Quota, Authorization, Worker }
impl Hold{
    pub fn text(self)->&'static str{match self{Self::Interrupted=>"interrupted",Self::Quota=>"quota",Self::Authorization=>"authorization",Self::Worker=>"worker"}}
    pub fn parse(s:&str)->io::Result<Option<Self>>{Ok(match s{
        "-"=>None,"interrupted"=>Some(Self::Interrupted),"quota"=>Some(Self::Quota),
        "authorization"=>Some(Self::Authorization),"worker"=>Some(Self::Worker),_=>return Err(invalid())})}
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct History {
    pub endpoint:String,
    pub cycles:u64,
    pub attempted:u64,
    pub verified:u64,
    pub rejected:u64,
    pub held:u64,
    pub last_finished_ms:u64,
    pub next_due_ms:u64,
    pub hold:Option<Hold>,
    pub in_flight:bool,
}
impl History{
    fn new(endpoint:&Endpoint)->Self{Self{endpoint:endpoint.url(),cycles:0,attempted:0,verified:0,
        rejected:0,held:0,last_finished_ms:0,next_due_ms:0,hold:None,in_flight:false}}
    fn encode(&self)->Vec<u8>{
        let mut out=format!("{MARKER}\n{}\n{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            self.endpoint,self.cycles,self.attempted,self.verified,self.rejected,self.held,
            self.last_finished_ms,self.next_due_ms,self.hold.map(Hold::text).unwrap_or("-"),u8::from(self.in_flight)).into_bytes();
        let hash=checksum(&out);out.extend_from_slice(format!("{hash:016x}\n").as_bytes());out
    }
    fn decode(raw:&[u8],endpoint:&Endpoint)->io::Result<Self>{
        if raw.len()>MAX_BYTES{return Err(invalid());}
        let text=std::str::from_utf8(raw).map_err(|_|invalid())?;
        let rows:Vec<_>=text.lines().collect();
        if rows.len()!=4||rows[0]!=MARKER||rows[1]!=endpoint.url(){return Err(invalid());}
        let cols:Vec<_>=rows[2].split('\t').collect();
        if cols.len()!=9{return Err(invalid());}
        let num=|i:usize|cols[i].parse::<u64>().map_err(|_|invalid());
        let state=Self{endpoint:rows[1].into(),cycles:num(0)?,attempted:num(1)?,verified:num(2)?,
            rejected:num(3)?,held:num(4)?,last_finished_ms:num(5)?,next_due_ms:num(6)?,
            hold:Hold::parse(cols[7])?,in_flight:match cols[8]{"0"=>false,"1"=>true,_=>return Err(invalid())}};
        if state.verified.saturating_add(state.rejected)>state.attempted||state.encode()!=raw{return Err(invalid());}
        Ok(state)
    }
    fn finish(&mut self,summary:&Summary,now:u64,refresh_ms:u64)->io::Result<()>{
        if !self.in_flight||self.endpoint!=summary.endpoint{return Err(invalid());}
        self.cycles=self.cycles.checked_add(1).ok_or_else(invalid)?;
        self.attempted=self.attempted.checked_add(summary.attempted as u64).ok_or_else(invalid)?;
        self.verified=self.verified.checked_add(summary.verified as u64).ok_or_else(invalid)?;
        self.rejected=self.rejected.checked_add(summary.rejected as u64).ok_or_else(invalid)?;
        self.held=self.held.checked_add(summary.held as u64).ok_or_else(invalid)?;
        let previous_delay=self.next_due_ms.saturating_sub(self.last_finished_ms);
        self.last_finished_ms=now;
        // On temporary provider/catalog failure, back off from the last
        // persisted delay. Never shorten the operator's refresh interval.
        // A healthy cycle restores the configured interval.
        let transient=matches!(summary.fenced,Some(Failure::Dns|Failure::Tls|Failure::UnsafeTarget|Failure::Unavailable|Failure::Timeout|Failure::Rejected|Failure::HttpRejected(_)|Failure::HttpTemporary(_)))
            ||(summary.attempted>0&&summary.verified==0&&summary.fenced.is_none());
        // web_ai.connection_recovery floors apply to endpoint failures only.
        let floor=match summary.fenced{
            Some(Failure::Rejected) if summary.attempted==0=>300_000,
            Some(Failure::HttpRejected(404|405|410)) if summary.attempted==0=>300_000,
            Some(Failure::HttpRejected(400|406|415|422|501)) if summary.attempted==0=>120_000,
            Some(reason)=>reason.retry_floor_ms(),
            None=>0,
        };
        let refresh_ms=refresh_ms.max(floor);
        // A timed quota fence is retryable, but repeated quota-only
        // cycles must not keep polling at the same minimum interval.
        // Reuse the persisted delay as a conservative backoff seed
        // (it may also reflect another earlier transient failure).
        // The cap bounds our adaptive component only: never shorten
        // the current Retry-After or the operator's refresh floor.
        let quota_without_progress=matches!(summary.fenced,Some(Failure::QuotaRetry(_)))&&summary.verified==0;
        let delay=if quota_without_progress{
            refresh_ms.max(previous_delay.saturating_mul(2).clamp(120_000,1_800_000))
        }else if transient{
            refresh_ms.max(previous_delay.saturating_mul(2).clamp(30_000,900_000))
        }else{refresh_ms};
        self.next_due_ms=now.checked_add(delay).ok_or_else(invalid)?;
        self.hold=match summary.fenced{
            Some(Failure::Quota)=>Some(Hold::Quota),
            Some(Failure::Authorization)=>Some(Hold::Authorization),
            Some(Failure::Worker)=>Some(Hold::Worker),
            _=>None,
        };
        self.in_flight=false;Ok(())
    }
}
struct Record { path:PathBuf,stage:PathBuf,raw:Option<Vec<u8>>,history:History }
fn read(path:&Path)->io::Result<Option<Vec<u8>>>{
    if !plain_file(path)?{return Ok(None);}
    let mut data=Vec::new();File::open(path)?.take((MAX_BYTES+1)as u64).read_to_end(&mut data)?;
    if data.len()>MAX_BYTES{return Err(invalid());}Ok(Some(data))
}
impl Record{
    fn open(root:&Path,e:&Endpoint)->io::Result<Self>{
        // Host is the existing audit quota group. Changing the base URL on
        // the same host must not silently erase a previous quota fence.
        let name=format!("native-discovery-{:016x}",checksum(e.host().as_bytes()));
        let path=root.join(format!("{name}.state"));let stage=root.join(format!("{name}.stage"));
        if plain_file(&stage)?{return Err(invalid());}
        let raw=read(&path)?;
        let history=match &raw{Some(bytes)=>History::decode(bytes,e)?,None=>History::new(e)};
        Ok(Self{path,stage,raw,history})
    }
    fn save(&mut self)->io::Result<()>{
        if read(&self.path)?!=self.raw||plain_file(&self.stage)?{return Err(invalid());}
        let bytes=self.history.encode();
        let mut opts=OpenOptions::new();opts.write(true).create_new(true);
        #[cfg(unix)]{use std::os::unix::fs::OpenOptionsExt;opts.mode(0o600);}
        let mut file=opts.open(&self.stage)?;file.write_all(&bytes)?;file.sync_all()?;drop(file);
        if read(&self.path)?!=self.raw{return Err(invalid());}
        publish_replace(&self.stage,&self.path)?;
        if read(&self.path)?.as_deref()!=Some(bytes.as_slice()){return Err(invalid());}
        // FlushFileBuffers on Windows requires a writable handle.
        OpenOptions::new().write(true).open(&self.path)?.sync_all()?;
        sync_directory(self.path.parent().ok_or_else(invalid)?)?;
        self.raw=Some(bytes);Ok(())
    }
}
fn root(path:&Path)->io::Result<PathBuf>{
    let p=fs::canonicalize(path)?;if !p.is_dir(){return Err(invalid());}Ok(p)
}
// Separate unreviewed discovery inventory. A stored hint is not a route,
// a permission, verified model, quota or evidence of current availability.
const HINT_BYTES:usize=4*1024*1024;
const HINT_MARKER:&str="BC-DIRECTORY-HINTS-1\n";
fn valid_hint(url:&str)->bool{
    Endpoint::parse(url).is_ok_and(|e|!e.horde()&&e.url()==url)
}
fn encode_hints(rows:&BTreeSet<String>)->io::Result<Vec<u8>>{
    let mut raw=HINT_MARKER.to_owned();
    for url in rows{
        if !valid_hint(url)||raw.len().checked_add(url.len()+18).is_none_or(|n|n>HINT_BYTES){return Err(invalid());}
        raw.push_str(url);raw.push('\n');
    }
    let hash=checksum(raw.as_bytes());raw.push_str(&format!("{hash:016x}\n"));
    if raw.len()>HINT_BYTES{return Err(invalid());}
    Ok(raw.into_bytes())
}
fn decode_hints(raw:&[u8])->io::Result<BTreeSet<String>>{
    if raw.len()>HINT_BYTES{return Err(invalid());}
    let text=std::str::from_utf8(raw).map_err(|_|invalid())?;
    let text=text.strip_suffix('\n').ok_or_else(invalid)?;
    let (body,_)=text.rsplit_once('\n').ok_or_else(invalid)?;
    let full=format!("{body}\n");
    let mut rows=BTreeSet::new();
    for url in full.strip_prefix(HINT_MARKER).ok_or_else(invalid)?.lines(){
        if !valid_hint(url)||!rows.insert(url.to_owned()){return Err(invalid());}
    }
    if encode_hints(&rows)?!=raw{return Err(invalid());}
    Ok(rows)
}
/// Read only committed display metadata, never change provider admission.
pub fn blackchpok_directory_hints(profile:&Path)->io::Result<BTreeSet<String>>{
    let path=root(profile)?.join("native-directory-hints.state");
    if !plain_file(&path)?{return Ok(BTreeSet::new());}
    let mut raw=Vec::new();
    File::open(path)?.take((HINT_BYTES+1)as u64).read_to_end(&mut raw)?;
    decode_hints(&raw)
}
/// Merge under a separate writer lease. Preserve previous evidence on
/// malformed input, oversize storage, or an unexpected interrupted stage.
pub fn blackchpok_merge_directory_hints(profile:&Path,hints:&[String])->io::Result<BTreeSet<String>>{
    let p=root(profile)?;
    let _lease=WriterLease::acquire_named(&p,"native-directory-hints.writer")?;
    let path=p.join("native-directory-hints.state");
    let stage=p.join("native-directory-hints.stage");
    if plain_file(&stage)?{return Err(invalid());}
    let mut rows=directory_hints(&p)?;
    let before=rows.len();
    for url in hints{if !valid_hint(url){return Err(invalid());}rows.insert(url.clone());}
    if rows.len()==before{return Ok(rows);}
    let raw=encode_hints(&rows)?;
    let mut opts=OpenOptions::new();opts.write(true).create_new(true);
    #[cfg(unix)]{use std::os::unix::fs::OpenOptionsExt;opts.mode(0o600);}
    let mut file=opts.open(&stage)?;file.write_all(&raw)?;file.sync_all()?;drop(file);
    publish_replace(&stage,&path)?;sync_directory(&p)?;
    if directory_hints(&p)?!=rows{return Err(invalid());}
    Ok(rows)
}

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum WatchEvent{
    Probe(Event),
    History(History),
    ReviewRequired{endpoint:String,hold:Hold},
    StorageFault{endpoint:String},
    ActivityFault{endpoint:String},
}
/// Private profile already created by the trusted host. Read-only inspection
/// also takes the writer lease, so it cannot race a live watch process.
/// Read only the last atomically committed history. Never acquires a
/// writer lease, recovers an intent or confers live admission.
pub fn blackchpok_historical_snapshot(profile:&Path,e:&Endpoint)->io::Result<Option<History>>{
    let p=root(profile)?;
    let path=p.join(format!("native-discovery-{:016x}.state",checksum(e.host().as_bytes())));
    read(&path)?.map(|raw|History::decode(&raw,e)).transpose()
}
pub fn blackchpok_inspect(profile:&Path,e:&Endpoint)->io::Result<History>{
    let p=root(profile)?;let _lock=WriterLease::acquire_named(&p,LOCK)?;
    let r=Record::open(&p,e)?;Ok(r.history)
}
/// Explicit operator action after checking the provider's documented quota,
/// authorization and any interrupted requests. Never called automatically.
/// A staged/corrupt record still requires offline review, not deletion.
pub fn blackchpok_acknowledge(profile:&Path,e:&Endpoint)->io::Result<History>{
    let p=root(profile)?;let _lock=WriterLease::acquire_named(&p,LOCK)?;
    let mut r=Record::open(&p,e)?;
    if !r.history.in_flight&&r.history.hold.is_none(){return Err(invalid());}
    r.history.in_flight=false;r.history.hold=None;r.history.next_due_ms=now_ms()?;
    r.save()?;Ok(r.history)
}
const ACTIVITY_ROWS:usize=512;
const ACTIVITY_BYTES:usize=256*1024;
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Activity{pub at_ms:u64,pub model:String,pub kind:String,pub detail:String}
impl Activity{
    fn valid(&self)->bool{
        self.at_ms>0&&!self.model.is_empty()&&self.model.len()<=160
            &&self.model.bytes().all(|b|b.is_ascii_alphanumeric()||b"._:/+-".contains(&b))
            &&matches!(self.kind.as_str(),"request"|"verified"|"failed"|"held"|"draft"|"point"|"calibrated"|"cooldown")
            &&self.detail.len()<=128&&self.detail.bytes().all(|b|b.is_ascii_alphanumeric()||b" ._=-()/,".contains(&b))
    }
    fn line(&self)->String{format!("{}\t{}\t{}\t{}\n",self.at_ms,self.model,self.kind,self.detail)}
    fn observe(e:&Event,endpoint:&str)->Option<Self>{
        let (actual,model,kind,detail)=match e{
            Event::RequestMeasured{endpoint,model,latency_ms,usage}=>{
                let detail=match usage{Some((p,o))=>format!("ms={latency_ms} input={p} output={o}"),None=>format!("ms={latency_ms} usage=unknown")};
                (endpoint,model,"request",detail)
            },
            Event::Verified{endpoint,model,latency_ms}=>(endpoint,model,"verified",format!("ms={latency_ms}")),
            Event::Failed{endpoint,model:Some(model),reason}|Event::PublicFailed{endpoint,model,reason}=>(endpoint,model,"failed",format!("{reason:?}")),
            Event::Held{endpoint,model}=>(endpoint,model,"held",String::new()),
            Event::PublicExhausted{endpoint,model}=>(endpoint,model,"held","no_eligible_work".into()),
            Event::ModelCooldown{endpoint,model,retry_ms,streak}=>(endpoint,model,"cooldown",format!("retry_ms={retry_ms} streak={streak}")),
            Event::PublicSaved{endpoint,model}=>(endpoint,model,"draft",String::new()),
            Event::PublicPointSaved{endpoint,model}=>(endpoint,model,"point",String::new()),
            Event::PublicCalibrated{endpoint,model,..}=>(endpoint,model,"calibrated",String::new()),
            _=>return None,
        };
        if actual!=endpoint{return None;}
        let row=Self{at_ms:now_ms().ok()?,model:model.clone(),kind:kind.into(),detail};
        row.valid().then_some(row)
    }
}
fn activity_path(profile:&Path,e:&Endpoint)->PathBuf{
    profile.join(format!("native-discovery-{:016x}.activity",checksum(e.host().as_bytes())))
}
fn activity_encode(e:&Endpoint,rows:&VecDeque<Activity>)->io::Result<Vec<u8>>{
    if rows.len()>ACTIVITY_ROWS||rows.iter().any(|r|!r.valid()){return Err(invalid());}
    let mut body=format!("BC-DISCOVERY-ACTIVITY-1\n{}\n",e.url());
    for row in rows{body.push_str(&row.line());}
    let hash=checksum(body.as_bytes());body.push_str(&format!("{hash:016x}\n"));
    if body.len()>ACTIVITY_BYTES{return Err(invalid());}
    Ok(body.into_bytes())
}
fn activity_decode(e:&Endpoint,raw:&[u8])->io::Result<VecDeque<Activity>>{
    if raw.len()>ACTIVITY_BYTES{return Err(invalid());}
    let text=std::str::from_utf8(raw).map_err(|_|invalid())?;
    let text=text.strip_suffix('\n').ok_or_else(invalid)?;
    let (body,_)=text.rsplit_once('\n').ok_or_else(invalid)?;
    let prefix=format!("BC-DISCOVERY-ACTIVITY-1\n{}\n",e.url());
    let full=format!("{body}\n");
    let rows=full.strip_prefix(&prefix).ok_or_else(invalid)?;
    let mut out=VecDeque::new();
    for line in rows.lines(){
        let mut cols=line.split('\t');
        let row=Activity{at_ms:cols.next().and_then(|v|v.parse().ok()).ok_or_else(invalid)?,
            model:cols.next().ok_or_else(invalid)?.into(),kind:cols.next().ok_or_else(invalid)?.into(),
            detail:cols.next().ok_or_else(invalid)?.into()};
        if cols.next().is_some()||!row.valid()||out.len()>=ACTIVITY_ROWS{return Err(invalid());}
        out.push_back(row);
    }
    if activity_encode(e,&out)?!=raw{return Err(invalid());}
    Ok(out)
}
/// Historical only, no recovery, live admission, raw provider text or prompts.
pub fn blackchpok_model_activity(profile:&Path,e:&Endpoint)->io::Result<VecDeque<Activity>>{
    let path=activity_path(&root(profile)?,e);
    if !plain_file(&path)?{return Ok(VecDeque::new());}
    let mut raw=Vec::new();File::open(path)?.take((ACTIVITY_BYTES+1)as u64).read_to_end(&mut raw)?;
    activity_decode(e,&raw)
}
fn save_activity(profile:&Path,e:&Endpoint,rows:&VecDeque<Activity>)->io::Result<()>{
    let path=activity_path(profile,e);let stage=path.with_extension("activity-stage");
    let bytes=activity_encode(e,rows)?;
    // Refuse an unexpected stage rather than deleting uncertain data.
    let _=plain_file(&path)?;
    let mut opts=OpenOptions::new();opts.write(true).create_new(true);
    #[cfg(unix)]{use std::os::unix::fs::OpenOptionsExt;opts.mode(0o600);}
    let mut file=opts.open(&stage)?;file.write_all(&bytes)?;file.sync_all()?;drop(file);
    publish_replace(&stage,&path)?;sync_directory(profile)?;
    Ok(())
}

fn run_route(record:&mut Record,route:&Route,refresh_ms:u64,once:bool,transport:&impl Transport,
             emit:&(impl Fn(WatchEvent)+Sync),stop:&(impl Fn()->bool+Sync),kind:ProbeKind,work:&impl PublicWork,public:bool)->io::Result<()>{
    emit(WatchEvent::History(record.history.clone()));
    if record.history.in_flight {
        emit(WatchEvent::ReviewRequired{endpoint:record.history.endpoint.clone(),hold:Hold::Interrupted});
        return Ok(());
    }
    if let Some(hold)=record.history.hold{
        emit(WatchEvent::ReviewRequired{endpoint:record.history.endpoint.clone(),hold});return Ok(());
    }
    let profile=record.path.parent().ok_or_else(invalid)?.to_owned();
    let mut activity=match model_activity(&profile,&route.endpoint){
        Ok(rows)=>Some(rows),
        Err(_)=>{emit(WatchEvent::ActivityFault{endpoint:record.history.endpoint.clone()});None}
    };
    let health=Mutex::new(ModelRecovery::default());
    loop{
        if stop(){return Ok(());}
        let now=now_ms()?;
        if now<record.history.last_finished_ms{return Err(invalid());}
        if now<record.history.next_due_ms{
            if once{return Ok(());}
            thread::sleep(Duration::from_millis((record.history.next_due_ms-now).min(200)));continue;
        }
        record.history.in_flight=true;record.save()?;
        let buffer=Mutex::new(activity.take());
        let endpoint=route.endpoint.url();
        let result=route_audit_recovering(route,transport,&|e|{
            if let Some(row)=Activity::observe(&e,&endpoint){
                if let Ok(mut guard)=buffer.lock(){
                    if let Some(rows)=guard.as_mut(){
                        if rows.len()>=ACTIVITY_ROWS{rows.pop_front();}
                        rows.push_back(row);
                    }
                }
            }
            emit(WatchEvent::Probe(e));
        },stop,kind,work,public,(!once&&public).then_some(record.history.cycles),(!once&&public).then_some(&health));
        activity=buffer.into_inner().unwrap_or(None);
        if let Some(rows)=&activity{
            if save_activity(&profile,&route.endpoint,rows).is_err(){
                emit(WatchEvent::ActivityFault{endpoint:endpoint.clone()});
                activity=None;
            }
        }
        let summary=match result{
            Ok(s)=>s,
            Err(_)=>{
                record.history.hold=Some(Hold::Worker);
                // Keep durable in-flight intent on any unknown outcome.
                record.save()?;return Err(other());
            }
        };
        record.history.finish(&summary,now_ms()?,refresh_ms)?;
        record.save()?;
        emit(WatchEvent::History(record.history.clone()));
        if let Some(hold)=record.history.hold{
            emit(WatchEvent::ReviewRequired{endpoint:record.history.endpoint.clone(),hold});return Ok(());
        }
        if once{return Ok(());}
    }
}
/// Each endpoint owns its own recurring lane. The refresh interval is
/// operator-authorized, not an inference throughput ceiling. No global
/// sweep barrier. Stop is cooperative (already-started transport must return).
pub fn blackchpok_watch(profile:&Path,routes:&[Route],refresh_ms:u64,once:bool,transport:&impl Transport,
             emit:impl Fn(WatchEvent)+Sync,stop:impl Fn()->bool+Sync)->io::Result<Vec<History>>{
    watch_kind(profile,routes,refresh_ms,once,transport,emit,stop,ProbeKind::Health)
}
/// Knowledge exercise uses the SAME durable quota fences and writer lease.
/// Historical counters include both kinds of synthetic response, never
/// actual translation or persistent admission.
pub fn blackchpok_watch_kind(profile:&Path,routes:&[Route],refresh_ms:u64,once:bool,transport:&impl Transport,
             emit:impl Fn(WatchEvent)+Sync,stop:impl Fn()->bool+Sync,kind:ProbeKind)->io::Result<Vec<History>>{
    watch_work(profile,routes,refresh_ms,once,transport,emit,stop,kind,&NoWork,false)
}
pub fn blackchpok_watch_public(profile:&Path,routes:&[Route],refresh_ms:u64,transport:&impl Transport,
    emit:impl Fn(WatchEvent)+Sync,stop:impl Fn()->bool+Sync,work:&impl PublicWork)->io::Result<Vec<History>>{
    watch_work(profile,routes,refresh_ms,true,transport,emit,stop,ProbeKind::Health,work,true)
}
/// Continuous approved public work with independent provider refresh and
/// the existing durable quota history. No duplicate request identities.
pub fn blackchpok_watch_public_continuous(profile:&Path,routes:&[Route],refresh_ms:u64,transport:&impl Transport,
    emit:impl Fn(WatchEvent)+Sync,stop:impl Fn()->bool+Sync,work:&impl PublicWork)->io::Result<Vec<History>>{
    watch_work(profile,routes,refresh_ms,false,transport,emit,stop,ProbeKind::Health,work,true)
}
fn watch_work(profile:&Path,routes:&[Route],refresh_ms:u64,once:bool,transport:&impl Transport,
             emit:impl Fn(WatchEvent)+Sync,stop:impl Fn()->bool+Sync,kind:ProbeKind,work:&impl PublicWork,public:bool)->io::Result<Vec<History>>{
    if routes.is_empty()||refresh_ms==0{return Err(invalid());}
    let p=root(profile)?;let _lock=WriterLease::acquire_named(&p,LOCK)?;
    let mut hosts=BTreeSet::new();
    let mut records=Vec::new();
    for route in routes{
        if route.parallel==0||route.spacing_ms>86_400_000||route.endpoint.horde()
            ||!hosts.insert(route.endpoint.host()){return Err(invalid());}
        records.push(Record::open(&p,&route.endpoint)?);
    }
    // Validate every record before any request. Each independent lane can
    // continue if another lane later encounters an I/O or provider failure.
    thread::scope(|scope|{
        let mut handles=Vec::new();let mut failed=false;
        for (route,mut record) in routes.iter().zip(records){
            let sink=&emit;let cancel=&stop;
            match thread::Builder::new().spawn_scoped(scope,move||{
                match run_route(&mut record,route,refresh_ms,once,transport,sink,cancel,kind,work,public){
                    Ok(())=>Ok(record.history),
                    Err(e)=>{sink(WatchEvent::StorageFault{endpoint:record.history.endpoint.clone()});Err(e)}
                }
            }){
                Ok(h)=>handles.push(h),Err(_)=>{failed=true;break;}
            }
        }
        let mut out=Vec::new();let mut error=None;
        for h in handles{
            match h.join(){Ok(Ok(row))=>out.push(row),Ok(Err(e))=>{error=Some(e);},Err(_)=>{error=Some(other());}}
        }
        if failed{return Err(other());}
        if let Some(e)=error{return Err(e);}
        Ok(out)
    })
}
#[cfg(test)]
mod tests{
    use super::*;
    use crate::native_discovery::parse_manifest;
    use std::sync::atomic::{AtomicUsize,Ordering};
    struct Temp(PathBuf);
    impl Temp{fn new()->Self{
        static N:AtomicUsize=AtomicUsize::new(0);
        let p=std::env::temp_dir().join(format!("chpok-discovery-{}-{}-{}",std::process::id(),now_ms().unwrap(),N.fetch_add(1,Ordering::Relaxed)));
        fs::create_dir(&p).unwrap();Self(p)
    }}
    impl Drop for Temp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    struct Fixture{calls:AtomicUsize,quota:bool}
    impl Transport for Fixture{
        fn catalog(&self,_:&Endpoint)->Result<Vec<u8>,Failure>{Ok(br#"{"data":[{"id":"m"}]}"#.to_vec())}
        fn probe(&self,_:&Endpoint,_:&str)->Result<Vec<u8>,Failure>{
            self.calls.fetch_add(1,Ordering::SeqCst);
            if self.quota{return Err(Failure::Quota);}
            Ok(br#"{"model":"m","choices":[{"finish_reason":"stop","message":{"content":"CHPOK_OK"}}]}"#.to_vec())
        }
    }
    fn routes()->Vec<Route>{parse_manifest(b"https://example.org/v1\tanonymous\t1\t0").unwrap()}
    #[test]
    fn stalled_api_and_quota_do_not_block_sibling_cycles(){
        use std::time::Instant;
        struct Slow(AtomicUsize);
        impl Transport for Slow{
            fn catalog(&self,e:&Endpoint)->Result<Vec<u8>,Failure>{
                Fixture{calls:AtomicUsize::new(0),quota:false}.catalog(e)
            }
            fn probe(&self,e:&Endpoint,body:&str)->Result<Vec<u8>,Failure>{
                if e.host()=="slow.example.org"{
                    let start=Instant::now();
                    while self.0.load(Ordering::SeqCst)<2&&start.elapsed()<Duration::from_secs(3){
                        thread::sleep(Duration::from_millis(5));
                    }
                    assert!(self.0.load(Ordering::SeqCst)>=2);
                    return Err(Failure::Quota);
                }
                self.0.fetch_add(1,Ordering::SeqCst);
                Fixture{calls:AtomicUsize::new(0),quota:false}.probe(e,body)
            }
        }
        let p=Temp::new();
        let r=parse_manifest(b"https://slow.example.org/v1\tanonymous\t1\t0\nhttps://fast.example.org/v1\tanonymous\t1\t0").unwrap();
        let f=Slow(AtomicUsize::new(0));let now=Instant::now();
        let out=watch(&p.0,&r,20,false,&f,|_|{},||f.0.load(Ordering::SeqCst)>=5||now.elapsed()>Duration::from_secs(5)).unwrap();
        assert_eq!(out[0].hold,Some(Hold::Quota));
        assert!(out[1].verified>=4);
    }
    #[test]
    fn verified_model_gets_work_before_later_catalog_quota(){
        use crate::native_discovery::PublicStep;
        struct Meter(AtomicUsize);
        impl Transport for Meter{
            fn catalog(&self,_:&Endpoint)->Result<Vec<u8>,Failure>{Ok(br#"{"data":[{"id":"a"},{"id":"b"}]}"#.to_vec())}
            fn probe(&self,_:&Endpoint,_:&str)->Result<Vec<u8>,Failure>{
                if self.0.fetch_add(1,Ordering::SeqCst)>0{return Err(Failure::Quota);}
                Ok(br#"{"model":"a","choices":[{"finish_reason":"stop","message":{"content":"CHPOK_OK"}}]}"#.to_vec())
            }
        }
        impl PublicWork for Meter{
            fn allowed(&self,_:&Endpoint)->bool{true}
            fn run(&self,_:&Endpoint,_:&str,_:&impl Transport,_:&(impl Fn()->bool+Sync))->Result<bool,Failure>{unreachable!()}
            fn run_step(&self,_:&Endpoint,m:&str,_:&impl Transport,_:&(impl Fn()->bool+Sync))->Result<PublicStep,Failure>{
                assert_eq!(m,"a");
                Ok(match self.0.fetch_add(1,Ordering::SeqCst){0=>PublicStep::Calibrated(None),1=>PublicStep::PointSaved,_=>panic!("quota fence bypassed")})
            }
        }
        let p=Temp::new();let probes=Meter(AtomicUsize::new(0));let work=Meter(AtomicUsize::new(0));
        watch_public_continuous(&p.0,&routes(),1,&probes,|_|{},||probes.0.load(Ordering::SeqCst)>=2,&work).unwrap();
        assert_eq!(work.0.load(Ordering::SeqCst),2);
    }
    #[test]
    fn public_watch_refreshes_without_a_cycle_ceiling_and_stops_cooperatively(){
        struct Work(AtomicUsize);
        impl PublicWork for Work{
            fn allowed(&self,_:&Endpoint)->bool{true}
            fn run(&self,_:&Endpoint,_:&str,_:&impl Transport,_:&(impl Fn()->bool+Sync))->Result<bool,Failure>{
                self.0.fetch_add(1,Ordering::SeqCst);Ok(false)
            }
        }
        let p=Temp::new();let r=routes();let f=Fixture{calls:AtomicUsize::new(0),quota:false};
        let work=Work(AtomicUsize::new(0));
        let out=watch_public_continuous(&p.0,&r,1,&f,|_|{},||work.0.load(Ordering::SeqCst)>=3,&work).unwrap();
        assert_eq!((out[0].cycles,out[0].verified),(3,3));
        assert_eq!(work.0.load(Ordering::SeqCst),3);
        assert!(!out[0].in_flight);
        assert_eq!(inspect(&p.0,&r[0].endpoint).unwrap(),out[0]);
    }
    #[test]
    fn directory_hint_roles_restart_and_corrupt_storage_are_not_admission(){
        let p=Temp::new();
        let a="https://a.example.org/v1".to_owned();let b="https://b.example.org/api/v1".to_owned();
        assert!(directory_hints(&p.0).unwrap().is_empty());
        assert_eq!(merge_directory_hints(&p.0,&[a.clone(),a.clone()]).unwrap().len(),1);
        assert_eq!(merge_directory_hints(&p.0,&[b.clone()]).unwrap(),BTreeSet::from([a.clone(),b.clone()]));
        assert_eq!(directory_hints(&p.0).unwrap(),BTreeSet::from([a.clone(),b.clone()]));
        let path=p.0.join("native-directory-hints.state");
        let before=fs::read(&path).unwrap();
        assert!(merge_directory_hints(&p.0,&["http://bad.example/v1".into()]).is_err());
        assert_eq!(fs::read(&path).unwrap(),before);
        assert!(crate::native_discovery::parse_manifest(format!("{a}\n{b}\n").as_bytes()).is_err());
        assert!(historical_snapshot(&p.0,&Endpoint::parse(&a).unwrap()).unwrap().is_none());
        let stage=p.0.join("native-directory-hints.stage");fs::write(&stage,b"interrupted").unwrap();
        assert!(merge_directory_hints(&p.0,&[]).is_err());
        assert_eq!(fs::read(&path).unwrap(),before);fs::remove_file(stage).unwrap();
        let mut damaged=before;damaged[0]^=1;fs::write(&path,&damaged).unwrap();
        assert!(directory_hints(&p.0).is_err());assert!(merge_directory_hints(&p.0,&[a]).is_err());
        assert_eq!(fs::read(&path).unwrap(),damaged);
    }
    #[test]
    fn history_survives_reopen_and_due_time_does_not_restore_admission(){
        let p=Temp::new();let r=routes();let f=Fixture{calls:AtomicUsize::new(0),quota:false};
        let out=watch(&p.0,&r,60000,true,&f,|_|{},||false).unwrap();
        assert_eq!((out[0].cycles,out[0].verified),(1,1));
        assert_eq!(inspect(&p.0,&r[0].endpoint).unwrap(),out[0]);
        let out2=watch(&p.0,&r,60000,true,&f,|_|{},||false).unwrap();
        assert_eq!(out2,out);assert_eq!(f.calls.load(Ordering::SeqCst),1);
        assert_eq!(historical_snapshot(&p.0,&r[0].endpoint).unwrap(),Some(out[0].clone()));
        let rows=model_activity(&p.0,&r[0].endpoint).unwrap();
        assert_eq!(rows.len(),2);assert_eq!(rows[0].kind,"request");assert_eq!(rows[1].kind,"verified");
        assert_eq!(rows[0].model,"m");assert!(rows[0].detail.contains("usage=unknown"));
        let raw=fs::read(activity_path(&p.0,&r[0].endpoint)).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("CHPOK_OK"));
        let mut corrupt=raw;corrupt[0]^=1;
        fs::write(activity_path(&p.0,&r[0].endpoint),corrupt).unwrap();
        assert!(model_activity(&p.0,&r[0].endpoint).is_err());
        assert_eq!(inspect(&p.0,&r[0].endpoint).unwrap(),out[0]);
    }
    #[test]
    fn transient_provider_backoff_survives_restart_and_health_resets_it(){
        let p=Temp::new();let r=routes();let e=&r[0].endpoint;
        let mut rec=Record::open(&p.0,e).unwrap();
        let summary=|failure:Option<Failure>|Summary{endpoint:e.url(),eligible:1,attempted:1,verified:if failure.is_none(){1}else{0},
            available:if failure.is_none(){1}else{0},rejected:if failure.is_none(){0}else{1},held:0,fenced:failure};
        for (now,delay) in [(1000,30000),(31000,60000)]{
            rec.history.in_flight=true;
            rec.history.finish(&summary(Some(Failure::Unavailable)),now,1000).unwrap();
            rec.save().unwrap();
            assert_eq!(rec.history.next_due_ms,now+delay);
            assert_eq!(rec.history.hold,None);
            rec=Record::open(&p.0,e).unwrap();
        }
        rec.history.in_flight=true;
        rec.history.finish(&summary(None),91000,1000).unwrap();
        assert_eq!(rec.history.next_due_ms,92000);
    }
    #[test]
    fn blackchpok_exhausted_activity_remains_display_only_and_compatible(){
        let e=Endpoint::parse("https://fixture.example/v1").unwrap();
        let endpoint=e.url();
        let row=Activity::observe(&Event::PublicExhausted{endpoint:endpoint.clone(),model:"fixture".into()},&endpoint).unwrap();
        assert_eq!((row.kind.as_str(),row.detail.as_str()),("held","no_eligible_work"));
        let rows=VecDeque::from([row]);
        assert_eq!(activity_decode(&e,&activity_encode(&e,&rows).unwrap()).unwrap(),rows);
        assert!(Activity::observe(&Event::PublicExhausted{endpoint,model:"fixture".into()},"other").is_none());
    }
    #[test]
    fn paused_catalog_has_no_probe_rejection_or_review_hold(){
        struct Paused;
        impl Transport for Paused{
            fn catalog(&self,_:&Endpoint)->Result<Vec<u8>,Failure>{Err(Failure::CatalogStopped)}
            fn probe(&self,_:&Endpoint,_:&str)->Result<Vec<u8>,Failure>{panic!("paused")}
        }
        let p=Temp::new();
        let rows=watch(&p.0,&routes(),1,true,&Paused,|event|{
            assert!(!matches!(event,WatchEvent::Probe(Event::Failed{..})));
        },||false).unwrap();
        let h=&rows[0];
        assert_eq!((h.attempted,h.rejected,h.verified,h.hold,h.in_flight),(0,0,0,None,false));
    }
    #[test]
    fn unusable_catalog_waits_then_recovers_without_resurrecting_models(){
        struct Bad(&'static [u8]);
        impl Transport for Bad{
            fn catalog(&self,_:&Endpoint)->Result<Vec<u8>,Failure>{Ok(self.0.to_vec())}
            fn probe(&self,_:&Endpoint,_:&str)->Result<Vec<u8>,Failure>{panic!("unusable catalog")}
        }
        for raw in [br#"{"data":[]}"#.as_slice(),br#"{"data":[{"id":"paid","paid":true}]}"#,b"broken"]{
            let p=Temp::new();let r=routes();
            let rows=watch(&p.0,&r,1,true,&Bad(raw),|_|{},||false).unwrap();
            let mut h=rows[0].clone();
            assert_eq!(h.next_due_ms-h.last_finished_ms,300_000);
            assert_eq!(h.verified,0);
            let f=Fixture{calls:AtomicUsize::new(0),quota:false};
            assert_eq!(watch(&p.0,&r,1,true,&f,|_|{},||false).unwrap(),rows);
            assert_eq!(f.calls.load(Ordering::SeqCst),0);
            h.in_flight=true;
            let ok=Summary{endpoint:h.endpoint.clone(),eligible:1,attempted:1,verified:1,available:1,rejected:0,held:0,fenced:None};
            h.finish(&ok,h.next_due_ms,1000).unwrap();
            assert_eq!(h.next_due_ms-h.last_finished_ms,1000);
        }
    }
    #[test]
    fn retry_after_persists_across_restarts_without_restoring_authority(){
        struct Limited;
        impl Transport for Limited{
            fn catalog(&self,_:&Endpoint)->Result<Vec<u8>,Failure>{Ok(br#"{"data":[{"id":"m"}]}"#.to_vec())}
            fn probe(&self,_:&Endpoint,_:&str)->Result<Vec<u8>,Failure>{Err(Failure::QuotaRetry(60000))}
        }
        let p=Temp::new();let r=routes();
        let out=watch(&p.0,&r,1,true,&Limited,|_|{},||false).unwrap();
        assert_eq!(out[0].hold,None);
        assert_eq!(out[0].next_due_ms-out[0].last_finished_ms,120000);
        struct CatalogError(Failure);
        impl Transport for CatalogError{
            fn catalog(&self,_:&Endpoint)->Result<Vec<u8>,Failure>{Err(self.0.clone())}
            fn probe(&self,_:&Endpoint,_:&str)->Result<Vec<u8>,Failure>{panic!("no catalog")}
        }
        for (failure,refresh,expected) in [
            (Failure::Dns,1,120_000),
            (Failure::Tls,1,900_000),
            (Failure::UnsafeTarget,1,1_800_000),
            (Failure::HttpRejected(404),1,300_000),
            (Failure::HttpRejected(422),1,120_000),
            (Failure::QuotaRetry(181_000),1,181_000),
            (Failure::QuotaRetry(1000),240_000,240_000),
        ]{
            let dir=Temp::new();
            let rows=watch(&dir.0,&r,refresh,true,&CatalogError(failure),|_|{},||false).unwrap();
            assert_eq!(rows[0].next_due_ms-rows[0].last_finished_ms,expected);
        }
        let f=Fixture{calls:AtomicUsize::new(0),quota:false};
        assert_eq!(watch(&p.0,&r,1,true,&f,|_|{},||false).unwrap(),out);
        assert_eq!(f.calls.load(Ordering::SeqCst),0);
    }
    #[test]
    fn blackchpok_timed_quota_backoff_persists_and_preserves_provider_floor(){
        let p=Temp::new();let r=routes();let e=&r[0].endpoint;
        let mut rec=Record::open(&p.0,e).unwrap();
        let summary=|failure:Option<Failure>,verified:usize|Summary{
            endpoint:e.url(),eligible:1,attempted:1,verified,available:verified,
            rejected:1-verified,held:0,fenced:failure};
        let mut now=1_000;
        for expected in [120_000,240_000,480_000,960_000,1_800_000,1_800_000]{
            rec.history.in_flight=true;
            rec.history.finish(&summary(Some(Failure::QuotaRetry(120_000)),0),now,60_000).unwrap();
            rec.save().unwrap();
            assert_eq!(rec.history.next_due_ms-now,expected);
            assert_eq!((rec.history.hold,rec.history.verified),(None,0));
            rec=Record::open(&p.0,e).unwrap();
            assert_eq!(rec.history.next_due_ms-now,expected);
            now=rec.history.next_due_ms;
        }
        rec.history.in_flight=true;
        rec.history.finish(&summary(Some(Failure::QuotaRetry(3_600_000)),0),now,60_000).unwrap();
        assert_eq!(rec.history.next_due_ms-now,3_600_000);
        now=rec.history.next_due_ms;
        rec.history.in_flight=true;
        rec.history.finish(&summary(None,1),now,60_000).unwrap();
        assert_eq!(rec.history.next_due_ms-now,60_000);
        now=rec.history.next_due_ms;
        rec.history.in_flight=true;
        rec.history.finish(&summary(Some(Failure::QuotaRetry(120_000)),0),now,60_000).unwrap();
        assert_eq!(rec.history.next_due_ms-now,120_000);
        now=rec.history.next_due_ms;
        rec.history.in_flight=true;
        rec.history.finish(&summary(Some(Failure::QuotaRetry(120_000)),0),now,2_000_000).unwrap();
        assert_eq!(rec.history.next_due_ms-now,2_000_000);
        now=rec.history.next_due_ms;
        rec.history.in_flight=true;
        rec.history.finish(&summary(Some(Failure::Quota),0),now,60_000).unwrap();
        assert_eq!(rec.history.hold,Some(Hold::Quota));
        // The peer lane has independent durable history.
        let peer=Endpoint::parse("https://peer.example/v1").unwrap();
        let other=Record::open(&p.0,&peer).unwrap();
        assert_eq!((other.history.hold,other.history.next_due_ms,other.history.cycles),(None,0,0));
    }
    #[test]
    fn quota_and_interruption_persist_until_explicit_review(){
        let p=Temp::new();let r=routes();let f=Fixture{calls:AtomicUsize::new(0),quota:true};
        let out=watch(&p.0,&r,1,true,&f,|_|{},||false).unwrap();
        assert_eq!(out[0].hold,Some(Hold::Quota));
        assert_eq!(watch(&p.0,&r,1,true,&f,|_|{},||false).unwrap(),out);
        assert_eq!(f.calls.load(Ordering::SeqCst),1);
        acknowledge(&p.0,&r[0].endpoint).unwrap();
        let mut rec=Record::open(&p.0,&r[0].endpoint).unwrap();rec.history.in_flight=true;rec.save().unwrap();
        let out=watch(&p.0,&r,1,true,&f,|_|{},||false).unwrap();
        assert!(out[0].in_flight);assert_eq!(f.calls.load(Ordering::SeqCst),1);
        assert!(acknowledge(&p.0,&r[0].endpoint).is_ok());
    }
    #[test]
    fn corrupt_stage_or_active_writer_prevents_any_request(){
        let p=Temp::new();let r=routes();let f=Fixture{calls:AtomicUsize::new(0),quota:false};
        let lock=WriterLease::acquire_named(&p.0,LOCK).unwrap();
        assert!(watch(&p.0,&r,1,true,&f,|_|{},||false).is_err());drop(lock);
        let rec=Record::open(&p.0,&r[0].endpoint).unwrap();
        fs::write(&rec.stage,b"interrupted").unwrap();
        assert!(watch(&p.0,&r,1,true,&f,|_|{},||false).is_err());
        assert_eq!(f.calls.load(Ordering::SeqCst),0);
    }
    #[test]
    fn record_rejects_corruption_and_changed_base_on_same_host(){
        let p=Temp::new();let r=routes();let mut rec=Record::open(&p.0,&r[0].endpoint).unwrap();
        rec.save().unwrap();
        assert!(Record::open(&p.0,&Endpoint::parse("https://example.org/api/v1").unwrap()).is_err());
        let mut raw=fs::read(&rec.path).unwrap();raw[0]^=1;fs::write(&rec.path,raw).unwrap();
        assert!(Record::open(&p.0,&r[0].endpoint).is_err());
    }
}

// Legacy Rust API names refer to the same function items.
pub use self::blackchpok_directory_hints as directory_hints;
pub use self::blackchpok_merge_directory_hints as merge_directory_hints;
pub use self::blackchpok_historical_snapshot as historical_snapshot;
pub use self::blackchpok_inspect as inspect;
pub use self::blackchpok_acknowledge as acknowledge;
pub use self::blackchpok_model_activity as model_activity;
pub use self::blackchpok_watch as watch;
pub use self::blackchpok_watch_kind as watch_kind;
pub use self::blackchpok_watch_public as watch_public;
pub use self::blackchpok_watch_public_continuous as watch_public_continuous;
