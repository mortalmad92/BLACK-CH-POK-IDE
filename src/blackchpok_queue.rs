//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-QUEUE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: Durable scoped tasks, single writer, operation receipts and restart fences.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, rust/blackchpok_queue.rs.
//! Native queue persistence candidate, isolated from legacy queue.json.
//! Single cooperative writer in a trusted local blackchpok_profile directory. No tool
//! execution or Guardian authorization here. Durable operation claims and
//! receipts are local bookkeeping, not independent evidence of external effects.
//! OS-managed writer lifetime, Unix directory fsync and Windows write-through
//! replacement. Physical power-loss guarantees still require hardware blackchpok_tests.
#![forbid(unsafe_code)]

use crate::blackchpok_autonomous_policy::{blackchpok_next_ready, BlackChpokQueueGate, BlackChpokQueueTask, BlackChpokTaskStatus};
use crate::blackchpok_durable::{blackchpok_lock_writer, blackchpok_unlock_writer, blackchpok_publish_replace, blackchpok_sync_directory, blackchpok_writer_options};
use std::{collections::HashSet, fs::{self, File, OpenOptions}, io::{self, Read, Write},
    path::{Path, PathBuf}};

// Test-only logical byte accounting at every queue file write boundary.
// Successful write_all calls are counted, not OS cache flushes, metadata,
// device sectors or physical NAND writes. The production path is unchanged.
#[cfg(test)]
std::thread_local!{
    static BLACKCHPOK_TEST_WRITTEN_BYTES:std::cell::Cell<u64>=const{std::cell::Cell::new(0)};
}
#[inline]
fn blackchpok_write_bytes(writer:&mut impl Write,bytes:&[u8])->io::Result<()>{
    writer.write_all(bytes)?;
    #[cfg(test)]
    BLACKCHPOK_TEST_WRITTEN_BYTES.with(|n|n.set(n.get().checked_add(bytes.len() as u64).expect("test byte counter overflow")));
    Ok(())
}
#[cfg(test)]
fn blackchpok_test_reset_written_bytes()->u64{
    BLACKCHPOK_TEST_WRITTEN_BYTES.with(|n|n.replace(0))
}
const BLACKCHPOK_MAGIC_V1: &[u8] = b"BCPQNEW01";
const BLACKCHPOK_MAGIC_V2: &[u8] = b"BCPQNEW02";
const BLACKCHPOK_MAGIC: &[u8] = b"BCPQNEW03";
// New profiles only. Exact backward text references; no external archive authority.
const BLACKCHPOK_MAGIC_V4: &[u8] = b"BCPQNEW04";
const BLACKCHPOK_MAGIC_V5: &[u8] = b"BCPQNEW05";
const BLACKCHPOK_MAGIC_V6: &[u8] = b"BCPQNEW06";
// Tree directory is selected only for new profiles. Existing V6 roots
// keep the same wire format and bounded flat directory.
const BLACKCHPOK_MAGIC_V7: &[u8] = b"BCPQNEW07";
const BLACKCHPOK_MAGIC_V8: &[u8] = b"BCPQNEW08";
const BLACKCHPOK_METADATA_PAGE_ROWS:usize=128;
const BLACKCHPOK_METADATA_MAX_PAGES:usize=4096;
// The V6 directory retains its explicit page bound; no independent
// total-history row or aggregate startup graph allocation limit.
const BLACKCHPOK_METADATA_MAX_COST:usize=256*1024*1024;
const BLACKCHPOK_TEXT_REFERENCE: u64 = 1u64 << 63;
const BLACKCHPOK_MAX_OPERATIONS: usize = 4096;
const BLACKCHPOK_MAX_BYTES: usize = 64 * 1024 * 1024;
const BLACKCHPOK_MAX_TASKS: usize = 16384;
const BLACKCHPOK_MAX_FIELD: usize = 1024 * 1024;
const BLACKCHPOK_MAX_ID: usize = 256;
const BLACKCHPOK_MAX_DEPS: usize = 8192;
const BLACKCHPOK_SNAPSHOT: &str = "blackchpok_queue.v1";
const BLACKCHPOK_STAGED: &str = "blackchpok_queue.v1.staged";
const BLACKCHPOK_LOCK: &str = "blackchpok_queue.v1.writer";
const BLACKCHPOK_LOCK_MARKER: &[u8] = b"BLACKCHPOK-QUEUE-LEASE-1\n";
const BLACKCHPOK_RECOVERY_STAGE: &str = "blackchpok_queue.v1.recovery";

fn blackchpok_invalid(msg: &'static str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, msg) }
fn blackchpok_denied(msg: &'static str) -> io::Error { io::Error::new(io::ErrorKind::PermissionDenied, msg) }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlackChpokNewTask {
    pub id: String,
    pub chat_id: String,
    /// Canonical workspace identity supplied by the trusted caller.
    pub workspace: String,
    pub goal: String,
    pub from_user: bool,
    pub dependencies: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlackChpokTask {
    pub spec: BlackChpokNewTask,
    pub status: BlackChpokTaskStatus,
    pub recovery_required: bool,
    pub attempt: u64,
    pub result: String,
    // None denotes legacy/uninitialized evidence, never an empty verified journal.
    journal: Option<Vec<BlackChpokOperationReceipt>>,
    // Runtime-only projection of a verified immutable page. Never encoded.
    archived_journal: Option<BlackChpokJournalSummary>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlackChpokTicket {
    pub id: String,
    pub chat_id: String,
    pub workspace: String,
    pub attempt: u64,
}

// One bounded search window; every retained history page remains addressable.
pub(crate) const BLACKCHPOK_CHAT_SEARCH_PAGES:usize=4;
pub(crate) const BLACKCHPOK_CHAT_PAGE_SIZE:usize=32;

pub(crate) struct BlackChpokDisplayRow{
    pub(crate) task:BlackChpokTask,
    pub(crate) cold:bool,
    pub(crate) result_len:usize,
    pub(crate) dependency_count:usize,
}

/// Opaque locally bound identity; the trusted host assigns it to an exact
/// Guardian-approved operation. Never use model arguments, paths or secrets.
pub type BlackChpokOperationId = [u8; 16];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokOperationState { Pending, ConfirmedEffect, ConfirmedNoEffect, Uncertain }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlackChpokOperationReceipt {
    pub id: BlackChpokOperationId,
    pub binding: BlackChpokOperationId,
    pub state: BlackChpokOperationState,
    pub evidence: Option<BlackChpokOperationId>,
    /// Full independently recorded digest of the exact private edit evidence.
    /// Legacy or non-edit claims carry None and cannot authorize SHA-256 rollback.
    pub evidence_sha256: Option<[u8;32]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlackChpokOperationClaim {
    ticket: BlackChpokTicket,
    id: BlackChpokOperationId,
    binding: BlackChpokOperationId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokOperationOutcome {
    ConfirmedEffect(BlackChpokOperationId),
    ConfirmedNoEffect(BlackChpokOperationId),
    Uncertain,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlackChpokJournalSummary {
    pub pending: usize,
    pub confirmed_effect: usize,
    pub confirmed_no_effect: usize,
    pub uncertain: usize,
}
impl BlackChpokJournalSummary {
    fn blackchpok_resolved(self) -> bool { self.pending == 0 && self.uncertain == 0 }
}
fn blackchpok_opaque(id: &BlackChpokOperationId) -> bool { id.iter().any(|&b| b != 0) }
impl BlackChpokOperationReceipt {
    fn blackchpok_valid(&self) -> bool {
        blackchpok_opaque(&self.id) && blackchpok_opaque(&self.binding)
            && self.evidence_sha256.is_none_or(|digest|digest!=[0;32]) && match self.state {
            BlackChpokOperationState::Pending | BlackChpokOperationState::Uncertain => self.evidence.is_none(),
            _ => self.evidence.as_ref().is_some_and(blackchpok_opaque),
        }
    }
}

impl BlackChpokTask {
    pub fn blackchpok_receipts(&self) -> Option<&[BlackChpokOperationReceipt]> { self.journal.as_deref() }
    pub fn blackchpok_journal_summary(&self) -> Option<BlackChpokJournalSummary> {
        if let Some(summary)=self.archived_journal{return Some(summary);}
        let mut s = BlackChpokJournalSummary::default();
        for receipt in self.blackchpok_receipts()? {
            match receipt.state {
                BlackChpokOperationState::Pending => s.pending += 1,
                BlackChpokOperationState::ConfirmedEffect => s.confirmed_effect += 1,
                BlackChpokOperationState::ConfirmedNoEffect => s.confirmed_no_effect += 1,
                BlackChpokOperationState::Uncertain => s.uncertain += 1,
            }
        }
        Some(s)
    }
    fn blackchpok_ticket(&self) -> BlackChpokTicket {
        BlackChpokTicket { id: self.spec.id.clone(), chat_id: self.spec.chat_id.clone(),
            workspace: self.spec.workspace.clone(), attempt: self.attempt }
    }
}

/// Evidence from the trusted journal verifier, never from model output.
/// This type is a contract, not cryptographic authentication.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokVerifiedOutcome { Completed, NoEffects, FailedSettled }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct BlackChpokQueueState { generation: u64, paused: bool, tasks: Vec<BlackChpokTask> }

fn blackchpok_valid_id(s: &str) -> bool { !s.trim().is_empty() && s.len() <= BLACKCHPOK_MAX_ID }
fn blackchpok_valid_spec(s: &BlackChpokNewTask) -> bool {
    blackchpok_valid_spec_mode(s,false)
}
fn blackchpok_valid_spec_mode(s:&BlackChpokNewTask,projected:bool)->bool{
    blackchpok_valid_id(&s.id) && blackchpok_valid_id(&s.chat_id)
        && !s.workspace.trim().is_empty() && s.workspace.len() <= BLACKCHPOK_MAX_FIELD
        && (if projected{s.goal.is_empty()&&s.dependencies.is_empty()}else{!s.goal.trim().is_empty()&&s.goal.len()<=BLACKCHPOK_MAX_FIELD})
        && s.dependencies.len() <= BLACKCHPOK_MAX_DEPS
        && s.dependencies.iter().all(|d| blackchpok_valid_id(d) && d != &s.id)
        && s.dependencies.iter().collect::<HashSet<_>>().len() == s.dependencies.len()
}
fn blackchpok_validate(state: &BlackChpokQueueState) -> io::Result<()> {
    blackchpok_validate_mode(state,false,BLACKCHPOK_MAX_TASKS)
}
fn blackchpok_validate_mode(state:&BlackChpokQueueState,external:bool,max:usize)->io::Result<()>{
    if state.tasks.len()>max{return Err(blackchpok_invalid("Queue bounds"));}
    use std::collections::HashMap;
    let mut ids: HashMap<&str, (&str, &str)> = HashMap::new();
    let mut chats: HashMap<&str, &str> = HashMap::new();
    let mut active = 0;
    for t in &state.tasks {
        if !blackchpok_valid_spec_mode(&t.spec,t.archived_journal.is_some()) || ids.contains_key(t.spec.id.as_str()) || t.result.len() > BLACKCHPOK_MAX_FIELD
            || t.attempt > state.generation
            || (t.attempt == 0 && (t.status == BlackChpokTaskStatus::Active || t.recovery_required))
            || (t.recovery_required && t.status != BlackChpokTaskStatus::Paused)
        { return Err(blackchpok_invalid("Invalid queue task")); }
        // The enqueue contract admits only existing, same-scope prerequisites.
        // Validate the persisted graph too, rather than trusting its blackchpok_checksum.
        let scope = (t.spec.chat_id.as_str(), t.spec.workspace.as_str());
        if t.spec.dependencies.iter().any(|d|match ids.get(d.as_str()){
            Some(prior)=>*prior!=scope,
            None=>!external,
        }) {
            return Err(blackchpok_invalid("Invalid persisted prerequisite"));
        }
        if chats.insert(scope.0, scope.1).is_some_and(|old| old != scope.1) {
            return Err(blackchpok_invalid("Conflicting persisted workspace"));
        }
        ids.insert(t.spec.id.as_str(), scope);
        if let Some(summary)=t.archived_journal{
            if t.journal.is_some()||t.attempt==0||t.recovery_required||!t.result.is_empty()||!t.spec.dependencies.is_empty()
                ||!matches!(t.status,BlackChpokTaskStatus::Done|BlackChpokTaskStatus::Failed)
                ||!summary.blackchpok_resolved(){
                return Err(blackchpok_invalid("Invalid archived journal projection"));
            }
        }
        if let Some(journal) = &t.journal {
            if t.attempt == 0 || journal.len() > BLACKCHPOK_MAX_OPERATIONS
                || journal.iter().any(|r| !r.blackchpok_valid())
                || journal.iter().map(|r| r.id).collect::<HashSet<_>>().len() != journal.len()
            { return Err(blackchpok_invalid("Invalid operation journal")); }
            let summary = t.blackchpok_journal_summary().unwrap();
            if summary.pending + summary.uncertain > 1
                || (!summary.blackchpok_resolved() && t.status != BlackChpokTaskStatus::Active && !t.recovery_required)
                || (t.status == BlackChpokTaskStatus::Pending && summary.confirmed_effect != 0)
            { return Err(blackchpok_invalid("Invalid journal lifecycle")); }
        }
        if t.status == BlackChpokTaskStatus::Active { active += 1; }
    }
    if active > 1 { return Err(blackchpok_invalid("Multiple active tasks")); }
    Ok(())
}

// Integrity check for accidental storage corruption, not authentication.
pub(crate) fn blackchpok_checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100000001b3))
}
fn blackchpok_put_num(out: &mut Vec<u8>, n: u64) -> io::Result<()> {
    if out.len() > BLACKCHPOK_MAX_BYTES - 8 { return Err(blackchpok_invalid("Queue bytes")); }
    out.extend_from_slice(&n.to_le_bytes()); Ok(())
}
fn blackchpok_put_text(out: &mut Vec<u8>, s: &str) -> io::Result<()> {
    if s.len() > BLACKCHPOK_MAX_FIELD { return Err(blackchpok_invalid("Queue field")); }
    blackchpok_put_num(out, s.len() as u64)?;
    if s.len() > BLACKCHPOK_MAX_BYTES - out.len() { return Err(blackchpok_invalid("Queue bytes")); }
    out.extend_from_slice(s.as_bytes()); Ok(())
}
fn blackchpok_status_code(s: BlackChpokTaskStatus) -> u64 {
    match s { BlackChpokTaskStatus::Pending => 0, BlackChpokTaskStatus::Active => 1, BlackChpokTaskStatus::Done => 2,
        BlackChpokTaskStatus::Failed => 3, BlackChpokTaskStatus::Paused => 4, BlackChpokTaskStatus::Cancelled => 5 }
}
fn blackchpok_encode(state: &BlackChpokQueueState) -> io::Result<Vec<u8>> {
    blackchpok_encode_mode(state,true)
}
// Existing V1/V2/V3 profiles retain their existing V3 write path. No
// automatic upgrade of a previously committed profile to V4.
fn blackchpok_encode_mode(state:&BlackChpokQueueState,compact:bool)->io::Result<Vec<u8>>{
    blackchpok_encode_mode_external(state,compact,false)
}
fn blackchpok_encode_mode_external(state:&BlackChpokQueueState,compact:bool,external:bool)->io::Result<Vec<u8>>{
    if state.tasks.iter().any(|t|t.archived_journal.is_some()){
        return Err(blackchpok_invalid("Cannot encode archived journal projection"));
    }
    if external{blackchpok_validate_mode(state,true,BLACKCHPOK_MAX_TASKS)?;}else{blackchpok_validate(state)?;}
    let mut out = if compact{BLACKCHPOK_MAGIC_V4}else{BLACKCHPOK_MAGIC}.to_vec();
    let mut seen=std::collections::HashMap::<(usize,&str),usize>::new();
    let mut expanded_extra=0usize;
    blackchpok_put_num(&mut out, state.generation)?;
    blackchpok_put_num(&mut out, u64::from(state.paused))?;
    blackchpok_put_num(&mut out, state.tasks.len() as u64)?;
    for (index,t) in state.tasks.iter().enumerate(){
        blackchpok_put_text(&mut out,&t.spec.id)?;
        for (field,value) in [&t.spec.chat_id,&t.spec.workspace,&t.spec.goal,&t.result].into_iter().enumerate(){
            if compact&&!value.is_empty(){
                if let Some(&previous)=seen.get(&(field,value.as_str())){
                    expanded_extra=expanded_extra.checked_add(value.len()).ok_or_else(||blackchpok_invalid("Expanded queue bytes"))?;
                    if expanded_extra>BLACKCHPOK_MAX_BYTES{return Err(blackchpok_invalid("Expanded queue bytes"));}
                    blackchpok_put_num(&mut out,BLACKCHPOK_TEXT_REFERENCE|previous as u64)?;
                    continue;
                }
                seen.insert((field,value.as_str()),index);
            }
            blackchpok_put_text(&mut out,value)?;
        }
        blackchpok_put_num(&mut out, u64::from(t.spec.from_user))?;
        blackchpok_put_num(&mut out, blackchpok_status_code(t.status))?;
        blackchpok_put_num(&mut out, u64::from(t.recovery_required))?;
        blackchpok_put_num(&mut out, t.attempt)?;
        blackchpok_put_num(&mut out, t.spec.dependencies.len() as u64)?;
        for dep in &t.spec.dependencies { blackchpok_put_text(&mut out, dep)?; }
        blackchpok_put_num(&mut out, u64::from(t.journal.is_some()))?;
        if let Some(journal) = &t.journal {
            blackchpok_put_num(&mut out, journal.len() as u64)?;
            for receipt in journal {
                // Fixed-width blackchpok_opaque identifiers only.
                if out.len() > BLACKCHPOK_MAX_BYTES - 104 { return Err(blackchpok_invalid("Queue bytes")); }
                out.extend_from_slice(&receipt.id);
                out.extend_from_slice(&receipt.binding);
                blackchpok_put_num(&mut out, match receipt.state {
                    BlackChpokOperationState::Pending => 0, BlackChpokOperationState::ConfirmedEffect => 1,
                    BlackChpokOperationState::ConfirmedNoEffect => 2, BlackChpokOperationState::Uncertain => 3,
                })?;
                blackchpok_put_num(&mut out, u64::from(receipt.evidence.is_some()))?;
                if let Some(id) = receipt.evidence { out.extend_from_slice(&id); }
                blackchpok_put_num(&mut out,u64::from(receipt.evidence_sha256.is_some()))?;
                if let Some(digest)=receipt.evidence_sha256{out.extend_from_slice(&digest);}
            }
        }
    }
    // The expanded V3-equivalent size remains bounded, including checksum.
    // Back references cannot amplify a small untrusted snapshot into unbounded RAM.
    if out.len().checked_add(8).and_then(|n|n.checked_add(expanded_extra)).is_none_or(|n|n>BLACKCHPOK_MAX_BYTES){
        return Err(blackchpok_invalid("Expanded queue bytes"));
    }
    let sum = blackchpok_checksum(&out);
    blackchpok_put_num(&mut out, sum)?;
    Ok(out)
}
struct BlackChpokQueueReader<'a>(&'a [u8]);
impl<'a> BlackChpokQueueReader<'a> {
    fn blackchpok_take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        if n > self.0.len() { return Err(blackchpok_invalid("Truncated queue")); }
        let (head, tail) = self.0.split_at(n); self.0 = tail; Ok(head)
    }
    fn blackchpok_num(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.blackchpok_take(8)?.try_into().unwrap()))
    }
    fn blackchpok_count(&mut self, max: usize) -> io::Result<usize> {
        let n = self.blackchpok_num()?;
        if n > max as u64 { return Err(blackchpok_invalid("Queue count")); } Ok(n as usize)
    }
    fn blackchpok_text(&mut self) -> io::Result<String> {
        let n = self.blackchpok_count(BLACKCHPOK_MAX_FIELD)?;
        String::from_utf8(self.blackchpok_take(n)?.to_vec()).map_err(|_| blackchpok_invalid("Queue UTF-8"))
    }
    fn blackchpok_boolean(&mut self) -> io::Result<bool> {
        match self.blackchpok_num()? { 0 => Ok(false), 1 => Ok(true), _ => Err(blackchpok_invalid("Queue bool")) }
    }
}
fn blackchpok_compact_text(r:&mut BlackChpokQueueReader<'_>,tasks:&[BlackChpokTask],field:usize,expanded:&mut usize)->io::Result<String>{
    let word=r.blackchpok_num()?;
    if word&BLACKCHPOK_TEXT_REFERENCE==0{
        if word>BLACKCHPOK_MAX_FIELD as u64{return Err(blackchpok_invalid("Queue field"));}
        return String::from_utf8(r.blackchpok_take(word as usize)?.to_vec()).map_err(|_|blackchpok_invalid("Queue UTF-8"));
    }
    let index=usize::try_from(word&!BLACKCHPOK_TEXT_REFERENCE).map_err(|_|blackchpok_invalid("Queue text reference"))?;
    // Only prior fully decoded tasks, and only the same field. No cycles,
    // forward references, external pointers or cross-field reinterpretation.
    let task=tasks.get(index).ok_or_else(||blackchpok_invalid("Queue text reference"))?;
    let value=match field{
        0=>&task.spec.chat_id,1=>&task.spec.workspace,2=>&task.spec.goal,3=>&task.result,
        _=>return Err(blackchpok_invalid("Queue text field")),
    };
    *expanded=(*expanded).checked_add(value.len()).filter(|&n|n<=BLACKCHPOK_MAX_BYTES)
        .ok_or_else(||blackchpok_invalid("Expanded queue bytes"))?;
    Ok(value.clone())
}
fn blackchpok_decode(bytes: &[u8]) -> io::Result<BlackChpokQueueState> {
    blackchpok_decode_external(bytes,false)
}
fn blackchpok_decode_external(bytes:&[u8],external:bool)->io::Result<BlackChpokQueueState>{
    let legacy = bytes.starts_with(BLACKCHPOK_MAGIC_V1);
    let v2=bytes.starts_with(BLACKCHPOK_MAGIC_V2);
    let compact=bytes.starts_with(BLACKCHPOK_MAGIC_V4);
    if bytes.len() > BLACKCHPOK_MAX_BYTES || bytes.len() < BLACKCHPOK_MAGIC.len()+32
        || (!legacy && !v2 && !compact && !bytes.starts_with(BLACKCHPOK_MAGIC)) {
        return Err(blackchpok_invalid("Queue format"));
    }
    let (body, sum) = bytes.split_at(bytes.len()-8);
    if blackchpok_checksum(body) != u64::from_le_bytes(sum.try_into().unwrap()) { return Err(blackchpok_invalid("Queue blackchpok_checksum")); }
    let mut r = BlackChpokQueueReader(&body[BLACKCHPOK_MAGIC.len()..]);
    let generation = r.blackchpok_num()?;
    let paused = r.blackchpok_boolean()?;
    let count = r.blackchpok_count(BLACKCHPOK_MAX_TASKS)?;
    let mut tasks = Vec::with_capacity(count);
    let mut expanded=bytes.len();
    for _ in 0..count {
        let id=r.blackchpok_text()?;
        let (chat_id,workspace,goal,result)=if compact{
            (blackchpok_compact_text(&mut r,&tasks,0,&mut expanded)?,
             blackchpok_compact_text(&mut r,&tasks,1,&mut expanded)?,
             blackchpok_compact_text(&mut r,&tasks,2,&mut expanded)?,
             blackchpok_compact_text(&mut r,&tasks,3,&mut expanded)?)
        }else{
            (r.blackchpok_text()?,r.blackchpok_text()?,r.blackchpok_text()?,r.blackchpok_text()?)
        };
        let from_user = r.blackchpok_boolean()?;
        let status = match r.blackchpok_num()? {
            0 => BlackChpokTaskStatus::Pending, 1 => BlackChpokTaskStatus::Active, 2 => BlackChpokTaskStatus::Done,
            3 => BlackChpokTaskStatus::Failed, 4 => BlackChpokTaskStatus::Paused, 5 => BlackChpokTaskStatus::Cancelled,
            _ => return Err(blackchpok_invalid("Queue status")),
        };
        let recovery_required = r.blackchpok_boolean()?; let attempt = r.blackchpok_num()?;
        let n = r.blackchpok_count(BLACKCHPOK_MAX_DEPS)?;
        let mut dependencies = Vec::with_capacity(n);
        for _ in 0..n { dependencies.push(r.blackchpok_text()?); }
        let journal = if !legacy && r.blackchpok_boolean()? {
            let count = r.blackchpok_count(BLACKCHPOK_MAX_OPERATIONS)?;
            let mut receipts = Vec::with_capacity(count);
            for _ in 0..count {
                let id = r.blackchpok_take(16)?.try_into().unwrap();
                let binding = r.blackchpok_take(16)?.try_into().unwrap();
                let state = match r.blackchpok_num()? {
                    0 => BlackChpokOperationState::Pending, 1 => BlackChpokOperationState::ConfirmedEffect,
                    2 => BlackChpokOperationState::ConfirmedNoEffect, 3 => BlackChpokOperationState::Uncertain,
                    _ => return Err(blackchpok_invalid("Operation state")),
                };
                let evidence = if r.blackchpok_boolean()? { Some(r.blackchpok_take(16)?.try_into().unwrap()) } else { None };
                let evidence_sha256=if !v2&&r.blackchpok_boolean()?{Some(r.blackchpok_take(32)?.try_into().unwrap())}else{None};
                receipts.push(BlackChpokOperationReceipt { id, binding, state, evidence, evidence_sha256 });
            }
            Some(receipts)
        } else { None };
        tasks.push(BlackChpokTask { spec: BlackChpokNewTask { id, chat_id, workspace, goal, from_user, dependencies },
            status, recovery_required, attempt, result, journal,archived_journal:None });
    }
    if !r.0.is_empty() { return Err(blackchpok_invalid("Trailing queue data")); }
    let state = BlackChpokQueueState { generation, paused, tasks };
    if external{blackchpok_validate_mode(&state,true,BLACKCHPOK_MAX_TASKS)?;}else{blackchpok_validate(&state)?;}
    Ok(state)
}

pub(crate) fn blackchpok_plain_file(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_file() && !m.file_type().is_symlink() => {
            #[cfg(windows)] {
                use std::os::windows::fs::MetadataExt;
                if m.file_attributes() & 0x400 != 0 { return Err(blackchpok_denied("Queue reparse entry")); }
            }
            #[cfg(unix)] {
                use std::os::unix::fs::MetadataExt;
                if m.nlink() != 1 { return Err(blackchpok_denied("Queue hard link")); }
            }
            Ok(true)
        }
        Ok(_) => Err(blackchpok_denied("Queue path is not a plain file")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}
fn blackchpok_open_snapshot(path:&Path)->io::Result<Option<File>>{
    if !blackchpok_plain_file(path)?{return Ok(None);}
    let file=crate::blackchpok_verification::blackchpok_open_read(path)?;
    if !crate::blackchpok_verification::blackchpok_single_link(&file)?||!file.metadata()?.is_file(){
        return Err(blackchpok_denied("Linked queue snapshot"));
    }
    Ok(Some(file))
}
fn blackchpok_read_bounded(path:&Path,max:usize)->io::Result<Option<Vec<u8>>>{
    let Some(mut file)=blackchpok_open_snapshot(path)?else{return Ok(None);};
    if file.metadata()?.len()>max as u64{return Err(blackchpok_invalid("Queue bytes"));}
    let mut bytes=Vec::new();
    (&mut file).take((max+1) as u64).read_to_end(&mut bytes)?;
    if bytes.len()>max{return Err(blackchpok_invalid("Queue bytes"));}
    Ok(Some(bytes))
}
fn blackchpok_read_snapshot(path:&Path)->io::Result<Option<Vec<u8>>>{
    blackchpok_read_bounded(path,BLACKCHPOK_MAX_BYTES)
}

// Keep a fixed-size identity, not a second resident copy of the entire
// committed snapshot. The provider is the existing OS SHA-256 adapter.
// The cooperative private-profile writer lease is still mandatory.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct BlackChpokDiskRevision{
    digest:[u8;32],
    len:u64,
    compact:bool,
}
impl BlackChpokDiskRevision{
    fn blackchpok_from_bytes(bytes:&[u8])->io::Result<Self>{
        Ok(Self{digest:crate::blackchpok_os_sha256::blackchpok_sha256_bytes(bytes)?,
            len:bytes.len() as u64,compact:bytes.starts_with(BLACKCHPOK_MAGIC_V4)})
    }
    fn blackchpok_matches(&self,bytes:&[u8])->io::Result<bool>{
        Ok(bytes.len() as u64==self.len&&Self::blackchpok_from_bytes(bytes)?==*self)
    }
}
fn blackchpok_revision_matches(path:&Path,expected:Option<BlackChpokDiskRevision>)->io::Result<bool>{
    match (blackchpok_open_snapshot(path)?,expected){
        (None,None)=>Ok(true),
        (Some(mut file),Some(revision))=>{
            if file.metadata()?.len()!=revision.len||revision.len>BLACKCHPOK_MAX_BYTES as u64{return Ok(false);}
            let digest=crate::blackchpok_os_sha256::blackchpok_sha256(&mut file)?;
            Ok(digest==revision.digest&&file.metadata()?.len()==revision.len)
        }
        _=>Ok(false),
    }
}
fn blackchpok_exclusive(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)] {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

// The permanent marker also fences older create_new-only binaries. Never
// unlink it on Drop: the OS releases the actual lock when the File closes.
pub(crate) struct BlackChpokWriterLease { _file: File }
impl Drop for BlackChpokWriterLease {
    fn drop(&mut self) { blackchpok_unlock_writer(&self._file); }
}
impl BlackChpokWriterLease {
    fn blackchpok_acquire(root: &Path) -> io::Result<Self> {
        Self::blackchpok_acquire_named(root, BLACKCHPOK_LOCK)
    }

    // Same OS-owned lock contract for other native private-blackchpok_profile stores.
    pub(crate) fn blackchpok_acquire_named(root: &Path, name: &str) -> io::Result<Self> {
        let path = root.join(name);
        let (mut file, created) = match blackchpok_writer_options(true).open(&path) {
            Ok(f) => (f, true),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if !blackchpok_plain_file(&path)? { return Err(blackchpok_denied("Queue lease changed")); }
                (blackchpok_writer_options(false).open(&path)?, false)
            }
            Err(e) => return Err(e),
        };
        if !crate::blackchpok_verification::blackchpok_single_link(&file)? || !file.metadata()?.is_file(){return Err(blackchpok_denied("Linked queue writer"));}
        if !created && file.metadata()?.len() != BLACKCHPOK_LOCK_MARKER.len() as u64 {
            // Empty legacy sentinel or interrupted initialization: do not
            // infer that an older writer is dead or remove its lock.
            return Err(blackchpok_denied("Legacy or incomplete writer lease requires review"));
        }
        blackchpok_lock_writer(&file)?;
        if created {
            blackchpok_write_bytes(&mut file,BLACKCHPOK_LOCK_MARKER)?;
            file.sync_all()?;
            blackchpok_sync_directory(root)?;
        } else {
            let mut marker = Vec::new();
            (&mut file).take((BLACKCHPOK_LOCK_MARKER.len()+1) as u64).read_to_end(&mut marker)?;
            if marker != BLACKCHPOK_LOCK_MARKER { return Err(blackchpok_denied("Unknown queue writer marker")); }
        }
        Ok(Self { _file: file })
    }
}

/// Private local recovery review: raw revisions are deliberately not exposed
/// by Debug or serialization. Review/confirm is a trusted host operation.
pub struct BlackChpokStagedReview {
    root: PathBuf,
    committed: Vec<u8>,
    staged: Vec<u8>,
    recovery: Option<Vec<u8>>,
    pub committed_generation: u64,
    pub staged_generation: Option<u64>,
    pub staged_bytes: usize,
    pub recovery_bytes: Option<usize>,
}
impl BlackChpokStagedReview{
    pub(crate) fn blackchpok_root(&self)->&Path{&self.root}
}

fn blackchpok_profile(root: &Path) -> io::Result<PathBuf> {
    if !root.is_absolute() { return Err(blackchpok_denied("Absolute private queue profile required")); }
    let before=fs::symlink_metadata(root)?;
    if !before.is_dir() || before.file_type().is_symlink() { return Err(blackchpok_denied("Invalid queue profile")); }
    #[cfg(windows)]{
        use std::os::windows::fs::MetadataExt;
        if before.file_attributes()&0x400!=0{return Err(blackchpok_denied("Linked queue profile"));}
    }
    let root=fs::canonicalize(root)?;
    if root.parent().is_none() || !root.is_dir() { return Err(blackchpok_denied("Invalid queue profile")); }
    Ok(root)
}

fn blackchpok_absent(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(blackchpok_denied("Staged queue requires reconciliation")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

// Preserve exact bytes before allowing any recovery publication. A collision
// is safe only when the previously archived evidence is byte-for-byte equal.
fn blackchpok_archive(root: &Path, label: &str, bytes: &[u8]) -> io::Result<()> {
    let path = root.join(format!("blackchpok_queue.blackchpok_archive.{label}.{:016x}", blackchpok_checksum(bytes)));
    match blackchpok_exclusive(&path) {
        Ok(mut f) => { blackchpok_write_bytes(&mut f,bytes)?; f.sync_all()?; }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e),
    }
    if blackchpok_read_snapshot(&path)?.as_deref() != Some(bytes) {
        return Err(blackchpok_denied("Recovery blackchpok_archive mismatch"));
    }
    OpenOptions::new().write(true).open(&path)?.sync_all()?;
    blackchpok_sync_directory(root)
}

// Derived immutable turn segments. The committed queue remains the sole
// authority for acceptance, task scope and effect evidence. No segment
// can create or settle a task or restore a queue.
const BLACKCHPOK_HISTORY_MAGIC:&[u8]=b"BCPHISTORY01";
const BLACKCHPOK_HISTORY_MAX:usize=3*BLACKCHPOK_MAX_FIELD+4096;
fn blackchpok_history_eligible(t:&BlackChpokTask)->bool{
    t.status==BlackChpokTaskStatus::Done&&!t.recovery_required&&t.attempt!=0
        &&t.blackchpok_journal_summary().is_some_and(|s|s.pending==0&&s.uncertain==0)
}
fn blackchpok_history_bytes(t:&BlackChpokTask)->io::Result<Vec<u8>>{
    if !blackchpok_history_eligible(t){return Err(blackchpok_denied("Unaccepted history"));}
    let mut out=BLACKCHPOK_HISTORY_MAGIC.to_vec();
    blackchpok_put_num(&mut out,t.attempt)?;
    for value in [&t.spec.id,&t.spec.chat_id,&t.spec.workspace,&t.spec.goal,&t.result]{
        blackchpok_put_text(&mut out,value)?;
    }
    let checksum=blackchpok_checksum(&out);
    blackchpok_put_num(&mut out,checksum)?;
    if out.len()>BLACKCHPOK_HISTORY_MAX{return Err(blackchpok_invalid("History segment bounds"));}
    Ok(out)
}
fn blackchpok_history_read(path:&Path)->io::Result<Option<Vec<u8>>>{
    if !blackchpok_plain_file(path)?{return Ok(None);}
    let mut file=crate::blackchpok_verification::blackchpok_open_read(path)?;
    if !file.metadata()?.is_file()||!crate::blackchpok_verification::blackchpok_single_link(&file)?{
        return Err(blackchpok_denied("Linked history segment"));
    }
    let mut bytes=Vec::new();
    (&mut file).take((BLACKCHPOK_HISTORY_MAX+1) as u64).read_to_end(&mut bytes)?;
    if bytes.len()>BLACKCHPOK_HISTORY_MAX{return Err(blackchpok_invalid("History segment bounds"));}
    Ok(Some(bytes))
}

// Derived full-task checkpoints carry exact dependencies and journal bytes.
// The authoritative snapshot is retained; eviction is a bounded RAM-only
// optimization, not a new settlement or recovery authority.
const BLACKCHPOK_CHECKPOINT_MAGIC:&[u8]=b"BCPCOLD01";
const BLACKCHPOK_COLD_LIMIT:usize=32;
const BLACKCHPOK_COLD_BATCH:usize=8;
const BLACKCHPOK_HOT_TAIL:usize=32;
const BLACKCHPOK_COLD_MIN_RESULT:usize=4096;

const BLACKCHPOK_CHECKPOINT_INDEX_MAGIC:&[u8]=b"BCPCIDX01";
const BLACKCHPOK_CHECKPOINT_INDEX_MAX:usize=2*BLACKCHPOK_MAX_ID+128;

#[derive(Clone,Debug,PartialEq,Eq)]
struct BlackChpokColdResult{digest:[u8;32],len:usize,checkpoint_len:usize}
type BlackChpokColdCatalog=std::collections::HashMap<String,BlackChpokColdResult>;

// V5 is selected only for newly created native IDE profiles. The atomic
// snapshot retains the complete scheduling graph, exact task identities,
// outcomes and Guardian receipts. Only accepted result payloads move out.
// The global catalog is committed together with those metadata rows.
fn blackchpok_validate_catalog(state:&BlackChpokQueueState,cold:&BlackChpokColdCatalog)->io::Result<()>{
    let mut attempts=HashSet::new();
    let mut matched=0;
    for task in &state.tasks{
        if task.attempt!=0&&!attempts.insert(task.attempt){return Err(blackchpok_invalid("Duplicate dispatch generation"));}
        if let Some(pin)=cold.get(&task.spec.id){
            if task.archived_journal.is_some()||!blackchpok_history_eligible(task)||!task.result.is_empty()||pin.len==0||pin.len>BLACKCHPOK_MAX_FIELD
                ||pin.checkpoint_len<pin.len||pin.checkpoint_len>BLACKCHPOK_MAX_BYTES||pin.digest==[0;32]{
                return Err(blackchpok_invalid("Invalid cold catalog entry"));
            }
            matched+=1;
        }
    }
    if matched!=cold.len(){return Err(blackchpok_invalid("Orphan cold catalog entry"));}
    Ok(())
}
fn blackchpok_encode_segmented(state:&BlackChpokQueueState,cold:&BlackChpokColdCatalog)->io::Result<Vec<u8>>{
    blackchpok_encode_segmented_external(state,cold,false)
}
fn blackchpok_encode_segmented_external(state:&BlackChpokQueueState,cold:&BlackChpokColdCatalog,external:bool)->io::Result<Vec<u8>>{
    blackchpok_validate_catalog(state,cold)?;
    let inner=blackchpok_encode_mode_external(state,true,external)?;
    let mut out=BLACKCHPOK_MAGIC_V5.to_vec();
    blackchpok_put_num(&mut out,inner.len() as u64)?;
    if inner.len()>BLACKCHPOK_MAX_BYTES-out.len(){return Err(blackchpok_invalid("Catalog bytes"));}
    out.extend_from_slice(&inner);
    blackchpok_put_num(&mut out,cold.len() as u64)?;
    for (index,task) in state.tasks.iter().enumerate(){
        if let Some(pin)=cold.get(&task.spec.id){
            blackchpok_put_num(&mut out,index as u64)?;
            blackchpok_put_num(&mut out,pin.len as u64)?;
            blackchpok_put_num(&mut out,pin.checkpoint_len as u64)?;
            if out.len()>BLACKCHPOK_MAX_BYTES-32{return Err(blackchpok_invalid("Catalog bytes"));}
            out.extend_from_slice(&pin.digest);
        }
    }
    let sum=blackchpok_checksum(&out);
    blackchpok_put_num(&mut out,sum)?;
    Ok(out)
}
fn blackchpok_decode_snapshot(bytes:&[u8])->io::Result<(BlackChpokQueueState,BlackChpokColdCatalog)>{
    blackchpok_decode_segmented_external(bytes,false)
}
fn blackchpok_decode_segmented_external(bytes:&[u8],external:bool)->io::Result<(BlackChpokQueueState,BlackChpokColdCatalog)>{
    if !bytes.starts_with(BLACKCHPOK_MAGIC_V5){
        if external{return Err(blackchpok_invalid("Paged segment format"));}
        return Ok((blackchpok_decode(bytes)?,BlackChpokColdCatalog::new()));
    }
    if bytes.len()>BLACKCHPOK_MAX_BYTES||bytes.len()<BLACKCHPOK_MAGIC_V5.len()+24{
        return Err(blackchpok_invalid("Segmented snapshot bounds"));
    }
    let (body,sum)=bytes.split_at(bytes.len()-8);
    if blackchpok_checksum(body)!=u64::from_le_bytes(sum.try_into().unwrap()){
        return Err(blackchpok_invalid("Segmented snapshot checksum"));
    }
    let mut r=BlackChpokQueueReader(&body[BLACKCHPOK_MAGIC_V5.len()..]);
    let len=r.blackchpok_count(BLACKCHPOK_MAX_BYTES)?;
    let inner=r.blackchpok_take(len)?;
    if !inner.starts_with(BLACKCHPOK_MAGIC_V4){return Err(blackchpok_invalid("Segmented inner format"));}
    let state=blackchpok_decode_external(inner,external)?;
    let count=r.blackchpok_count(state.tasks.len())?;
    let mut cold=BlackChpokColdCatalog::with_capacity(count);
    let mut previous=None;
    for _ in 0..count{
        let index=r.blackchpok_count(state.tasks.len())?;
        if previous.is_some_and(|p|index<=p){return Err(blackchpok_invalid("Catalog order"));}
        previous=Some(index);
        let task=state.tasks.get(index).ok_or_else(||blackchpok_invalid("Catalog task index"))?;
        let pin=BlackChpokColdResult{len:r.blackchpok_count(BLACKCHPOK_MAX_FIELD)?,
            checkpoint_len:r.blackchpok_count(BLACKCHPOK_MAX_BYTES)?,digest:r.blackchpok_take(32)?.try_into().unwrap()};
        if cold.insert(task.spec.id.clone(),pin).is_some(){return Err(blackchpok_invalid("Duplicate catalog task"));}
    }
    if !r.0.is_empty(){return Err(blackchpok_invalid("Trailing catalog data"));}
    blackchpok_validate_catalog(&state,&cold)?;
    Ok((state,cold))
}

// Each immutable index record is addressed directly by dispatch generation.
// The exact canonical task and checkpoint digest bind the entire scope,
// dependency graph and journal; index data alone cannot settle a task.
fn blackchpok_checkpoint_index_bytes(task:&BlackChpokTask,cold:&BlackChpokColdResult)->io::Result<Vec<u8>>{
    let mut out=BLACKCHPOK_CHECKPOINT_INDEX_MAGIC.to_vec();
    blackchpok_put_num(&mut out,task.attempt)?;
    blackchpok_put_text(&mut out,&task.spec.id)?;
    blackchpok_put_text(&mut out,&task.spec.chat_id)?;
    blackchpok_put_num(&mut out,cold.len as u64)?;
    blackchpok_put_num(&mut out,cold.checkpoint_len as u64)?;
    out.extend_from_slice(&cold.digest);
    if out.len()>BLACKCHPOK_CHECKPOINT_INDEX_MAX{return Err(blackchpok_invalid("Checkpoint index bounds"));}
    Ok(out)
}

// Publication is idempotent only for byte-identical files. Never replace
// mismatched evidence. Read bounds derive from the known expected bytes.
fn blackchpok_publish_exact(root:&Path,path:&Path,stage:&Path,bytes:&[u8])->io::Result<()>{
    let existing=blackchpok_read_bounded(path,bytes.len())?;
    let staged=blackchpok_read_bounded(stage,bytes.len())?;
    if let Some(old)=existing{
        if old!=bytes||staged.is_some(){return Err(blackchpok_denied("Checkpoint publication requires review"));}
        return Ok(());
    }
    match staged{
        Some(old) if old!=bytes=>return Err(blackchpok_denied("Conflicting checkpoint stage")),
        Some(_)=>{OpenOptions::new().write(true).open(stage)?.sync_all()?;}
        None=>{let mut file=blackchpok_exclusive(stage)?;blackchpok_write_bytes(&mut file,bytes)?;file.sync_all()?;}
    }
    if blackchpok_read_bounded(stage,bytes.len())?.as_deref()!=Some(bytes)||blackchpok_plain_file(path)?{
        return Err(blackchpok_denied("Checkpoint publication changed"));
    }
    blackchpok_publish_replace(stage,path)?;
    if blackchpok_read_bounded(path,bytes.len())?.as_deref()!=Some(bytes){
        return Err(blackchpok_invalid("Checkpoint publication mismatch"));
    }
    OpenOptions::new().write(true).open(path)?.sync_all()?;
    blackchpok_sync_directory(root)
}

fn blackchpok_checkpoint_bytes(task:&BlackChpokTask)->io::Result<Vec<u8>>{
    if !blackchpok_history_eligible(task){return Err(blackchpok_denied("Unaccepted checkpoint"));}
    // A standalone queue row cannot validate external prerequisites.
    // Preserve them in an explicit envelope, not as invented stub tasks.
    let mut row=task.clone();
    let deps=std::mem::take(&mut row.spec.dependencies);
    let payload=blackchpok_encode_mode(&BlackChpokQueueState{generation:row.attempt,paused:false,tasks:vec![row]},false)?;
    let mut bytes=BLACKCHPOK_CHECKPOINT_MAGIC.to_vec();
    blackchpok_put_num(&mut bytes,deps.len() as u64)?;
    for dep in deps{blackchpok_put_text(&mut bytes,&dep)?;}
    if payload.len()>BLACKCHPOK_MAX_BYTES-bytes.len(){return Err(blackchpok_invalid("Checkpoint bounds"));}
    bytes.extend_from_slice(&payload);
    Ok(bytes)
}
fn blackchpok_decode_checkpoint(bytes:&[u8])->io::Result<BlackChpokTask>{
    if bytes.len()>BLACKCHPOK_MAX_BYTES||!bytes.starts_with(BLACKCHPOK_CHECKPOINT_MAGIC){
        return Err(blackchpok_invalid("Checkpoint format"));
    }
    let mut r=BlackChpokQueueReader(&bytes[BLACKCHPOK_CHECKPOINT_MAGIC.len()..]);
    let count=r.blackchpok_count(BLACKCHPOK_MAX_DEPS)?;
    let mut deps=Vec::with_capacity(count);
    for _ in 0..count{deps.push(r.blackchpok_text()?);}
    let mut state=blackchpok_decode(r.0)?;
    if state.paused||state.tasks.len()!=1{return Err(blackchpok_invalid("Checkpoint row"));}
    let mut task=state.tasks.pop().unwrap();
    if state.generation!=task.attempt||!task.spec.dependencies.is_empty(){
        return Err(blackchpok_invalid("Checkpoint identity"));
    }
    task.spec.dependencies=deps;
    if !blackchpok_valid_spec(&task.spec)||!blackchpok_history_eligible(&task){
        return Err(blackchpok_invalid("Checkpoint task"));
    }
    Ok(task)
}

fn blackchpok_checkpoint_path_for(root:&Path,attempt:u64)->PathBuf{
    root.join(format!("blackchpok_checkpoint_{attempt:016x}.v1"))
}
fn blackchpok_load_checkpoint(root:&Path,stub:&BlackChpokTask,cold:&BlackChpokColdResult)->io::Result<BlackChpokTask>{
    let path=blackchpok_checkpoint_path_for(root,stub.attempt);
    let index=path.with_extension("v1.index");
    blackchpok_absent(&path.with_extension("v1.staged"))?;
    blackchpok_absent(&index.with_extension("v1.index.staged"))?;
    let expected=blackchpok_checkpoint_index_bytes(stub,cold)?;
    if blackchpok_read_bounded(&index,BLACKCHPOK_CHECKPOINT_INDEX_MAX)?.as_deref()!=Some(expected.as_slice()){
        return Err(blackchpok_denied("Checkpoint index changed"));
    }
    let bytes=blackchpok_read_bounded(&path,cold.checkpoint_len)?.ok_or_else(||blackchpok_denied("Checkpoint missing"))?;
    if bytes.len()!=cold.checkpoint_len||crate::blackchpok_os_sha256::blackchpok_sha256_bytes(&bytes)?!=cold.digest{
        return Err(blackchpok_denied("Checkpoint digest or length changed"));
    }
    let mut full=blackchpok_decode_checkpoint(&bytes)?;
    let result=std::mem::take(&mut full.result);
    if &full!=stub||result.len()!=cold.len{return Err(blackchpok_denied("Checkpoint identity changed"));}
    full.result=result;
    Ok(full)
}
fn blackchpok_verify_catalog_files(root:&Path,state:&BlackChpokQueueState,cold:&BlackChpokColdCatalog)->io::Result<()>{
    // One complete record at a time; never hydrate the archive into RAM.
    for task in &state.tasks{
        // Archived rows have already been checked before projection.
        if task.archived_journal.is_none(){
            if let Some(pin)=cold.get(&task.spec.id){blackchpok_load_checkpoint(root,task,pin)?;}
        }
    }
    Ok(())
}
// Immutable metadata pages are addressed by their exact OS SHA-256.
// The root commits their order, lengths and row counts together with the
// mutable suffix. No directory scan or highest-filename recovery authority.
#[derive(Clone,Debug,PartialEq,Eq)]
struct BlackChpokMetadataPage{rows:usize,len:usize,digest:[u8;32]}

// Temporary display-page projection metadata. Never retained in the
// queue or used as dispatch authority.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct BlackChpokArchivedRow{page:usize,row:usize,result_len:usize,dependency_count:usize,goal_len:usize,goal_has_nul:bool,checkpointed:bool}
type BlackChpokIdentityIndex=std::collections::HashMap<String,usize>;
fn blackchpok_identity_index(state:&BlackChpokQueueState)->io::Result<BlackChpokIdentityIndex>{
    blackchpok_identity_suffix(state,0)
}
// Only mutable IDs need a resident hash table; committed archive IDs
// are routed through verified page filters and exact row comparisons.
fn blackchpok_identity_suffix(state:&BlackChpokQueueState,start:usize)->io::Result<BlackChpokIdentityIndex>{
    let tail=state.tasks.get(start..).ok_or_else(||blackchpok_invalid("Identity suffix bounds"))?;
    let mut index=BlackChpokIdentityIndex::with_capacity(tail.len());
    for (offset,t) in tail.iter().enumerate(){
        let i=start+offset;
        if index.insert(t.spec.id.clone(),i).is_some(){return Err(blackchpok_invalid("Duplicate task identity"));}
    }
    Ok(index)
}
const BLACKCHPOK_METADATA_LOOKUP_MAGIC:&[u8]=b"BCPMIDX01";
// A separate immutable per-page lookup index records sorted task IDs and
// original dependency IDs. The root-pinned metadata page remains authority.
// Missing optional indexes from older V6 writers require no conversion.
fn blackchpok_metadata_lookup_bytes(pin:&BlackChpokMetadataPage,page:&BlackChpokQueueState)->io::Result<Vec<u8>>{
    let mut rows:Vec<_>=page.tasks.iter().enumerate().collect();
    rows.sort_unstable_by(|(_,a),(_,b)|a.spec.id.cmp(&b.spec.id));
    let mut out=BLACKCHPOK_METADATA_LOOKUP_MAGIC.to_vec();
    out.extend_from_slice(&pin.digest);
    blackchpok_put_num(&mut out,rows.len() as u64)?;
    for (ordinal,task) in rows{
        blackchpok_put_text(&mut out,&task.spec.id)?;
        blackchpok_put_num(&mut out,ordinal as u64)?;
        blackchpok_put_num(&mut out,task.attempt)?;
        blackchpok_put_num(&mut out,task.spec.dependencies.len() as u64)?;
        for dep in &task.spec.dependencies{blackchpok_put_text(&mut out,dep)?;}
    }
    Ok(out)
}
// Global archive index = the root's ordered, immutable sorted disk runs.
// The small runtime router is rebuilt from verified canonical pages, not
// from filenames, and stores no IDs, goals, dependency strings or receipts.
// Filter hits are only hints; compare exact keys in a digest-pinned run.
struct BlackChpokArchiveRoute{
    filter:[u64;128],
    chat_ids:[u64;128],
    // Derived hints only: exact canonical pages decide lexical rank and
    // goal equality. No per-task goal string is retained in RAM.
    goal_terms:[u64;128],
    goal_exact:[u64;128],
    lookup:Option<(usize,[u8;32])>,
    attempts:[u64;128],
    persisted:bool,
}
#[derive(Debug,PartialEq,Eq)]
struct BlackChpokIndexedArchiveRow{page:usize,row:usize,attempt:u64,dependencies:Vec<String>}
fn blackchpok_route_bits(id:&str)->[usize;4]{
    // Noncryptographic routing only; SHA-256 and exact keys are authority.
    let h=blackchpok_checksum(id.as_bytes());
    let step=h.rotate_left(31)|1;
    [0u64,1,2,3].map(|i|h.wrapping_add(i.wrapping_mul(step)) as usize&8191)
}
fn blackchpok_route_insert(filter:&mut [u64;128],text:&str){
    for i in blackchpok_route_bits(text){filter[i/64]|=1u64<<(i%64);}
}
fn blackchpok_route_contains(filter:&[u64;128],text:&str)->bool{
    blackchpok_route_bits(text).iter().all(|&i|filter[i/64]&(1u64<<(i%64))!=0)
}
impl BlackChpokArchiveRoute{
    fn blackchpok_may_contain(&self,id:&str)->bool{blackchpok_route_contains(&self.filter,id)}
}
fn blackchpok_derive_archive_route(root:&Path,pin:&BlackChpokMetadataPage,page:&BlackChpokQueueState)->io::Result<BlackChpokArchiveRoute>{
    let mut route=BlackChpokArchiveRoute{filter:[0;128],chat_ids:[0;128],goal_terms:[0;128],goal_exact:[0;128],lookup:None,
        attempts:[0;128],persisted:false};
    for task in &page.tasks{
        blackchpok_route_insert(&mut route.filter,&task.spec.id);
        blackchpok_route_insert(&mut route.chat_ids,&task.spec.chat_id);
        blackchpok_route_insert(&mut route.attempts,&task.attempt.to_string());
        blackchpok_route_insert(&mut route.goal_exact,task.spec.goal.trim());
        // Same lexical window, tokenizer and normalization as agent recall.
        // Filter negatives cannot discard a matching goal; positives are
        // verified against exact text. Do not index result text here.
        for word in task.spec.goal.split(|c:char|!c.is_alphanumeric()&&c!='_').take(4096){
            if word.len()<=128{blackchpok_route_insert(&mut route.goal_terms,&word.to_lowercase());}
        }
    }
    let path=blackchpok_page_path(root,pin).with_extension("v1.lookup");
    if blackchpok_plain_file(&path)?{
        // Derive the pin from the canonical verified page, not the index
        // file's self-reported digest. A changed sidecar cannot be trusted.
        let expected=blackchpok_metadata_lookup_bytes(pin,page)?;
        route.lookup=Some((expected.len(),crate::blackchpok_os_sha256::blackchpok_sha256_bytes(&expected)?));
    }
    Ok(route)
}
fn blackchpok_archive_route(root:&Path,pin:&BlackChpokMetadataPage,page:&BlackChpokQueueState)->io::Result<BlackChpokArchiveRoute>{
    let mut route=blackchpok_derive_archive_route(root,pin,page)?;
    let route_path=blackchpok_route_path(root,pin);
    route.persisted=blackchpok_plain_file(&route_path)?;
    blackchpok_verify_route_file(root,pin,&route)?;
    Ok(route)
}
const BLACKCHPOK_ROUTE_MAGIC:&[u8]=b"BCPMRTE01";
fn blackchpok_route_path(root:&Path,pin:&BlackChpokMetadataPage)->PathBuf{
    blackchpok_page_path(root,pin).with_extension("v1.route")
}
fn blackchpok_route_bytes(pin:&BlackChpokMetadataPage,route:&BlackChpokArchiveRoute)->Vec<u8>{
    let mut out=BLACKCHPOK_ROUTE_MAGIC.to_vec();
    out.extend_from_slice(&pin.digest);
    out.extend_from_slice(&(pin.rows as u64).to_le_bytes());
    for filter in [&route.filter,&route.chat_ids,&route.goal_terms,&route.goal_exact,&route.attempts]{
        for word in filter{out.extend_from_slice(&word.to_le_bytes());}
    }
    match route.lookup{
        Some((len,digest))=>{
            out.push(1);
            out.extend_from_slice(&(len as u64).to_le_bytes());
            out.extend_from_slice(&digest);
        }
        None=>out.push(0),
    }
    out
}
// Routing hints never become authority. New sidecars are exact,
// immutable derived copies; legacy absence needs no migration.
fn blackchpok_verify_route_file(root:&Path,pin:&BlackChpokMetadataPage,route:&BlackChpokArchiveRoute)->io::Result<()>{
    let path=blackchpok_route_path(root,pin);
    blackchpok_absent(&path.with_extension("route.staged"))?;
    if route.persisted||blackchpok_plain_file(&path)?{
        let expected=blackchpok_route_bytes(pin,route);
        if blackchpok_read_bounded(&path,expected.len())?.as_deref()!=Some(expected.as_slice()){
            return Err(blackchpok_denied("Archive route changed or missing"));
        }
    }
    Ok(())
}
fn blackchpok_read_routed_page(root:&Path,pin:&BlackChpokMetadataPage,route:&BlackChpokArchiveRoute,generation:u64)
    ->io::Result<(BlackChpokQueueState,BlackChpokColdCatalog)>{
    let lookup=blackchpok_page_path(root,pin).with_extension("v1.lookup");
    if route.lookup.is_some()&&!blackchpok_plain_file(&lookup)?{
        return Err(blackchpok_denied("Archive index missing"));
    }
    let read=blackchpok_read_metadata_page(root,pin,generation)?;
    if route.lookup.is_some()&&!blackchpok_plain_file(&lookup)?{
        return Err(blackchpok_denied("Archive index missing"));
    }
    blackchpok_verify_route_file(root,pin,route)?;
    Ok(read)
}
fn blackchpok_lookup_archive_index(root:&Path,pages:&[BlackChpokMetadataPage],routes:&[BlackChpokArchiveRoute],
    generation:u64,id:&str)->io::Result<Option<BlackChpokIndexedArchiveRow>>{
    if pages.len()!=routes.len(){return Err(blackchpok_denied("Archive directory mismatch"));}
    let mut found=None;
    for (number,(pin,route)) in pages.iter().zip(routes).enumerate(){
        if !route.blackchpok_may_contain(id){continue;}
        let hit=blackchpok_lookup_archive_page(root,pin,route,generation,number,id)?;
        if let Some(hit)=hit{
            if found.replace(hit).is_some(){return Err(blackchpok_denied("Duplicate archive index identity"));}
        }
    }
    Ok(found)
}
fn blackchpok_lookup_archive_page(root:&Path,pin:&BlackChpokMetadataPage,route:&BlackChpokArchiveRoute,
    generation:u64,number:usize,id:&str)->io::Result<Option<BlackChpokIndexedArchiveRow>>{
        blackchpok_verify_route_file(root,pin,route)?;
        let path=blackchpok_page_path(root,pin).with_extension("v1.lookup");
        blackchpok_absent(&path.with_extension("lookup.staged"))?;
        let hit=if let Some((len,digest))=route.lookup{
            let raw=blackchpok_read_bounded(&path,len)?.ok_or_else(||blackchpok_denied("Archive index missing"))?;
            if raw.len()!=len||crate::blackchpok_os_sha256::blackchpok_sha256_bytes(&raw)?!=digest{
                return Err(blackchpok_denied("Archive index revision changed"));
            }
            let mut r=BlackChpokQueueReader(&raw);
            if r.blackchpok_take(BLACKCHPOK_METADATA_LOOKUP_MAGIC.len())?!=BLACKCHPOK_METADATA_LOOKUP_MAGIC
                ||r.blackchpok_take(32)?!=pin.digest.as_slice()||r.blackchpok_count(pin.rows)?!=pin.rows{
                return Err(blackchpok_invalid("Archive index identity"));
            }
            let mut selected=None;
            let mut previous=String::new();
            let mut ordinals=HashSet::new();
            for _ in 0..pin.rows{
                let key=r.blackchpok_text()?;
                let row=r.blackchpok_count(pin.rows-1)?;
                let attempt=r.blackchpok_num()?;
                let count=r.blackchpok_count(BLACKCHPOK_MAX_DEPS)?;
                if !blackchpok_valid_id(&key)||key<=previous||attempt==0||attempt>generation||!ordinals.insert(row){
                    return Err(blackchpok_invalid("Archive index order"));
                }
                let mut dependencies=Vec::new();
                for _ in 0..count{
                    let n=r.blackchpok_count(BLACKCHPOK_MAX_ID)?;
                    let dep=std::str::from_utf8(r.blackchpok_take(n)?).map_err(|_|blackchpok_invalid("Archive index UTF-8"))?;
                    if !blackchpok_valid_id(dep)||dep==key.as_str(){return Err(blackchpok_invalid("Archive index dependency"));}
                    if key==id{dependencies.push(dep.to_owned());}
                }
                if key==id{selected=Some(BlackChpokIndexedArchiveRow{page:number,row,attempt,dependencies});}
                previous=key;
            }
            if !r.0.is_empty(){return Err(blackchpok_invalid("Archive index trailing bytes"));}
            selected
        }else{
            // Older V6 pages need no migration or index backfill. Read the
            // exact root-pinned page if its optional sidecar was absent.
            let (page,_)=blackchpok_read_metadata_page(root,pin,generation)?;
            page.tasks.into_iter().enumerate().find(|(_,t)|t.spec.id==id)
                .map(|(row,t)|BlackChpokIndexedArchiveRow{page:number,row,attempt:t.attempt,dependencies:t.spec.dependencies})
        };
        Ok(hit)
}

fn blackchpok_read_metadata_page(root:&Path,pin:&BlackChpokMetadataPage,generation:u64)
    ->io::Result<(BlackChpokQueueState,BlackChpokColdCatalog)>{
    let path=blackchpok_page_path(root,pin);
    blackchpok_absent(&path.with_extension("v1.staged"))?;
    let raw=blackchpok_read_bounded(&path,pin.len)?.ok_or_else(||blackchpok_denied("Metadata page missing"))?;
    if raw.len()!=pin.len||crate::blackchpok_os_sha256::blackchpok_sha256_bytes(&raw)?!=pin.digest{
        return Err(blackchpok_denied("Metadata page changed"));
    }
    let (page,pins)=blackchpok_decode_segmented_external(&raw,true)?;
    if page.paused||page.generation>generation||page.tasks.len()!=pin.rows
        ||!page.tasks.iter().all(blackchpok_page_eligible){
        return Err(blackchpok_invalid("Metadata page identity"));
    }
    let lookup=path.with_extension("v1.lookup");
    blackchpok_absent(&lookup.with_extension("lookup.staged"))?;
    if blackchpok_plain_file(&lookup)?{
        let expected=blackchpok_metadata_lookup_bytes(pin,&page)?;
        if blackchpok_read_bounded(&lookup,expected.len())?.as_deref()!=Some(expected.as_slice()){
            return Err(blackchpok_denied("Metadata lookup changed"));
        }
    }
    Ok((page,pins))
}
fn blackchpok_release_page_results(tasks:&mut [BlackChpokTask],pins:&BlackChpokColdCatalog,page:usize,locators:&mut Vec<BlackChpokArchivedRow>)->io::Result<()>{
    for (row,task) in tasks.iter_mut().enumerate(){
        if !blackchpok_page_eligible(task)||task.archived_journal.is_some(){return Err(blackchpok_invalid("Unverified archive projection"));}
        let summary=task.blackchpok_journal_summary().ok_or_else(||blackchpok_invalid("Archive journal missing"))?;
        let checkpoint=pins.get(&task.spec.id);
        locators.push(BlackChpokArchivedRow{page,row,result_len:checkpoint.map_or(task.result.len(),|p|p.len),
            dependency_count:task.spec.dependencies.len(),goal_len:task.spec.goal.len(),
            goal_has_nul:task.spec.goal.contains('\0'),checkpointed:checkpoint.is_some()});
        task.result=String::new();
        task.spec.dependencies=Vec::new();
        task.spec.goal=String::new();
        task.archived_journal=Some(summary);
        task.journal=None;
    }
    Ok(())
}

fn blackchpok_page_path(root:&Path,pin:&BlackChpokMetadataPage)->PathBuf{
    root.join(format!("blackchpok_metadata_{}.v1",crate::blackchpok_os_sha256::blackchpok_hex_sha256(pin.digest)))
}
fn blackchpok_page_prefix(pages:&[BlackChpokMetadataPage])->io::Result<usize>{
    if pages.len()>BLACKCHPOK_METADATA_MAX_PAGES{return Err(blackchpok_invalid("Metadata page count"));}
    let mut total=0usize;
    let mut digests=HashSet::new();
    for pin in pages{
        if !(1..=BLACKCHPOK_METADATA_PAGE_ROWS).contains(&pin.rows)||pin.len==0
            ||pin.len>BLACKCHPOK_MAX_BYTES||pin.digest==[0;32]||!digests.insert(pin.digest){
            return Err(blackchpok_invalid("Metadata page reference"));
        }
        total=total.checked_add(pin.rows).ok_or_else(||blackchpok_invalid("Metadata row overflow"))?;
    }
    Ok(total)
}
fn blackchpok_metadata_cost(tasks:&[BlackChpokTask])->io::Result<usize>{
    let mut total=0usize;
    for t in tasks{
        let mut cost=512usize.saturating_add(t.spec.id.len()).saturating_add(t.spec.chat_id.len())
            .saturating_add(t.spec.workspace.len()).saturating_add(t.spec.goal.len()).saturating_add(t.result.len());
        for dep in &t.spec.dependencies{cost=cost.saturating_add(32).saturating_add(dep.len());}
        cost=cost.saturating_add(t.journal.as_ref().map_or(0,|j|j.len().saturating_mul(128)));
        total=total.checked_add(cost).filter(|n|*n<=BLACKCHPOK_METADATA_MAX_COST)
            .ok_or_else(||blackchpok_invalid("Resident metadata budget"))?;
    }
    Ok(total)
}
fn blackchpok_page_eligible(task:&BlackChpokTask)->bool{
    matches!(task.status,BlackChpokTaskStatus::Done|BlackChpokTaskStatus::Failed)
        &&!task.recovery_required&&task.attempt!=0
        &&task.blackchpok_journal_summary().is_some_and(|s|s.blackchpok_resolved())
}
fn blackchpok_partition(state:&BlackChpokQueueState,cold:&BlackChpokColdCatalog,start:usize,end:usize)
    ->io::Result<(BlackChpokQueueState,BlackChpokColdCatalog)>{
    let rows=state.tasks.get(start..end).ok_or_else(||blackchpok_invalid("Metadata partition"))?;
    let pins=rows.iter().filter_map(|t|cold.get(&t.spec.id).map(|p|(t.spec.id.clone(),p.clone()))).collect();
    Ok((BlackChpokQueueState{generation:state.generation,paused:state.paused,tasks:rows.to_vec()},pins))
}
fn blackchpok_encode_paged(state:&BlackChpokQueueState,cold:&BlackChpokColdCatalog,pages:&[BlackChpokMetadataPage])->io::Result<Vec<u8>>{
    blackchpok_validate_mode(state,false,usize::MAX)?;
    blackchpok_validate_catalog(state,cold)?;
    let prefix=blackchpok_page_prefix(pages)?;
    if prefix>state.tasks.len()||!state.tasks[..prefix].iter().all(blackchpok_page_eligible){
        return Err(blackchpok_invalid("Metadata prefix"));
    }
    let (tail,pins)=blackchpok_partition(state,cold,prefix,state.tasks.len())?;
    blackchpok_encode_paged_tail(&tail,&pins,pages)
}
fn blackchpok_encode_paged_tail(tail:&BlackChpokQueueState,cold:&BlackChpokColdCatalog,pages:&[BlackChpokMetadataPage])->io::Result<Vec<u8>>{
    let prefix=blackchpok_page_prefix(pages)?;
    prefix.checked_add(tail.tasks.len()).ok_or_else(||blackchpok_invalid("Paged root row overflow"))?;
    let inner=blackchpok_encode_segmented_external(tail,cold,true)?;
    let mut out=BLACKCHPOK_MAGIC_V6.to_vec();
    blackchpok_put_num(&mut out,pages.len() as u64)?;
    for pin in pages{
        blackchpok_put_num(&mut out,pin.rows as u64)?;
        blackchpok_put_num(&mut out,pin.len as u64)?;
        if out.len()>BLACKCHPOK_MAX_BYTES-32{return Err(blackchpok_invalid("Metadata directory bytes"));}
        out.extend_from_slice(&pin.digest);
    }
    blackchpok_put_num(&mut out,inner.len() as u64)?;
    if inner.len()>BLACKCHPOK_MAX_BYTES-out.len(){return Err(blackchpok_invalid("Paged root bytes"));}
    out.extend_from_slice(&inner);
    let sum=blackchpok_checksum(&out);
    blackchpok_put_num(&mut out,sum)?;
    Ok(out)
}
// Persistent append-only Merkle forest. Each perfect binary tree covers
// a contiguous range of immutable pages. A root holds at most one pin
// per integer bit, in descending height; appending carries only the
// rightmost equal-height trees. No per-page resident directory for V7.
// Filters prune candidate subtrees; exact page/index bytes decide hits.
const BLACKCHPOK_TREE_MAGIC:&[u8]=b"BCPMTREE1";
const BLACKCHPOK_TREE_NODE_BYTES:usize=8192;
#[derive(Clone,Debug,PartialEq,Eq)]
struct BlackChpokTreePin{height:usize,rows:usize,digest:[u8;32]}
impl BlackChpokTreePin{
    fn blackchpok_pages(&self)->io::Result<usize>{
        if self.height>=usize::BITS as usize||self.digest==[0;32]{return Err(blackchpok_invalid("Directory tree pin"));}
        let pages=1usize<<self.height;
        if self.rows<pages||self.rows>pages.saturating_mul(BLACKCHPOK_METADATA_PAGE_ROWS){
            return Err(blackchpok_invalid("Directory tree rows"));
        }
        Ok(pages)
    }
}
#[derive(Clone,PartialEq,Eq)]
struct BlackChpokTreeSummary{ids:[u64;128],chats:[u64;128],goals:[u64;128]}
impl BlackChpokTreeSummary{
    fn blackchpok_leaf(route:&BlackChpokArchiveRoute)->Box<Self>{
        Box::new(Self{ids:route.filter,chats:route.chat_ids,goals:route.goal_exact})
    }
    fn blackchpok_union(&self,other:&Self)->Box<Self>{
        let mut result=Box::new(self.clone());
        for i in 0..128{
            result.ids[i]|=other.ids[i];result.chats[i]|=other.chats[i];result.goals[i]|=other.goals[i];
        }
        result
    }
    fn blackchpok_write(&self,out:&mut Vec<u8>){
        for filter in [&self.ids,&self.chats,&self.goals]{
            for word in filter{out.extend_from_slice(&word.to_le_bytes());}
        }
    }
    fn blackchpok_read(r:&mut BlackChpokQueueReader<'_>)->io::Result<Box<Self>>{
        Ok(Box::new(Self{ids:blackchpok_tree_filter(r)?,chats:blackchpok_tree_filter(r)?,goals:blackchpok_tree_filter(r)?}))
    }
}
fn blackchpok_tree_filter(r:&mut BlackChpokQueueReader<'_>)->io::Result<[u64;128]>{
    let mut filter=[0u64;128];
    for word in &mut filter{*word=r.blackchpok_num()?;}
    Ok(filter)
}
fn blackchpok_tree_put_pin(out:&mut Vec<u8>,pin:&BlackChpokTreePin)->io::Result<()>{
    pin.blackchpok_pages()?;
    blackchpok_put_num(out,pin.height as u64)?;
    blackchpok_put_num(out,pin.rows as u64)?;
    out.extend_from_slice(&pin.digest);
    Ok(())
}
fn blackchpok_tree_read_pin(r:&mut BlackChpokQueueReader<'_>)->io::Result<BlackChpokTreePin>{
    let pin=BlackChpokTreePin{height:r.blackchpok_count(usize::BITS as usize-1)?,
        rows:r.blackchpok_count(usize::MAX)?,digest:r.blackchpok_take(32)?.try_into().unwrap()};
    pin.blackchpok_pages()?;
    Ok(pin)
}
fn blackchpok_tree_totals(forest:&[BlackChpokTreePin])->io::Result<(usize,usize)>{
    if forest.len()>usize::BITS as usize{return Err(blackchpok_invalid("Directory forest size"));}
    let mut previous=usize::BITS as usize;
    let (mut pages,mut rows)=(0usize,0usize);
    for pin in forest{
        if pin.height>=previous{return Err(blackchpok_invalid("Directory forest order"));}
        previous=pin.height;
        pages=pages.checked_add(pin.blackchpok_pages()?).ok_or_else(||blackchpok_invalid("Directory page overflow"))?;
        rows=rows.checked_add(pin.rows).ok_or_else(||blackchpok_invalid("Directory row overflow"))?;
    }
    Ok((pages,rows))
}
fn blackchpok_tree_path(root:&Path,pin:&BlackChpokTreePin)->PathBuf{
    root.join(format!("blackchpok_metadata_tree_{}.v1",crate::blackchpok_os_sha256::blackchpok_hex_sha256(pin.digest)))
}
enum BlackChpokTreeNode{
    Leaf(BlackChpokMetadataPage,Box<BlackChpokArchiveRoute>),
    Branch(BlackChpokTreePin,BlackChpokTreePin,Box<BlackChpokTreeSummary>),
}
impl BlackChpokTreeNode{
    fn blackchpok_summary(&self)->Box<BlackChpokTreeSummary>{
        match self{
            Self::Leaf(_,route)=>BlackChpokTreeSummary::blackchpok_leaf(route),
            Self::Branch(_,_,summary)=>summary.clone(),
        }
    }
}
fn blackchpok_tree_read_route(r:&mut BlackChpokQueueReader<'_>,pin:&BlackChpokMetadataPage)->io::Result<Box<BlackChpokArchiveRoute>>{
    if r.blackchpok_take(BLACKCHPOK_ROUTE_MAGIC.len())?!=BLACKCHPOK_ROUTE_MAGIC
        ||r.blackchpok_take(32)?!=pin.digest.as_slice()||r.blackchpok_count(BLACKCHPOK_METADATA_PAGE_ROWS)?!=pin.rows{
        return Err(blackchpok_invalid("Tree leaf route identity"));
    }
    let filter=blackchpok_tree_filter(r)?;
    let chat_ids=blackchpok_tree_filter(r)?;
    let goal_terms=blackchpok_tree_filter(r)?;
    let goal_exact=blackchpok_tree_filter(r)?;
    let attempts=blackchpok_tree_filter(r)?;
    // Every V7 leaf is published with both sidecars. No legacy fallback
    // can hide disappearance of a known committed lookup or route.
    if r.blackchpok_take(1)?!=[1]{return Err(blackchpok_invalid("Tree leaf lookup missing"));}
    let len=r.blackchpok_count(BLACKCHPOK_MAX_BYTES)?;
    let digest=r.blackchpok_take(32)?.try_into().unwrap();
    if len==0||digest==[0;32]{return Err(blackchpok_invalid("Tree leaf lookup pin"));}
    Ok(Box::new(BlackChpokArchiveRoute{filter,chat_ids,goal_terms,goal_exact,attempts,lookup:Some((len,digest)),persisted:true}))
}
fn blackchpok_tree_read(root:&Path,pin:&BlackChpokTreePin)->io::Result<BlackChpokTreeNode>{
    pin.blackchpok_pages()?;
    let path=blackchpok_tree_path(root,pin);
    blackchpok_absent(&path.with_extension("v1.staged"))?;
    let bytes=blackchpok_read_bounded(&path,BLACKCHPOK_TREE_NODE_BYTES)?
        .ok_or_else(||blackchpok_denied("Archive directory node missing"))?;
    if crate::blackchpok_os_sha256::blackchpok_sha256_bytes(&bytes)?!=pin.digest{
        return Err(blackchpok_denied("Archive directory node changed"));
    }
    let mut r=BlackChpokQueueReader(&bytes);
    if r.blackchpok_take(BLACKCHPOK_TREE_MAGIC.len())?!=BLACKCHPOK_TREE_MAGIC{
        return Err(blackchpok_invalid("Archive directory node format"));
    }
    let node=match r.blackchpok_num()?{
        0 if pin.height==0=>{
            let page=BlackChpokMetadataPage{rows:r.blackchpok_count(BLACKCHPOK_METADATA_PAGE_ROWS)?,
                len:r.blackchpok_count(BLACKCHPOK_MAX_BYTES)?,digest:r.blackchpok_take(32)?.try_into().unwrap()};
            if page.rows!=pin.rows||page.len==0||page.digest==[0;32]{return Err(blackchpok_invalid("Tree leaf page pin"));}
            let route=blackchpok_tree_read_route(&mut r,&page)?;
            BlackChpokTreeNode::Leaf(page,route)
        }
        1 if pin.height>0=>{
            let left=blackchpok_tree_read_pin(&mut r)?;
            let right=blackchpok_tree_read_pin(&mut r)?;
            if left.height!=pin.height-1||right.height!=pin.height-1
                ||left.rows.checked_add(right.rows)!=Some(pin.rows){
                return Err(blackchpok_invalid("Directory tree child bounds"));
            }
            let summary=BlackChpokTreeSummary::blackchpok_read(&mut r)?;
            BlackChpokTreeNode::Branch(left,right,summary)
        }
        _=>return Err(blackchpok_invalid("Directory tree node height")),
    };
    if !r.0.is_empty(){return Err(blackchpok_invalid("Directory tree trailing bytes"));}
    Ok(node)
}
fn blackchpok_tree_publish(root:&Path,height:usize,rows:usize,bytes:&[u8])->io::Result<BlackChpokTreePin>{
    if bytes.len()>BLACKCHPOK_TREE_NODE_BYTES{return Err(blackchpok_invalid("Directory tree node bytes"));}
    let pin=BlackChpokTreePin{height,rows,digest:crate::blackchpok_os_sha256::blackchpok_sha256_bytes(bytes)?};
    pin.blackchpok_pages()?;
    let path=blackchpok_tree_path(root,&pin);
    blackchpok_publish_exact(root,&path,&path.with_extension("v1.staged"),bytes)?;
    // Also sync an exact preexisting uncommitted node after an interrupted
    // publication. Nodes already pinned by the old root are not rewritten.
    OpenOptions::new().write(true).open(&path)?.sync_all()?;
    blackchpok_sync_directory(root)?;
    Ok(pin)
}
fn blackchpok_tree_append(root:&Path,forest:&mut Vec<BlackChpokTreePin>,page:&BlackChpokMetadataPage,
    route:&BlackChpokArchiveRoute)->io::Result<()>{
    let (_,old_rows)=blackchpok_tree_totals(forest)?;
    old_rows.checked_add(page.rows).ok_or_else(||blackchpok_invalid("Directory append overflow"))?;
    if !route.persisted||route.lookup.is_none(){return Err(blackchpok_denied("Tree requires committed sidecars"));}
    blackchpok_verify_route_file(root,page,route)?;
    let mut bytes=BLACKCHPOK_TREE_MAGIC.to_vec();
    blackchpok_put_num(&mut bytes,0)?;
    blackchpok_put_num(&mut bytes,page.rows as u64)?;
    blackchpok_put_num(&mut bytes,page.len as u64)?;
    bytes.extend_from_slice(&page.digest);
    bytes.extend_from_slice(&blackchpok_route_bytes(page,route));
    let mut carry=blackchpok_tree_publish(root,0,page.rows,&bytes)?;
    let mut summary=BlackChpokTreeSummary::blackchpok_leaf(route);
    while forest.last().is_some_and(|left|left.height==carry.height){
        let left=forest.pop().unwrap();
        let prior=blackchpok_tree_read(root,&left)?.blackchpok_summary();
        summary=prior.blackchpok_union(&summary);
        let rows=left.rows.checked_add(carry.rows).ok_or_else(||blackchpok_invalid("Directory append rows"))?;
        let height=carry.height.checked_add(1).ok_or_else(||blackchpok_invalid("Directory append height"))?;
        let mut bytes=BLACKCHPOK_TREE_MAGIC.to_vec();
        blackchpok_put_num(&mut bytes,1)?;
        blackchpok_tree_put_pin(&mut bytes,&left)?;
        blackchpok_tree_put_pin(&mut bytes,&carry)?;
        summary.blackchpok_write(&mut bytes);
        carry=blackchpok_tree_publish(root,height,rows,&bytes)?;
    }
    forest.push(carry);
    blackchpok_tree_totals(forest)?;
    Ok(())
}
// The predicate is only a pruning hint. Startup walks every node and
// rederives every union from verified leaves before admitting the root.
fn blackchpok_tree_walk(root:&Path,pin:&BlackChpokTreePin,number:usize,offset:usize,validate:bool,
    include:&mut impl FnMut(&BlackChpokTreeSummary,usize,usize,usize,usize)->bool,
    visit:&mut impl FnMut(usize,usize,&BlackChpokMetadataPage,&BlackChpokArchiveRoute)->io::Result<()>)
    ->io::Result<Box<BlackChpokTreeSummary>>{
    let node=blackchpok_tree_read(root,pin)?;
    let summary=node.blackchpok_summary();
    if !validate&&!include(&summary,number,offset,pin.blackchpok_pages()?,pin.rows){return Ok(summary);}
    match node{
        BlackChpokTreeNode::Leaf(page,route)=>visit(number,offset,&page,&route)?,
        BlackChpokTreeNode::Branch(left,right,_)=>{
            let next_number=number.checked_add(left.blackchpok_pages()?).ok_or_else(||blackchpok_invalid("Tree page ordinal"))?;
            let next_offset=offset.checked_add(left.rows).ok_or_else(||blackchpok_invalid("Tree row ordinal"))?;
            let a=blackchpok_tree_walk(root,&left,number,offset,validate,include,visit)?;
            let b=blackchpok_tree_walk(root,&right,next_number,next_offset,validate,include,visit)?;
            if validate&&a.blackchpok_union(&b)!=summary{return Err(blackchpok_denied("Directory tree summary mismatch"));}
        }
    }
    Ok(summary)
}
fn blackchpok_tree_visit(root:&Path,forest:&[BlackChpokTreePin],validate:bool,
    mut include:impl FnMut(&BlackChpokTreeSummary,usize,usize,usize,usize)->bool,
    mut visit:impl FnMut(usize,usize,&BlackChpokMetadataPage,&BlackChpokArchiveRoute)->io::Result<()>)->io::Result<()>{
    let totals=blackchpok_tree_totals(forest)?;
    let (mut number,mut offset)=(0usize,0usize);
    for pin in forest{
        blackchpok_tree_walk(root,pin,number,offset,validate,&mut include,&mut visit)?;
        number=number.checked_add(pin.blackchpok_pages()?).ok_or_else(||blackchpok_invalid("Tree page ordinal"))?;
        offset=offset.checked_add(pin.rows).ok_or_else(||blackchpok_invalid("Tree row ordinal"))?;
    }
    if (number,offset)!=totals{return Err(blackchpok_denied("Directory forest totals"));}
    Ok(())
}
fn blackchpok_encode_tree_tail(tail:&BlackChpokQueueState,cold:&BlackChpokColdCatalog,forest:&[BlackChpokTreePin])->io::Result<Vec<u8>>{
    blackchpok_encode_indexed_tail(tail,cold,forest,None)
}
fn blackchpok_encode_indexed_tail(tail:&BlackChpokQueueState,cold:&BlackChpokColdCatalog,forest:&[BlackChpokTreePin],
    indexed:Option<&Option<BlackChpokKeyPin>>)->io::Result<Vec<u8>>{
    let (_,rows)=blackchpok_tree_totals(forest)?;
    rows.checked_add(tail.tasks.len()).ok_or_else(||blackchpok_invalid("Tree root row overflow"))?;
    let inner=blackchpok_encode_segmented_external(tail,cold,true)?;
    let mut out=if indexed.is_some(){BLACKCHPOK_MAGIC_V8}else{BLACKCHPOK_MAGIC_V7}.to_vec();
    blackchpok_put_num(&mut out,forest.len() as u64)?;
    for pin in forest{blackchpok_tree_put_pin(&mut out,pin)?;}
    if let Some(index)=indexed{
        if index.as_ref().map_or(0,|p|p.count)!=rows.checked_mul(3).ok_or_else(||blackchpok_invalid("Exact key count overflow"))?{
            return Err(blackchpok_denied("Exact key cardinality"));
        }
        blackchpok_put_num(&mut out,u64::from(index.is_some()))?;
        if let Some(pin)=index{blackchpok_key_put_pin(&mut out,pin)?;}
    }
    blackchpok_put_num(&mut out,inner.len() as u64)?;
    if inner.len()>BLACKCHPOK_MAX_BYTES-out.len(){return Err(blackchpok_invalid("Tree root bytes"));}
    out.extend_from_slice(&inner);
    let sum=blackchpok_checksum(&out);
    blackchpok_put_num(&mut out,sum)?;
    Ok(out)
}
// Immutable ordered key directory. A page append inserts one sorted
// batch; only affected paths are copied. Exact keys, not Bloom positives,
// decide identity and dispatch generation. The root commits both trees.
const BLACKCHPOK_KEY_MAGIC:&[u8]=b"BCPMKEY01";
const BLACKCHPOK_KEY_FANOUT:usize=64;
const BLACKCHPOK_KEY_MAX:usize=2*BLACKCHPOK_MAX_ID+5;
const BLACKCHPOK_KEY_NODE_BYTES:usize=256*1024;
#[derive(Clone,Debug,PartialEq,Eq)]
struct BlackChpokKeyPin{height:usize,count:usize,first:String,last:String,digest:[u8;32]}
#[derive(Clone,Debug,PartialEq,Eq)]
struct BlackChpokKeyEntry{key:String,page:usize,row:usize,ordinal:usize,chat:String}
#[derive(Clone)]
enum BlackChpokKeyNode{Leaf(Vec<BlackChpokKeyEntry>),Branch(Vec<BlackChpokKeyPin>)}
fn blackchpok_id_key(id:&str)->String{format!("i{id}")}
fn blackchpok_attempt_key(attempt:u64)->String{format!("a{attempt:016x}")}
fn blackchpok_chat_prefix(chat:&str)->String{format!("c{:04x}{chat}",chat.len())}
fn blackchpok_chat_key(chat:&str,id:&str)->String{format!("{}{id}",blackchpok_chat_prefix(chat))}
fn blackchpok_key_text(r:&mut BlackChpokQueueReader<'_>,max:usize)->io::Result<String>{
    let len=r.blackchpok_count(max)?;
    String::from_utf8(r.blackchpok_take(len)?.to_vec()).map_err(|_|blackchpok_invalid("Key UTF-8"))
}
fn blackchpok_key_pin_valid(pin:&BlackChpokKeyPin)->io::Result<()>{
    if pin.height>=usize::BITS as usize||pin.count==0||pin.first.is_empty()
        ||pin.first.len()>BLACKCHPOK_KEY_MAX||pin.last.len()>BLACKCHPOK_KEY_MAX
        ||pin.first>pin.last||pin.digest==[0;32]{
        return Err(blackchpok_invalid("Exact key pin"));
    }
    Ok(())
}
fn blackchpok_key_put_pin(out:&mut Vec<u8>,pin:&BlackChpokKeyPin)->io::Result<()>{
    blackchpok_key_pin_valid(pin)?;
    blackchpok_put_num(out,pin.height as u64)?;
    blackchpok_put_num(out,pin.count as u64)?;
    blackchpok_put_text(out,&pin.first)?;
    blackchpok_put_text(out,&pin.last)?;
    out.extend_from_slice(&pin.digest);
    Ok(())
}
fn blackchpok_key_read_pin(r:&mut BlackChpokQueueReader<'_>)->io::Result<BlackChpokKeyPin>{
    let pin=BlackChpokKeyPin{height:r.blackchpok_count(usize::BITS as usize-1)?,
        count:r.blackchpok_count(usize::MAX)?,first:blackchpok_key_text(r,BLACKCHPOK_KEY_MAX)?,
        last:blackchpok_key_text(r,BLACKCHPOK_KEY_MAX)?,digest:r.blackchpok_take(32)?.try_into().unwrap()};
    blackchpok_key_pin_valid(&pin)?;
    Ok(pin)
}
fn blackchpok_key_path(root:&Path,pin:&BlackChpokKeyPin)->PathBuf{
    root.join(format!("blackchpok_metadata_key_{}.v1",crate::blackchpok_os_sha256::blackchpok_hex_sha256(pin.digest)))
}
impl BlackChpokKeyNode{
    fn blackchpok_bounds(&self)->io::Result<(usize,usize,String,String)>{
        match self{
            Self::Leaf(rows)=>{
                if rows.is_empty()||rows.len()>BLACKCHPOK_KEY_FANOUT||rows.windows(2).any(|w|w[0].key>=w[1].key){
                    return Err(blackchpok_invalid("Exact leaf order"));
                }
                if rows.iter().any(|e|e.key.is_empty()||e.key.len()>BLACKCHPOK_KEY_MAX
                    ||!blackchpok_valid_id(&e.chat)||e.row>=BLACKCHPOK_METADATA_PAGE_ROWS){
                    return Err(blackchpok_invalid("Exact leaf entry"));
                }
                Ok((0,rows.len(),rows[0].key.clone(),rows.last().unwrap().key.clone()))
            }
            Self::Branch(children)=>{
                if children.is_empty()||children.len()>BLACKCHPOK_KEY_FANOUT
                    ||children.windows(2).any(|w|w[0].last>=w[1].first)
                    ||children.iter().any(|p|p.height!=children[0].height){
                    return Err(blackchpok_invalid("Exact branch order"));
                }
                let mut count=0usize;
                for pin in children{
                    blackchpok_key_pin_valid(pin)?;
                    count=count.checked_add(pin.count).ok_or_else(||blackchpok_invalid("Exact key count"))?;
                }
                Ok((children[0].height+1,count,children[0].first.clone(),children.last().unwrap().last.clone()))
            }
        }
    }
}
fn blackchpok_key_publish(root:&Path,node:&BlackChpokKeyNode)->io::Result<BlackChpokKeyPin>{
    let (height,count,first,last)=node.blackchpok_bounds()?;
    let mut bytes=BLACKCHPOK_KEY_MAGIC.to_vec();
    match node{
        BlackChpokKeyNode::Leaf(rows)=>{
            blackchpok_put_num(&mut bytes,0)?;
            blackchpok_put_num(&mut bytes,rows.len() as u64)?;
            for e in rows{
                blackchpok_put_text(&mut bytes,&e.key)?;
                for n in [e.page,e.row,e.ordinal]{blackchpok_put_num(&mut bytes,n as u64)?;}
                blackchpok_put_text(&mut bytes,&e.chat)?;
            }
        }
        BlackChpokKeyNode::Branch(children)=>{
            blackchpok_put_num(&mut bytes,1)?;
            blackchpok_put_num(&mut bytes,children.len() as u64)?;
            for child in children{blackchpok_key_put_pin(&mut bytes,child)?;}
        }
    }
    if bytes.len()>BLACKCHPOK_KEY_NODE_BYTES{return Err(blackchpok_invalid("Exact key node bytes"));}
    let pin=BlackChpokKeyPin{height,count,first,last,digest:crate::blackchpok_os_sha256::blackchpok_sha256_bytes(&bytes)?};
    blackchpok_key_pin_valid(&pin)?;
    let path=blackchpok_key_path(root,&pin);
    blackchpok_publish_exact(root,&path,&path.with_extension("v1.staged"),&bytes)?;
    OpenOptions::new().write(true).open(&path)?.sync_all()?;
    blackchpok_sync_directory(root)?;
    Ok(pin)
}
fn blackchpok_key_read(root:&Path,pin:&BlackChpokKeyPin)->io::Result<BlackChpokKeyNode>{
    blackchpok_key_pin_valid(pin)?;
    let path=blackchpok_key_path(root,pin);
    blackchpok_absent(&path.with_extension("v1.staged"))?;
    let bytes=blackchpok_read_bounded(&path,BLACKCHPOK_KEY_NODE_BYTES)?.ok_or_else(||blackchpok_denied("Exact key node missing"))?;
    if crate::blackchpok_os_sha256::blackchpok_sha256_bytes(&bytes)?!=pin.digest{
        return Err(blackchpok_denied("Exact key node changed"));
    }
    let mut r=BlackChpokQueueReader(&bytes);
    if r.blackchpok_take(BLACKCHPOK_KEY_MAGIC.len())?!=BLACKCHPOK_KEY_MAGIC{return Err(blackchpok_invalid("Exact key format"));}
    let kind=r.blackchpok_num()?;
    let len=r.blackchpok_count(BLACKCHPOK_KEY_FANOUT)?;
    let node=match kind{
        0=>{
            let mut rows=Vec::with_capacity(len);
            for _ in 0..len{
                rows.push(BlackChpokKeyEntry{key:blackchpok_key_text(&mut r,BLACKCHPOK_KEY_MAX)?,
                    page:r.blackchpok_count(usize::MAX)?,row:r.blackchpok_count(BLACKCHPOK_METADATA_PAGE_ROWS-1)?,
                    ordinal:r.blackchpok_count(usize::MAX)?,chat:blackchpok_key_text(&mut r,BLACKCHPOK_MAX_ID)?});
            }
            BlackChpokKeyNode::Leaf(rows)
        }
        1=>{
            let mut children=Vec::with_capacity(len);
            for _ in 0..len{children.push(blackchpok_key_read_pin(&mut r)?);}
            BlackChpokKeyNode::Branch(children)
        }
        _=>return Err(blackchpok_invalid("Exact key kind")),
    };
    let (height,count,first,last)=node.blackchpok_bounds()?;
    if !r.0.is_empty()||height!=pin.height||count!=pin.count||first!=pin.first||last!=pin.last{
        return Err(blackchpok_denied("Exact key node bounds"));
    }
    Ok(node)
}
// Sorted batch insertion; an unchanged child is reused without rewriting.
fn blackchpok_key_insert(root:&Path,pin:Option<&BlackChpokKeyPin>,incoming:&[BlackChpokKeyEntry])->io::Result<Vec<BlackChpokKeyPin>>{
    if incoming.is_empty(){return Ok(pin.into_iter().cloned().collect());}
    let node=if let Some(pin)=pin{blackchpok_key_read(root,pin)?}else{BlackChpokKeyNode::Leaf(Vec::new())};
    match node{
        BlackChpokKeyNode::Leaf(mut rows)=>{
            rows.extend_from_slice(incoming);
            rows.sort_unstable_by(|a,b|a.key.cmp(&b.key));
            if rows.windows(2).any(|w|w[0].key==w[1].key){return Err(blackchpok_invalid("Duplicate exact key"));}
            rows.chunks(BLACKCHPOK_KEY_FANOUT).map(|part|blackchpok_key_publish(root,&BlackChpokKeyNode::Leaf(part.to_vec()))).collect()
        }
        BlackChpokKeyNode::Branch(children)=>{
            let mut output=Vec::new();
            let mut start=0usize;
            for (i,child) in children.iter().enumerate(){
                let end=if i+1==children.len(){incoming.len()}else{
                    start+incoming[start..].partition_point(|e|e.key<=child.last)
                };
                if end==start{output.push(child.clone());}
                else{output.extend(blackchpok_key_insert(root,Some(child),&incoming[start..end])?);}
                start=end;
            }
            output.chunks(BLACKCHPOK_KEY_FANOUT).map(|part|blackchpok_key_publish(root,&BlackChpokKeyNode::Branch(part.to_vec()))).collect()
        }
    }
}
fn blackchpok_key_entries(page:usize,offset:usize,tasks:&[BlackChpokTask])->io::Result<Vec<BlackChpokKeyEntry>>{
    let mut entries=Vec::with_capacity(tasks.len()*3);
    for (row,t) in tasks.iter().enumerate(){
        if t.attempt==0{return Err(blackchpok_invalid("Unsettled exact key"));}
        let ordinal=offset.checked_add(row).ok_or_else(||blackchpok_invalid("Exact key ordinal"))?;
        for key in [blackchpok_id_key(&t.spec.id),blackchpok_attempt_key(t.attempt),blackchpok_chat_key(&t.spec.chat_id,&t.spec.id)]{
            entries.push(BlackChpokKeyEntry{key,page,row,ordinal,chat:t.spec.chat_id.clone()});
        }
    }
    entries.sort_unstable_by(|a,b|a.key.cmp(&b.key));
    if entries.windows(2).any(|w|w[0].key==w[1].key){return Err(blackchpok_invalid("Duplicate exact key batch"));}
    Ok(entries)
}
fn blackchpok_key_append(root:&Path,pin:Option<&BlackChpokKeyPin>,page:usize,offset:usize,tasks:&[BlackChpokTask])
    ->io::Result<BlackChpokKeyPin>{
    let entries=blackchpok_key_entries(page,offset,tasks)?;
    let mut level=blackchpok_key_insert(root,pin,&entries)?;
    while level.len()>1{
        level=level.chunks(BLACKCHPOK_KEY_FANOUT).map(|part|blackchpok_key_publish(root,&BlackChpokKeyNode::Branch(part.to_vec())))
            .collect::<io::Result<Vec<_>>>()?;
    }
    level.pop().ok_or_else(||blackchpok_invalid("Empty exact key append"))
}
// Startup-only bounded cache. Runtime reads use fresh digest verification.
struct BlackChpokKeyReader<'a>{root:&'a Path,cache:std::collections::VecDeque<(BlackChpokKeyPin,BlackChpokKeyNode)>,capacity:usize}
impl<'a> BlackChpokKeyReader<'a>{
    fn blackchpok_new(root:&'a Path,capacity:usize)->Self{Self{root,cache:std::collections::VecDeque::new(),capacity}}
    fn blackchpok_node(&mut self,pin:&BlackChpokKeyPin)->io::Result<BlackChpokKeyNode>{
        if let Some(i)=self.cache.iter().position(|(p,_)|p==pin){
            let item=self.cache.remove(i).unwrap();
            let node=item.1.clone();
            self.cache.push_back(item);
            return Ok(node);
        }
        let node=blackchpok_key_read(self.root,pin)?;
        if self.capacity!=0{
            if self.cache.len()==self.capacity{self.cache.pop_front();}
            self.cache.push_back((pin.clone(),node.clone()));
        }
        Ok(node)
    }
    fn blackchpok_lower(&mut self,mut pin:BlackChpokKeyPin,key:&str)->io::Result<Option<BlackChpokKeyEntry>>{
        if pin.last.as_str()<key{return Ok(None);}
        loop{
            match self.blackchpok_node(&pin)?{
                BlackChpokKeyNode::Leaf(rows)=>return Ok(rows.into_iter().find(|e|e.key.as_str()>=key)),
                BlackChpokKeyNode::Branch(children)=>{
                    pin=children.into_iter().find(|p|p.last.as_str()>=key).ok_or_else(||blackchpok_denied("Exact key branch gap"))?;
                }
            }
        }
    }
    fn blackchpok_exact(&mut self,pin:Option<&BlackChpokKeyPin>,key:&str)->io::Result<Option<BlackChpokKeyEntry>>{
        let Some(pin)=pin else{return Ok(None);};
        Ok(self.blackchpok_lower(pin.clone(),key)?.filter(|e|e.key==key))
    }
    fn blackchpok_validate(&mut self,pin:&BlackChpokKeyPin)->io::Result<()>{
        if let BlackChpokKeyNode::Branch(children)=self.blackchpok_node(pin)?{
            for child in children{self.blackchpok_validate(&child)?;}
        }
        Ok(())
    }
}
fn blackchpok_tree_find_page(root:&Path,forest:&[BlackChpokTreePin],number:usize,generation:u64)
    ->io::Result<(BlackChpokQueueState,BlackChpokColdCatalog)>{
    let mut found=None;
    blackchpok_tree_visit(root,forest,false,|_,start,_,count,_|number>=start&&number-start<count,
        |_,_,pin,route|{
            found=Some(blackchpok_read_routed_page(root,pin,route,generation)?);
            Ok(())
        })?;
    found.ok_or_else(||blackchpok_denied("Exact key page missing"))
}
// Canonical row reconciliation and backward dependencies. No startup
// scratch writes for indexed roots. Every archived row contributes three
// distinct exact entries; matching cardinality and full structural
// validation reject extra keys, missing keys and forged locations.
struct BlackChpokKeyValidator<'a>{
    reader:BlackChpokKeyReader<'a>,pin:Option<&'a BlackChpokKeyPin>,forest:&'a [BlackChpokTreePin],
    generation:u64,scope:Option<(String,String)>,
}
impl<'a> BlackChpokKeyValidator<'a>{
    fn blackchpok_new(root:&'a Path,pin:Option<&'a BlackChpokKeyPin>,forest:&'a [BlackChpokTreePin],generation:u64,rows:usize)->io::Result<Self>{
        let count=rows.checked_mul(3).ok_or_else(||blackchpok_invalid("Exact key count overflow"))?;
        if pin.map_or(0,|p|p.count)!=count{return Err(blackchpok_denied("Exact key cardinality"));}
        let mut reader=BlackChpokKeyReader::blackchpok_new(root,32);
        if let Some(pin)=pin{reader.blackchpok_validate(pin)?;}
        Ok(Self{reader,pin,forest,generation,scope:None})
    }
    fn blackchpok_scope(&mut self,t:&BlackChpokTask)->io::Result<()>{
        if let Some((chat,workspace))=&self.scope{
            if chat==&t.spec.chat_id{
                if workspace!=&t.spec.workspace{return Err(blackchpok_invalid("Conflicting persisted workspace"));}
                return Ok(());
            }
        }
        if let Some(pin)=self.pin{
            let prefix=blackchpok_chat_prefix(&t.spec.chat_id);
            if let Some(entry)=self.reader.blackchpok_lower(pin.clone(),&prefix)?.filter(|e|e.key.starts_with(&prefix)){
                let (page,_)=blackchpok_tree_find_page(self.reader.root,self.forest,entry.page,self.generation)?;
                let prior=page.tasks.get(entry.row).ok_or_else(||blackchpok_denied("Exact scope row missing"))?;
                if entry.key!=blackchpok_chat_key(&prior.spec.chat_id,&prior.spec.id)
                    ||prior.spec.chat_id!=t.spec.chat_id||prior.spec.workspace!=t.spec.workspace{
                    return Err(blackchpok_invalid("Conflicting persisted workspace"));
                }
            }
        }
        self.scope=Some((t.spec.chat_id.clone(),t.spec.workspace.clone()));
        Ok(())
    }
    fn blackchpok_archived(&mut self,page:usize,offset:usize,tasks:&[BlackChpokTask])->io::Result<()>{
        for expected in blackchpok_key_entries(page,offset,tasks)?{
            if self.reader.blackchpok_exact(self.pin,&expected.key)?.as_ref()!=Some(&expected){
                return Err(blackchpok_denied("Exact key reconciliation"));
            }
        }
        for (row,t) in tasks.iter().enumerate(){
            self.blackchpok_scope(t)?;
            for dep in &t.spec.dependencies{
                let entry=self.reader.blackchpok_exact(self.pin,&blackchpok_id_key(dep))?.ok_or_else(||blackchpok_invalid("Missing archived prerequisite"))?;
                if entry.ordinal>=offset+row||entry.chat!=t.spec.chat_id{
                    return Err(blackchpok_invalid("Invalid archived prerequisite"));
                }
            }
        }
        Ok(())
    }
    fn blackchpok_tail(&mut self,tasks:&[BlackChpokTask])->io::Result<()>{
        let mut prior=std::collections::HashMap::<&str,&str>::new();
        let mut attempts=HashSet::new();
        for t in tasks{
            if self.reader.blackchpok_exact(self.pin,&blackchpok_id_key(&t.spec.id))?.is_some()
                ||(t.attempt!=0&&(!attempts.insert(t.attempt)||self.reader.blackchpok_exact(self.pin,&blackchpok_attempt_key(t.attempt))?.is_some())){
                return Err(blackchpok_invalid("Duplicate active identity or attempt"));
            }
            self.blackchpok_scope(t)?;
            for dep in &t.spec.dependencies{
                if let Some(chat)=prior.get(dep.as_str()){
                    if *chat!=t.spec.chat_id.as_str(){return Err(blackchpok_invalid("Active prerequisite scope"));}
                }else{
                    let entry=self.reader.blackchpok_exact(self.pin,&blackchpok_id_key(dep))?.ok_or_else(||blackchpok_invalid("Missing or forward prerequisite"))?;
                    if entry.chat!=t.spec.chat_id{return Err(blackchpok_invalid("Active prerequisite scope"));}
                }
            }
            prior.insert(t.spec.id.as_str(),t.spec.chat_id.as_str());
        }
        Ok(())
    }
}
// Exact external merge validation. The canonical page stream is read
// once, in root order. ID definitions, prerequisite references, attempt
// uniqueness and chat/workspace binding become sorted facts. The merge
// tree spills only derived validation facts, never task bodies, into a
// private per-open scratch directory. No scratch file is recovery authority.
const BLACKCHPOK_GRAPH_BATCH_BYTES:usize=4*1024*1024;
const BLACKCHPOK_GRAPH_BATCH_FACTS:usize=8192;
#[derive(Debug,PartialEq,Eq,PartialOrd,Ord)]
struct BlackChpokGraphFact{
    kind:u8, key:String, ordinal:u64, reference:bool, value:String,
}
fn blackchpok_write_graph_fact(w:&mut impl Write,f:&BlackChpokGraphFact)->io::Result<()>{
    blackchpok_write_bytes(w,&[f.kind,u8::from(f.reference)])?;
    blackchpok_write_bytes(w,&f.ordinal.to_le_bytes())?;
    for text in [&f.key,&f.value]{
        let n=u32::try_from(text.len()).map_err(|_|blackchpok_invalid("Graph fact length"))?;
        blackchpok_write_bytes(w,&n.to_le_bytes())?;
        blackchpok_write_bytes(w,text.as_bytes())?;
    }
    Ok(())
}
fn blackchpok_read_graph_fact(r:&mut impl Read,remaining:&mut u64)->io::Result<Option<BlackChpokGraphFact>>{
    if *remaining==0{
        let mut trailing=[0u8;1];
        if r.read(&mut trailing)?!=0{return Err(blackchpok_invalid("Trailing graph run data"));}
        return Ok(None);
    }
    let mut tag=[0u8;2];
    r.read_exact(&mut tag)?;
    if tag[0]>2||tag[1]>1||(tag[0]!=0&&tag[1]!=0){return Err(blackchpok_invalid("Graph fact tag"));}
    let mut order=[0u8;8];
    r.read_exact(&mut order)?;
    let mut text=|max:usize|->io::Result<String>{
        let mut length=[0u8;4];
        r.read_exact(&mut length)?;
        let n=u32::from_le_bytes(length) as usize;
        if n>max{return Err(blackchpok_invalid("Graph fact bounds"));}
        let mut data=vec![0u8;n];
        r.read_exact(&mut data)?;
        String::from_utf8(data).map_err(|_|blackchpok_invalid("Graph fact UTF-8"))
    };
    let key=text(BLACKCHPOK_MAX_ID)?;
    let value=text(BLACKCHPOK_MAX_FIELD)?;
    *remaining-=1;
    Ok(Some(BlackChpokGraphFact{kind:tag[0],key,ordinal:u64::from_le_bytes(order),reference:tag[1]!=0,value}))
}
struct BlackChpokGraphScratch{path:PathBuf,next:u64}
impl BlackChpokGraphScratch{
    fn blackchpok_new(root:&Path)->io::Result<Self>{
        use std::sync::atomic::{AtomicU64,Ordering};
        static BLACKCHPOK_GRAPH_NONCE:AtomicU64=AtomicU64::new(0);
        for _ in 0..32{
            let nonce=BLACKCHPOK_GRAPH_NONCE.fetch_add(1,Ordering::Relaxed);
            let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                .map_err(|_|blackchpok_denied("Graph scratch clock"))?.as_nanos();
            let path=root.join(format!("blackchpok_validation_{}_{now:032x}_{nonce:016x}",std::process::id()));
            let mut builder=fs::DirBuilder::new();
            #[cfg(unix)]{
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path){
                Ok(())=>return Ok(Self{path,next:0}),
                Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>continue,
                Err(e)=>return Err(e),
            }
        }
        Err(blackchpok_denied("Graph scratch collision"))
    }
    fn blackchpok_run(&mut self)->io::Result<BlackChpokGraphRun>{
        let path=self.path.join(format!("blackchpok_run_{:016x}",self.next));
        self.next=self.next.checked_add(1).ok_or_else(||blackchpok_invalid("Graph run ordinal"))?;
        let mut options=OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(unix)]{
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file=options.open(&path)?;
        Ok(BlackChpokGraphRun{path,file:Some(file),count:0,len:0,digest:[0;32]})
    }
}
impl Drop for BlackChpokGraphScratch{
    fn drop(&mut self){
        // Never recursively remove, scan, reuse, or promote old scratch.
        // A crash may leave private derived files for explicit cleanup.
        let _=fs::remove_dir(&self.path);
    }
}
struct BlackChpokGraphRun{path:PathBuf,file:Option<File>,count:u64,len:u64,digest:[u8;32]}
impl BlackChpokGraphRun{
    fn blackchpok_seal(&mut self,count:u64)->io::Result<()>{
        let file=self.file.as_mut().ok_or_else(||blackchpok_denied("Graph run closed"))?;
        self.len=file.metadata()?.len();
        self.digest=crate::blackchpok_os_sha256::blackchpok_sha256(file)?;
        self.count=count;
        Ok(())
    }
    fn blackchpok_verify(&mut self)->io::Result<()>{
        let file=self.file.as_mut().ok_or_else(||blackchpok_denied("Graph run closed"))?;
        if file.metadata()?.len()!=self.len||crate::blackchpok_os_sha256::blackchpok_sha256(file)?!=self.digest{
            return Err(blackchpok_denied("Graph validation run changed"));
        }
        Ok(())
    }
}
impl Drop for BlackChpokGraphRun{
    fn drop(&mut self){
        // Close the exact created handle before removing its scratch file,
        // including on Windows. Never remove a preexisting file.
        drop(self.file.take());
        let _=fs::remove_file(&self.path);
    }
}
fn blackchpok_merge_graph_runs(mut a:BlackChpokGraphRun,mut b:BlackChpokGraphRun,mut out:BlackChpokGraphRun)
    ->io::Result<BlackChpokGraphRun>{
    a.blackchpok_verify()?;
    b.blackchpok_verify()?;
    let count=a.count.checked_add(b.count).ok_or_else(||blackchpok_invalid("Graph fact count"))?;
    let mut na=a.count;
    let mut nb=b.count;
    {
        let mut ar=io::BufReader::new(a.file.as_mut().ok_or_else(||blackchpok_denied("Graph run closed"))?);
        let mut br=io::BufReader::new(b.file.as_mut().ok_or_else(||blackchpok_denied("Graph run closed"))?);
        let mut w=io::BufWriter::new(out.file.as_mut().ok_or_else(||blackchpok_denied("Graph run closed"))?);
        let mut left=blackchpok_read_graph_fact(&mut ar,&mut na)?;
        let mut right=blackchpok_read_graph_fact(&mut br,&mut nb)?;
        while left.is_some()||right.is_some(){
            if left.as_ref().is_some_and(|l|right.as_ref().is_none_or(|r|l<=r)){
                blackchpok_write_graph_fact(&mut w,left.as_ref().unwrap())?;
                left=blackchpok_read_graph_fact(&mut ar,&mut na)?;
            }else{
                blackchpok_write_graph_fact(&mut w,right.as_ref().unwrap())?;
                right=blackchpok_read_graph_fact(&mut br,&mut nb)?;
            }
        }
        w.flush()?;
    }
    // Recheck the exact source handles after consumption. A malformed or
    // changed scratch run cannot authorize a graph or yield a new ticket.
    a.blackchpok_verify()?;
    b.blackchpok_verify()?;
    out.blackchpok_seal(count)?;
    Ok(out)
}
#[derive(Default)]
struct BlackChpokGraphCheck{first:Option<BlackChpokGraphFact>}
impl BlackChpokGraphCheck{
    fn blackchpok_observe(&mut self,f:BlackChpokGraphFact)->io::Result<()>{
        if let Some(old)=&self.first{
            match (f.kind,f.key.as_str()).cmp(&(old.kind,old.key.as_str())){
                std::cmp::Ordering::Less=>return Err(blackchpok_invalid("Unsorted graph facts")),
                std::cmp::Ordering::Equal=>{
                    match f.kind{
                        0 if f.reference&&f.ordinal>old.ordinal&&f.value==old.value=>return Ok(()),
                        0=>return Err(blackchpok_invalid("Duplicate identity or invalid prerequisite")),
                        1=>return Err(blackchpok_invalid("Duplicate dispatch generation")),
                        2 if f.value==old.value=>return Ok(()),
                        _=>return Err(blackchpok_invalid("Conflicting persisted workspace")),
                    }
                }
                std::cmp::Ordering::Greater=>(),
            }
        }
        // A reference that sorts before its unique definition is missing
        // or forward. A later definition cannot retroactively authorize it.
        if f.reference{return Err(blackchpok_invalid("Missing or forward prerequisite"));}
        self.first=Some(f);
        Ok(())
    }
}
struct BlackChpokGraphSorter{
    root:PathBuf,batch:Vec<BlackChpokGraphFact>,bytes:usize,ordinal:u64,
    // Drop runs before the scratch directory. At most one run per binary
    // merge level, plus the two input/output handles during a merge.
    runs:Vec<Option<BlackChpokGraphRun>>,scratch:Option<BlackChpokGraphScratch>,
}
impl BlackChpokGraphSorter{
    fn blackchpok_new(root:&Path)->Self{
        Self{root:root.to_owned(),batch:Vec::new(),bytes:0,ordinal:0,runs:Vec::new(),scratch:None}
    }
    fn blackchpok_run(&mut self)->io::Result<BlackChpokGraphRun>{
        if self.scratch.is_none(){self.scratch=Some(BlackChpokGraphScratch::blackchpok_new(&self.root)?);}
        self.scratch.as_mut().unwrap().blackchpok_run()
    }
    fn blackchpok_push(&mut self,f:BlackChpokGraphFact)->io::Result<()>{
        let charge=std::mem::size_of::<BlackChpokGraphFact>()+f.key.len()+f.value.len();
        if !self.batch.is_empty()&&(self.batch.len()>=BLACKCHPOK_GRAPH_BATCH_FACTS
            ||self.bytes.saturating_add(charge)>BLACKCHPOK_GRAPH_BATCH_BYTES){
            self.blackchpok_flush()?;
        }
        self.bytes=self.bytes.checked_add(charge).ok_or_else(||blackchpok_invalid("Graph batch bytes"))?;
        self.batch.push(f);
        Ok(())
    }
    fn blackchpok_tasks(&mut self,tasks:&[BlackChpokTask])->io::Result<()>{
        for t in tasks{
            let s=&t.spec;
            let ordinal=self.ordinal;
            self.ordinal=self.ordinal.checked_add(1).ok_or_else(||blackchpok_invalid("Graph task ordinal"))?;
            self.blackchpok_push(BlackChpokGraphFact{kind:0,key:s.id.clone(),ordinal,reference:false,value:s.chat_id.clone()})?;
            self.blackchpok_push(BlackChpokGraphFact{kind:2,key:s.chat_id.clone(),ordinal,reference:false,value:s.workspace.clone()})?;
            if t.attempt!=0{
                self.blackchpok_push(BlackChpokGraphFact{kind:1,key:format!("{:016x}",t.attempt),ordinal,reference:false,value:String::new()})?;
            }
            for dep in &s.dependencies{
                self.blackchpok_push(BlackChpokGraphFact{kind:0,key:dep.clone(),ordinal,reference:true,value:s.chat_id.clone()})?;
            }
        }
        Ok(())
    }
    fn blackchpok_flush(&mut self)->io::Result<()>{
        if self.batch.is_empty(){return Ok(());}
        let mut run=self.blackchpok_run()?;
        self.batch.sort_unstable();
        {
            let mut writer=io::BufWriter::new(run.file.as_mut().ok_or_else(||blackchpok_denied("Graph run closed"))?);
            for f in &self.batch{blackchpok_write_graph_fact(&mut writer,f)?;}
            writer.flush()?;
        }
        run.blackchpok_seal(self.batch.len() as u64)?;
        self.batch.clear();
        self.bytes=0;
        // Binary carry: every fact participates in O(log runs) merges,
        // without rescanning the committed predecessor pages.
        let mut level=0usize;
        loop{
            if level==self.runs.len(){self.runs.push(Some(run));break;}
            if let Some(prior)=self.runs[level].take(){
                let out=self.blackchpok_run()?;
                run=blackchpok_merge_graph_runs(prior,run,out)?;
                level+=1;
            }else{self.runs[level]=Some(run);break;}
        }
        Ok(())
    }
    fn blackchpok_finish(mut self)->io::Result<()>{
        let mut check=BlackChpokGraphCheck::default();
        if self.runs.is_empty(){
            // Small histories remain read-only: no scratch files at all.
            self.batch.sort_unstable();
            for f in self.batch.drain(..){check.blackchpok_observe(f)?;}
            return Ok(());
        }
        self.blackchpok_flush()?;
        let mut result:Option<BlackChpokGraphRun>=None;
        for level in 0..self.runs.len(){
            if let Some(run)=self.runs[level].take(){
                result=Some(if let Some(prior)=result.take(){
                    let out=self.blackchpok_run()?;
                    blackchpok_merge_graph_runs(prior,run,out)?
                }else{run});
            }
        }
        let mut run=result.ok_or_else(||blackchpok_invalid("Graph merge missing"))?;
        run.blackchpok_verify()?;
        let mut remaining=run.count;
        {
            let mut reader=io::BufReader::new(run.file.as_mut().ok_or_else(||blackchpok_denied("Graph run closed"))?);
            while let Some(f)=blackchpok_read_graph_fact(&mut reader,&mut remaining)?{
                check.blackchpok_observe(f)?;
            }
        }
        run.blackchpok_verify()
    }
}
fn blackchpok_decode_root(root:&Path,bytes:&[u8])->io::Result<(BlackChpokQueueState,BlackChpokColdCatalog,Option<Vec<BlackChpokMetadataPage>>,usize,Vec<BlackChpokArchiveRoute>,Option<Vec<BlackChpokTreePin>>,Option<Option<BlackChpokKeyPin>>)>{
    let indexed=bytes.starts_with(BLACKCHPOK_MAGIC_V8);
    let tree=indexed||bytes.starts_with(BLACKCHPOK_MAGIC_V7);
    if !tree&&!bytes.starts_with(BLACKCHPOK_MAGIC_V6){
        let (state,cold)=blackchpok_decode_snapshot(bytes)?;
        return Ok((state,cold,None,0,Vec::new(),None,None));
    }
    if bytes.len()>BLACKCHPOK_MAX_BYTES||bytes.len()<BLACKCHPOK_MAGIC_V6.len()+24{return Err(blackchpok_invalid("Paged root bounds"));}
    let (body,sum)=bytes.split_at(bytes.len()-8);
    if blackchpok_checksum(body)!=u64::from_le_bytes(sum.try_into().unwrap()){return Err(blackchpok_invalid("Paged root checksum"));}
    let mut r=BlackChpokQueueReader(&body[BLACKCHPOK_MAGIC_V6.len()..]);
    if tree{
        let count=r.blackchpok_count(usize::BITS as usize)?;
        let mut forest=Vec::with_capacity(count);
        for _ in 0..count{forest.push(blackchpok_tree_read_pin(&mut r)?);}
        let (_,prefix)=blackchpok_tree_totals(&forest)?;
        let index=if indexed{
            Some(if r.blackchpok_boolean()?{Some(blackchpok_key_read_pin(&mut r)?)}else{None})
        }else{None};
        let len=r.blackchpok_count(BLACKCHPOK_MAX_BYTES)?;
        let (tail,cold)=blackchpok_decode_segmented_external(r.blackchpok_take(len)?,true)?;
        prefix.checked_add(tail.tasks.len()).ok_or_else(||blackchpok_invalid("Tree root row overflow"))?;
        if !r.0.is_empty(){return Err(blackchpok_invalid("Tree root trailing bytes"));}
        blackchpok_metadata_cost(&tail.tasks)?;
        let mut graph=BlackChpokGraphSorter::blackchpok_new(root);
        let mut keys=if let Some(index)=&index{
            Some(BlackChpokKeyValidator::blackchpok_new(root,index.as_ref(),&forest,tail.generation,prefix)?)
        }else{None};
        blackchpok_tree_visit(root,&forest,true,|_,_,_,_,_|true,|number,offset,pin,route|{
            let (page,pins)=blackchpok_read_routed_page(root,pin,route,tail.generation)?;
            let exact=blackchpok_archive_route(root,pin,&page)?;
            if !exact.persisted||blackchpok_route_bytes(pin,&exact)!=blackchpok_route_bytes(pin,route){
                return Err(blackchpok_denied("Tree leaf route mismatch"));
            }
            if let Some(keys)=&mut keys{keys.blackchpok_archived(number,offset,&page.tasks)?;}
            else{graph.blackchpok_tasks(&page.tasks)?;}
            blackchpok_verify_catalog_files(root,&page,&pins)
        })?;
        if let Some(keys)=&mut keys{keys.blackchpok_tail(&tail.tasks)?;}
        else{graph.blackchpok_tasks(&tail.tasks)?;graph.blackchpok_finish()?;}
        blackchpok_validate_catalog(&tail,&cold)?;
        drop(keys);
        return Ok((tail,cold,None,prefix,Vec::new(),Some(forest),index));
    }
    let count=r.blackchpok_count(BLACKCHPOK_METADATA_MAX_PAGES)?;
    let mut pages=Vec::with_capacity(count);
    for _ in 0..count{
        pages.push(BlackChpokMetadataPage{rows:r.blackchpok_count(BLACKCHPOK_METADATA_PAGE_ROWS)?,
            len:r.blackchpok_count(BLACKCHPOK_MAX_BYTES)?,digest:r.blackchpok_take(32)?.try_into().unwrap()});
    }
    let prefix=blackchpok_page_prefix(&pages)?;
    let len=r.blackchpok_count(BLACKCHPOK_MAX_BYTES)?;
    let (tail,cold)=blackchpok_decode_segmented_external(r.blackchpok_take(len)?,true)?;
    prefix.checked_add(tail.tasks.len()).ok_or_else(||blackchpok_invalid("Paged root row overflow"))?;
    if !r.0.is_empty(){return Err(blackchpok_invalid("Paged root trailing bytes"));}
    blackchpok_metadata_cost(&tail.tasks)?;
    // Read each canonical page once, in committed order. Global graph
    // checks use exact externally sorted facts, not probabilistic filters.
    let mut routes=Vec::with_capacity(pages.len());
    let mut graph=BlackChpokGraphSorter::blackchpok_new(root);
    for pin in &pages{
        let (page,pins)=blackchpok_read_metadata_page(root,pin,tail.generation)?;
        let route=blackchpok_archive_route(root,pin,&page)?;
        graph.blackchpok_tasks(&page.tasks)?;
        blackchpok_verify_catalog_files(root,&page,&pins)?;
        routes.push(route);
    }
    graph.blackchpok_tasks(&tail.tasks)?;
    graph.blackchpok_finish()?;
    blackchpok_validate_catalog(&tail,&cold)?;
    Ok((tail,cold,Some(pages),prefix,routes,None,None))
}
fn blackchpok_publish_metadata_page(root:&Path,state:&BlackChpokQueueState,cold:&BlackChpokColdCatalog,start:usize,end:usize)
    ->io::Result<BlackChpokMetadataPage>{
    let (mut page,pins)=blackchpok_partition(state,cold,start,end)?;
    if page.tasks.is_empty()||page.tasks.len()>BLACKCHPOK_METADATA_PAGE_ROWS||!page.tasks.iter().all(blackchpok_page_eligible){
        return Err(blackchpok_invalid("Unsettled metadata page"));
    }
    page.paused=false;
    // The generation is intrinsic to this immutable range, not the mutable
    // root revision; exact retry after a crash uses the same address.
    page.generation=page.tasks.iter().map(|t|t.attempt).max().unwrap();
    let raw=blackchpok_encode_segmented_external(&page,&pins,true)?;
    let pin=BlackChpokMetadataPage{rows:page.tasks.len(),len:raw.len(),
        digest:crate::blackchpok_os_sha256::blackchpok_sha256_bytes(&raw)?};
    let path=blackchpok_page_path(root,&pin);
    blackchpok_publish_exact(root,&path,&path.with_extension("v1.staged"),&raw)?;
    // The root cannot reference a page before its publication is durable.
    OpenOptions::new().write(true).open(&path)?.sync_all()?;
    blackchpok_sync_directory(root)?;
    let lookup=path.with_extension("v1.lookup");
    let index=blackchpok_metadata_lookup_bytes(&pin,&page)?;
    blackchpok_publish_exact(root,&lookup,&lookup.with_extension("lookup.staged"),&index)?;
    OpenOptions::new().write(true).open(&lookup)?.sync_all()?;
    blackchpok_sync_directory(root)?;
    // Derive expected bytes without rejecting an exact interrupted
    // publication stage. The common publisher compares both files and
    // permits only an identical retry. Committed reads remain strict.
    let route=blackchpok_derive_archive_route(root,&pin,&page)?;
    let route_path=blackchpok_route_path(root,&pin);
    let route_bytes=blackchpok_route_bytes(&pin,&route);
    blackchpok_publish_exact(root,&route_path,&route_path.with_extension("route.staged"),&route_bytes)?;
    OpenOptions::new().write(true).open(&route_path)?.sync_all()?;
    blackchpok_sync_directory(root)?;
    Ok(pin)
}

fn blackchpok_refuse_missing_snapshot(root:&Path)->io::Result<()>{
    // A lost root snapshot is not an empty queue if any previous archive
    // or recovery evidence remains. Do not discover or promote tasks from it.
    for entry in fs::read_dir(root)?{
        let entry=entry?;
        let name=entry.file_name();
        let name=name.to_string_lossy();
        if name.starts_with("blackchpok_checkpoint_")||name.starts_with("blackchpok_history_")||name.starts_with("blackchpok_metadata_")
            ||name.starts_with("blackchpok_queue.blackchpok_archive."){
            return Err(blackchpok_denied("Missing committed queue with retained archive"));
        }
    }
    Ok(())
}

pub struct BlackChpokNativeQueue {
    root: PathBuf,
    _lease: BlackChpokWriterLease,
    state: BlackChpokQueueState,
    disk: Option<BlackChpokDiskRevision>,
    fault: bool,
    cold:BlackChpokColdCatalog,
    segmented:bool,
    pages:Option<Vec<BlackChpokMetadataPage>>,
    archived_count:usize,
    archive_routes:Vec<BlackChpokArchiveRoute>,
    tree:Option<Vec<BlackChpokTreePin>>,
    indexed:Option<Option<BlackChpokKeyPin>>,
    identities:BlackChpokIdentityIndex,
}

impl BlackChpokNativeQueue {
    /// Caller supplies an existing trusted private local blackchpok_profile. The OS
    /// releases a current-format writer after process death, without deleting
    /// the persistent marker. Old/unknown markers require explicit review.
    pub fn blackchpok_open(root: &Path) -> io::Result<Self> {
        let root = blackchpok_profile(root)?;
        let lease = BlackChpokWriterLease::blackchpok_acquire(&root)?;
        Self::blackchpok_open_locked(root, lease,false,false,false,false)
    }

    #[cfg(test)]
    pub(crate) fn blackchpok_open_segmented(root:&Path)->io::Result<Self>{
        let root=blackchpok_profile(root)?;
        let lease=BlackChpokWriterLease::blackchpok_acquire(&root)?;
        Self::blackchpok_open_locked(root,lease,true,false,false,false)
    }

    pub(crate) fn blackchpok_open_paged(root:&Path)->io::Result<Self>{
        let root=blackchpok_profile(root)?;
        let lease=BlackChpokWriterLease::blackchpok_acquire(&root)?;
        Self::blackchpok_open_locked(root,lease,true,true,false,false)
    }

    pub(crate) fn blackchpok_open_tree(root:&Path)->io::Result<Self>{
        let root=blackchpok_profile(root)?;
        let lease=BlackChpokWriterLease::blackchpok_acquire(&root)?;
        Self::blackchpok_open_locked(root,lease,true,false,true,false)
    }
    pub(crate) fn blackchpok_open_indexed(root:&Path)->io::Result<Self>{
        let root=blackchpok_profile(root)?;
        let lease=BlackChpokWriterLease::blackchpok_acquire(&root)?;
        Self::blackchpok_open_locked(root,lease,true,false,true,true)
    }
    fn blackchpok_open_locked(root: PathBuf, lease: BlackChpokWriterLease,new_segmented:bool,new_paged:bool,new_tree:bool,new_indexed:bool) -> io::Result<Self> {
        blackchpok_absent(&root.join(BLACKCHPOK_STAGED))?;
        blackchpok_absent(&root.join(BLACKCHPOK_RECOVERY_STAGE))?;
        let (state,disk,cold,segmented,pages,archived,archive_routes,tree,indexed)=match blackchpok_read_snapshot(&root.join(BLACKCHPOK_SNAPSHOT))?{
            Some(bytes)=>{
                let (state,cold,pages,archived,routes,tree,indexed)=blackchpok_decode_root(&root,&bytes)?;
                blackchpok_verify_catalog_files(&root,&state,&cold)?;
                (state,Some(BlackChpokDiskRevision::blackchpok_from_bytes(&bytes)?),cold,
                    pages.is_some()||tree.is_some()||bytes.starts_with(BLACKCHPOK_MAGIC_V5),pages,archived,routes,tree,indexed)
            }
            None=>{
                blackchpok_refuse_missing_snapshot(&root)?;
                (BlackChpokQueueState::default(),None,BlackChpokColdCatalog::new(),new_segmented,new_paged.then(Vec::new),0,Vec::new(),new_tree.then(Vec::new),new_indexed.then_some(None))
            }
        };
        let identities=blackchpok_identity_index(&state)?;
        let mut q = Self { root, _lease: lease, state, disk, fault: false,cold,segmented,pages,archived_count:archived,archive_routes,tree,indexed,identities };
        if q.blackchpok_active_tasks().iter().any(|t| t.status == BlackChpokTaskStatus::Active) {
            let mut next = q.blackchpok_mutable_state();
            for t in &mut next.tasks {
                if t.status == BlackChpokTaskStatus::Active {
                    t.status = BlackChpokTaskStatus::Paused; t.recovery_required = true;
                }
            }
            q.blackchpok_commit_mutable(next)?;
        }
        Ok(q)
    }

    /// Read-only queue content inspection under the same OS writer lock.
    /// An blackchpok_absent/corrupt committed snapshot is NOT automatically reconstructed
    /// from a staged file, since it might lose prior external effects.
    pub fn blackchpok_inspect_staged(root: &Path) -> io::Result<BlackChpokStagedReview> {
        let root = blackchpok_profile(root)?;
        let _lease = BlackChpokWriterLease::blackchpok_acquire(&root)?;
        let committed = blackchpok_read_snapshot(&root.join(BLACKCHPOK_SNAPSHOT))?
            .ok_or_else(|| blackchpok_denied("Committed queue missing; offline review required"))?;
        let (state,cold,_,_,_,_,_)=blackchpok_decode_root(&root,&committed)?;
        blackchpok_verify_catalog_files(&root,&state,&cold)?;
        let staged = blackchpok_read_snapshot(&root.join(BLACKCHPOK_STAGED))?
            .ok_or_else(|| blackchpok_denied("No staged queue to review"))?;
        let recovery = blackchpok_read_snapshot(&root.join(BLACKCHPOK_RECOVERY_STAGE))?;
        let staged_generation=blackchpok_decode_root(&root,&staged).ok().map(|(s,_,_,_,_,_,_)|s.generation);
        Ok(BlackChpokStagedReview {
            root, committed, committed_generation: state.generation,
            staged_generation,
            staged_bytes: staged.len(), recovery_bytes: recovery.as_ref().map(Vec::len),
            staged, recovery,
        })
    }

    /// Explicit trusted-host confirmation of a reviewed rollback to the
    /// last committed snapshot. Never promotes staged data or returns a
    /// dispatch ticket. Archives all original bytes, publishes a paused
    /// committed state and fences active work BEFORE removing the stage.
    /// A crash midway leaves the original stage present for another review.
    /// This does not reconcile effects; the host must verify them separately.
    pub fn blackchpok_recover_reviewed_stage(review: BlackChpokStagedReview) -> io::Result<Self> {
        let root = blackchpok_profile(&review.root)?;
        if root != review.root { return Err(blackchpok_denied("Recovery blackchpok_profile changed")); }
        let lease = BlackChpokWriterLease::blackchpok_acquire(&root)?;
        let snapshot = root.join(BLACKCHPOK_SNAPSHOT);
        let stage = root.join(BLACKCHPOK_STAGED);
        let recovery = root.join(BLACKCHPOK_RECOVERY_STAGE);
        if blackchpok_read_snapshot(&snapshot)?.as_deref() != Some(review.committed.as_slice())
            || blackchpok_read_snapshot(&stage)?.as_deref() != Some(review.staged.as_slice())
            || blackchpok_read_snapshot(&recovery)? != review.recovery
        { return Err(blackchpok_denied("Reviewed queue revisions changed")); }
        let (mut state,cold,pages,_,_,tree,indexed)=blackchpok_decode_root(&root,&review.committed)?;
        blackchpok_verify_catalog_files(&root,&state,&cold)?;
        state.generation = state.generation.checked_add(1).ok_or_else(|| blackchpok_invalid("Queue generation"))?;
        state.paused = true;
        for task in &mut state.tasks {
            if task.status == BlackChpokTaskStatus::Active {
                task.status = BlackChpokTaskStatus::Paused;
                task.recovery_required = true;
            }
        }
        let bytes=if let Some(tree)=&tree{
            blackchpok_encode_indexed_tail(&state,&cold,tree,indexed.as_ref())?
        }else if let Some(pages)=&pages{
            blackchpok_encode_paged_tail(&state,&cold,pages)?
        }else if review.committed.starts_with(BLACKCHPOK_MAGIC_V5){
            blackchpok_encode_segmented(&state,&cold)?
        }else{blackchpok_encode_mode(&state,review.committed.starts_with(BLACKCHPOK_MAGIC_V4))?};
        blackchpok_archive(&root, "committed", &review.committed)?;
        blackchpok_archive(&root, "staged", &review.staged)?;
        if let Some(old) = &review.recovery {
            blackchpok_archive(&root, "recovery", old)?;
            fs::remove_file(&recovery)?;
            blackchpok_sync_directory(&root)?;
        }
        let mut f = blackchpok_exclusive(&recovery)?;
        blackchpok_write_bytes(&mut f,&bytes)?;
        f.sync_all()?;
        drop(f);
        if blackchpok_read_snapshot(&snapshot)?.as_deref() != Some(review.committed.as_slice())
            || blackchpok_read_snapshot(&stage)?.as_deref() != Some(review.staged.as_slice())
        { return Err(blackchpok_denied("Queue changed during recovery")); }
        blackchpok_publish_replace(&recovery, &snapshot)?;
        if blackchpok_read_snapshot(&snapshot)?.as_deref() != Some(bytes.as_slice()) {
            return Err(blackchpok_invalid("Recovery publication mismatch"));
        }
        OpenOptions::new().write(true).open(&snapshot)?.sync_all()?;
        blackchpok_sync_directory(&root)?;
        if blackchpok_read_snapshot(&stage)?.as_deref() != Some(review.staged.as_slice()) {
            return Err(blackchpok_denied("Stage changed during recovery"));
        }
        fs::remove_file(&stage)?;
        blackchpok_sync_directory(&root)?;
        Self::blackchpok_open_locked(root, lease,false,false,false,false)
    }

    /// Only mutable rows reside in the queue. Use bounded display and
    /// exact ticket readers for immutable history.
    pub fn blackchpok_tasks(&self) -> &[BlackChpokTask] { &self.state.tasks }

    pub(crate) fn blackchpok_task_count(&self)->usize{
        self.archived_count+self.blackchpok_active_tasks().len()
    }

    fn blackchpok_is_paged(&self)->bool{self.pages.is_some()||self.tree.is_some()}
    fn blackchpok_archive_page_count(&self)->io::Result<usize>{
        if let Some(tree)=&self.tree{
            let (pages,rows)=blackchpok_tree_totals(tree)?;
            if rows!=self.archived_count{return Err(blackchpok_denied("Tree root totals"));}
            return Ok(pages);
        }
        let pages=self.pages.as_deref().unwrap_or(&[]);
        if pages.len()!=self.archive_routes.len(){return Err(blackchpok_denied("Archive directory mismatch"));}
        Ok(pages.len())
    }
    fn blackchpok_visit_pages(&self,
        mut include:impl FnMut(&BlackChpokTreeSummary,usize,usize,usize,usize)->bool,
        mut visit:impl FnMut(usize,usize,&BlackChpokMetadataPage,&BlackChpokArchiveRoute)->io::Result<()>)->io::Result<()>{
        self.blackchpok_archive_page_count()?;
        if let Some(tree)=&self.tree{return blackchpok_tree_visit(&self.root,tree,false,include,visit);}
        let mut offset=0usize;
        for (number,(pin,route)) in self.pages.as_deref().unwrap_or(&[]).iter().zip(&self.archive_routes).enumerate(){
            if include(&BlackChpokTreeSummary::blackchpok_leaf(route),number,offset,1,pin.rows){
                visit(number,offset,pin,route)?;
            }
            offset=offset.checked_add(pin.rows).ok_or_else(||blackchpok_invalid("Archive ordinal"))?;
        }
        if offset!=self.archived_count{return Err(blackchpok_denied("Archive directory totals"));}
        Ok(())
    }

    // Bounded presentation rows; immutable history is read from the pinned
    // pages, not the resident archive projection. No disk writes on reads.
    pub(crate) fn blackchpok_display_page(&self,page:usize)->io::Result<Vec<BlackChpokDisplayRow>>{
        const PAGE:usize=32;
        if self.fault||!self.blackchpok_matches_disk()?{return Err(blackchpok_denied("Display revision changed"));}
        let total=self.blackchpok_task_count();
        let end=total.saturating_sub(page.checked_mul(PAGE).ok_or_else(||blackchpok_invalid("Display page"))?);
        let start=end.saturating_sub(PAGE);
        let prefix=self.archived_count;
        let mut rows=Vec::with_capacity(end-start);
        if start<end&&start<prefix{
            self.blackchpok_visit_pages(|_,_,offset,_,count|offset<end&&offset.saturating_add(count)>start,
                |number,offset,pin,route|{
                    let (mut page,pins)=blackchpok_read_routed_page(&self.root,pin,route,self.state.generation)?;
                    let mut locators=Vec::new();
                    blackchpok_release_page_results(&mut page.tasks,&pins,number,&mut locators)?;
                    for (i,task) in page.tasks.into_iter().enumerate(){
                        if (start..end).contains(&(offset+i)){
                            let locator=locators[i];
                            rows.push(BlackChpokDisplayRow{task,cold:true,result_len:locator.result_len,dependency_count:locator.dependency_count});
                        }
                    }
                    Ok(())
                })?;
        }
        for i in start.max(prefix)..end{
            let task=self.blackchpok_active_tasks().get(i-prefix).ok_or_else(||blackchpok_denied("Display active row missing"))?;
            let cold=self.cold.get(&task.spec.id);
            rows.push(BlackChpokDisplayRow{task:task.clone(),cold:cold.is_some(),result_len:cold.map_or(task.result.len(),|p|p.len),
                dependency_count:task.spec.dependencies.len()});
        }
        if rows.len()!=end-start||!self.blackchpok_matches_disk()?{return Err(blackchpok_denied("Display revision changed"));}
        rows.reverse();
        Ok(rows)
    }

    // Read-only transcript search, including nonresident history. Match
    // goals and accepted results, never unaccepted worker output. Keep
    // only one bounded window of presentation rows and discard result
    // bodies after matching. No new persistent index or authority.
    pub(crate) fn blackchpok_search_display_window(&self,query:&str,window:usize)->io::Result<Vec<BlackChpokDisplayRow>>{
        let needle=query.trim().to_lowercase();
        if needle.is_empty()||query.chars().count()>128{
            return Err(blackchpok_invalid("Chat search query"));
        }
        if self.fault||!self.blackchpok_matches_disk()?{return Err(blackchpok_denied("Display revision changed"));}
        let start=window.checked_mul(BLACKCHPOK_CHAT_SEARCH_PAGES)
            .ok_or_else(||blackchpok_invalid("Chat search window"))?;
        let end=start.checked_add(BLACKCHPOK_CHAT_SEARCH_PAGES)
            .ok_or_else(||blackchpok_invalid("Chat search window"))?
            .min(self.blackchpok_task_count().div_ceil(32));
        let mut matches=Vec::new();
        for page in start..end{
            for mut row in self.blackchpok_display_page(page)?{
                let task=&mut row.task;
                let ticket=task.blackchpok_ticket();
                if task.spec.goal.is_empty(){
                    task.spec.goal=self.blackchpok_read_display_spec(&ticket)?.goal;
                }
                let mut found=task.spec.chat_id.to_lowercase().contains(&needle)
                    ||task.spec.goal.to_lowercase().contains(&needle);
                if !found&&task.status==BlackChpokTaskStatus::Done&&!task.recovery_required&&row.result_len>0{
                    found=if task.result.is_empty(){
                        self.blackchpok_read_display_result(&ticket)?.to_lowercase().contains(&needle)
                    }else{
                        task.result.to_lowercase().contains(&needle)
                    };
                }
                if found{
                    // The sidebar needs a title preview, not the entire transcript.
                    // Exact opening always rereads the canonical ticket.
                    task.spec.goal=task.spec.goal.chars().take(160).collect();
                    task.result=String::new();
                    matches.push(row);
                }
            }
        }
        if !self.blackchpok_matches_disk()?{return Err(blackchpok_denied("Display revision changed"));}
        Ok(matches)
    }

    // Read verified metadata once per immutable page. The callback never
    // receives a mutable queue or a dispatch capability.
    fn blackchpok_visit_chat_rows(&self,chat:Option<&str>,
        mut visit:impl FnMut(&BlackChpokTask,Option<&BlackChpokColdResult>,bool)->io::Result<()>)->io::Result<()>{
        if self.fault||!self.blackchpok_matches_disk()?{return Err(blackchpok_denied("Display revision changed"));}
        self.blackchpok_visit_pages(
            |summary,_,_,_,_|chat.is_none_or(|id|blackchpok_route_contains(&summary.chats,id)),
            |_,_,pin,route|{
                let (page,pins)=blackchpok_read_routed_page(&self.root,pin,route,self.state.generation)?;
                for task in &page.tasks{
                    if chat.is_none_or(|id|task.spec.chat_id==id){
                        visit(task,pins.get(&task.spec.id),true)?;
                    }
                }
                Ok(())
            })?;
        for task in self.blackchpok_active_tasks(){
            if chat.is_none_or(|id|task.spec.chat_id==id){
                visit(task,self.cold.get(&task.spec.id),false)?;
            }
        }
        if !self.blackchpok_matches_disk()?{return Err(blackchpok_denied("Display revision changed"));}
        Ok(())
    }

    fn blackchpok_chat_projection(task:&BlackChpokTask,cold:Option<&BlackChpokColdResult>,
        archived:bool,preview:bool)->BlackChpokDisplayRow{
        let result_len=cold.map_or(task.result.len(),|pin|pin.len);
        let dependency_count=task.spec.dependencies.len();
        // Presentation-only row: never clone journals, dependencies or
        // the full answer into the global result list.
        let spec=BlackChpokNewTask{
            id:task.spec.id.clone(),chat_id:task.spec.chat_id.clone(),
            workspace:task.spec.workspace.clone(),from_user:task.spec.from_user,
            goal:if preview{task.spec.goal.chars().take(160).collect()}else{task.spec.goal.clone()},
            dependencies:Vec::new(),
        };
        let task=BlackChpokTask{spec,status:task.status,recovery_required:task.recovery_required,
            attempt:task.attempt,result:String::new(),journal:None,archived_journal:None};
        BlackChpokDisplayRow{task,cold:archived||cold.is_some(),result_len,dependency_count}
    }

    // Match the whole conversation, not only the last turn. The current
    // format has no persisted wall-clock activity field: use the newest
    // task in durable queue order. Neither task IDs nor attempt numbers
    // encode the order of pending and settled turns reliably.
    pub(crate) fn blackchpok_global_chat_page(&self,query:&str,before:Option<&str>,
        include:impl Fn(&BlackChpokTask)->bool)->io::Result<Vec<BlackChpokDisplayRow>>{
        if query.chars().count()>128||before.is_some_and(|id|!blackchpok_valid_id(id)){
            return Err(blackchpok_invalid("Chat search cursor or query"));
        }
        let needle=query.trim().to_lowercase();
        let mut rows=Vec::new();
        let mut passed=before.is_none();
        // Bounded recent-scope cache only; correctness does not depend on
        // its retention. Older duplicate scopes are rechecked on disk.
        let mut checked=std::collections::VecDeque::<String>::new();
        for page in 0..self.blackchpok_task_count().div_ceil(32){
            for row in self.blackchpok_display_page(page)?{
                let task=&row.task;
                if !passed{
                    if before==Some(task.spec.id.as_str()){passed=true;}
                    continue;
                }
                if !include(task)||checked.contains(&task.spec.chat_id){continue;}
                let mut latest=None;
                let mut matched=needle.is_empty();
                self.blackchpok_visit_chat_rows(Some(&task.spec.chat_id),|turn,cold,archived|{
                    if turn.spec.workspace!=task.spec.workspace{
                        return Err(blackchpok_denied("Conflicting transcript scope"));
                    }
                    latest=Some(Self::blackchpok_chat_projection(turn,cold,archived,true));
                    if !matched{
                        matched=turn.spec.chat_id.to_lowercase().contains(&needle)
                            ||turn.spec.goal.to_lowercase().contains(&needle);
                        if !matched&&turn.status==BlackChpokTaskStatus::Done&&!turn.recovery_required{
                            matched=if let Some(pin)=cold{
                                let result=if archived||self.segmented{
                                    blackchpok_load_checkpoint(&self.root,turn,pin)?.result
                                }else{
                                    self.blackchpok_read_display_result(&turn.blackchpok_ticket())?
                                };
                                result.to_lowercase().contains(&needle)
                            }else{turn.result.to_lowercase().contains(&needle)};
                        }
                    }
                    Ok(())
                })?;
                if checked.len()==128{checked.pop_front();}
                checked.push_back(task.spec.chat_id.clone());
                let latest=latest.ok_or_else(||blackchpok_denied("Chat scope missing"))?;
                // An older turn of a previously displayed chat cannot
                // reappear after the exclusive newest-task cursor.
                if latest.task.spec.id==task.spec.id&&matched{
                    rows.push(latest);
                    if rows.len()>BLACKCHPOK_CHAT_PAGE_SIZE{return Ok(rows);}
                }
            }
        }
        if !passed{return Err(blackchpok_denied("Chat cursor missing"));}
        Ok(rows)
    }

    // Scope-exact transcript, newest first, using an exclusive task ID
    // cursor in durable queue order. The bounded ring keeps the newest
    // page only; result bodies are hydrated only for that page.
    pub(crate) fn blackchpok_chat_transcript_page(&self,chat:&str,workspace:&str,before:Option<&str>)
        ->io::Result<Vec<BlackChpokDisplayRow>>{
        if !blackchpok_valid_id(chat)||workspace.trim().is_empty()
            ||before.is_some_and(|id|!blackchpok_valid_id(id)){
            return Err(blackchpok_invalid("Transcript scope or cursor"));
        }
        let mut reached=false;
        let mut rows=std::collections::VecDeque::new();
        self.blackchpok_visit_chat_rows(Some(chat),|task,cold,archived|{
            if task.spec.workspace!=workspace{return Ok(());}
            if before==Some(task.spec.id.as_str()){reached=true;}
            if reached{return Ok(());}
            if rows.len()==BLACKCHPOK_CHAT_PAGE_SIZE+1{rows.pop_front();}
            rows.push_back(Self::blackchpok_chat_projection(task,cold,archived,false));
            Ok(())
        })?;
        if before.is_some()&&!reached{return Err(blackchpok_denied("Transcript cursor missing"));}
        let mut rows:Vec<_>=rows.into_iter().rev().collect();
        for row in rows.iter_mut().take(BLACKCHPOK_CHAT_PAGE_SIZE){
            if row.task.status==BlackChpokTaskStatus::Done&&!row.task.recovery_required&&row.result_len>0{
                row.task.result=self.blackchpok_read_display_result(&row.task.blackchpok_ticket())?;
            }
        }
        if !self.blackchpok_matches_disk()?{return Err(blackchpok_denied("Display revision changed"));}
        Ok(rows)
    }

    // Exact read-only history lookup through the existing identity index.
    // A missing ID is distinct from a damaged index or revision. Keep
    // cold goals/results/journals off the UI until explicitly requested.
    pub(crate) fn blackchpok_display_exact(&self,id:&str)->io::Result<Vec<BlackChpokDisplayRow>>{
        if !blackchpok_valid_id(id){return Err(blackchpok_invalid("Display identity"));}
        if self.fault||!self.blackchpok_matches_disk()?{return Err(blackchpok_denied("Display revision changed"));}
        let row=if let Some(&i)=self.identities.get(id){
            let task=self.state.tasks.get(i).filter(|task|task.spec.id==id)
                .ok_or_else(||blackchpok_denied("Display active identity mismatch"))?;
            let cold=self.cold.get(id);
            Some(BlackChpokDisplayRow{task:task.clone(),cold:cold.is_some(),
                result_len:cold.map_or(task.result.len(),|pin|pin.len),dependency_count:task.spec.dependencies.len()})
        }else if let Some(index)=self.blackchpok_disk_archive_identity(id)?{
            let (mut page,pins)=self.blackchpok_read_frozen_page(index.page)?;
            let task=page.tasks.get(index.row).filter(|task|task.spec.id==id&&task.attempt==index.attempt
                &&task.spec.dependencies==index.dependencies)
                .ok_or_else(||blackchpok_denied("Display archive identity mismatch"))?;
            let _=task;
            let mut locators=Vec::new();
            blackchpok_release_page_results(&mut page.tasks,&pins,index.page,&mut locators)?;
            let locator=locators.get(index.row).ok_or_else(||blackchpok_denied("Display archive locator missing"))?;
            let task=page.tasks.swap_remove(index.row);
            Some(BlackChpokDisplayRow{task,cold:true,result_len:locator.result_len,dependency_count:locator.dependency_count})
        }else{None};
        if !self.blackchpok_matches_disk()?{return Err(blackchpok_denied("Display revision changed"));}
        Ok(row.into_iter().collect())
    }

    /// Mutable suffix only; archived rows are immutable settled history.
    /// Do not scan history for recovery, running state or hot-goal admission.
    pub(crate) fn blackchpok_active_tasks(&self)->&[BlackChpokTask]{
        &self.state.tasks
    }

    fn blackchpok_disk_archive_identity(&self,id:&str)->io::Result<Option<BlackChpokIndexedArchiveRow>>{
        if let Some(index)=&self.indexed{
            let mut reader=BlackChpokKeyReader::blackchpok_new(&self.root,0);
            let Some(entry)=reader.blackchpok_exact(index.as_ref(),&blackchpok_id_key(id))?else{return Ok(None);};
            let mut found=None;
            self.blackchpok_visit_pages(|_,start,_,count,_|entry.page>=start&&entry.page-start<count,
                |number,offset,pin,route|{
                    let hit=blackchpok_lookup_archive_page(&self.root,pin,route,self.state.generation,number,id)?
                        .ok_or_else(||blackchpok_denied("Exact key page mismatch"))?;
                    if hit.row!=entry.row||offset.checked_add(hit.row)!=Some(entry.ordinal){
                        return Err(blackchpok_denied("Exact key locator mismatch"));
                    }
                    found=Some(hit);
                    Ok(())
                })?;
            return found.map(Some).ok_or_else(||blackchpok_denied("Exact key locator missing"));
        }
        if self.tree.is_none(){
            return blackchpok_lookup_archive_index(&self.root,self.pages.as_deref().unwrap_or(&[]),&self.archive_routes,self.state.generation,id);
        }
        let mut found=None;
        self.blackchpok_visit_pages(|summary,_,_,_,_|blackchpok_route_contains(&summary.ids,id),
            |number,_,pin,route|{
                if let Some(hit)=blackchpok_lookup_archive_page(&self.root,pin,route,self.state.generation,number,id)?{
                    if found.replace(hit).is_some(){return Err(blackchpok_denied("Duplicate archive index identity"));}
                }
                Ok(())
            })?;
        Ok(found)
    }
    // Chat scope is immutable across history. Read only matching pinned
    // pages; never treat a filter hit as authority or an I/O error as absence.
    pub(crate) fn blackchpok_scope_conflict(&self,chat:&str,workspace:&str)->bool{
        if let Some(task)=self.blackchpok_active_tasks().iter().find(|t|t.spec.chat_id==chat){
            return task.spec.workspace!=workspace;
        }
        if let Some(index)=&self.indexed{
            let result=(||->io::Result<bool>{
                let Some(pin)=index else{return Ok(false);};
                let prefix=blackchpok_chat_prefix(chat);
                let mut reader=BlackChpokKeyReader::blackchpok_new(&self.root,0);
                let Some(entry)=reader.blackchpok_lower(pin.clone(),&prefix)?.filter(|e|e.key.starts_with(&prefix))else{return Ok(false);};
                let (page,_)=self.blackchpok_read_frozen_page(entry.page)?;
                let task=page.tasks.get(entry.row).ok_or_else(||blackchpok_denied("Exact scope locator missing"))?;
                if task.spec.chat_id!=chat||entry.key!=blackchpok_chat_key(chat,&task.spec.id){
                    return Err(blackchpok_denied("Exact scope locator mismatch"));
                }
                Ok(task.spec.workspace!=workspace)
            })();
            return result.unwrap_or(true);
        }
        // Startup proved a single exact workspace per chat. Stop
        // searching after its first exact match, including same-scope
        // matches. A long single-chat archive must not read every page.
        let matched=std::cell::Cell::new(None);
        let result=self.blackchpok_visit_pages(|summary,_,_,_,_|matched.get().is_none()
            &&blackchpok_route_contains(&summary.chats,chat),|_,_,pin,route|{
                let (page,_)=blackchpok_read_routed_page(&self.root,pin,route,self.state.generation)?;
                if let Some(task)=page.tasks.iter().find(|t|t.spec.chat_id==chat){
                    matched.set(Some(task.spec.workspace!=workspace));
                }
                Ok(())
            });
        result.is_err()||matched.get().unwrap_or(false)
    }

    // Exact global duplicate goal admission. A negative filter is built
    // only from verified canonical rows. A positive is never proof.
    fn blackchpok_goal_exists(&self,chat:&str,workspace:&str,goal:&str)->io::Result<bool>{
        if self.state.tasks.iter().any(|t|
            t.spec.chat_id==chat&&t.spec.workspace==workspace&&t.spec.goal.trim()==goal){
            return Ok(true);
        }
        if !self.blackchpok_matches_disk()?{return Err(blackchpok_denied("Goal lookup revision changed"));}
        let found=std::cell::Cell::new(false);
        self.blackchpok_visit_pages(|summary,_,_,_,_|!found.get()&&blackchpok_route_contains(&summary.chats,chat)
            &&blackchpok_route_contains(&summary.goals,goal),|_,_,pin,route|{
                let (page,_)=blackchpok_read_routed_page(&self.root,pin,route,self.state.generation)?;
                found.set(page.tasks.iter().any(|t|t.spec.chat_id==chat&&t.spec.workspace==workspace&&t.spec.goal.trim()==goal));
                Ok(())
            })?;
        Ok(found.get())
    }

    // Read recall metadata directly from immutable disk pages, not the
    // resident historical row vector. Route by chat, hold one page at a
    // time, and preserve the existing lexical preselection policy.
    pub(crate) fn blackchpok_visit_recall_goals(&self,chat:&str,workspace:&str,terms:&std::collections::BTreeSet<String>,
        mut visit:impl FnMut(usize,&BlackChpokTask,&str,&str,(bool,usize,bool)))->io::Result<()>{
        if self.fault||!self.blackchpok_matches_disk()?{return Err(blackchpok_denied("Recall metadata fenced"));}
        self.blackchpok_visit_pages(|summary,_,_,_,_|blackchpok_route_contains(&summary.chats,chat),
            |_,offset,pin,route|{
                let matching=terms.iter().any(|term|blackchpok_route_contains(&route.goal_terms,term));
                let (page,pins)=blackchpok_read_routed_page(&self.root,pin,route,self.state.generation)?;
                for (row,task) in page.tasks.iter().enumerate(){
                    if task.spec.chat_id!=chat||task.spec.workspace!=workspace||!blackchpok_history_eligible(task){continue;}
                    let goal_eligible=!task.spec.goal.contains('\0')&&task.spec.id.len().saturating_add(task.spec.goal.len())<8192;
                    let result_len=pins.get(&task.spec.id).map_or(task.result.len(),|p|p.len);
                    let goal=if matching{task.spec.goal.as_str()}else{""};
                    visit(offset+row,task,goal,"",(goal_eligible,result_len,true));
                }
                Ok(())
            })?;
        let offset=self.archived_count;
        for (row,task) in self.blackchpok_active_tasks().iter().enumerate(){
            if task.spec.chat_id==chat&&task.spec.workspace==workspace&&blackchpok_history_eligible(task){
                let cold=self.cold.get(&task.spec.id);
                let goal_eligible=!task.spec.goal.contains('\0')&&task.spec.id.len().saturating_add(task.spec.goal.len())<8192;
                let result_len=cold.map_or(task.result.len(),|p|p.len);
                visit(offset+row,task,&task.spec.goal,&task.result,(goal_eligible,result_len,cold.is_some()));
            }
        }
        if !self.blackchpok_matches_disk()?{return Err(blackchpok_denied("Recall metadata revision changed"));}
        Ok(())
    }

    // Read-only consumers bind tickets directly to the active identity
    // table or the disk index and root-pinned page. No historical RAM
    // projection is needed to recover a spec, result or Guardian receipt.
    fn blackchpok_active_ticket(&self,ticket:&BlackChpokTicket)->io::Result<Option<usize>>{
        if ticket.attempt==0{return Err(blackchpok_denied("Invalid dispatch ticket"));}
        let Some(&i)=self.identities.get(&ticket.id)else{return Ok(None);};
        if self.state.tasks.get(i).is_none_or(|t|t.blackchpok_ticket()!=*ticket){
            return Err(blackchpok_denied("Stale or foreign dispatch ticket"));
        }
        Ok(Some(i))
    }

    fn blackchpok_archive_ticket(&self,ticket:&BlackChpokTicket)->io::Result<BlackChpokIndexedArchiveRow>{
        let index=self.blackchpok_disk_archive_identity(&ticket.id)?
            .ok_or_else(||blackchpok_denied("Archived identity missing"))?;
        if ticket.attempt==0||index.attempt!=ticket.attempt{
            return Err(blackchpok_denied("Stale archive ticket"));
        }
        Ok(index)
    }

    fn blackchpok_exact_archive_ticket<'a>(ticket:&BlackChpokTicket,index:&BlackChpokIndexedArchiveRow,
        page:&'a BlackChpokQueueState)->io::Result<&'a BlackChpokTask>{
        let task=page.tasks.get(index.row).ok_or_else(||blackchpok_denied("Archive row missing"))?;
        if task.blackchpok_ticket()!=*ticket||task.spec.dependencies!=index.dependencies{
            return Err(blackchpok_denied("Archive ticket or index mismatch"));
        }
        Ok(task)
    }

    fn blackchpok_read_archive_ticket(&self,ticket:&BlackChpokTicket,payload:bool)->io::Result<BlackChpokTask>{
        let index=self.blackchpok_archive_ticket(ticket)?;
        let (page,pins)=self.blackchpok_read_frozen_page(index.page)?;
        let task=Self::blackchpok_exact_archive_ticket(ticket,&index,&page)?;
        if payload{
            if let Some(pin)=pins.get(&task.spec.id){
                return blackchpok_load_checkpoint(&self.root,task,pin);
            }
        }
        Ok(task.clone())
    }

    fn blackchpok_read_ticket_payload(&self,ticket:&BlackChpokTicket)->io::Result<BlackChpokTask>{
        if let Some(i)=self.blackchpok_active_ticket(ticket)?{
            let task=&self.state.tasks[i];
            if let Some(pin)=self.cold.get(&task.spec.id){
                return blackchpok_load_checkpoint(&self.root,task,pin);
            }
            return Ok(task.clone());
        }
        self.blackchpok_read_archive_ticket(ticket,true)
    }

    pub(crate) fn blackchpok_read_display_spec(&self,ticket:&BlackChpokTicket)->io::Result<BlackChpokNewTask>{
        if self.fault||!self.blackchpok_matches_disk()?{return Err(blackchpok_denied("Queue revision changed"));}
        if let Some(i)=self.blackchpok_active_ticket(ticket)?{return Ok(self.state.tasks[i].spec.clone());}
        Ok(self.blackchpok_read_archive_ticket(ticket,false)?.spec)
    }

    fn blackchpok_checkpoint_path(&self,attempt:u64)->PathBuf{
        blackchpok_checkpoint_path_for(&self.root,attempt)
    }

    pub(crate) fn blackchpok_task_exists(&self,id:&str)->io::Result<bool>{
        Ok(self.identities.contains_key(id)||self.blackchpok_disk_archive_identity(id)?.is_some())
    }

    // Exact dependency identity and scope, independent of the hot table.
    fn blackchpok_archive_dependency(&self,id:&str,chat:&str,workspace:&str)->io::Result<()>{
        let index=self.blackchpok_disk_archive_identity(id)?.ok_or_else(||blackchpok_invalid("Archived prerequisite missing"))?;
        let (page,_)=self.blackchpok_read_frozen_page(index.page)?;
        let ticket=BlackChpokTicket{id:id.to_owned(),chat_id:chat.to_owned(),workspace:workspace.to_owned(),attempt:index.attempt};
        Self::blackchpok_exact_archive_ticket(&ticket,&index,&page)?;
        Ok(())
    }

    pub(crate) fn blackchpok_is_cold(&self,task:&BlackChpokTask)->bool{
        self.cold.contains_key(&task.spec.id)
    }
    pub(crate) fn blackchpok_result_len(&self,task:&BlackChpokTask)->usize{
        self.cold.get(&task.spec.id).map_or(task.result.len(),|c|c.len)
    }

    fn blackchpok_read_frozen_page(&self,number:usize)->io::Result<(BlackChpokQueueState,BlackChpokColdCatalog)>{
        if self.tree.is_none(){
            let pin=self.pages.as_ref().and_then(|p|p.get(number)).ok_or_else(||blackchpok_denied("Metadata locator missing"))?;
            let route=self.archive_routes.get(number).ok_or_else(||blackchpok_denied("Archive route missing"))?;
            return blackchpok_read_routed_page(&self.root,pin,route,self.state.generation);
        }
        let mut found=None;
        self.blackchpok_visit_pages(|_,start,_,count,_|number>=start&&number-start<count,
            |_,_,pin,route|{
                found=Some(blackchpok_read_routed_page(&self.root,pin,route,self.state.generation)?);
                Ok(())
            })?;
        found.ok_or_else(||blackchpok_denied("Tree page locator missing"))
    }
    // Resolve prerequisites from active identities or verified disk runs.
    // A failed settled prerequisite is not ready; damage is an error.
    // At the dispatch/effect boundary also verify referenced payloads.
    fn blackchpok_dependencies_ready(&self,task:&BlackChpokTask,payload:bool)->io::Result<bool>{
        let mut groups=std::collections::BTreeMap::<usize,Vec<(&str,BlackChpokIndexedArchiveRow)>>::new();
        let mut ready=true;
        for dep in &task.spec.dependencies{
            if let Some(&i)=self.identities.get(dep){
                let row=self.state.tasks.get(i).ok_or_else(||blackchpok_denied("Dependency missing"))?;
                if row.spec.id!=*dep||row.spec.chat_id!=task.spec.chat_id||row.spec.workspace!=task.spec.workspace{
                    return Err(blackchpok_denied("Dependency scope"));
                }
                if row.status!=BlackChpokTaskStatus::Done||row.recovery_required{ready=false;continue;}
                if payload&&self.segmented{
                    if let Some(pin)=self.cold.get(dep){blackchpok_load_checkpoint(&self.root,row,pin)?;}
                }
            }else{
                let index=self.blackchpok_disk_archive_identity(dep)?.ok_or_else(||blackchpok_denied("Dependency missing"))?;
                groups.entry(index.page).or_default().push((dep.as_str(),index));
            }
        }
        for (number,rows) in groups{
            let (page,pins)=self.blackchpok_read_frozen_page(number)?;
            for (id,index) in rows{
                let ticket=BlackChpokTicket{id:id.to_owned(),chat_id:task.spec.chat_id.clone(),workspace:task.spec.workspace.clone(),attempt:index.attempt};
                let full=Self::blackchpok_exact_archive_ticket(&ticket,&index,&page)?;
                if full.status!=BlackChpokTaskStatus::Done||full.recovery_required{ready=false;continue;}
                if payload{
                    if let Some(pin)=pins.get(id){blackchpok_load_checkpoint(&self.root,full,pin)?;}
                }
            }
        }
        Ok(ready)
    }

    fn blackchpok_verify_archived_dependencies(&self,task:&BlackChpokTask)->io::Result<()>{
        if !self.blackchpok_dependencies_ready(task,true)?{return Err(blackchpok_denied("Dependency not completed"));}
        Ok(())
    }

    fn blackchpok_checkpoint_index_path(&self,attempt:u64)->PathBuf{
        self.blackchpok_checkpoint_path(attempt).with_extension("v1.index")
    }
    fn blackchpok_matches_disk(&self)->io::Result<bool>{
        blackchpok_revision_matches(&self.root.join(BLACKCHPOK_SNAPSHOT),self.disk)
    }
    fn blackchpok_read_current(&self)->io::Result<Vec<u8>>{
        let pin=self.disk.ok_or_else(||blackchpok_denied("Committed queue missing"))?;
        let bytes=blackchpok_read_snapshot(&self.root.join(BLACKCHPOK_SNAPSHOT))?
            .ok_or_else(||blackchpok_denied("Committed queue missing"))?;
        if !pin.blackchpok_matches(&bytes)?{return Err(blackchpok_denied("Queue revision changed"));}
        Ok(bytes)
    }
    fn blackchpok_publish_checkpoint(&self,task:&BlackChpokTask)->io::Result<BlackChpokColdResult>{
        let bytes=blackchpok_checkpoint_bytes(task)?;
        let cold=BlackChpokColdResult{digest:crate::blackchpok_os_sha256::blackchpok_sha256_bytes(&bytes)?,
            len:task.result.len(),checkpoint_len:bytes.len()};
        let path=self.blackchpok_checkpoint_path(task.attempt);
        blackchpok_publish_exact(&self.root,&path,&path.with_extension("v1.staged"),&bytes)?;
        let read=blackchpok_read_bounded(&path,cold.checkpoint_len)?.ok_or_else(||blackchpok_invalid("Checkpoint missing"))?;
        if read!=bytes||blackchpok_decode_checkpoint(&read)?!=*task{
            return Err(blackchpok_invalid("Checkpoint publication mismatch"));
        }
        // A checkpoint must be durable before its index is published. Sync
        // even an exact preexisting copy after an interrupted publication.
        OpenOptions::new().write(true).open(&path)?.sync_all()?;
        blackchpok_sync_directory(&self.root)?;
        let index=self.blackchpok_checkpoint_index_path(task.attempt);
        let index_bytes=blackchpok_checkpoint_index_bytes(task,&cold)?;
        blackchpok_publish_exact(&self.root,&index,&index.with_extension("v1.index.staged"),&index_bytes)?;
        OpenOptions::new().write(true).open(&index)?.sync_all()?;
        blackchpok_sync_directory(&self.root)?;
        Ok(cold)
    }

    fn blackchpok_load_cold(&self,stub:&BlackChpokTask)->io::Result<BlackChpokTask>{
        let cold=self.cold.get(&stub.spec.id).ok_or_else(||blackchpok_denied("Cold identity missing"))?;
        blackchpok_load_checkpoint(&self.root,stub,cold)
    }

    /// Load exact archived receipts only on explicit inspection.
    pub(crate) fn blackchpok_read_display_receipts(&self,ticket:&BlackChpokTicket)->io::Result<Vec<BlackChpokOperationReceipt>>{
        if self.fault||!self.blackchpok_matches_disk()?{return Err(blackchpok_denied("Queue revision changed"));}
        if let Some(i)=self.blackchpok_active_ticket(ticket)?{
            return self.state.tasks[i].journal.clone().ok_or_else(||blackchpok_denied("Journal unavailable"));
        }
        self.blackchpok_read_archive_ticket(ticket,false)?.journal.ok_or_else(||blackchpok_denied("Archive journal missing"))
    }

    /// Explicit host UI read: verify the current committed revision first.
    /// A legacy derived copy may be replaced in memory by the exact
    /// canonical result; V5 must never synthesize a missing payload.
    pub(crate) fn blackchpok_read_display_result(&self,ticket:&BlackChpokTicket)->io::Result<String>{
        if self.fault||!self.blackchpok_matches_disk()?{return Err(blackchpok_denied("Queue revision changed"));}
        let Some(i)=self.blackchpok_active_ticket(ticket)? else{
            let task=self.blackchpok_read_archive_ticket(ticket,true)?;
            if task.status!=BlackChpokTaskStatus::Done||task.recovery_required{return Err(blackchpok_denied("Unaccepted result"));}
            return Ok(task.result);
        };
        let task=&self.state.tasks[i];
        if task.status!=BlackChpokTaskStatus::Done||task.recovery_required{return Err(blackchpok_denied("Unaccepted result"));}
        if !self.cold.contains_key(&task.spec.id){return Ok(task.result.clone());}
        match self.blackchpok_load_cold(task){
            Ok(full)=>Ok(full.result),
            Err(e) if self.segmented=>Err(e),
            Err(_)=>{
                let original=blackchpok_decode(&self.blackchpok_read_current()?)?;
                let mut full=original.tasks.into_iter().nth(i).ok_or_else(||blackchpok_denied("Cold task missing"))?;
                let result=std::mem::take(&mut full.result);
                if &full!=task||result.len()!=self.blackchpok_result_len(task){return Err(blackchpok_denied("Cold task changed"));}
                Ok(result)
            }
        }
    }

    /// Only idle committed tasks outside the newest tail qualify. The full
    /// task is read back before dropping its result allocation. Never free
    /// an active task, journal, dependency or unverified historical record.
    pub(crate) fn blackchpok_evict_cold(&mut self,workspace:&str)->io::Result<usize>{
        if workspace.is_empty()||self.blackchpok_paused()
            ||self.blackchpok_active_tasks().iter().any(|t|t.recovery_required||t.status==BlackChpokTaskStatus::Active){
            return Err(blackchpok_denied("Cold history requires idle queue"));
        }
        let prefix=self.archived_count;
        let limit=if self.segmented{BLACKCHPOK_MAX_TASKS}else{BLACKCHPOK_COLD_LIMIT};
        if self.cold.len()>=limit{return Ok(0);}
        // Retain the exact newest per-workspace hot tail without sorting
        // the entire history. Candidate eviction is bounded to one batch.
        let mut recent=std::collections::BinaryHeap::<std::cmp::Reverse<(u64,usize)>>::new();
        let mut observe=|i:usize,t:&BlackChpokTask|{
            if t.spec.workspace!=workspace||!blackchpok_history_eligible(t){return;}
            let rank=std::cmp::Reverse((t.attempt,i));
            if recent.len()<BLACKCHPOK_HOT_TAIL{recent.push(rank);}
            else if recent.peek().is_some_and(|old|rank.0>old.0){recent.pop();recent.push(rank);}
        };
        self.blackchpok_visit_pages(|_,_,_,_,_|true,|_,offset,pin,route|{
            let (page,_)=blackchpok_read_routed_page(&self.root,pin,route,self.state.generation)?;
            for (i,t) in page.tasks.iter().enumerate(){observe(offset+i,t);}
            Ok(())
        })?;
        for (i,t) in self.state.tasks.iter().enumerate(){observe(prefix+i,t);}
        if recent.len()<BLACKCHPOK_HOT_TAIL{return Ok(0);}
        let boundary=recent.peek().unwrap().0;
        let count=BLACKCHPOK_COLD_BATCH.min(limit-self.cold.len());
        let mut oldest=std::collections::BinaryHeap::<(u64,usize)>::new();
        for (offset,t) in self.state.tasks.iter().enumerate(){
            let i=prefix+offset;
            if t.spec.workspace!=workspace||!blackchpok_history_eligible(t)
                ||t.result.len()<BLACKCHPOK_COLD_MIN_RESULT||self.blackchpok_is_cold(t){continue;}
            let rank=(t.attempt,i);
            if rank>=boundary{continue;}
            if oldest.len()<count{oldest.push(rank);}
            else if oldest.peek().is_some_and(|last|rank<*last){oldest.pop();oldest.push(rank);}
        }
        let candidates=oldest.into_sorted_vec().into_iter().map(|(_,i)|i-prefix).collect::<Vec<_>>();
        if candidates.is_empty(){return Ok(0);}
        if !self.blackchpok_matches_disk()?{
            return Err(blackchpok_denied("Queue revision changed"));
        }
        let mut published=Vec::with_capacity(candidates.len());
        for i in candidates{
            let task=&self.state.tasks[i];
            let cold=self.blackchpok_publish_checkpoint(task)?;
            published.push((i,cold));
        }
        // All candidates succeeded before any RAM mutation. V5 publishes
        // the authoritative catalog and metadata atomically before eviction.
        if self.segmented{
            let mut next=self.blackchpok_mutable_state();
            let mut catalog=self.cold.clone();
            let mut released=0usize;
            for (i,pin) in published{
                let task=&mut next.tasks[self.blackchpok_mutable_index(i)?];
                released=released.saturating_add(self.state.tasks[i].result.capacity());
                catalog.insert(task.spec.id.clone(),pin);
                task.result=String::new();
            }
            self.blackchpok_commit_segmented(next,catalog)?;
            return Ok(released);
        }
        let mut released=0usize;
        for (i,cold) in published{
            let task=&mut self.state.tasks[i];
            released=released.saturating_add(task.result.capacity());
            self.cold.insert(task.spec.id.clone(),cold);
            task.result=String::new();
        }
        Ok(released)
    }

    // Restore from the canonical committed bytes, not optional checkpoints.
    // Any mutation must preserve the exact original cold task and evidence.
    fn blackchpok_restore_cold_into(&self,next:&mut BlackChpokQueueState)->io::Result<()>{
        if self.cold.is_empty(){return Ok(());}
        // Read one bounded checkpoint at a time on the normal path.
        // A missing or damaged derived copy never changes committed
        // authority: fall back to the pinned canonical snapshot.
        if !self.blackchpok_matches_disk()?{return Err(blackchpok_denied("Queue revision changed"));}
        let mut results=Vec::with_capacity(self.cold.len());
        let mut fallback=false;
        for (i,task) in next.tasks.iter().enumerate(){
            if self.blackchpok_is_cold(task){
                match self.blackchpok_load_cold(task){
                    Ok(full)=>results.push((i,full.result)),
                    Err(_)=>{fallback=true;break;}
                }
            }
        }
        if !fallback{
            if results.len()!=self.cold.len(){return Err(blackchpok_denied("Cold task missing"));}
            for (i,result) in results{next.tasks[i].result=result;}
            return Ok(());
        }
        drop(results);
        let original=blackchpok_decode(&self.blackchpok_read_current()?)?;
        let mut restored=0;
        for (task,old) in next.tasks.iter_mut().zip(original.tasks){
            if let Some(cold)=self.cold.get(&task.spec.id){
                let mut old=old;
                let result=std::mem::take(&mut old.result);
                if *task!=old||result.len()!=cold.len{return Err(blackchpok_denied("Cold task mutation"));}
                task.result=result;
                restored+=1;
            }
        }
        if restored!=self.cold.len(){return Err(blackchpok_denied("Cold task missing"));}
        Ok(())
    }

    /// Preserve the existing complete-task API when returning the queue to
    /// the UI. No disk write, and no trust in a missing/corrupt derived copy.
    #[cfg(test)]
    fn blackchpok_restore_cold(&mut self)->io::Result<()>{
        if self.segmented{return Err(blackchpok_denied("Segmented catalog is authoritative"));}
        if self.cold.is_empty(){return Ok(());}
        if self.fault||!self.blackchpok_matches_disk()?{
            return Err(blackchpok_denied("Queue revision changed"));
        }
        let mut next=self.state.clone();
        self.blackchpok_restore_cold_into(&mut next)?;
        self.state=next;
        self.cold.clear();
        Ok(())
    }

    fn blackchpok_history_path(&self,attempt:u64)->PathBuf{
        self.root.join(format!("blackchpok_history_{attempt:016x}.v1"))
    }

    /// Only a committed, resolved Done ticket can publish a segment.
    /// Existing matching segments are idempotent. Never overwrite a
    /// corrupt/foreign segment or silently discard a partial stage.
    pub(crate) fn blackchpok_archive_accepted(&self,ticket:&BlackChpokTicket)->io::Result<()>{
        if self.fault||!self.blackchpok_matches_disk()?{
            return Err(blackchpok_denied("Queue revision changed"));
        }
        let task=self.blackchpok_read_ticket_payload(ticket)?;
        let bytes=blackchpok_history_bytes(&task)?;
        let path=self.blackchpok_history_path(ticket.attempt);
        let stage=path.with_extension("v1.staged");
        let existing=blackchpok_history_read(&path)?;
        let staged=blackchpok_history_read(&stage)?;
        if let Some(old)=existing{
            if old!=bytes||staged.is_some(){return Err(blackchpok_denied("History publication requires review"));}
            return Ok(());
        }
        match staged{
            Some(old) if old!=bytes=>return Err(blackchpok_denied("History stage differs from committed turn")),
            Some(_)=>{OpenOptions::new().write(true).open(&stage)?.sync_all()?;}
            None=>{let mut file=blackchpok_exclusive(&stage)?;blackchpok_write_bytes(&mut file,&bytes)?;file.sync_all()?;}
        }
        if blackchpok_history_read(&stage)?.as_deref()!=Some(bytes.as_slice())
            ||blackchpok_history_read(&path)?.is_some(){
            return Err(blackchpok_denied("History publication changed"));
        }
        // Same cooperative private profile and writer lease as the queue.
        // The destination was checked absent; no independent writer is allowed.
        blackchpok_publish_replace(&stage,&path)?;
        if blackchpok_history_read(&path)?.as_deref()!=Some(bytes.as_slice()){
            return Err(blackchpok_invalid("History publication mismatch"));
        }
        OpenOptions::new().write(true).open(&path)?.sync_all()?;
        blackchpok_sync_directory(&self.root)
    }

    /// Repair only derived history from the committed queue, under its
    /// existing writer lease. Check interrupted stages in this workspace
    /// and the newest accepted turn (which may have no stage after a
    /// crash between settlement and archive creation). Do not bulk
    /// backfill older unstaged history or retry any accepted task.
    pub(crate) fn blackchpok_recover_history(&self,workspace:&str)->io::Result<()>{
        if workspace.is_empty()||self.fault||self.state.paused
            ||self.blackchpok_active_tasks().iter().any(|t|t.recovery_required||t.status==BlackChpokTaskStatus::Active)
            ||!self.blackchpok_matches_disk()?{
            return Err(blackchpok_denied("History recovery requires a committed idle queue"));
        }
        let mut latest:Option<BlackChpokTicket>=None;
        let mut observe=|task:&BlackChpokTask|->io::Result<()>{
            if task.spec.workspace!=workspace||!blackchpok_history_eligible(task){return Ok(());}
            let ticket=task.blackchpok_ticket();
            let stage=self.blackchpok_history_path(task.attempt).with_extension("v1.staged");
            if blackchpok_plain_file(&stage)?{self.blackchpok_archive_accepted(&ticket)?;}
            if latest.as_ref().is_none_or(|old|ticket.attempt>old.attempt){latest=Some(ticket);}
            Ok(())
        };
        self.blackchpok_visit_pages(|_,_,_,_,_|true,|_,_,pin,route|{
            let (page,_)=blackchpok_read_routed_page(&self.root,pin,route,self.state.generation)?;
            for task in &page.tasks{observe(task)?;}
            Ok(())
        })?;
        for task in self.blackchpok_active_tasks(){observe(task)?;}
        if let Some(ticket)=latest{self.blackchpok_archive_accepted(&ticket)?;}
        Ok(())
    }

    /// Read one scoped committed segment directly. The queue remains the
    /// authority; old unstaged tasks may fall back to its exact original.
    /// Any stage, conflicting segment or storage fault excludes optional recall.
    pub(crate) fn blackchpok_read_history(&self,ticket:&BlackChpokTicket)->io::Result<(String,String)>{
        if self.fault||!self.blackchpok_matches_disk()?{return Err(blackchpok_denied("History revision changed"));}
        let task=self.blackchpok_read_ticket_payload(ticket)?;
        self.blackchpok_read_history_record(&task)
    }

    fn blackchpok_read_history_record(&self,task:&BlackChpokTask)->io::Result<(String,String)>{
        if !blackchpok_history_eligible(task){return Err(blackchpok_denied("Unaccepted history"));}
        let path=self.blackchpok_history_path(task.attempt);
        if blackchpok_plain_file(&path.with_extension("v1.staged"))?{
            return Err(blackchpok_denied("History stage requires review"));
        }
        let Some(bytes)=blackchpok_history_read(&path)? else{
            return Ok((task.spec.goal.clone(),task.result.clone()));
        };
        if bytes!=blackchpok_history_bytes(task)?{
            return Err(blackchpok_denied("History segment differs from committed turn"));
        }
        // Exact equality above binds format, generation, scope and payload.
        // Parse only the verified segment, never arbitrary directory entries.
        let mut r=BlackChpokQueueReader(&bytes[BLACKCHPOK_HISTORY_MAGIC.len()..bytes.len()-8]);
        let _attempt=r.blackchpok_num()?;
        let _id=r.blackchpok_text()?;
        let _chat=r.blackchpok_text()?;
        let _workspace=r.blackchpok_text()?;
        let goal=r.blackchpok_text()?;
        let result=r.blackchpok_text()?;
        if !r.0.is_empty(){return Err(blackchpok_invalid("Trailing history data"));}
        Ok((goal,result))
    }
    // Optional recall only. Validate each distinct frozen page once per
    // bounded visit, never cache authority across calls or mutate the queue.
    // Deliver one record at a time; the caller can retain bounded excerpts.
    pub(crate) fn blackchpok_visit_history(&self,tickets:&[BlackChpokTicket],
        mut visit:impl FnMut(usize,io::Result<(String,String)>))->io::Result<()>{
        if tickets.len()>64||self.fault||!self.blackchpok_matches_disk()?{
            return Err(blackchpok_denied("History visit fenced"));
        }
        let mut pages=std::collections::BTreeMap::<usize,Vec<(usize,BlackChpokIndexedArchiveRow)>>::new();
        for (ordinal,ticket) in tickets.iter().enumerate(){
            match self.blackchpok_active_ticket(ticket){
                Ok(Some(_))=>visit(ordinal,self.blackchpok_read_history(ticket)),
                Ok(None)=>match self.blackchpok_archive_ticket(ticket){
                    Ok(index)=>pages.entry(index.page).or_default().push((ordinal,index)),
                    Err(e)=>visit(ordinal,Err(e)),
                },
                Err(e)=>visit(ordinal,Err(e)),
            }
        }
        for (number,rows) in pages{
            match self.blackchpok_read_frozen_page(number){
                Ok((page,pins))=>{
                    for (ordinal,index) in rows{
                        let result=(||{
                            let full=Self::blackchpok_exact_archive_ticket(&tickets[ordinal],&index,&page)?;
                            if let Some(pin)=pins.get(&full.spec.id){
                                let restored=blackchpok_load_checkpoint(&self.root,full,pin)?;
                                self.blackchpok_read_history_record(&restored)
                            }else{self.blackchpok_read_history_record(full)}
                        })();
                        visit(ordinal,result);
                    }
                }
                Err(e)=>{
                    for (ordinal,_) in rows{
                        visit(ordinal,Err(io::Error::new(e.kind(),"Archived page unavailable")));
                    }
                }
            }
        }
        if !self.blackchpok_matches_disk()?{return Err(blackchpok_denied("History revision changed"));}
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn blackchpok_check_history(&self,ticket:&BlackChpokTicket)->io::Result<()>{
        self.blackchpok_read_history(ticket).map(|_|())
    }
    pub fn blackchpok_storage_fault(&self) -> bool { self.fault }
    pub fn blackchpok_paused(&self) -> bool { self.fault || self.state.paused }

    // Runtime mutations clone only the active state. Mutable identities
    // use local ordinals; archive ordinals exist only in disk/UI readers.
    fn blackchpok_mutable_state(&self)->BlackChpokQueueState{self.state.clone()}
    fn blackchpok_mutable_index(&self,index:usize)->io::Result<usize>{
        if index>=self.state.tasks.len(){return Err(blackchpok_denied("Mutable task missing"));}
        Ok(index)
    }
    fn blackchpok_commit_mutable(&mut self, mut next: BlackChpokQueueState) -> io::Result<()> {
        if self.fault { return Err(blackchpok_denied("Queue storage fenced")); }
        if self.segmented{return self.blackchpok_commit_segmented(next,self.cold.clone());}
        next.generation = self.state.generation.checked_add(1).ok_or_else(|| blackchpok_invalid("Queue generation"))?;
        if let Err(e)=self.blackchpok_restore_cold_into(&mut next){self.fault=true;return Err(e);}
        let bytes=if self.disk.is_none_or(|pin|pin.compact){
            blackchpok_encode(&next)?
        }else{blackchpok_encode_mode(&next,false)?};
        for task in &mut next.tasks{
            if self.cold.contains_key(&task.spec.id){task.result=String::new();}
        }
        self.blackchpok_publish_state(next,bytes)
    }

    fn blackchpok_commit_segmented(&mut self,mut next:BlackChpokQueueState,mut cold:BlackChpokColdCatalog)->io::Result<()>{
        if self.fault||!self.segmented{return Err(blackchpok_denied("Segmented queue fenced"));}
        let prefix=self.archived_count;
        let old=self.blackchpok_active_tasks();
        if next.tasks.len()<old.len()||old.iter().zip(&next.tasks).any(|(a,b)|a.spec!=b.spec){
            return Err(blackchpok_denied("Committed task spec mutation"));
        }
        // Existing external checkpoints in the mutable suffix are immutable.
        let mut matched=0;
        for (i,task) in old.iter().enumerate(){
            if let Some(pin)=self.cold.get(&task.spec.id){
                if next.tasks.get(i)!=Some(task)||cold.get(&task.spec.id)!=Some(pin){
                    return Err(blackchpok_denied("Cold task mutation"));
                }
                matched+=1;
            }
        }
        if matched!=self.cold.len(){return Err(blackchpok_denied("Cold task missing"));}
        next.generation=self.state.generation.checked_add(1).ok_or_else(||blackchpok_invalid("Queue generation"))?;
        if !self.blackchpok_is_paged(){
            let bytes=blackchpok_encode_segmented(&next,&cold)?;
            self.blackchpok_publish_state(next,bytes)?;
            self.cold=cold;
            return Ok(());
        }
        let mut pages=self.pages.clone();
        let mut tree=self.tree.clone();
        let mut indexed=self.indexed.clone();
        let page_number=self.blackchpok_archive_page_count()?;
        if let Some(pages)=&pages{
            if blackchpok_page_prefix(pages)?!=prefix{return Err(blackchpok_denied("Archive directory mismatch"));}
        }
        prefix.checked_add(next.tasks.len()).ok_or_else(||blackchpok_invalid("Queue row overflow"))?;
        // Validate only the mutable graph. External edges must resolve to
        // an earlier exact committed archive identity in the same scope.
        blackchpok_validate_mode(&next,true,BLACKCHPOK_MAX_TASKS+BLACKCHPOK_METADATA_PAGE_ROWS)?;
        blackchpok_validate_catalog(&next,&cold)?;
        let local=blackchpok_identity_index(&next)?;
        for (i,t) in next.tasks.iter().enumerate(){
            if t.archived_journal.is_some(){return Err(blackchpok_denied("Projected mutable task"));}
            if i<old.len(){
                let prior=&old[i];
                if t.attempt!=prior.attempt&&!(prior.status==BlackChpokTaskStatus::Pending
                    &&t.status==BlackChpokTaskStatus::Active&&t.attempt==next.generation){
                    return Err(blackchpok_denied("Unexpected dispatch generation"));
                }
            }else{
                if t.attempt!=0||self.blackchpok_task_exists(&t.spec.id)?{
                    return Err(blackchpok_denied("New task identity or attempt"));
                }
                if self.blackchpok_scope_conflict(&t.spec.chat_id,&t.spec.workspace){
                    return Err(blackchpok_invalid("Conflicting persisted workspace"));
                }
            }
            for dep in &t.spec.dependencies{
                if let Some(&j)=local.get(dep){
                    let prior=&next.tasks[j];
                    if j>=i||prior.spec.chat_id!=t.spec.chat_id||prior.spec.workspace!=t.spec.workspace{
                        return Err(blackchpok_invalid("Invalid mutable prerequisite"));
                    }
                }else{
                    self.blackchpok_archive_dependency(dep,&t.spec.chat_id,&t.spec.workspace)?;
                }
            }
        }
        blackchpok_metadata_cost(&next.tasks)?;
        // Select a dependency-closed subsequence of the mutable tail.
        // No per-commit copy or set of the entire immutable prefix.
        let mut available=HashSet::with_capacity(BLACKCHPOK_METADATA_PAGE_ROWS);
        let mut selected=Vec::new();
        for i in 0..next.tasks.len().saturating_sub(BLACKCHPOK_HOT_TAIL){
            let t=&next.tasks[i];
            if blackchpok_page_eligible(t)&&t.spec.dependencies.iter().all(|d|
                available.contains(d.as_str())||!local.contains_key(d)){
                available.insert(t.spec.id.as_str());
                selected.push(i);
                if selected.len()==BLACKCHPOK_METADATA_PAGE_ROWS{break;}
            }
        }
        drop(available);
        let mut frozen=Vec::new();
        let mut route=None;
        if selected.len()==BLACKCHPOK_METADATA_PAGE_ROWS
            &&pages.as_ref().is_none_or(|p|p.len()<BLACKCHPOK_METADATA_MAX_PAGES){
            if !self.blackchpok_matches_disk()?{self.fault=true;return Err(blackchpok_denied("Queue revision changed"));}
            let mut count=selected.len();
            let (page,pins)=loop{
                let rows=selected[..count].iter().map(|&i|next.tasks[i].clone()).collect::<Vec<_>>();
                let pins=rows.iter().filter_map(|t|cold.get(&t.spec.id).map(|p|(t.spec.id.clone(),p.clone()))).collect();
                let page=BlackChpokQueueState{generation:rows.iter().map(|t|t.attempt).max().unwrap(),paused:false,tasks:rows};
                if blackchpok_encode_segmented_external(&page,&pins,true).is_ok(){break (page,pins);}
                if count==1{return Err(blackchpok_invalid("Metadata row too large"));}
                count/=2;
            };
            let pin=blackchpok_publish_metadata_page(&self.root,&page,&pins,0,count)?;
            let (read,read_pins)=blackchpok_read_metadata_page(&self.root,&pin,next.generation)?;
            if read.tasks!=page.tasks||read_pins!=pins{return Err(blackchpok_denied("Metadata publication mismatch"));}
            blackchpok_verify_catalog_files(&self.root,&read,&read_pins)?;
            let exact_route=blackchpok_archive_route(&self.root,&pin,&read)?;
            if let Some(tree)=&mut tree{
                if let Some(index)=&mut indexed{
                    *index=Some(blackchpok_key_append(&self.root,index.as_ref(),page_number,prefix,&read.tasks)?);
                }
                blackchpok_tree_append(&self.root,tree,&pin,&exact_route)?;
            }else{
                pages.as_mut().ok_or_else(||blackchpok_denied("Missing archive directory"))?.push(pin);
                route=Some(exact_route);
            }
            // Move only selected rows; relative order of the remaining
            // active work and all previously committed pages is unchanged.
            let chosen:HashSet<usize>=selected[..count].iter().copied().collect();
            let mut remaining=Vec::with_capacity(next.tasks.len()-count);
            for (i,t) in std::mem::take(&mut next.tasks).into_iter().enumerate(){
                if chosen.contains(&i){frozen.push(t);}else{remaining.push(t);}
            }
            if frozen!=read.tasks{return Err(blackchpok_denied("Archive selection changed"));}
            for id in read_pins.keys(){cold.remove(id);}
            next.tasks=remaining;
        }
        blackchpok_metadata_cost(&next.tasks)?;
        let bytes=if let Some(tree)=&tree{
            blackchpok_encode_indexed_tail(&next,&cold,tree,indexed.as_ref())?
        }else{
            blackchpok_encode_paged_tail(&next,&cold,pages.as_deref().ok_or_else(||blackchpok_denied("Missing archive directory"))?)?
        };
        // Prepare only local mutable ordinals before I/O; frozen IDs
        // remain on disk. Publish before changing the active state.
        let next_prefix=prefix+frozen.len();
        let mut replacement=BlackChpokIdentityIndex::with_capacity(next.tasks.len());
        for (offset,t) in next.tasks.iter().enumerate(){
            if replacement.insert(t.spec.id.clone(),offset).is_some(){
                return Err(blackchpok_invalid("Duplicate mutable identity"));
            }
        }
        let revision=self.blackchpok_persist_revision(&bytes)?;
        self.state=next;
        self.identities=replacement;
        self.archived_count=next_prefix;
        // The exact page is now committed. Drop every archived task
        // allocation; the queue holds only page pins and routing hints.
        drop(frozen);
        self.pages=pages;
        self.tree=tree;
        self.indexed=indexed;
        if let Some(route)=route{self.archive_routes.push(route);}
        self.disk=Some(revision);
        self.cold=cold;
        Ok(())
    }

    fn blackchpok_publish_state(&mut self,next:BlackChpokQueueState,bytes:Vec<u8>)->io::Result<()>{
        if self.archived_count!=0{return Err(blackchpok_denied("Archived state requires paged publication"));}
        let count=self.state.tasks.len();
        if next.tasks.len()<count||self.state.tasks.iter().zip(&next.tasks).any(|(a,b)|a.spec.id!=b.spec.id){
            return Err(blackchpok_denied("Committed task identity mutation"));
        }
        let mut added=BlackChpokIdentityIndex::new();
        for (i,task) in next.tasks.iter().enumerate().skip(count){
            if self.identities.contains_key(&task.spec.id)||added.insert(task.spec.id.clone(),i).is_some(){
                return Err(blackchpok_invalid("Duplicate task identity"));
            }
        }
        let revision=self.blackchpok_persist_revision(&bytes)?;
        self.disk=Some(revision);
        self.state=next;
        self.identities.extend(added);
        Ok(())
    }
    fn blackchpok_persist_revision(&mut self,bytes:&[u8])->io::Result<BlackChpokDiskRevision>{
        let revision=BlackChpokDiskRevision::blackchpok_from_bytes(bytes)?;
        let path = self.root.join(BLACKCHPOK_SNAPSHOT);
        let stage = self.root.join(BLACKCHPOK_STAGED);
        let result = (|| -> io::Result<()> {
            if !self.blackchpok_matches_disk()? { return Err(blackchpok_denied("Queue revision changed")); }
            let mut file = blackchpok_exclusive(&stage)?;
            blackchpok_write_bytes(&mut file,bytes)?; file.sync_all()?; drop(file);
            // Existing destination must still be our exact revision.
            if !self.blackchpok_matches_disk()? { return Err(blackchpok_denied("Queue revision changed")); }
            blackchpok_publish_replace(&stage, &path)?;
            // A read-back is necessary even if rename returned success.
            if blackchpok_read_snapshot(&path)?.as_deref() != Some(bytes) {
                return Err(blackchpok_invalid("Queue publication mismatch"));
            }
            OpenOptions::new().write(true).open(&path)?.sync_all()?;
            blackchpok_sync_directory(&self.root)?;
            Ok(())
        })();
        if let Err(e) = result { self.fault = true; return Err(e); }
        Ok(revision)
    }

    pub fn blackchpok_enqueue(&mut self, spec: BlackChpokNewTask) -> io::Result<()> {
        if !blackchpok_valid_spec(&spec) || self.blackchpok_task_exists(&spec.id)? {
            return Err(blackchpok_invalid("Invalid or duplicate task"));
        }
        // New tasks can depend only on existing same-chat, same-workspace tasks.
        // This creates a DAG without deleting or rewriting historical IDs.
        for d in &spec.dependencies{
            if let Some(&i)=self.identities.get(d){
                let t=self.state.tasks.get(i).ok_or_else(||blackchpok_invalid("Invalid prerequisite"))?;
                if t.spec.chat_id!=spec.chat_id||t.spec.workspace!=spec.workspace{return Err(blackchpok_invalid("Invalid prerequisite"));}
            }else{self.blackchpok_archive_dependency(d,&spec.chat_id,&spec.workspace)?;}
        }
        let mut next = self.blackchpok_mutable_state();
        next.tasks.push(BlackChpokTask { spec, status: BlackChpokTaskStatus::Pending, recovery_required: false,
            attempt: 0, result: String::new(), journal: None,archived_journal:None });
        self.blackchpok_commit_mutable(next)
    }

    pub fn blackchpok_set_paused(&mut self, paused: bool) -> io::Result<()> {
        if self.fault { return Err(blackchpok_denied("Queue storage fenced")); }
        if self.state.paused==paused { return Ok(()); }
        let mut next = self.blackchpok_mutable_state(); next.paused = paused; self.blackchpok_commit_mutable(next)
    }

    // Schedule only the mutable tail. Archived dependency status and
    // scope come from the exact committed disk index/page, never RAM rows.
    fn blackchpok_ready_paged(&self,chat:&str)->io::Result<Option<usize>>{
        if self.state.paused||self.fault{return Ok(None);}
        let tail=self.blackchpok_active_tasks();
        if tail.iter().any(|t|t.recovery_required||t.status==BlackChpokTaskStatus::Active){return Ok(None);}
        let mut first_agent=None;
        for (offset,t) in tail.iter().enumerate(){
            if t.spec.chat_id!=chat||t.status!=BlackChpokTaskStatus::Pending{continue;}
            if self.blackchpok_dependencies_ready(t,false)?{
                let i=offset;
                if t.spec.from_user{return Ok(Some(i));}
                if first_agent.is_none(){first_agent=Some(i);}
            }
        }
        Ok(first_agent)
    }

    // Shared scheduling decision; no reservation, journal or storage write.
    // Archive payloads are still revalidated by the durable reserve path.
    fn blackchpok_ready_index(&mut self,chat:&str,workspace:&str)->io::Result<Option<usize>>{
        if chat.trim().is_empty() || workspace.trim().is_empty() { return Err(blackchpok_denied("Missing task scope")); }
        if self.blackchpok_scope_conflict(chat,workspace) {
            return Err(blackchpok_denied("Queue workspace mismatch"));
        }
        let index=if self.blackchpok_is_paged(){
            match self.blackchpok_ready_paged(chat){
                Ok(index)=>index,
                Err(e)=>{self.fault=true;return Err(e);}
            }
        }else{
            let dependencies:Vec<Vec<&str>>=self.state.tasks.iter().map(|t|t.spec.dependencies.iter().map(String::as_str).collect()).collect();
            let views:Vec<_>=self.state.tasks.iter().zip(&dependencies).map(|(t,deps)|BlackChpokQueueTask{
                id:&t.spec.id,chat_id:&t.spec.chat_id,status:t.status,from_user:t.spec.from_user,
                recovery_required:t.recovery_required,dependencies:deps,
            }).collect();
            let gate=BlackChpokQueueGate{paused:self.state.paused,storage_fault:self.fault,
                recovery_blocked:self.blackchpok_active_tasks().iter().any(|t|t.recovery_required),running:false};
            blackchpok_next_ready(&views,chat,gate).map_err(blackchpok_invalid)?
        };
        Ok(index)
    }
    pub(crate) fn blackchpok_dispatch_ready(&mut self,chat:&str,workspace:&str)->io::Result<bool>{
        self.blackchpok_ready_index(chat,workspace).map(|index|index.is_some())
    }

    /// Returns a dispatch ticket only after durable reservation. The caller
    /// must independently authorize effects via Guardian and operation journal.
    pub fn blackchpok_reserve(&mut self, chat: &str, workspace: &str) -> io::Result<Option<BlackChpokTicket>> {
        let Some(index)=self.blackchpok_ready_index(chat,workspace)? else{return Ok(None);};
        if let Err(e)=self.blackchpok_verify_archived_dependencies(&self.state.tasks[index]){
            self.fault=true;
            return Err(e);
        }
        let mut next = self.blackchpok_mutable_state();
        let t = &mut next.tasks[self.blackchpok_mutable_index(index)?];
        t.status = BlackChpokTaskStatus::Active;
        t.attempt = self.state.generation.checked_add(1).ok_or_else(|| blackchpok_invalid("Queue generation"))?;
        t.result.clear();
        t.journal = Some(Vec::new());
        let ticket = t.blackchpok_ticket();
        self.blackchpok_commit_mutable(next)?;
        Ok(Some(ticket))
    }

    fn blackchpok_ticket_index(&self, ticket: &BlackChpokTicket) -> io::Result<usize> {
        self.blackchpok_active_ticket(ticket)?.ok_or_else(||blackchpok_denied("Stale, foreign or frozen dispatch ticket"))
    }

    /// Internal trusted host evidence storage, never a model argument.
    pub(crate) fn blackchpok_evidence_root(&self) -> &Path { &self.root }

    pub(crate) fn blackchpok_edit_receipt(&self, ticket: &BlackChpokTicket, id: BlackChpokOperationId)
        -> io::Result<BlackChpokOperationReceipt>
    {
        let rows=self.blackchpok_read_display_receipts(ticket)?;
        rows.into_iter().find(|r|r.id==id).ok_or_else(||blackchpok_denied("Operation evidence unavailable"))
    }

    /// Read-only dispatch must still be bound to the exact live ticket and
    /// current persisted revision. No authority is recovered from model text.
    pub(crate) fn blackchpok_authorize_read_scope(&self, ticket: &BlackChpokTicket, workspace: &str) -> io::Result<()> {
        let i = self.blackchpok_ticket_index(ticket)?;
        if self.blackchpok_paused() || ticket.workspace != workspace
            || self.state.tasks[i].status != BlackChpokTaskStatus::Active
            || self.state.tasks[i].recovery_required
            || self.blackchpok_active_tasks().iter().any(|t| t.recovery_required)
            || !self.blackchpok_matches_disk()?
        {
            return Err(blackchpok_denied("Read dispatch fenced"));
        }
        self.blackchpok_verify_archived_dependencies(&self.state.tasks[i])?;
        Ok(())
    }

    /// Persist intent BEFORE a side effect. Duplicate IDs, unresolved prior
    /// operations, stale tickets, and a missing legacy journal grant no claim.
    /// The trusted host must bind the blackchpok_opaque IDs to an approved exact call.
    pub fn blackchpok_begin_operation(&mut self, ticket: &BlackChpokTicket, id: BlackChpokOperationId,
                           binding: BlackChpokOperationId) -> io::Result<BlackChpokOperationClaim> {
        self.blackchpok_begin_bound_operation(ticket,id,binding,None)
    }
    pub(crate) fn blackchpok_begin_edit_operation(&mut self,ticket:&BlackChpokTicket,id:BlackChpokOperationId,
        binding:BlackChpokOperationId,digest:[u8;32])->io::Result<BlackChpokOperationClaim>{
        if digest==[0;32]{return Err(blackchpok_invalid("Missing edit digest"));}
        self.blackchpok_begin_bound_operation(ticket,id,binding,Some(digest))
    }
    fn blackchpok_begin_bound_operation(&mut self,ticket:&BlackChpokTicket,id:BlackChpokOperationId,
        binding:BlackChpokOperationId,evidence_sha256:Option<[u8;32]>)->io::Result<BlackChpokOperationClaim>{
        if !blackchpok_opaque(&id) || !blackchpok_opaque(&binding) { return Err(blackchpok_invalid("Invalid operation identity")); }
        let i = self.blackchpok_ticket_index(ticket)?;
        let task = &self.state.tasks[i];
        if self.blackchpok_paused() || task.status != BlackChpokTaskStatus::Active || task.recovery_required
            || self.blackchpok_active_tasks().iter().any(|t|t.recovery_required) {
            return Err(blackchpok_denied("Operation dispatch fenced"));
        }
        let journal = task.blackchpok_receipts().ok_or_else(|| blackchpok_denied("Operation journal unavailable"))?;
        if journal.len() >= BLACKCHPOK_MAX_OPERATIONS || journal.iter().any(|r| r.id == id)
            || !task.blackchpok_journal_summary().unwrap().blackchpok_resolved() {
            return Err(blackchpok_denied("Duplicate, unresolved or full operation journal"));
        }
        if let Err(e)=self.blackchpok_verify_archived_dependencies(task){
            self.fault=true;
            return Err(e);
        }
        let mut next = self.blackchpok_mutable_state();
        next.tasks[self.blackchpok_mutable_index(i)?].journal.as_mut().unwrap().push(BlackChpokOperationReceipt {
            id, binding, state: BlackChpokOperationState::Pending, evidence: None, evidence_sha256,
        });
        self.blackchpok_commit_mutable(next)?;
        Ok(BlackChpokOperationClaim { ticket: ticket.clone(), id, binding })
    }

    /// Record an executor-observed outcome once, for the original live claim.
    /// A timeout or unknown side effect is Uncertain, never NoEffect.
    pub fn blackchpok_finish_operation(&mut self, claim: BlackChpokOperationClaim, outcome: BlackChpokOperationOutcome) -> io::Result<()> {
        let i = self.blackchpok_ticket_index(&claim.ticket)?;
        if self.state.tasks[i].status != BlackChpokTaskStatus::Active { return Err(blackchpok_denied("Operation no longer active")); }
        self.blackchpok_record_outcome(i, claim.id, claim.binding, outcome, false)
    }

    /// Recovery-only reconciliation by the trusted host after independent
    /// current-state verification and worker termination. No model may
    /// manufacture evidence or directly invoke this interface.
    pub fn blackchpok_reconcile_operation(&mut self, ticket: &BlackChpokTicket, id: BlackChpokOperationId,
                               binding: BlackChpokOperationId, outcome: BlackChpokOperationOutcome) -> io::Result<()> {
        let i = self.blackchpok_ticket_index(ticket)?;
        if !self.state.tasks[i].recovery_required || outcome == BlackChpokOperationOutcome::Uncertain {
            return Err(blackchpok_denied("Verified recovery required"));
        }
        self.blackchpok_record_outcome(i, id, binding, outcome, true)
    }

    fn blackchpok_record_outcome(&mut self, i: usize, id: BlackChpokOperationId, binding: BlackChpokOperationId,
                      outcome: BlackChpokOperationOutcome, recovering: bool) -> io::Result<()> {
        let mut next = self.blackchpok_mutable_state();
        let task = &mut next.tasks[self.blackchpok_mutable_index(i)?];
        let journal = task.journal.as_mut().ok_or_else(|| blackchpok_denied("Operation journal unavailable"))?;
        let receipt = journal.iter_mut().find(|r| r.id == id && r.binding == binding)
            .ok_or_else(|| blackchpok_denied("Operation binding mismatch"))?;
        if receipt.state != BlackChpokOperationState::Pending
            && !(recovering && receipt.state == BlackChpokOperationState::Uncertain) {
            return Err(blackchpok_denied("Operation already resolved"));
        }
        let (state, evidence) = match outcome {
            BlackChpokOperationOutcome::ConfirmedEffect(id) if blackchpok_opaque(&id) => (BlackChpokOperationState::ConfirmedEffect, Some(id)),
            BlackChpokOperationOutcome::ConfirmedNoEffect(id) if blackchpok_opaque(&id) => (BlackChpokOperationState::ConfirmedNoEffect, Some(id)),
            BlackChpokOperationOutcome::Uncertain => (BlackChpokOperationState::Uncertain, None),
            _ => return Err(blackchpok_invalid("Invalid operation evidence")),
        };
        if receipt.evidence_sha256.is_some()&&state==BlackChpokOperationState::ConfirmedEffect&&evidence!=Some(id){
            return Err(blackchpok_denied("Edit evidence identity mismatch"));
        }
        receipt.state = state;
        receipt.evidence = evidence;
        if state == BlackChpokOperationState::Uncertain {
            task.status = BlackChpokTaskStatus::Paused;
            task.recovery_required = true;
        }
        self.blackchpok_commit_mutable(next)
    }

    /// Uncertain worker termination: no automatic replay or new dispatch.
    pub fn blackchpok_interrupt(&mut self, ticket: &BlackChpokTicket) -> io::Result<()> {
        let i = self.blackchpok_ticket_index(ticket)?;
        if self.state.tasks[i].status != BlackChpokTaskStatus::Active { return Err(blackchpok_denied("BlackChpokTask not active")); }
        let mut next = self.blackchpok_mutable_state();
        next.tasks[self.blackchpok_mutable_index(i)?].status = BlackChpokTaskStatus::Paused; next.tasks[self.blackchpok_mutable_index(i)?].recovery_required = true;
        self.blackchpok_commit_mutable(next)
    }

    /// Trusted caller must verify the exact operation journal AND outcome.
    /// A model reply, timeout, or process exit alone is not such evidence.
    /// NoEffects is the only outcome permitting retry after uncertain work.
    /// Plan proposals never grant authority. Construct an ordered DAG
    /// from the exact active user task, without changing queue state.
    pub(crate) fn blackchpok_plan_specs(&self,ticket:&BlackChpokTicket,goals:&[String])->io::Result<Vec<BlackChpokNewTask>>{
        let index=self.blackchpok_ticket_index(ticket)?;
        let parent=&self.state.tasks[index];
        if self.fault||self.state.paused||self.blackchpok_active_tasks().iter().any(|t|t.recovery_required)
            ||parent.status!=BlackChpokTaskStatus::Active||!parent.spec.from_user
            ||parent.blackchpok_receipts().is_none_or(|rows|!rows.is_empty())
            ||!(1..=8).contains(&goals.len())||self.state.tasks.len().saturating_add(goals.len())>BLACKCHPOK_MAX_TASKS{
            return Err(blackchpok_denied("Plan scope or capacity"));
        }
        let mut specs=Vec::with_capacity(goals.len());
        let mut seen=HashSet::new();
        for (i,goal) in goals.iter().enumerate(){
            if goal.trim()!=goal||goal.is_empty()||goal.len()>2048||goal.chars().any(char::is_control)
                ||!seen.insert(goal.as_str())||self.blackchpok_goal_exists(&ticket.chat_id,&ticket.workspace,goal)?{
                return Err(blackchpok_invalid("Duplicate or invalid plan goal"));
            }
            let id=format!("blackchpok_plan_{}_{}",ticket.attempt,i+1);
            if self.blackchpok_task_exists(&id)?{return Err(blackchpok_invalid("Plan identity collision"));}
            let dependencies=if let Some(previous)=specs.last(){
                let previous:&BlackChpokNewTask=previous;
                vec![ticket.id.clone(),previous.id.clone()]
            }else{vec![ticket.id.clone()]};
            specs.push(BlackChpokNewTask{id,chat_id:ticket.chat_id.clone(),workspace:ticket.workspace.clone(),
                goal:goal.clone(),from_user:false,dependencies});
        }
        Ok(specs)
    }

    /// Publish the accepted plan and all its child tasks together, or
    /// publish none. Revalidate at approval, including intervening hot
    /// goals. A separate enqueue/settle sequence could leave partial plans.
    pub(crate) fn blackchpok_settle_plan(&mut self,ticket:&BlackChpokTicket,result:String,goals:&[String])->io::Result<()>{
        let specs=self.blackchpok_plan_specs(ticket,goals)?;
        let index=self.blackchpok_ticket_index(ticket)?;
        let mut next=self.blackchpok_mutable_state();
        next.tasks[self.blackchpok_mutable_index(index)?].status=BlackChpokTaskStatus::Done;
        next.tasks[self.blackchpok_mutable_index(index)?].result=result;
        for spec in specs{
            next.tasks.push(BlackChpokTask{spec,status:BlackChpokTaskStatus::Pending,recovery_required:false,
                attempt:0,result:String::new(),journal:None,archived_journal:None});
        }
        self.blackchpok_commit_mutable(next)
    }

    pub fn blackchpok_settle_verified(&mut self, ticket: &BlackChpokTicket, outcome: BlackChpokVerifiedOutcome, result: String) -> io::Result<()> {
        let i = self.blackchpok_ticket_index(ticket)?;
        let current = &self.state.tasks[i];
        if current.status != BlackChpokTaskStatus::Active && !current.recovery_required {
            return Err(blackchpok_denied("BlackChpokTask not active or recovering"));
        }
        let summary = current.blackchpok_journal_summary().ok_or_else(|| blackchpok_denied("Operation journal unavailable"))?;
        if !summary.blackchpok_resolved() || (outcome == BlackChpokVerifiedOutcome::NoEffects && summary.confirmed_effect != 0) {
            return Err(blackchpok_denied("Operation evidence blocks settlement"));
        }
        let mut next = self.blackchpok_mutable_state();
        let task = &mut next.tasks[self.blackchpok_mutable_index(i)?];
        task.status = match outcome {
            BlackChpokVerifiedOutcome::Completed => BlackChpokTaskStatus::Done,
            BlackChpokVerifiedOutcome::FailedSettled => BlackChpokTaskStatus::Failed,
            BlackChpokVerifiedOutcome::NoEffects => BlackChpokTaskStatus::Pending,
        };
        task.recovery_required = false; task.result = result;
        self.blackchpok_commit_mutable(next)
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    static BLACKCHPOK_SEQ: AtomicU64 = AtomicU64::new(0);
    struct BlackChpokTemp(PathBuf);
    impl BlackChpokTemp {
        fn blackchpok_new() -> Self {
            let root = std::env::temp_dir().join(format!("chpok-native-queue-{}-{}-{}",
                std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                    .unwrap().as_nanos(), BLACKCHPOK_SEQ.fetch_add(1, Ordering::Relaxed)));
            fs::create_dir(&root).unwrap(); Self(root)
        }
    }
    impl Drop for BlackChpokTemp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
    fn blackchpok_test_row(q:&BlackChpokNativeQueue,ordinal:usize)->BlackChpokTask{
        let page=(q.blackchpok_task_count()-1-ordinal)/32;
        let row=(q.blackchpok_task_count()-1-ordinal)%32;
        q.blackchpok_display_page(page).unwrap().remove(row).task
    }
    fn blackchpok_test_ordinal(q:&BlackChpokNativeQueue,id:&str)->Option<usize>{
        if let Some(&i)=q.identities.get(id){return Some(q.archived_count+i);}
        let index=q.blackchpok_disk_archive_identity(id).unwrap()?;
        Some(q.pages.as_ref().unwrap()[..index.page].iter().map(|p|p.rows).sum::<usize>()+index.row)
    }
    fn blackchpok_spec(id: &str, user: bool, deps: &[&str]) -> BlackChpokNewTask {
        BlackChpokNewTask { id: id.into(), chat_id: "chat".into(), workspace: "trusted-root".into(),
            goal: "Перевірити код".into(), from_user: user,
            dependencies: deps.iter().map(|s| (*s).to_string()).collect() }
    }

    #[test]
    fn blackchpok_history_segments_preserve_exact_accepted_turns(){
        let tmp=BlackChpokTemp::blackchpok_new();
        let mut queue=BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        queue.blackchpok_enqueue(blackchpok_spec("first",true,&[])).unwrap();
        let ticket=queue.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        assert!(queue.blackchpok_archive_accepted(&ticket).is_err());
        queue.blackchpok_settle_verified(&ticket,BlackChpokVerifiedOutcome::Completed,"Прийнятий результат".into()).unwrap();
        let path=queue.blackchpok_history_path(ticket.attempt);
        let stage=path.with_extension("v1.staged");
        let before=fs::read(tmp.0.join(BLACKCHPOK_SNAPSHOT)).unwrap();
        let bytes=blackchpok_history_bytes(&queue.blackchpok_tasks()[0]).unwrap();
        // An interrupted complete segment can be published only when
        // identical to the committed turn. No queue rewrite on archive.
        fs::write(&stage,&bytes).unwrap();
        queue.blackchpok_archive_accepted(&ticket).unwrap();
        assert!(!stage.exists());
        assert_eq!(fs::read(&path).unwrap(),bytes);
        assert_eq!(fs::read(tmp.0.join(BLACKCHPOK_SNAPSHOT)).unwrap(),before);
        queue.blackchpok_archive_accepted(&ticket).unwrap();
        drop(queue);
        let queue=BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        queue.blackchpok_check_history(&ticket).unwrap();
        assert_eq!(queue.blackchpok_read_history(&ticket).unwrap(),("Перевірити код".into(),"Прийнятий результат".into()));
        fs::write(&stage,b"unfinished stage").unwrap();
        assert!(queue.blackchpok_read_history(&ticket).is_err());
        assert_eq!(fs::read(&stage).unwrap(),b"unfinished stage");
        fs::remove_file(&stage).unwrap();
        let mut foreign=ticket.clone();foreign.chat_id="foreign".into();
        assert!(queue.blackchpok_check_history(&foreign).is_err());
        fs::write(&path,b"corrupted segment").unwrap();
        assert!(queue.blackchpok_check_history(&ticket).is_err());
        assert!(queue.blackchpok_archive_accepted(&ticket).is_err());
        assert_eq!(fs::read(&path).unwrap(),b"corrupted segment");
        assert_eq!(queue.blackchpok_tasks()[0].result,"Прийнятий результат");
        assert_eq!(fs::read(tmp.0.join(BLACKCHPOK_SNAPSHOT)).unwrap(),before);
    }

    #[test]
    fn blackchpok_history_recovery_repairs_committed_turns_without_replay(){
        let tmp=BlackChpokTemp::blackchpok_new();
        let mut queue=BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        queue.blackchpok_enqueue(blackchpok_spec("old",true,&[])).unwrap();
        let old=queue.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        queue.blackchpok_settle_verified(&old,BlackChpokVerifiedOutcome::Completed,"old result".into()).unwrap();
        queue.blackchpok_enqueue(blackchpok_spec("latest",true,&[])).unwrap();
        let latest=queue.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        queue.blackchpok_settle_verified(&latest,BlackChpokVerifiedOutcome::Completed,"latest result".into()).unwrap();
        let mut foreign_spec=blackchpok_spec("foreign",true,&[]);
        foreign_spec.workspace="other-root".into();
        foreign_spec.chat_id="foreign-chat".into();
        queue.blackchpok_enqueue(foreign_spec).unwrap();
        let foreign=queue.blackchpok_reserve("foreign-chat","other-root").unwrap().unwrap();
        queue.blackchpok_settle_verified(&foreign,BlackChpokVerifiedOutcome::Completed,"foreign result".into()).unwrap();
        let old_path=queue.blackchpok_history_path(old.attempt);
        let latest_path=queue.blackchpok_history_path(latest.attempt);
        let foreign_stage=queue.blackchpok_history_path(foreign.attempt).with_extension("v1.staged");
        let old_stage=old_path.with_extension("v1.staged");
        let old_bytes=blackchpok_history_bytes(&queue.blackchpok_tasks()[0]).unwrap();
        let latest_bytes=blackchpok_history_bytes(&queue.blackchpok_tasks()[1]).unwrap();
        let snapshot=tmp.0.join(BLACKCHPOK_SNAPSHOT);
        let before=fs::read(&snapshot).unwrap();
        fs::write(&old_stage,&old_bytes).unwrap();
        fs::write(&foreign_stage,b"foreign interrupted stage").unwrap();
        drop(queue);
        let queue=BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        queue.blackchpok_recover_history("trusted-root").unwrap();
        assert!(!old_stage.exists());
        assert_eq!(fs::read(&old_path).unwrap(),old_bytes);
        assert_eq!(fs::read(&latest_path).unwrap(),latest_bytes);
        assert_eq!(fs::read(&foreign_stage).unwrap(),b"foreign interrupted stage");
        queue.blackchpok_recover_history("trusted-root").unwrap();
        assert_eq!(fs::read(&snapshot).unwrap(),before);
        assert!(queue.blackchpok_tasks().iter().all(|t|t.status==BlackChpokTaskStatus::Done));
        // A conflicting stage must remain intact and must not change the
        // accepted queue or either previously published result.
        fs::write(&old_stage,b"partial stage").unwrap();
        assert!(queue.blackchpok_recover_history("trusted-root").is_err());
        assert_eq!(fs::read(&old_stage).unwrap(),b"partial stage");
        assert_eq!(fs::read(&old_path).unwrap(),old_bytes);
        assert_eq!(fs::read(&latest_path).unwrap(),latest_bytes);
        assert_eq!(fs::read(&snapshot).unwrap(),before);
    }

    #[test]
    fn blackchpok_durable_priority_dependencies_and_verified_completion() {
        let tmp = BlackChpokTemp::blackchpok_new();
        let mut q = BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("agent",false,&[])).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("user",true,&[])).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("after",true,&["user"])).unwrap();
        let first = q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        assert_eq!(first.id,"user");
        assert!(q.blackchpok_reserve("chat","trusted-root").unwrap().is_none());
        q.blackchpok_settle_verified(&first,BlackChpokVerifiedOutcome::Completed,"verified".into()).unwrap();
        drop(q);
        let mut q = BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        assert_eq!(q.blackchpok_tasks()[1].result,"verified");
        assert_eq!(q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap().id,"after");
    }

    #[test]
    fn blackchpok_dispatch_readiness_never_reserves_blocked_tasks(){
        for indexed in [false,true]{
            let tmp=BlackChpokTemp::blackchpok_new();
            let mut q=if indexed{BlackChpokNativeQueue::blackchpok_open_indexed(&tmp.0).unwrap()}
                else{BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap()};
            q.blackchpok_enqueue(blackchpok_spec("parent",true,&[])).unwrap();
            q.blackchpok_enqueue(blackchpok_spec("child",true,&["parent"])).unwrap();
            let generation=q.state.generation;
            assert!(q.blackchpok_dispatch_ready("chat","trusted-root").unwrap());
            assert_eq!(q.state.generation,generation);
            assert_eq!(q.blackchpok_tasks()[0].attempt,0);
            assert!(q.blackchpok_dispatch_ready("chat","foreign-root").is_err());
            let parent=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
            assert_eq!(parent.id,"parent");
            assert!(!q.blackchpok_dispatch_ready("chat","trusted-root").unwrap());
            q.blackchpok_settle_verified(&parent,BlackChpokVerifiedOutcome::FailedSettled,String::new()).unwrap();
            let generation=q.state.generation;
            let bytes=fs::read(tmp.0.join(BLACKCHPOK_SNAPSHOT)).unwrap();
            for _ in 0..3{
                assert!(!q.blackchpok_dispatch_ready("chat","trusted-root").unwrap());
                assert!(q.blackchpok_reserve("chat","trusted-root").unwrap().is_none());
            }
            assert_eq!(q.state.generation,generation);
            assert_eq!(fs::read(tmp.0.join(BLACKCHPOK_SNAPSHOT)).unwrap(),bytes);
            assert_eq!(q.blackchpok_tasks()[1].status,BlackChpokTaskStatus::Pending);
            assert_eq!(q.blackchpok_tasks()[1].attempt,0);
            q.blackchpok_enqueue(blackchpok_spec("independent",true,&[])).unwrap();
            assert!(q.blackchpok_dispatch_ready("chat","trusted-root").unwrap());
            assert_eq!(q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap().id,"independent");
        }
    }

    #[cfg(any(target_os="linux",target_os="macos"))]
    #[test]
    fn blackchpok_explicit_release_even_with_duplicated_descriptor() {
        let tmp = BlackChpokTemp::blackchpok_new();
        let lease = BlackChpokWriterLease::blackchpok_acquire(&tmp.0).unwrap();
        // Model an inherited descriptor that outlives the parent lease.
        let inherited = lease._file.try_clone().unwrap();
        assert!(BlackChpokWriterLease::blackchpok_acquire(&tmp.0).is_err());
        drop(lease);
        let next = BlackChpokWriterLease::blackchpok_acquire(&tmp.0).unwrap();
        drop(inherited);
        assert!(BlackChpokWriterLease::blackchpok_acquire(&tmp.0).is_err());
        drop(next);
        assert!(BlackChpokWriterLease::blackchpok_acquire(&tmp.0).is_ok());
    }

    #[test]
    fn blackchpok_reopen_active_fences_replay_and_rejects_stale_ticket() {
        let tmp = BlackChpokTemp::blackchpok_new();
        let mut q = BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("job",true,&[])).unwrap();
        let ticket = q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        drop(q); // Simulates restart with a persisted active task, not power loss.
        let mut q = BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        assert!(q.blackchpok_tasks()[0].recovery_required);
        assert_eq!(q.blackchpok_tasks()[0].status,BlackChpokTaskStatus::Paused);
        assert!(q.blackchpok_reserve("chat","trusted-root").unwrap().is_none());
        q.blackchpok_settle_verified(&ticket,BlackChpokVerifiedOutcome::NoEffects,String::new()).unwrap();
        let next = q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        assert_ne!(ticket.attempt,next.attempt);
        assert!(q.blackchpok_settle_verified(&ticket,BlackChpokVerifiedOutcome::Completed,String::new()).is_err());
        q.blackchpok_interrupt(&next).unwrap();
        assert!(q.blackchpok_reserve("chat","trusted-root").unwrap().is_none());
    }

    #[test]
    fn blackchpok_lease_scope_and_corruption_fail_closed() {
        let tmp = BlackChpokTemp::blackchpok_new();
        let mut q = BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        assert!(BlackChpokNativeQueue::blackchpok_open(&tmp.0).is_err());
        assert!(q.blackchpok_enqueue(blackchpok_spec("bad",true,&["missing"])).is_err());
        q.blackchpok_enqueue(blackchpok_spec("job",true,&[])).unwrap();
        assert!(q.blackchpok_enqueue(blackchpok_spec("job",true,&[])).is_err());
        assert!(q.blackchpok_reserve("chat","foreign-root").is_err());
        drop(q);
        fs::write(tmp.0.join(BLACKCHPOK_SNAPSHOT),b"corrupt").unwrap();
        assert!(BlackChpokNativeQueue::blackchpok_open(&tmp.0).is_err());
        assert_eq!(fs::read(tmp.0.join(BLACKCHPOK_SNAPSHOT)).unwrap(),b"corrupt");
    }

    #[test]
    fn blackchpok_conflicting_revision_or_staged_file_never_grants_ticket() {
        let tmp = BlackChpokTemp::blackchpok_new();
        let mut q = BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("job",true,&[])).unwrap();
        fs::write(tmp.0.join(BLACKCHPOK_STAGED),b"unreconciled").unwrap();
        assert!(q.blackchpok_reserve("chat","trusted-root").is_err());
        assert!(q.blackchpok_storage_fault());
        assert!(q.blackchpok_reserve("chat","trusted-root").unwrap().is_none());
        drop(q);
        assert!(BlackChpokNativeQueue::blackchpok_open(&tmp.0).is_err());
        assert_eq!(fs::read(tmp.0.join(BLACKCHPOK_STAGED)).unwrap(),b"unreconciled");
        fs::remove_file(tmp.0.join(BLACKCHPOK_STAGED)).unwrap();
        let mut q = BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        fs::write(tmp.0.join(BLACKCHPOK_SNAPSHOT),b"foreign revision").unwrap();
        assert!(q.blackchpok_reserve("chat","trusted-root").is_err());
        assert_eq!(fs::read(tmp.0.join(BLACKCHPOK_SNAPSHOT)).unwrap(),b"foreign revision");
    }

    #[test]
    fn blackchpok_compact_codec_preserves_dependencies_receipts_and_bounds(){
        let mut spec=blackchpok_spec("first",true,&[]);
        spec.goal="Repeated goal Україна ".repeat(100);
        let result="Repeated accepted result Україна ".repeat(300);
        let first=BlackChpokTask{spec,status:BlackChpokTaskStatus::Done,recovery_required:false,attempt:1,
            result,archived_journal:None,journal:Some(vec![BlackChpokOperationReceipt{id:[1;16],binding:[2;16],
                state:BlackChpokOperationState::ConfirmedEffect,evidence:Some([3;16]),evidence_sha256:Some([4;32])}])};
        let mut second=first.clone();
        second.spec.id="second".into();second.spec.dependencies=vec!["first".into()];second.attempt=2;
        let state=BlackChpokQueueState{generation:2,paused:false,tasks:vec![first,second]};
        let raw=blackchpok_encode(&state).unwrap();
        let legacy=blackchpok_encode_mode(&state,false).unwrap();
        assert!(raw.starts_with(BLACKCHPOK_MAGIC_V4));
        assert!(legacy.starts_with(BLACKCHPOK_MAGIC));
        assert!(raw.len()<legacy.len());
        assert_eq!(blackchpok_decode(&raw).unwrap(),state);
        assert_eq!(blackchpok_decode(&legacy).unwrap(),state);
        let marker=BLACKCHPOK_TEXT_REFERENCE.to_le_bytes();
        let mut reader=BlackChpokQueueReader(&marker);
        let mut expanded=BLACKCHPOK_MAX_BYTES-1;
        assert!(blackchpok_compact_text(&mut reader,&state.tasks[..1],3,&mut expanded).is_err());
        let mut bad=BLACKCHPOK_MAGIC_V4.to_vec();
        for n in [1,0,1]{blackchpok_put_num(&mut bad,n).unwrap();}
        blackchpok_put_text(&mut bad,"first").unwrap();
        blackchpok_put_num(&mut bad,BLACKCHPOK_TEXT_REFERENCE).unwrap();
        let sum=blackchpok_checksum(&bad);blackchpok_put_num(&mut bad,sum).unwrap();
        assert!(blackchpok_decode(&bad).is_err());
    }
    #[test]
    fn blackchpok_compact_new_profiles_do_not_upgrade_existing_profiles(){
        let old=BlackChpokTemp::blackchpok_new();
        let new=BlackChpokTemp::blackchpok_new();
        let state=BlackChpokQueueState::default();
        fs::write(old.0.join(BLACKCHPOK_SNAPSHOT),blackchpok_encode_mode(&state,false).unwrap()).unwrap();
        for (root,magic) in [(&old.0,BLACKCHPOK_MAGIC),(&new.0,BLACKCHPOK_MAGIC_V4)]{
            let mut q=BlackChpokNativeQueue::blackchpok_open(root).unwrap();
            q.blackchpok_enqueue(blackchpok_spec("first",true,&[])).unwrap();
            let t=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
            q.blackchpok_settle_verified(&t,BlackChpokVerifiedOutcome::Completed,"result".into()).unwrap();
            q.blackchpok_enqueue(blackchpok_spec("second",true,&["first"])).unwrap();
            assert!(fs::read(root.join(BLACKCHPOK_SNAPSHOT)).unwrap().starts_with(magic));
            drop(q);
            let mut q=BlackChpokNativeQueue::blackchpok_open(root).unwrap();
            assert_eq!(q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap().id,"second");
        }
    }
    #[test]
    fn blackchpok_cold_checkpoint_preserves_exact_task_and_refuses_corruption(){
        let root=BlackChpokTemp::blackchpok_new();
        let mut q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        let result="Accepted Unicode Україна ".repeat(220);
        q.blackchpok_enqueue(blackchpok_spec("first",true,&[])).unwrap();
        let first=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        q.blackchpok_settle_verified(&first,BlackChpokVerifiedOutcome::Completed,"first".into()).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("second",true,&["first"])).unwrap();
        let second=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        let claim=q.blackchpok_begin_edit_operation(&second,[1;16],[2;16],[3;32]).unwrap();
        q.blackchpok_finish_operation(claim,BlackChpokOperationOutcome::ConfirmedEffect([1;16])).unwrap();
        q.blackchpok_settle_verified(&second,BlackChpokVerifiedOutcome::Completed,result.clone()).unwrap();
        let exact=q.blackchpok_tasks()[1].clone();
        for i in 0..BLACKCHPOK_HOT_TAIL{
            let id=format!("tail_{i}");
            q.blackchpok_enqueue(blackchpok_spec(&id,true,&[])).unwrap();
            let t=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
            q.blackchpok_settle_verified(&t,BlackChpokVerifiedOutcome::Completed,"tail".into()).unwrap();
        }
        let snapshot=root.0.join(BLACKCHPOK_SNAPSHOT);
        let before=fs::read(&snapshot).unwrap();
        let path=q.blackchpok_checkpoint_path(second.attempt);
        assert!(q.blackchpok_evict_cold("trusted-root").unwrap()>=result.len());
        assert!(q.blackchpok_tasks()[1].result.is_empty());
        assert_eq!(q.blackchpok_tasks()[1].result.capacity(),0);
        assert_eq!(q.blackchpok_result_len(&q.blackchpok_tasks()[1]),result.len());
        assert_eq!(blackchpok_decode_checkpoint(&fs::read(&path).unwrap()).unwrap(),exact);
        let index=q.blackchpok_checkpoint_index_path(second.attempt);
        let index_bytes=fs::read(&index).unwrap();
        assert!(index_bytes.starts_with(BLACKCHPOK_CHECKPOINT_INDEX_MAGIC));
        assert!(index_bytes.len()<=BLACKCHPOK_CHECKPOINT_INDEX_MAX);
        assert_eq!(q.blackchpok_read_history(&second).unwrap().1,result);
        let mut damaged=index_bytes.clone();damaged[0]^=1;
        fs::write(&index,&damaged).unwrap();
        assert!(q.blackchpok_read_history(&second).is_err());
        assert_eq!(fs::read(&index).unwrap(),damaged);
        fs::write(&index,&index_bytes).unwrap();
        assert_eq!(q.blackchpok_read_history(&second).unwrap().1,result);
        assert_eq!(q.blackchpok_edit_receipt(&second,[1;16]).unwrap().evidence_sha256,Some([3;32]));
        assert_eq!(q.blackchpok_evict_cold("trusted-root").unwrap(),0);
        assert_eq!(fs::read(&snapshot).unwrap(),before);
        fs::write(&path,b"damaged derived copy").unwrap();
        assert!(q.blackchpok_read_history(&second).is_err());
        // A derived copy cannot change dependencies or cause replay.
        q.blackchpok_enqueue(blackchpok_spec("dependent",true,&["second"])).unwrap();
        let dependent=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        assert_eq!(dependent.id,"dependent");
        q.blackchpok_settle_verified(&dependent,BlackChpokVerifiedOutcome::Completed,"done".into()).unwrap();
        q.blackchpok_restore_cold().unwrap();
        assert_eq!(q.blackchpok_tasks()[1],exact);
        drop(q);
        let mut q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        assert_eq!(q.blackchpok_tasks()[1],exact);
        assert!(q.blackchpok_reserve("chat","trusted-root").unwrap().is_none());
        assert_eq!(fs::read(&path).unwrap(),b"damaged derived copy");
        assert!(q.blackchpok_evict_cold("trusted-root").is_err());
        assert_eq!(q.blackchpok_tasks()[1],exact);
    }

    #[test]
    fn blackchpok_checkpoint_index_recovers_only_exact_interrupted_publication(){
        let root=BlackChpokTemp::blackchpok_new();
        let mut q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("job",true,&[])).unwrap();
        let ticket=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        q.blackchpok_settle_verified(&ticket,BlackChpokVerifiedOutcome::Completed,"done".into()).unwrap();
        let exact=q.blackchpok_tasks()[0].clone();
        let before=fs::read(root.0.join(BLACKCHPOK_SNAPSHOT)).unwrap();
        q.blackchpok_publish_checkpoint(&exact).unwrap();
        let index=q.blackchpok_checkpoint_index_path(ticket.attempt);
        let stage=index.with_extension("v1.index.staged");
        let bytes=fs::read(&index).unwrap();
        fs::rename(&index,&stage).unwrap();
        drop(q);
        let q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        q.blackchpok_publish_checkpoint(&exact).unwrap();
        assert!(!stage.exists());
        assert_eq!(fs::read(&index).unwrap(),bytes);
        fs::rename(&index,&stage).unwrap();
        fs::write(&stage,b"foreign index").unwrap();
        assert!(q.blackchpok_publish_checkpoint(&exact).is_err());
        assert!(!index.exists());
        assert_eq!(fs::read(&stage).unwrap(),b"foreign index");
        assert_eq!(fs::read(root.0.join(BLACKCHPOK_SNAPSHOT)).unwrap(),before);
        assert_eq!(q.blackchpok_tasks()[0],exact);
    }

    #[test]
    fn blackchpok_disk_revision_fences_same_length_valid_replacement(){
        let root=BlackChpokTemp::blackchpok_new();
        let mut q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("first",true,&[])).unwrap();
        let path=root.0.join(BLACKCHPOK_SNAPSHOT);
        let original=fs::read(&path).unwrap();
        assert!(q.blackchpok_matches_disk().unwrap());
        assert!(std::mem::size_of::<BlackChpokDiskRevision>()<=64);
        let mut foreign=blackchpok_decode(&original).unwrap();
        foreign.tasks[0].spec.id="other".into();
        let bytes=blackchpok_encode(&foreign).unwrap();
        assert_eq!(bytes.len(),original.len());
        assert_ne!(bytes,original);
        fs::write(&path,&bytes).unwrap();
        assert!(!q.blackchpok_matches_disk().unwrap());
        assert!(q.blackchpok_enqueue(blackchpok_spec("second",true,&[])).is_err());
        assert!(q.blackchpok_storage_fault());
        assert_eq!(fs::read(&path).unwrap(),bytes);
        assert_eq!(q.blackchpok_tasks()[0].spec.id,"first");
    }

    #[test]
    fn blackchpok_segmented_catalog_survives_restart_and_preserves_effect_identity(){
        let root=BlackChpokTemp::blackchpok_new();
        let mut q=BlackChpokNativeQueue::blackchpok_open_segmented(&root.0).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("first",true,&[])).unwrap();
        let first=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        let claim=q.blackchpok_begin_edit_operation(&first,[1;16],[2;16],[3;32]).unwrap();
        q.blackchpok_finish_operation(claim,BlackChpokOperationOutcome::ConfirmedEffect([1;16])).unwrap();
        let result="Unique cold result Україна ".repeat(220);
        q.blackchpok_settle_verified(&first,BlackChpokVerifiedOutcome::Completed,result.clone()).unwrap();
        let exact=q.blackchpok_tasks()[0].clone();
        for i in 0..BLACKCHPOK_HOT_TAIL{
            let id=format!("tail_{i}");
            q.blackchpok_enqueue(blackchpok_spec(&id,true,&["first"])).unwrap();
            let t=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
            q.blackchpok_settle_verified(&t,BlackChpokVerifiedOutcome::Completed,"tail".into()).unwrap();
        }
        let snapshot=root.0.join(BLACKCHPOK_SNAPSHOT);
        let before=fs::read(&snapshot).unwrap();
        assert!(q.blackchpok_evict_cold("trusted-root").unwrap()>=result.len());
        let after=fs::read(&snapshot).unwrap();
        assert!(after.len()<before.len());
        assert!(after.starts_with(BLACKCHPOK_MAGIC_V5));
        let (state,cold)=blackchpok_decode_snapshot(&after).unwrap();
        assert_eq!(cold.len(),1);
        assert!(state.tasks[0].result.is_empty());
        assert_eq!(q.blackchpok_read_display_result(&first).unwrap(),result);
        assert_eq!(q.blackchpok_load_cold(&q.blackchpok_tasks()[0]).unwrap(),exact);
        let checkpoint=q.blackchpok_checkpoint_path(first.attempt);
        let archive=fs::read(&checkpoint).unwrap();
        drop(q);
        // Existing V5 is readable through either open path.
        let mut q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        assert!(q.blackchpok_is_cold(&q.blackchpok_tasks()[0]));
        assert_eq!(q.blackchpok_read_display_result(&first).unwrap(),result);
        assert_eq!(q.blackchpok_edit_receipt(&first,[1;16]).unwrap().evidence_sha256,Some([3;32]));
        assert!(q.blackchpok_enqueue(blackchpok_spec("first",true,&[])).is_err());
        q.blackchpok_enqueue(blackchpok_spec("dependent",true,&["first"])).unwrap();
        let t=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        assert_eq!(t.id,"dependent");
        q.blackchpok_settle_verified(&t,BlackChpokVerifiedOutcome::Completed,"done".into()).unwrap();
        assert!(q.blackchpok_tasks()[0].result.is_empty());
        assert_eq!(fs::read(&checkpoint).unwrap(),archive);
        assert!(q.blackchpok_reserve("chat","trusted-root").unwrap().is_none());
        // Review of an interrupted metadata write must retain the catalog.
        let stage=root.0.join(BLACKCHPOK_STAGED);
        fs::write(&stage,b"partial").unwrap();
        drop(q);
        let review=BlackChpokNativeQueue::blackchpok_inspect_staged(&root.0).unwrap();
        let q=BlackChpokNativeQueue::blackchpok_recover_reviewed_stage(review).unwrap();
        assert!(q.blackchpok_paused());
        assert_eq!(q.blackchpok_read_display_result(&first).unwrap(),result);
        drop(q);
        fs::write(&checkpoint,b"damaged").unwrap();
        assert!(BlackChpokNativeQueue::blackchpok_open(&root.0).is_err());
        assert_eq!(fs::read(&checkpoint).unwrap(),b"damaged");
        fs::write(&checkpoint,&archive).unwrap();
        let q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        assert_eq!(q.blackchpok_read_display_result(&first).unwrap(),result);
        drop(q);
        fs::remove_file(&snapshot).unwrap();
        assert!(BlackChpokNativeQueue::blackchpok_open_segmented(&root.0).is_err());
        assert!(!snapshot.exists());
    }

    #[test]
    fn blackchpok_segmented_codec_bounds_and_old_profile_compatibility(){
        let root=BlackChpokTemp::blackchpok_new();
        let mut q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("legacy",true,&[])).unwrap();
        drop(q);
        let mut q=BlackChpokNativeQueue::blackchpok_open_segmented(&root.0).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("next",true,&[])).unwrap();
        assert!(fs::read(root.0.join(BLACKCHPOK_SNAPSHOT)).unwrap().starts_with(BLACKCHPOK_MAGIC_V4));
        assert!(!q.segmented);
        let state=BlackChpokQueueState::default();
        let mut catalog=BlackChpokColdCatalog::new();
        let raw=blackchpok_encode_segmented(&state,&catalog).unwrap();
        assert_eq!(blackchpok_decode_snapshot(&raw).unwrap(),(state.clone(),catalog.clone()));
        for n in 0..raw.len(){assert!(blackchpok_decode_snapshot(&raw[..n]).is_err());}
        catalog.insert("orphan".into(),BlackChpokColdResult{digest:[1;32],len:4096,checkpoint_len:5000});
        assert!(blackchpok_encode_segmented(&state,&catalog).is_err());
    }
    #[test]
    fn blackchpok_route_publication_retries_only_exact_interrupted_stage(){
        let root=BlackChpokTemp::blackchpok_new();
        let state=BlackChpokQueueState{generation:1,paused:false,tasks:vec![
            BlackChpokTask{spec:blackchpok_spec("first",true,&[]),status:BlackChpokTaskStatus::Done,
                recovery_required:false,attempt:1,result:"accepted".into(),journal:Some(Vec::new()),archived_journal:None}]};
        let cold=BlackChpokColdCatalog::new();
        let pin=blackchpok_publish_metadata_page(&root.0,&state,&cold,0,1).unwrap();
        let path=blackchpok_route_path(&root.0,&pin);
        let stage=path.with_extension("route.staged");
        let exact=fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        fs::write(&stage,b"foreign stage").unwrap();
        assert!(blackchpok_publish_metadata_page(&root.0,&state,&cold,0,1).is_err());
        assert!(!path.exists());
        assert_eq!(fs::read(&stage).unwrap(),b"foreign stage");
        fs::write(&stage,&exact).unwrap();
        assert_eq!(blackchpok_publish_metadata_page(&root.0,&state,&cold,0,1).unwrap(),pin);
        assert!(!stage.exists());
        assert_eq!(fs::read(&path).unwrap(),exact);
    }

    #[test]
    fn blackchpok_external_graph_merges_exact_runs_and_fences_changed_scratch(){
        let root=BlackChpokTemp::blackchpok_new();
        let make=|id:&str,attempt:u64,deps:&[&str]|BlackChpokTask{
            spec:blackchpok_spec(id,true,deps),status:BlackChpokTaskStatus::Done,
            recovery_required:false,attempt,result:"accepted".into(),
            journal:Some(Vec::new()),archived_journal:None};
        let first=make("first",1,&[]);
        let second=make("second",2,&["first"]);
        let third=make("third",3,&["second"]);
        let mut graph=BlackChpokGraphSorter::blackchpok_new(&root.0);
        graph.blackchpok_tasks(&[first.clone()]).unwrap();
        graph.blackchpok_flush().unwrap();
        graph.blackchpok_tasks(&[second.clone()]).unwrap();
        graph.blackchpok_flush().unwrap();
        graph.blackchpok_tasks(&[third.clone()]).unwrap();
        graph.blackchpok_flush().unwrap();
        graph.blackchpok_finish().unwrap();
        assert_eq!(fs::read_dir(&root.0).unwrap().count(),0);
        for bad in [first.clone(),make("late",1,&[]),make("forward",4,&["absent"])]{
            let mut graph=BlackChpokGraphSorter::blackchpok_new(&root.0);
            graph.blackchpok_tasks(&[first.clone()]).unwrap();
            graph.blackchpok_flush().unwrap();
            graph.blackchpok_tasks(&[bad]).unwrap();
            assert!(graph.blackchpok_finish().is_err());
            assert_eq!(fs::read_dir(&root.0).unwrap().count(),0);
        }
        let mut graph=BlackChpokGraphSorter::blackchpok_new(&root.0);
        graph.blackchpok_tasks(&[first]).unwrap();
        graph.blackchpok_flush().unwrap();
        let path=graph.runs[0].as_ref().unwrap().path.clone();
        fs::write(&path,b"changed scratch").unwrap();
        assert!(graph.blackchpok_finish().is_err());
        assert_eq!(fs::read_dir(&root.0).unwrap().count(),0);
        let mut graph=BlackChpokGraphSorter::blackchpok_new(&root.0);
        graph.blackchpok_tasks(&[third,second]).unwrap();
        assert!(graph.blackchpok_finish().is_err());
        assert_eq!(fs::read_dir(&root.0).unwrap().count(),0);
    }

    #[test]
    fn blackchpok_tree_directory_appends_reopens_and_fences_corruption(){
        let root=BlackChpokTemp::blackchpok_new();
        let cold=BlackChpokColdCatalog::new();
        let mut forest=Vec::new();
        for i in 0..5u64{
            let id=format!("tree_{i}");
            let mut spec=blackchpok_spec(&id,true,&[]);
            if i>0{spec.dependencies.push(format!("tree_{}",i-1));}
            let state=BlackChpokQueueState{generation:i+1,paused:false,tasks:vec![
                BlackChpokTask{spec,status:BlackChpokTaskStatus::Done,recovery_required:false,
                    attempt:i+1,result:"accepted".into(),journal:Some(Vec::new()),archived_journal:None}]};
            let pin=blackchpok_publish_metadata_page(&root.0,&state,&cold,0,1).unwrap();
            let route=blackchpok_archive_route(&root.0,&pin,&state).unwrap();
            blackchpok_tree_append(&root.0,&mut forest,&pin,&route).unwrap();
        }
        assert_eq!(blackchpok_tree_totals(&forest).unwrap(),(5,5));
        assert_eq!(forest.iter().map(|p|p.height).collect::<Vec<_>>(),vec![2,0]);
        let tail=BlackChpokQueueState{generation:5,paused:false,tasks:Vec::new()};
        let raw=blackchpok_encode_tree_tail(&tail,&cold,&forest).unwrap();
        fs::write(root.0.join(BLACKCHPOK_SNAPSHOT),raw).unwrap();
        let mut q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        assert!(q.pages.is_none()&&q.archive_routes.is_empty());
        assert!(q.state.tasks.is_empty());
        assert_eq!(q.tree.as_ref().unwrap(),&forest);
        assert_eq!(q.blackchpok_task_count(),5);
        let rows=q.blackchpok_display_page(0).unwrap();
        assert_eq!(rows.iter().map(|r|r.task.spec.id.as_str()).collect::<Vec<_>>(),vec!["tree_4","tree_3","tree_2","tree_1","tree_0"]);
        let ticket=rows[4].task.blackchpok_ticket();
        assert_eq!(q.blackchpok_read_display_result(&ticket).unwrap(),"accepted");
        let exact=q.blackchpok_display_exact("tree_0").unwrap();
        assert_eq!(exact.len(),1);
        assert_eq!(exact[0].task.blackchpok_ticket(),ticket);
        assert!(exact[0].cold&&exact[0].task.spec.goal.is_empty()&&exact[0].task.result.is_empty());
        assert!(q.blackchpok_display_exact("TREE_0").unwrap().is_empty());
        assert!(q.blackchpok_display_exact("").is_err());
        assert!(q.blackchpok_display_exact(&"a".repeat(257)).is_err());
        assert!(q.blackchpok_enqueue(blackchpok_spec("tree_1",true,&[])).is_err());
        q.blackchpok_enqueue(blackchpok_spec("dependent",true,&["tree_0","tree_4"])).unwrap();
        let active=q.blackchpok_display_exact("dependent").unwrap();
        assert_eq!(active.len(),1);assert!(!active[0].cold);
        assert_eq!(active[0].dependency_count,2);
        let next=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        q.blackchpok_settle_verified(&next,BlackChpokVerifiedOutcome::Completed,"new result".into()).unwrap();
        assert_eq!(q.tree.as_ref().unwrap(),&forest);
        let path=blackchpok_tree_path(&root.0,&forest[0]);
        let exact=fs::read(&path).unwrap();
        fs::write(&path,b"bad tree").unwrap();
        assert!(q.blackchpok_read_display_result(&ticket).is_err());
        assert!(q.blackchpok_display_exact("tree_0").is_err());
        drop(q);
        assert!(BlackChpokNativeQueue::blackchpok_open(&root.0).is_err());
        fs::write(&path,exact).unwrap();
        let q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        assert_eq!(q.blackchpok_task_count(),6);
        assert_eq!(q.blackchpok_read_display_result(&next).unwrap(),"new result");
    }

    #[test]
    fn blackchpok_tree_commit_archives_only_once_and_keeps_exact_dependencies(){
        let root=BlackChpokTemp::blackchpok_new();
        let mut q=BlackChpokNativeQueue::blackchpok_open_tree(&root.0).unwrap();
        let n=BLACKCHPOK_METADATA_PAGE_ROWS+BLACKCHPOK_HOT_TAIL;
        let mut state=BlackChpokQueueState{generation:n as u64,paused:false,tasks:Vec::new()};
        for i in 0..n{
            let mut spec=blackchpok_spec(&format!("done_{i}"),true,&[]);
            if i!=0{spec.dependencies.push(format!("done_{}",i-1));}
            state.tasks.push(BlackChpokTask{spec,status:BlackChpokTaskStatus::Done,recovery_required:false,
                attempt:i as u64+1,result:"accepted".into(),journal:Some(Vec::new()),archived_journal:None});
        }
        let cold=BlackChpokColdCatalog::new();
        let bytes=blackchpok_encode_tree_tail(&state,&cold,&[]).unwrap();
        q.blackchpok_publish_state(state,bytes).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("next",true,&["done_0","done_127"])).unwrap();
        assert_eq!(q.archived_count,BLACKCHPOK_METADATA_PAGE_ROWS);
        assert_eq!(q.state.tasks.len(),BLACKCHPOK_HOT_TAIL+1);
        assert!(q.pages.is_none()&&q.archive_routes.is_empty());
        let forest=q.tree.clone().unwrap();
        assert_eq!(blackchpok_tree_totals(&forest).unwrap(),(1,BLACKCHPOK_METADATA_PAGE_ROWS));
        let path=blackchpok_tree_path(&root.0,&forest[0]);
        let original=fs::read(&path).unwrap();
        let ticket=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        assert_eq!(ticket.id,"next");
        q.blackchpok_settle_verified(&ticket,BlackChpokVerifiedOutcome::Completed,"verified".into()).unwrap();
        assert_eq!(q.tree.as_ref().unwrap(),&forest);
        assert_eq!(fs::read(&path).unwrap(),original);
        assert_eq!(fs::read_dir(&root.0).unwrap().filter_map(Result::ok).filter(|e|
            e.file_name().to_string_lossy().starts_with("blackchpok_metadata_tree_")).count(),1);
        drop(q);
        let q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        assert_eq!(q.blackchpok_task_count(),n+1);
        assert_eq!(q.blackchpok_read_display_result(&ticket).unwrap(),"verified");
        assert_eq!(q.tree.as_ref().unwrap(),&forest);
    }

    #[test]
    fn blackchpok_tree_directory_has_no_flat_page_cap_and_rejects_false_summary(){
        let root=BlackChpokTemp::blackchpok_new();
        let tail=BlackChpokQueueState::default();
        let cold=BlackChpokColdCatalog::new();
        // Structural capacity only, not a populated million-row benchmark.
        let large=BlackChpokTreePin{height:13,rows:8192*128,digest:[1;32]};
        assert_eq!(blackchpok_tree_totals(&[large.clone()]).unwrap(),(8192,1048576));
        assert!(blackchpok_encode_tree_tail(&tail,&cold,&[large]).unwrap().len()<1024);
        let mut forest=Vec::new();
        for i in 0..2u64{
            let state=BlackChpokQueueState{generation:i+1,paused:false,tasks:vec![
                BlackChpokTask{spec:blackchpok_spec(&format!("row_{i}"),true,&[]),
                    status:BlackChpokTaskStatus::Done,recovery_required:false,attempt:i+1,result:"accepted".into(),
                    journal:Some(Vec::new()),archived_journal:None}]};
            let page=blackchpok_publish_metadata_page(&root.0,&state,&cold,0,1).unwrap();
            let route=blackchpok_archive_route(&root.0,&page,&state).unwrap();
            blackchpok_tree_append(&root.0,&mut forest,&page,&route).unwrap();
        }
        let BlackChpokTreeNode::Branch(left,right,_)=blackchpok_tree_read(&root.0,&forest[0]).unwrap()
            else{panic!("expected branch")};
        let mut bytes=BLACKCHPOK_TREE_MAGIC.to_vec();
        blackchpok_put_num(&mut bytes,1).unwrap();
        blackchpok_tree_put_pin(&mut bytes,&left).unwrap();
        blackchpok_tree_put_pin(&mut bytes,&right).unwrap();
        BlackChpokTreeSummary{ids:[0;128],chats:[0;128],goals:[0;128]}.blackchpok_write(&mut bytes);
        let forged=blackchpok_tree_publish(&root.0,1,2,&bytes).unwrap();
        let tail=BlackChpokQueueState{generation:2,paused:false,tasks:Vec::new()};
        let raw=blackchpok_encode_tree_tail(&tail,&cold,&[forged]).unwrap();
        assert!(blackchpok_decode_root(&root.0,&raw).is_err());
    }

    #[test]
    fn blackchpok_indexed_profile_reconciles_exact_keys_without_startup_writes(){
        let root=BlackChpokTemp::blackchpok_new();
        let mut q=BlackChpokNativeQueue::blackchpok_open_indexed(&root.0).unwrap();
        let n=BLACKCHPOK_METADATA_PAGE_ROWS+BLACKCHPOK_HOT_TAIL;
        let mut state=BlackChpokQueueState{generation:n as u64,paused:false,tasks:Vec::new()};
        for i in 0..n{
            let mut spec=blackchpok_spec(&format!("done_{i}"),true,&[]);
            if i!=0{spec.dependencies.push(format!("done_{}",i-1));}
            state.tasks.push(BlackChpokTask{spec,status:BlackChpokTaskStatus::Done,recovery_required:false,
                attempt:i as u64+1,result:"accepted".into(),journal:Some(Vec::new()),archived_journal:None});
        }
        let cold=BlackChpokColdCatalog::new();
        let bytes=blackchpok_encode_indexed_tail(&state,&cold,&[],Some(&None)).unwrap();
        q.blackchpok_publish_state(state,bytes).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("next",true,&["done_0","done_127"])).unwrap();
        let index=q.indexed.clone().unwrap().unwrap();
        assert_eq!(index.count,3*BLACKCHPOK_METADATA_PAGE_ROWS);
        assert!(index.height>0);
        assert_eq!(q.blackchpok_disk_archive_identity("done_127").unwrap().unwrap().row,127);
        assert!(q.blackchpok_disk_archive_identity("absent").unwrap().is_none());
        assert!(q.blackchpok_enqueue(blackchpok_spec("done_0",true,&[])).is_err());
        let ticket=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        q.blackchpok_settle_verified(&ticket,BlackChpokVerifiedOutcome::Completed,"verified".into()).unwrap();
        assert_eq!(q.indexed.as_ref().unwrap().as_ref(),Some(&index));
        drop(q);
        let files=||fs::read_dir(&root.0).unwrap().map(|e|{
            let e=e.unwrap();(e.file_name(),e.metadata().unwrap().len(),e.metadata().unwrap().modified().unwrap())
        }).collect::<std::collections::BTreeSet<_>>();
        let before=files();
        let q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        assert_eq!(q.blackchpok_task_count(),n+1);
        assert_eq!(q.blackchpok_read_display_result(&ticket).unwrap(),"verified");
        drop(q);
        assert_eq!(before,files());
        let path=blackchpok_key_path(&root.0,&index);
        let exact=fs::read(&path).unwrap();
        fs::write(&path,b"changed exact key").unwrap();
        assert!(BlackChpokNativeQueue::blackchpok_open(&root.0).is_err());
        fs::write(&path,exact).unwrap();
        assert!(BlackChpokNativeQueue::blackchpok_open(&root.0).is_ok());
    }

    #[test]
    fn blackchpok_v8_populated_archive_reopens_without_derived_writes(){
        use std::time::Instant;
        let root=BlackChpokTemp::blackchpok_new();
        let cold=BlackChpokColdCatalog::new();
        let mut forest=Vec::new();
        let mut index=None;
        let pages=64usize;
        let total=pages*BLACKCHPOK_METADATA_PAGE_ROWS;
        blackchpok_test_reset_written_bytes();
        let started=Instant::now();
        for number in 0..pages{
            let offset=number*BLACKCHPOK_METADATA_PAGE_ROWS;
            let tasks=(offset..offset+BLACKCHPOK_METADATA_PAGE_ROWS).map(|ordinal|{
                let mut spec=blackchpok_spec(&format!("scale_{ordinal:08}"),true,&[]);
                if ordinal>0{spec.dependencies.push(format!("scale_{:08}",ordinal-1));}
                BlackChpokTask{spec,status:BlackChpokTaskStatus::Done,recovery_required:false,
                    attempt:ordinal as u64+1,result:format!("accepted {ordinal}"),journal:Some(Vec::new()),archived_journal:None}
            }).collect::<Vec<_>>();
            let state=BlackChpokQueueState{generation:(offset+tasks.len()) as u64,paused:false,tasks};
            let page=blackchpok_publish_metadata_page(&root.0,&state,&cold,0,state.tasks.len()).unwrap();
            let route=blackchpok_archive_route(&root.0,&page,&state).unwrap();
            index=Some(blackchpok_key_append(&root.0,index.as_ref(),number,offset,&state.tasks).unwrap());
            blackchpok_tree_append(&root.0,&mut forest,&page,&route).unwrap();
        }
        let tail=BlackChpokQueueState{generation:total as u64,paused:false,tasks:Vec::new()};
        let raw=blackchpok_encode_indexed_tail(&tail,&cold,&forest,Some(&index)).unwrap();
        let mut snapshot=File::create(root.0.join(BLACKCHPOK_SNAPSHOT)).unwrap();
        blackchpok_write_bytes(&mut snapshot,&raw).unwrap();
        snapshot.sync_all().unwrap();
        drop(snapshot);
        let build_ms=started.elapsed().as_millis();
        let build_write_bytes=blackchpok_test_reset_written_bytes();
        assert!(build_write_bytes>0);
        // First open establishes the writer lease marker. Subsequent
        // clean opens must not change file inventory, bytes or mtimes.
        let q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        assert_eq!(q.blackchpok_task_count(),total);
        assert!(q.state.tasks.is_empty()&&q.archive_routes.is_empty()&&q.pages.is_none());
        assert_eq!(q.indexed.as_ref().unwrap().as_ref().unwrap().count,total*3);
        drop(q);
        let files=||fs::read_dir(&root.0).unwrap().map(|e|{
            let e=e.unwrap();
            let meta=e.metadata().unwrap();
            (e.file_name(),meta.len(),meta.modified().unwrap())
        }).collect::<std::collections::BTreeSet<_>>();
        let before=files();
        let mut open_ms=Vec::new();
        let mut reopen_write_bytes=Vec::new();
        for _ in 0..3{
            blackchpok_test_reset_written_bytes();
            let start=Instant::now();
            let q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
            open_ms.push(start.elapsed().as_millis());
            for ordinal in [0,127,128,total/2,total-1]{
                let id=format!("scale_{ordinal:08}");
                let hit=q.blackchpok_disk_archive_identity(&id).unwrap().unwrap();
                assert_eq!((hit.page,hit.row),(ordinal/BLACKCHPOK_METADATA_PAGE_ROWS,ordinal%BLACKCHPOK_METADATA_PAGE_ROWS));
                let page=(total-1-ordinal)/32;
                let row=(total-1-ordinal)%32;
                let ticket=q.blackchpok_display_page(page).unwrap()[row].task.blackchpok_ticket();
                assert_eq!(ticket.id,id);
                assert_eq!(q.blackchpok_read_display_result(&ticket).unwrap(),format!("accepted {ordinal}"));
            }
            assert!(q.blackchpok_disk_archive_identity("missing_scale").unwrap().is_none());
            drop(q);
            let logical=blackchpok_test_reset_written_bytes();
            assert_eq!(logical,0,"clean V8 open/read must not write queue bytes");
            reopen_write_bytes.push(logical);
            assert_eq!(before,files());
        }
        let bytes=before.iter().map(|(_,n,_)|*n).sum::<u64>();
        println!("BLACKCHPOK_V8_SCALE rows={total} pages={pages} keys={} files={} stored_bytes={bytes} build_ms={build_ms} build_logical_write_bytes={build_write_bytes} reopen_ms={open_ms:?} reopen_logical_write_bytes={reopen_write_bytes:?} unchanged_inventory=true",total*3,before.len());
    }

    #[test]
    fn blackchpok_exact_key_batch_preserves_prior_nodes_and_rejects_duplicates(){
        let root=BlackChpokTemp::blackchpok_new();
        let make=|id:&str,attempt:u64|BlackChpokTask{spec:blackchpok_spec(id,true,&[]),
            status:BlackChpokTaskStatus::Done,recovery_required:false,attempt,result:"ok".into(),
            journal:Some(Vec::new()),archived_journal:None};
        let first=(0..128).map(|i|make(&format!("task_{i:04}"),i+1)).collect::<Vec<_>>();
        let prior=blackchpok_key_append(&root.0,None,0,0,&first).unwrap();
        let raw=fs::read(blackchpok_key_path(&root.0,&prior)).unwrap();
        let second=(0..128).map(|i|make(&format!("next_{i:04}"),i+129)).collect::<Vec<_>>();
        let next=blackchpok_key_append(&root.0,Some(&prior),1,128,&second).unwrap();
        assert_eq!(next.count,768);
        assert_eq!(fs::read(blackchpok_key_path(&root.0,&prior)).unwrap(),raw);
        let mut reader=BlackChpokKeyReader::blackchpok_new(&root.0,4);
        reader.blackchpok_validate(&next).unwrap();
        assert_eq!(reader.blackchpok_exact(Some(&next),&blackchpok_id_key("next_0127")).unwrap().unwrap().ordinal,255);
        assert!(reader.blackchpok_exact(Some(&prior),&blackchpok_id_key("next_0127")).unwrap().is_none());
        assert!(blackchpok_key_append(&root.0,Some(&next),2,256,&[make("task_0000",999)]).is_err());
        assert!(blackchpok_key_append(&root.0,Some(&next),2,256,&[make("fresh",1)]).is_err());
    }

    #[test]
    fn blackchpok_new_tree_profile_preserves_existing_flat_profile(){
        let fresh=BlackChpokTemp::blackchpok_new();
        let mut q=BlackChpokNativeQueue::blackchpok_open_tree(&fresh.0).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("first",true,&[])).unwrap();
        assert!(fs::read(fresh.0.join(BLACKCHPOK_SNAPSHOT)).unwrap().starts_with(BLACKCHPOK_MAGIC_V7));
        drop(q);
        let old=BlackChpokTemp::blackchpok_new();
        let mut q=BlackChpokNativeQueue::blackchpok_open_paged(&old.0).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("first",true,&[])).unwrap();
        drop(q);
        let mut q=BlackChpokNativeQueue::blackchpok_open_tree(&old.0).unwrap();
        assert!(q.tree.is_none());
        q.blackchpok_enqueue(blackchpok_spec("second",true,&["first"])).unwrap();
        assert!(fs::read(old.0.join(BLACKCHPOK_SNAPSHOT)).unwrap().starts_with(BLACKCHPOK_MAGIC_V6));
    }

    #[test]
    fn blackchpok_directory_crosses_former_total_history_limit(){
        let pages=(0..1025u64).map(|n|{
            let mut digest=[1u8;32];
            digest[..8].copy_from_slice(&n.to_le_bytes());
            BlackChpokMetadataPage{rows:BLACKCHPOK_METADATA_PAGE_ROWS,len:100,digest}
        }).collect::<Vec<_>>();
        assert_eq!(blackchpok_page_prefix(&pages).unwrap(),131200);
        let state=BlackChpokQueueState::default();
        let bytes=blackchpok_encode_paged_tail(&state,&BlackChpokColdCatalog::new(),&pages).unwrap();
        assert!(bytes.starts_with(BLACKCHPOK_MAGIC_V6));
        // This is a structural directory test, not a 131200-row disk benchmark.
        let mut duplicate=pages.clone();
        duplicate.push(pages[0].clone());
        assert!(blackchpok_page_prefix(&duplicate).is_err());
    }

    #[test]
    fn blackchpok_startup_rejects_cross_page_identity_attempt_scope_and_forward_edges(){
        let root=BlackChpokTemp::blackchpok_new();
        let make=|id:&str,attempt:u64|BlackChpokTask{spec:blackchpok_spec(id,true,&[]),status:BlackChpokTaskStatus::Done,
            recovery_required:false,attempt,result:"accepted".into(),journal:Some(Vec::new()),archived_journal:None};
        let cold=BlackChpokColdCatalog::new();
        let first=BlackChpokQueueState{generation:1,paused:false,tasks:vec![make("first",1)]};
        let p=blackchpok_publish_metadata_page(&root.0,&first,&cold,0,1).unwrap();
        for scenario in 0..5{
            let mut row=make("second",2);
            match scenario{
                0=>row.spec.id="first".into(),
                1=>row.attempt=1,
                2=>row.spec.workspace="foreign-workspace".into(),
                3=>row.spec.dependencies.push("future".into()),
                _=>row.spec.dependencies.push("first".into()),
            }
            let next=BlackChpokQueueState{generation:2,paused:false,tasks:vec![row]};
            let pin=blackchpok_publish_metadata_page(&root.0,&next,&cold,0,1).unwrap();
            let tail=BlackChpokQueueState{generation:3,paused:false,tasks:Vec::new()};
            let raw=blackchpok_encode_paged_tail(&tail,&cold,&[p.clone(),pin]).unwrap();
            assert_eq!(blackchpok_decode_root(&root.0,&raw).is_ok(),scenario==4);
        }
        let mut forward=make("first_of_tail",2);
        forward.spec.dependencies.push("last_of_tail".into());
        let tail=BlackChpokQueueState{generation:3,paused:false,tasks:vec![forward,make("last_of_tail",3)]};
        // External segment codec deliberately permits unresolved forward
        // references; root validation must still reject them.
        let raw=blackchpok_encode_paged_tail(&tail,&cold,&[p]).unwrap();
        assert!(blackchpok_decode_root(&root.0,&raw).is_err());
    }

    #[test]
    fn blackchpok_transcript_search_reads_old_frozen_window_without_writes(){
        let root=BlackChpokTemp::blackchpok_new();
        let count=BLACKCHPOK_CHAT_SEARCH_PAGES*32+2;
        let mut state=BlackChpokQueueState{generation:count as u64,paused:false,tasks:Vec::new()};
        for i in 0..count{
            let mut spec=blackchpok_spec(&format!("search_{i}"),true,&[]);
            if i==0{spec.goal="Старий запит".into();}
            if i>=40{spec.chat_id=format!("chat-{i:03}");}
            state.tasks.push(BlackChpokTask{spec,
                status:if i==1{BlackChpokTaskStatus::Failed}else{BlackChpokTaskStatus::Done},
                recovery_required:false,attempt:i as u64+1,
                result:match i{0=>"Прийнята відповідь",1=>"Неприйнятий текст",_=>"ok"}.into(),
                archived_journal:None,journal:Some(Vec::new())});
        }
        let cold=BlackChpokColdCatalog::new();
        let mut pages=Vec::new();
        for start in (0..count).step_by(BLACKCHPOK_METADATA_PAGE_ROWS){
            pages.push(blackchpok_publish_metadata_page(&root.0,&state,&cold,start,
                (start+BLACKCHPOK_METADATA_PAGE_ROWS).min(count)).unwrap());
        }
        let raw=blackchpok_encode_paged(&state,&cold,&pages).unwrap();
        let path=root.0.join(BLACKCHPOK_SNAPSHOT);
        fs::write(&path,&raw).unwrap();
        let q=BlackChpokNativeQueue::blackchpok_open_paged(&root.0).unwrap();
        assert_eq!(q.archived_count,count);
        assert!(q.blackchpok_active_tasks().is_empty());
        let oldest_page=q.blackchpok_display_page(4).unwrap();
        assert!(oldest_page.iter().all(|r|r.task.spec.goal.is_empty()));
        for query in ["СТАРИЙ ЗАПИТ","ПРИЙНЯТА ВІДПОВІДЬ"]{
            let found=q.blackchpok_search_display_window(query,1).unwrap();
            assert_eq!(found.len(),1);
            assert_eq!(found[0].task.spec.id,"search_0");
            assert_eq!(found[0].task.spec.goal,"Старий запит");
            assert!(found[0].task.result.is_empty());
            assert_eq!(q.blackchpok_read_display_result(&found[0].task.blackchpok_ticket()).unwrap(),
                "Прийнята відповідь");
        }
        assert!(q.blackchpok_search_display_window("Неприйнятий текст",1).unwrap().is_empty());
        assert!(q.blackchpok_search_display_window("ok",2).unwrap().is_empty());
        assert!(q.blackchpok_search_display_window("",0).is_err());
        let first=q.blackchpok_global_chat_page("ok",None,|_|true).unwrap();
        assert_eq!(first.len(),BLACKCHPOK_CHAT_PAGE_SIZE+1);
        let cursor=first[BLACKCHPOK_CHAT_PAGE_SIZE-1].task.spec.id.as_str();
        let second=q.blackchpok_global_chat_page("ok",Some(cursor),|_|true).unwrap();
        assert!(!second.is_empty());
        assert!(first.iter().take(BLACKCHPOK_CHAT_PAGE_SIZE).all(|r|
            second.iter().all(|s|s.task.spec.chat_id!=r.task.spec.chat_id)));
        assert!(q.blackchpok_global_chat_page("ok",Some("missing"),|_|true).is_err());
        let old=q.blackchpok_global_chat_page("ПРИЙНЯТА ВІДПОВІДЬ",None,|_|true).unwrap();
        assert_eq!(old.len(),1);
        // Match an early answer, but represent the most recent turn of
        // that same conversation rather than the matching historic row.
        assert_eq!(old[0].task.spec.id,"search_39");
        assert!(q.blackchpok_global_chat_page("ok",None,|_|false).unwrap().is_empty());
        let recent=q.blackchpok_chat_transcript_page("chat","trusted-root",None).unwrap();
        assert_eq!(recent.len(),BLACKCHPOK_CHAT_PAGE_SIZE+1);
        assert_eq!(recent[0].task.spec.id,"search_39");
        let cursor=recent[BLACKCHPOK_CHAT_PAGE_SIZE-1].task.spec.id.as_str();
        let older=q.blackchpok_chat_transcript_page("chat","trusted-root",Some(cursor)).unwrap();
        assert_eq!(older.len(),8);
        assert_eq!(older.last().unwrap().task.result,"Прийнята відповідь");
        assert!(older.iter().find(|r|r.task.spec.id=="search_1").unwrap().task.result.is_empty());
        assert!(q.blackchpok_chat_transcript_page("chat","foreign",Some(cursor)).is_err());
        assert_eq!(fs::read(&path).unwrap(),raw);
    }

    #[test]
    fn blackchpok_chat_listing_orders_by_latest_turn_and_not_chat_id(){
        let tmp=BlackChpokTemp::blackchpok_new();
        let mut q=BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        for (id,chat,goal) in [("first","a","Needle"),("second","z","needle"),("third","a","follow up")]{
            let mut spec=blackchpok_spec(id,true,&[]);
            spec.chat_id=chat.into();spec.goal=goal.into();
            q.blackchpok_enqueue(spec).unwrap();
        }
        let all=q.blackchpok_global_chat_page("needle",None,|_|true).unwrap();
        assert_eq!(all.iter().map(|r|r.task.spec.id.as_str()).collect::<Vec<_>>(),["third","second"]);
        let older=q.blackchpok_global_chat_page("needle",Some("third"),|_|true).unwrap();
        assert_eq!(older.iter().map(|r|r.task.spec.id.as_str()).collect::<Vec<_>>(),["second"]);
        let none=q.blackchpok_global_chat_page("",Some("second"),|_|true).unwrap();
        assert!(none.is_empty());
        assert_eq!(q.blackchpok_task_count(),3);
    }

    #[test]
    fn blackchpok_paged_metadata_crosses_legacy_row_limit_and_preserves_graph(){
        let root=BlackChpokTemp::blackchpok_new();
        // Synthetic committed fixture: no model, workspace effects or
        // thousands of individual fsyncs. Every dependency crosses a page.
        let mut state=BlackChpokQueueState{generation:BLACKCHPOK_MAX_TASKS as u64,paused:false,tasks:Vec::new()};
        for i in 0..BLACKCHPOK_MAX_TASKS{
            let id=format!("done_{i}");
            let deps=if i==0{Vec::new()}else{vec![format!("done_{}",i-1)]};
            let mut spec=blackchpok_spec(&id,true,&[]);
            spec.dependencies=deps;
            state.tasks.push(BlackChpokTask{spec,status:BlackChpokTaskStatus::Done,recovery_required:false,
                attempt:i as u64+1,result:"ok".into(),archived_journal:None,journal:Some(Vec::new())});
        }
        let cold=BlackChpokColdCatalog::new();
        let mut pages=Vec::new();
        for start in (0..state.tasks.len()).step_by(BLACKCHPOK_METADATA_PAGE_ROWS){
            pages.push(blackchpok_publish_metadata_page(&root.0,&state,&cold,start,start+BLACKCHPOK_METADATA_PAGE_ROWS).unwrap());
        }
        let raw=blackchpok_encode_paged(&state,&cold,&pages).unwrap();
        assert!(raw.len()<16384);
        fs::write(root.0.join(BLACKCHPOK_SNAPSHOT),&raw).unwrap();
        let mut q=BlackChpokNativeQueue::blackchpok_open_paged(&root.0).unwrap();
        assert_eq!(q.blackchpok_task_count(),BLACKCHPOK_MAX_TASKS);
        assert!(q.state.tasks.is_empty());
        assert_eq!(q.state.tasks.capacity(),0);
        assert_eq!(q.archived_count,BLACKCHPOK_MAX_TASKS);
        assert!(q.identities.is_empty());
        assert_eq!(blackchpok_test_ordinal(&q,"done_0"),Some(0));
        assert_eq!(blackchpok_test_ordinal(&q,"done_16383"),Some(BLACKCHPOK_MAX_TASKS-1));
        assert_eq!(blackchpok_test_ordinal(&q,"missing"),None);
        assert_eq!(q.blackchpok_display_page(BLACKCHPOK_MAX_TASKS/32-1).unwrap().last().unwrap().result_len,2);
        assert!(q.blackchpok_scope_conflict("chat","another-root"));
        assert!(!q.blackchpok_scope_conflict("chat","trusted-root"));
        assert!(!q.blackchpok_scope_conflict("new-chat","another-root"));
        let first=blackchpok_test_row(&q,0).blackchpok_ticket();
        assert_eq!(blackchpok_test_row(&q,0).result.capacity(),0);
        assert!(blackchpok_test_row(&q,0).blackchpok_receipts().is_none());
        let second=blackchpok_test_row(&q,1).blackchpok_ticket();
        assert!(blackchpok_test_row(&q,1).spec.dependencies.is_empty());
        assert_eq!(blackchpok_test_row(&q,1).spec.dependencies.capacity(),0);
        assert_eq!(blackchpok_test_row(&q,1).spec.goal.capacity(),0);
        assert!(q.blackchpok_active_tasks().is_empty());
        let original_goal=state.tasks[1].spec.goal.clone();
        assert_eq!(q.blackchpok_read_display_spec(&second).unwrap().goal,original_goal);
        assert!(q.blackchpok_goal_exists("chat","trusted-root",original_goal.trim()).unwrap());
        assert!(!q.blackchpok_goal_exists("other","trusted-root",original_goal.trim()).unwrap());
        assert_eq!(q.blackchpok_display_page(BLACKCHPOK_MAX_TASKS/32-1).unwrap()[30].dependency_count,1);
        let lookup=blackchpok_page_path(&q.root,&pages[0]).with_extension("v1.lookup");
        let exact=fs::read(&lookup).unwrap();
        fs::write(&lookup,b"damaged global index run").unwrap();
        assert!(q.blackchpok_disk_archive_identity("done_1").is_err());
        assert_eq!(fs::read(&lookup).unwrap(),b"damaged global index run");
        fs::write(&lookup,exact).unwrap();
        assert_eq!(q.blackchpok_read_display_spec(&second).unwrap().dependencies,vec!["done_0".to_owned()]);
        let indexed=blackchpok_lookup_archive_index(&q.root,q.pages.as_ref().unwrap(),&q.archive_routes,q.state.generation,"done_16383").unwrap().unwrap();
        assert_eq!(indexed.page,pages.len()-1);
        assert_eq!(indexed.row,BLACKCHPOK_METADATA_PAGE_ROWS-1);
        assert_eq!(indexed.dependencies,vec!["done_16382".to_owned()]);
        assert!(q.blackchpok_disk_archive_identity("absent-id").unwrap().is_none());
        assert_eq!(blackchpok_test_row(&q,0).blackchpok_journal_summary(),Some(BlackChpokJournalSummary::default()));
        assert!(q.blackchpok_read_display_receipts(&first).unwrap().is_empty());
        assert_eq!(q.blackchpok_display_page(BLACKCHPOK_MAX_TASKS/32-1).unwrap()[31].result_len,2);
        assert_eq!(q.blackchpok_read_display_result(&first).unwrap(),"ok");
        assert!(q.blackchpok_enqueue(blackchpok_spec("done_0",true,&[])).is_err());
        q.blackchpok_enqueue(blackchpok_spec("next",true,&["done_0","done_16383"])).unwrap();
        assert_eq!(q.blackchpok_active_tasks().len(),1);
        assert_eq!(q.blackchpok_active_tasks()[0].spec.id,"next");
        assert_eq!(q.blackchpok_mutable_state().tasks.len(),1);
        // Compare the indexed active-tail scheduler against the original
        // full-graph reference for the large committed history.
        let mut reference=state.tasks.clone();
        reference.extend(q.state.tasks.clone());
        let dependencies=reference.iter().map(|t|t.spec.dependencies.iter().map(String::as_str).collect::<Vec<_>>()).collect::<Vec<_>>();
        let views=reference.iter().zip(&dependencies).map(|(t,deps)|BlackChpokQueueTask{
            id:&t.spec.id,chat_id:&t.spec.chat_id,status:t.status,from_user:t.spec.from_user,
            recovery_required:t.recovery_required,dependencies:deps,
        }).collect::<Vec<_>>();
        let gate=BlackChpokQueueGate{paused:false,storage_fault:false,recovery_blocked:false,running:false};
        let expected=crate::blackchpok_autonomous_policy::blackchpok_next_ready_paged(&views,"chat",gate).unwrap();
        assert_eq!(q.blackchpok_ready_paged("chat").unwrap().map(|i|i+q.archived_count),expected);
        assert_eq!(q.state.tasks.len(),1);
        let t=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        assert_eq!(t.id,"next");
        q.blackchpok_settle_verified(&t,BlackChpokVerifiedOutcome::Completed,"accepted".into()).unwrap();
        assert!(q.blackchpok_reserve("chat","trusted-root").unwrap().is_none());
        assert_eq!(q.pages.as_ref().unwrap(),&pages);
        assert_eq!(q.state.tasks.len(),1);
        assert_eq!(q.blackchpok_mutable_state().tasks.len(),1);
        drop(q);
        let q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        assert_eq!(q.blackchpok_task_count(),BLACKCHPOK_MAX_TASKS+1);
        assert_eq!(q.state.tasks.len(),1);
        assert_eq!(q.blackchpok_tasks().last().unwrap().result,"accepted");
        drop(q);
        let path=blackchpok_page_path(&root.0,&pages[0]);
        let original=fs::read(&path).unwrap();
        fs::write(&path,b"damaged metadata").unwrap();
        assert!(BlackChpokNativeQueue::blackchpok_open(&root.0).is_err());
        assert_eq!(fs::read(&path).unwrap(),b"damaged metadata");
        fs::write(&path,original).unwrap();
        assert!(BlackChpokNativeQueue::blackchpok_open(&root.0).is_ok());
    }

    #[test]
    fn blackchpok_paged_metadata_automatically_freezes_only_settled_prefix(){
        let root=BlackChpokTemp::blackchpok_new();
        let mut q=BlackChpokNativeQueue::blackchpok_open_paged(&root.0).unwrap();
        // Inject synthetic committed metadata through the same root codec.
        let n=BLACKCHPOK_METADATA_PAGE_ROWS+BLACKCHPOK_HOT_TAIL;
        let mut next=BlackChpokQueueState{generation:n as u64,paused:false,tasks:Vec::new()};
        for i in 0..n{
            next.tasks.push(BlackChpokTask{spec:blackchpok_spec(&format!("job_{i}"),true,&[]),
                status:BlackChpokTaskStatus::Done,recovery_required:false,attempt:i as u64+1,
                result:"done".into(),archived_journal:None,journal:Some(Vec::new())});
        }
        let bytes=blackchpok_encode_paged(&next,&BlackChpokColdCatalog::new(),&[]).unwrap();
        q.blackchpok_publish_state(next,bytes).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("next",true,&["job_0"])).unwrap();
        let pages=q.pages.clone().unwrap();
        assert_eq!(pages.len(),1);
        assert_eq!(pages[0].rows,BLACKCHPOK_METADATA_PAGE_ROWS);
        let first=blackchpok_test_row(&q,0).blackchpok_ticket();
        assert_eq!(blackchpok_test_row(&q,0).result.capacity(),0);
        assert_eq!(q.blackchpok_read_display_result(&first).unwrap(),"done");
        let original=fs::read(blackchpok_page_path(&root.0,&pages[0])).unwrap();
        let mut changed=q.state.clone();
        changed.tasks[0].spec.goal="altered".into();
        assert!(q.blackchpok_commit_mutable(changed).is_err());
        let mut different=blackchpok_spec("different_scope",true,&[]);
        different.workspace="another-root".into();
        assert!(q.blackchpok_enqueue(different).is_err());
        let mut invalid=q.blackchpok_mutable_state();
        invalid.tasks.push(BlackChpokTask{spec:blackchpok_spec("forward",true,&["future"]),
            status:BlackChpokTaskStatus::Pending,recovery_required:false,attempt:0,
            result:String::new(),journal:None,archived_journal:None});
        invalid.tasks.push(BlackChpokTask{spec:blackchpok_spec("future",true,&[]),
            status:BlackChpokTaskStatus::Pending,recovery_required:false,attempt:0,
            result:String::new(),journal:None,archived_journal:None});
        assert!(q.blackchpok_commit_mutable(invalid).is_err());
        let t=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        assert_eq!(t.id,"next");
        assert_eq!(q.pages.as_ref().unwrap(),&pages);
        assert_eq!(fs::read(blackchpok_page_path(&root.0,&pages[0])).unwrap(),original);
        drop(q);
        let q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        assert!(q.blackchpok_tasks().last().unwrap().recovery_required);
        assert!(q.blackchpok_read_frozen_page(0).unwrap().0.tasks.iter().all(blackchpok_page_eligible));
        assert_eq!(q.state.tasks.len(),BLACKCHPOK_HOT_TAIL+1);
    }

    #[test]
    fn blackchpok_frozen_dependency_and_lookup_damage_fences_dispatch(){
        let root=BlackChpokTemp::blackchpok_new();
        let mut q=BlackChpokNativeQueue::blackchpok_open_paged(&root.0).unwrap();
        let n=BLACKCHPOK_METADATA_PAGE_ROWS+BLACKCHPOK_HOT_TAIL;
        let mut state=BlackChpokQueueState{generation:n as u64,paused:false,tasks:Vec::new()};
        for i in 0..n{
            state.tasks.push(BlackChpokTask{spec:blackchpok_spec(&format!("row_{i}"),true,&[]),
                status:BlackChpokTaskStatus::Done,recovery_required:false,attempt:i as u64+1,
                result:"archived result".into(),archived_journal:None,journal:Some(Vec::new())});
        }
        let raw=blackchpok_encode_paged(&state,&BlackChpokColdCatalog::new(),&[]).unwrap();
        q.blackchpok_publish_state(state,raw).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("dependent",true,&["row_0","row_1"])).unwrap();
        assert_eq!(q.identities.len(),q.blackchpok_active_tasks().len());
        assert!(!q.identities.contains_key("row_0"));
        assert_eq!(blackchpok_test_ordinal(&q,"row_0"),Some(0));
        assert_eq!(blackchpok_test_ordinal(&q,"dependent"),Some(n));
        let page=blackchpok_page_path(&root.0,&q.pages.as_ref().unwrap()[0]);
        let lookup=page.with_extension("v1.lookup");
        let index=fs::read(&lookup).unwrap();
        assert!(index.starts_with(BLACKCHPOK_METADATA_LOOKUP_MAGIC));
        let route_path=page.with_extension("v1.route");
        let route_bytes=fs::read(&route_path).unwrap();
        assert!(route_bytes.starts_with(BLACKCHPOK_ROUTE_MAGIC));
        let first_ticket=blackchpok_test_row(&q,0).blackchpok_ticket();
        fs::write(&route_path,b"foreign route").unwrap();
        assert!(q.blackchpok_read_display_result(&first_ticket).is_err());
        assert_eq!(fs::read(&route_path).unwrap(),b"foreign route");
        fs::write(&route_path,&route_bytes).unwrap();
        fs::remove_file(&route_path).unwrap();
        assert!(q.blackchpok_read_display_result(&first_ticket).is_err());
        fs::write(&route_path,&route_bytes).unwrap();
        let first=blackchpok_test_row(&q,0).blackchpok_ticket();
        fs::write(&lookup,b"foreign lookup").unwrap();
        assert!(q.blackchpok_read_display_result(&first).is_err());
        assert!(q.blackchpok_reserve("chat","trusted-root").is_err());
        assert!(q.blackchpok_storage_fault());
        assert_eq!(q.blackchpok_tasks().last().unwrap().status,BlackChpokTaskStatus::Pending);
        assert_eq!(fs::read(&lookup).unwrap(),b"foreign lookup");
        drop(q);
        assert!(BlackChpokNativeQueue::blackchpok_open(&root.0).is_err());
        fs::write(&lookup,index).unwrap();
        let mut q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        assert_eq!(q.blackchpok_read_display_result(&first).unwrap(),"archived result");
        // A sidecar known at open cannot disappear before dispatch.
        let exact_index=fs::read(&lookup).unwrap();
        fs::remove_file(&lookup).unwrap();
        assert!(q.blackchpok_reserve("chat","trusted-root").is_err());
        assert!(q.blackchpok_storage_fault());
        assert!(!lookup.exists());
        drop(q);
        fs::write(&lookup,exact_index).unwrap();
        let mut q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        let bytes=fs::read(&page).unwrap();
        fs::write(&page,b"damaged page").unwrap();
        assert!(q.blackchpok_reserve("chat","trusted-root").is_err());
        assert!(q.blackchpok_storage_fault());
        assert_eq!(fs::read(&page).unwrap(),b"damaged page");
        drop(q);
        fs::write(&page,bytes).unwrap();
        // Older V6 pages did not contain either derived sidecar.
        // Absence alone is not authority to create, delete or replay tasks.
        fs::remove_file(&route_path).unwrap();
        fs::remove_file(&lookup).unwrap();
        let mut q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        assert!(!lookup.exists());
        assert_eq!(q.identities.len(),q.blackchpok_active_tasks().len());
        assert_eq!(blackchpok_test_ordinal(&q,"row_0"),Some(0));
        let indexed=q.blackchpok_disk_archive_identity("row_0").unwrap().unwrap();
        assert_eq!(indexed.row,0);
        assert_eq!(indexed.attempt,first.attempt);
        assert!(!lookup.exists());
        let t=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        assert_eq!(t.id,"dependent");
    }

    #[test]
    fn blackchpok_cold_dependency_damage_after_reservation_blocks_new_effects(){
        let root=BlackChpokTemp::blackchpok_new();
        let mut q=BlackChpokNativeQueue::blackchpok_open_segmented(&root.0).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("first",true,&[])).unwrap();
        let first=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        q.blackchpok_settle_verified(&first,BlackChpokVerifiedOutcome::Completed,"x".repeat(5000)).unwrap();
        for i in 0..BLACKCHPOK_HOT_TAIL{
            q.blackchpok_enqueue(blackchpok_spec(&format!("tail_{i}"),true,&[])).unwrap();
            let t=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
            q.blackchpok_settle_verified(&t,BlackChpokVerifiedOutcome::Completed,"ok".into()).unwrap();
        }
        assert!(q.blackchpok_evict_cold("trusted-root").unwrap()>0);
        q.blackchpok_enqueue(blackchpok_spec("dependent",true,&["first"])).unwrap();
        let t=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        assert_eq!(t.id,"dependent");
        q.blackchpok_authorize_read_scope(&t,"trusted-root").unwrap();
        let path=q.blackchpok_checkpoint_path(first.attempt);
        let raw=fs::read(&path).unwrap();
        fs::write(&path,b"damaged checkpoint").unwrap();
        assert!(q.blackchpok_authorize_read_scope(&t,"trusted-root").is_err());
        assert!(q.blackchpok_begin_edit_operation(&t,[1;16],[2;16],[3;32]).is_err());
        assert!(q.blackchpok_storage_fault());
        assert!(q.blackchpok_tasks().last().unwrap().blackchpok_receipts().unwrap().is_empty());
        assert_eq!(fs::read(&path).unwrap(),b"damaged checkpoint");
        drop(q);
        fs::write(&path,raw).unwrap();
        let q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        assert!(q.blackchpok_tasks().last().unwrap().recovery_required);
    }
    #[test]
    fn blackchpok_archive_skips_unfinished_rows_without_reordering_pending_work(){
        let root=BlackChpokTemp::blackchpok_new();
        let mut q=BlackChpokNativeQueue::blackchpok_open_paged(&root.0).unwrap();
        let n=BLACKCHPOK_METADATA_PAGE_ROWS+BLACKCHPOK_HOT_TAIL;
        let mut state=BlackChpokQueueState{generation:n as u64,paused:false,tasks:Vec::new()};
        for id in ["pending_a","pending_b"]{
            state.tasks.push(BlackChpokTask{spec:blackchpok_spec(id,true,&[]),status:BlackChpokTaskStatus::Pending,
                recovery_required:false,attempt:0,result:String::new(),journal:None,archived_journal:None});
        }
        for i in 0..n{
            let mut spec=blackchpok_spec(&format!("done_{i}"),true,&[]);
            if i!=0{spec.dependencies.push(format!("done_{}",i-1));}
            state.tasks.push(BlackChpokTask{spec,status:BlackChpokTaskStatus::Done,
                recovery_required:false,attempt:i as u64+1,result:"accepted".into(),archived_journal:None,journal:Some(Vec::new())});
        }
        let bytes=blackchpok_encode_paged(&state,&BlackChpokColdCatalog::new(),&[]).unwrap();
        q.blackchpok_publish_state(state,bytes).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("after",true,&["done_0"])).unwrap();
        assert_eq!(q.archived_count,BLACKCHPOK_METADATA_PAGE_ROWS);
        assert_eq!(blackchpok_test_row(&q,0).spec.id,"done_0");
        assert!(q.blackchpok_task_exists("pending_a").unwrap());
        let first=blackchpok_test_row(&q,0).blackchpok_ticket();
        assert_eq!(q.blackchpok_read_display_result(&first).unwrap(),"accepted");
        let second=blackchpok_test_row(&q,1).blackchpok_ticket();
        assert!(blackchpok_test_row(&q,1).spec.dependencies.is_empty());
        assert_eq!(q.blackchpok_read_display_spec(&second).unwrap().dependencies,vec!["done_0".to_owned()]);
        let second=blackchpok_test_row(&q,1).blackchpok_ticket();
        // No archived IDs or task rows survive publication.
        assert_eq!(q.state.tasks.len(),n+3-BLACKCHPOK_METADATA_PAGE_ROWS);
        assert!(q.state.tasks.iter().all(|t|t.spec.id!="done_0"&&t.spec.id!="done_1"));
        assert!(!q.identities.contains_key("done_0"));
        assert_eq!(q.blackchpok_read_display_result(&first).unwrap(),"accepted");
        assert_eq!(q.blackchpok_read_display_spec(&second).unwrap().dependencies,vec!["done_0".to_owned()]);
        assert!(q.blackchpok_read_display_receipts(&first).unwrap().is_empty());
        assert_eq!(q.blackchpok_read_history(&first).unwrap().1,"accepted");
        let mut recalled=Vec::new();
        q.blackchpok_visit_history(&[first.clone(),second.clone()],|i,r|recalled.push((i,r.unwrap().1))).unwrap();
        assert_eq!(recalled,vec![(0,"accepted".to_owned()),(1,"accepted".to_owned())]);
        let mut wrong=first.clone();
        wrong.attempt+=1;
        assert!(q.blackchpok_read_display_spec(&wrong).is_err());
        wrong=first.clone();
        wrong.workspace="foreign".into();
        assert!(q.blackchpok_read_display_result(&wrong).is_err());

        let page=q.blackchpok_display_page(0).unwrap();
        assert_eq!(page.len(),32);
        let last_page=q.blackchpok_task_count().div_ceil(32)-1;
        let older=q.blackchpok_display_page(last_page).unwrap();
        assert_eq!(older.len(),q.blackchpok_task_count()-last_page*32);
        assert!(older.iter().all(|r|r.cold));
        assert_eq!(older.last().unwrap().task.spec.id,"done_0");
        assert_eq!(q.blackchpok_display_page(last_page).unwrap().last().unwrap().task.spec.id,"done_0");
        let mut foreign=first;foreign.chat_id="other".into();
        q.blackchpok_visit_history(&[foreign],|_,r|assert!(r.is_err())).unwrap();
        assert!(q.blackchpok_visit_history(&vec![second;65],|_,_|panic!("oversized batch")).is_err());
        assert!(q.blackchpok_enqueue(blackchpok_spec("done_0",true,&[])).is_err());
        drop(q);
        let mut q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        for id in ["pending_a","pending_b","after"]{
            let t=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
            assert_eq!(t.id,id);
            q.blackchpok_settle_verified(&t,BlackChpokVerifiedOutcome::Completed,"done".into()).unwrap();
        }
        assert!(q.blackchpok_reserve("chat","trusted-root").unwrap().is_none());
    }

    #[test]
    fn blackchpok_archived_receipts_are_lazy_and_exact_across_recovery(){
        let root=BlackChpokTemp::blackchpok_new();
        let mut q=BlackChpokNativeQueue::blackchpok_open_paged(&root.0).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("first",true,&[])).unwrap();
        let ticket=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        let claim=q.blackchpok_begin_edit_operation(&ticket,[1;16],[2;16],[3;32]).unwrap();
        q.blackchpok_finish_operation(claim,BlackChpokOperationOutcome::ConfirmedEffect([1;16])).unwrap();
        q.blackchpok_settle_verified(&ticket,BlackChpokVerifiedOutcome::Completed,"accepted".into()).unwrap();
        let exact=q.blackchpok_tasks()[0].blackchpok_receipts().unwrap().to_vec();
        let mut state=q.state.clone();
        let count=BLACKCHPOK_METADATA_PAGE_ROWS+BLACKCHPOK_HOT_TAIL;
        for i in 1..count{
            state.generation+=1;
            state.tasks.push(BlackChpokTask{spec:blackchpok_spec(&format!("tail_{i}"),true,&["first"]),
                status:BlackChpokTaskStatus::Done,recovery_required:false,attempt:state.generation,
                result:"done".into(),journal:Some(Vec::new()),archived_journal:None});
        }
        let bytes=blackchpok_encode_paged(&state,&q.cold,&[]).unwrap();
        q.blackchpok_publish_state(state,bytes).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("next",true,&["first"])).unwrap();
        assert!(blackchpok_test_row(&q,0).journal.is_none());
        assert_eq!(blackchpok_test_row(&q,0).blackchpok_journal_summary().unwrap().confirmed_effect,1);
        assert_eq!(q.blackchpok_read_display_receipts(&ticket).unwrap(),exact);
        assert_eq!(q.blackchpok_edit_receipt(&ticket,[1;16]).unwrap(),exact[0]);
        let stub=BlackChpokQueueState{generation:q.state.generation,paused:false,tasks:vec![blackchpok_test_row(&q,0)]};
        assert!(blackchpok_encode_segmented_external(&stub,&BlackChpokColdCatalog::new(),true).is_err());
        let path=blackchpok_page_path(&root.0,&q.pages.as_ref().unwrap()[0]);
        let original=fs::read(&path).unwrap();
        fs::write(&path,b"damaged").unwrap();
        assert!(q.blackchpok_read_display_receipts(&ticket).is_err());
        assert!(q.blackchpok_reserve("chat","trusted-root").is_err());
        drop(q);
        fs::write(&path,original).unwrap();
        let mut q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        assert!(blackchpok_test_row(&q,0).journal.is_none());
        assert_eq!(q.blackchpok_read_display_receipts(&ticket).unwrap(),exact);
        let t=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        assert_eq!(t.id,"next");
        drop(q);
        let q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        assert!(q.blackchpok_tasks().last().unwrap().recovery_required);
        assert_eq!(q.blackchpok_read_display_receipts(&ticket).unwrap(),exact);
    }

    #[test]
    fn blackchpok_projected_graph_rejects_missing_cross_page_prerequisite(){
        let root=BlackChpokTemp::blackchpok_new();
        let first=BlackChpokTask{spec:blackchpok_spec("first",true,&[]),status:BlackChpokTaskStatus::Done,
            recovery_required:false,attempt:1,result:"one".into(),journal:Some(Vec::new()),archived_journal:None};
        let second=BlackChpokTask{spec:blackchpok_spec("second",true,&["missing"]),status:BlackChpokTaskStatus::Done,
            recovery_required:false,attempt:2,result:"two".into(),journal:Some(Vec::new()),archived_journal:None};
        let state=BlackChpokQueueState{generation:2,paused:false,tasks:vec![first,second]};
        let cold=BlackChpokColdCatalog::new();
        // The independent page codec permits external references, so
        // construct a structurally valid root with an invalid global edge.
        let pages=vec![blackchpok_publish_metadata_page(&root.0,&state,&cold,0,1).unwrap(),
            blackchpok_publish_metadata_page(&root.0,&state,&cold,1,2).unwrap()];
        let mut projected=state.clone();
        let mut locators=Vec::new();
        blackchpok_release_page_results(&mut projected.tasks[..1],&cold,0,&mut locators).unwrap();
        blackchpok_release_page_results(&mut projected.tasks[1..],&cold,1,&mut locators).unwrap();
        let raw=blackchpok_encode_paged(&projected,&cold,&pages).unwrap();
        fs::write(root.0.join(BLACKCHPOK_SNAPSHOT),&raw).unwrap();
        assert!(BlackChpokNativeQueue::blackchpok_open(&root.0).is_err());
        assert_eq!(fs::read(root.0.join(BLACKCHPOK_SNAPSHOT)).unwrap(),raw);
    }

    #[test]
    fn blackchpok_archived_checkpoint_catalog_is_nonresident_and_exact(){
        let root=BlackChpokTemp::blackchpok_new();
        let mut q=BlackChpokNativeQueue::blackchpok_open_paged(&root.0).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("first",true,&[])).unwrap();
        let ticket=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        let result="verified archived result Україна ".repeat(220);
        q.blackchpok_settle_verified(&ticket,BlackChpokVerifiedOutcome::Completed,result.clone()).unwrap();
        let exact=q.state.tasks[0].clone();
        let checkpoint=q.blackchpok_publish_checkpoint(&exact).unwrap();
        let mut state=q.state.clone();
        state.tasks[0].result.clear();
        let mut catalog=BlackChpokColdCatalog::new();
        catalog.insert("first".into(),checkpoint);
        let n=BLACKCHPOK_METADATA_PAGE_ROWS+BLACKCHPOK_HOT_TAIL;
        for i in 1..n{
            state.generation+=1;
            state.tasks.push(BlackChpokTask{spec:blackchpok_spec(&format!("cold_tail_{i}"),true,&["first"]),
                status:BlackChpokTaskStatus::Done,recovery_required:false,attempt:state.generation,
                result:"done".into(),journal:Some(Vec::new()),archived_journal:None});
        }
        let bytes=blackchpok_encode_paged(&state,&catalog,&[]).unwrap();
        q.blackchpok_publish_state(state,bytes).unwrap();
        q.cold=catalog;
        assert_eq!(q.cold.len(),1);
        q.blackchpok_enqueue(blackchpok_spec("dependent",true,&["first"])).unwrap();
        assert_eq!(q.archived_count,BLACKCHPOK_METADATA_PAGE_ROWS);
        assert!(q.cold.is_empty());
        assert!(q.blackchpok_read_frozen_page(0).unwrap().1.contains_key("first"));
        let oldest=q.blackchpok_display_page(q.blackchpok_task_count().div_ceil(32)-1).unwrap();
        assert_eq!(oldest.last().unwrap().result_len,result.len());
        assert_eq!(q.blackchpok_read_archive_ticket(&ticket,true).unwrap(),exact);
        assert_eq!(q.state.tasks.len(),BLACKCHPOK_HOT_TAIL+1);
        drop(q);
        let mut q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        assert!(q.cold.is_empty());
        assert_eq!(q.blackchpok_read_display_result(&ticket).unwrap(),result);
        let path=q.blackchpok_checkpoint_path(ticket.attempt);
        let original=fs::read(&path).unwrap();
        fs::write(&path,b"damaged checkpoint").unwrap();
        assert!(q.blackchpok_read_display_result(&ticket).is_err());
        assert!(q.blackchpok_reserve("chat","trusted-root").is_err());
        assert_eq!(fs::read(&path).unwrap(),b"damaged checkpoint");
        drop(q);
        assert!(BlackChpokNativeQueue::blackchpok_open(&root.0).is_err());
        fs::write(&path,original).unwrap();
        let mut q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        assert_eq!(q.blackchpok_read_display_result(&ticket).unwrap(),result);
        let t=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        assert_eq!(t.id,"dependent");
        q.blackchpok_settle_verified(&t,BlackChpokVerifiedOutcome::Completed,"done".into()).unwrap();
        assert!(q.cold.is_empty());
    }

    #[test]
    fn blackchpok_goal_projection_keeps_exact_recall_and_plan_admission(){
        let root=BlackChpokTemp::blackchpok_new();
        let mut state=BlackChpokQueueState{generation:2,paused:false,tasks:Vec::new()};
        for (i,goal) in ["Alpha Україна","  distinct historical objective  "].iter().enumerate(){
            let mut spec=blackchpok_spec(&format!("goal_{i}"),true,&[]);
            spec.goal=goal.to_string();
            state.tasks.push(BlackChpokTask{spec,status:BlackChpokTaskStatus::Done,recovery_required:false,
                attempt:i as u64+1,result:"accepted".into(),journal:Some(Vec::new()),archived_journal:None});
        }
        let cold=BlackChpokColdCatalog::new();
        let pages=vec![blackchpok_publish_metadata_page(&root.0,&state,&cold,0,2).unwrap()];
        let bytes=blackchpok_encode_paged(&state,&cold,&pages).unwrap();
        fs::write(root.0.join(BLACKCHPOK_SNAPSHOT),bytes).unwrap();
        let mut q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        assert!(q.state.tasks.is_empty());
        assert!(q.blackchpok_display_page(0).unwrap().iter().all(|r|r.task.spec.goal.capacity()==0));
        let terms=std::collections::BTreeSet::from(["україна".to_owned()]);
        let mut matched=Vec::new();
        q.blackchpok_visit_recall_goals("chat","trusted-root",&terms,|i,_,goal,result,metadata|{assert!(result.is_empty());assert_eq!(metadata,(true,8,true));matched.push((i,goal.to_owned()));}).unwrap();
        assert_eq!(matched,vec![(0,"Alpha Україна".to_owned()),(1,"  distinct historical objective  ".to_owned())]);
        let mut absent=Vec::new();
        q.blackchpok_visit_recall_goals("chat","trusted-root",&std::collections::BTreeSet::new(),
            |i,_,goal,_,_|absent.push((i,goal.to_owned()))).unwrap();
        assert_eq!(absent,vec![(0,String::new()),(1,String::new())]);
        q.blackchpok_enqueue(blackchpok_spec("plan",true,&[])).unwrap();
        let ticket=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        assert!(q.blackchpok_plan_specs(&ticket,&["distinct historical objective".into()]).is_err());
        assert!(q.blackchpok_plan_specs(&ticket,&["unique next objective".into()]).is_ok());
        let path=blackchpok_page_path(&q.root,&pages[0]);
        let raw=fs::read(&path).unwrap();
        fs::write(&path,b"damaged").unwrap();
        assert!(q.blackchpok_plan_specs(&ticket,&["distinct historical objective".into()]).is_err());
        assert!(q.blackchpok_visit_recall_goals("chat","trusted-root",&terms,|_,_,_,_,_|{}).is_err());
        assert!(q.blackchpok_visit_recall_goals("chat","trusted-root",&std::collections::BTreeSet::new(),|_,_,_,_,_|{}).is_err());
        assert_eq!(fs::read(&path).unwrap(),b"damaged");
        fs::write(&path,raw).unwrap();
    }
    #[test]
    fn blackchpok_checkpoint_rejects_unsettled_and_truncated_rows(){
        let root=BlackChpokTemp::blackchpok_new();
        let mut q=BlackChpokNativeQueue::blackchpok_open(&root.0).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("job",true,&[])).unwrap();
        let t=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        assert!(blackchpok_checkpoint_bytes(&q.blackchpok_tasks()[0]).is_err());
        q.blackchpok_settle_verified(&t,BlackChpokVerifiedOutcome::Completed,"done".into()).unwrap();
        let bytes=blackchpok_checkpoint_bytes(&q.blackchpok_tasks()[0]).unwrap();
        for n in 0..bytes.len(){assert!(blackchpok_decode_checkpoint(&bytes[..n]).is_err());}
    }
    #[test]
    fn blackchpok_codec_preserves_unicode_and_rejects_every_truncation() {
        let state=BlackChpokQueueState { generation:1, paused:true, tasks:vec![BlackChpokTask {
            spec:blackchpok_spec("job",true,&[]), status:BlackChpokTaskStatus::Pending, recovery_required:false,
            attempt:0, result:"результат".into(), journal:None,archived_journal:None,
        }]};
        let raw=blackchpok_encode(&state).unwrap();
        assert_eq!(blackchpok_decode(&raw).unwrap(),state);
        for n in 0..raw.len() { assert!(blackchpok_decode(&raw[..n]).is_err()); }
        let mut bad=raw; bad[BLACKCHPOK_MAGIC.len()+1]^=1;
        assert!(blackchpok_decode(&bad).is_err());
    }
    #[test]
    fn blackchpok_operation_claim_is_durable_and_recovery_never_replays() {
        let tmp = BlackChpokTemp::blackchpok_new();
        let mut q = BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("job",true,&[])).unwrap();
        let ticket = q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        let claim = q.blackchpok_begin_operation(&ticket,[1;16],[2;16]).unwrap();
        assert!(q.blackchpok_begin_operation(&ticket,[1;16],[2;16]).is_err());
        assert!(q.blackchpok_begin_operation(&ticket,[3;16],[4;16]).is_err());
        assert!(q.blackchpok_settle_verified(&ticket,BlackChpokVerifiedOutcome::Completed,String::new()).is_err());
        drop(q);
        let mut q = BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        assert_eq!(q.blackchpok_tasks()[0].blackchpok_journal_summary().unwrap().pending,1);
        assert!(q.blackchpok_reserve("chat","trusted-root").unwrap().is_none());
        assert!(q.blackchpok_finish_operation(claim,BlackChpokOperationOutcome::ConfirmedEffect([5;16])).is_err());
        assert!(q.blackchpok_reconcile_operation(&ticket,[1;16],[9;16],BlackChpokOperationOutcome::ConfirmedEffect([5;16])).is_err());
        q.blackchpok_reconcile_operation(&ticket,[1;16],[2;16],BlackChpokOperationOutcome::ConfirmedEffect([5;16])).unwrap();
        assert!(q.blackchpok_settle_verified(&ticket,BlackChpokVerifiedOutcome::NoEffects,String::new()).is_err());
        q.blackchpok_settle_verified(&ticket,BlackChpokVerifiedOutcome::Completed,"verified".into()).unwrap();
        drop(q);
        let q = BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        assert_eq!(q.blackchpok_tasks()[0].blackchpok_receipts().unwrap()[0].evidence,Some([5;16]));
        assert_eq!(q.blackchpok_tasks()[0].status,BlackChpokTaskStatus::Done);
    }

    #[test]
    fn blackchpok_uncertain_operation_fences_and_no_effect_retry_requires_reconciliation() {
        let tmp = BlackChpokTemp::blackchpok_new();
        let mut q = BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("job",true,&[])).unwrap();
        let ticket = q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        let claim = q.blackchpok_begin_operation(&ticket,[1;16],[2;16]).unwrap();
        q.blackchpok_finish_operation(claim,BlackChpokOperationOutcome::Uncertain).unwrap();
        assert!(q.blackchpok_tasks()[0].recovery_required);
        assert!(q.blackchpok_settle_verified(&ticket,BlackChpokVerifiedOutcome::NoEffects,String::new()).is_err());
        assert!(q.blackchpok_reconcile_operation(&ticket,[1;16],[2;16],BlackChpokOperationOutcome::ConfirmedNoEffect([0;16])).is_err());
        q.blackchpok_reconcile_operation(&ticket,[1;16],[2;16],BlackChpokOperationOutcome::ConfirmedNoEffect([6;16])).unwrap();
        q.blackchpok_settle_verified(&ticket,BlackChpokVerifiedOutcome::NoEffects,String::new()).unwrap();
        let next = q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        assert_ne!(ticket.attempt,next.attempt);
        assert!(q.blackchpok_begin_operation(&ticket,[3;16],[4;16]).is_err());
        assert_eq!(q.blackchpok_tasks()[0].blackchpok_receipts().unwrap().len(),0);
    }

    #[test]
    fn blackchpok_legacy_active_snapshot_is_not_an_empty_verified_journal() {
        let tmp = BlackChpokTemp::blackchpok_new();
        let mut raw = BLACKCHPOK_MAGIC_V1.to_vec();
        for n in [1,0,1] { blackchpok_put_num(&mut raw,n).unwrap(); }
        for text in ["job","chat","trusted-root","old goal",""] { blackchpok_put_text(&mut raw,text).unwrap(); }
        // from_user, active, recovery_required, attempt, dependency count.
        for n in [1,1,0,1,0] { blackchpok_put_num(&mut raw,n).unwrap(); }
        let sum = blackchpok_checksum(&raw); blackchpok_put_num(&mut raw,sum).unwrap();
        fs::write(tmp.0.join(BLACKCHPOK_SNAPSHOT),&raw).unwrap();
        let mut q = BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        assert!(q.blackchpok_tasks()[0].recovery_required);
        assert!(q.blackchpok_tasks()[0].blackchpok_receipts().is_none());
        let ticket = q.blackchpok_tasks()[0].blackchpok_ticket();
        assert!(q.blackchpok_settle_verified(&ticket,BlackChpokVerifiedOutcome::NoEffects,String::new()).is_err());
        assert!(q.blackchpok_reserve("chat","trusted-root").unwrap().is_none());
        assert!(fs::read(tmp.0.join(BLACKCHPOK_SNAPSHOT)).unwrap().starts_with(BLACKCHPOK_MAGIC));
    }

    #[test]
    fn blackchpok_invalid_graph_and_conflicting_chat_scope_do_not_publish() {
        let tmp = BlackChpokTemp::blackchpok_new();
        let mut q = BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("a",true,&[])).unwrap();
        let before = fs::read(tmp.0.join(BLACKCHPOK_SNAPSHOT)).unwrap();
        let mut other = blackchpok_spec("b",true,&[]);
        other.workspace = "different".into();
        assert!(q.blackchpok_enqueue(other).is_err());
        assert_eq!(fs::read(tmp.0.join(BLACKCHPOK_SNAPSHOT)).unwrap(),before);
        let mut corrupt = q.state.clone();
        corrupt.tasks[0].spec.dependencies.push("missing".into());
        assert!(blackchpok_encode(&corrupt).is_err());
    }

    #[test]
    fn blackchpok_subprocess_crash_leaves_marker_but_os_releases_writer() {
        use std::process::Command;
        let tmp = BlackChpokTemp::blackchpok_new();
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "blackchpok_queue::blackchpok_tests::blackchpok_crash_child", "--nocapture"])
            .env("CHPOK_QUEUE_CRASH_TEST_ROOT", &tmp.0)
            .status().unwrap();
        assert_eq!(status.code(), Some(17));
        assert_eq!(fs::read(tmp.0.join(BLACKCHPOK_LOCK)).unwrap(), BLACKCHPOK_LOCK_MARKER);
        let mut q = BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        assert_eq!(q.blackchpok_tasks()[0].status, BlackChpokTaskStatus::Paused);
        assert!(q.blackchpok_tasks()[0].recovery_required);
        assert_eq!(q.blackchpok_tasks()[0].blackchpok_journal_summary().unwrap().pending, 1);
        assert!(q.blackchpok_reserve("chat","trusted-root").unwrap().is_none());
        assert!(BlackChpokNativeQueue::blackchpok_open(&tmp.0).is_err());
        drop(q);
        assert_eq!(fs::read(tmp.0.join(BLACKCHPOK_LOCK)).unwrap(), BLACKCHPOK_LOCK_MARKER);
    }

    #[test]
    fn blackchpok_crash_child() {
        let Some(root) = std::env::var_os("CHPOK_QUEUE_CRASH_TEST_ROOT") else { return; };
        let mut q = BlackChpokNativeQueue::blackchpok_open(Path::new(&root)).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("job",true,&[])).unwrap();
        let ticket = q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        let _claim = q.blackchpok_begin_operation(&ticket,[1;16],[2;16]).unwrap();
        // Deliberately skip all destructors; the OS must release the lease.
        std::process::exit(17);
    }

    #[test]
    fn blackchpok_legacy_empty_writer_is_never_automatically_removed() {
        let tmp = BlackChpokTemp::blackchpok_new();
        File::create(tmp.0.join(BLACKCHPOK_LOCK)).unwrap();
        assert!(BlackChpokNativeQueue::blackchpok_open(&tmp.0).is_err());
        assert_eq!(fs::read(tmp.0.join(BLACKCHPOK_LOCK)).unwrap(), b"");
    }

    #[test]
    fn blackchpok_reviewed_stage_recovery_archives_and_pauses_before_dispatch() {
        let tmp = BlackChpokTemp::blackchpok_new();
        let mut q = BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("job",true,&[])).unwrap();
        let ticket = q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        let _claim = q.blackchpok_begin_operation(&ticket,[1;16],[2;16]).unwrap();
        drop(q);
        let committed = fs::read(tmp.0.join(BLACKCHPOK_SNAPSHOT)).unwrap();
        let staged = b"partial staged write";
        fs::write(tmp.0.join(BLACKCHPOK_STAGED), staged).unwrap();
        fs::write(tmp.0.join(BLACKCHPOK_RECOVERY_STAGE), b"prior interrupted review").unwrap();
        assert!(BlackChpokNativeQueue::blackchpok_open(&tmp.0).is_err());
        let review = BlackChpokNativeQueue::blackchpok_inspect_staged(&tmp.0).unwrap();
        assert_eq!(review.staged_generation, None);
        fs::write(tmp.0.join(BLACKCHPOK_STAGED), b"changed after review").unwrap();
        assert!(BlackChpokNativeQueue::blackchpok_recover_reviewed_stage(review).is_err());
        assert_eq!(fs::read(tmp.0.join(BLACKCHPOK_SNAPSHOT)).unwrap(), committed);
        fs::write(tmp.0.join(BLACKCHPOK_STAGED), staged).unwrap();
        let review = BlackChpokNativeQueue::blackchpok_inspect_staged(&tmp.0).unwrap();
        let mut q = BlackChpokNativeQueue::blackchpok_recover_reviewed_stage(review).unwrap();
        assert!(q.blackchpok_paused());
        assert!(q.blackchpok_tasks()[0].recovery_required);
        assert_eq!(q.blackchpok_tasks()[0].blackchpok_journal_summary().unwrap().pending,1);
        assert!(q.blackchpok_reserve("chat","trusted-root").unwrap().is_none());
        assert!(!tmp.0.join(BLACKCHPOK_STAGED).exists());
        assert!(!tmp.0.join(BLACKCHPOK_RECOVERY_STAGE).exists());
        let archived = tmp.0.join(format!("blackchpok_queue.blackchpok_archive.staged.{:016x}",blackchpok_checksum(staged)));
        assert_eq!(fs::read(archived).unwrap(),staged);
        drop(q);
        assert!(BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap().blackchpok_paused());
    }

    #[test]
    fn blackchpok_recovery_does_not_invent_missing_committed_state() {
        let tmp = BlackChpokTemp::blackchpok_new();
        fs::write(tmp.0.join(BLACKCHPOK_STAGED),b"only candidate").unwrap();
        assert!(BlackChpokNativeQueue::blackchpok_inspect_staged(&tmp.0).is_err());
        assert!(!tmp.0.join(BLACKCHPOK_SNAPSHOT).exists());
        assert_eq!(fs::read(tmp.0.join(BLACKCHPOK_STAGED)).unwrap(),b"only candidate");
    }

    #[test]
    fn blackchpok_digest_claim_survives_restart_and_rejects_foreign_evidence(){
        let tmp=BlackChpokTemp::blackchpok_new();
        let mut q=BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        q.blackchpok_enqueue(blackchpok_spec("job",true,&[])).unwrap();
        let t=q.blackchpok_reserve("chat","trusted-root").unwrap().unwrap();
        assert!(q.blackchpok_begin_edit_operation(&t,[1;16],[2;16],[0;32]).is_err());
        let claim=q.blackchpok_begin_edit_operation(&t,[1;16],[2;16],[3;32]).unwrap();
        assert!(q.blackchpok_finish_operation(claim,BlackChpokOperationOutcome::ConfirmedEffect([9;16])).is_err());
        drop(q);
        let mut q=BlackChpokNativeQueue::blackchpok_open(&tmp.0).unwrap();
        assert_eq!(q.blackchpok_edit_receipt(&t,[1;16]).unwrap().evidence_sha256,Some([3;32]));
        assert!(q.blackchpok_tasks()[0].recovery_required);
        q.blackchpok_reconcile_operation(&t,[1;16],[2;16],BlackChpokOperationOutcome::ConfirmedEffect([1;16])).unwrap();
        assert_eq!(q.blackchpok_edit_receipt(&t,[1;16]).unwrap().evidence_sha256,Some([3;32]));
    }
    #[test]
    fn blackchpok_v2_receipt_never_invents_sha256(){
        let mut raw=BLACKCHPOK_MAGIC_V2.to_vec();
        for n in [1,0,1]{blackchpok_put_num(&mut raw,n).unwrap();}
        for s in ["job","chat","trusted-root","goal",""]{blackchpok_put_text(&mut raw,s).unwrap();}
        for n in [1,2,0,1,0,1,1]{blackchpok_put_num(&mut raw,n).unwrap();}
        raw.extend_from_slice(&[1;16]);raw.extend_from_slice(&[2;16]);
        for n in [1,1]{blackchpok_put_num(&mut raw,n).unwrap();}
        raw.extend_from_slice(&[1;16]);
        let sum=blackchpok_checksum(&raw);blackchpok_put_num(&mut raw,sum).unwrap();
        let state=blackchpok_decode(&raw).unwrap();
        assert_eq!(state.tasks[0].blackchpok_receipts().unwrap()[0].evidence_sha256,None);
        assert_eq!(blackchpok_decode(&blackchpok_encode(&state).unwrap()).unwrap(),state);
    }
}
