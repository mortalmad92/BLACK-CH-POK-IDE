//! One native, resumable local migration sweep. The original source and
//! every draft/repair remain immutable. Metadata compilation is not parity.
//! Actual model/isolated compiler are supplied by trusted host adapters.
#![forbid(unsafe_code)]
use crate::{native_migration::Source,native_migration_drafts::{Store,Status},
    native_local_model::{Completion,Error as ModelError},
    native_migration_compiler::{Receipt,State,Error as CompilerError}};
use std::io;
use crate::{native_module_migration::SourceSchedule,native_migration_point::{RepairStrategy,GenerationStrategy}};
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Phase { Generating, Chunking, ChunkSaved, AwaitingDraft, Drafted, DraftRecovered, Compiling, Repairing, RepairDrafted, MetadataReady, Held, CompilerIncomplete, EvidenceHeld, Failed, DuplicateRepair, RepairFocused, RepairTraceContract, RepairFreshBase, RepairTypeFlow, RepairMinimalAlternative, ModelInvalidResponse, ModelContextFull, ModelTruncated, DependencyReview, InterfaceReview, InterfaceFailed, MachineRepairDrafted, GenerateDirect, GenerateContractFirst, GenerateStructureFirst, GenerateCompact }
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Event { pub index:usize,pub total:usize,pub path:String,pub phase:Phase }
#[derive(Default,Clone,Debug,PartialEq,Eq)]
pub struct Report { pub total:usize,pub visited:usize,pub drafted:usize,pub metadata_ready:usize,
    pub repaired:usize,pub held:usize,pub pending:usize,pub failed:usize,pub stopped:bool }
impl Report{
    pub fn complete(&self)->bool{!self.stopped&&self.visited==self.total&&self.metadata_ready==self.total}
}
#[derive(Debug)]
pub enum Error{Storage(io::Error),Model(ModelError),Compiler(CompilerError),InvalidConfig}
impl From<io::Error> for Error{fn from(e:io::Error)->Self{Self::Storage(e)}}
/// SR-10: distinguish a controller-requested stop from incomplete work.
/// Only an exact plain operator marker plus a clear compiler fence permits
/// a normal stop; an uncertain Guardian cleanup always requires review.
/// Fixtures: stop_marker_and_backoff_are_bounded_and_fail_closed.
pub fn blackchpok_clean_operator_stop(profile:&std::path::Path)->bool{
    crate::native_migration_drafts::read(&profile.join("STOP-MIGRATION"),128).ok().flatten().as_deref()==Some(b"Operator requested stop.\n")&&
        matches!(std::fs::symlink_metadata(profile.join("native-compiler.inflight")),Err(e) if e.kind()==io::ErrorKind::NotFound)
}
pub fn blackchpok_cancelled(error:&Error)->bool{
    matches!(error,Error::Model(ModelError::Cancelled)|Error::Compiler(CompilerError::Cancelled))
}
/// Bounded backoff for a round without a new original or more verified
/// metadata. Failed compilations do not bypass pacing. Retry indefinitely
/// with the existing durable round identities and cancellation checks.
pub fn blackchpok_next_round_wait(idle:&mut u64,progress:bool)->Option<u64>{
    if progress{*idle=30;None}else{
        let seconds=(*idle).clamp(30,300);
        *idle=(seconds*2).min(300);
        Some(seconds)
    }
}
pub trait Model {
    fn translate(&self,source:&str)->Result<Completion,ModelError>;
    fn translate_with_strategy(&self,source:&str,strategy:GenerationStrategy)->Result<Completion,ModelError>{
        let _=strategy;self.translate(source)
    }
    fn translate_part(&self,source:&str,strategy:GenerationStrategy,_context:&str)->Result<Completion,ModelError>{
        self.translate_with_strategy(source,strategy)
    }
    fn repair(&self,source:&str,draft:&str,receipt:&Receipt)->Result<Completion,ModelError>;
    /// Optional review-only repair capability, never imply compiler failure.
    fn review_compiled(&self,_source:&str,_draft:&str,_receipt:&Receipt)->Result<Completion,ModelError>{
        Err(ModelError::InvalidConfig)
    }
    fn repair_with_strategy(&self,source:&str,draft:&str,receipt:&Receipt,strategy:RepairStrategy)->Result<Completion,ModelError>{
        let _=strategy;self.repair(source,draft,receipt)
    }
    /// Optional exact linked diagnostics. Existing adapters keep their
    /// standalone contract; only the local migration adapter consumes this.
    fn repair_with_interface(&self,source:&str,draft:&str,receipt:&Receipt,strategy:RepairStrategy,
        _linked:Option<&crate::native_module_migration::InterfaceDiagnostics>)->Result<Completion,ModelError>{
        self.repair_with_strategy(source,draft,receipt,strategy)
    }
}
fn model_phase(e:ModelError)->Phase{
    match e{ModelError::InvalidResponse=>Phase::ModelInvalidResponse,ModelError::ContextFull=>Phase::ModelContextFull,
        ModelError::Truncated=>Phase::ModelTruncated,_=>Phase::Held}
}
fn strategy_phase(s:RepairStrategy)->Phase{
    match s{RepairStrategy::Focused=>Phase::RepairFocused,RepairStrategy::TraceContract=>Phase::RepairTraceContract,
        RepairStrategy::FreshBase=>Phase::RepairFreshBase,RepairStrategy::TypeFlow=>Phase::RepairTypeFlow,
        RepairStrategy::MinimalAlternative=>Phase::RepairMinimalAlternative}
}
pub trait Compiler {
    fn image(&self)->&str;
    fn check(&mut self,source:&str)->Result<Receipt,CompilerError>;
    /// Optional, separate offline dependency evidence. Never substitute
    /// a dependency receipt for the standalone metadata receipt.
    fn dependency_trial(&mut self,_source:&str,_meta:&Receipt)->Result<Option<crate::native_migration_compiler::DependencyReceipt>,CompilerError>{Ok(None)}
}
/// SR-09 (partial): Python dependency_candidate_ready before inference
/// and before opening a new durable repair intent. Reuse the exact
/// approved offline profile; preserve unresolved integration obligations.
/// The adapter owns current-profile validation. No dependency success
/// counts as MetadataReady or semantic acceptance.
pub(crate) fn blackchpok_dependency_review_required(compiler:&mut impl Compiler,source:&str,meta:&Receipt)->Result<bool,CompilerError>{
    use crate::native_migration_compiler::{needs_dependency_trial,DependencyReceipt};
    if !needs_dependency_trial(meta){return Ok(false);}
    if Receipt::decode(meta.encode().as_bytes(),source,compiler.image()).is_err(){return Err(CompilerError::InvalidReceipt);}
    let Some(trial)=compiler.dependency_trial(source,meta)?else{return Ok(false);};
    if trial.evidence.state==State::Blocked{return Ok(false);}
    DependencyReceipt::decode(trial.encode().as_bytes(),source,compiler.image(),&trial.profile)?;
    Ok(trial.evidence.state==State::Compiled)
}
/// Only a review hint. The source and the standalone receipt stay immutable.
fn interface_review(store:&Store,index:usize,compiler:&mut impl Compiler,draft:&str,meta:&Receipt,event:&mut impl FnMut(Phase),
    diagnostics:&mut Option<crate::native_module_migration::InterfaceDiagnostics>)->Result<bool,CompilerError>{
    use crate::native_migration_drafts::{read,write_new};
    if !crate::native_migration_compiler::needs_dependency_trial(meta){return Ok(false);}
    let Some(snapshot)=crate::blackchpok_rust_migration_plan::blackchpok_interface_snapshot(&store.sources()[index],draft)else{return Ok(false)};
    let image=compiler.image().to_owned();
    Receipt::decode(meta.encode().as_bytes(),draft,&image)?;
    let path=store.interface_path(index,&image,&snapshot).map_err(|_|CompilerError::InvalidReceipt)?;
    let raw=match read(&path,65536).map_err(|_|CompilerError::InvalidReceipt)?{
        Some(raw)=>raw,
        None=>{
            let result=compiler.check(&snapshot)?;
            if result.state==State::Blocked{return Err(CompilerError::Policy);}
            let encoded=result.encode();
            Receipt::decode(encoded.as_bytes(),&snapshot,&image)?;
            write_new(&path,encoded.as_bytes()).map_err(|_|CompilerError::Transport)?;
            read(&path,65536).map_err(|_|CompilerError::Transport)?.ok_or(CompilerError::InvalidReceipt)?
        }
    };
    let linked=Receipt::decode(&raw,&snapshot,&image)?;
    match linked.state{
        State::Compiled=>{event(Phase::InterfaceReview);Ok(true)}
        State::Failed=>{
            *diagnostics=crate::native_module_migration::interface_diagnostics(&store.sources()[index],draft,meta,&linked);
            event(Phase::InterfaceFailed);
            // If all reported positions belong to the linked dependency,
            // wrapper, or an invalid candidate coordinate, do not ask the
            // model to rewrite a valid import using standalone diagnostics.
            // Keep the exact evidence held for interface review instead.
            if diagnostics.is_none(){return Err(CompilerError::CandidateIncomplete);}
            Ok(false)
        }
        State::Blocked=>Err(CompilerError::Policy),
    }
}
fn model_fatal(e:ModelError)->bool{
    matches!(e,ModelError::Unavailable|ModelError::WrongModel|ModelError::Cancelled|ModelError::InvalidConfig)
}
/// Bounded local-only cross-part context. Earlier bytes have already passed
/// Store's source/receipt checks, but are still untrusted draft data, never
/// authority to execute or proof of semantic correctness. Do not modify them.
fn append_module_context(context:&mut String,outline:&crate::native_migration_parts::PlanningOutline,
    lines:std::ops::Range<usize>,prior:&str){
    use std::fmt::Write;
    const EXTRA:usize=2048;
    let limit=context.len().saturating_add(EXTRA);
    context.push_str("\nOther Python declarations (ownership hints, not implementation tasks):");
    for d in &outline.declarations{
        if lines.contains(&d.line){continue;}
        let entry=format!(" {};",d.name);
        if context.len()+entry.len()>limit.saturating_sub(1200){break;}
        context.push_str(&entry);
    }
    if prior.is_empty(){return;}
    context.push_str("\nEarlier staged Rust declaration-line hints (unverified code data, reuse names; do not re-emit definitions):");
    let mut seen=std::collections::BTreeSet::new();
    for line in prior.lines(){
        let t=line.trim();
        let head=t.strip_prefix("pub(crate) ").or_else(||t.strip_prefix("pub ")).unwrap_or(t);
        if !["use ","struct ","enum ","trait ","type ","fn ","const ","static ","impl "].iter().any(|p|head.starts_with(*p)){continue;}
        // Only a bounded header, not a body; lexical hints may be incomplete.
        let header=t.split('{').next().unwrap_or(t).trim();
        if header.is_empty()||header.len()>160||header.chars().any(char::is_control)||!seen.insert(header){continue;}
        if context.len()+header.len()+3>limit{break;}
        let _=write!(context,"\n{header};");
    }
}
// Reuse the Model interface and existing private Store, not a second
// inference path. Storage failure is returned separately to the pipeline;
// it must not masquerade as a model capacity or response failure.
struct RecoveryCheckpoint<'a,M>{
    model:&'a M,store:&'a Store,index:usize,parent:usize,
    storage:std::cell::RefCell<Option<io::Error>>,
}
impl<'a,M:Model> RecoveryCheckpoint<'a,M>{
    fn new(model:&'a M,store:&'a Store,index:usize,parent:usize)->Self{
        Self{model,store,index,parent,storage:std::cell::RefCell::new(None)}
    }
    fn checked(&self,result:Result<Completion,ModelError>)->Result<Result<Completion,ModelError>,Error>{
        if let Some(e)=self.storage.borrow_mut().take(){return Err(Error::Storage(e));}
        Ok(result)
    }
    fn io<T>(&self,result:io::Result<T>)->Result<T,ModelError>{
        result.map_err(|e|{*self.storage.borrow_mut()=Some(e);ModelError::InvalidConfig})
    }
}
impl<M:Model> Model for RecoveryCheckpoint<'_,M>{
    fn translate(&self,source:&str)->Result<Completion,ModelError>{self.model.translate(source)}
    fn repair(&self,source:&str,draft:&str,receipt:&Receipt)->Result<Completion,ModelError>{self.model.repair(source,draft,receipt)}
    fn translate_part(&self,part:&str,strategy:GenerationStrategy,context:&str)->Result<Completion,ModelError>{
        if let Some(saved)=self.io(self.store.load_recovery(self.index,self.parent,part,context,strategy))?{
            println!("MIGRATION_CAPACITY_RECOVERY\tstate=checkpoint_reused");
            return Ok(saved);
        }
        let result=self.model.translate_part(part,strategy,context)?;
        self.io(self.store.save_recovery(self.index,self.parent,part,context,strategy,&result))?;
        Ok(result)
    }
}
/// Capacity recovery stays inside the immutable parent chunk plan.
/// Complete child results are inert checkpoints until the parent is saved.
fn translate_part_adaptive(model:&impl Model,part:&str,strategy:GenerationStrategy,context:&str,
    required:&str,stop:&impl Fn()->bool,emit:&mut impl FnMut(Phase),depth:u8)->Result<Completion,ModelError>{
    let mut remaining=64;
    translate_part_recovery(model,part,strategy,context,required,stop,emit,depth,&mut remaining,true)
}
fn translate_part_recovery(model:&impl Model,part:&str,strategy:GenerationStrategy,context:&str,
    required:&str,stop:&impl Fn()->bool,emit:&mut impl FnMut(Phase),depth:u8,
    remaining:&mut u32,allow_compact:bool)->Result<Completion,ModelError>{
    if stop(){return Err(ModelError::Cancelled);}
    // Legacy outer plans may contain an empty fragment. Never dispatch
    // it or mistake a known empty slice for invalid model configuration.
    if part.trim().is_empty(){return Err(ModelError::ContextFull);}
    if *remaining==0{
        println!("MIGRATION_CAPACITY_RECOVERY\tstate=attempt_budget_exhausted");
        return Err(ModelError::ContextFull);
    }
    *remaining-=1;
    let mut failure=match model.translate_part(part,strategy,context){
        Ok(c)=>return Ok(c),
        Err(e @ (ModelError::ContextFull|ModelError::Truncated))=>{emit(model_phase(e));e},
        Err(e)=>return Err(e),
    };
    // Remove advisory outline only; exact source and required interfaces stay.
    if failure==ModelError::ContextFull&&allow_compact{
        let compact=format!("Translate only these exact Python bytes as one part of the parent module. Preserve behavior, interfaces and error handling. No duplicate scaffolding. {required}");
        if context!=compact.as_str(){
            if stop(){return Err(ModelError::Cancelled);}
            if *remaining==0{return Err(failure);}
            *remaining-=1;
            println!("MIGRATION_CAPACITY_RECOVERY\tstate=compact_context");
            failure=match model.translate_part(part,GenerationStrategy::Compact,&compact){
                Ok(c)=>return Ok(c),
                Err(e @ (ModelError::ContextFull|ModelError::Truncated))=>{emit(model_phase(e));e},
                Err(e)=>return Err(e),
            };
        }
    }
    if depth==0||part.len()<=256{return Err(failure);}
    // Python module_parts' byte limit, without altering persisted v1 parents.
    let limit=(part.len()/2).clamp(128,3600);
    let ranges=crate::native_migration_parts::blackchpok_recovery_parts(part,limit).ok_or(ModelError::ContextFull)?;
    let mut result=Completion{text:String::new(),prompt_tokens:0,generated_tokens:0,output_budget:0};
    let total=ranges.len();
    println!("MIGRATION_CAPACITY_RECOVERY\tstate=subdivide\tparts={total}\tdepth={depth}");
    for (i,range) in ranges.into_iter().enumerate(){
        let context=format!("Recovery subdivision {}/{} of the original part. Return only Rust for these exact Python bytes; preserve ownership and behavior, no duplicate scaffolding. {required}",i+1,total);
        let c=translate_part_recovery(model,&part[range],GenerationStrategy::Compact,&context,required,stop,emit,depth-1,remaining,false)?;
        if result.text.len().saturating_add(c.text.len()).saturating_add(1)>65536{return Err(ModelError::Truncated);}
        if !result.text.is_empty(){result.text.push('\n');}
        result.text.push_str(&c.text);
        result.prompt_tokens=result.prompt_tokens.checked_add(c.prompt_tokens).ok_or(ModelError::InvalidResponse)?;
        result.generated_tokens=result.generated_tokens.checked_add(c.generated_tokens).ok_or(ModelError::InvalidResponse)?;
        result.output_budget=result.output_budget.checked_add(c.output_budget).ok_or(ModelError::InvalidResponse)?;
    }
    Ok(result)
}
fn translate_source(store:&Store,index:usize,source:&str,model:&impl Model,strategy:GenerationStrategy,stop:&impl Fn()->bool,
    emit:&mut impl FnMut(Phase))->Result<Option<Completion>,Error>{
    emit(match strategy{
        GenerationStrategy::Direct=>Phase::GenerateDirect,GenerationStrategy::ContractFirst=>Phase::GenerateContractFirst,
        GenerationStrategy::StructureFirst=>Phase::GenerateStructureFirst,GenerationStrategy::Compact=>Phase::GenerateCompact,
    });
    let resumed=store.chunk_started(index)?;
    let mut capacity_failure=None;
    if !resumed{
        if stop(){return Ok(None);}
        match model.translate_with_strategy(source,strategy){
            Ok(c)=>return Ok(Some(c)),
            Err(e @ (ModelError::ContextFull|ModelError::Truncated))=>{emit(model_phase(e));capacity_failure=Some(e);},
            Err(e) if model_fatal(e)=>return Err(Error::Model(e)),
            Err(e)=>{emit(model_phase(e));return Ok(None);},
        }
    }
    let Some(parts)=crate::native_migration_parts::local_parts(source)else{
        // v1 deliberately has no persisted chunk plan for a short mixed
        // module. Preserve that storage contract and try bounded recovery
        // in memory only after a measured capacity failure.
        if resumed||capacity_failure.is_none()||stop(){return Ok(None);}
        let required=format!("{}\n{}",crate::native_migration_knowledge::local_project_advice(source),
            crate::native_migration_contract::hint(source));
        let context=format!("Complete Python module, exact source. Preserve all behavior and required interfaces. No duplicate scaffolding. {required}");
        let mut remaining=63;
        let checkpoint=RecoveryCheckpoint::new(model,store,index,0);
        let recovered=translate_part_recovery(&checkpoint,source,GenerationStrategy::Compact,&context,&required,stop,emit,5,&mut remaining,false);
        return match checkpoint.checked(recovered)?{
            Ok(c)=>Ok(Some(c)),
            Err(e) if model_fatal(e)=>Err(Error::Model(e)),
            Err(e)=>{emit(model_phase(e));Ok(None)},
        };
    };
    store.ensure_chunk_plan(index,source)?;
    emit(Phase::Chunking);
    let mut result=Completion{text:String::new(),prompt_tokens:0,generated_tokens:0,output_budget:0};
    let outline=crate::native_migration_parts::planning_outline(source);
    let parent_hint=crate::native_migration_contract::hint(source);
    let parent_project=crate::native_migration_knowledge::local_project_advice(source);
    let total=parts.len();
    let mut line=1;
    for (ordinal,range) in parts.into_iter().enumerate(){
        if stop(){return Ok(None);}
        let first=line;
        let part=&source[range];
        line+=part.bytes().filter(|&b|b==b'\n').count();
        let end=line+usize::from(!part.ends_with('\n'));
        let point=|state:&str|println!("UI_FILE_CHUNK\t{}\t{}\t{}\t{state}",store.sources()[index].path,ordinal+1,total);
        let c=match store.load_chunk(index,ordinal,part)?{
            Some(c)=>{point("saved");c},
            None=>{
                point("active");
                let mut context=crate::native_migration_parts::part_context(&outline,ordinal,total,first..end);
                append_module_context(&mut context,&outline,first..end,&result.text);
                // SR-09: exact whole-source identity is lost on a fragment.
                // Pass the same approved local interface hints from its
                // parent, not a guessed route for the fragment itself.
                let project=crate::native_migration_knowledge::local_project_part_advice(parent_project,part);
                if !project.is_empty(){context.push_str("\nParent reviewed integration reference: ");context.push_str(project);}
                let interface=crate::native_migration_contract::part_hint(parent_hint,part);
                if !interface.is_empty(){context.push_str("\nRequired Rust interface: ");context.push_str(interface);}
                let required=format!("{project}\n{interface}");
                let checkpoint=RecoveryCheckpoint::new(model,store,index,ordinal+1);
                let recovered=translate_part_adaptive(&checkpoint,part,strategy,&context,&required,stop,emit,5);
                let c=match checkpoint.checked(recovered)?{
                    Ok(c)=>c,
                    Err(e) if model_fatal(e)=>{point(if e==ModelError::Cancelled{"held"}else{"failed"});return Err(Error::Model(e));},
                    Err(e)=>{point("failed");emit(model_phase(e));return Ok(None);},
                };
                if let Err(e)=store.save_chunk(index,ordinal,part,&c){point("held");return Err(e.into());}
                point("saved");emit(Phase::ChunkSaved);c
            },
        };
        // Existing Guardian metadata harness accepts at most 64 KiB.
        // Do not emit a partial module just because an earlier part fitted.
        if result.text.len().saturating_add(c.text.len()).saturating_add(1)>65536{return Ok(None);}
        result.text.push_str(&c.text);result.text.push('\n');
        result.prompt_tokens=result.prompt_tokens.checked_add(c.prompt_tokens).ok_or(Error::InvalidConfig)?;
        result.generated_tokens=result.generated_tokens.checked_add(c.generated_tokens).ok_or(Error::InvalidConfig)?;
        result.output_budget=result.output_budget.checked_add(c.output_budget).ok_or(Error::InvalidConfig)?;
    }
    Ok(Some(result))
}
/// Inventory indices are the in-memory queue; committed private drafts
/// are its durable backing. One GPU producer and one CPU compiler overlap.
/// Compiler failure leaves the producer running without bypassing Guardian.
#[derive(Default,Debug)]
pub struct StageReport{
    pub generated:usize,pub queued:usize,pub held:usize,pub stopped:bool,
    pub compiler_error:Option<CompilerError>,
}
pub fn blackchpok_stage_originals<C:Compiler+Send>(store:&Store,model:&impl Model,compiler:Option<&mut C>,
    source:impl FnMut(&Source)->Result<String,io::Error>,stop:&(impl Fn()->bool+Sync),
    emit:&(impl Fn(Event)+Sync))->Result<StageReport,Error>{
    stage_originals_ordered(store,&SourceSchedule::inventory(store.sources()),model,compiler,source,stop,emit)
}
pub fn blackchpok_stage_originals_ordered<C:Compiler+Send>(store:&Store,schedule:&SourceSchedule,model:&impl Model,compiler:Option<&mut C>,
    source:impl FnMut(&Source)->Result<String,io::Error>,stop:&(impl Fn()->bool+Sync),
    emit:&(impl Fn(Event)+Sync))->Result<StageReport,Error>{
    stage_originals_ordered_with_strategy(store,schedule,model,compiler,GenerationStrategy::Direct,source,stop,emit)
}
pub fn blackchpok_stage_originals_ordered_with_strategy<C:Compiler+Send>(store:&Store,schedule:&SourceSchedule,model:&impl Model,compiler:Option<&mut C>,
    strategy:GenerationStrategy,source:impl FnMut(&Source)->Result<String,io::Error>,stop:&(impl Fn()->bool+Sync),
    emit:&(impl Fn(Event)+Sync))->Result<StageReport,Error>{
    stage_originals_window(store,schedule,model,compiler,strategy,None,source,stop,emit)
}
/// Interleave new local translations with repair and cloud review. A
/// window limits one scheduling turn, not total work or retry count.
/// Rotate the starting position so permanently held inputs cannot starve
/// later files. The durable source slots and backlog order never change.
pub fn blackchpok_stage_originals_window<C:Compiler+Send>(store:&Store,schedule:&SourceSchedule,model:&impl Model,compiler:Option<&mut C>,
    strategy:GenerationStrategy,window:Option<(usize,u64)>,mut source:impl FnMut(&Source)->Result<String,io::Error>,
    stop:&(impl Fn()->bool+Sync),emit:&(impl Fn(Event)+Sync))->Result<StageReport,Error>{
    let order=schedule.indices_for(store.sources()).ok_or(Error::InvalidConfig)?;
    let total=store.sources().len();
    let (budget,start)=match window{
        Some((n,round)) if n>0&&round>0&&total>0=>(n,(((round-1) as u128*n as u128)%total as u128) as usize),
        Some(_)=>return Err(Error::InvalidConfig),
        None=>(usize::MAX,0),
    };
    let event=|i:usize,phase|emit(Event{index:i+1,total,path:store.sources()[i].path.clone(),phase});
    std::thread::scope(|scope|{
        let (tx,rx)=std::sync::mpsc::channel::<usize>();
        let event_ref=&event;
        let worker=scope.spawn(move||->Result<Option<CompilerError>,Error>{
            let Some(compiler)=compiler else{return Ok(None);};
            let image=compiler.image().to_owned();
            for i in rx{
                if stop(){break;}
                let checked=(||->Result<(),Error>{
                    let draft=store.verified_draft(i)?;
                    if store.compile_receipt(i,&image)?.is_some(){return Ok(());}
                    event_ref(i,Phase::Compiling);
                    match compiler.check(&draft){
                        Ok(r) if r.state!=State::Blocked=>{
                            store.save_compile_receipt(i,&r)?;
                            event_ref(i,if r.state==State::Compiled{Phase::MetadataReady}else{Phase::Failed});
                        },
                        Ok(_)|Err(CompilerError::Policy)=>event_ref(i,Phase::Held),
                        Err(CompilerError::CandidateIncomplete)=>event_ref(i,Phase::CompilerIncomplete),
                        Err(e)=>return Err(Error::Compiler(e)),
                    }
                    Ok(())
                })();
                match checked{
                    Ok(())=>(),
                    Err(Error::Storage(e)) if e.kind()==io::ErrorKind::InvalidData=>event_ref(i,Phase::EvidenceHeld),
                    Err(Error::Compiler(e))=>return Ok(Some(e)),
                    Err(e)=>return Err(e),
                }
            }
            Ok(None)
        });
        let produced=(||->Result<StageReport,Error>{
            let mut report=StageReport::default();
            // Drain durable backlog before the first possibly slow or
            // unavailable model call, even when a new source sorts first.
            let mut existing=vec![false;total];
            for &i in order{
                let queued=&mut existing[i];
                if stop(){report.stopped=true;return Ok(report);}
                // Reconcile complete generation before scheduling inference.
                let status=(||->io::Result<Status>{
                    let status=store.status(i)?;
                    if status==Status::ReviewRequired&&store.recover_original(i)?{
                        event(i,Phase::DraftRecovered);return Ok(Status::VerifiedDraft);
                    }
                    Ok(status)
                })();
                match status{
                    Ok(Status::VerifiedDraft)=>{*queued=true;report.queued+=1;let _=tx.send(i);},
                    Ok(_)=>(),
                    Err(e) if e.kind()==io::ErrorKind::InvalidData=>{
                        *queued=true;report.held+=1;event(i,Phase::EvidenceHeld);
                    },
                    Err(e)=>return Err(Error::Storage(e)),
                }
            }
            let mut turns=0usize;
            for &i in order[start..].iter().chain(&order[..start]){
                let s=&store.sources()[i];
                if stop(){report.stopped=true;break;}
                if existing[i]{continue;}
                if turns>=budget{break;}
                turns+=1;
                let generation=(||->Result<bool,Error>{
                    let status=store.status(i)?;
                    if status==Status::VerifiedDraft{return Ok(true);}
                    let resume=status==Status::ReviewRequired&&store.retryable_intent(i)?;
                    if status==Status::ReviewRequired&&!resume{return Ok(false);}
                    let code=match source(s){Ok(c) if !c.trim().is_empty()&&!c.contains('\0')=>c,_=>return Ok(false)};
                    if stop(){return Ok(false);}
                    if !resume{store.begin(i)?;}
                    event(i,Phase::Generating);
                    let Some(result)=translate_source(store,i,&code,model,strategy,stop,&mut |phase|event(i,phase))?else{return Ok(false);};
                    store.finish(i,&result)?;
                    crate::native_migration_contract::emit_static_review(&code,&result.text);
                    report.generated+=1;event(i,Phase::Drafted);
                    Ok(true)
                })();
                match generation{
                    Ok(true)=>{
                        report.queued+=1;
                        // A closed consumer is not failed generation.
                        // Every verified draft is already on disk.
                        let _=tx.send(i);
                    },
                    Ok(false)=>{if stop(){report.stopped=true;break;}report.held+=1;event(i,Phase::Held);},
                    Err(Error::Storage(e)) if e.kind()==io::ErrorKind::InvalidData=>{report.held+=1;event(i,Phase::EvidenceHeld);},
                    Err(e)=>return Err(e),
                }
            }
            Ok(report)
        })();
        drop(tx);
        let consumed=worker.join().map_err(|_|Error::InvalidConfig)?;
        // Do not let a simultaneous model cancellation hide uncertainty
        // from the compiler consumer. Retain all immutable originals.
        let compiler_error=consumed?;
        let mut report=match produced{
            Err(Error::Model(ModelError::Cancelled)) if stop()=>{
                if let Some(e)=compiler_error.filter(|e|*e!=CompilerError::Cancelled){return Err(Error::Compiler(e));}
                StageReport{stopped:true,..Default::default()}
            },
            other=>other?,
        };
        report.compiler_error=compiler_error;
        Ok(report)
    })
}
/// Each eligible file advances immediately through its own stages. Reuse
/// exact receipts; do not recompile a retained successful candidate.
/// One explicit repair alternative per failed original per sweep. A later
/// attempt may try another repair, with no arbitrary total attempt ceiling.
pub fn blackchpok_run(store:&Store,model:&impl Model,compiler:&mut impl Compiler,attempt:u64,
    mut source:impl FnMut(&Source)->Result<String,io::Error>,stop:impl Fn()->bool,
    mut emit:impl FnMut(Event))->Result<Report,Error>{
    run_ordered(store,&SourceSchedule::inventory(store.sources()),model,compiler,attempt,&mut source,&stop,&mut emit)
}
pub fn blackchpok_run_ordered(store:&Store,schedule:&SourceSchedule,model:&impl Model,compiler:&mut impl Compiler,attempt:u64,
    source:impl FnMut(&Source)->Result<String,io::Error>,stop:impl Fn()->bool,
    emit:impl FnMut(Event))->Result<Report,Error>{
    run_mode(store,schedule,model,compiler,attempt,source,stop,emit,false,true,None)
}
/// Select an exact additive compiler proposal not already known to fail.
/// The original candidate and complete suggestion group remain authoritative.
fn fresh_machine_trial(store:&Store,index:usize,image:&str,draft:&str,receipt:&Receipt)->io::Result<Option<usize>>{
    // Prefer one verified compatible batch; if it failed previously,
    // retain the original individual trial order before asking the model.
    for ordinal in std::iter::once(receipt.suggestions.len()).chain(0..receipt.suggestions.len()){
        let Some(candidate)=crate::native_migration_compiler::blackchpok_machine_candidate(draft,receipt,ordinal)else{continue;};
        if store.known_failure(index,image,&candidate)?.is_none(){return Ok(Some(ordinal));}
    }
    Ok(None)
}
fn run_mode(store:&Store,schedule:&SourceSchedule,model:&impl Model,compiler:&mut impl Compiler,attempt:u64,
    mut source:impl FnMut(&Source)->Result<String,io::Error>,stop:impl Fn()->bool,
    mut emit:impl FnMut(Event),recover:bool,generate:bool,focus:Option<usize>)->Result<Report,Error>{
    if attempt==0{return Err(Error::InvalidConfig);}
    let order=schedule.indices_for(store.sources()).ok_or(Error::InvalidConfig)?;
    let image=compiler.image().to_owned();
    if focus.is_some_and(|i|!order.contains(&i)){return Err(Error::InvalidConfig);}
    let mut report=Report{total:store.sources().len(),..Default::default()};
    for &i in order.iter().filter(|&&i|focus.is_none_or(|slot|slot==i)){
        let s=&store.sources()[i];
        if stop(){report.stopped=true;break;}
        report.visited+=1;
        let mut event=|phase|emit(Event{index:i+1,total:store.sources().len(),path:s.path.clone(),phase});
        // Invalid per-file evidence is quarantined without discarding other
        // source work, on reads and writes. Permission, lease, and physical
        // I/O errors remain fatal; compiler adapter failures are not storage errors.
        macro_rules! evidence {
            ($read:expr) => {match $read{
                Ok(v)=>v,
                Err(e) if e.kind()==io::ErrorKind::InvalidData=>{
                    report.held+=1;event(Phase::EvidenceHeld);continue;
                },
                Err(e)=>return Err(Error::Storage(e)),
            }};
        }
        let mut original=None;
        let mut status=evidence!(store.status(i));
        if recover&&status==Status::ReviewRequired&&evidence!(store.recover_original(i)){
            status=Status::VerifiedDraft;event(Phase::DraftRecovered);
        }
        if !generate&&status!=Status::VerifiedDraft{
            if status==Status::Pending||(status==Status::ReviewRequired&&evidence!(store.retryable_intent(i))){
                report.pending+=1;event(Phase::AwaitingDraft);
            }else{report.held+=1;event(Phase::Held);}
            continue;
        }
        let resume=recover&&status==Status::ReviewRequired&&evidence!(store.retryable_intent(i));
        match status{
            Status::ReviewRequired if !resume=>{report.held+=1;event(Phase::Held);continue;},
            Status::VerifiedDraft=>(),
            Status::Pending|Status::ReviewRequired=>{
                let code=match source(s){
                    Ok(c) if !c.trim().is_empty()&&!c.contains('\0')=>c,
                    _=>{report.held+=1;event(Phase::Held);continue;},
                };
                if stop(){report.stopped=true;break;}
                if !resume{evidence!(store.begin(i));}
                event(Phase::Generating);
                match translate_source(store,i,&code,model,GenerationStrategy::for_attempt(attempt),&stop,&mut event){
                    Ok(Some(result))=>{evidence!(store.finish(i,&result));crate::native_migration_contract::emit_static_review(&code,&result.text);report.drafted+=1;event(Phase::Drafted);},
                    Ok(None) if stop()=>{report.stopped=true;break;},
                    Ok(None)=>{report.held+=1;event(Phase::Held);continue;},
                    // A torn part is confined to this file, not a reason to
                    // lose all other work. Real I/O failure remains fatal.
                    Err(Error::Storage(e)) if e.kind()==io::ErrorKind::InvalidData=>{report.held+=1;event(Phase::EvidenceHeld);continue;},
                    Err(e)=>return Err(e),
                }
                original=Some(code);
            }
        }
        if stop(){report.stopped=true;break;}
        let draft=evidence!(store.verified_draft(i));
        let receipt=match evidence!(store.compile_receipt(i,&image)){
            Some(r)=>r,
            None=>{
                event(Phase::Compiling);
                match compiler.check(&draft){
                    Ok(r) if r.state!=State::Blocked=>{evidence!(store.save_compile_receipt(i,&r));r},
                    Ok(_)|Err(CompilerError::Policy)=>{report.held+=1;event(Phase::Held);continue;},
                    Err(CompilerError::CandidateIncomplete)=>{report.held+=1;event(Phase::CompilerIncomplete);continue;},
                    Err(e)=>return Err(Error::Compiler(e)),
                }
            }
        };
        match receipt.state{
            State::Compiled=>{report.metadata_ready+=1;event(Phase::MetadataReady);continue;},
            State::Blocked=>{report.held+=1;event(Phase::Held);continue;},
            State::Failed=>(),
        }
        if evidence!(store.compiled_repair(i,&image)).is_some(){
            report.metadata_ready+=1;report.repaired+=1;event(Phase::MetadataReady);continue;
        }
        let status=evidence!(store.repair_status(i,&image,attempt));
        let saved=if recover&&status==Status::ReviewRequired{evidence!(store.blackchpok_recoverable_repair_with_origin(i,&image,attempt))}else{None};
        let resume=recover&&status==Status::ReviewRequired&&evidence!(store.retryable_repair_intent(i,&image,attempt));
        match status{
            Status::VerifiedDraft=>{report.failed+=1;event(Phase::Failed);continue;},
            Status::ReviewRequired if !resume&&saved.is_none()=>{report.held+=1;event(Phase::Held);continue;},
            Status::Pending|Status::ReviewRequired=>(),
        }
        // Preserve a previously generated repair on resume. For a new
        // trial, check both the root and latest failed alternative even
        // when the strategy requests a fresh base. An offline-compiled
        // candidate needs reviewed integration, not another rewrite.
        let mut root_diagnostics=None;
        let mut prior_diagnostics=None;
        let prior=if saved.is_none(){
            let prior=evidence!(store.previous_failed_repair(i,&image,attempt));
            let decision=(||{
                if dependency_review_required(compiler,&draft,&receipt)?{return Ok(true);}
                if interface_review(store,i,compiler,&draft,&receipt,&mut event,&mut root_diagnostics)?{return Ok(true);}
                if let Some((text,meta))=&prior{
                    if meta.sha256!=receipt.sha256{
                        if dependency_review_required(compiler,text,meta)?{return Ok(true);}
                        if interface_review(store,i,compiler,text,meta,&mut event,&mut prior_diagnostics)?{return Ok(true);}
                    }
                }
                Ok(false)
            })();
            match decision{
                Ok(true)=>{report.held+=1;event(Phase::DependencyReview);event(Phase::Held);continue;},
                Ok(false)=>(),
                Err(CompilerError::InvalidReceipt|CompilerError::CandidateIncomplete|CompilerError::Policy)=>{
                    report.held+=1;event(Phase::EvidenceHeld);continue;
                },
                Err(e)=>return Err(Error::Compiler(e)),
            }
            // Preserve fresh-base rotation and all existing dependency
            // checks. An earlier seed is advisory and must pass the same
            // exact interface review as the latest failed candidate.
            let mut prior=prior;
            let better=if RepairStrategy::for_attempt(attempt).fresh_base(){None}
                else if prior.is_some(){
                    // Read the same pinned Python reference used for
                    // generation/repair once, before choosing a seed.
                    if original.is_none(){
                        original=match source(s){
                            Ok(code) if !code.trim().is_empty()&&!code.contains('\0')=>Some(code),
                            _=>{report.held+=1;event(Phase::Held);continue;},
                        };
                    }
                    if stop(){report.stopped=true;break;}
                    let python=original.as_deref().expect("validated source");
                    use crate::native_migration_contract::{blackchpok_static_review_snapshot,blackchpok_static_review_retained,ReviewFinding};
                    let (text,meta)=prior.as_ref().expect("verified prior");
                    let baseline=blackchpok_static_review_snapshot(python,&draft);
                    let regressed=!baseline.0.contains(&ReviewFinding::IncompleteSource)&&
                        !blackchpok_static_review_retained(&baseline,&blackchpok_static_review_snapshot(python,text));
                    if regressed{
                        // A smaller error set is not progress if a source
                        // name disappeared or a new lexical concern arose.
                        // Keep the failed evidence; search for a safe strict
                        // subset of the root, otherwise repair the root.
                        prior=None;
                        prior_diagnostics=None;
                        println!("MIGRATION_REPAIR_SEED\tstate=regression_avoided\taccepted=0");
                        evidence!(store.blackchpok_better_failed_seed(i,&image,attempt,python,&draft,&receipt))
                    }else{
                        evidence!(store.blackchpok_better_failed_seed(i,&image,attempt,python,text,meta))
                    }
                }else{None};
            if let Some((text,meta))=better{
                let mut selected_diagnostics=None;
                // The immutable root was checked above; reuse its linked
                // evidence instead of invoking the compiler twice.
                if meta.sha256!=receipt.sha256{
                    let decision=(||{
                        if dependency_review_required(compiler,&text,&meta)?{return Ok(true);}
                        interface_review(store,i,compiler,&text,&meta,&mut event,&mut selected_diagnostics)
                    })();
                    match decision{
                        Ok(true)=>{report.held+=1;event(Phase::DependencyReview);event(Phase::Held);continue;},
                        Ok(false)=>(),
                        Err(CompilerError::InvalidReceipt|CompilerError::CandidateIncomplete|CompilerError::Policy)=>{
                            report.held+=1;event(Phase::EvidenceHeld);continue;
                        },
                        Err(e)=>return Err(Error::Compiler(e)),
                    }
                }
                prior_diagnostics=selected_diagnostics;
                println!("MIGRATION_REPAIR_SEED\tstate=strict_subset\taccepted=0");
                Some((text,meta))
            }else{prior}
        }else{None};
        let (repaired,model_generated)=if let Some(saved)=saved{
            event(Phase::RepairDrafted);
            saved
        }else{
            if original.is_none(){
                original=match source(s){
                    Ok(c) if !c.trim().is_empty()&&!c.contains('\0')=>Some(c),
                    _=>{report.held+=1;event(Phase::Held);continue;},
                };
            }
            let code=original.as_deref().expect("validated source");
            if stop(){report.stopped=true;break;}
            // Retain root machine priority and fresh-base rotation. When
            // root alternatives are exhausted, use the already reviewed
            // failed seed before consuming another model response.
            let mut machine=evidence!(fresh_machine_trial(store,i,&image,&draft,&receipt)).map(|ordinal|(0,ordinal));
            if machine.is_none()&&!RepairStrategy::for_attempt(attempt).fresh_base(){
                if let Some((text,meta))=&prior{
                    if meta.sha256!=receipt.sha256{
                        if let Some(ordinal)=evidence!(fresh_machine_trial(store,i,&image,text,meta)){
                            let seed=evidence!(store.blackchpok_failed_seed_attempt(i,&image,attempt,meta));
                            machine=Some((seed,ordinal));
                        }
                    }
                }
            }
            // Exact reviewed reuse is only available for a pinned source
            // and a demonstrated missing-module failure. Preserve normal
            // compiler-suggestion priority and avoid repeating known failures.
            let reuse=if machine.is_none()&&crate::native_public_migration::git_blob(code.as_bytes())==s.blob{
                crate::blackchpok_rust_migration_plan::blackchpok_reviewed_reuse_candidate(s,&draft,&receipt)
            }else{None};
            let reuse=if let Some(text)=reuse{
                if evidence!(store.known_failure(i,&image,&text)).is_none(){Some(text)}else{None}
            }else{None};
            if !resume{evidence!(store.begin_repair(i,&image,attempt));}
            if let Some(expected)=reuse{
                let text=evidence!(store.blackchpok_save_reviewed_reuse_draft(i,&image,attempt));
                if text!=expected{report.held+=1;event(Phase::EvidenceHeld);continue;}
                println!("MIGRATION_REVIEWED_REUSE\tmodule=M11\taccepted=0");
                crate::native_migration_contract::emit_static_review(code,&text);
                event(Phase::MachineRepairDrafted);event(Phase::RepairDrafted);
                (text,false)
            }else if let Some((seed,ordinal))=machine{
                let text=if seed==0{evidence!(store.save_machine_repair_draft(i,&image,attempt,ordinal))}
                    else{evidence!(store.blackchpok_save_seed_machine_repair(i,&image,attempt,seed,ordinal))};
                crate::native_migration_contract::emit_static_review(&code,&text);
                event(Phase::MachineRepairDrafted);event(Phase::RepairDrafted);
                (text,false)
            }else{
            let strategy=RepairStrategy::for_attempt(attempt);
            let (repair_input,repair_evidence)=if strategy.fresh_base(){(&draft,&receipt)}
                else{prior.as_ref().map(|(text,meta)|(text,meta)).unwrap_or((&draft,&receipt))};
            let linked=prior_diagnostics.as_ref().filter(|v|v.view(&repair_evidence).is_some())
                .or_else(||root_diagnostics.as_ref().filter(|v|v.view(&repair_evidence).is_some()));
            event(Phase::Repairing);event(strategy_phase(strategy));
            let repaired=match model.repair_with_interface(&code,&repair_input,&repair_evidence,strategy,linked){
                Ok(r)=>r,
                Err(e) if model_fatal(e)=>return Err(Error::Model(e)),
                Err(ModelError::DependencyReady)=>{report.held+=1;event(Phase::DependencyReview);event(Phase::Held);continue;},
                Err(e)=>{report.held+=1;event(model_phase(e));event(Phase::Held);continue;},
            };
            evidence!(store.save_repair_draft(i,&image,attempt,&repaired));
            crate::native_migration_contract::emit_static_review(&code,&repaired.text);
            event(Phase::RepairDrafted);
            (repaired.text,true)
            }
        };
        if let Some(previous)=evidence!(store.known_failure(i,&image,&repaired)){
            // Same candidate + same compiler image + verified failed
            // receipt: do not burn another compile on identical bytes.
            evidence!(store.finish_repair(i,&image,attempt,&previous));
            report.held+=1;event(Phase::DuplicateRepair);continue;
        }
        if stop(){report.stopped=true;break;}
        if model_generated{
            // Apply the same root-relative lexical regression guard used
            // by recurring public repair, including interrupted model
            // output. Preserve the exact proposal and its generation proof.
            // Deterministic machine proofs and prior receipts are unchanged.
            if original.is_none(){
                original=match source(s){
                    Ok(c) if !c.trim().is_empty()&&!c.contains('\0')=>Some(c),
                    _=>{report.held+=1;event(Phase::Held);continue;},
                };
            }
            let code=original.as_deref().expect("validated source");
            use crate::native_migration_contract::{blackchpok_static_review_snapshot,blackchpok_static_review_retained,ReviewFinding};
            let baseline=blackchpok_static_review_snapshot(code,&draft);
            if !baseline.0.contains(&ReviewFinding::IncompleteSource)&&
                !blackchpok_static_review_retained(&baseline,&blackchpok_static_review_snapshot(code,&repaired)){
                crate::native_migration_contract::emit_static_review(code,&repaired);
                println!("MIGRATION_REPAIR_REVIEW\tstate=regression_held\taccepted=0");
                report.held+=1;event(Phase::Held);continue;
            }
        }
        if stop(){report.stopped=true;break;}
        event(Phase::Compiling);
        match compiler.check(&repaired){
            Ok(r) if r.state!=State::Blocked=>{
                evidence!(store.finish_repair(i,&image,attempt,&r));
                if r.state==State::Compiled{report.repaired+=1;report.metadata_ready+=1;event(Phase::MetadataReady);}
                else{report.failed+=1;event(Phase::Failed);}
            },
            Ok(_)|Err(CompilerError::Policy)=>{report.held+=1;event(Phase::Held);},
            Err(CompilerError::CandidateIncomplete)=>{report.held+=1;event(Phase::CompilerIncomplete);},
            Err(e)=>return Err(Error::Compiler(e)),
        }
    }
    Ok(report)
}
/// Work on exactly one pinned inventory slot using the same generation,
/// recovery, compiler and repair implementation as the full sweep.
pub fn blackchpok_run_focused(store:&Store,schedule:&SourceSchedule,index:usize,model:&impl Model,
    compiler:&mut impl Compiler,attempt:u64,source:impl FnMut(&Source)->Result<String,io::Error>,
    stop:impl Fn()->bool,emit:impl FnMut(Event))->Result<Report,Error>{
    run_mode(store,schedule,model,compiler,attempt,source,stop,emit,true,true,Some(index))
}
/// Prefer finishing an already generated candidate, then a saved chunk
/// plan, before starting another file. Keep dependency order within a class.
pub fn blackchpok_initial_focus(store:&Store,schedule:&SourceSchedule,image:&str)->Result<usize,Error>{
    let order=schedule.indices_for(store.sources()).ok_or(Error::InvalidConfig)?;
    let mut draft=None;let mut chunk=None;let mut pending=None;
    for &i in order{
        let status=match store.status(i){Ok(v)=>v,Err(e) if e.kind()==io::ErrorKind::InvalidData=>continue,Err(e)=>return Err(e.into())};
        match status{
            Status::VerifiedDraft=>match store.compiled_candidate(i,image){
                Ok(None)=>{draft.get_or_insert(i);},
                Ok(Some(_))=>(),
                Err(e) if e.kind()==io::ErrorKind::InvalidData=>(),
                Err(e)=>return Err(e.into()),
            },
            Status::ReviewRequired=>match store.chunk_started(i){
                Ok(true)=>{chunk.get_or_insert(i);},
                Ok(false)=>(),
                Err(e) if e.kind()==io::ErrorKind::InvalidData=>(),
                Err(e)=>return Err(e.into()),
            },
            Status::Pending=>{pending.get_or_insert(i);},
        }
    }
    draft.or(chunk).or(pending).or_else(||order.first().copied()).ok_or(Error::InvalidConfig)
}
/// Five strategy turns on one file, then park it for the next dependency
/// ordered lap. This is a fairness bound, not a total retry ceiling.
pub fn blackchpok_next_focus(order:&[usize],current:(usize,u8),retry:bool)->Result<(usize,u8),Error>{
    let rank=order.iter().position(|&i|i==current.0).ok_or(Error::InvalidConfig)?;
    if !(1..=5).contains(&current.1){return Err(Error::InvalidConfig);}
    if retry&&current.1<5{Ok((current.0,current.1+1))}
    else{Ok((order[(rank+1)%order.len()],1))}
}
/// Inventory-wide numbers come from stored evidence, not from multiplying
/// the one-file report. Merely inspecting a pending slot is not processing it.
pub fn blackchpok_inventory_report(store:&Store,image:&str)->Result<Report,Error>{
    let mut report=Report{total:store.sources().len(),..Default::default()};
    for i in 0..report.total{
        let state=(||->io::Result<(Status,bool,bool)>{
            let status=store.status(i)?;
            let compiled=status==Status::VerifiedDraft&&store.compiled_candidate(i,image)?.is_some();
            let failed=status==Status::VerifiedDraft&&!compiled&&store.compile_receipt(i,image)?.is_some_and(|r|r.state==State::Failed);
            if status==Status::ReviewRequired&&store.retryable_intent(i)?{return Ok((Status::Pending,false,false));}
            Ok((status,compiled,failed))
        })();
        match state{
            Ok((Status::Pending,_,_))=>report.pending+=1,
            Ok((_,true,_))=>{report.visited+=1;report.metadata_ready+=1;},
            Ok((_,false,true))=>{report.visited+=1;report.failed+=1;},
            Ok(_)=>{report.visited+=1;report.held+=1;},
            Err(e) if e.kind()==io::ErrorKind::InvalidData=>{report.visited+=1;report.held+=1;},
            Err(e)=>return Err(e.into()),
        }
    }
    Ok(report)
}
/// Repeat real failed repairs with new attempt identities. Stop when all
/// metadata receipts are ready, only blocked/duplicate cases remain,
/// cancellation occurs, or a trusted adapter fails. No fixed retry count.
pub fn blackchpok_run_repeated(store:&Store,model:&impl Model,compiler:&mut impl Compiler,attempt:u64,
    source:impl FnMut(&Source)->Result<String,io::Error>,stop:impl Fn()->bool,
    emit:impl FnMut(Event),round:impl FnMut(u64,&Report))->Result<Report,Error>{
    repeated_mode(store,&SourceSchedule::inventory(store.sources()),model,compiler,attempt,source,stop,emit,round,true)
}
/// One recoverable repair sweep; the continuous host owns pacing and
/// original retry admission. No changes to durable inventory identities.
pub fn blackchpok_run_ready_round_ordered(store:&Store,schedule:&SourceSchedule,model:&impl Model,compiler:&mut impl Compiler,attempt:u64,
    source:impl FnMut(&Source)->Result<String,io::Error>,stop:impl Fn()->bool,
    emit:impl FnMut(Event))->Result<Report,Error>{
    run_mode(store,schedule,model,compiler,attempt,source,stop,emit,true,false,None)
}
/// Do not regenerate held originals immediately after the producer sweep.
/// Repairs use the same verified store and exact compiler receipts.
pub fn blackchpok_run_ready_repeated(store:&Store,model:&impl Model,compiler:&mut impl Compiler,attempt:u64,
    source:impl FnMut(&Source)->Result<String,io::Error>,stop:impl Fn()->bool,
    emit:impl FnMut(Event),round:impl FnMut(u64,&Report))->Result<Report,Error>{
    run_ready_repeated_ordered(store,&SourceSchedule::inventory(store.sources()),model,compiler,attempt,source,stop,emit,round)
}
pub fn blackchpok_run_ready_repeated_ordered(store:&Store,schedule:&SourceSchedule,model:&impl Model,compiler:&mut impl Compiler,attempt:u64,
    source:impl FnMut(&Source)->Result<String,io::Error>,stop:impl Fn()->bool,
    emit:impl FnMut(Event),round:impl FnMut(u64,&Report))->Result<Report,Error>{
    repeated_mode(store,schedule,model,compiler,attempt,source,stop,emit,round,false)
}
fn repeated_mode(store:&Store,schedule:&SourceSchedule,model:&impl Model,compiler:&mut impl Compiler,mut attempt:u64,
    mut source:impl FnMut(&Source)->Result<String,io::Error>,stop:impl Fn()->bool,
    mut emit:impl FnMut(Event),mut round:impl FnMut(u64,&Report),generate:bool)->Result<Report,Error>{
    loop{
        let report=run_mode(store,schedule,model,compiler,attempt,&mut source,&stop,&mut emit,true,generate,None)?;
        round(attempt,&report);
        if report.complete()||report.stopped||report.failed==0||stop(){return Ok(report);}
        attempt=attempt.checked_add(1).ok_or(Error::InvalidConfig)?;
    }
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
                state:if ok{State::Compiled}else{State::Failed},codes:if ok{vec![]}else{vec!["E0308".into()]},locations:vec![],suggestions:vec![]})
        }
    }
    fn sources()->Vec<Source>{vec![Source{path:"a.py".into(),blob:"a".repeat(40)}]}
    fn checker()->Checker{Checker{image:format!("sha256:{}","a".repeat(64)),calls:0}}
    fn read(_: &Source)->io::Result<String>{Ok("def f(): return 1".into())}
    #[test]
    fn blackchpok_reviewed_context_reuse_uses_real_compiler_and_oracle_after_restart(){
        use crate::native_migration_contract::{PATH,BLOB};
        use crate::native_migration_compiler::Location;
        use crate::native_migration_drafts::Screen;
        const OLD:&str="mod point_edit;\n// Placeholder implementation\nfn retention() {}";
        struct NoModel;
        impl Model for NoModel{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{panic!("saved original")}
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{panic!("reviewed reuse must not request inference")}
        }
        // Only reconstructed checked-in canonical code and its fixed
        // oracle are compiled by host rustc in this test. The old
        // synthetic receipt and returned image are test fixtures.
        struct RealCheck{image:String,folder:std::path::PathBuf,candidate:String,probe:String,calls:usize}
        impl Compiler for RealCheck{
            fn image(&self)->&str{&self.image}
            fn check(&mut self,text:&str)->Result<Receipt,CompilerError>{
                assert!(text==self.candidate||text==self.probe);
                self.calls+=1;
                let input=self.folder.join(format!("reviewed_{}.rs",self.calls));
                fs::write(&input,text).unwrap();
                let output=std::process::Command::new(std::env::var_os("RUSTC").unwrap_or_else(||"rustc".into()))
                    .args(["--edition=2021","--crate-type=lib","--emit=metadata","-F","unsafe_code","-o"])
                    .arg(self.folder.join(format!("reviewed_{}.rmeta",self.calls))).arg(&input).output().unwrap();
                assert!(output.status.success(),"{}",String::from_utf8_lossy(&output.stderr));
                Ok(Receipt{sha256:sha256(text.as_bytes()),image:self.image.clone(),state:State::Compiled,
                    codes:vec![],locations:vec![],suggestions:vec![]})
            }
        }
        let temp=Temp::new();let rev="c".repeat(40);
        let src=[Source{path:PATH.into(),blob:BLOB.into()}];
        let python=include_str!("../blackchpok_ide/context_policy.py").replace("\r\n","\n");
        assert_eq!(crate::native_public_migration::git_blob(python.as_bytes()),BLOB);
        let schedule=SourceSchedule::inventory(&src);
        let image=format!("sha256:{}","a".repeat(64));
        let root=Receipt{sha256:sha256(OLD.as_bytes()),image:image.clone(),state:State::Failed,
            codes:vec!["E0583".into()],locations:vec![Location{code:"E0583".into(),line:1,column:1}],suggestions:vec![]};
        let candidate=crate::blackchpok_rust_migration_plan::blackchpok_reviewed_reuse_candidate(&src[0],OLD,&root).unwrap();
        assert!(candidate.contains("pub use self::retention as migration_retention;"));
        assert!(crate::blackchpok_rust_migration_plan::blackchpok_reviewed_reuse_candidate(
            &Source{blob:"b".repeat(40),..src[0].clone()},OLD,&root).is_none());
        assert!(crate::blackchpok_rust_migration_plan::blackchpok_reviewed_reuse_candidate(&src[0],"changed",&root).is_none());
        let probe=crate::native_migration_contract::probe_source(PATH,BLOB,&candidate).unwrap();
        let mut compiler=RealCheck{image:image.clone(),folder:temp.0.clone(),candidate:candidate.clone(),probe,calls:0};
        let store=Store::open(&temp.0,&rev,&src).unwrap();
        store.begin(0).unwrap();store.finish(0,&completion(OLD)).unwrap();
        store.save_compile_receipt(0,&root).unwrap();
        let stop=Cell::new(false);
        let interrupted=run_ready_round_ordered(&store,&schedule,&NoModel,&mut compiler,1,
            |_|Ok(python.clone()),||stop.get(),|e|if e.phase==Phase::RepairDrafted{stop.set(true)}).unwrap();
        assert!(interrupted.stopped);assert_eq!(compiler.calls,0);
        assert_eq!(store.blackchpok_recoverable_repair_with_origin(0,&image,1).unwrap(),Some((candidate.clone(),false)));
        drop(store);
        let store=Store::open(&temp.0,&rev,&src).unwrap();
        let result=run_ready_round_ordered(&store,&schedule,&NoModel,&mut compiler,1,
            |_|Ok(python.clone()),||false,|_|{}).unwrap();
        assert_eq!((result.metadata_ready,result.repaired,compiler.calls),(1,1,1));
        assert_eq!(store.verified_draft(0).unwrap(),OLD);
        assert_eq!(store.compile_receipt(0,&image).unwrap(),Some(root));
        assert_eq!(store.compiled_candidate(0,&image).unwrap().unwrap().0,candidate);
        assert_eq!(store.screen_compiled(0,&mut compiler).unwrap(),Some(Screen::Passed));
        assert_eq!(crate::native_migration_contract::cases(PATH,BLOB),Some(768));
        assert_eq!(compiler.calls,2);
        drop(store);
        let store=Store::open(&temp.0,&rev,&src).unwrap();
        let replay=run_ready_round_ordered(&store,&schedule,&NoModel,&mut compiler,2,
            |_|Ok(python.clone()),||false,|_|{}).unwrap();
        assert_eq!(replay.metadata_ready,1);
        assert_eq!(store.screen_compiled(0,&mut compiler).unwrap(),Some(Screen::Passed));
        assert_eq!(compiler.calls,2);
    }
    #[test]
    fn stop_marker_and_backoff_are_bounded_and_fail_closed(){
        let p=Temp::new();let marker=p.0.join("STOP-MIGRATION");let fence=p.0.join("native-compiler.inflight");
        assert!(!clean_operator_stop(&p.0));
        fs::write(&marker,b"foreign marker").unwrap();assert!(!clean_operator_stop(&p.0));
        fs::write(&marker,b"Operator requested stop.\n").unwrap();assert!(clean_operator_stop(&p.0));
        fs::write(&fence,b"uncertain").unwrap();assert!(!clean_operator_stop(&p.0));
        fs::remove_file(&fence).unwrap();assert!(clean_operator_stop(&p.0));
        assert!(marker.is_file());assert!(cancelled(&Error::Model(ModelError::Cancelled)));
        assert!(cancelled(&Error::Compiler(CompilerError::Cancelled)));
        assert!(!cancelled(&Error::Compiler(CompilerError::Uncertain)));
        assert!(!cancelled(&Error::Storage(io::Error::other("failure"))));
        let mut idle=30;
        let waits=(0..7).map(|_|next_round_wait(&mut idle,false).unwrap()).collect::<Vec<_>>();
        assert_eq!(waits,[30,60,120,240,300,300,300]);
        assert_eq!(next_round_wait(&mut idle,true),None);
        assert_eq!(next_round_wait(&mut idle,false),Some(30));
        assert_eq!(fs::read(&marker).unwrap(),b"Operator requested stop.\n");
    }
    #[test]
    fn blackchpok_focused_file_retries_and_resumes_before_next_generation(){
        let p=Temp::new();let src=(0..2).map(|i|Source{path:format!("{i}.py"),blob:format!("{i:040x}")}).collect::<Vec<_>>();
        let store=Store::open(&p.0,&"c".repeat(40),&src).unwrap();
        let schedule=SourceSchedule::inventory(&src);
        let order=schedule.indices_for(&src).unwrap();
        let mut compiler=checker();let image=compiler.image.clone();
        let first=store.resume_round(&image,1).unwrap();
        let focus=store.blackchpok_focus_for_attempt(&image,first,(0,1)).unwrap();
        let model=Fixture{calls:Cell::new(0),fail:true};
        let mut events=Vec::new();
        let one=blackchpok_run_focused(&store,&schedule,focus.0,&model,&mut compiler,first,read,||false,|e|events.push(e)).unwrap();
        assert_eq!((one.visited,one.failed,model.calls.get()),(1,1,2));
        assert!(events.iter().all(|e|e.index==1));
        assert_eq!(store.status(1).unwrap(),Status::Pending);
        let next_focus=blackchpok_next_focus(order,focus,true).unwrap();
        assert_eq!(next_focus,(0,2));
        store.blackchpok_focus_for_attempt(&image,2,next_focus).unwrap();
        // A crash before cursor advance must resume the same file and attempt.
        assert_eq!(store.resume_round(&image,99).unwrap(),1);
        assert_eq!(store.blackchpok_focus_for_attempt(&image,1,(1,1)).unwrap(),focus);
        assert_eq!(store.advance_round(&image,1).unwrap(),2);
        drop(store);
        let store=Store::open(&p.0,&"c".repeat(40),&src).unwrap();
        assert_eq!(store.blackchpok_focus_for_attempt(&image,2,(1,1)).unwrap(),(0,2));
        assert_eq!(blackchpok_initial_focus(&store,&schedule,&image).unwrap(),0);
        let model=Fixture{calls:Cell::new(0),fail:false};
        let two=blackchpok_run_focused(&store,&schedule,0,&model,&mut compiler,2,read,||false,|_|{}).unwrap();
        assert_eq!(two.metadata_ready,1);assert_eq!(model.calls.get(),1);
        let inventory=blackchpok_inventory_report(&store,&image).unwrap();
        assert_eq!((inventory.metadata_ready,inventory.pending,inventory.visited),(1,1,1));
        assert_eq!(store.status(1).unwrap(),Status::Pending);
        assert_eq!(blackchpok_next_focus(order,(0,2),false).unwrap(),(1,1));
        assert_eq!(blackchpok_next_focus(order,(0,5),true).unwrap(),(1,1));
        assert_eq!(blackchpok_next_focus(order,(1,5),true).unwrap(),(0,1));
        let stopped=blackchpok_run_focused(&store,&schedule,1,&model,&mut compiler,3,read,||true,|_|{}).unwrap();
        assert!(stopped.stopped);assert_eq!(store.status(1).unwrap(),Status::Pending);
    }
    #[test]
    fn offline_local_windows_rotate_and_repair_before_full_inventory(){
        let p=Temp::new();let src=(0..3).map(|i|Source{path:format!("{i}.py"),blob:format!("{i:040x}")}).collect::<Vec<_>>();
        let store=Store::open(&p.0,&"c".repeat(40),&src).unwrap();
        let schedule=SourceSchedule::inventory(&src);
        let model=Fixture{calls:Cell::new(0),fail:false};let mut compiler=checker();
        for n in 1..=3{
            let staged=stage_originals_window(&store,&schedule,&model,Some(&mut compiler),
                GenerationStrategy::for_attempt(n),Some((1,n)),read,&||false,&|_|{}).unwrap();
            assert_eq!(staged.generated,1);
            let report=run_ready_round_ordered(&store,&schedule,&model,&mut compiler,n,read,||false,|_|{}).unwrap();
            assert_eq!(report.metadata_ready,n as usize);
            assert_eq!(model.calls.get(),2*n as usize);
        }
        assert_eq!(compiler.calls,6);
        let (path,count,invalid)=store.export_compiled(&compiler.image,"offline").unwrap();
        assert_eq!((count,invalid),(3,0));
        assert_eq!(crate::native_migration_drafts::verify_handoff(&path,&"c".repeat(40),&src,&compiler.image).unwrap(),3);
    }
    #[test]
    fn machine_trial_uses_guardian_before_model_and_keeps_original(){
        use crate::native_migration_compiler::Suggestion;
        const OLD:&str="fn f(){ let x=0; x=1; }";
        const NEW:&str="fn f(){ let mut x=0; x=1; }";
        struct Local{repairs:Cell<usize>}
        impl Model for Local{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{Ok(completion(OLD))}
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{
                self.repairs.set(self.repairs.get()+1);Ok(completion(NEW))
            }
        }
        struct Guardian{image:String,calls:usize,allow:bool}
        impl Compiler for Guardian{
            fn image(&self)->&str{&self.image}
            fn check(&mut self,code:&str)->Result<Receipt,CompilerError>{
                self.calls+=1;
                let ok=code==NEW&&self.allow;
                let at=OLD.find("x=0").unwrap();
                Ok(Receipt{sha256:sha256(code.as_bytes()),image:self.image.clone(),state:if ok{State::Compiled}else{State::Failed},
                    codes:if ok{vec![]}else{vec!["E0384".into()]},locations:vec![],
                    suggestions:if code==OLD{vec![vec![Suggestion{start:at,end:at,replacement:"mut ".into()}]]}else{vec![]}})
            }
        }
        for allow in [true,false]{
            let p=Temp::new();let src=sources();let store=Store::open(&p.0,&"c".repeat(40),&src).unwrap();
            let schedule=SourceSchedule::inventory(&src);let model=Local{repairs:Cell::new(0)};
            let mut guardian=Guardian{image:format!("sha256:{}","a".repeat(64)),calls:0,allow};
            stage_originals_ordered(&store,&schedule,&model,Some(&mut guardian),read,&||false,&|_|{}).unwrap();
            let mut phases=vec![];
            let result=run_ready_round_ordered(&store,&schedule,&model,&mut guardian,1,read,||false,|e|phases.push(e.phase)).unwrap();
            assert_eq!(result.metadata_ready,usize::from(allow));
            assert_eq!(model.repairs.get(),0);assert_eq!(guardian.calls,2);
            assert!(phases.contains(&Phase::MachineRepairDrafted));
            assert_eq!(store.verified_draft(0).unwrap(),OLD);
            if !allow{
                phases.clear();
                let result=run_ready_round_ordered(&store,&schedule,&model,&mut guardian,2,read,||false,|e|phases.push(e.phase)).unwrap();
                assert_eq!(result.metadata_ready,0);assert_eq!(model.repairs.get(),1);
                assert_eq!(guardian.calls,2);assert!(phases.contains(&Phase::DuplicateRepair));
                assert!(!phases.contains(&Phase::MachineRepairDrafted));
            }
        }
    }
    #[test]
    fn blackchpok_combined_machine_trial_precedes_individual_and_model(){
        use crate::native_migration_compiler::Suggestion;
        const OLD:&str="fn f(){ let x=0; let y=0; x=1; y=1; }";
        const BOTH:&str="fn f(){ let mut x=0; let mut y=0; x=1; y=1; }";
        const FIRST:&str="fn f(){ let mut x=0; let y=0; x=1; y=1; }";
        struct Local(Cell<usize>);
        impl Model for Local{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{Ok(completion(OLD))}
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{
                self.0.set(self.0.get()+1);Ok(completion(BOTH))
            }
        }
        struct Guardian{image:String,seen:Vec<String>,allow:bool}
        impl Compiler for Guardian{
            fn image(&self)->&str{&self.image}
            fn check(&mut self,code:&str)->Result<Receipt,CompilerError>{
                self.seen.push(code.into());
                let ok=self.allow&&code==BOTH;
                let suggestions=if code==OLD{["x=0","y=0"].iter().map(|name|{
                    let at=OLD.find(*name).unwrap();
                    vec![Suggestion{start:at,end:at,replacement:"mut ".into()}]
                }).collect()}else{vec![]};
                Ok(Receipt{sha256:sha256(code.as_bytes()),image:self.image.clone(),
                    state:if ok{State::Compiled}else{State::Failed},
                    codes:if ok{vec![]}else{vec!["E0384".into()]},locations:vec![],suggestions})
            }
        }
        for allow in [true,false]{
            let p=Temp::new();let src=sources();let store=Store::open(&p.0,&"c".repeat(40),&src).unwrap();
            let schedule=SourceSchedule::inventory(&src);let model=Local(Cell::new(0));
            let mut guardian=Guardian{image:format!("sha256:{}","a".repeat(64)),seen:vec![],allow};
            stage_originals_ordered(&store,&schedule,&model,Some(&mut guardian),read,&||false,&|_|{}).unwrap();
            let report=run_ready_round_ordered(&store,&schedule,&model,&mut guardian,1,read,||false,|_|{}).unwrap();
            assert_eq!(report.metadata_ready,usize::from(allow));
            assert_eq!(guardian.seen,vec![OLD.to_owned(),BOTH.to_owned()]);
            assert_eq!(model.0.get(),0);
            assert_eq!(store.verified_draft(0).unwrap(),OLD);
            if !allow{
                run_ready_round_ordered(&store,&schedule,&model,&mut guardian,2,read,||false,|_|{}).unwrap();
                assert_eq!(guardian.seen,vec![OLD.to_owned(),BOTH.to_owned(),FIRST.to_owned()]);
                assert_eq!(model.0.get(),0);
            }
        }
    }
    #[test]
    fn blackchpok_seeded_machine_trial_avoids_model_and_preserves_fresh_base(){
        use crate::native_migration_compiler::Suggestion;
        const OLD:&str="fn f(){ let x=0; x=1; }";
        const SEED:&str="fn f(){ let x=0; x=2; }";
        const FIXED:&str="fn f(){ let mut x=0; x=2; }";
        struct Local(Cell<usize>);
        impl Model for Local{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{panic!("saved original")}
            fn repair(&self,_:&str,draft:&str,_:&Receipt)->Result<Completion,ModelError>{
                assert_eq!(draft,OLD);self.0.set(self.0.get()+1);Ok(completion(OLD))
            }
        }
        struct Guardian{image:String,seen:Vec<String>}
        impl Compiler for Guardian{
            fn image(&self)->&str{&self.image}
            fn check(&mut self,code:&str)->Result<Receipt,CompilerError>{
                assert_eq!(code,FIXED);self.seen.push(code.into());
                Ok(Receipt{sha256:sha256(code.as_bytes()),image:self.image.clone(),state:State::Compiled,
                    codes:vec![],locations:vec![],suggestions:vec![]})
            }
        }
        for attempt in [2,3]{
            let p=Temp::new();let src=sources();let store=Store::open(&p.0,&"c".repeat(40),&src).unwrap();
            let schedule=SourceSchedule::inventory(&src);let model=Local(Cell::new(0));
            let image=format!("sha256:{}","a".repeat(64));
            let mut guardian=Guardian{image:image.clone(),seen:vec![]};
            let root=Receipt{sha256:sha256(OLD.as_bytes()),image:image.clone(),state:State::Failed,
                codes:vec!["E0384".into()],locations:vec![],suggestions:vec![]};
            let at=SEED.find("x=0").unwrap();
            let meta=Receipt{sha256:sha256(SEED.as_bytes()),suggestions:vec![vec![Suggestion{start:at,end:at,replacement:"mut ".into()}]],..root.clone()};
            store.begin(0).unwrap();store.finish(0,&completion(OLD)).unwrap();store.save_compile_receipt(0,&root).unwrap();
            store.begin_repair(0,&image,1).unwrap();store.save_repair_draft(0,&image,1,&completion(SEED)).unwrap();
            store.finish_repair(0,&image,1,&meta).unwrap();
            let mut phases=vec![];
            let report=run_ready_round_ordered(&store,&schedule,&model,&mut guardian,attempt,read,||false,|e|phases.push(e.phase)).unwrap();
            assert_eq!(store.verified_draft(0).unwrap(),OLD);
            assert_eq!(store.repair_receipt(0,&image,1).unwrap(),meta);
            if attempt==2{
                assert_eq!(report.metadata_ready,1);assert_eq!(model.0.get(),0);
                assert_eq!(guardian.seen,vec![FIXED.to_owned()]);
                assert!(phases.contains(&Phase::MachineRepairDrafted));
            }else{
                assert_eq!(report.metadata_ready,0);assert_eq!(model.0.get(),1);
                assert!(guardian.seen.is_empty());assert!(phases.contains(&Phase::DuplicateRepair));
            }
        }
    }
    #[test]
    fn dependency_preflight_preserves_resumed_candidates_without_new_intent(){
        use crate::native_migration_compiler::DependencyReceipt;
        const OLD:&str="use shared::Value; fn f(_:Value) {}";
        const ALT:&str="use shared::Value; fn f(_:Value) { let _x=1; }";
        struct Local(Cell<usize>);
        impl Model for Local{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{Ok(completion(OLD))}
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{
                self.0.set(self.0.get()+1);Ok(completion(ALT))
            }
        }
        struct Guardian{image:String,ready:bool,seen:Vec<String>}
        impl Compiler for Guardian{
            fn image(&self)->&str{&self.image}
            fn check(&mut self,source:&str)->Result<Receipt,CompilerError>{
                Ok(Receipt{sha256:sha256(source.as_bytes()),image:self.image.clone(),state:State::Failed,
                    codes:vec!["E0433".into()],locations:vec![],suggestions:vec![]})
            }
            fn dependency_trial(&mut self,source:&str,meta:&Receipt)->Result<Option<DependencyReceipt>,CompilerError>{
                self.seen.push(meta.sha256.clone());
                if self.ready&&source==ALT{
                    let mut evidence=meta.clone();evidence.state=State::Compiled;evidence.codes.clear();
                    Ok(Some(DependencyReceipt{profile:"b".repeat(64),evidence}))
                }else{Ok(None)}
            }
        }
        let p=Temp::new();let src=sources();let store=Store::open(&p.0,&"c".repeat(40),&src).unwrap();
        let schedule=SourceSchedule::inventory(&src);let local=Local(Cell::new(0));
        let mut guardian=Guardian{image:format!("sha256:{}","a".repeat(64)),ready:false,seen:vec![]};
        stage_originals_ordered(&store,&schedule,&local,Some(&mut guardian),read,&||false,&|_|{}).unwrap();
        assert_eq!(run_ready_round_ordered(&store,&schedule,&local,&mut guardian,1,read,||false,|_|{}).unwrap().failed,1);
        guardian.ready=true;
        for round in 2..=5{
            let mut phases=vec![];
            let result=run_ready_round_ordered(&store,&schedule,&local,&mut guardian,round,read,||false,|e|phases.push(e.phase)).unwrap();
            assert_eq!((result.held,result.metadata_ready,result.repaired),(1,0,0));
            assert!(phases.contains(&Phase::DependencyReview));assert!(!phases.contains(&Phase::Repairing));
            assert_eq!(store.repair_status(0,&guardian.image,round).unwrap(),Status::Pending);
        }
        assert_eq!(local.0.get(),1);
        assert!(guardian.seen.contains(&sha256(ALT.as_bytes())));
        assert_eq!(store.verified_draft(0).unwrap(),OLD);
        assert_eq!(store.compile_receipt(0,&guardian.image).unwrap().unwrap().state,State::Failed);
    }
    #[test]
    fn blackchpok_dependency_side_failure_holds_only_affected_candidate(){
        use crate::native_migration_compiler::Location;
        const DRAFT:&str="use crate::context_budget;\nfn f(){let _=context_budget::bounded_output_tokens(1,2,3,None);}";
        const HEALTHY:&str="fn healthy() {}";
        struct NoModel;
        impl Model for NoModel{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{panic!("saved original")}
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{panic!("dependency-side failure must not trigger candidate rewrite")}
        }
        struct Guardian{image:String,calls:usize}
        impl Compiler for Guardian{
            fn image(&self)->&str{&self.image}
            fn check(&mut self,code:&str)->Result<Receipt,CompilerError>{
                self.calls+=1;
                assert!(code.starts_with("// SR09 ")&&code.ends_with(&format!("{DRAFT}\n}}\n")));
                Ok(Receipt{sha256:sha256(code.as_bytes()),image:self.image.clone(),
                    state:State::Failed,codes:vec!["E0425".into()],
                    locations:vec![Location{code:"E0425".into(),line:2,column:1}],suggestions:vec![]})
            }
        }
        let tmp=Temp::new();let rev="c".repeat(40);
        let src=[
            Source{path:"blackchpok_ide/agent.py".into(),blob:"e15bd5e1740aa76d4fb0380f5523af20367ed7ab".into()},
            Source{path:"blackchpok_ide/healthy.py".into(),blob:"b".repeat(40)}
        ];
        let schedule=SourceSchedule::inventory(&src);
        let mut guardian=Guardian{image:format!("sha256:{}","a".repeat(64)),calls:0};
        let root=Receipt{sha256:sha256(DRAFT.as_bytes()),image:guardian.image.clone(),state:State::Failed,
            codes:vec!["E0432".into()],locations:vec![],suggestions:vec![]};
        let store=Store::open(&tmp.0,&rev,&src).unwrap();
        for (index,draft,meta) in [(0,DRAFT,root.clone()),(1,HEALTHY,Receipt{
            sha256:sha256(HEALTHY.as_bytes()),image:guardian.image.clone(),state:State::Compiled,
            codes:vec![],locations:vec![],suggestions:vec![]})]{
            store.begin(index).unwrap();store.finish(index,&completion(draft)).unwrap();
            store.save_compile_receipt(index,&meta).unwrap();
        }
        drop(store);
        for round in 1..=2{
            let store=Store::open(&tmp.0,&rev,&src).unwrap();
            let mut events=vec![];
            let report=run_ready_round_ordered(&store,&schedule,&NoModel,&mut guardian,round,read,||false,|e|events.push(e.phase)).unwrap();
            assert_eq!((report.held,report.metadata_ready,report.repaired),(1,1,0));
            assert!(events.contains(&Phase::InterfaceFailed)&&events.contains(&Phase::EvidenceHeld));
            assert_eq!(guardian.calls,1);
            assert_eq!(store.repair_status(0,&guardian.image,round).unwrap(),Status::Pending);
            assert_eq!(store.verified_draft(0).unwrap(),DRAFT);
            assert_eq!(store.compile_receipt(0,&guardian.image).unwrap(),Some(root.clone()));
        }
    }
    #[test]
    fn linked_failure_reaches_local_repair_without_replacing_original_receipt(){
        use crate::native_migration_compiler::Location;
        const BAD:&str="use crate::context_budget;\nfn f(){let _=context_budget::bounded_output_tokens(1,2,3,true);}";
        const GOOD:&str="use crate::context_budget;\nfn f(){let _=context_budget::bounded_output_tokens(1,2,3,None);}";
        struct Local(Cell<usize>);
        impl Model for Local{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{Ok(completion(BAD))}
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{panic!("linked diagnostic lost")}
            fn repair_with_interface(&self,_:&str,draft:&str,meta:&Receipt,_:RepairStrategy,
                linked:Option<&crate::native_module_migration::InterfaceDiagnostics>)->Result<Completion,ModelError>{
                assert_eq!(draft,BAD);assert_eq!(meta.codes,vec!["E0433"]);
                let view=linked.unwrap().view(meta).unwrap();
                assert_eq!(view.codes,vec!["E0308"]);
                assert_eq!(view.locations,vec![Location{code:"E0308".into(),line:2,column:1}]);
                self.0.set(self.0.get()+1);Ok(completion(GOOD))
            }
        }
        struct Guardian{image:String,calls:usize}
        impl Compiler for Guardian{
            fn image(&self)->&str{&self.image}
            fn check(&mut self,text:&str)->Result<Receipt,CompilerError>{
                self.calls+=1;
                let linked=text.starts_with("// SR09 ");
                let ok=linked&&text.contains(GOOD);
                let mut locations=vec![];
                if linked&&!ok{
                    let prefix=text.strip_suffix(&format!("{BAD}\n}}\n")).unwrap();
                    locations.push(Location{code:"E0308".into(),line:prefix.lines().count() as u32+2,column:1});
                }
                Ok(Receipt{sha256:sha256(text.as_bytes()),image:self.image.clone(),
                    state:if ok{State::Compiled}else{State::Failed},
                    codes:if ok{vec![]}else if linked{vec!["E0308".into()]}else{vec!["E0433".into()]},
                    locations,suggestions:vec![]})
            }
        }
        let tmp=Temp::new();let rev="c".repeat(40);
        let src=[Source{path:"blackchpok_ide/agent.py".into(),blob:"e15bd5e1740aa76d4fb0380f5523af20367ed7ab".into()}];
        let schedule=SourceSchedule::inventory(&src);let model=Local(Cell::new(0));
        let mut guardian=Guardian{image:format!("sha256:{}","a".repeat(64)),calls:0};
        let store=Store::open(&tmp.0,&rev,&src).unwrap();
        stage_originals_ordered(&store,&schedule,&model,Some(&mut guardian),read,&||false,&|_|{}).unwrap();
        let mut phases=vec![];
        let first=run_ready_round_ordered(&store,&schedule,&model,&mut guardian,1,read,||false,|e|phases.push(e.phase)).unwrap();
        assert_eq!((first.failed,first.metadata_ready,model.0.get()),(1,0,1));
        assert!(phases.contains(&Phase::InterfaceFailed));
        drop(store);
        let store=Store::open(&tmp.0,&rev,&src).unwrap();
        phases.clear();
        let second=run_ready_round_ordered(&store,&schedule,&model,&mut guardian,2,read,||false,|e|phases.push(e.phase)).unwrap();
        assert_eq!((second.held,second.metadata_ready,model.0.get()),(1,0,1));
        assert!(phases.contains(&Phase::InterfaceReview));
        assert_eq!(guardian.calls,4);
        assert_eq!(store.verified_draft(0).unwrap(),BAD);
        assert_eq!(store.compile_receipt(0,&guardian.image).unwrap().unwrap().state,State::Failed);
    }
    #[test]
    fn agent_interface_trial_reuses_evidence_without_rewriting_or_accepting(){agent_trial(false)}
    #[test]
    #[ignore="physical approved Guardian Docker required"]
    fn guardian_agent_interface_rounds(){agent_trial(true)}
    fn agent_trial(physical:bool){
        const DRAFT:&str="pub fn depth()->crate::context_policy::Retention { crate::context_policy::select_retention(crate::context_policy::RetentionMode::Auto,Default::default()) }";
        struct Local;
        impl Model for Local{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{Ok(completion(DRAFT))}
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{panic!("unexpected rewrite")}
        }
        struct Probe(String,usize,Option<crate::native_migration_compiler::Compiler>,String);
        impl Compiler for Probe{
            fn image(&self)->&str{&self.0}
            fn check(&mut self,text:&str)->Result<Receipt,CompilerError>{
                self.1+=1;
                if let Some(real)=&mut self.2{return real.check(text,&||false);}
                // Compare the complete pinned linked fixture, not the
                // spelling of a function declaration (now const).
                let linked=text==self.3.as_str();
                Ok(Receipt{sha256:sha256(text.as_bytes()),image:self.0.clone(),
                    state:if linked{State::Compiled}else{State::Failed},
                    codes:if linked{vec![]}else{vec!["E0433".into()]},locations:vec![],suggestions:vec![]})
            }
        }
        let tmp=Temp::new();let rev="c".repeat(40);
        let src=[Source{path:"blackchpok_ide/agent.py".into(),blob:"e15bd5e1740aa76d4fb0380f5523af20367ed7ab".into()}];
        let schedule=SourceSchedule::inventory(&src);
        let real=physical.then(||crate::native_migration_compiler::Compiler::from_env(&tmp.0).unwrap());
        let image=real.as_ref().map(|c|c.image().to_owned()).unwrap_or_else(||format!("sha256:{}","a".repeat(64)));
        let expected=crate::blackchpok_rust_migration_plan::blackchpok_interface_snapshot(&src[0],DRAFT).unwrap();
        assert!(expected.contains("pub const fn select_retention("));
        assert!(expected.ends_with(&format!("{DRAFT}\n}}\n")));
        let mut probe=Probe(image,0,real,expected);
        for round in 1..=3{
            let store=Store::open(&tmp.0,&rev,&src).unwrap();
            if round==1{stage_originals_ordered(&store,&schedule,&Local,Some(&mut probe),read,&||false,&|_|{}).unwrap();}
            let mut phases=vec![];
            let r=run_ready_round_ordered(&store,&schedule,&Local,&mut probe,round,read,||false,|e|phases.push(e.phase)).unwrap();
            assert_eq!((r.held,r.metadata_ready,r.repaired),(1,0,0));
            if round==3{
                assert!(phases.contains(&Phase::EvidenceHeld));
                assert!(!phases.contains(&Phase::InterfaceReview));
            }else{
                assert!(phases.contains(&Phase::InterfaceReview));
                assert!(phases.contains(&Phase::DependencyReview));
            }
            if round==2{
                let linked=crate::blackchpok_rust_migration_plan::blackchpok_interface_snapshot(&src[0],DRAFT).unwrap();
                let path=store.interface_path(0,&probe.0,&linked).unwrap();
                std::fs::write(path,b"truncated").unwrap();
            }
            assert!(!phases.contains(&Phase::InterfaceFailed));
            assert_eq!(probe.1,2);
            if round==3{
                let bad="use crate::context_budget; pub fn cap(){let _=context_budget::bounded_output_tokens(1,2,3,true);}";
                let meta=probe.check(bad).unwrap();
                for _ in 0..2{
                    let mut events=Vec::new();
                    assert!(!interface_review(&store,0,&mut probe,bad,&meta,&mut |phase|events.push(phase),&mut None).unwrap());
                    assert_eq!(events,vec![Phase::InterfaceFailed]);
                }
                assert_eq!(probe.1,4);
            }
            assert_eq!(store.compile_receipt(0,&probe.0).unwrap().unwrap().state,State::Failed);
        }
    }
    #[test]
    fn dependency_ready_defers_repair_without_metadata_credit_or_recompilation(){
        struct Ready;
        impl Model for Ready{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{Ok(completion("fn f()->i32 { false }"))}
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{Err(ModelError::DependencyReady)}
        }
        let p=Temp::new();let src=sources();let store=Store::open(&p.0,&"c".repeat(40),&src).unwrap();
        let schedule=SourceSchedule::inventory(&src);let mut compiler=checker();let mut events=vec![];
        stage_originals_ordered(&store,&schedule,&Ready,Some(&mut compiler),read,&||false,&|_|{}).unwrap();
        let report=run_ready_round_ordered(&store,&schedule,&Ready,&mut compiler,1,read,||false,|e|events.push(e.phase)).unwrap();
        assert_eq!((report.held,report.metadata_ready,report.repaired),(1,0,0));
        assert!(!report.complete());assert!(events.contains(&Phase::DependencyReview));
        assert!(!events.contains(&Phase::RepairDrafted));assert_eq!(compiler.calls,1);
        assert_eq!(store.verified_draft(0).unwrap(),"fn f()->i32 { false }");
        assert_eq!(store.compile_receipt(0,&compiler.image).unwrap().unwrap().state,State::Failed);
    }
    #[test]
    fn continuous_round_reuses_originals_and_advances_failed_repair(){
        let p=Temp::new();let src=sources();
        let store=Store::open(&p.0,&"c".repeat(40),&src).unwrap();
        let schedule=SourceSchedule::inventory(&src);
        let bad=Fixture{calls:Cell::new(0),fail:true};
        let good=Fixture{calls:Cell::new(0),fail:false};
        let mut compiler=checker();
        stage_originals_ordered(&store,&schedule,&bad,Some(&mut compiler),read,&||false,&|_|{}).unwrap();
        let first=run_ready_round_ordered(&store,&schedule,&bad,&mut compiler,1,read,||false,|_|{}).unwrap();
        assert_eq!(first.failed,1);
        let second=run_ready_round_ordered(&store,&schedule,&good,&mut compiler,2,read,||false,|_|{}).unwrap();
        assert!(second.complete());
        assert_eq!((bad.calls.get(),good.calls.get(),compiler.calls),(2,1,3));
    }
    #[test]
    fn ordered_pipeline_preserves_durable_slots_and_restart_receipts(){
        let plan=crate::native_module_migration::Plan::shared().unwrap();
        let make=|id:&str|{let r=plan.mapped(id).next().unwrap();Source{path:r.source_path.clone(),blob:r.source_blob.clone()}};
        let src=vec![make("M03"),make("M01")];
        let schedule=plan.schedule(&src).unwrap();
        let p=Temp::new();let rev="c".repeat(40);
        let store=Store::open(&p.0,&rev,&src).unwrap();
        let model=Fixture{calls:Cell::new(0),fail:false};let mut compiler=checker();
        let mut wrong=src.clone();wrong.reverse();
        let other=plan.schedule(&wrong).unwrap();
        assert!(matches!(run_ordered(&store,&other,&model,&mut compiler,1,read,||false,|_|{}),Err(Error::InvalidConfig)));
        assert_eq!((model.calls.get(),compiler.calls),(0,0));
        let events=std::sync::Mutex::new(Vec::new());
        let report=stage_originals_ordered(&store,&schedule,&model,Some(&mut compiler),read,&||false,
            &|e|{if e.phase==Phase::Generating{events.lock().unwrap().push(e.index);}}).unwrap();
        assert_eq!(*events.lock().unwrap(),vec![2,1]);
        assert_eq!((report.generated,report.queued),(2,2));
        let mut repairs=vec![];
        let report=run_ready_repeated_ordered(&store,&schedule,&model,&mut compiler,1,read,||false,
            |e|{if e.phase==Phase::Repairing{repairs.push(e.index);}},|_,_|{}).unwrap();
        assert!(report.complete());assert_eq!(repairs,vec![2,1]);
        assert_eq!((model.calls.get(),compiler.calls),(4,4));
        drop(store);
        let store=Store::open(&p.0,&rev,&src).unwrap();
        assert!(run_ordered(&store,&schedule,&model,&mut compiler,2,read,||false,|_|{}).unwrap().complete());
        assert_eq!((model.calls.get(),compiler.calls),(4,4));
    }
    #[test]
    fn producer_recovers_complete_original_before_inference_and_compiles_once(){
        let p=Temp::new();let rev="c".repeat(40);let src=sources();
        let store=Store::open(&p.0,&rev,&src).unwrap();
        store.begin(0).unwrap();store.save_original_generation(0,&completion("fn f()->i32 { 1 }")).unwrap();
        drop(store);
        let store=Store::open(&p.0,&rev,&src).unwrap();
        let model=Fixture{calls:Cell::new(0),fail:false};let mut compiler=checker();
        let events=std::sync::Mutex::new(Vec::new());
        let report=stage_originals(&store,&model,Some(&mut compiler),read,&||false,&|e|events.lock().unwrap().push(e.phase)).unwrap();
        assert_eq!((report.generated,report.queued,model.calls.get(),compiler.calls),(0,1,0,1));
        assert!(events.lock().unwrap().contains(&Phase::DraftRecovered));
        assert_eq!(store.compile_receipt(0,&compiler.image).unwrap().unwrap().state,State::Compiled);
        assert!(run_ready_repeated(&store,&model,&mut compiler,1,read,||false,|_|{},|_,_|{}).unwrap().complete());
        assert_eq!((model.calls.get(),compiler.calls),(0,1));
    }
    #[test]
    fn repeated_sweep_recovers_original_without_generation(){
        let p=Temp::new();let store=Store::open(&p.0,&"c".repeat(40),&sources()).unwrap();
        store.begin(0).unwrap();store.save_original_generation(0,&completion("fn f()->i32 { 1 }")).unwrap();
        let model=Fixture{calls:Cell::new(0),fail:false};let mut compiler=checker();let mut events=vec![];
        let report=run_repeated(&store,&model,&mut compiler,1,read,||false,|e|events.push(e.phase),|_,_|{}).unwrap();
        assert!(report.complete());assert_eq!((report.drafted,model.calls.get(),compiler.calls),(0,0,1));
        assert!(events.contains(&Phase::DraftRecovered));
    }
    #[test]
    fn compiler_outage_does_not_stop_producer_and_recovery_reuses_drafts(){
        struct Broken{image:String,calls:usize}
        impl Compiler for Broken{
            fn image(&self)->&str{&self.image}
            fn check(&mut self,_:&str)->Result<Receipt,CompilerError>{
                self.calls+=1;Err(CompilerError::Uncertain)
            }
        }
        let p=Temp::new();let rev="c".repeat(40);
        let src=vec![Source{path:"a.py".into(),blob:"a".repeat(40)},Source{path:"b.py".into(),blob:"b".repeat(40)}];
        let store=Store::open(&p.0,&rev,&src).unwrap();
        let model=Fixture{calls:Cell::new(0),fail:false};
        let mut broken=Broken{image:checker().image,calls:0};
        let report=stage_originals(&store,&model,Some(&mut broken),read,&||false,&|_|{}).unwrap();
        assert_eq!((report.generated,report.queued,broken.calls,model.calls.get()),(2,2,1,2));
        assert_eq!(report.compiler_error,Some(CompilerError::Uncertain));
        for i in 0..2{assert_eq!(store.status(i).unwrap(),Status::VerifiedDraft);assert!(store.compile_receipt(i,&broken.image).unwrap().is_none());}
        drop(store);
        let store=Store::open(&p.0,&rev,&src).unwrap();
        let mut compiler=checker();
        let report=stage_originals(&store,&model,Some(&mut compiler),read,&||false,&|_|{}).unwrap();
        assert_eq!((report.generated,report.queued,compiler.calls,model.calls.get()),(0,2,2,2));
        let r=run_ready_repeated(&store,&model,&mut compiler,1,read,||false,|_|{},|_,_|{}).unwrap();
        assert!(r.complete());assert_eq!((compiler.calls,model.calls.get()),(4,4));
    }
    #[test]
    fn incomplete_candidate_does_not_block_next_file_or_forge_receipt(){
        struct Partial{image:String,calls:usize}
        impl Compiler for Partial{
            fn image(&self)->&str{&self.image}
            fn check(&mut self,source:&str)->Result<Receipt,CompilerError>{
                self.calls+=1;
                if self.calls==1{return Err(CompilerError::CandidateIncomplete);}
                Ok(Receipt{sha256:sha256(source.as_bytes()),image:self.image.clone(),state:State::Compiled,codes:vec![],locations:vec![],suggestions:vec![]})
            }
        }
        let p=Temp::new();
        let src=vec![Source{path:"a.py".into(),blob:"a".repeat(40)},Source{path:"b.py".into(),blob:"b".repeat(40)}];
        let store=Store::open(&p.0,&"c".repeat(40),&src).unwrap();
        for i in 0..2{store.begin(i).unwrap();store.finish(i,&completion("fn f()->i32 { 1 }")).unwrap();}
        let model=Fixture{calls:Cell::new(0),fail:false};
        let mut compiler=Partial{image:checker().image,calls:0};
        let mut events=vec![];
        let r=run_ready_repeated(&store,&model,&mut compiler,1,read,||false,|e|events.push(e.phase),|_,_|{}).unwrap();
        assert_eq!((r.held,r.metadata_ready,compiler.calls,model.calls.get()),(1,1,2,0));
        assert!(events.contains(&Phase::CompilerIncomplete));
        assert!(store.compile_receipt(0,&compiler.image).unwrap().is_none());
        assert_eq!(store.compile_receipt(1,&compiler.image).unwrap().unwrap().state,State::Compiled);
    }
    #[test]
    fn saved_backlog_compiles_even_when_first_new_model_request_fails(){
        struct Offline;
        impl Model for Offline{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{Err(ModelError::Unavailable)}
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{unreachable!()}
        }
        let p=Temp::new();
        let src=vec![Source{path:"a.py".into(),blob:"a".repeat(40)},Source{path:"b.py".into(),blob:"b".repeat(40)}];
        let store=Store::open(&p.0,&"c".repeat(40),&src).unwrap();
        store.begin(1).unwrap();store.finish(1,&completion("fn f()->i32 { 1 }")).unwrap();
        let mut compiler=checker();
        assert!(matches!(stage_originals(&store,&Offline,Some(&mut compiler),read,&||false,&|_|{}),Err(Error::Model(ModelError::Unavailable))));
        assert_eq!(compiler.calls,1);
        assert_eq!(store.compile_receipt(1,&compiler.image).unwrap().unwrap().state,State::Compiled);
    }
    #[test]
    fn generation_overlaps_compilation_without_waiting_for_receipt(){
        use std::sync::{Mutex,Condvar};
        use std::time::Duration;
        struct SyncState{started:bool,second:bool}
        struct Overlap<'a>{gate:&'a (Mutex<SyncState>,Condvar),calls:Cell<usize>}
        impl Model for Overlap<'_>{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{
                let n=self.calls.get()+1;self.calls.set(n);
                if n==2{
                    let (lock,wake)=self.gate;
                    let (mut s,t)=wake.wait_timeout_while(lock.lock().unwrap(),Duration::from_secs(5),|s|!s.started).unwrap();
                    assert!(!t.timed_out(),"compiler did not start concurrently");
                    s.second=true;wake.notify_all();
                }
                Ok(completion("fn f()->i32 { 1 }"))
            }
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{unreachable!()}
        }
        struct OverlapCheck<'a>{gate:&'a (Mutex<SyncState>,Condvar),inner:Checker}
        impl Compiler for OverlapCheck<'_>{
            fn image(&self)->&str{self.inner.image()}
            fn check(&mut self,code:&str)->Result<Receipt,CompilerError>{
                if self.inner.calls==0{
                    let (lock,wake)=self.gate;
                    let mut s=lock.lock().unwrap();s.started=true;wake.notify_all();
                    let (_guard,t)=wake.wait_timeout_while(s,Duration::from_secs(5),|s|!s.second).unwrap();
                    assert!(!t.timed_out(),"generation waited for compiler");
                }
                self.inner.check(code)
            }
        }
        let p=Temp::new();
        let src=vec![Source{path:"a.py".into(),blob:"a".repeat(40)},Source{path:"b.py".into(),blob:"b".repeat(40)}];
        let store=Store::open(&p.0,&"c".repeat(40),&src).unwrap();
        let gate=(Mutex::new(SyncState{started:false,second:false}),Condvar::new());
        let model=Overlap{gate:&gate,calls:Cell::new(0)};let mut compiler=OverlapCheck{gate:&gate,inner:checker()};
        let r=stage_originals(&store,&model,Some(&mut compiler),read,&||false,&|_|{}).unwrap();
        assert_eq!((r.generated,compiler.inner.calls),(2,2));assert!(r.compiler_error.is_none());
    }
    #[test]
    fn one_sweep_repairs_and_restart_reuses_success_across_attempts(){
        let p=Temp::new();let store=Store::open(&p.0,&"c".repeat(40),&sources()).unwrap();
        let model=Fixture{calls:Cell::new(0),fail:false};let mut compiler=checker();let mut events=vec![];
        let first=run(&store,&model,&mut compiler,1,read,||false,|e|events.push(e.phase)).unwrap();
        assert!(first.complete());assert_eq!((first.drafted,first.repaired),(1,1));
        assert_eq!(events,vec![Phase::Generating,Phase::GenerateDirect,Phase::Drafted,Phase::Compiling,Phase::Repairing,Phase::RepairFocused,Phase::RepairDrafted,Phase::Compiling,Phase::MetadataReady]);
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
    #[test]
    fn continuous_resumes_exact_inference_intents_but_not_partial_output(){
        let p=Temp::new();let store=Store::open(&p.0,&"c".repeat(40),&sources()).unwrap();
        store.begin(0).unwrap();
        let model=Fixture{calls:Cell::new(0),fail:false};let mut compiler=checker();
        let r=run_repeated(&store,&model,&mut compiler,1,read,||false,|_|{},|_,_|{}).unwrap();
        assert!(r.complete());assert_eq!(model.calls.get(),2);
        let p=Temp::new();let store=Store::open(&p.0,&"c".repeat(40),&sources()).unwrap();
        store.begin(0).unwrap();store.finish(0,&completion("fn f()->i32 { false }")).unwrap();
        let failed=compiler.check("fn f()->i32 { false }").unwrap();
        store.save_compile_receipt(0,&failed).unwrap();store.begin_repair(0,&compiler.image,1).unwrap();
        let r=run_repeated(&store,&model,&mut compiler,1,read,||false,|_|{},|_,_|{}).unwrap();
        assert!(r.complete());assert_eq!(model.calls.get(),3);
    }
    #[test]
    fn continuous_restart_compiles_verified_saved_repair_without_model_call(){
        let p=Temp::new();let revision="c".repeat(40);
        let store=Store::open(&p.0,&revision,&sources()).unwrap();
        let model=Fixture{calls:Cell::new(0),fail:false};let mut compiler=checker();
        let cancel=Cell::new(false);
        let first=run_repeated(&store,&model,&mut compiler,1,read,||cancel.get(),
            |e|if e.phase==Phase::RepairDrafted{cancel.set(true)},|_,_|{}).unwrap();
        assert!(first.stopped);assert_eq!((model.calls.get(),compiler.calls),(2,1));
        drop(store);
        let store=Store::open(&p.0,&revision,&sources()).unwrap();
        let next=run_repeated(&store,&model,&mut compiler,1,read,||false,|_|{},|_,_|{}).unwrap();
        assert!(next.complete());assert_eq!((model.calls.get(),compiler.calls),(2,2));
        assert_eq!(store.verified_draft(0).unwrap(),"fn f()->i32 { false }");
    }
    #[test]
    fn blackchpok_local_model_regression_is_held_across_restart(){
        const ROOT:&str="fn f()->i32 { false }";
        const GOOD:&str="fn f()->i32 { 1 }";
        struct Local{reply:Cell<&'static str>,calls:Cell<usize>}
        impl Model for Local{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{panic!("saved root")}
            fn repair(&self,_:&str,draft:&str,receipt:&Receipt)->Result<Completion,ModelError>{
                assert_eq!(draft,ROOT);assert_eq!(receipt.sha256,sha256(ROOT.as_bytes()));
                self.calls.set(self.calls.get()+1);Ok(completion(self.reply.get()))
            }
        }
        for bad in ["fn unrelated()->i32 { 1 }","fn f()->i32 { todo!() }"]{
            let temp=Temp::new();let rev="c".repeat(40);let src=sources();
            let schedule=SourceSchedule::inventory(&src);
            let mut compiler=checker();let image=compiler.image.clone();
            let root=Receipt{sha256:sha256(ROOT.as_bytes()),image:image.clone(),state:State::Failed,
                codes:vec!["E0308".into()],locations:vec![],suggestions:vec![]};
            let model=Local{reply:Cell::new(bad),calls:Cell::new(0)};
            let store=Store::open(&temp.0,&rev,&src).unwrap();
            store.begin(0).unwrap();store.finish(0,&completion(ROOT)).unwrap();
            store.save_compile_receipt(0,&root).unwrap();
            let first=run_ready_round_ordered(&store,&schedule,&model,&mut compiler,1,read,||false,|_|{}).unwrap();
            assert_eq!((first.held,first.metadata_ready,compiler.calls,model.calls.get()),(1,0,0,1));
            assert_eq!(store.blackchpok_recoverable_repair_with_origin(0,&image,1).unwrap(),Some((bad.to_owned(),true)));
            assert!(store.repair_receipt(0,&image,1).is_err());
            drop(store);
            let store=Store::open(&temp.0,&rev,&src).unwrap();
            model.reply.set(GOOD);
            let replay=run_ready_round_ordered(&store,&schedule,&model,&mut compiler,1,read,||false,|_|{}).unwrap();
            assert_eq!((replay.held,replay.metadata_ready,compiler.calls,model.calls.get()),(1,0,0,1));
            let next=run_ready_round_ordered(&store,&schedule,&model,&mut compiler,2,read,||false,|_|{}).unwrap();
            assert_eq!((next.metadata_ready,next.repaired,compiler.calls,model.calls.get()),(1,1,1,2));
            assert_eq!(store.verified_draft(0).unwrap(),ROOT);
            assert_eq!(store.compile_receipt(0,&image).unwrap(),Some(root));
            assert_eq!(store.blackchpok_recoverable_repair_with_origin(0,&image,1).unwrap(),Some((bad.to_owned(),true)));
            assert_eq!(store.compiled_repair(0,&image).unwrap(),Some(2));
        }
    }
    #[test]
    fn blackchpok_invalid_generated_evidence_holds_one_file_and_allows_next(){
        struct Mixed;
        impl Model for Mixed{
            fn translate(&self,s:&str)->Result<Completion,ModelError>{
                let mut c=completion("fn good()->i32 { 1 }");
                if s.contains("broken"){c.generated_tokens=c.output_budget+1;}
                Ok(c)
            }
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{panic!("repair")}
        }
        let temp=Temp::new();
        let src=vec![Source{path:"a.py".into(),blob:"a".repeat(40)},Source{path:"b.py".into(),blob:"b".repeat(40)}];
        let store=Store::open(&temp.0,&"c".repeat(40),&src).unwrap();
        let schedule=SourceSchedule::inventory(&src);
        let mut compiler=checker();
        let mut events=vec![];
        let r=run_mode(&store,&schedule,&Mixed,&mut compiler,1,
            |s|Ok(if s.path=="a.py"{"def broken(): return 1"}else{"def good(): return 1"}.into()),
            ||false,|e|events.push(e),true,true,None).unwrap();
        assert_eq!((r.visited,r.held,r.metadata_ready,compiler.calls),(2,1,1,1));
        assert!(events.iter().any(|e|e.index==1&&e.phase==Phase::EvidenceHeld));
        assert!(events.iter().any(|e|e.index==2&&e.phase==Phase::MetadataReady));
        assert_eq!(store.status(0).unwrap(),Status::ReviewRequired);
        assert_eq!(store.status(1).unwrap(),Status::VerifiedDraft);
    }
    #[test]
    fn blackchpok_invalid_repair_output_holds_only_the_affected_slot(){
        struct Mixed;
        impl Model for Mixed{
            fn translate(&self,s:&str)->Result<Completion,ModelError>{
                Ok(completion(if s.contains("broken"){"fn f()->i32 { false }"}else{"fn good()->i32 { 1 }"}))
            }
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{
                let mut result=completion("fn f()->i32 { 1 }");
                result.generated_tokens=result.output_budget+1;
                Ok(result)
            }
        }
        let p=Temp::new();
        let src=vec![Source{path:"a.py".into(),blob:"a".repeat(40)},Source{path:"b.py".into(),blob:"b".repeat(40)}];
        let rev="c".repeat(40);
        let store=Store::open(&p.0,&rev,&src).unwrap();
        let schedule=SourceSchedule::inventory(&src);
        let mut compiler=checker();
        let image=compiler.image.clone();
        let mut events=vec![];
        let result=run_mode(&store,&schedule,&Mixed,&mut compiler,1,
            |s|Ok(if s.path=="a.py"{"def broken(): return 1"}else{"def good(): return 1"}.into()),
            ||false,|e|events.push(e),true,true,None).unwrap();
        assert_eq!((result.visited,result.held,result.metadata_ready,compiler.calls),(2,1,1,2));
        assert_eq!(store.verified_draft(0).unwrap(),"fn f()->i32 { false }");
        assert_eq!(store.compile_receipt(0,&image).unwrap().unwrap().state,State::Failed);
        assert!(store.retryable_repair_intent(0,&image,1).unwrap());
        assert!(store.compiled_repair(0,&image).unwrap().is_none());
        assert!(events.iter().any(|e|e.index==1&&e.phase==Phase::EvidenceHeld));
        assert!(events.iter().any(|e|e.index==2&&e.phase==Phase::MetadataReady));
        // Invalid repair output did not replace the original or acquire
        // a receipt. A later lap can choose another strategy.
        assert_eq!(store.status(1).unwrap(),Status::VerifiedDraft);
    }
    #[test]
    fn corrupt_compiler_receipt_holds_one_file_and_keeps_working(){
        let p=Temp::new();let revision="c".repeat(40);
        let src=vec![Source{path:"a.py".into(),blob:"a".repeat(40)},Source{path:"b.py".into(),blob:"b".repeat(40)}];
        let store=Store::open(&p.0,&revision,&src).unwrap();
        let model=Fixture{calls:Cell::new(0),fail:false};let mut compiler=checker();
        let code="fn f()->i32 { 1 }";
        store.begin(0).unwrap();store.finish(0,&completion(code)).unwrap();
        let receipt=compiler.check(code).unwrap();store.save_compile_receipt(0,&receipt).unwrap();
        let receipt_path=store.root().join(format!("000000-{}.rs.compile-{}.receipt","a".repeat(40),"a".repeat(64)));
        assert!(receipt_path.is_file());fs::write(receipt_path,b"corrupt").unwrap();
        let mut events=Vec::new();
        let r=run_repeated(&store,&model,&mut compiler,1,read,||false,|e|events.push(e),|_,_|{}).unwrap();
        assert_eq!((r.held,r.metadata_ready,r.visited),(1,1,2));
        assert!(events.iter().any(|e|e.index==1&&e.phase==Phase::EvidenceHeld));
        assert!(events.iter().any(|e|e.index==2&&e.phase==Phase::MetadataReady));
        let (out,count,invalid)=store.export_compiled(&compiler.image,"salvage").unwrap();
        assert_eq!((count,invalid),(1,1));
        assert_eq!(crate::native_migration_drafts::verify_handoff(&out,&revision,&src,&compiler.image).unwrap(),1);
    }
    #[test]
    fn local_cross_part_context_is_bounded_and_advisory(){
        let outline=crate::native_migration_parts::planning_outline("class Choice:\n    pass\ndef same_choice(a,b):\n    return a == b\n");
        let mut context="Module part 2/2.".to_owned();
        let prefix=context.len();
        let prior="use std::path::PathBuf;\nstruct Choice { hwnd: u32 }\nfn identity() { /* private body */ }\n";
        append_module_context(&mut context,&outline,3..5,prior);
        assert!(context.contains("Choice")&&context.contains("use std::path::PathBuf"));
        assert!(context.contains("fn identity()")&&!context.contains("private body"));
        assert!(!context.contains("same_choice;"));
        assert!(context.len()-prefix<=2048);
        let long=(0..1000).map(|i|format!("struct Item{i};\n")).collect::<String>();
        let mut context=String::new();
        append_module_context(&mut context,&outline,3..5,&long);
        assert!(context.len()<=2048&&!context.contains("Item999"));
    }
    #[test]
    fn short_mixed_module_capacity_failure_recovers_without_changing_v1_plan(){
        struct Short(Cell<usize>);
        impl Model for Short{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{
                self.0.set(self.0.get()+1);Err(ModelError::ContextFull)
            }
            fn translate_part(&self,s:&str,strategy:GenerationStrategy,context:&str)->Result<Completion,ModelError>{
                self.0.set(self.0.get()+1);
                assert_eq!(s,"import os\nx = 7\n");
                assert_eq!(strategy,GenerationStrategy::Compact);
                assert!(context.contains("Complete Python module"));
                Ok(completion("const X: i32 = 7;"))
            }
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{panic!("repair")}
        }
        let p=Temp::new();let src=sources();
        let store=Store::open(&p.0,&"c".repeat(40),&src).unwrap();
        store.begin(0).unwrap();
        let source="import os\nx = 7\n";
        assert!(crate::native_migration_parts::local_parts(source).is_none());
        let model=Short(Cell::new(0));let mut events=vec![];
        let result=translate_source(&store,0,source,&model,GenerationStrategy::Direct,&||false,&mut |p|events.push(p)).unwrap().unwrap();
        assert_eq!(result.text,"const X: i32 = 7;");
        assert_eq!(model.0.get(),2);assert!(!store.chunk_started(0).unwrap());
        assert!(events.contains(&Phase::ModelContextFull));
        assert!(translate_source(&store,0,source,&model,GenerationStrategy::Direct,&||true,&mut |_|{}).unwrap().is_none());
        assert_eq!(model.0.get(),2);
    }
    #[test]
    fn recovery_checkpoint_survives_restart_and_does_not_replay_model_work(){
        struct Local(Cell<usize>);
        impl Model for Local{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{panic!("whole")}
            fn translate_part(&self,_:&str,_:GenerationStrategy,_:&str)->Result<Completion,ModelError>{
                self.0.set(self.0.get()+1);Ok(completion("fn recovered() {}"))
            }
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{panic!("repair")}
        }
        let p=Temp::new();let src=sources();let rev="c".repeat(40);
        let model=Local(Cell::new(0));
        let part="def f():\n    return 1\n";
        let store=Store::open(&p.0,&rev,&src).unwrap();store.begin(0).unwrap();
        {
            let cache=RecoveryCheckpoint::new(&model,&store,0,1);
            let result=cache.checked(cache.translate_part(part,GenerationStrategy::Compact,"exact context")).unwrap().unwrap();
            assert_eq!(result.text,"fn recovered() {}");assert_eq!(model.0.get(),1);
        }
        drop(store);
        let store=Store::open(&p.0,&rev,&src).unwrap();
        let cache=RecoveryCheckpoint::new(&model,&store,0,1);
        let result=cache.checked(cache.translate_part(part,GenerationStrategy::Compact,"exact context")).unwrap().unwrap();
        assert_eq!(result.text,"fn recovered() {}");assert_eq!(model.0.get(),1);
        assert!(store.load_recovery(0,1,part,"different context",GenerationStrategy::Compact).unwrap().is_none());
        assert!(store.load_recovery(0,2,part,"exact context",GenerationStrategy::Compact).unwrap().is_none());
        assert!(store.load_recovery(0,1,part,"exact context",GenerationStrategy::Direct).unwrap().is_none());
        assert!(store.load_recovery(0,1,"def g(): pass","exact context",GenerationStrategy::Compact).unwrap().is_none());
        assert_ne!(store.status(0).unwrap(),Status::VerifiedDraft);
        let path=std::fs::read_dir(store.root()).unwrap().map(|e|e.unwrap().path())
            .find(|p|p.file_name().unwrap().to_string_lossy().contains(".recovery-")).unwrap();
        std::fs::write(path,b"damaged").unwrap();
        assert!(matches!(cache.checked(cache.translate_part(part,GenerationStrategy::Compact,"exact context")),Err(Error::Storage(_))));
        assert_eq!(model.0.get(),1);
    }
    #[test]
    fn compact_capacity_retry_preserves_source_and_mandatory_hints(){
        struct Tight(Cell<usize>);
        impl Model for Tight{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{panic!("whole generation")}
            fn translate_part(&self,s:&str,strategy:GenerationStrategy,context:&str)->Result<Completion,ModelError>{
                self.0.set(self.0.get()+1);
                assert_eq!(s,"def exact():\n    return 7\n");
                assert!(context.contains("required-interface"));
                if context.contains("optional-outline"){return Err(ModelError::ContextFull);}
                assert_eq!(strategy,GenerationStrategy::Compact);
                Ok(completion("fn preserved() {}"))
            }
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{panic!("repair")}
        }
        let model=Tight(Cell::new(0));let mut events=vec![];
        let result=translate_part_adaptive(&model,"def exact():\n    return 7\n",GenerationStrategy::Direct,
            "optional-outline required-interface","required-interface",&||false,&mut |p|events.push(p),5).unwrap();
        assert_eq!(result.text,"fn preserved() {}");assert_eq!(model.0.get(),2);
        assert_eq!(events,vec![Phase::ModelContextFull]);
        let mut remaining=0;
        assert!(matches!(translate_part_recovery(&model,"def exact():\n    return 7\n",GenerationStrategy::Compact,
            "required-interface","required-interface",&||false,&mut |_|{},5,&mut remaining,false),Err(ModelError::ContextFull)));
        assert_eq!(model.0.get(),2);
    }
    #[test]
    fn blackchpok_outline_icon_recovery_never_dispatches_blank_child(){
        struct Split(std::cell::RefCell<Vec<String>>);
        impl Model for Split{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{panic!("whole generation")}
            fn translate_part(&self,s:&str,_:GenerationStrategy,_:&str)->Result<Completion,ModelError>{
                assert!(!s.trim().is_empty(),"blank slice would be InvalidConfig in Client");
                if s.len()>1800{return Err(ModelError::Truncated);}
                self.0.borrow_mut().push(s.to_owned());
                Ok(completion("fn fixture() {}"))
            }
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{panic!("repair")}
        }
        // This exact Python module triggered the owner's repeated exit.
        let source=include_str!("../blackchpok_ide/outline_icons.py");
        let outer=crate::native_migration_parts::local_parts(source).unwrap();
        let part=&source[outer[1].clone()];
        let limit=(part.len()/2).clamp(128,3600);
        let legacy=crate::native_migration_parts::bounded_parts(part,limit).unwrap();
        assert!(legacy.iter().any(|r|part[r.clone()].trim().is_empty()));
        let recovered=crate::native_migration_parts::blackchpok_recovery_parts(part,limit).unwrap();
        assert!(recovered.iter().all(|r|!part[r.clone()].trim().is_empty()));
        assert_eq!(recovered.iter().map(|r|&part[r.clone()]).collect::<String>(),part);
        let model=Split(std::cell::RefCell::new(Vec::new()));
        let mut phases=vec![];
        let result=translate_part_adaptive(&model,part,GenerationStrategy::Direct,"parent","",&||false,&mut|p|phases.push(p),5).unwrap();
        assert!(!result.text.is_empty());
        assert!(phases.contains(&Phase::ModelTruncated));
        assert_eq!(model.0.borrow().concat(),part);
        let calls=model.0.borrow().len();
        assert!(matches!(translate_part_adaptive(&model,"\n\n",GenerationStrategy::Direct,"parent","",&||false,&mut |_|{},5),
            Err(ModelError::ContextFull)));
        assert!(matches!(translate_part_adaptive(&model,"\n\n",GenerationStrategy::Direct,"parent","",&||true,&mut |_|{},5),
            Err(ModelError::Cancelled)));
        assert_eq!(model.0.borrow().len(),calls);
    }
    #[test]
    fn oversized_part_recovers_using_exact_smaller_bytes_and_compact_strategy(){
        struct Split(std::cell::RefCell<Vec<String>>);
        impl Model for Split{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{panic!("whole generation")}
            fn translate_part(&self,s:&str,strategy:GenerationStrategy,context:&str)->Result<Completion,ModelError>{
                if s.len()>600{return Err(ModelError::Truncated);}
                assert_eq!(strategy,GenerationStrategy::Compact);
                assert!(context.contains("required-interface"));
                self.0.borrow_mut().push(s.to_owned());
                Ok(completion("fn f() {}"))
            }
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{panic!("repair")}
        }
        let source="    # українська\n".repeat(60);
        let model=Split(std::cell::RefCell::new(Vec::new()));
        let mut events=vec![];
        let result=translate_part_adaptive(&model,&source,GenerationStrategy::Direct,"large-context","required-interface",&||false,&mut |p|events.push(p),2).unwrap();
        assert_eq!(model.0.borrow().concat(),source);
        assert!(events.contains(&Phase::ModelTruncated));
        assert!(!result.text.is_empty());
        assert!(matches!(translate_part_adaptive(&model,&source,GenerationStrategy::Direct,"","",&||true,&mut |_|{},2),Err(ModelError::Cancelled)));
    }
    #[test]
    fn ready_sweep_counts_ungenerated_files_as_pending_not_held(){
        let tmp=Temp::new();let src=sources();
        let store=Store::open(&tmp.0,&"c".repeat(40),&src).unwrap();
        let model=Fixture{calls:Cell::new(0),fail:false};let mut compiler=checker();
        for resume in [false,true]{
            if resume{store.begin(0).unwrap();}
            let mut events=vec![];
            let result=run_ready_round_ordered(&store,&SourceSchedule::inventory(&src),&model,&mut compiler,1,read,||false,|e|events.push(e.phase)).unwrap();
            assert_eq!((result.pending,result.held,result.metadata_ready),(1,0,0));
            assert_eq!(events,vec![Phase::AwaitingDraft]);
        }
        assert_eq!((model.calls.get(),compiler.calls),(0,0));
    }
    #[test]
    fn truncated_mixed_module_resumes_without_repeating_first_chunk(){
        struct Mixed(Cell<usize>);
        impl Model for Mixed{
            fn translate_part(&self,s:&str,_:GenerationStrategy,context:&str)->Result<Completion,ModelError>{
                assert!(context.contains(if s.starts_with("import "){"part 1/2"}else{"part 2/2"}));
                if !s.starts_with("import "){assert!(context.contains("B.value"));assert!(context.contains("struct A;"));}
                assert!(!context.contains("aaaa"));
                self.0.set(self.0.get()+1);
                Ok(completion(if s.starts_with("import "){"struct A;"}else{"struct B; impl B { fn value()->i32 { 1 } }"}))
            }
            fn translate(&self,s:&str)->Result<Completion,ModelError>{
                self.0.set(self.0.get()+1);
                if s.len()>3600{return Err(ModelError::Truncated);}
                panic!("missing part context")
            }
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{panic!()}
        }
        let p=Temp::new();let rev="c".repeat(40);
        let model=Mixed(Cell::new(0));let mut compiler=checker();
        let read=|_:&Source|Ok(format!("import os\nclass A:\n    pass\n#{}\nclass B:\n    def value(): return 1\n","a".repeat(3560)));
        let stop=Cell::new(false);
        let store=Store::open(&p.0,&rev,&sources()).unwrap();
        let result=run_repeated(&store,&model,&mut compiler,1,read,||stop.get(),
            |e|if e.phase==Phase::ChunkSaved{stop.set(true)},|_,_|{}).unwrap();
        assert!(result.stopped);assert_eq!(compiler.calls,0);
        drop(store);
        let store=Store::open(&p.0,&rev,&sources()).unwrap();
        let result=run_repeated(&store,&model,&mut compiler,1,read,||false,|_|{},|_,_|{}).unwrap();
        assert!(result.complete());assert_eq!((model.0.get(),compiler.calls),(3,1));
        assert_eq!(store.verified_draft(0).unwrap(),"struct A;\nstruct B; impl B { fn value()->i32 { 1 } }\n");
    }
    #[test]
    fn context_overflow_splits_and_resumes_completed_part(){
        struct Parts{calls:Cell<usize>}
        impl Model for Parts{
            fn translate(&self,s:&str)->Result<Completion,ModelError>{
                self.calls.set(self.calls.get()+1);
                if s.contains("def a")&&s.contains("def b"){return Err(ModelError::ContextFull);}
                Ok(completion(if s.contains("def a"){"fn a()->i32 { 1 }"}else{"fn b()->i32 { 1 }"}))
            }
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{panic!("unexpected repair")}
        }
        let p=Temp::new();let rev="c".repeat(40);
        let store=Store::open(&p.0,&rev,&sources()).unwrap();
        let model=Parts{calls:Cell::new(0)};let mut compiler=checker();
        let read=|_:&Source|Ok("def a():\n    return 1\ndef b():\n    return 1\n".to_owned());
        let stop=Cell::new(false);
        let r=run_repeated(&store,&model,&mut compiler,1,read,||stop.get(),
            |e|if e.phase==Phase::ChunkSaved{stop.set(true)},|_,_|{}).unwrap();
        assert!(r.stopped);assert_eq!(model.calls.get(),2);assert_eq!(compiler.calls,0);
        drop(store);
        let store=Store::open(&p.0,&rev,&sources()).unwrap();
        let r=run_repeated(&store,&model,&mut compiler,1,read,||false,|_|{},|_,_|{}).unwrap();
        assert!(r.complete());assert_eq!(model.calls.get(),3);assert_eq!(compiler.calls,1);
        assert_eq!(store.verified_draft(0).unwrap(),"fn a()->i32 { 1 }\nfn b()->i32 { 1 }\n");
    }
    #[test]
    fn continuous_repair_uses_latest_failure_and_converges_without_regenerating_original(){
        struct Adaptive{calls:Cell<usize>}
        impl Model for Adaptive{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{Ok(completion("fn f()->i32 { false }"))}
            fn repair(&self,_:&str,draft:&str,receipt:&Receipt)->Result<Completion,ModelError>{
                assert_eq!(receipt.sha256,sha256(draft.as_bytes()));
                let n=self.calls.get();self.calls.set(n+1);
                match n{
                    0=>{assert!(draft.contains("false"));Ok(completion("fn f()->i32 { true }"))},
                    1=>{assert!(draft.contains("true"));Ok(completion("fn f()->i32 { 1 }"))},
                    _=>panic!("unnecessary repair"),
                }
            }
        }
        let p=Temp::new();let store=Store::open(&p.0,&"c".repeat(40),&sources()).unwrap();
        let model=Adaptive{calls:Cell::new(0)};let mut compiler=checker();let mut rounds=vec![];
        let result=run_repeated(&store,&model,&mut compiler,1,read,||false,|_|{},|n,r|rounds.push((n,r.failed))).unwrap();
        assert!(result.complete());assert_eq!(rounds,vec![(1,1),(2,0)]);
        assert_eq!(compiler.calls,3);assert_eq!(model.calls.get(),2);
    }
    #[test]
    fn generation_rotation_recovers_invalid_response_without_replacing_saved_original(){
        struct Rotating{seen:std::cell::RefCell<Vec<GenerationStrategy>>}
        impl Model for Rotating{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{panic!("strategy missing")}
            fn translate_with_strategy(&self,_:&str,s:GenerationStrategy)->Result<Completion,ModelError>{
                self.seen.borrow_mut().push(s);
                if s==GenerationStrategy::Direct{Err(ModelError::InvalidResponse)}else{Ok(completion("fn f()->i32 { 1 }"))}
            }
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{panic!("repair not needed")}
        }
        let p=Temp::new();let src=sources();let store=Store::open(&p.0,&"c".repeat(40),&src).unwrap();
        let schedule=SourceSchedule::inventory(&src);
        let model=Rotating{seen:std::cell::RefCell::new(vec![])};let mut compiler=checker();
        let phases=std::sync::Mutex::new(vec![]);
        let emit=|e:Event|phases.lock().unwrap().push(e.phase);
        for attempt in 1..=3{
            stage_originals_ordered_with_strategy(&store,&schedule,&model,Some(&mut compiler),
                GenerationStrategy::for_attempt(attempt),read,&||false,&emit).unwrap();
        }
        assert_eq!(*model.seen.borrow(),vec![GenerationStrategy::Direct,GenerationStrategy::ContractFirst]);
        assert_eq!(compiler.calls,1);
        assert!(phases.lock().unwrap().contains(&Phase::ModelInvalidResponse));
        assert_eq!(store.verified_draft(0).unwrap(),"fn f()->i32 { 1 }");
    }
    #[test]
    fn rotation_changes_approach_and_original_base_without_recompiling_duplicate(){
        struct Rotating{seen:std::cell::RefCell<Vec<(RepairStrategy,String)>>}
        impl Model for Rotating{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{Ok(completion("fn f()->i32 { false }"))}
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{panic!("strategy missing")}
            fn repair_with_strategy(&self,_:&str,d:&str,r:&Receipt,s:RepairStrategy)->Result<Completion,ModelError>{
                assert_eq!(r.sha256,sha256(d.as_bytes()));
                self.seen.borrow_mut().push((s,d.to_owned()));
                Ok(completion(if s==RepairStrategy::FreshBase{"fn f()->i32 { 1 }"}else{"fn f()->i32 { true }"}))
            }
        }
        let p=Temp::new();let src=sources();let store=Store::open(&p.0,&"c".repeat(40),&src).unwrap();
        let schedule=SourceSchedule::inventory(&src);
        let model=Rotating{seen:std::cell::RefCell::new(Vec::new())};let mut compiler=checker();
        stage_originals_ordered(&store,&schedule,&model,Some(&mut compiler),read,&||false,&|_|{}).unwrap();
        let mut phases=vec![];
        for n in 1..=3{
            let report=run_ready_round_ordered(&store,&schedule,&model,&mut compiler,n,read,||false,|e|phases.push(e.phase)).unwrap();
            assert_eq!(report.complete(),n==3);
        }
        let seen=model.seen.borrow();
        assert_eq!(seen[0].0,RepairStrategy::Focused);assert!(seen[0].1.contains("false"));
        assert_eq!(seen[1].0,RepairStrategy::TraceContract);assert!(seen[1].1.contains("true"));
        assert_eq!(seen[2].0,RepairStrategy::FreshBase);assert!(seen[2].1.contains("false"));
        assert!(phases.contains(&Phase::DuplicateRepair));assert_eq!(compiler.calls,3);
        assert_eq!(RepairStrategy::for_attempt(6),RepairStrategy::Focused);
        assert_eq!(store.verified_draft(0).unwrap(),"fn f()->i32 { false }");
    }
    #[test]
    fn blackchpok_repair_uses_verified_earlier_seed_without_rewriting_original(){
        struct Seed{seen:Cell<usize>}
        impl Model for Seed{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{panic!("saved original")}
            fn repair(&self,_:&str,draft:&str,receipt:&Receipt)->Result<Completion,ModelError>{
                assert_eq!(draft,"fn f()->i32 { true }");
                assert_eq!(receipt.sha256,sha256(draft.as_bytes()));
                assert_eq!(receipt.codes,vec!["E0308"]);
                self.seen.set(self.seen.get()+1);
                Ok(completion("fn f()->i32 { 1 }"))
            }
        }
        let p=Temp::new();let src=sources();let store=Store::open(&p.0,&"c".repeat(40),&src).unwrap();
        let schedule=SourceSchedule::inventory(&src);
        let mut compiler=checker();let image=compiler.image.clone();
        let receipt=|text:&str,codes:&[&str]|Receipt{sha256:sha256(text.as_bytes()),image:image.clone(),
            state:State::Failed,codes:codes.iter().map(|c|(*c).to_owned()).collect(),locations:vec![],suggestions:vec![]};
        let original="fn f()->i32 { false }";
        store.begin(0).unwrap();store.finish(0,&completion(original)).unwrap();
        store.save_compile_receipt(0,&receipt(original,&["E0277","E0308"])).unwrap();
        for (n,text,codes) in [(1,"fn f()->i32 { true }",&["E0308"][..]),
            (2,"fn f()->i32 { None }",&["E0277","E0308","E0599"][..])]{
            store.begin_repair(0,&image,n).unwrap();store.save_repair_draft(0,&image,n,&completion(text)).unwrap();
            store.finish_repair(0,&image,n,&receipt(text,codes)).unwrap();
        }
        let model=Seed{seen:Cell::new(0)};
        let report=run_ready_round_ordered(&store,&schedule,&model,&mut compiler,4,read,||false,|_|{}).unwrap();
        assert_eq!((model.seen.get(),compiler.calls,report.repaired,report.metadata_ready),(1,1,1,1));
        assert_eq!(store.verified_draft(0).unwrap(),original);
        assert_eq!(store.compiled_repair(0,&image).unwrap(),Some(4));
    }
    #[test]
    fn blackchpok_regressed_latest_seed_cannot_displace_preserved_progress(){
        const ROOT:&str="fn f()->i32 { false }";
        const SAFE:&str="fn f()->i32 { true }";
        const GOOD:&str="fn f()->i32 { 1 }";
        struct Local{expected:&'static str,seen:Cell<usize>}
        impl Model for Local{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{panic!("saved original")}
            fn repair(&self,_:&str,draft:&str,receipt:&Receipt)->Result<Completion,ModelError>{
                assert_eq!(draft,self.expected);
                assert_eq!(receipt.sha256,sha256(draft.as_bytes()));
                self.seen.set(self.seen.get()+1);
                Ok(completion(GOOD))
            }
        }
        for regressed in ["fn unrelated()->i32 { false }","fn f()->i32 { todo!() }"]{
            for earlier in [false,true]{
                let p=Temp::new();let src=sources();let rev="c".repeat(40);
                let schedule=SourceSchedule::inventory(&src);
                let mut compiler=checker();let image=compiler.image.clone();
                let failed=|text:&str,codes:&[&str]|Receipt{
                    sha256:sha256(text.as_bytes()),image:image.clone(),state:State::Failed,
                    codes:codes.iter().map(|c|(*c).to_owned()).collect(),locations:vec![],suggestions:vec![]};
                let root=failed(ROOT,&["E0277","E0308"]);
                let latest=failed(regressed,&["E0308"]);
                let store=Store::open(&p.0,&rev,&src).unwrap();
                store.begin(0).unwrap();store.finish(0,&completion(ROOT)).unwrap();
                store.save_compile_receipt(0,&root).unwrap();
                if earlier{
                    store.begin_repair(0,&image,1).unwrap();
                    store.save_repair_draft(0,&image,1,&completion(SAFE)).unwrap();
                    store.finish_repair(0,&image,1,&failed(SAFE,&["E0308"])).unwrap();
                }
                store.begin_repair(0,&image,2).unwrap();
                store.save_repair_draft(0,&image,2,&completion(regressed)).unwrap();
                store.finish_repair(0,&image,2,&latest).unwrap();
                drop(store);
                let store=Store::open(&p.0,&rev,&src).unwrap();
                let model=Local{expected:if earlier{SAFE}else{ROOT},seen:Cell::new(0)};
                let result=run_ready_round_ordered(&store,&schedule,&model,&mut compiler,4,read,||false,|_|{}).unwrap();
                assert_eq!((model.seen.get(),compiler.calls,result.repaired,result.metadata_ready),(1,1,1,1));
                assert_eq!(store.verified_draft(0).unwrap(),ROOT);
                assert_eq!(store.compile_receipt(0,&image).unwrap(),Some(root));
                assert_eq!(store.repair_receipt(0,&image,2).unwrap(),latest);
                if earlier{assert_eq!(store.repair_receipt(0,&image,1).unwrap(),failed(SAFE,&["E0308"]));}
                assert_eq!(store.compiled_repair(0,&image).unwrap(),Some(4));
            }
        }
    }
    #[test]
    fn repeating_identical_failed_bytes_reuses_evidence_and_does_not_spin(){
        let p=Temp::new();let store=Store::open(&p.0,&"c".repeat(40),&sources()).unwrap();
        let model=Fixture{calls:Cell::new(0),fail:true};let mut compiler=checker();let mut events=vec![];
        let result=run_repeated(&store,&model,&mut compiler,1,read,||false,|e|events.push(e.phase),|_,_|{}).unwrap();
        assert!(!result.complete());assert_eq!((result.held,result.failed),(1,0));
        assert!(events.contains(&Phase::DuplicateRepair));
        assert_eq!(compiler.calls,2);assert_eq!(model.calls.get(),3);
    }

}

// Legacy Rust API names refer to the same function items.
pub use self::blackchpok_clean_operator_stop as clean_operator_stop;
pub use self::blackchpok_cancelled as cancelled;
pub use self::blackchpok_next_round_wait as next_round_wait;
pub(crate) use self::blackchpok_dependency_review_required as dependency_review_required;
pub use self::blackchpok_stage_originals as stage_originals;
pub use self::blackchpok_stage_originals_ordered as stage_originals_ordered;
pub use self::blackchpok_stage_originals_ordered_with_strategy as stage_originals_ordered_with_strategy;
pub use self::blackchpok_stage_originals_window as stage_originals_window;
pub use self::blackchpok_run as run;
pub use self::blackchpok_run_ordered as run_ordered;
pub use self::blackchpok_run_repeated as run_repeated;
pub use self::blackchpok_run_ready_round_ordered as run_ready_round_ordered;
pub use self::blackchpok_run_ready_repeated as run_ready_repeated;
pub use self::blackchpok_run_ready_repeated_ordered as run_ready_repeated_ordered;
