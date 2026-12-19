//! One native, resumable local migration sweep. The original source and
//! every draft/repair remain immutable. Metadata compilation is not parity.
//! Actual model/isolated compiler are supplied by trusted host adapters.
#![forbid(unsafe_code)]
use crate::{native_migration::Source,native_migration_drafts::{Store,Status},
    native_local_model::{Completion,Error as ModelError},
    native_migration_compiler::{Receipt,State,Error as CompilerError}};
use std::io;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Phase { Generating, Drafted, Compiling, Repairing, RepairDrafted, MetadataReady, Held, Failed }
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Event { pub index:usize,pub total:usize,pub path:String,pub phase:Phase }
#[derive(Default,Clone,Debug,PartialEq,Eq)]
pub struct Report { pub total:usize,pub visited:usize,pub drafted:usize,pub metadata_ready:usize,
    pub repaired:usize,pub held:usize,pub failed:usize,pub stopped:bool }
impl Report{
    pub fn complete(&self)->bool{!self.stopped&&self.visited==self.total&&self.metadata_ready==self.total}
}
#[derive(Debug)]
pub enum Error{Storage(io::Error),Model(ModelError),Compiler(CompilerError),InvalidConfig}
impl From<io::Error> for Error{fn from(e:io::Error)->Self{Self::Storage(e)}}
pub trait Model {
    fn translate(&self,source:&str)->Result<Completion,ModelError>;
    fn repair(&self,source:&str,draft:&str,receipt:&Receipt)->Result<Completion,ModelError>;
}
pub trait Compiler {
    fn image(&self)->&str;
    fn check(&mut self,source:&str)->Result<Receipt,CompilerError>;
}
fn model_fatal(e:ModelError)->bool{
    matches!(e,ModelError::Unavailable|ModelError::WrongModel|ModelError::Cancelled)
}
/// Each eligible file advances immediately through its own stages. Reuse
/// exact receipts; do not recompile a retained successful candidate.
/// One explicit repair alternative per failed original per sweep. A later
/// attempt may try another repair, with no arbitrary total attempt ceiling.
pub fn run(store:&Store,model:&impl Model,compiler:&mut impl Compiler,attempt:u64,
    mut source:impl FnMut(&Source)->Result<String,io::Error>,stop:impl Fn()->bool,
    mut emit:impl FnMut(Event))->Result<Report,Error>{
    if attempt==0{return Err(Error::InvalidConfig);}
    let image=compiler.image().to_owned();
    let mut report=Report{total:store.sources().len(),..Default::default()};
    for (i,s) in store.sources().iter().enumerate(){
        if stop(){report.stopped=true;break;}
        report.visited+=1;
        let mut event=|phase|emit(Event{index:i+1,total:store.sources().len(),path:s.path.clone(),phase});
        let mut original=None;
        match store.status(i)?{
            Status::ReviewRequired=>{report.held+=1;event(Phase::Held);continue;},
            Status::VerifiedDraft=>(),
            Status::Pending=>{
                let code=match source(s){
                    Ok(c) if !c.trim().is_empty()&&!c.contains('\0')=>c,
                    _=>{report.held+=1;event(Phase::Held);continue;},
                };
                if stop(){report.stopped=true;break;}
                store.begin(i)?;
                event(Phase::Generating);
                match model.translate(&code){
                    Ok(result)=>{store.finish(i,&result)?;report.drafted+=1;event(Phase::Drafted);},
                    Err(e) if model_fatal(e)=>return Err(Error::Model(e)),
                    Err(_)=>{report.held+=1;event(Phase::Held);continue;},
                }
                original=Some(code);
            }
        }
        if stop(){report.stopped=true;break;}
        let draft=store.verified_draft(i)?;
        let receipt=match store.compile_receipt(i,&image)?{
            Some(r)=>r,
            None=>{
                event(Phase::Compiling);
                match compiler.check(&draft){
                    Ok(r) if r.state!=State::Blocked=>{store.save_compile_receipt(i,&r)?;r},
                    Ok(_)|Err(CompilerError::Policy)=>{report.held+=1;event(Phase::Held);continue;},
                    Err(e)=>return Err(Error::Compiler(e)),
                }
            }
        };
        match receipt.state{
            State::Compiled=>{report.metadata_ready+=1;event(Phase::MetadataReady);continue;},
            State::Blocked=>{report.held+=1;event(Phase::Held);continue;},
            State::Failed=>(),
        }
        if store.compiled_repair(i,&image)?.is_some(){
            report.metadata_ready+=1;report.repaired+=1;event(Phase::MetadataReady);continue;
        }
        match store.repair_status(i,&image,attempt)?{
            Status::VerifiedDraft=>{report.failed+=1;event(Phase::Failed);continue;},
            Status::ReviewRequired=>{report.held+=1;event(Phase::Held);continue;},
            Status::Pending=>(),
        }
        let code=match original{
            Some(c)=>c,
            None=>match source(s){
                Ok(c) if !c.trim().is_empty()&&!c.contains('\0')=>c,
                _=>{report.held+=1;event(Phase::Held);continue;},
            },
        };
        if stop(){report.stopped=true;break;}
        store.begin_repair(i,&image,attempt)?;
        event(Phase::Repairing);
        let repaired=match model.repair(&code,&draft,&receipt){
            Ok(r)=>r,
            Err(e) if model_fatal(e)=>return Err(Error::Model(e)),
            Err(_)=>{report.held+=1;event(Phase::Held);continue;},
        };
        store.save_repair_draft(i,&image,attempt,&repaired)?;
        event(Phase::RepairDrafted);
        if stop(){report.stopped=true;break;}
        event(Phase::Compiling);
        match compiler.check(&repaired.text){
            Ok(r) if r.state!=State::Blocked=>{
                store.finish_repair(i,&image,attempt,&r)?;
                if r.state==State::Compiled{report.repaired+=1;report.metadata_ready+=1;event(Phase::MetadataReady);}
                else{report.failed+=1;event(Phase::Failed);}
            },
            Ok(_)|Err(CompilerError::Policy)=>{report.held+=1;event(Phase::Held);},
            Err(e)=>return Err(Error::Compiler(e)),
        }
    }
    Ok(report)
}
#[cfg(test)]
mod tests{
    use super::*;
    use crate::native_migration_compiler::sha256;
    use std::{cell::Cell,path::PathBuf,fs};
    struct Temp(PathBuf);
    impl Temp{fn new()->Self{
        static N:std::sync::atomic::AtomicUsize=std::sync::atomic::AtomicUsize::new(0);
        let p=std::env::temp_dir().join(format!("chpok-pipeline-{}-{}-{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
            N.fetch_add(1,std::sync::atomic::Ordering::Relaxed)));
        fs::create_dir(&p).unwrap();Self(p)
    }}
    impl Drop for Temp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    struct Fixture{calls:Cell<usize>,fail:bool}
    fn completion(text:&str)->Completion{Completion{text:text.into(),prompt_tokens:30,generated_tokens:10,output_budget:100}}
    impl Model for Fixture{
        fn translate(&self,_:&str)->Result<Completion,ModelError>{
            self.calls.set(self.calls.get()+1);Ok(completion("fn f()->i32 { false }"))
        }
        fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{
            self.calls.set(self.calls.get()+1);Ok(completion(if self.fail{"fn f()->i32 { true }"}else{"fn f()->i32 { 1 }"}))
        }
    }
    struct Checker{image:String,calls:usize}
    impl Compiler for Checker{
        fn image(&self)->&str{&self.image}
        fn check(&mut self,s:&str)->Result<Receipt,CompilerError>{
            self.calls+=1;let ok=s.contains("{ 1 }");
            Ok(Receipt{sha256:sha256(s.as_bytes()),image:self.image.clone(),
                state:if ok{State::Compiled}else{State::Failed},codes:if ok{vec![]}else{vec!["E0308".into()]}})
        }
    }
    fn sources()->Vec<Source>{vec![Source{path:"a.py".into(),blob:"a".repeat(40)}]}
    fn checker()->Checker{Checker{image:format!("sha256:{}","a".repeat(64)),calls:0}}
    fn read(_: &Source)->io::Result<String>{Ok("def f(): return 1".into())}
    #[test]
    fn one_sweep_repairs_and_restart_reuses_success_across_attempts(){
        let p=Temp::new();let store=Store::open(&p.0,&"c".repeat(40),&sources()).unwrap();
        let model=Fixture{calls:Cell::new(0),fail:false};let mut compiler=checker();let mut events=vec![];
        let first=run(&store,&model,&mut compiler,1,read,||false,|e|events.push(e.phase)).unwrap();
        assert!(first.complete());assert_eq!((first.drafted,first.repaired),(1,1));
        assert_eq!(events,vec![Phase::Generating,Phase::Drafted,Phase::Compiling,Phase::Repairing,Phase::RepairDrafted,Phase::Compiling,Phase::MetadataReady]);
        assert_eq!((model.calls.get(),compiler.calls),(2,2));
        let second=run(&store,&model,&mut compiler,2,read,||false,|_|{}).unwrap();
        assert!(second.complete());assert_eq!((model.calls.get(),compiler.calls),(2,2));
        assert_eq!(store.verified_draft(0).unwrap(),"fn f()->i32 { false }");
    }
    #[test]
    fn failed_attempt_is_not_repeated_and_new_attempt_can_repair(){
        let p=Temp::new();let store=Store::open(&p.0,&"c".repeat(40),&sources()).unwrap();
        let model=Fixture{calls:Cell::new(0),fail:true};let mut compiler=checker();
        let a=run(&store,&model,&mut compiler,1,read,||false,|_|{}).unwrap();
        assert_eq!(a.failed,1);assert!(!a.complete());
        let b=run(&store,&model,&mut compiler,1,read,||false,|_|{}).unwrap();
        assert_eq!(b.failed,1);assert_eq!(model.calls.get(),2);
        let good=Fixture{calls:Cell::new(0),fail:false};
        assert!(run(&store,&good,&mut compiler,2,read,||false,|_|{}).unwrap().complete());
        assert_eq!(good.calls.get(),1);
    }
    #[test]
    fn interrupted_intent_is_held_and_stop_prevents_dispatch(){
        let p=Temp::new();let store=Store::open(&p.0,&"c".repeat(40),&sources()).unwrap();
        let model=Fixture{calls:Cell::new(0),fail:false};let mut compiler=checker();
        assert!(run(&store,&model,&mut compiler,1,read,||true,|_|{}).unwrap().stopped);
        store.begin(0).unwrap();
        let report=run(&store,&model,&mut compiler,1,read,||false,|_|{}).unwrap();
        assert_eq!(report.held,1);assert_eq!((model.calls.get(),compiler.calls),(0,0));assert!(!report.complete());
    }
}
