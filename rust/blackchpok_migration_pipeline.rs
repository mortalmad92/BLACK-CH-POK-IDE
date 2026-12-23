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
    /// Same inventory-wide projection before the first focus and after
    /// subsequent turns. A one-file report must not be substituted here.
    pub fn blackchpok_inventory_round_line(&self,attempt:u64)->String{
        format!("PIPELINE_ROUND\tattempt={attempt}\tmetadata_ready={}\theld={}\tfailed={}\tpending={}\taccepted=0",
            self.metadata_ready,self.held,self.failed,self.pending)
    }
}
/// Local per-focus observations, not counts of model API requests or
/// accepted modules. Keep the stages separate: a repair may be planned,
/// generated, independently compiled, or held before any of those steps.
#[derive(Default,Debug,PartialEq,Eq)]
pub struct BlackchpokRepairTurn{
    model_trial:bool, machine_trial:bool, saved:bool, repair_compile:bool,
    duplicate:bool, context_full:bool, invalid_response:bool, truncated:bool,
    dependency_review:bool, interface_review:bool, interface_failed:bool,
    evidence_held:bool, compiler_incomplete:bool, held:bool,
}
impl BlackchpokRepairTurn{
    pub fn blackchpok_observe(&mut self,phase:Phase){
        match phase{
            Phase::Repairing=>self.model_trial=true,
            Phase::MachineRepairDrafted=>self.machine_trial=true,
            Phase::RepairDrafted=>self.saved=true,
            Phase::Compiling if self.saved=>self.repair_compile=true,
            Phase::DuplicateRepair=>self.duplicate=true,
            Phase::ModelContextFull=>self.context_full=true,
            Phase::ModelInvalidResponse=>self.invalid_response=true,
            Phase::ModelTruncated=>self.truncated=true,
            Phase::DependencyReview=>self.dependency_review=true,
            Phase::InterfaceReview=>self.interface_review=true,
            Phase::InterfaceFailed=>self.interface_failed=true,
            Phase::EvidenceHeld=>self.evidence_held=true,
            Phase::CompilerIncomplete=>self.compiler_incomplete=true,
            Phase::Held=>self.held=true,
            _=>(),
        }
    }
    /// Fixed fields only. No source, model output, paths, credentials,
    /// or new network transfer. A saved repair can be a recovered draft;
    /// a model_trial flag never implies an inference actually started.
    pub fn blackchpok_summary(&self,attempt:u64,report:&Report)->String{
        let bit=|v:bool|u8::from(v);
        format!("MIGRATION_REPAIR_TURN\tattempt={attempt}\tmodel_trial={}\tmachine_trial={}\tsaved={}\trepair_compile={}\tduplicate={}\tcontext_full={}\tinvalid_response={}\ttruncated={}\tdependency_review={}\tinterface_review={}\tinterface_failed={}\tevidence_held={}\tcompiler_incomplete={}\theld_event={}\tmetadata_ready={}\trepaired={}\tfailed={}\theld={}\tstopped={}\taccepted=0",
            bit(self.model_trial),bit(self.machine_trial),bit(self.saved),bit(self.repair_compile),
            bit(self.duplicate),bit(self.context_full),bit(self.invalid_response),bit(self.truncated),
            bit(self.dependency_review),bit(self.interface_review),bit(self.interface_failed),
            bit(self.evidence_held),bit(self.compiler_incomplete),bit(self.held),
            report.metadata_ready,report.repaired,report.failed,report.held,bit(report.stopped))
    }
}
/// Fixed, bounded terminal telemetry. Never serialize the underlying
/// storage error text, model reply, path, or compiler invocation.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackchpokFocusExit{
    pub attempt:u64,pub reason:&'static str,pub model_trial:bool,pub saved:bool,pub repair_compile:bool,
}
const BLACKCHPOK_FOCUS_EXIT_REASONS:&[&str]=&[
    "storage_invalid_evidence","storage_io","invalid_config",
    "model_invalid_config","model_unavailable","model_invalid_response","model_wrong_model",
    "model_context_full","model_cancelled","model_truncated","model_dependency_ready",
    "compiler_approval","compiler_preflight","compiler_policy","compiler_transport",
    "compiler_candidate_incomplete","compiler_uncertain","compiler_invalid_receipt","compiler_cancelled",
];
impl BlackchpokFocusExit{
    pub fn blackchpok_encode(&self)->String{
        format!("MIGRATION_FOCUS_EXIT\tattempt={}\treason={}\tmodel_trial={}\tsaved={}\trepair_compile={}\taccepted=0",
            self.attempt,self.reason,u8::from(self.model_trial),u8::from(self.saved),u8::from(self.repair_compile))
    }
    pub fn blackchpok_parse(line:&str)->Option<Self>{
        let mut fields=line.split('\t');
        if fields.next()? !="MIGRATION_FOCUS_EXIT"{return None;}
        let raw=fields.next()?.strip_prefix("attempt=")?;
        let attempt=raw.parse::<u64>().ok()?;
        if attempt==0||attempt.to_string()!=raw{return None;}
        let raw=fields.next()?.strip_prefix("reason=")?;
        let reason=BLACKCHPOK_FOCUS_EXIT_REASONS.iter().copied().find(|v|*v==raw)?;
        let bit=|field:&str,key:&str|match field.strip_prefix(key)?{"0"=>Some(false),"1"=>Some(true),_=>None};
        let model_trial=bit(fields.next()?,"model_trial=")?;
        let saved=bit(fields.next()?,"saved=")?;
        let repair_compile=bit(fields.next()?,"repair_compile=")?;
        if repair_compile&&!saved{return None;}
        if fields.next()? !="accepted=0"||fields.next().is_some(){return None;}
        Some(Self{attempt,reason,model_trial,saved,repair_compile})
    }
}
impl BlackchpokRepairTurn{
    pub fn blackchpok_exit(&self,attempt:u64,error:&Error)->BlackchpokFocusExit{
        let reason=match error{
            Error::Storage(e) if e.kind()==io::ErrorKind::InvalidData=>"storage_invalid_evidence",
            Error::Storage(_)=>"storage_io",
            Error::InvalidConfig=>"invalid_config",
            Error::Model(e)=>match e{
                ModelError::InvalidConfig=>"model_invalid_config",ModelError::Unavailable=>"model_unavailable",
                ModelError::InvalidResponse=>"model_invalid_response",ModelError::WrongModel=>"model_wrong_model",
                ModelError::ContextFull=>"model_context_full",ModelError::Cancelled=>"model_cancelled",
                ModelError::Truncated=>"model_truncated",ModelError::DependencyReady=>"model_dependency_ready",
            },
            Error::Compiler(e)=>match e{
                CompilerError::Approval=>"compiler_approval",CompilerError::Preflight=>"compiler_preflight",
                CompilerError::Policy=>"compiler_policy",CompilerError::Transport=>"compiler_transport",
                CompilerError::CandidateIncomplete=>"compiler_candidate_incomplete",CompilerError::Uncertain=>"compiler_uncertain",
                CompilerError::InvalidReceipt=>"compiler_invalid_receipt",CompilerError::Cancelled=>"compiler_cancelled",
            },
        };
        BlackchpokFocusExit{attempt,reason,model_trial:self.model_trial,saved:self.saved,repair_compile:self.repair_compile}
    }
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
    /// Optional local-only repair history. Existing adapters remain
    /// compatible and never acquire private historical context by default.
    fn blackchpok_repair_with_experience(&self,source:&str,draft:&str,receipt:&Receipt,strategy:RepairStrategy,
        linked:Option<&crate::native_module_migration::InterfaceDiagnostics>,_learned:&[String])->Result<Completion,ModelError>{
        self.repair_with_interface(source,draft,receipt,strategy,linked)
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
            event(Phase::InterfaceFailed);Ok(false)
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
    context.push_str(BLACKCHPOK_STAGED_OWNERSHIP_MARKER);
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
// SR-07: recursive capacity recovery must not lose earlier sibling ownership.
// Local-only, bounded advisory headers, never bodies or accepted interfaces.
// The marker separates the old exact checkpoint key from the enriched key.
const RECOVERY_OWNERSHIP_MARKER:&str="\nEarlier recovery declarations (unverified; reuse, do not redefine):";
const BLACKCHPOK_STAGED_OWNERSHIP_MARKER:&str="\nEarlier staged Rust declaration-line hints (unverified code data, reuse names; do not re-emit definitions):";
const BLACKCHPOK_INHERITED_OWNERSHIP_MARKER:&str="\nEarlier parent-part declarations (unverified; reuse, do not redefine):";
// Preserve the old context bytes as a prefix. Grouped imports previously
// became misleading "use std::;" fragments in staged ownership hints.
const BLACKCHPOK_COMPLETE_IMPORTS_MARKER:&str="\nComplete earlier grouped imports (unverified code data; prefer these to truncated import hints; reuse, do not re-emit):";
fn blackchpok_grouped_import_hint(line:&str)->Option<&str>{
    let line=line.trim();
    let head=line.strip_prefix("pub(crate) ").or_else(||line.strip_prefix("pub ")).unwrap_or(line);
    let body=head.strip_prefix("use ")?.strip_suffix(';')?;
    if line.len()>160||!body.contains('{')||!body.contains('}')||body.contains("//")||
        !body.bytes().all(|b|b.is_ascii_alphanumeric()||b"_ :{},*".contains(&b)){return None;}
    let mut depth=0u8;
    for b in body.bytes(){
        match b{
            b'{'=>depth=depth.checked_add(1)?,
            b'}'=>depth=depth.checked_sub(1)?,
            _=>(),
        }
    }
    (depth==0).then_some(line)
}
fn blackchpok_complete_import_context(context:&mut String,prior:&str,parent:&str){
    // Separate optional suffix, bounded independently. No extra source
    // body, new dependency approval or modification of the saved Rust.
    const EXTRA:usize=512;
    let mut seen=std::collections::BTreeSet::new();
    let mut suffix=String::new();
    let inherited=parent.split_once(BLACKCHPOK_COMPLETE_IMPORTS_MARKER).map_or("",|(_,s)|s);
    for line in prior.lines().rev().chain(inherited.lines()){
        let Some(header)=blackchpok_grouped_import_hint(line)else{continue;};
        if !seen.insert(header){continue;}
        if BLACKCHPOK_COMPLETE_IMPORTS_MARKER.len()+suffix.len()+header.len()+1>EXTRA{continue;}
        suffix.push('\n');suffix.push_str(header);
    }
    if !suffix.is_empty(){context.push_str(BLACKCHPOK_COMPLETE_IMPORTS_MARKER);context.push_str(&suffix);}
}
fn blackchpok_recovery_context(mut base:String,parent:&str,prior:&str)->String{
    use std::fmt::Write;
    const EXTRA:usize=1024;
    let limit=base.len().saturating_add(EXTRA);
    let mut seen=std::collections::BTreeSet::new();
    let mut headers=Vec::new();
    // Prefer the nearest completed siblings. Retain inherited hints for a
    // nested split, but never carry the complete generated source.
    // Keep the previous recovery-context prefix byte-identical so existing
    // enriched checkpoint identities can still be loaded. Parent-part
    // hints occupy a separate suffix, never part of that legacy prefix.
    let parent_without_imports=parent.split_once(BLACKCHPOK_COMPLETE_IMPORTS_MARKER).map_or(parent,|(p,_)|p);
    let legacy_parent=parent_without_imports.split_once(BLACKCHPOK_INHERITED_OWNERSHIP_MARKER).map_or(parent_without_imports,|(p,_)|p);
    for line in prior.lines().rev().chain(legacy_parent.split_once(RECOVERY_OWNERSHIP_MARKER)
        .map(|(_,h)|h.lines()).into_iter().flatten()){
        let t=line.trim();
        let head=t.strip_prefix("pub(crate) ").or_else(||t.strip_prefix("pub ")).unwrap_or(t);
        let head=head.strip_prefix("async ").unwrap_or(head);
        if !["use ","struct ","enum ","trait ","type ","fn ","const ","static ","impl "].iter().any(|p|head.starts_with(*p)){continue;}
        // Preserve braced imports; omit function bodies and initializer
        // expressions from the advisory declaration view.
        let header=if head.starts_with("use "){
            if !t.ends_with(';'){continue;}
            t
        }else{
            t.split(['{','=']).next().unwrap_or(t).trim().trim_end_matches(';')
        };
        if header.is_empty()||header.len()>160||header.chars().any(char::is_control)||!seen.insert(header){continue;}
        headers.push(header);
        if headers.len()>=32{break;}
    }
    if !headers.is_empty(){
        base.push_str(RECOVERY_OWNERSHIP_MARKER);
        for header in headers{
            if base.len()+header.len()+2>limit{break;}
            let _=write!(base,"\n{};",header.trim_end_matches(';'));
        }
    }
    // The first child of a subdivided outer part used to lose all earlier
    // outer-part declarations. Nested children now retain those same hints,
    // within the original 1024-byte allowance. Never import prose or bodies
    // from the parent prompt. Old outer headers may be incomplete.
    let inherited=parent_without_imports.split_once(BLACKCHPOK_INHERITED_OWNERSHIP_MARKER)
        .or_else(||parent_without_imports.split_once(BLACKCHPOK_STAGED_OWNERSHIP_MARKER));
    if let Some((_,lines))=inherited{
        let mut suffix=String::new();
        for line in lines.lines().skip(1){
            let t=line.trim();
            if !t.ends_with(';'){break;}
            let t=t.trim_end_matches(';').trim();
            let head=t.strip_prefix("pub(crate) ").or_else(||t.strip_prefix("pub ")).unwrap_or(t);
            let head=head.strip_prefix("async ").unwrap_or(head);
            if !["use ","struct ","enum ","trait ","type ","fn ","const ","static ","impl "].iter().any(|p|head.starts_with(*p)){break;}
            let header=if head.starts_with("use "){
                // Reject truncated braced imports in old staged headers.
                if t.contains(['{','}',';','='])||t.ends_with("::"){continue;}
                t
            }else{t.split(['{','=',';']).next().unwrap_or(t).trim()};
            if header.is_empty()||header.len()>160||header.chars().any(char::is_control)
                ||base.lines().any(|l|l.trim().trim_end_matches(';')==header)||!seen.insert(header){continue;}
            if base.len()+BLACKCHPOK_INHERITED_OWNERSHIP_MARKER.len()+suffix.len()+header.len()+2>limit{break;}
            let _=write!(suffix,"\n{header};");
        }
        if !suffix.is_empty(){base.push_str(BLACKCHPOK_INHERITED_OWNERSHIP_MARKER);base.push_str(&suffix);}
    }
    blackchpok_complete_import_context(&mut base,prior,parent);
    base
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
        // Old complete children remain immutable and reusable under their
        // exact original key. Never relabel them as enriched-context output.
        let old_context=context.split_once(BLACKCHPOK_COMPLETE_IMPORTS_MARKER).map_or(context,|(p,_)|p);
        if old_context!=context{
            if let Some(saved)=self.io(self.store.load_recovery(self.index,self.parent,part,old_context,strategy))?{
                println!("MIGRATION_CAPACITY_RECOVERY\tstate=complete_import_checkpoint_reused");
                return Ok(saved);
            }
        }
        if old_context.starts_with("Recovery subdivision "){
            let previous=old_context.split_once(BLACKCHPOK_INHERITED_OWNERSHIP_MARKER).map_or(old_context,|(p,_)|p);
            if previous!=old_context{
                if let Some(saved)=self.io(self.store.load_recovery(self.index,self.parent,part,previous,strategy))?{
                    println!("MIGRATION_CAPACITY_RECOVERY\tstate=parent_context_checkpoint_reused");
                    return Ok(saved);
                }
            }
            if let Some((legacy,_))=previous.split_once(RECOVERY_OWNERSHIP_MARKER){
                if let Some(saved)=self.io(self.store.load_recovery(self.index,self.parent,part,legacy,strategy))?{
                    println!("MIGRATION_CAPACITY_RECOVERY\tstate=legacy_checkpoint_reused");
                    return Ok(saved);
                }
            }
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
    // Legacy outer plans may contain an empty fragment. Never classify
    // a known empty slice as a broken model configuration or call it.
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
        let child=format!("Recovery subdivision {}/{} of the original part. Return only Rust for these exact Python bytes; preserve ownership and behavior, no duplicate scaffolding. {required}",i+1,total);
        let child=blackchpok_recovery_context(child,context,&result.text);
        let c=translate_part_recovery(model,&part[range],GenerationStrategy::Compact,&child,required,stop,emit,depth-1,remaining,false)?;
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
                blackchpok_complete_import_context(&mut context,&result.text,"");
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
    let proposals=(0..receipt.suggestions.len()).filter_map(|ordinal|
        crate::native_migration_compiler::additive_machine_candidate(draft,receipt,ordinal)
            .map(|candidate|(ordinal,candidate))).collect::<Vec<_>>();
    store.blackchpok_first_unfailed_proposal(index,image,&proposals)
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
        // source work. Permission, lease, and physical I/O errors remain fatal.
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
        let mut saved=if recover&&status==Status::ReviewRequired{evidence!(store.recoverable_repair(i,&image,attempt))}else{None};
        let resume=recover&&status==Status::ReviewRequired&&evidence!(store.retryable_repair_intent(i,&image,attempt));
        match status{
            Status::VerifiedDraft=>{report.failed+=1;event(Phase::Failed);continue;},
            Status::ReviewRequired if !resume&&saved.is_none()=>{report.held+=1;event(Phase::Held);continue;},
            Status::Pending|Status::ReviewRequired=>(),
        }
        // A prior round may have saved exact generated bytes but received
        // CandidateIncomplete after confirmed compiler cleanup. The focus
        // scheduler advances its global attempt even then. Recover those
        // bytes under their original identity before spending another
        // inference. At most one saved repair per visit; normal fairness
        // and compiler fences still apply.
        let mut repair_attempt=attempt;
        if recover&&saved.is_none(){
            if let Some((earlier,text))=evidence!(store.blackchpok_earlier_recoverable_repair(i,&image,attempt)){
                repair_attempt=earlier;
                saved=Some(text);
                println!("MIGRATION_REPAIR_RECOVERY\tstate=prior_generated\tattempt={earlier}\taccepted=0");
            }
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
            // Preserve the checks on the actual latest alternative above.
            // Only substitute an exact strictly reduced failed seed for
            // ordinary repair; FreshBase still selects the immutable root.
            let better=if RepairStrategy::for_attempt(attempt).fresh_base(){None}
                else if let Some((text,meta))=&prior{
                    // Reuse the exact pinned Python bytes for both static
                    // seed comparison and subsequent generation. A failed
                    // source read cannot authorize a replacement seed.
                    if original.is_none(){
                        match source(s){
                            Ok(code) if !code.trim().is_empty()&&!code.contains('\0')=>original=Some(code),
                            _=>{report.held+=1;event(Phase::Held);continue;},
                        }
                    }
                    evidence!(store.blackchpok_better_failed_seed(i,&image,attempt,
                        original.as_deref().ok_or(Error::InvalidConfig)?,text,meta))
                }else{None};
            if let Some((text,meta))=better{
                let mut selected_diagnostics=None;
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
                prior_diagnostics=selected_diagnostics;
                println!("MIGRATION_REPAIR_SEED\tstate=strict_subset\taccepted=0");
                Some((text,meta))
            }else{prior}
        }else{None};
        let repaired=if let Some(text)=saved{
            event(Phase::RepairDrafted);
            text
        }else{
            let code=match original{
                Some(c)=>c,
                None=>match source(s){
                    Ok(c) if !c.trim().is_empty()&&!c.contains('\0')=>c,
                    _=>{report.held+=1;event(Phase::Held);continue;},
                },
            };
            if stop(){report.stopped=true;break;}
            let machine=evidence!(fresh_machine_trial(store,i,&image,&draft,&receipt));
            if !resume{evidence!(store.begin_repair(i,&image,attempt));}
            if let Some(ordinal)=machine{
                let text=evidence!(store.save_machine_repair_draft(i,&image,attempt,ordinal));
                crate::native_migration_contract::emit_static_review(&code,&text);
                event(Phase::MachineRepairDrafted);event(Phase::RepairDrafted);
                text
            }else{
            let strategy=RepairStrategy::for_attempt(attempt);
            let (repair_input,repair_evidence)=if strategy.fresh_base(){(draft,receipt)}
                else{prior.unwrap_or((draft,receipt))};
            let linked=prior_diagnostics.as_ref().filter(|v|v.view(&repair_evidence).is_some())
                .or_else(||root_diagnostics.as_ref().filter(|v|v.view(&repair_evidence).is_some()));
            event(Phase::Repairing);event(strategy_phase(strategy));
            // Advisory cross-module history is reconstructed from exact
            // local receipts. It cannot change the active repair evidence.
            let learned=store.blackchpok_repair_experience(i,&image).unwrap_or_else(|e|{
                eprintln!("MIGRATION_REPAIR_EXPERIENCE\tstate=unavailable\tkind={:?}",e.kind());vec![]
            });
            let repaired=match model.blackchpok_repair_with_experience(&code,&repair_input,&repair_evidence,strategy,linked,&learned){
                Ok(r)=>r,
                Err(e) if model_fatal(e)=>return Err(Error::Model(e)),
                Err(ModelError::DependencyReady)=>{report.held+=1;event(Phase::DependencyReview);event(Phase::Held);continue;},
                Err(e)=>{report.held+=1;event(model_phase(e));event(Phase::Held);continue;},
            };
            evidence!(store.save_repair_draft(i,&image,attempt,&repaired));
            crate::native_migration_contract::emit_static_review(&code,&repaired.text);
            event(Phase::RepairDrafted);
            repaired.text
            }
        };
        if let Some(previous)=evidence!(store.known_failure(i,&image,&repaired)){
            // Same candidate + same compiler image + verified failed
            // receipt: do not burn another compile on identical bytes.
            evidence!(store.finish_repair(i,&image,repair_attempt,&previous));
            report.held+=1;event(Phase::DuplicateRepair);continue;
        }
        if stop(){report.stopped=true;break;}
        event(Phase::Compiling);
        match compiler.check(&repaired){
            Ok(r) if r.state!=State::Blocked=>{
                evidence!(store.finish_repair(i,&image,repair_attempt,&r));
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
    blackchpok_initial_focus_with_recovery(store,schedule,image,None)
}
/// A newly initialized focus can finish a previously saved repair before
/// spending more inference on a failed original. Persisted focus remains
/// authoritative; never select a proof from a future global attempt.
pub fn blackchpok_initial_focus_with_recovery(store:&Store,schedule:&SourceSchedule,image:&str,attempt:Option<u64>)->Result<usize,Error>{
    if attempt==Some(0){return Err(Error::InvalidConfig);}
    let order=schedule.indices_for(store.sources()).ok_or(Error::InvalidConfig)?;
    let mut draft=None;let mut chunk=None;let mut pending=None;
    for &i in order{
        let status=match store.status(i){Ok(v)=>v,Err(e) if e.kind()==io::ErrorKind::InvalidData=>continue,Err(e)=>return Err(e.into())};
        match status{
            Status::VerifiedDraft=>match store.compiled_candidate(i,image){
                Ok(None)=>{
                    if let Some(n)=attempt{
                        let recoverable=(||->io::Result<bool>{
                            if !store.compile_receipt(i,image)?.is_some_and(|r|r.state==State::Failed){return Ok(false);}
                            // Respect a held current attempt. The normal
                            // per-file pipeline owns its evidence policy.
                            match store.repair_status(i,image,n)?{
                                Status::VerifiedDraft=>return Ok(false),
                                Status::ReviewRequired=>{
                                    if store.recoverable_repair(i,image,n)?.is_some(){return Ok(true);}
                                    if !store.retryable_repair_intent(i,image,n)?{return Ok(false);}
                                },
                                Status::Pending=>(),
                            }
                            Ok(store.blackchpok_earlier_recoverable_repair(i,image,n)?.is_some())
                        })();
                        match recoverable{
                            Ok(true)=>return Ok(i),
                            Ok(false)=>(),
                            Err(e) if e.kind()==io::ErrorKind::InvalidData=>continue,
                            Err(e)=>return Err(e.into()),
                        }
                    }
                    draft.get_or_insert(i);
                },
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
    fn blackchpok_focus_exit_retains_stage_without_private_error_text(){
        let mut turn=BlackchpokRepairTurn::default();
        turn.blackchpok_observe(Phase::Repairing);
        turn.blackchpok_observe(Phase::RepairDrafted);
        turn.blackchpok_observe(Phase::Compiling);
        let e=Error::Compiler(CompilerError::Uncertain);
        let exit=turn.blackchpok_exit(733,&e);
        let line=exit.blackchpok_encode();
        assert_eq!(BlackchpokFocusExit::blackchpok_parse(&line),Some(exit));
        assert_eq!(exit.reason,"compiler_uncertain");
        assert!(exit.model_trial&&exit.saved&&exit.repair_compile);
        let e=Error::Storage(io::Error::other("PRIVATE_PATH_OR_TOKEN"));
        let line=turn.blackchpok_exit(734,&e).blackchpok_encode();
        assert!(!line.contains("PRIVATE_PATH_OR_TOKEN"));
        assert!(line.contains("reason=storage_io"));
        for altered in [line.replace("storage_io","PRIVATE_PATH_OR_TOKEN"),
            line.replace("accepted=0","accepted=1"),line.replace("saved=1","saved=0"),
            line.replace("attempt=734","attempt=0"),format!("{line}\textra=1")]{
            assert!(BlackchpokFocusExit::blackchpok_parse(&altered).is_none());
        }
    }
    #[test]
    fn blackchpok_repair_turn_distinguishes_preparation_saved_and_compiled(){
        let report=Report{held:1,..Default::default()};
        let mut turn=BlackchpokRepairTurn::default();
        for phase in [Phase::Compiling,Phase::Repairing,Phase::ModelContextFull,Phase::Held]{
            turn.blackchpok_observe(phase);
        }
        let line=turn.blackchpok_summary(1,&report);
        assert!(line.contains("\tmodel_trial=1\tmachine_trial=0\tsaved=0\trepair_compile=0"));
        assert!(line.contains("\tcontext_full=1"));
        assert!(line.ends_with("\theld=1\tstopped=0\taccepted=0"));
        let mut recovered=BlackchpokRepairTurn::default();
        for phase in [Phase::RepairDrafted,Phase::Compiling,Phase::CompilerIncomplete]{
            recovered.blackchpok_observe(phase);
        }
        let line=recovered.blackchpok_summary(2,&report);
        assert!(line.contains("\tmodel_trial=0\tmachine_trial=0\tsaved=1\trepair_compile=1"));
        assert!(line.contains("\tcompiler_incomplete=1"));
        assert!(line.contains("\trepaired=0"));
        // Exercise the real coordinator event path with deterministic
        // model/compiler adapters. This is not physical model acceptance.
        let p=Temp::new();let src=sources();
        let store=Store::open(&p.0,&"c".repeat(40),&src).unwrap();
        let schedule=SourceSchedule::inventory(&src);
        let model=Fixture{calls:Cell::new(0),fail:false};
        let mut compiler=checker();let mut actual=BlackchpokRepairTurn::default();
        let report=blackchpok_run_focused(&store,&schedule,0,&model,&mut compiler,1,read,||false,
            |e|actual.blackchpok_observe(e.phase)).unwrap();
        let line=actual.blackchpok_summary(1,&report);
        assert!(line.contains("\tmodel_trial=1\tmachine_trial=0\tsaved=1\trepair_compile=1"));
        assert!(line.contains("\tmetadata_ready=1\trepaired=1\tfailed=0"));
        assert_eq!((model.calls.get(),compiler.calls),(2,2));
        assert!(line.ends_with("\taccepted=0"));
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
        assert_eq!(inventory.blackchpok_inventory_round_line(2),
            "PIPELINE_ROUND\tattempt=2\tmetadata_ready=1\theld=0\tfailed=0\tpending=1\taccepted=0");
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
        struct Probe(String,usize,Option<crate::native_migration_compiler::Compiler>);
        impl Compiler for Probe{
            fn image(&self)->&str{&self.0}
            fn check(&mut self,text:&str)->Result<Receipt,CompilerError>{
                self.1+=1;
                if let Some(real)=&mut self.2{return real.check(text,&||false);}
                let linked=text.contains("pub fn select_retention(")&&text.contains(DRAFT);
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
        let mut probe=Probe(image,0,real);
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
    fn blackchpok_initial_focus_prefers_verified_saved_repair_not_future_or_torn_bytes(){
        let p=Temp::new();
        let src=vec![Source{path:"a.py".into(),blob:"a".repeat(40)},Source{path:"b.py".into(),blob:"b".repeat(40)}];
        let store=Store::open(&p.0,&"c".repeat(40),&src).unwrap();
        let schedule=SourceSchedule::inventory(&src);
        let mut compiler=checker();let image=compiler.image.clone();
        let original="fn f()->i32 { false }";
        for i in 0..2{
            store.begin(i).unwrap();store.finish(i,&completion(original)).unwrap();
            store.save_compile_receipt(i,&compiler.check(original).unwrap()).unwrap();
        }
        store.begin_repair(1,&image,3).unwrap();
        store.save_repair_draft(1,&image,3,&completion("fn f()->i32 { 1 }")).unwrap();
        assert_eq!(blackchpok_initial_focus(&store,&schedule,&image).unwrap(),0);
        assert_eq!(blackchpok_initial_focus_with_recovery(&store,&schedule,&image,Some(2)).unwrap(),0);
        assert_eq!(blackchpok_initial_focus_with_recovery(&store,&schedule,&image,Some(3)).unwrap(),1);
        assert_eq!(blackchpok_initial_focus_with_recovery(&store,&schedule,&image,Some(4)).unwrap(),1);
        // An existing durable focus checkpoint is never replaced by the
        // newly computed priority, even if another file has saved output.
        assert_eq!(store.blackchpok_focus_for_attempt(&image,4,(0,2)).unwrap(),(0,2));
        let proposed=blackchpok_initial_focus_with_recovery(&store,&schedule,&image,Some(4)).unwrap();
        assert_eq!(store.blackchpok_focus_for_attempt(&image,4,(proposed,1)).unwrap(),(0,2));
        // A completed proof no longer requires recovery. Neither the
        // metadata result nor the priority can be counted as acceptance.
        let checked=compiler.check("fn f()->i32 { 1 }").unwrap();
        store.finish_repair(1,&image,3,&checked).unwrap();
        assert_eq!(blackchpok_initial_focus_with_recovery(&store,&schedule,&image,Some(4)).unwrap(),0);
        assert!(blackchpok_initial_focus_with_recovery(&store,&schedule,&image,Some(0)).is_err());
    }
    #[test]
    fn blackchpok_later_focus_recovers_saved_repair_after_incomplete_compile(){
        struct IncompleteOnce{inner:Checker}
        impl Compiler for IncompleteOnce{
            fn image(&self)->&str{&self.inner.image}
            fn check(&mut self,source:&str)->Result<Receipt,CompilerError>{
                if self.inner.calls==1{self.inner.calls+=1;return Err(CompilerError::CandidateIncomplete);}
                self.inner.check(source)
            }
        }
        let p=Temp::new();let src=sources();let rev="c".repeat(40);
        let store=Store::open(&p.0,&rev,&src).unwrap();
        let schedule=SourceSchedule::inventory(&src);
        let model=Fixture{calls:Cell::new(0),fail:false};
        let mut compiler=IncompleteOnce{inner:checker()};
        let image=compiler.image().to_owned();
        let mut phases=vec![];
        let first=blackchpok_run_focused(&store,&schedule,0,&model,&mut compiler,1,read,||false,|e|phases.push(e.phase)).unwrap();
        assert_eq!((first.held,model.calls.get(),compiler.inner.calls),(1,2,2));
        assert!(phases.contains(&Phase::CompilerIncomplete));
        assert_eq!(store.recoverable_repair(0,&image,1).unwrap().as_deref(),Some("fn f()->i32 { 1 }"));
        drop(store);
        let store=Store::open(&p.0,&rev,&src).unwrap();
        phases.clear();
        let next=blackchpok_run_focused(&store,&schedule,0,&model,&mut compiler,7,read,||false,|e|phases.push(e.phase)).unwrap();
        assert_eq!((next.metadata_ready,next.repaired,model.calls.get(),compiler.inner.calls),(1,1,2,3));
        assert!(phases.contains(&Phase::RepairDrafted)&&!phases.contains(&Phase::Repairing));
        assert_eq!(store.repair_receipt(0,&image,1).unwrap().state,State::Compiled);
        assert_eq!(store.repair_status(0,&image,7).unwrap(),Status::Pending);
        assert_eq!(store.verified_draft(0).unwrap(),"fn f()->i32 { false }");
        assert!(store.blackchpok_earlier_recoverable_repair(0,&image,8).unwrap().is_none());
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
    fn blackchpok_recursive_ownership_hints_are_bounded_and_inherited(){
        let parent=blackchpok_recovery_context("parent".into(),"","use std::{fmt,io};\nstruct Choice { value: i32 }\nfn earlier() { /* private body */ }\nconst VALUE: i32 = 42;");
        assert!(parent.contains("use std::{fmt,io};")&&parent.contains("struct Choice;")&&parent.contains("fn earlier();"));
        assert!(!parent.contains("private body")&&!parent.contains("value: i32")&&!parent.contains("42"));
        let child=blackchpok_recovery_context("child".into(),&parent,"fn next() { /* another body */ }");
        assert!(child.contains("fn next();")&&child.contains("struct Choice;"));
        assert!(!child.contains("another body"));
        let many=(0..1000).map(|i|format!("struct Item{i};\n")).collect::<String>();
        let bounded=blackchpok_recovery_context("child".into(),&parent,&many);
        assert!(bounded.len()<="child".len()+1024&&bounded.contains("Item999")&&!bounded.contains("Item0;"));
    }
    #[test]
    fn blackchpok_complete_grouped_imports_survive_recovery_without_changing_old_prefix(){
        let prior="use std::{io,fmt};\nuse std::{io,fmt};\nuse std::{nested::{A,B},C};\nuse std::{broken;\nuse std::{x}; fn injected() {}\nconst SECRET:i32=123;";
        let mut outer="Existing parent prompt".to_owned();
        blackchpok_complete_import_context(&mut outer,prior,"");
        let (prefix,imports)=outer.split_once(BLACKCHPOK_COMPLETE_IMPORTS_MARKER).unwrap();
        assert_eq!(prefix,"Existing parent prompt");
        assert_eq!(imports.matches("use std::{io,fmt};").count(),1);
        assert!(imports.contains("use std::{nested::{A,B},C};"));
        assert!(!imports.contains("broken")&&!imports.contains("injected")&&!imports.contains("SECRET"));
        assert!(outer.len()-prefix.len()<=512);
        let old=blackchpok_recovery_context("Recovery subdivision fixture".into(),"Existing parent prompt","fn sibling() {}");
        let child=blackchpok_recovery_context("Recovery subdivision fixture".into(),&outer,"fn sibling() {}");
        assert_eq!(child.split_once(BLACKCHPOK_COMPLETE_IMPORTS_MARKER).unwrap().0,old);
        assert!(child.contains("use std::{io,fmt};"));
        let nested=blackchpok_recovery_context("Recovery subdivision nested".into(),&child,"");
        assert!(nested.contains("use std::{io,fmt};"));
    }
    #[test]
    fn blackchpok_parent_part_ownership_survives_nested_capacity_recovery(){
        let outline=crate::native_migration_parts::planning_outline("class Choice:\n    pass\ndef run():\n    pass\n");
        let mut outer="Module part 2/2.".to_owned();
        append_module_context(&mut outer,&outline,3..5,
            "use std::path::PathBuf;\nuse std::{io,fmt};\nstruct Choice { value: i32 }\nconst LIMIT: i32 = 42;\nfn earlier() { /* body */ }");
        outer.push_str("\nRequired Rust interface: do not copy this prose.");
        let first=blackchpok_recovery_context("Recovery subdivision 1/2".into(),&outer,"");
        assert!(first.contains("struct Choice;")&&first.contains("fn earlier();")&&first.contains("use std::path::PathBuf;"));
        assert!(!first.contains("value: i32")&&!first.contains("42")&&!first.contains("copy this prose")&&!first.contains("use std::;"));
        let nested=blackchpok_recovery_context("Recovery subdivision 2/2".into(),&first,"fn sibling() {}");
        assert!(nested.contains("fn sibling();")&&nested.contains("struct Choice;"));
        let old=blackchpok_recovery_context("Recovery subdivision 2/2".into(),"","fn sibling() {}");
        assert_eq!(nested.split_once(BLACKCHPOK_INHERITED_OWNERSHIP_MARKER).unwrap().0,old);
        assert!(nested.len()<="Recovery subdivision 2/2".len()+1024);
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
            let result=cache.checked(cache.translate_part(part,GenerationStrategy::Compact,"Recovery subdivision fixture")).unwrap().unwrap();
            assert_eq!(result.text,"fn recovered() {}");assert_eq!(model.0.get(),1);
        }
        drop(store);
        let store=Store::open(&p.0,&rev,&src).unwrap();
        let cache=RecoveryCheckpoint::new(&model,&store,0,1);
        let result=cache.checked(cache.translate_part(part,GenerationStrategy::Compact,"Recovery subdivision fixture")).unwrap().unwrap();
        assert_eq!(result.text,"fn recovered() {}");assert_eq!(model.0.get(),1);
        let enriched=blackchpok_recovery_context("Recovery subdivision fixture".into(),"","struct Earlier;");
        let result=cache.checked(cache.translate_part(part,GenerationStrategy::Compact,&enriched)).unwrap().unwrap();
        assert_eq!(result.text,"fn recovered() {}");assert_eq!(model.0.get(),1);
        assert!(store.load_recovery(0,1,part,&enriched,GenerationStrategy::Compact).unwrap().is_none());
        let outer=format!("parent{BLACKCHPOK_STAGED_OWNERSHIP_MARKER}\nstruct Outer;");
        let inherited=blackchpok_recovery_context("Recovery subdivision fixture".into(),&outer,"struct Earlier;");
        let result=cache.checked(cache.translate_part(part,GenerationStrategy::Compact,&inherited)).unwrap().unwrap();
        assert_eq!(result.text,"fn recovered() {}");assert_eq!(model.0.get(),1);
        let old_key=blackchpok_recovery_context("Recovery subdivision fixture 2".into(),"","struct Earlier;");
        let old_result=completion("fn old_enriched() {}");
        store.save_recovery(0,1,part,&old_key,GenerationStrategy::Compact,&old_result).unwrap();
        let new_key=blackchpok_recovery_context("Recovery subdivision fixture 2".into(),&outer,"struct Earlier;");
        let result=cache.checked(cache.translate_part(part,GenerationStrategy::Compact,&new_key)).unwrap().unwrap();
        assert_eq!(result.text,"fn old_enriched() {}");assert_eq!(model.0.get(),1);
        assert!(store.load_recovery(0,1,part,&new_key,GenerationStrategy::Compact).unwrap().is_none());
        let mut import_key=old_key.clone();
        blackchpok_complete_import_context(&mut import_key,"use std::{io,fmt};","");
        let result=cache.checked(cache.translate_part(part,GenerationStrategy::Compact,&import_key)).unwrap().unwrap();
        assert_eq!(result.text,"fn old_enriched() {}");assert_eq!(model.0.get(),1);
        assert!(store.load_recovery(0,1,part,&import_key,GenerationStrategy::Compact).unwrap().is_none());
        assert!(store.load_recovery(0,1,part,"different context",GenerationStrategy::Compact).unwrap().is_none());
        assert!(store.load_recovery(0,2,part,"Recovery subdivision fixture",GenerationStrategy::Compact).unwrap().is_none());
        assert!(store.load_recovery(0,1,part,"Recovery subdivision fixture",GenerationStrategy::Direct).unwrap().is_none());
        assert!(store.load_recovery(0,1,"def g(): pass","Recovery subdivision fixture",GenerationStrategy::Compact).unwrap().is_none());
        assert_ne!(store.status(0).unwrap(),Status::VerifiedDraft);
        let path=std::fs::read_dir(store.root()).unwrap().map(|e|e.unwrap().path())
            .find(|p|p.file_name().unwrap().to_string_lossy().contains(".recovery-")
                &&std::fs::read_to_string(p).is_ok_and(|text|text.contains("fn recovered() {}"))).unwrap();
        std::fs::write(path,b"damaged").unwrap();
        assert!(matches!(cache.checked(cache.translate_part(part,GenerationStrategy::Compact,"Recovery subdivision fixture")),Err(Error::Storage(_))));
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
        assert!(matches!(translate_part_adaptive(&model,"\n\n",GenerationStrategy::Direct,"parent","",&||false,&mut |_|{},5),
            Err(ModelError::ContextFull)));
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
