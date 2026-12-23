//! Native queue persistence candidate, isolated from legacy queue.json.
//! Single cooperative writer in a trusted local profile directory. No tool
//! execution or Guardian authorization here. Durable operation claims and
//! receipts are local bookkeeping, not independent evidence of external effects.
//! OS-managed writer lifetime, Unix directory fsync and Windows write-through
//! replacement. Physical power-loss guarantees still require hardware tests.
#![forbid(unsafe_code)]

use crate::autonomous_policy::{next_ready, QueueGate, QueueTask, TaskStatus};
use crate::native_durable::{lock_writer, unlock_writer, publish_replace, sync_directory, writer_options};
use std::{collections::HashSet, fs::{self, File, OpenOptions}, io::{self, Read, Write},
    path::{Path, PathBuf}};

const MAGIC_V1: &[u8] = b"BCNQUEUE1";
const MAGIC: &[u8] = b"BCNQUEUE2";
const MAX_OPERATIONS: usize = 4096;
const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_TASKS: usize = 16384;
const MAX_FIELD: usize = 1024 * 1024;
const MAX_ID: usize = 256;
const MAX_DEPS: usize = 8192;
const SNAPSHOT: &str = "native-queue.v1";
const STAGED: &str = "native-queue.v1.staged";
const LOCK: &str = "native-queue.v1.writer";
const LOCK_MARKER: &[u8] = b"BCNQUEUE-OS-LEASE-1\n";
const RECOVERY_STAGE: &str = "native-queue.v1.recovery";

fn invalid(msg: &'static str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, msg) }
fn denied(msg: &'static str) -> io::Error { io::Error::new(io::ErrorKind::PermissionDenied, msg) }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewTask {
    pub id: String,
    pub chat_id: String,
    /// Canonical workspace identity supplied by the trusted caller.
    pub workspace: String,
    pub goal: String,
    pub from_user: bool,
    pub dependencies: Vec<String>,
}

/// Trusted host's exact preimage for a not-yet-started plan step.
/// Never supplied as an authorized command by the model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlackchpokPendingRevision {
    pub id: String,
    pub expected_goal: String,
    pub revised_goal: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    pub spec: NewTask,
    pub status: TaskStatus,
    pub recovery_required: bool,
    pub attempt: u64,
    pub result: String,
    // None denotes legacy/uninitialized evidence, never an empty verified journal.
    journal: Option<Vec<OperationReceipt>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ticket {
    pub id: String,
    pub chat_id: String,
    pub workspace: String,
    pub attempt: u64,
}

/// Opaque locally bound identity; the trusted host assigns it to an exact
/// Guardian-approved operation. Never use model arguments, paths or secrets.
pub type OperationId = [u8; 16];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationState { Pending, ConfirmedEffect, ConfirmedNoEffect, Uncertain }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationReceipt {
    pub id: OperationId,
    pub binding: OperationId,
    pub state: OperationState,
    pub evidence: Option<OperationId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationClaim {
    ticket: Ticket,
    id: OperationId,
    binding: OperationId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationOutcome {
    ConfirmedEffect(OperationId),
    ConfirmedNoEffect(OperationId),
    Uncertain,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JournalSummary {
    pub pending: usize,
    pub confirmed_effect: usize,
    pub confirmed_no_effect: usize,
    pub uncertain: usize,
}
impl JournalSummary {
    fn resolved(self) -> bool { self.pending == 0 && self.uncertain == 0 }
}
fn opaque(id: &OperationId) -> bool { id.iter().any(|&b| b != 0) }
impl OperationReceipt {
    fn valid(&self) -> bool {
        opaque(&self.id) && opaque(&self.binding) && match self.state {
            OperationState::Pending | OperationState::Uncertain => self.evidence.is_none(),
            _ => self.evidence.as_ref().is_some_and(opaque),
        }
    }
}

impl Task {
    pub fn receipts(&self) -> Option<&[OperationReceipt]> { self.journal.as_deref() }
    pub fn journal_summary(&self) -> Option<JournalSummary> {
        let mut s = JournalSummary::default();
        for receipt in self.receipts()? {
            match receipt.state {
                OperationState::Pending => s.pending += 1,
                OperationState::ConfirmedEffect => s.confirmed_effect += 1,
                OperationState::ConfirmedNoEffect => s.confirmed_no_effect += 1,
                OperationState::Uncertain => s.uncertain += 1,
            }
        }
        Some(s)
    }
    fn ticket(&self) -> Ticket {
        Ticket { id: self.spec.id.clone(), chat_id: self.spec.chat_id.clone(),
            workspace: self.spec.workspace.clone(), attempt: self.attempt }
    }
}

/// Evidence from the trusted journal verifier, never from model output.
/// This type is a contract, not cryptographic authentication.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerifiedOutcome { Completed, NoEffects, FailedSettled }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct State { generation: u64, paused: bool, tasks: Vec<Task> }

fn valid_id(s: &str) -> bool { !s.trim().is_empty() && s.len() <= MAX_ID }
fn valid_spec(s: &NewTask) -> bool {
    valid_id(&s.id) && valid_id(&s.chat_id)
        && !s.workspace.trim().is_empty() && s.workspace.len() <= MAX_FIELD
        && !s.goal.trim().is_empty() && s.goal.len() <= MAX_FIELD
        && s.dependencies.len() <= MAX_DEPS
        && s.dependencies.iter().all(|d| valid_id(d) && d != &s.id)
        && s.dependencies.iter().collect::<HashSet<_>>().len() == s.dependencies.len()
}
fn validate(state: &State) -> io::Result<()> {
    if state.tasks.len() > MAX_TASKS { return Err(invalid("Queue bounds")); }
    use std::collections::HashMap;
    let mut ids: HashMap<&str, (&str, &str)> = HashMap::new();
    let mut chats: HashMap<&str, &str> = HashMap::new();
    let mut active = 0;
    for t in &state.tasks {
        if !valid_spec(&t.spec) || ids.contains_key(t.spec.id.as_str()) || t.result.len() > MAX_FIELD
            || t.attempt > state.generation
            || (t.attempt == 0 && (t.status == TaskStatus::Active || t.recovery_required))
            || (t.recovery_required && t.status != TaskStatus::Paused)
        { return Err(invalid("Invalid queue task")); }
        // The enqueue contract admits only existing, same-scope prerequisites.
        // Validate the persisted graph too, rather than trusting its checksum.
        let scope = (t.spec.chat_id.as_str(), t.spec.workspace.as_str());
        if t.spec.dependencies.iter().any(|d| ids.get(d.as_str()).copied() != Some(scope)) {
            return Err(invalid("Invalid persisted prerequisite"));
        }
        if chats.insert(scope.0, scope.1).is_some_and(|old| old != scope.1) {
            return Err(invalid("Conflicting persisted workspace"));
        }
        ids.insert(t.spec.id.as_str(), scope);
        if let Some(journal) = &t.journal {
            if t.attempt == 0 || journal.len() > MAX_OPERATIONS
                || journal.iter().any(|r| !r.valid())
                || journal.iter().map(|r| r.id).collect::<HashSet<_>>().len() != journal.len()
            { return Err(invalid("Invalid operation journal")); }
            let summary = t.journal_summary().unwrap();
            if summary.pending + summary.uncertain > 1
                || (!summary.resolved() && t.status != TaskStatus::Active && !t.recovery_required)
                || (t.status == TaskStatus::Pending && summary.confirmed_effect != 0)
            { return Err(invalid("Invalid journal lifecycle")); }
        }
        if t.status == TaskStatus::Active { active += 1; }
    }
    if active > 1 { return Err(invalid("Multiple active tasks")); }
    Ok(())
}

// Integrity check for accidental storage corruption, not authentication.
pub(crate) fn blackchpok_checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100000001b3))
}
fn put_num(out: &mut Vec<u8>, n: u64) -> io::Result<()> {
    if out.len() > MAX_BYTES - 8 { return Err(invalid("Queue bytes")); }
    out.extend_from_slice(&n.to_le_bytes()); Ok(())
}
fn put_text(out: &mut Vec<u8>, s: &str) -> io::Result<()> {
    if s.len() > MAX_FIELD { return Err(invalid("Queue field")); }
    put_num(out, s.len() as u64)?;
    if s.len() > MAX_BYTES - out.len() { return Err(invalid("Queue bytes")); }
    out.extend_from_slice(s.as_bytes()); Ok(())
}
fn status_code(s: TaskStatus) -> u64 {
    match s { TaskStatus::Pending => 0, TaskStatus::Active => 1, TaskStatus::Done => 2,
        TaskStatus::Failed => 3, TaskStatus::Paused => 4, TaskStatus::Cancelled => 5 }
}
fn encode(state: &State) -> io::Result<Vec<u8>> {
    validate(state)?;
    let mut out = MAGIC.to_vec();
    put_num(&mut out, state.generation)?;
    put_num(&mut out, u64::from(state.paused))?;
    put_num(&mut out, state.tasks.len() as u64)?;
    for t in &state.tasks {
        for s in [&t.spec.id, &t.spec.chat_id, &t.spec.workspace, &t.spec.goal, &t.result] {
            put_text(&mut out, s)?;
        }
        put_num(&mut out, u64::from(t.spec.from_user))?;
        put_num(&mut out, status_code(t.status))?;
        put_num(&mut out, u64::from(t.recovery_required))?;
        put_num(&mut out, t.attempt)?;
        put_num(&mut out, t.spec.dependencies.len() as u64)?;
        for dep in &t.spec.dependencies { put_text(&mut out, dep)?; }
        put_num(&mut out, u64::from(t.journal.is_some()))?;
        if let Some(journal) = &t.journal {
            put_num(&mut out, journal.len() as u64)?;
            for receipt in journal {
                // Fixed-width opaque identifiers only.
                if out.len() > MAX_BYTES - 64 { return Err(invalid("Queue bytes")); }
                out.extend_from_slice(&receipt.id);
                out.extend_from_slice(&receipt.binding);
                put_num(&mut out, match receipt.state {
                    OperationState::Pending => 0, OperationState::ConfirmedEffect => 1,
                    OperationState::ConfirmedNoEffect => 2, OperationState::Uncertain => 3,
                })?;
                put_num(&mut out, u64::from(receipt.evidence.is_some()))?;
                if let Some(id) = receipt.evidence { out.extend_from_slice(&id); }
            }
        }
    }
    let sum = checksum(&out);
    put_num(&mut out, sum)?;
    Ok(out)
}
struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        if n > self.0.len() { return Err(invalid("Truncated queue")); }
        let (head, tail) = self.0.split_at(n); self.0 = tail; Ok(head)
    }
    fn num(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn count(&mut self, max: usize) -> io::Result<usize> {
        let n = self.num()?;
        if n > max as u64 { return Err(invalid("Queue count")); } Ok(n as usize)
    }
    fn text(&mut self) -> io::Result<String> {
        let n = self.count(MAX_FIELD)?;
        String::from_utf8(self.take(n)?.to_vec()).map_err(|_| invalid("Queue UTF-8"))
    }
    fn boolean(&mut self) -> io::Result<bool> {
        match self.num()? { 0 => Ok(false), 1 => Ok(true), _ => Err(invalid("Queue bool")) }
    }
}
fn decode(bytes: &[u8]) -> io::Result<State> {
    let legacy = bytes.starts_with(MAGIC_V1);
    if bytes.len() > MAX_BYTES || bytes.len() < MAGIC.len()+32
        || (!legacy && !bytes.starts_with(MAGIC)) {
        return Err(invalid("Queue format"));
    }
    let (body, sum) = bytes.split_at(bytes.len()-8);
    if checksum(body) != u64::from_le_bytes(sum.try_into().unwrap()) { return Err(invalid("Queue checksum")); }
    let mut r = Reader(&body[MAGIC.len()..]);
    let generation = r.num()?;
    let paused = r.boolean()?;
    let count = r.count(MAX_TASKS)?;
    let mut tasks = Vec::with_capacity(count);
    for _ in 0..count {
        let id = r.text()?; let chat_id = r.text()?; let workspace = r.text()?;
        let goal = r.text()?; let result = r.text()?;
        let from_user = r.boolean()?;
        let status = match r.num()? {
            0 => TaskStatus::Pending, 1 => TaskStatus::Active, 2 => TaskStatus::Done,
            3 => TaskStatus::Failed, 4 => TaskStatus::Paused, 5 => TaskStatus::Cancelled,
            _ => return Err(invalid("Queue status")),
        };
        let recovery_required = r.boolean()?; let attempt = r.num()?;
        let n = r.count(MAX_DEPS)?;
        let mut dependencies = Vec::with_capacity(n);
        for _ in 0..n { dependencies.push(r.text()?); }
        let journal = if !legacy && r.boolean()? {
            let count = r.count(MAX_OPERATIONS)?;
            let mut receipts = Vec::with_capacity(count);
            for _ in 0..count {
                let id = r.take(16)?.try_into().unwrap();
                let binding = r.take(16)?.try_into().unwrap();
                let state = match r.num()? {
                    0 => OperationState::Pending, 1 => OperationState::ConfirmedEffect,
                    2 => OperationState::ConfirmedNoEffect, 3 => OperationState::Uncertain,
                    _ => return Err(invalid("Operation state")),
                };
                let evidence = if r.boolean()? { Some(r.take(16)?.try_into().unwrap()) } else { None };
                receipts.push(OperationReceipt { id, binding, state, evidence });
            }
            Some(receipts)
        } else { None };
        tasks.push(Task { spec: NewTask { id, chat_id, workspace, goal, from_user, dependencies },
            status, recovery_required, attempt, result, journal });
    }
    if !r.0.is_empty() { return Err(invalid("Trailing queue data")); }
    let state = State { generation, paused, tasks }; validate(&state)?; Ok(state)
}

pub(crate) fn blackchpok_plain_file(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_file() && !m.file_type().is_symlink() => {
            #[cfg(windows)] {
                use std::os::windows::fs::MetadataExt;
                if m.file_attributes() & 0x400 != 0 { return Err(denied("Queue reparse entry")); }
            }
            #[cfg(unix)] {
                use std::os::unix::fs::MetadataExt;
                if m.nlink() != 1 { return Err(denied("Queue hard link")); }
            }
            Ok(true)
        }
        Ok(_) => Err(denied("Queue path is not a plain file")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}
fn read_snapshot(path: &Path) -> io::Result<Option<Vec<u8>>> {
    if !plain_file(path)? { return Ok(None); }
    let mut bytes = Vec::new();
    File::open(path)?.take((MAX_BYTES+1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES { return Err(invalid("Queue bytes")); }
    Ok(Some(bytes))
}
fn exclusive(path: &Path) -> io::Result<File> {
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
pub(crate) struct WriterLease { _file: File }
impl Drop for WriterLease {
    fn drop(&mut self) { unlock_writer(&self._file); }
}
impl WriterLease {
    fn acquire(root: &Path) -> io::Result<Self> {
        Self::acquire_named(root, LOCK)
    }

    // Same OS-owned lock contract for other native private-profile stores.
    pub(crate) fn acquire_named(root: &Path, name: &str) -> io::Result<Self> {
        let path = root.join(name);
        let (mut file, created) = match writer_options(true).open(&path) {
            Ok(f) => (f, true),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if !plain_file(&path)? { return Err(denied("Queue lease changed")); }
                (writer_options(false).open(&path)?, false)
            }
            Err(e) => return Err(e),
        };
        if !created && file.metadata()?.len() != LOCK_MARKER.len() as u64 {
            // Empty legacy sentinel or interrupted initialization: do not
            // infer that an older writer is dead or remove its lock.
            return Err(denied("Legacy or incomplete writer lease requires review"));
        }
        lock_writer(&file)?;
        if created {
            file.write_all(LOCK_MARKER)?;
            file.sync_all()?;
            sync_directory(root)?;
        } else {
            let mut marker = Vec::new();
            (&mut file).take((LOCK_MARKER.len()+1) as u64).read_to_end(&mut marker)?;
            if marker != LOCK_MARKER { return Err(denied("Unknown queue writer marker")); }
        }
        Ok(Self { _file: file })
    }
}

/// Private local recovery review: raw revisions are deliberately not exposed
/// by Debug or serialization. Review/confirm is a trusted host operation.
pub struct StagedReview {
    root: PathBuf,
    committed: Vec<u8>,
    staged: Vec<u8>,
    recovery: Option<Vec<u8>>,
    pub committed_generation: u64,
    pub staged_generation: Option<u64>,
    pub staged_bytes: usize,
    pub recovery_bytes: Option<usize>,
}

fn profile(root: &Path) -> io::Result<PathBuf> {
    let root = fs::canonicalize(root)?;
    if !root.is_dir() { return Err(denied("Invalid queue profile")); }
    Ok(root)
}

fn absent(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(denied("Staged queue requires reconciliation")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

// Preserve exact bytes before allowing any recovery publication. A collision
// is safe only when the previously archived evidence is byte-for-byte equal.
fn archive(root: &Path, label: &str, bytes: &[u8]) -> io::Result<()> {
    let path = root.join(format!("native-queue.archive.{label}.{:016x}", checksum(bytes)));
    match exclusive(&path) {
        Ok(mut f) => { f.write_all(bytes)?; f.sync_all()?; }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e),
    }
    if read_snapshot(&path)?.as_deref() != Some(bytes) {
        return Err(denied("Recovery archive mismatch"));
    }
    OpenOptions::new().write(true).open(&path)?.sync_all()?;
    sync_directory(root)
}

pub struct NativeQueue {
    root: PathBuf,
    _lease: WriterLease,
    state: State,
    disk: Option<Vec<u8>>,
    fault: bool,
}

impl NativeQueue {
    /// Caller supplies an existing trusted private local profile. The OS
    /// releases a current-format writer after process death, without deleting
    /// the persistent marker. Old/unknown markers require explicit review.
    pub fn open(root: &Path) -> io::Result<Self> {
        let root = profile(root)?;
        let lease = WriterLease::acquire(&root)?;
        Self::open_locked(root, lease)
    }

    fn open_locked(root: PathBuf, lease: WriterLease) -> io::Result<Self> {
        absent(&root.join(STAGED))?;
        absent(&root.join(RECOVERY_STAGE))?;
        let disk = read_snapshot(&root.join(SNAPSHOT))?;
        let state = match &disk { Some(b) => decode(b)?, None => State::default() };
        let mut q = Self { root, _lease: lease, state, disk, fault: false };
        if q.state.tasks.iter().any(|t| t.status == TaskStatus::Active) {
            let mut next = q.state.clone();
            for t in &mut next.tasks {
                if t.status == TaskStatus::Active {
                    t.status = TaskStatus::Paused; t.recovery_required = true;
                }
            }
            q.commit(next)?;
        }
        Ok(q)
    }

    /// Read-only queue content inspection under the same OS writer lock.
    /// An absent/corrupt committed snapshot is NOT automatically reconstructed
    /// from a staged file, since it might lose prior external effects.
    pub fn inspect_staged(root: &Path) -> io::Result<StagedReview> {
        let root = profile(root)?;
        let _lease = WriterLease::acquire(&root)?;
        let committed = read_snapshot(&root.join(SNAPSHOT))?
            .ok_or_else(|| denied("Committed queue missing; offline review required"))?;
        let state = decode(&committed)?;
        let staged = read_snapshot(&root.join(STAGED))?
            .ok_or_else(|| denied("No staged queue to review"))?;
        let recovery = read_snapshot(&root.join(RECOVERY_STAGE))?;
        Ok(StagedReview {
            root, committed, committed_generation: state.generation,
            staged_generation: decode(&staged).ok().map(|s| s.generation),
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
    pub fn recover_reviewed_stage(review: StagedReview) -> io::Result<Self> {
        let root = profile(&review.root)?;
        if root != review.root { return Err(denied("Recovery profile changed")); }
        let lease = WriterLease::acquire(&root)?;
        let snapshot = root.join(SNAPSHOT);
        let stage = root.join(STAGED);
        let recovery = root.join(RECOVERY_STAGE);
        if read_snapshot(&snapshot)?.as_deref() != Some(review.committed.as_slice())
            || read_snapshot(&stage)?.as_deref() != Some(review.staged.as_slice())
            || read_snapshot(&recovery)? != review.recovery
        { return Err(denied("Reviewed queue revisions changed")); }
        let mut state = decode(&review.committed)?;
        state.generation = state.generation.checked_add(1).ok_or_else(|| invalid("Queue generation"))?;
        state.paused = true;
        for task in &mut state.tasks {
            if task.status == TaskStatus::Active {
                task.status = TaskStatus::Paused;
                task.recovery_required = true;
            }
        }
        let bytes = encode(&state)?;
        archive(&root, "committed", &review.committed)?;
        archive(&root, "staged", &review.staged)?;
        if let Some(old) = &review.recovery {
            archive(&root, "recovery", old)?;
            fs::remove_file(&recovery)?;
            sync_directory(&root)?;
        }
        let mut f = exclusive(&recovery)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
        drop(f);
        if read_snapshot(&snapshot)?.as_deref() != Some(review.committed.as_slice())
            || read_snapshot(&stage)?.as_deref() != Some(review.staged.as_slice())
        { return Err(denied("Queue changed during recovery")); }
        publish_replace(&recovery, &snapshot)?;
        if read_snapshot(&snapshot)?.as_deref() != Some(bytes.as_slice()) {
            return Err(invalid("Recovery publication mismatch"));
        }
        OpenOptions::new().write(true).open(&snapshot)?.sync_all()?;
        sync_directory(&root)?;
        if read_snapshot(&stage)?.as_deref() != Some(review.staged.as_slice()) {
            return Err(denied("Stage changed during recovery"));
        }
        fs::remove_file(&stage)?;
        sync_directory(&root)?;
        Self::open_locked(root, lease)
    }

    pub fn tasks(&self) -> &[Task] { &self.state.tasks }
    pub fn storage_fault(&self) -> bool { self.fault }
    pub fn paused(&self) -> bool { self.fault || self.state.paused }

    fn commit(&mut self, mut next: State) -> io::Result<()> {
        if self.fault { return Err(denied("Queue storage fenced")); }
        next.generation = self.state.generation.checked_add(1).ok_or_else(|| invalid("Queue generation"))?;
        let bytes = encode(&next)?;
        let path = self.root.join(SNAPSHOT);
        let stage = self.root.join(STAGED);
        let result = (|| -> io::Result<()> {
            if read_snapshot(&path)? != self.disk { return Err(denied("Queue revision changed")); }
            let mut file = exclusive(&stage)?;
            file.write_all(&bytes)?; file.sync_all()?; drop(file);
            // Existing destination must still be our exact revision.
            if read_snapshot(&path)? != self.disk { return Err(denied("Queue revision changed")); }
            publish_replace(&stage, &path)?;
            // A read-back is necessary even if rename returned success.
            if read_snapshot(&path)?.as_deref() != Some(bytes.as_slice()) {
                return Err(invalid("Queue publication mismatch"));
            }
            OpenOptions::new().write(true).open(&path)?.sync_all()?;
            sync_directory(&self.root)?;
            Ok(())
        })();
        if let Err(e) = result { self.fault = true; return Err(e); }
        self.disk = Some(bytes); self.state = next; Ok(())
    }

    pub fn enqueue(&mut self, spec: NewTask) -> io::Result<()> {
        if !valid_spec(&spec) || self.state.tasks.iter().any(|t| t.spec.id == spec.id) {
            return Err(invalid("Invalid or duplicate task"));
        }
        // New tasks can depend only on existing same-chat, same-workspace tasks.
        // This creates a DAG without deleting or rewriting historical IDs.
        for d in &spec.dependencies {
            if !self.state.tasks.iter().any(|t| &t.spec.id == d && t.spec.chat_id == spec.chat_id
                && t.spec.workspace == spec.workspace) { return Err(invalid("Invalid prerequisite")); }
        }
        let mut next = self.state.clone();
        next.tasks.push(Task { spec, status: TaskStatus::Pending, recovery_required: false,
            attempt: 0, result: String::new(), journal: None });
        self.commit(next)
    }

    /// Admit a user correction and revise only explicitly selected,
    /// never-started agent steps in one durable queue transaction.
    /// Insert the correction ahead of its consumers, preserving the existing
    /// ordered-DAG format, active ticket, journals and unrelated tasks.
    /// The trusted host determines affected steps; no model grants authority.
    pub fn blackchpok_admit_correction(&mut self, correction: NewTask,
        revisions: &[BlackchpokPendingRevision]) -> io::Result<()> {
        self.blackchpok_commit_correction(correction,revisions,None)
    }

    /// Exact active-goal correction at a trusted step boundary. Preserve
    /// the dispatch identity and every settled operation receipt. The
    /// correction remains a durable user task for subsequent verification.
    /// Never mutate an in-flight or uncertain operation.
    pub(crate) fn blackchpok_revise_active_goal(&mut self, ticket:&Ticket,
        expected:&str, revised:&str, correction:NewTask,
        revisions:&[BlackchpokPendingRevision]) -> io::Result<()> {
        self.blackchpok_commit_correction(correction,revisions,Some((ticket,expected,revised)))
    }

    fn blackchpok_commit_correction(&mut self, correction:NewTask,
        revisions:&[BlackchpokPendingRevision], active:Option<(&Ticket,&str,&str)>) -> io::Result<()> {
        if self.fault || self.state.paused { return Err(denied("Queue fenced")); }
        if !correction.from_user || !valid_spec(&correction) || revisions.len()>256
            || self.state.tasks.iter().any(|t| t.spec.id==correction.id) {
            return Err(invalid("Invalid correction"));
        }
        let mut next=self.state.clone();
        if let Some((ticket,expected,revised))=active {
            self.authorize_read_scope(ticket,&correction.workspace)?;
            let index=self.ticket_index(ticket)?;
            let task=&mut next.tasks[index];
            if task.spec.chat_id!=correction.chat_id || task.spec.workspace!=correction.workspace
                || task.spec.goal!=expected || revised==expected || revised.trim().is_empty()
                || revised.len()>MAX_FIELD || revised.contains('\0')
                || !task.journal_summary().is_some_and(|summary|summary.resolved()) {
                return Err(denied("Stale, unresolved or foreign active goal"));
            }
            task.spec.goal=revised.to_owned();
        }
        let mut insertion=next.tasks.len();
        let mut selected=HashSet::new();
        for revision in revisions {
            if !selected.insert(revision.id.as_str()) { return Err(invalid("Duplicate plan revision")); }
            let index=next.tasks.iter().position(|t| t.spec.id==revision.id)
                .ok_or_else(|| invalid("Unknown plan step"))?;
            let task=&mut next.tasks[index];
            if task.spec.chat_id!=correction.chat_id || task.spec.workspace!=correction.workspace
                || task.spec.from_user || task.status!=TaskStatus::Pending || task.attempt!=0
                || task.recovery_required || task.journal.is_some()
                || task.spec.goal!=revision.expected_goal || revision.revised_goal==revision.expected_goal
                || revision.revised_goal.trim().is_empty() || revision.revised_goal.len()>MAX_FIELD
                || task.spec.dependencies.len()>=MAX_DEPS {
                return Err(denied("Stale, started or foreign plan step"));
            }
            task.spec.goal=revision.revised_goal.clone();
            task.spec.dependencies.push(correction.id.clone());
            insertion=insertion.min(index);
        }
        next.tasks.insert(insertion,Task{spec:correction,status:TaskStatus::Pending,
            recovery_required:false,attempt:0,result:String::new(),journal:None});
        // In particular reject a correction depending on one of its consumers
        // or on a later row; do not reorder verified history to hide a cycle.
        validate(&next)?;
        self.commit(next)
    }

    pub fn set_paused(&mut self, paused: bool) -> io::Result<()> {
        let mut next = self.state.clone(); next.paused = paused; self.commit(next)
    }

    /// Returns a dispatch ticket only after durable reservation. The caller
    /// must independently authorize effects via Guardian and operation journal.
    pub fn reserve(&mut self, chat: &str, workspace: &str) -> io::Result<Option<Ticket>> {
        if chat.trim().is_empty() || workspace.trim().is_empty() { return Err(denied("Missing task scope")); }
        let dependencies: Vec<Vec<&str>> = self.state.tasks.iter().map(|t|
            t.spec.dependencies.iter().map(String::as_str).collect()).collect();
        let views: Vec<_> = self.state.tasks.iter().zip(&dependencies).map(|(t, deps)| QueueTask {
            id: &t.spec.id, chat_id: &t.spec.chat_id, status: t.status,
            from_user: t.spec.from_user, recovery_required: t.recovery_required,
            dependencies: deps,
        }).collect();
        let gate = QueueGate { paused: self.state.paused, storage_fault: self.fault,
            recovery_blocked: self.state.tasks.iter().any(|t| t.recovery_required), running: false };
        // A chat must be bound to exactly one workspace while dispatched.
        if self.state.tasks.iter().any(|t| t.spec.chat_id == chat && t.spec.workspace != workspace) {
            return Err(denied("Queue workspace mismatch"));
        }
        let index = next_ready(&views, chat, gate).map_err(invalid)?;
        let Some(index) = index else { return Ok(None); };
        let mut next = self.state.clone();
        let t = &mut next.tasks[index];
        t.status = TaskStatus::Active;
        t.attempt = self.state.generation.checked_add(1).ok_or_else(|| invalid("Queue generation"))?;
        t.result.clear();
        t.journal = Some(Vec::new());
        let ticket = t.ticket();
        self.commit(next)?;
        Ok(Some(ticket))
    }

    fn ticket_index(&self, ticket: &Ticket) -> io::Result<usize> {
        if ticket.attempt == 0 { return Err(denied("Invalid dispatch ticket")); }
        self.state.tasks.iter().position(|t| t.ticket() == *ticket)
            .ok_or_else(|| denied("Stale or foreign dispatch ticket"))
    }

    /// Internal trusted host evidence storage, never a model argument.
    pub(crate) fn evidence_root(&self) -> &Path { &self.root }

    pub(crate) fn edit_receipt(&self, ticket: &Ticket, id: OperationId)
        -> io::Result<OperationReceipt>
    {
        let i = self.ticket_index(ticket)?;
        if self.fault || read_snapshot(&self.root.join(SNAPSHOT))? != self.disk {
            return Err(denied("Queue storage fenced"));
        }
        self.state.tasks[i].receipts().and_then(|rows| rows.iter().find(|r| r.id == id))
            .cloned().ok_or_else(|| denied("Operation evidence unavailable"))
    }

    /// Read-only dispatch must still be bound to the exact live ticket and
    /// current persisted revision. No authority is recovered from model text.
    pub(crate) fn authorize_read_scope(&self, ticket: &Ticket, workspace: &str) -> io::Result<()> {
        let i = self.ticket_index(ticket)?;
        if self.paused() || ticket.workspace != workspace
            || self.state.tasks[i].status != TaskStatus::Active
            || self.state.tasks[i].recovery_required
            || self.state.tasks.iter().any(|t| t.recovery_required)
            || read_snapshot(&self.root.join(SNAPSHOT))? != self.disk
        {
            return Err(denied("Read dispatch fenced"));
        }
        Ok(())
    }

    /// Persist intent BEFORE a side effect. Duplicate IDs, unresolved prior
    /// operations, stale tickets, and a missing legacy journal grant no claim.
    /// The trusted host must bind the opaque IDs to an approved exact call.
    pub fn begin_operation(&mut self, ticket: &Ticket, id: OperationId,
                           binding: OperationId) -> io::Result<OperationClaim> {
        if !opaque(&id) || !opaque(&binding) { return Err(invalid("Invalid operation identity")); }
        let i = self.ticket_index(ticket)?;
        let task = &self.state.tasks[i];
        if self.paused() || task.status != TaskStatus::Active || task.recovery_required {
            return Err(denied("Operation dispatch fenced"));
        }
        let journal = task.receipts().ok_or_else(|| denied("Operation journal unavailable"))?;
        if journal.len() >= MAX_OPERATIONS || journal.iter().any(|r| r.id == id)
            || !task.journal_summary().unwrap().resolved() {
            return Err(denied("Duplicate, unresolved or full operation journal"));
        }
        let mut next = self.state.clone();
        next.tasks[i].journal.as_mut().unwrap().push(OperationReceipt {
            id, binding, state: OperationState::Pending, evidence: None,
        });
        self.commit(next)?;
        Ok(OperationClaim { ticket: ticket.clone(), id, binding })
    }

    /// Record an executor-observed outcome once, for the original live claim.
    /// A timeout or unknown side effect is Uncertain, never NoEffect.
    pub fn finish_operation(&mut self, claim: OperationClaim, outcome: OperationOutcome) -> io::Result<()> {
        let i = self.ticket_index(&claim.ticket)?;
        if self.state.tasks[i].status != TaskStatus::Active { return Err(denied("Operation no longer active")); }
        self.record_outcome(i, claim.id, claim.binding, outcome, false)
    }

    /// Recovery-only reconciliation by the trusted host after independent
    /// current-state verification and worker termination. No model may
    /// manufacture evidence or directly invoke this interface.
    pub fn reconcile_operation(&mut self, ticket: &Ticket, id: OperationId,
                               binding: OperationId, outcome: OperationOutcome) -> io::Result<()> {
        let i = self.ticket_index(ticket)?;
        if !self.state.tasks[i].recovery_required || outcome == OperationOutcome::Uncertain {
            return Err(denied("Verified recovery required"));
        }
        self.record_outcome(i, id, binding, outcome, true)
    }

    fn record_outcome(&mut self, i: usize, id: OperationId, binding: OperationId,
                      outcome: OperationOutcome, recovering: bool) -> io::Result<()> {
        let mut next = self.state.clone();
        let task = &mut next.tasks[i];
        let journal = task.journal.as_mut().ok_or_else(|| denied("Operation journal unavailable"))?;
        let receipt = journal.iter_mut().find(|r| r.id == id && r.binding == binding)
            .ok_or_else(|| denied("Operation binding mismatch"))?;
        if receipt.state != OperationState::Pending
            && !(recovering && receipt.state == OperationState::Uncertain) {
            return Err(denied("Operation already resolved"));
        }
        let (state, evidence) = match outcome {
            OperationOutcome::ConfirmedEffect(id) if opaque(&id) => (OperationState::ConfirmedEffect, Some(id)),
            OperationOutcome::ConfirmedNoEffect(id) if opaque(&id) => (OperationState::ConfirmedNoEffect, Some(id)),
            OperationOutcome::Uncertain => (OperationState::Uncertain, None),
            _ => return Err(invalid("Invalid operation evidence")),
        };
        receipt.state = state;
        receipt.evidence = evidence;
        if state == OperationState::Uncertain {
            task.status = TaskStatus::Paused;
            task.recovery_required = true;
        }
        self.commit(next)
    }

    /// Uncertain worker termination: no automatic replay or new dispatch.
    pub fn interrupt(&mut self, ticket: &Ticket) -> io::Result<()> {
        let i = self.ticket_index(ticket)?;
        if self.state.tasks[i].status != TaskStatus::Active { return Err(denied("Task not active")); }
        let mut next = self.state.clone();
        next.tasks[i].status = TaskStatus::Paused; next.tasks[i].recovery_required = true;
        self.commit(next)
    }

    /// Trusted caller must verify the exact operation journal AND outcome.
    /// A model reply, timeout, or process exit alone is not such evidence.
    /// NoEffects is the only outcome permitting retry after uncertain work.
    pub fn settle_verified(&mut self, ticket: &Ticket, outcome: VerifiedOutcome, result: String) -> io::Result<()> {
        let i = self.ticket_index(ticket)?;
        let current = &self.state.tasks[i];
        if current.status != TaskStatus::Active && !current.recovery_required {
            return Err(denied("Task not active or recovering"));
        }
        let summary = current.journal_summary().ok_or_else(|| denied("Operation journal unavailable"))?;
        if !summary.resolved() || (outcome == VerifiedOutcome::NoEffects && summary.confirmed_effect != 0) {
            return Err(denied("Operation evidence blocks settlement"));
        }
        let mut next = self.state.clone();
        let task = &mut next.tasks[i];
        task.status = match outcome {
            VerifiedOutcome::Completed => TaskStatus::Done,
            VerifiedOutcome::FailedSettled => TaskStatus::Failed,
            VerifiedOutcome::NoEffects => TaskStatus::Pending,
        };
        task.recovery_required = false; task.result = result;
        self.commit(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("chpok-native-queue-{}-{}-{}",
                std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                    .unwrap().as_nanos(), SEQ.fetch_add(1, Ordering::Relaxed)));
            fs::create_dir(&root).unwrap(); Self(root)
        }
    }
    impl Drop for Temp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
    fn spec(id: &str, user: bool, deps: &[&str]) -> NewTask {
        NewTask { id: id.into(), chat_id: "chat".into(), workspace: "trusted-root".into(),
            goal: "Перевірити код".into(), from_user: user,
            dependencies: deps.iter().map(|s| (*s).to_string()).collect() }
    }

    #[test]
    fn durable_priority_dependencies_and_verified_completion() {
        let tmp = Temp::new();
        let mut q = NativeQueue::open(&tmp.0).unwrap();
        q.enqueue(spec("agent",false,&[])).unwrap();
        q.enqueue(spec("user",true,&[])).unwrap();
        q.enqueue(spec("after",true,&["user"])).unwrap();
        let first = q.reserve("chat","trusted-root").unwrap().unwrap();
        assert_eq!(first.id,"user");
        assert!(q.reserve("chat","trusted-root").unwrap().is_none());
        q.settle_verified(&first,VerifiedOutcome::Completed,"verified".into()).unwrap();
        drop(q);
        let mut q = NativeQueue::open(&tmp.0).unwrap();
        assert_eq!(q.tasks()[1].result,"verified");
        assert_eq!(q.reserve("chat","trusted-root").unwrap().unwrap().id,"after");
    }

    #[test]
    fn blackchpok_correction_is_atomic_and_keeps_active_ticket_and_independent_plan() {
        let tmp=Temp::new();let mut q=NativeQueue::open(&tmp.0).unwrap();
        q.enqueue(spec("active",true,&[])).unwrap();
        q.enqueue(spec("affected",false,&["active"])).unwrap();
        q.enqueue(spec("independent",false,&[])).unwrap();
        q.enqueue(spec("consumer",false,&["affected"])).unwrap();
        let ticket=q.reserve("chat","trusted-root").unwrap().unwrap();
        let before=q.tasks().to_vec();
        let change=BlackchpokPendingRevision{id:"affected".into(),
            expected_goal:before[1].spec.goal.clone(),revised_goal:"Corrected contract".into()};
        let bad=BlackchpokPendingRevision{id:"active".into(),
            expected_goal:before[0].spec.goal.clone(),revised_goal:"Invalid active rewrite".into()};
        assert!(q.blackchpok_admit_correction(spec("correction",true,&[]),&[change.clone(),bad]).is_err());
        assert_eq!(q.tasks(),before.as_slice());
        assert!(q.blackchpok_admit_correction(spec("correction",true,&["affected"]),&[change.clone()]).is_err());
        assert_eq!(q.tasks(),before.as_slice());
        let mut wrong=change.clone();wrong.expected_goal="stale".into();
        assert!(q.blackchpok_admit_correction(spec("correction",true,&[]),&[wrong]).is_err());
        assert_eq!(q.tasks(),before.as_slice());
        q.blackchpok_admit_correction(spec("correction",true,&[]),&[change]).unwrap();
        assert_eq!(q.tasks()[0],before[0]);
        assert_eq!(q.tasks()[3],before[2]);assert_eq!(q.tasks()[4],before[3]);
        assert_eq!(q.tasks()[2].spec.goal,"Corrected contract");
        assert_eq!(q.tasks()[2].spec.dependencies,vec!["active".to_owned(),"correction".to_owned()]);
        q.authorize_read_scope(&ticket,"trusted-root").unwrap();
        q.settle_verified(&ticket,VerifiedOutcome::Completed,"verified".into()).unwrap();
        drop(q);
        let mut q=NativeQueue::open(&tmp.0).unwrap();
        let correction=q.reserve("chat","trusted-root").unwrap().unwrap();
        assert_eq!(correction.id,"correction");
        q.settle_verified(&correction,VerifiedOutcome::Completed,"checked correction".into()).unwrap();
        assert_eq!(q.reserve("chat","trusted-root").unwrap().unwrap().id,"affected");
    }

    #[test]
    fn blackchpok_active_correction_refuses_unresolved_effects_and_stale_goals(){
        let tmp=Temp::new();let mut q=NativeQueue::open(&tmp.0).unwrap();
        q.enqueue(spec("active",true,&[])).unwrap();
        let ticket=q.reserve("chat","trusted-root").unwrap().unwrap();
        let expected=q.tasks()[0].spec.goal.clone();
        let _claim=q.begin_operation(&ticket,[1;16],[2;16]).unwrap();
        let before=q.tasks().to_vec();
        assert!(q.blackchpok_revise_active_goal(&ticket,&expected,"new goal",spec("correction",true,&[]),&[]).is_err());
        assert_eq!(q.tasks(),before.as_slice());
        assert!(q.blackchpok_revise_active_goal(&ticket,"stale","new goal",spec("correction",true,&[]),&[]).is_err());
        assert_eq!(q.tasks(),before.as_slice());
        assert!(q.tasks()[0].journal_summary().unwrap().pending>0);
    }

    #[cfg(any(target_os="linux",target_os="macos"))]
    #[test]
    fn explicit_release_even_with_duplicated_descriptor() {
        let tmp = Temp::new();
        let lease = WriterLease::acquire(&tmp.0).unwrap();
        // Model an inherited descriptor that outlives the parent lease.
        let inherited = lease._file.try_clone().unwrap();
        assert!(WriterLease::acquire(&tmp.0).is_err());
        drop(lease);
        let next = WriterLease::acquire(&tmp.0).unwrap();
        drop(inherited);
        assert!(WriterLease::acquire(&tmp.0).is_err());
        drop(next);
        assert!(WriterLease::acquire(&tmp.0).is_ok());
    }

    #[test]
    fn reopen_active_fences_replay_and_rejects_stale_ticket() {
        let tmp = Temp::new();
        let mut q = NativeQueue::open(&tmp.0).unwrap();
        q.enqueue(spec("job",true,&[])).unwrap();
        let ticket = q.reserve("chat","trusted-root").unwrap().unwrap();
        drop(q); // Simulates restart with a persisted active task, not power loss.
        let mut q = NativeQueue::open(&tmp.0).unwrap();
        assert!(q.tasks()[0].recovery_required);
        assert_eq!(q.tasks()[0].status,TaskStatus::Paused);
        assert!(q.reserve("chat","trusted-root").unwrap().is_none());
        q.settle_verified(&ticket,VerifiedOutcome::NoEffects,String::new()).unwrap();
        let next = q.reserve("chat","trusted-root").unwrap().unwrap();
        assert_ne!(ticket.attempt,next.attempt);
        assert!(q.settle_verified(&ticket,VerifiedOutcome::Completed,String::new()).is_err());
        q.interrupt(&next).unwrap();
        assert!(q.reserve("chat","trusted-root").unwrap().is_none());
    }

    #[test]
    fn lease_scope_and_corruption_fail_closed() {
        let tmp = Temp::new();
        let mut q = NativeQueue::open(&tmp.0).unwrap();
        assert!(NativeQueue::open(&tmp.0).is_err());
        assert!(q.enqueue(spec("bad",true,&["missing"])).is_err());
        q.enqueue(spec("job",true,&[])).unwrap();
        assert!(q.enqueue(spec("job",true,&[])).is_err());
        assert!(q.reserve("chat","foreign-root").is_err());
        drop(q);
        fs::write(tmp.0.join(SNAPSHOT),b"corrupt").unwrap();
        assert!(NativeQueue::open(&tmp.0).is_err());
        assert_eq!(fs::read(tmp.0.join(SNAPSHOT)).unwrap(),b"corrupt");
    }

    #[test]
    fn conflicting_revision_or_staged_file_never_grants_ticket() {
        let tmp = Temp::new();
        let mut q = NativeQueue::open(&tmp.0).unwrap();
        q.enqueue(spec("job",true,&[])).unwrap();
        fs::write(tmp.0.join(STAGED),b"unreconciled").unwrap();
        assert!(q.reserve("chat","trusted-root").is_err());
        assert!(q.storage_fault());
        assert!(q.reserve("chat","trusted-root").unwrap().is_none());
        drop(q);
        assert!(NativeQueue::open(&tmp.0).is_err());
        assert_eq!(fs::read(tmp.0.join(STAGED)).unwrap(),b"unreconciled");
        fs::remove_file(tmp.0.join(STAGED)).unwrap();
        let mut q = NativeQueue::open(&tmp.0).unwrap();
        fs::write(tmp.0.join(SNAPSHOT),b"foreign revision").unwrap();
        assert!(q.reserve("chat","trusted-root").is_err());
        assert_eq!(fs::read(tmp.0.join(SNAPSHOT)).unwrap(),b"foreign revision");
    }

    #[test]
    fn codec_preserves_unicode_and_rejects_every_truncation() {
        let state=State { generation:1, paused:true, tasks:vec![Task {
            spec:spec("job",true,&[]), status:TaskStatus::Pending, recovery_required:false,
            attempt:0, result:"результат".into(), journal:None,
        }]};
        let raw=encode(&state).unwrap();
        assert_eq!(decode(&raw).unwrap(),state);
        for n in 0..raw.len() { assert!(decode(&raw[..n]).is_err()); }
        let mut bad=raw; bad[MAGIC.len()+1]^=1;
        assert!(decode(&bad).is_err());
    }
    #[test]
    fn operation_claim_is_durable_and_recovery_never_replays() {
        let tmp = Temp::new();
        let mut q = NativeQueue::open(&tmp.0).unwrap();
        q.enqueue(spec("job",true,&[])).unwrap();
        let ticket = q.reserve("chat","trusted-root").unwrap().unwrap();
        let claim = q.begin_operation(&ticket,[1;16],[2;16]).unwrap();
        assert!(q.begin_operation(&ticket,[1;16],[2;16]).is_err());
        assert!(q.begin_operation(&ticket,[3;16],[4;16]).is_err());
        assert!(q.settle_verified(&ticket,VerifiedOutcome::Completed,String::new()).is_err());
        drop(q);
        let mut q = NativeQueue::open(&tmp.0).unwrap();
        assert_eq!(q.tasks()[0].journal_summary().unwrap().pending,1);
        assert!(q.reserve("chat","trusted-root").unwrap().is_none());
        assert!(q.finish_operation(claim,OperationOutcome::ConfirmedEffect([5;16])).is_err());
        assert!(q.reconcile_operation(&ticket,[1;16],[9;16],OperationOutcome::ConfirmedEffect([5;16])).is_err());
        q.reconcile_operation(&ticket,[1;16],[2;16],OperationOutcome::ConfirmedEffect([5;16])).unwrap();
        assert!(q.settle_verified(&ticket,VerifiedOutcome::NoEffects,String::new()).is_err());
        q.settle_verified(&ticket,VerifiedOutcome::Completed,"verified".into()).unwrap();
        drop(q);
        let q = NativeQueue::open(&tmp.0).unwrap();
        assert_eq!(q.tasks()[0].receipts().unwrap()[0].evidence,Some([5;16]));
        assert_eq!(q.tasks()[0].status,TaskStatus::Done);
    }

    #[test]
    fn uncertain_operation_fences_and_no_effect_retry_requires_reconciliation() {
        let tmp = Temp::new();
        let mut q = NativeQueue::open(&tmp.0).unwrap();
        q.enqueue(spec("job",true,&[])).unwrap();
        let ticket = q.reserve("chat","trusted-root").unwrap().unwrap();
        let claim = q.begin_operation(&ticket,[1;16],[2;16]).unwrap();
        q.finish_operation(claim,OperationOutcome::Uncertain).unwrap();
        assert!(q.tasks()[0].recovery_required);
        assert!(q.settle_verified(&ticket,VerifiedOutcome::NoEffects,String::new()).is_err());
        assert!(q.reconcile_operation(&ticket,[1;16],[2;16],OperationOutcome::ConfirmedNoEffect([0;16])).is_err());
        q.reconcile_operation(&ticket,[1;16],[2;16],OperationOutcome::ConfirmedNoEffect([6;16])).unwrap();
        q.settle_verified(&ticket,VerifiedOutcome::NoEffects,String::new()).unwrap();
        let next = q.reserve("chat","trusted-root").unwrap().unwrap();
        assert_ne!(ticket.attempt,next.attempt);
        assert!(q.begin_operation(&ticket,[3;16],[4;16]).is_err());
        assert_eq!(q.tasks()[0].receipts().unwrap().len(),0);
    }

    #[test]
    fn legacy_active_snapshot_is_not_an_empty_verified_journal() {
        let tmp = Temp::new();
        let mut raw = MAGIC_V1.to_vec();
        for n in [1,0,1] { put_num(&mut raw,n).unwrap(); }
        for text in ["job","chat","trusted-root","old goal",""] { put_text(&mut raw,text).unwrap(); }
        // from_user, active, recovery_required, attempt, dependency count.
        for n in [1,1,0,1,0] { put_num(&mut raw,n).unwrap(); }
        let sum = checksum(&raw); put_num(&mut raw,sum).unwrap();
        fs::write(tmp.0.join(SNAPSHOT),&raw).unwrap();
        let mut q = NativeQueue::open(&tmp.0).unwrap();
        assert!(q.tasks()[0].recovery_required);
        assert!(q.tasks()[0].receipts().is_none());
        let ticket = q.tasks()[0].ticket();
        assert!(q.settle_verified(&ticket,VerifiedOutcome::NoEffects,String::new()).is_err());
        assert!(q.reserve("chat","trusted-root").unwrap().is_none());
        assert!(fs::read(tmp.0.join(SNAPSHOT)).unwrap().starts_with(MAGIC));
    }

    #[test]
    fn invalid_graph_and_conflicting_chat_scope_do_not_publish() {
        let tmp = Temp::new();
        let mut q = NativeQueue::open(&tmp.0).unwrap();
        q.enqueue(spec("a",true,&[])).unwrap();
        let before = fs::read(tmp.0.join(SNAPSHOT)).unwrap();
        let mut other = spec("b",true,&[]);
        other.workspace = "different".into();
        assert!(q.enqueue(other).is_err());
        assert_eq!(fs::read(tmp.0.join(SNAPSHOT)).unwrap(),before);
        let mut corrupt = q.state.clone();
        corrupt.tasks[0].spec.dependencies.push("missing".into());
        assert!(encode(&corrupt).is_err());
    }

    #[test]
    fn subprocess_crash_leaves_marker_but_os_releases_writer() {
        use std::process::Command;
        let tmp = Temp::new();
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "native_queue::tests::crash_child", "--nocapture"])
            .env("CHPOK_QUEUE_CRASH_TEST_ROOT", &tmp.0)
            .status().unwrap();
        assert_eq!(status.code(), Some(17));
        assert_eq!(fs::read(tmp.0.join(LOCK)).unwrap(), LOCK_MARKER);
        let mut q = NativeQueue::open(&tmp.0).unwrap();
        assert_eq!(q.tasks()[0].status, TaskStatus::Paused);
        assert!(q.tasks()[0].recovery_required);
        assert_eq!(q.tasks()[0].journal_summary().unwrap().pending, 1);
        assert!(q.reserve("chat","trusted-root").unwrap().is_none());
        assert!(NativeQueue::open(&tmp.0).is_err());
        drop(q);
        assert_eq!(fs::read(tmp.0.join(LOCK)).unwrap(), LOCK_MARKER);
    }

    #[test]
    fn crash_child() {
        let Some(root) = std::env::var_os("CHPOK_QUEUE_CRASH_TEST_ROOT") else { return; };
        let mut q = NativeQueue::open(Path::new(&root)).unwrap();
        q.enqueue(spec("job",true,&[])).unwrap();
        let ticket = q.reserve("chat","trusted-root").unwrap().unwrap();
        let _claim = q.begin_operation(&ticket,[1;16],[2;16]).unwrap();
        // Deliberately skip all destructors; the OS must release the lease.
        std::process::exit(17);
    }

    #[test]
    fn legacy_empty_writer_is_never_automatically_removed() {
        let tmp = Temp::new();
        File::create(tmp.0.join(LOCK)).unwrap();
        assert!(NativeQueue::open(&tmp.0).is_err());
        assert_eq!(fs::read(tmp.0.join(LOCK)).unwrap(), b"");
    }

    #[test]
    fn reviewed_stage_recovery_archives_and_pauses_before_dispatch() {
        let tmp = Temp::new();
        let mut q = NativeQueue::open(&tmp.0).unwrap();
        q.enqueue(spec("job",true,&[])).unwrap();
        let ticket = q.reserve("chat","trusted-root").unwrap().unwrap();
        let _claim = q.begin_operation(&ticket,[1;16],[2;16]).unwrap();
        drop(q);
        let committed = fs::read(tmp.0.join(SNAPSHOT)).unwrap();
        let staged = b"partial staged write";
        fs::write(tmp.0.join(STAGED), staged).unwrap();
        fs::write(tmp.0.join(RECOVERY_STAGE), b"prior interrupted review").unwrap();
        assert!(NativeQueue::open(&tmp.0).is_err());
        let review = NativeQueue::inspect_staged(&tmp.0).unwrap();
        assert_eq!(review.staged_generation, None);
        fs::write(tmp.0.join(STAGED), b"changed after review").unwrap();
        assert!(NativeQueue::recover_reviewed_stage(review).is_err());
        assert_eq!(fs::read(tmp.0.join(SNAPSHOT)).unwrap(), committed);
        fs::write(tmp.0.join(STAGED), staged).unwrap();
        let review = NativeQueue::inspect_staged(&tmp.0).unwrap();
        let mut q = NativeQueue::recover_reviewed_stage(review).unwrap();
        assert!(q.paused());
        assert!(q.tasks()[0].recovery_required);
        assert_eq!(q.tasks()[0].journal_summary().unwrap().pending,1);
        assert!(q.reserve("chat","trusted-root").unwrap().is_none());
        assert!(!tmp.0.join(STAGED).exists());
        assert!(!tmp.0.join(RECOVERY_STAGE).exists());
        let archived = tmp.0.join(format!("native-queue.archive.staged.{:016x}",checksum(staged)));
        assert_eq!(fs::read(archived).unwrap(),staged);
        drop(q);
        assert!(NativeQueue::open(&tmp.0).unwrap().paused());
    }

    #[test]
    fn recovery_does_not_invent_missing_committed_state() {
        let tmp = Temp::new();
        fs::write(tmp.0.join(STAGED),b"only candidate").unwrap();
        assert!(NativeQueue::inspect_staged(&tmp.0).is_err());
        assert!(!tmp.0.join(SNAPSHOT).exists());
        assert_eq!(fs::read(tmp.0.join(STAGED)).unwrap(),b"only candidate");
    }

}

// Legacy Rust API names refer to the same function items.
pub(crate) use self::blackchpok_checksum as checksum;
pub(crate) use self::blackchpok_plain_file as plain_file;
