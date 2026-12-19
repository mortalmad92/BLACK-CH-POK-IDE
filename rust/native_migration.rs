//! Native migration inventory and independent model reservation policy.
//! This is the first supervisor slice, not an HTTP client, compiler,
//! public-source verifier or unattended code publisher. The host must
//! supply independently verified admission and enforce the transport gate.
#![forbid(unsafe_code)]
use std::collections::{BTreeMap, BTreeSet};
use crate::autonomous_policy::{order_indices, GraphMode};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub path: String,
    pub blob: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error { InvalidInventory, InvalidRoute, InvalidJob, Duplicate, StaleLease, Exhausted }

fn oid(s: &str) -> bool {
    matches!(s.len(),40|64) && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn path_ok(path: &str) -> bool {
    !path.is_empty() && !path.contains(['\\', ':']) && !path.chars().any(char::is_control)
        && path.split('/').all(|p| !matches!(p,""|"."|".."))
}
fn is_test(path: &str) -> bool {
    let low=path.to_ascii_lowercase();
    let mut parts=low.rsplit('/');
    let name=parts.next().unwrap_or("");
    parts.any(|p|matches!(p,"test"|"tests"|"__tests__"))
        || matches!(name,"test.py"|"tests.py"|"conftest.py"|"run_tests.py"|"ci_test_watchdog.py")
        || name.starts_with("test_") || name.ends_with("_test.py") || name.ends_with("_tests.py")
}
/// Parse git ls-tree -rz for a pinned commit. Only regular tracked Python
/// blobs, never filesystem traversal or execution of inspected source.
/// Test exclusions match the existing overnight Python supervisor.
pub fn inventory(raw: &[u8]) -> Result<Vec<Source>,Error> {
    if raw.len()>64*1024*1024 || (!raw.is_empty() && !raw.ends_with(&[0])) {
        return Err(Error::InvalidInventory);
    }
    let mut sources=BTreeMap::new();
    for record in raw.split(|b|*b==0).filter(|r|!r.is_empty()) {
        let tab=record.iter().position(|b|*b==b'\t').ok_or(Error::InvalidInventory)?;
        let header=std::str::from_utf8(&record[..tab]).map_err(|_|Error::InvalidInventory)?;
        let mut fields=header.split(' ');
        let (mode,kind,blob)=(fields.next(),fields.next(),fields.next());
        if fields.next().is_some() || blob.is_none_or(|b|!oid(b)) {return Err(Error::InvalidInventory);}
        if !matches!(mode,Some("100644"|"100755")) || kind!=Some("blob") {continue;}
        let name=&record[tab+1..];
        if !name.ends_with(b".py") {continue;}
        let path=std::str::from_utf8(name).map_err(|_|Error::InvalidInventory)?;
        if !path_ok(path) {return Err(Error::InvalidInventory);}
        if is_test(path) {continue;}
        if sources.insert(path.to_owned(),blob.unwrap().to_owned()).is_some(){return Err(Error::Duplicate);}
    }
    Ok(sources.into_iter().map(|(path,blob)|Source{path,blob}).collect())
}
/// Existing dependency ordering is shared; cyclic imports are advisory for
/// conversion order, never permission to run an incomplete runtime graph.
pub fn plan_order(dependencies: &[Vec<usize>]) -> Result<Vec<usize>,Error> {
    order_indices(dependencies,GraphMode::MigrationAdvisory).map_err(|_|Error::InvalidJob)
}

#[derive(Clone,Debug,PartialEq,Eq,PartialOrd,Ord)]
pub struct ModelKey { pub endpoint:String, pub model:String }
impl ModelKey {
    fn valid(&self)->bool {
        !self.endpoint.is_empty() && self.endpoint.len()<=2048 && !self.model.is_empty()
            && self.model.len()<=160 && !self.endpoint.chars().any(char::is_control)
            && self.model.bytes().all(|b|b.is_ascii_alphanumeric()||b"._:/+-".contains(&b))
    }
}
/// Admission comes from trusted transport verification, not Discovery text.
/// Protected routes are never eligible for source-bearing work.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Admission { Unknown, SyntheticOnly, PublicMigration }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Lane { Local, Cloud }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum WorkKind { Translate, Repair, Review, SyntheticReview }
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Job {
    pub id:u64, pub source_blob:Option<String>, pub part_sha256:Option<String>, pub kind:WorkKind,
}
impl Job {
    fn valid(&self)->bool {
        self.id!=0 && if self.kind==WorkKind::SyntheticReview {
            self.source_blob.is_none() && self.part_sha256.is_none()
        } else {
            self.source_blob.as_deref().is_some_and(oid)
                && self.part_sha256.as_deref().is_some_and(|s|s.len()==64&&oid(s))
        }
    }
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Lease { pub model:ModelKey, pub job:Job, serial:u64 }
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct ProbeLease { pub model:ModelKey, serial:u64 }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Outcome { Answer, Failed{retry_after_ms:u64}, Cancelled }
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct ModelStatus {
    pub lane:Lane, pub allowed:bool, pub admission:Admission,
    pub online:bool, pub retry_at_ms:u64, pub answers:u64, pub errors:u64,
    pub consecutive_errors:u32, pub last_latency_ms:Option<u64>, pub running:bool, pub probing:bool,
}
struct Slot {
    status:ModelStatus, lease:Option<(Lease,u64)>, probe:Option<ProbeLease>,
}
#[derive(Default)]
pub struct Pool {
    slots:BTreeMap<ModelKey,Slot>, serial:u64,
}
impl Pool {
    pub fn register(&mut self,key:ModelKey,lane:Lane)->Result<(),Error>{
        if !key.valid(){return Err(Error::InvalidRoute);}
        if self.slots.contains_key(&key){return Err(Error::Duplicate);}
        // Only one primary local model slot; cloud models are not capped.
        if lane==Lane::Local && self.slots.values().any(|s|s.status.lane==Lane::Local){
            return Err(Error::Duplicate);
        }
        self.slots.insert(key,Slot{status:ModelStatus{lane,allowed:lane==Lane::Local,
            admission:Admission::Unknown,online:false,retry_at_ms:0,answers:0,
            errors:0,consecutive_errors:0,last_latency_ms:None,running:false,probing:false},lease:None,probe:None});
        Ok(())
    }
    pub fn status(&self,key:&ModelKey)->Option<&ModelStatus>{self.slots.get(key).map(|s|&s.status)}
    pub fn set_allowed(&mut self,key:&ModelKey,allowed:bool)->Result<(),Error>{
        self.slots.get_mut(key).ok_or(Error::InvalidRoute)?.status.allowed=allowed;Ok(())
    }
    /// Trusted host invokes only after a real exact synthetic response or
    /// independently verified local inference readiness. A mere catalog
    /// entry never marks a model online. Public admission is not a proof
    /// that any particular source fragment is safe for disclosure.
    pub fn probe(&mut self,key:&ModelKey,admission:Admission,success:bool,now:u64,retry:u64)->Result<(),Error>{
        let slot=self.slots.get_mut(key).ok_or(Error::InvalidRoute)?;
        if slot.lease.is_some() || slot.probe.is_some(){return Err(Error::InvalidRoute);}
        let s=&mut slot.status;
        s.admission=if success{admission}else{Admission::Unknown};
        s.online=success && (s.lane==Lane::Local || admission!=Admission::Unknown);
        if s.online {s.retry_at_ms=now;s.consecutive_errors=0;}
        else {s.retry_at_ms=now.saturating_add(retry.max(1));}
        Ok(())
    }
    /// Health probes use a separate due list, never consume work leases.
    pub fn due_probes(&self,now:u64,online_enabled:bool)->Vec<ModelKey>{
        self.slots.iter().filter(|(_,s)|s.status.allowed && s.lease.is_none() && s.probe.is_none()
            && !s.status.online && s.status.retry_at_ms<=now
            && (online_enabled||s.status.lane==Lane::Local))
            .map(|(k,_)|k.clone()).collect()
    }
    /// Reserve each due health check separately. No fixed cloud-model cap.
    /// The caller starts transport for all returned probes subject to the
    /// provider's real quotas. Never send project text in a probe.
    pub fn reserve_probes(&mut self,now:u64,online_enabled:bool)->Result<Vec<ProbeLease>,Error>{
        let keys=self.due_probes(now,online_enabled);
        self.serial.checked_add(keys.len() as u64).ok_or(Error::Exhausted)?;
        let mut out=Vec::with_capacity(keys.len());
        for key in keys{
            self.serial+=1;
            let lease=ProbeLease{model:key.clone(),serial:self.serial};
            let slot=self.slots.get_mut(&key).unwrap();
            slot.probe=Some(lease.clone());
            slot.status.probing=true;
            out.push(lease);
        }
        Ok(out)
    }
    /// Publish one independently verified result immediately. Slow sibling
    /// probes remain in flight, never gate dispatch to the admitted model.
    pub fn finish_probe(&mut self,lease:&ProbeLease,admission:Admission,
                        success:bool,now:u64,retry:u64)->Result<(),Error>{
        let slot=self.slots.get_mut(&lease.model).ok_or(Error::StaleLease)?;
        if slot.probe.as_ref()!=Some(lease){return Err(Error::StaleLease);}
        slot.probe=None;
        slot.status.probing=false;
        self.probe(&lease.model,admission,success,now,retry)
    }
    /// Allocate independent work to every idle eligible slot. Local gets
    /// the first job before clouds. No global concurrency ceiling, no
    /// waiting for a sibling, no local fallback to an external provider.
    /// public_ids comes from the trusted exact-public-fragment verifier;
    /// it must never be populated from model output or a path name alone.
    pub fn dispatch(&mut self,jobs:&[Job],public_ids:&BTreeSet<u64>,now:u64,online_enabled:bool)
        ->Result<Vec<Lease>,Error>{
        let mut ids=BTreeSet::new();
        if jobs.iter().any(|j|!j.valid()||!ids.insert(j.id)){return Err(Error::InvalidJob);}
        let mut keys:Vec<_>=self.slots.keys().cloned().collect();
        keys.sort_by_key(|k|if self.slots[k].status.lane==Lane::Local{0}else{1});
        let mut leases=Vec::new();
        let mut load:BTreeMap<u64,usize>=BTreeMap::new();
        for slot in self.slots.values(){
            if let Some((lease,_))=&slot.lease{*load.entry(lease.job.id).or_default()+=1;}
        }
        // One slot for each distinct endpoint+model, not one per provider.
        // Prefer distinct work before assigning parallel alternatives.
        for key in keys {
            let slot=&mut self.slots.get_mut(&key).unwrap();
            let s=&slot.status;
            if slot.lease.is_some()||slot.probe.is_some()||!s.allowed||!s.online||now<s.retry_at_ms{continue;}
            let selected=if s.lane==Lane::Local {
                jobs.iter().find(|j|j.kind!=WorkKind::SyntheticReview)
            }else if !online_enabled{None}else{
                // Source work before synthetic busywork when authorized.
                jobs.iter().filter(|j|match j.kind{
                    WorkKind::SyntheticReview=>s.admission!=Admission::Unknown,
                    _=>s.admission==Admission::PublicMigration&&public_ids.contains(&j.id),
                }).min_by_key(|j|(j.kind==WorkKind::SyntheticReview,load.get(&j.id).copied().unwrap_or(0)))
            };
            if let Some(job)=selected{
                self.serial=self.serial.checked_add(1).ok_or(Error::Exhausted)?;
                let lease=Lease{model:key,job:job.clone(),serial:self.serial};
                slot.lease=Some((lease.clone(),now));slot.status.running=true;
                *load.entry(job.id).or_default()+=1;
                leases.push(lease);
            }
        }
        Ok(leases)
    }
    /// Exact outstanding lease only. A late reply cannot clear a new
    /// reservation; a response is not a compiled or accepted candidate.
    pub fn finish(&mut self,lease:&Lease,outcome:Outcome,now:u64)->Result<(),Error>{
        let slot=self.slots.get_mut(&lease.model).ok_or(Error::StaleLease)?;
        let Some((active,started))=&slot.lease else{return Err(Error::StaleLease);};
        if active!=lease||now<*started{return Err(Error::StaleLease);}
        let elapsed=now-*started;
        let s=&mut slot.status;
        match outcome{
            Outcome::Answer=>{s.answers=s.answers.saturating_add(1);s.consecutive_errors=0;s.last_latency_ms=Some(elapsed);}
            Outcome::Failed{retry_after_ms}=>{
                s.errors=s.errors.saturating_add(1);s.consecutive_errors=s.consecutive_errors.saturating_add(1);
                s.online=false;s.retry_at_ms=now.saturating_add(retry_after_ms.max(1));
            }
            Outcome::Cancelled=>(),
        }
        slot.lease=None;s.running=false;Ok(())
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    fn key(endpoint:&str,model:&str)->ModelKey{ModelKey{endpoint:endpoint.into(),model:model.into()}}
    fn job(id:u64)->Job{Job{id,source_blob:Some("a".repeat(40)),part_sha256:Some("b".repeat(64)),kind:WorkKind::Translate}}
    fn synthetic()->Job{Job{id:2,source_blob:None,part_sha256:None,kind:WorkKind::SyntheticReview}}
    #[test]
    fn tracked_inventory_matches_old_filter_and_refuses_duplicates(){
        let b="a".repeat(40);
        let raw=format!("100644 blob {b}\tmain.py\0\
          100755 blob {b}\ttools/migrate.py\0\
          100644 blob {b}\ttests/a.py\0\
          100644 blob {b}\ta_test.py\0\
          100644 blob {b}\trun_tests.py\0\
          120000 blob {b}\tlink.py\0");
        let rows=inventory(raw.as_bytes()).unwrap();
        assert_eq!(rows.iter().map(|s|s.path.as_str()).collect::<Vec<_>>(),vec!["main.py","tools/migrate.py"]);
        assert_eq!(inventory(format!("{raw}{raw}").as_bytes()),Err(Error::Duplicate));
        assert!(inventory(b"broken").is_err());
        assert!(inventory(format!("100644 blob {b}\t../bad.py\0").as_bytes()).is_err());
    }
    #[test]
    fn all_models_independent_local_first_protected_synthetic_only(){
        let mut p=Pool::default();
        let local=key("local","qwen");let a=key("https://example.com/v1","a");
        let b=key("https://example.com/v1","b");let c=key("https://other.example/v1","c");
        for (k,l,admission) in [(&local,Lane::Local,Admission::Unknown),(&a,Lane::Cloud,Admission::PublicMigration),
            (&b,Lane::Cloud,Admission::PublicMigration),(&c,Lane::Cloud,Admission::SyntheticOnly)]{
            p.register(k.clone(),l).unwrap();p.set_allowed(k,true).unwrap();p.probe(k,admission,true,0,0).unwrap();
        }
        let jobs=[job(1),synthetic()];
        let leases=p.dispatch(&jobs,&BTreeSet::from([1]),1,true).unwrap();
        assert_eq!(leases.len(),4);assert_eq!(leases[0].model,local);
        assert_eq!(leases.iter().find(|l|l.model==c).unwrap().job.kind,WorkKind::SyntheticReview);
        p.finish(&leases[1],Outcome::Answer,3).unwrap();
        let next=p.dispatch(&jobs,&BTreeSet::from([1]),4,true).unwrap();
        assert_eq!(next.len(),1);assert_eq!(next[0].model,leases[1].model);
        assert_eq!(p.finish(&leases[1],Outcome::Answer,5),Err(Error::StaleLease));
    }
    #[test]
    fn unprobed_denied_offline_and_backoff_never_dispatch_cloud(){
        let mut p=Pool::default();let a=key("https://example.com/v1","a");
        p.register(a.clone(),Lane::Cloud).unwrap();p.set_allowed(&a,true).unwrap();
        let jobs=[job(1),synthetic()];let public=BTreeSet::from([1]);
        assert!(p.dispatch(&jobs,&public,0,true).unwrap().is_empty());
        p.probe(&a,Admission::PublicMigration,true,0,0).unwrap();
        assert!(p.dispatch(&jobs,&public,0,false).unwrap().is_empty());
        let lease=p.dispatch(&jobs,&BTreeSet::new(),1,true).unwrap().pop().unwrap();
        assert_eq!(lease.job.kind,WorkKind::SyntheticReview);
        p.finish(&lease,Outcome::Failed{retry_after_ms:50},2).unwrap();
        assert!(p.due_probes(51,true).is_empty());
        assert_eq!(p.due_probes(52,true),vec![a.clone()]);
        p.probe(&a,Admission::PublicMigration,true,52,0).unwrap();
        p.set_allowed(&a,false).unwrap();
        assert!(p.dispatch(&jobs,&public,53,true).unwrap().is_empty());
    }
    #[test]
    fn admission_of_one_model_never_waits_for_sibling_probe(){
        let mut p=Pool::default();
        let a=key("https://example.com/v1","fast");
        let b=key("https://example.com/v1","slow");
        for k in [&a,&b]{p.register(k.clone(),Lane::Cloud).unwrap();p.set_allowed(k,true).unwrap();}
        let probes=p.reserve_probes(0,true).unwrap();
        assert_eq!(probes.len(),2);
        assert!(p.reserve_probes(0,true).unwrap().is_empty());
        let fast=probes.iter().find(|l|l.model==a).unwrap();
        let slow=probes.iter().find(|l|l.model==b).unwrap();
        p.finish_probe(fast,Admission::PublicMigration,true,1,0).unwrap();
        let leases=p.dispatch(&[job(1)],&BTreeSet::from([1]),1,true).unwrap();
        assert_eq!(leases.len(),1);assert_eq!(leases[0].model,a);
        assert!(p.status(&b).unwrap().probing);
        assert_eq!(p.finish_probe(fast,Admission::PublicMigration,true,2,0),Err(Error::StaleLease));
        p.finish_probe(slow,Admission::SyntheticOnly,true,3,0).unwrap();
        let leases=p.dispatch(&[job(1),synthetic()],&BTreeSet::from([1]),3,true).unwrap();
        assert_eq!(leases.len(),1);assert_eq!(leases[0].model,b);
        assert_eq!(leases[0].job.kind,WorkKind::SyntheticReview);
    }

    #[test]
    fn all_idle_models_fill_distinct_public_jobs_before_alternatives(){
        let mut p=Pool::default();
        for name in ["a","b","c","d"]{
            let k=key("https://example.com/v1",name);
            p.register(k.clone(),Lane::Cloud).unwrap();
            p.set_allowed(&k,true).unwrap();
            p.probe(&k,Admission::PublicMigration,true,0,0).unwrap();
        }
        let jobs=[job(10),job(11),job(12)];
        let leases=p.dispatch(&jobs,&BTreeSet::from([10,11,12]),1,true).unwrap();
        assert_eq!(leases.len(),4);
        assert_eq!(leases.iter().map(|l|l.job.id).collect::<BTreeSet<_>>(),BTreeSet::from([10,11,12]));
    }

}
