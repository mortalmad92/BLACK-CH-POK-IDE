//! Native queue persistence candidate, isolated from legacy queue.json.
//! Single cooperative writer in a trusted local profile directory. No tool
//! execution, Guardian authorization or operation-journal verification here.
//! Unix directory fsync; Windows file sync + rename (write-through and
//! power-loss parity with durable_io.py still require platform acceptance).
#![forbid(unsafe_code)]

use crate::autonomous_policy::{next_ready, QueueGate, QueueTask, TaskStatus};
use std::{collections::HashSet, fs::{self, File, OpenOptions}, io::{self, Read, Write},
    path::{Path, PathBuf}};

const MAGIC: &[u8] = b"BCNQUEUE1";
const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_TASKS: usize = 16384;
const MAX_FIELD: usize = 1024 * 1024;
const MAX_ID: usize = 256;
const MAX_DEPS: usize = 8192;
const SNAPSHOT: &str = "native-queue.v1";
const STAGED: &str = "native-queue.v1.staged";
const LOCK: &str = "native-queue.v1.writer";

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    pub spec: NewTask,
    pub status: TaskStatus,
    pub recovery_required: bool,
    pub attempt: u64,
    pub result: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ticket {
    pub id: String,
    pub chat_id: String,
    pub workspace: String,
    pub attempt: u64,
}

impl Task {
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
    let mut ids = HashSet::new();
    let mut active = 0;
    for t in &state.tasks {
        if !valid_spec(&t.spec) || !ids.insert(&t.spec.id) || t.result.len() > MAX_FIELD
            || t.attempt > state.generation
            || (t.attempt == 0 && (t.status == TaskStatus::Active || t.recovery_required))
            || (t.recovery_required && t.status != TaskStatus::Paused)
        { return Err(invalid("Invalid queue task")); }
        if t.status == TaskStatus::Active { active += 1; }
    }
    if active > 1 { return Err(invalid("Multiple active tasks")); }
    Ok(())
}

// Integrity check for accidental storage corruption, not authentication.
fn checksum(bytes: &[u8]) -> u64 {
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
    if bytes.len() > MAX_BYTES || bytes.len() < MAGIC.len()+32 || !bytes.starts_with(MAGIC) {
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
        tasks.push(Task { spec: NewTask { id, chat_id, workspace, goal, from_user, dependencies },
            status, recovery_required, attempt, result });
    }
    if !r.0.is_empty() { return Err(invalid("Trailing queue data")); }
    let state = State { generation, paused, tasks }; validate(&state)?; Ok(state)
}

fn plain_file(path: &Path) -> io::Result<bool> {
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
fn sync_dir(root: &Path) -> io::Result<()> {
    #[cfg(unix)] { File::open(root)?.sync_all()?; }
    #[cfg(not(unix))] { let _ = root; }
    Ok(())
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

struct WriterLease { path: PathBuf, file: Option<File> }
impl Drop for WriterLease {
    fn drop(&mut self) {
        self.file.take();
        // Cooperative trusted directory only. Never auto-break stale leases.
        let _ = fs::remove_file(&self.path);
    }
}

pub struct NativeQueue {
    root: PathBuf,
    _lease: WriterLease,
    state: State,
    disk: Option<Vec<u8>>,
    fault: bool,
}

impl NativeQueue {
    /// Caller must supply an existing trusted private profile, not a workspace
    /// or a directory writable by untrusted peers. Stale lock/stage files after
    /// process death require explicit offline reconciliation, never auto-break.
    pub fn open(root: &Path) -> io::Result<Self> {
        let root = fs::canonicalize(root)?;
        if !root.is_dir() { return Err(denied("Invalid queue profile")); }
        let lock = root.join(LOCK);
        let lease = WriterLease { file: Some(exclusive(&lock)?), path: lock };
        lease.file.as_ref().unwrap().sync_all()?;
        sync_dir(&root)?;
        if fs::symlink_metadata(root.join(STAGED)).is_ok() {
            return Err(denied("Staged queue requires reconciliation"));
        }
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
            fs::rename(&stage, &path)?;
            // A read-back is necessary even if rename returned success.
            if read_snapshot(&path)?.as_deref() != Some(bytes.as_slice()) {
                return Err(invalid("Queue publication mismatch"));
            }
            OpenOptions::new().write(true).open(&path)?.sync_all()?;
            sync_dir(&self.root)?;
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
            attempt: 0, result: String::new() });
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
        let ticket = t.ticket();
        self.commit(next)?;
        Ok(Some(ticket))
    }

    fn ticket_index(&self, ticket: &Ticket) -> io::Result<usize> {
        if ticket.attempt == 0 { return Err(denied("Invalid dispatch ticket")); }
        self.state.tasks.iter().position(|t| t.ticket() == *ticket)
            .ok_or_else(|| denied("Stale or foreign dispatch ticket"))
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
            attempt:0, result:"результат".into(),
        }]};
        let raw=encode(&state).unwrap();
        assert_eq!(decode(&raw).unwrap(),state);
        for n in 0..raw.len() { assert!(decode(&raw[..n]).is_err()); }
        let mut bad=raw; bad[MAGIC.len()+1]^=1;
        assert!(decode(&bad).is_err());
    }
}
