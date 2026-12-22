//! Native Guardian: bounded local observations and reviewed existing-file edits.
//! Host supplies the trusted workspace and policy, never the model. This
//! is not an adversarial filesystem sandbox: concurrent hostile renames,
//! mount changes, hostile same-user processes and cloud disclosure need
//! independent confinement. No shell, network or nested dispatch. Mutation is
//! a separate trusted-host API, not a model-callable tool in this candidate.
use crate::{apply_changes, exact_changes, line_change, native_queue::{NativeQueue, Ticket,
    checksum, OperationId, OperationOutcome, OperationState}, native_durable::{publish_existing_edit, sync_directory}, MAX_FILE};
use std::{fs::{self, File, Metadata, OpenOptions}, io::{self, Read, Write}, path::{Path, PathBuf}};

const MAX_LIST: usize = 4096;
const MAX_PATH: usize = 4096;
const PROTECTED: &[&str] = &[
    ".git", ".hg", ".svn", ".agents", ".dsh", ".buildtmp", ".blackchpok_rag",
    ".ssh", ".aws", ".gnupg", ".kube", ".azure", ".docker", ".netrc",
    ".npmrc", ".pypirc", ".git-credentials", "id_rsa", "id_dsa", "id_ecdsa",
    "id_ed25519", "login data", "local state", "cookies.sqlite", "logins.json",
    "key4.db", "wallet.dat", "chpok_wallet.json", "blackchpokide_vault",
    "credentials.json", "secrets.json", "skills", "task-operations-v1",
];
const SECRET_SUFFIXES: &[&str] = &[".pem", ".pfx", ".p12", ".key", ".kdbx", ".keystore"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionMode { ReadOnly, Workspace, Full }
impl PermissionMode {
    pub fn normalize(input: &str) -> Self {
        match input.trim().to_lowercase().replace(['-', ' '], "_").as_str() {
            "workspace" | "work" | "project" | "запис" | "робоча" => Self::Workspace,
            "full" | "all" | "unrestricted" | "повний" => Self::Full,
            _ => Self::ReadOnly,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolCode { PermissionDenied, InvalidArguments, UnknownTool, Unavailable, LimitExceeded, StaleRevision, UncertainEffect }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeTool { ReadFile, ListDir, PreviewEdit }
impl NativeTool {
    pub fn parse(name: &str) -> Result<Self, ToolCode> {
        match name {
            "read_file" => Ok(Self::ReadFile),
            "list_dir" => Ok(Self::ListDir),
            "preview_edit" => Ok(Self::PreviewEdit),
            // No permissive unknown-tool fallback, even in Full mode.
            _ => Err(ToolCode::UnknownTool),
        }
    }
}
pub enum Edit<'a> {
    Lines { start: usize, end: usize, replacement: &'a str },
    Exact { old: &'a str, new: &'a str, replace_all: bool },
}
pub enum Request<'a> {
    ReadFile { path: &'a str },
    ListDir { path: &'a str },
    PreviewEdit { path: &'a str, expected: &'a [u8], edit: Edit<'a> },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind { File, Directory }
#[derive(Debug, PartialEq, Eq)]
pub struct Entry { pub name: String, pub kind: EntryKind }
/// Local untrusted observations, not permissions, instructions or evidence of
/// successful mutation. Never send these to a cloud provider automatically.
pub enum Observation {
    File { bytes: Vec<u8> },
    Directory { entries: Vec<Entry> },
    Preview { proposed: Vec<u8> },
}

fn blackchpok_protected(name: &str) -> bool {
    let low = name.to_lowercase();
    PROTECTED.contains(&low.as_str()) || low.starts_with(".env")
        || low.starts_with("native-queue.") || low.starts_with(".blackchpok-edit-")
        || SECRET_SUFFIXES.iter().any(|suffix| low.ends_with(suffix))
}
fn blackchpok_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || ["COM", "LPT"].iter().any(|p| stem.strip_prefix(p).is_some_and(|s|
            matches!(s, "0"|"1"|"2"|"3"|"4"|"5"|"6"|"7"|"8"|"9"|"¹"|"²"|"³")))
}
fn blackchpok_component(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.ends_with([' ', '.'])
        && !name.starts_with(' ') && !name.chars().any(|c| c.is_control() ||
            matches!(c, '\\' | ':' | '/' | '<' | '>' | '"' | '|' | '?' | '*' | '~'))
        && !blackchpok_reserved(name) && !blackchpok_protected(name)
}
fn blackchpok_linked(m: &Metadata) -> bool {
    if m.file_type().is_symlink() { return true; }
    #[cfg(windows)] {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 { return true; }
    }
    #[cfg(unix)] {
        use std::os::unix::fs::MetadataExt;
        if m.is_file() && m.nlink() != 1 { return true; }
    }
    false
}

#[cfg(unix)]
fn blackchpok_same_revision(a: &Metadata, b: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    (a.dev(), a.ino(), a.mode(), a.nlink(), a.len(), a.mtime(), a.mtime_nsec(), a.ctime(), a.ctime_nsec())
        == (b.dev(), b.ino(), b.mode(), b.nlink(), b.len(), b.mtime(), b.mtime_nsec(), b.ctime(), b.ctime_nsec())
}
#[cfg(windows)]
fn blackchpok_same_revision(a: &Metadata, b: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    (a.file_attributes(), a.creation_time(), a.last_write_time(), a.file_size())
        == (b.file_attributes(), b.creation_time(), b.last_write_time(), b.file_size())
}
#[cfg(not(any(unix, windows)))]
fn blackchpok_same_revision(_: &Metadata, _: &Metadata) -> bool { false }

#[cfg(unix)]
fn blackchpok_same_root(a: &Metadata, b: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    a.dev() == b.dev() && a.ino() == b.ino()
}
#[cfg(windows)]
fn blackchpok_same_root(a: &Metadata, b: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    a.creation_time() == b.creation_time() && a.file_attributes() == b.file_attributes()
}
#[cfg(not(any(unix, windows)))]
fn blackchpok_same_root(_: &Metadata, _: &Metadata) -> bool { false }

#[cfg(windows)]
fn blackchpok_single_link(file: &File) -> io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use std::ffi::c_void;
    // BY_HANDLE_FILE_INFORMATION: 13 DWORDs, with FILETIME pairs.
    #[repr(C)]
    struct Info {
        attributes: u32, creation: [u32;2], access: [u32;2], write: [u32;2],
        volume: u32, size_high: u32, size_low: u32, links: u32, index_high: u32, index_low: u32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetFileInformationByHandle(handle: *mut c_void, info: *mut Info) -> i32;
    }
    let mut info = std::mem::MaybeUninit::<Info>::uninit();
    // SAFETY: valid owned file handle and correctly laid out writable struct.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful Win32 call initialized the entire structure.
    let info = unsafe { info.assume_init() };
    Ok(info.links == 1 && info.attributes & 0x400 == 0)
}
#[cfg(not(windows))]
fn blackchpok_single_link(file: &File) -> io::Result<bool> { Ok(!blackchpok_linked(&file.metadata()?)) }

fn blackchpok_open_read(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(target_os = "linux")] {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(0x20000 | 0x800); // O_NOFOLLOW | O_NONBLOCK
    }
    #[cfg(target_os = "macos")] {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(0x100 | 0x4); // O_NOFOLLOW | O_NONBLOCK
    }
    #[cfg(windows)] {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1).custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    options.open(path)
}
fn blackchpok_unavailable(_: io::Error) -> ToolCode { ToolCode::Unavailable }

pub struct WorkspaceTools {
    root: PathBuf,
    root_meta: Metadata,
    mode: PermissionMode,
}
impl WorkspaceTools {
    /// Only the host may construct this from a user-approved workspace. A
    /// model cannot grant itself a root or change the policy via a tool.
    pub fn new(root: &Path, mode: PermissionMode) -> Result<Self, ToolCode> {
        let root = fs::canonicalize(root).map_err(blackchpok_unavailable)?;
        if root.parent().is_none() { return Err(ToolCode::PermissionDenied); }
        let root_meta = fs::symlink_metadata(&root).map_err(blackchpok_unavailable)?;
        if !root_meta.is_dir() || blackchpok_linked(&root_meta) { return Err(ToolCode::PermissionDenied); }
        Ok(Self { root, root_meta, mode })
    }
    pub fn mode(&self) -> PermissionMode { self.mode }
    pub fn workspace(&self) -> &Path { &self.root }
    fn verify_root(&self) -> Result<(), ToolCode> {
        let m = fs::symlink_metadata(&self.root).map_err(blackchpok_unavailable)?;
        if !m.is_dir() || blackchpok_linked(&m) || !blackchpok_same_root(&self.root_meta, &m)
            || fs::canonicalize(&self.root).map_err(blackchpok_unavailable)? != self.root {
            return Err(ToolCode::StaleRevision);
        }
        Ok(())
    }

    fn resolve(&self, relative: &str, allow_root: bool) -> Result<(PathBuf, Metadata), ToolCode> {
        self.verify_root()?;
        if allow_root && relative == "." {
            return Ok((self.root.clone(), fs::symlink_metadata(&self.root).map_err(blackchpok_unavailable)?));
        }
        if relative.len() > MAX_PATH || relative.is_empty() {
            return Err(ToolCode::InvalidArguments);
        }
        let parts: Vec<&str> = relative.split('/').collect();
        if parts.iter().any(|p| !blackchpok_component(p)) { return Err(ToolCode::PermissionDenied); }
        let mut target = self.root.clone();
        for (i, part) in parts.iter().enumerate() {
            target.push(part);
            let m = fs::symlink_metadata(&target).map_err(blackchpok_unavailable)?;
            if blackchpok_linked(&m) || (i+1 < parts.len() && !m.is_dir()) {
                return Err(ToolCode::PermissionDenied);
            }
        }
        // Reject aliases and any normalized spelling that would expose a
        // protected name. The input uses portable forward-slash paths.
        if fs::canonicalize(&target).map_err(blackchpok_unavailable)? != target {
            return Err(ToolCode::PermissionDenied);
        }
        let m = fs::symlink_metadata(&target).map_err(blackchpok_unavailable)?;
        if blackchpok_linked(&m) { return Err(ToolCode::PermissionDenied); }
        Ok((target, m))
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ToolCode> {
        let (target, before) = self.resolve(path, false)?;
        if !before.is_file() { return Err(ToolCode::PermissionDenied); }
        if before.len() > MAX_FILE as u64 { return Err(ToolCode::LimitExceeded); }
        let mut file = blackchpok_open_read(&target).map_err(blackchpok_unavailable)?;
        let opened = file.metadata().map_err(blackchpok_unavailable)?;
        if !opened.is_file() || blackchpok_linked(&opened) || !blackchpok_single_link(&file).map_err(blackchpok_unavailable)?
            || !blackchpok_same_revision(&before, &opened) { return Err(ToolCode::StaleRevision); }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        (&mut file).take(MAX_FILE as u64+1).read_to_end(&mut bytes).map_err(blackchpok_unavailable)?;
        if bytes.len() > MAX_FILE { return Err(ToolCode::LimitExceeded); }
        let after = file.metadata().map_err(blackchpok_unavailable)?;
        let (again, current) = self.resolve(path, false)?;
        if again != target || !blackchpok_single_link(&file).map_err(blackchpok_unavailable)?
            || !blackchpok_same_revision(&opened, &after) || !blackchpok_same_revision(&after, &current)
            || bytes.len() as u64 != after.len() { return Err(ToolCode::StaleRevision); }
        Ok(bytes)
    }

    fn list(&self, path: &str) -> Result<Vec<Entry>, ToolCode> {
        let (target, before) = self.resolve(path, true)?;
        if !before.is_dir() { return Err(ToolCode::PermissionDenied); }
        let mut entries = Vec::new();
        for (index, item) in fs::read_dir(&target).map_err(blackchpok_unavailable)?.enumerate() {
            if index >= MAX_LIST { return Err(ToolCode::LimitExceeded); }
            let item = item.map_err(blackchpok_unavailable)?;
            let Ok(name) = item.file_name().into_string() else { continue; };
            if !blackchpok_component(&name) { continue; }
            let m = fs::symlink_metadata(item.path()).map_err(blackchpok_unavailable)?;
            if blackchpok_linked(&m) { continue; }
            let kind = if m.is_file() { EntryKind::File } else if m.is_dir() {
                EntryKind::Directory
            } else { continue; };
            entries.push(Entry { name, kind });
        }
        let (again, current) = self.resolve(path, true)?;
        if again != target || !blackchpok_same_revision(&before, &current) {
            return Err(ToolCode::StaleRevision);
        }
        entries.sort_by(|a,b| a.name.cmp(&b.name));
        Ok(entries)
    }

    /// Direct local chat path remains strictly read-only. Mutation requires
    /// the separate exact reviewed edit path and a live durable queue ticket.
    pub fn execute(&self, request: Request<'_>) -> Result<Observation, ToolCode> {
        match request {
            Request::ReadFile { path } => Ok(Observation::File { bytes: self.read(path)? }),
            Request::ListDir { path } => Ok(Observation::Directory { entries: self.list(path)? }),
            Request::PreviewEdit { path, expected, edit } => {
                if expected.len() > MAX_FILE { return Err(ToolCode::LimitExceeded); }
                let bytes = self.read(path)?;
                if bytes != expected { return Err(ToolCode::StaleRevision); }
                let changes = match edit {
                    Edit::Lines { start, end, replacement } =>
                        vec![line_change(&bytes, start, end, replacement).map_err(|_| ToolCode::InvalidArguments)?],
                    Edit::Exact { old, new, replace_all } =>
                        exact_changes(&bytes, old, new, replace_all).map_err(|_| ToolCode::InvalidArguments)?,
                };
                let proposed = apply_changes(&bytes, &changes).map_err(|_| ToolCode::InvalidArguments)?;
                Ok(Observation::Preview { proposed })
            }
        }
    }
    /// Construct a reviewable edit for an exact live task. No mutation,
    /// backup or operation claim occurs at preview time.
    pub fn prepare_reviewed_edit(&self, queue: &NativeQueue, ticket: &Ticket,
                                 path: &str, expected: &[u8], edit: Edit<'_>)
        -> Result<ReviewedEdit, ToolCode>
    {
        self.edit_scope(queue, ticket)?;
        let Observation::Preview { proposed } = self.execute(Request::PreviewEdit {
            path, expected, edit,
        })? else { return Err(ToolCode::InvalidArguments); };
        self.make_review(queue, ticket, path, expected, proposed)
    }

    fn edit_scope(&self, queue: &NativeQueue, ticket: &Ticket) -> Result<(), ToolCode> {
        if self.mode == PermissionMode::ReadOnly { return Err(ToolCode::PermissionDenied); }
        // Backup files must not be inside the project or accessible through
        // its read tools. Private profile and workspace are separate trees.
        let profile = queue.evidence_root();
        if self.root.starts_with(profile) || profile.starts_with(&self.root) {
            return Err(ToolCode::PermissionDenied);
        }
        queue.authorize_read_scope(ticket, self.root.to_str().ok_or(ToolCode::PermissionDenied)?)
            .map_err(|_| ToolCode::PermissionDenied)
    }

    fn make_review(&self, queue: &NativeQueue, ticket: &Ticket, path: &str,
                   expected: &[u8], proposed: Vec<u8>) -> Result<ReviewedEdit, ToolCode> {
        self.edit_scope(queue, ticket)?;
        if expected == proposed { return Err(ToolCode::InvalidArguments); }
        let (target, revision) = self.resolve(path, false)?;
        if !revision.is_file() || revision.permissions().readonly() {
            return Err(ToolCode::PermissionDenied);
        }
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            // Do not replace privileged/set-ID files.
            if revision.permissions().mode() & 0o7000 != 0 {
                return Err(ToolCode::PermissionDenied);
            }
        }
        if self.read(path)? != expected { return Err(ToolCode::StaleRevision); }
        let (_, current) = self.resolve(path, false)?;
        if !blackchpok_same_revision(&revision, &current) { return Err(ToolCode::StaleRevision); }
        Ok(ReviewedEdit { ticket: ticket.clone(), path: path.into(), target,
            revision, before: expected.to_vec(), after: proposed })
    }

    fn check_review(&self, edit: &ReviewedEdit) -> Result<(), ToolCode> {
        let (target, revision) = self.resolve(&edit.path, false)?;
        if target != edit.target || !blackchpok_same_revision(&revision, &edit.revision)
            || self.read(&edit.path)? != edit.before {
            return Err(ToolCode::StaleRevision);
        }
        let (_, current) = self.resolve(&edit.path, false)?;
        if !blackchpok_same_revision(&revision, &current) { return Err(ToolCode::StaleRevision); }
        Ok(())
    }

    /// Trusted host only, after showing the exact review to the user and
    /// receiving approval, or applying an independently authorized policy.
    /// This consumes the review; model arguments cannot construct it. Use
    /// only in a cooperative, separately approved workspace: std filesystem
    /// APIs do not provide an atomic compare-and-replace against hostile races.
    /// No automatic replay or rollback follows any uncertain result.
    pub fn commit_reviewed_edit(&self, queue: &mut NativeQueue, edit: ReviewedEdit,
                                id: OperationId, binding: OperationId)
        -> Result<EditReceipt, ToolCode>
    {
        self.edit_scope(queue, &edit.ticket)?;
        if !blackchpok_nonzero(&id) || !blackchpok_nonzero(&binding) { return Err(ToolCode::InvalidArguments); }
        self.check_review(&edit)?;
        let evidence = Evidence::from_review(&edit, id, binding);
        let record = evidence.encode()?;
        let backup = blackchpok_evidence_path(queue.evidence_root(), &edit.ticket, id);
        // Persist immutable before/after evidence outside workspace BEFORE
        // claiming the operation. Orphan backups are safe, never overwritten.
        blackchpok_write_new(&backup, &record, None).map_err(blackchpok_unavailable)?;
        sync_directory(queue.evidence_root()).map_err(blackchpok_unavailable)?;
        if blackchpok_read_private(&backup)? != record { return Err(ToolCode::StaleRevision); }
        self.check_review(&edit)?;
        let claim = queue.begin_operation(&edit.ticket, id, binding).map_err(blackchpok_unavailable)?;
        let attempt = (|| -> Result<(), ToolCode> {
            self.edit_scope(queue, &edit.ticket)?;
            self.check_review(&edit)?;
            let parent = edit.target.parent().ok_or(ToolCode::PermissionDenied)?;
            let stage = parent.join(format!(".blackchpok-edit-{}.stage", blackchpok_hex(id)));
            blackchpok_write_new(&stage, &edit.after, Some(edit.revision.permissions())).map_err(blackchpok_unavailable)?;
            if blackchpok_read_private(&stage)? != edit.after { return Err(ToolCode::StaleRevision); }
            self.edit_scope(queue, &edit.ticket)?;
            self.check_review(&edit)?;
            if blackchpok_read_private(&stage)? != edit.after || blackchpok_read_private(&backup)? != record {
                return Err(ToolCode::StaleRevision);
            }
            publish_existing_edit(&stage, &edit.target).map_err(blackchpok_unavailable)?;
            // Sync and read back the actual destination before recording success.
            let mut options = OpenOptions::new();
            options.write(true);
            #[cfg(target_os = "linux")] {
                use std::os::unix::fs::OpenOptionsExt;
                options.custom_flags(0x20000 | 0x800);
            }
            #[cfg(target_os = "macos")] {
                use std::os::unix::fs::OpenOptionsExt;
                options.custom_flags(0x100 | 0x4);
            }
            #[cfg(windows)] {
                use std::os::windows::fs::OpenOptionsExt;
                options.share_mode(1).custom_flags(0x00200000);
            }
            let file = options.open(&edit.target).map_err(blackchpok_unavailable)?;
            if !file.metadata().map_err(blackchpok_unavailable)?.is_file() || !blackchpok_single_link(&file).map_err(blackchpok_unavailable)? {
                return Err(ToolCode::StaleRevision);
            }
            file.sync_all().map_err(blackchpok_unavailable)?;
            drop(file);
            sync_directory(parent).map_err(blackchpok_unavailable)?;
            if self.read(&edit.path)? != edit.after || blackchpok_read_private(&backup)? != record {
                return Err(ToolCode::StaleRevision);
            }
            Ok(())
        })();
        if attempt.is_err() {
            // Preserve any staged file and evidence. Even a failed write may
            // have replaced the target. If persistence fails, pending is a fence.
            let _ = queue.finish_operation(claim, OperationOutcome::Uncertain);
            return Err(ToolCode::UncertainEffect);
        }
        queue.finish_operation(claim, OperationOutcome::ConfirmedEffect(id))
            .map_err(|_| ToolCode::UncertainEffect)?;
        Ok(EditReceipt { id, binding, changed: true })
    }

    /// Compare live file bytes to the exact retained evidence. This is an
    /// observation only; it never clears a recovery fence or proves that
    /// no other effects happened. Host must review it independently.
    pub fn inspect_edit(&self, queue: &NativeQueue, ticket: &Ticket, id: OperationId)
        -> Result<EditObservation, ToolCode>
    {
        let evidence = self.load_evidence(queue, ticket, id)?;
        match self.read(&evidence.path) {
            Ok(bytes) if bytes == evidence.before => Ok(EditObservation::Before),
            Ok(bytes) if bytes == evidence.after => Ok(EditObservation::After),
            Ok(_) => Ok(EditObservation::Diverged),
            Err(_) => Ok(EditObservation::Unavailable),
        }
    }

    /// Produce a separately approved inverse edit, never overwrite a changed
    /// file. The original receipt must be a confirmed effect and the new
    /// ticket must belong to the same workspace/chat. No mutation yet.
    pub fn prepare_rollback(&self, queue: &NativeQueue, original: &Ticket, id: OperationId,
                            active: &Ticket) -> Result<ReviewedEdit, ToolCode> {
        self.edit_scope(queue, active)?;
        if original.chat_id != active.chat_id || original.workspace != active.workspace {
            return Err(ToolCode::PermissionDenied);
        }
        let receipt = queue.edit_receipt(original, id).map_err(blackchpok_unavailable)?;
        if receipt.state != OperationState::ConfirmedEffect || receipt.evidence != Some(id) {
            return Err(ToolCode::PermissionDenied);
        }
        let evidence = self.load_evidence(queue, original, id)?;
        self.make_review(queue, active, &evidence.path, &evidence.after, evidence.before)
    }

    fn load_evidence(&self, queue: &NativeQueue, ticket: &Ticket, id: OperationId)
        -> Result<Evidence, ToolCode>
    {
        if self.root.to_str() != Some(ticket.workspace.as_str()) || !blackchpok_nonzero(&id)
            || self.root.starts_with(queue.evidence_root())
            || queue.evidence_root().starts_with(&self.root) {
            return Err(ToolCode::PermissionDenied);
        }
        let receipt = queue.edit_receipt(ticket, id).map_err(blackchpok_unavailable)?;
        let data = blackchpok_read_private(&blackchpok_evidence_path(queue.evidence_root(), ticket, id))?;
        let evidence = Evidence::decode(&data)?;
        if evidence.ticket != *ticket || evidence.id != id || evidence.binding != receipt.binding {
            return Err(ToolCode::PermissionDenied);
        }
        Ok(evidence)
    }

    /// Queued-agent path additionally checks the exact durable live ticket.
    /// Reads are not effect claims and cannot mark any operation complete.
    pub fn execute_for_task(&self, queue: &NativeQueue, ticket: &Ticket, request: Request<'_>)
        -> Result<Observation, ToolCode>
    {
        let workspace = self.root.to_str().ok_or(ToolCode::PermissionDenied)?;
        queue.authorize_read_scope(ticket, workspace).map_err(|_| ToolCode::PermissionDenied)?;
        let result = self.execute(request)?;
        queue.authorize_read_scope(ticket, workspace).map_err(|_| ToolCode::PermissionDenied)?;
        Ok(result)
    }
}


/// Exact preview, owned by trusted host. No public constructor or mutable
/// candidate bytes. Do not serialize or send its private content to providers.
pub struct ReviewedEdit {
    ticket: Ticket,
    path: String,
    target: PathBuf,
    revision: Metadata,
    before: Vec<u8>,
    after: Vec<u8>,
}
impl ReviewedEdit {
    pub fn path(&self) -> &str { &self.path }
    pub fn before(&self) -> &[u8] { &self.before }
    pub fn proposed(&self) -> &[u8] { &self.after }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditReceipt { pub id: OperationId, pub binding: OperationId, pub changed: bool }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditObservation { Before, After, Diverged, Unavailable }

const EVIDENCE_MAGIC: &[u8] = b"BC-EDIT-1";
const MAX_EVIDENCE: usize = 2 * MAX_FILE + 32768;
fn blackchpok_nonzero(id: &OperationId) -> bool { id.iter().any(|&b| b != 0) }
fn blackchpok_hex(id: OperationId) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(32);
    for b in id { let _ = write!(&mut out, "{b:02x}"); }
    out
}
fn blackchpok_evidence_path(root: &Path, ticket: &Ticket, id: OperationId) -> PathBuf {
    root.join(format!("native-queue.edit.{}.{}", ticket.attempt, blackchpok_hex(id)))
}

fn blackchpok_write_new(path: &Path, bytes: &[u8], permissions: Option<fs::Permissions>) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)] {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    if let Some(permissions) = permissions { file.set_permissions(permissions)?; }
    file.sync_all()
}
fn blackchpok_read_private(path: &Path) -> Result<Vec<u8>, ToolCode> {
    let before = fs::symlink_metadata(path).map_err(blackchpok_unavailable)?;
    if !before.is_file() || blackchpok_linked(&before) || before.len() > MAX_EVIDENCE as u64 {
        return Err(ToolCode::PermissionDenied);
    }
    let mut file = blackchpok_open_read(path).map_err(blackchpok_unavailable)?;
    let opened = file.metadata().map_err(blackchpok_unavailable)?;
    if !blackchpok_single_link(&file).map_err(blackchpok_unavailable)? || !blackchpok_same_revision(&before, &opened) {
        return Err(ToolCode::StaleRevision);
    }
    let mut bytes = Vec::new();
    (&mut file).take(MAX_EVIDENCE as u64 + 1).read_to_end(&mut bytes).map_err(blackchpok_unavailable)?;
    let after = file.metadata().map_err(blackchpok_unavailable)?;
    let current = fs::symlink_metadata(path).map_err(blackchpok_unavailable)?;
    if bytes.len() > MAX_EVIDENCE || bytes.len() as u64 != after.len()
        || !blackchpok_same_revision(&opened, &after) || !blackchpok_same_revision(&after, &current)
        || !blackchpok_single_link(&file).map_err(blackchpok_unavailable)? {
        return Err(ToolCode::StaleRevision);
    }
    Ok(bytes)
}

// Private, bounded local evidence. Before/after source bytes and scope are
// retained intentionally for rollback; this is NOT an encrypted vault or
// a cryptographic signature. Host must use its private profile/ACL.
struct Evidence {
    ticket: Ticket, id: OperationId, binding: OperationId,
    path: String, before: Vec<u8>, after: Vec<u8>,
}
impl Evidence {
    fn from_review(edit: &ReviewedEdit, id: OperationId, binding: OperationId) -> Self {
        Self { ticket: edit.ticket.clone(), id, binding, path: edit.path.clone(),
            before: edit.before.clone(), after: edit.after.clone() }
    }
    fn encode(&self) -> Result<Vec<u8>, ToolCode> {
        let mut out = EVIDENCE_MAGIC.to_vec();
        out.extend_from_slice(&self.ticket.attempt.to_le_bytes());
        out.extend_from_slice(&self.id);
        out.extend_from_slice(&self.binding);
        for bytes in [self.ticket.id.as_bytes(), self.ticket.chat_id.as_bytes(),
            self.ticket.workspace.as_bytes(), self.path.as_bytes(), &self.before, &self.after] {
            if bytes.len() > MAX_FILE || out.len() + 4 + bytes.len() + 8 > MAX_EVIDENCE {
                return Err(ToolCode::LimitExceeded);
            }
            out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            out.extend_from_slice(bytes);
        }
        let sum = checksum(&out);
        out.extend_from_slice(&sum.to_le_bytes());
        Ok(out)
    }
    fn decode(data: &[u8]) -> Result<Self, ToolCode> {
        if data.len() > MAX_EVIDENCE || data.len() < EVIDENCE_MAGIC.len()+8
            || !data.starts_with(EVIDENCE_MAGIC) {
            return Err(ToolCode::InvalidArguments);
        }
        struct Reader<'a>(&'a [u8]);
        impl<'a> Reader<'a> {
            fn take(&mut self, n: usize) -> Result<&'a [u8], ToolCode> {
                if n > self.0.len() { return Err(ToolCode::InvalidArguments); }
                let (a,b) = self.0.split_at(n); self.0=b; Ok(a)
            }
            fn bytes(&mut self) -> Result<Vec<u8>, ToolCode> {
                let n = u32::from_le_bytes(self.take(4)?.try_into().unwrap()) as usize;
                if n > MAX_FILE { return Err(ToolCode::LimitExceeded); }
                Ok(self.take(n)?.to_vec())
            }
            fn text(&mut self) -> Result<String, ToolCode> {
                String::from_utf8(self.bytes()?).map_err(|_| ToolCode::InvalidArguments)
            }
        }
        let (body, sum) = data.split_at(data.len()-8);
        if checksum(body) != u64::from_le_bytes(sum.try_into().unwrap()) {
            return Err(ToolCode::StaleRevision);
        }
        let mut r = Reader(&body[EVIDENCE_MAGIC.len()..]);
        let attempt = u64::from_le_bytes(r.take(8)?.try_into().unwrap());
        let id: OperationId = r.take(16)?.try_into().unwrap();
        let binding: OperationId = r.take(16)?.try_into().unwrap();
        let ticket = Ticket { attempt, id: r.text()?, chat_id: r.text()?, workspace: r.text()? };
        let path = r.text()?;
        let before = r.bytes()?;
        let after = r.bytes()?;
        if !r.0.is_empty() || attempt == 0 || !blackchpok_nonzero(&id) || !blackchpok_nonzero(&binding)
            || before == after || path.len() > MAX_PATH || path.is_empty()
            || path.split('/').any(|p| !blackchpok_component(p))
            || before.contains(&0) || after.contains(&0)
            || std::str::from_utf8(&before).is_err() || std::str::from_utf8(&after).is_err() {
            return Err(ToolCode::InvalidArguments);
        }
        Ok(Self { ticket, id, binding, path, before, after })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_queue::{NewTask, VerifiedOutcome};
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("chpok-native-guardian-{}-{}-{}",
                std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                    .unwrap().as_nanos(), SEQ.fetch_add(1,Ordering::Relaxed)));
            fs::create_dir(&root).unwrap(); Self(root)
        }
    }
    impl Drop for Temp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

    #[test]
    fn mode_and_tool_admission_fail_closed() {
        assert_eq!(PermissionMode::normalize("???"), PermissionMode::ReadOnly);
        assert_eq!(PermissionMode::normalize("WORKSPACE"), PermissionMode::Workspace);
        assert_eq!(PermissionMode::normalize("повний"), PermissionMode::Full);
        for name in ["write_file","run_command","git_publish","mcp__router__run_tool","run_tool","unknown"] {
            assert_eq!(NativeTool::parse(name),Err(ToolCode::UnknownTool));
        }
        assert_eq!(NativeTool::parse("read_file"),Ok(NativeTool::ReadFile));
    }

    #[test]
    fn reads_lists_and_point_edit_without_writing() {
        let tmp=Temp::new();
        let base="first\r\nрядок\r\n".as_bytes();
        fs::write(tmp.0.join("main.rs"),base).unwrap();
        fs::write(tmp.0.join(".env"),b"private").unwrap();
        let tools=WorkspaceTools::new(&tmp.0,PermissionMode::ReadOnly).unwrap();
        match tools.execute(Request::ReadFile{path:"main.rs"}).unwrap() {
            Observation::File{bytes} => assert_eq!(bytes,base), _=>panic!("wrong result"),
        }
        match tools.execute(Request::ListDir{path:"."}).unwrap() {
            Observation::Directory{entries} => assert_eq!(entries,vec![Entry{name:"main.rs".into(),kind:EntryKind::File}]),
            _=>panic!("wrong result"),
        }
        match tools.execute(Request::PreviewEdit{path:"main.rs",expected:base,
            edit:Edit::Lines{start:2,end:2,replacement:"новий"}}).unwrap() {
            Observation::Preview{proposed} => assert_eq!(proposed,"first\r\nновий\r\n".as_bytes()),
            _=>panic!("wrong result"),
        }
        assert_eq!(fs::read(tmp.0.join("main.rs")).unwrap(),base);
        assert!(matches!(tools.execute(Request::PreviewEdit{path:"main.rs",expected:b"stale",
            edit:Edit::Exact{old:"first",new:"new",replace_all:false}}),Err(ToolCode::StaleRevision)));
    }

    #[test]
    fn refuses_protected_paths_and_alias_spellings_even_in_full_mode() {
        let tmp=Temp::new();
        let tools=WorkspaceTools::new(&tmp.0,PermissionMode::Full).unwrap();
        for path in ["../other","/etc/passwd","C:/Windows/a","a\\b","a//b","a/./b",
            ".git/config",".ENV.local","credentials.json","a/secret.pem","skills/a",
            "a:stream","CON.txt","COM¹.txt","a.","a ","SECRE~1.JSON","native-queue.v1"] {
            assert!(matches!(tools.execute(Request::ReadFile{path}),Err(ToolCode::PermissionDenied)), "{path}");
        }
    }

    #[test]
    fn hardlinks_and_large_files_are_not_read() {
        let tmp=Temp::new();
        let src=tmp.0.join("src.txt");
        fs::write(&src,b"sample").unwrap();
        fs::hard_link(&src,tmp.0.join("alias.txt")).unwrap();
        let tools=WorkspaceTools::new(&tmp.0,PermissionMode::Workspace).unwrap();
        assert!(tools.execute(Request::ReadFile{path:"alias.txt"}).is_err());
        File::create(tmp.0.join("large.txt")).unwrap().set_len(MAX_FILE as u64+1).unwrap();
        assert!(matches!(tools.execute(Request::ReadFile{path:"large.txt"}),Err(ToolCode::LimitExceeded)));
    }

    #[cfg(unix)]
    #[test]
    fn symlink_ancestor_and_leaf_are_refused() {
        let tmp=Temp::new(); let outside=Temp::new();
        fs::write(outside.0.join("a"),b"private").unwrap();
        std::os::unix::fs::symlink(&outside.0,tmp.0.join("link")).unwrap();
        std::os::unix::fs::symlink(outside.0.join("a"),tmp.0.join("leaf")).unwrap();
        let tools=WorkspaceTools::new(&tmp.0,PermissionMode::Full).unwrap();
        for path in ["link/a","leaf"] { assert!(matches!(
            tools.execute(Request::ReadFile{path}),Err(ToolCode::PermissionDenied))); }
    }

    #[test]
    fn queued_tools_reject_wrong_workspace_and_finished_ticket() {
        let profile=Temp::new(); let workspace=Temp::new(); let other=Temp::new();
        fs::write(workspace.0.join("a"),b"ok").unwrap();
        let tools=WorkspaceTools::new(&workspace.0,PermissionMode::Workspace).unwrap();
        let foreign=WorkspaceTools::new(&other.0,PermissionMode::Workspace).unwrap();
        let mut queue=NativeQueue::open(&profile.0).unwrap();
        let root=tools.workspace().to_str().unwrap();
        queue.enqueue(NewTask{id:"job".into(),chat_id:"chat".into(),workspace:root.into(),
            goal:"read".into(),from_user:true,dependencies:vec![]}).unwrap();
        let ticket=queue.reserve("chat",root).unwrap().unwrap();
        assert!(tools.execute_for_task(&queue,&ticket,Request::ReadFile{path:"a"}).is_ok());
        assert!(matches!(foreign.execute_for_task(&queue,&ticket,Request::ListDir{path:"."}),
            Err(ToolCode::PermissionDenied)));
        queue.settle_verified(&ticket,VerifiedOutcome::Completed,"done".into()).unwrap();
        assert!(matches!(tools.execute_for_task(&queue,&ticket,Request::ReadFile{path:"a"}),
            Err(ToolCode::PermissionDenied)));
    }
    fn setup_edit() -> (Temp, Temp, WorkspaceTools, NativeQueue, Ticket) {
        let profile=Temp::new(); let workspace=Temp::new();
        fs::write(workspace.0.join("a.rs"), b"one\r\ntwo\r\n").unwrap();
        let tools=WorkspaceTools::new(&workspace.0,PermissionMode::Workspace).unwrap();
        let mut queue=NativeQueue::open(&profile.0).unwrap();
        let root=tools.workspace().to_str().unwrap();
        queue.enqueue(NewTask{id:"job".into(),chat_id:"chat".into(),workspace:root.into(),
            goal:"edit".into(),from_user:true,dependencies:vec![]}).unwrap();
        let ticket=queue.reserve("chat",root).unwrap().unwrap();
        (profile,workspace,tools,queue,ticket)
    }
    fn proposal(tools: &WorkspaceTools, queue: &NativeQueue, ticket: &Ticket)
        -> Result<ReviewedEdit, ToolCode>
    {
        tools.prepare_reviewed_edit(queue,ticket,"a.rs",b"one\r\ntwo\r\n",
            Edit::Exact{old:"two",new:"три",replace_all:false})
    }

    #[test]
    fn reviewed_edit_persists_exact_backup_and_supports_separate_rollback() {
        let (profile,workspace,tools,mut queue,ticket)=setup_edit();
        let reviewed=proposal(&tools,&queue,&ticket).unwrap();
        assert_eq!(reviewed.proposed(),"one\r\nтри\r\n".as_bytes());
        assert_eq!(fs::read(workspace.0.join("a.rs")).unwrap(),reviewed.before());
        let receipt=tools.commit_reviewed_edit(&mut queue,reviewed,[1;16],[2;16]).unwrap();
        assert!(receipt.changed);
        assert_eq!(fs::read(workspace.0.join("a.rs")).unwrap(),"one\r\nтри\r\n".as_bytes());
        assert_eq!(tools.inspect_edit(&queue,&ticket,[1;16]),Ok(EditObservation::After));
        assert!(blackchpok_evidence_path(queue.evidence_root(),&ticket,[1;16]).exists());
        queue.settle_verified(&ticket,VerifiedOutcome::Completed,"done".into()).unwrap();
        drop(queue);
        let mut queue=NativeQueue::open(&profile.0).unwrap();
        let root=tools.workspace().to_str().unwrap();
        queue.enqueue(NewTask{id:"undo".into(),chat_id:"chat".into(),workspace:root.into(),
            goal:"rollback".into(),from_user:true,dependencies:vec![]}).unwrap();
        let undo=queue.reserve("chat",root).unwrap().unwrap();
        let reverse=tools.prepare_rollback(&queue,&ticket,[1;16],&undo).unwrap();
        assert_eq!(reverse.proposed(),b"one\r\ntwo\r\n");
        tools.commit_reviewed_edit(&mut queue,reverse,[3;16],[4;16]).unwrap();
        assert_eq!(fs::read(workspace.0.join("a.rs")).unwrap(),b"one\r\ntwo\r\n");
        assert_eq!(tools.inspect_edit(&queue,&ticket,[1;16]),Ok(EditObservation::Before));
        assert_eq!(tools.inspect_edit(&queue,&undo,[3;16]),Ok(EditObservation::After));
    }

    #[test]
    fn stale_review_and_read_only_cannot_mutate_or_claim() {
        let (_profile,workspace,tools,mut queue,ticket)=setup_edit();
        let review=proposal(&tools,&queue,&ticket).unwrap();
        let readonly=WorkspaceTools::new(&workspace.0,PermissionMode::ReadOnly).unwrap();
        assert!(matches!(proposal(&readonly,&queue,&ticket),Err(ToolCode::PermissionDenied)));
        assert!(matches!(readonly.commit_reviewed_edit(&mut queue,review,[1;16],[2;16]),
            Err(ToolCode::PermissionDenied)));
        let review=proposal(&tools,&queue,&ticket).unwrap();
        fs::write(workspace.0.join("a.rs"),b"foreign edit").unwrap();
        assert!(matches!(tools.commit_reviewed_edit(&mut queue,review,[3;16],[4;16]),
            Err(ToolCode::StaleRevision)));
        assert_eq!(fs::read(workspace.0.join("a.rs")).unwrap(),b"foreign edit");
        assert!(queue.tasks()[0].receipts().unwrap().is_empty());
    }

    #[test]
    fn interrupted_staging_preserves_pending_evidence_and_fences_task() {
        let (_profile,workspace,tools,mut queue,ticket)=setup_edit();
        let review=proposal(&tools,&queue,&ticket).unwrap();
        let stage=workspace.0.join(format!(".blackchpok-edit-{}.stage",blackchpok_hex([1;16])));
        fs::write(&stage,b"existing stage").unwrap();
        assert!(matches!(tools.commit_reviewed_edit(&mut queue,review,[1;16],[2;16]),
            Err(ToolCode::UncertainEffect)));
        assert_eq!(fs::read(&stage).unwrap(),b"existing stage");
        assert_eq!(fs::read(workspace.0.join("a.rs")).unwrap(),b"one\r\ntwo\r\n");
        assert_eq!(tools.inspect_edit(&queue,&ticket,[1;16]),Ok(EditObservation::Before));
        assert!(queue.tasks()[0].recovery_required);
        assert!(queue.settle_verified(&ticket,VerifiedOutcome::NoEffects,String::new()).is_err());
    }

    #[test]
    fn rollback_refuses_diverged_revision_and_evidence_codec_is_bounded() {
        let (_profile,workspace,tools,mut queue,ticket)=setup_edit();
        let review=proposal(&tools,&queue,&ticket).unwrap();
        let raw=Evidence::from_review(&review,[1;16],[2;16]).encode().unwrap();
        for n in 0..raw.len() { assert!(Evidence::decode(&raw[..n]).is_err()); }
        assert_eq!(Evidence::decode(&raw).unwrap().before,b"one\r\ntwo\r\n");
        let mut corrupted = raw.clone();
        let index = corrupted.len() - 9;
        corrupted[index] ^= 1;
        assert!(matches!(Evidence::decode(&corrupted),Err(ToolCode::StaleRevision)));
        tools.commit_reviewed_edit(&mut queue,review,[1;16],[2;16]).unwrap();
        fs::write(workspace.0.join("a.rs"),b"later edit").unwrap();
        assert_eq!(tools.inspect_edit(&queue,&ticket,[1;16]),Ok(EditObservation::Diverged));
        assert!(matches!(tools.prepare_rollback(&queue,&ticket,[1;16],&ticket),
            Err(ToolCode::StaleRevision)));
        assert_eq!(fs::read(workspace.0.join("a.rs")).unwrap(),b"later edit");
    }

    #[test]
    fn corrupted_backup_cannot_authorize_rollback() {
        let (_profile,workspace,tools,mut queue,ticket)=setup_edit();
        let review=proposal(&tools,&queue,&ticket).unwrap();
        tools.commit_reviewed_edit(&mut queue,review,[1;16],[2;16]).unwrap();
        let path=blackchpok_evidence_path(queue.evidence_root(),&ticket,[1;16]);
        let mut bytes=fs::read(&path).unwrap();
        let index=bytes.len()-9;
        bytes[index]^=1;
        fs::write(&path,bytes).unwrap();
        assert_eq!(tools.inspect_edit(&queue,&ticket,[1;16]),Err(ToolCode::StaleRevision));
        assert!(matches!(tools.prepare_rollback(&queue,&ticket,[1;16],&ticket),
            Err(ToolCode::StaleRevision)));
        assert_eq!(fs::read(workspace.0.join("a.rs")).unwrap(),"one\r\nтри\r\n".as_bytes());
    }

}
