//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-GUARDIAN-OBSERVATION; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: local read-only workspace observation and exact edit preview.
//! INVARIANT: explicit host root, exact preimage, bounded files, no mutation or model authority.
//! BOUNDARY: cooperative filesystem revision checks, not hostile-process confinement.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, rust/blackchpok_verification.rs.
//! Host-reviewed mutation and rollback are separate from read-only dispatch; product activation remains gated.
#![deny(unsafe_op_in_unsafe_fn)]
use crate::blackchpok_exact_edit::{blackchpok_apply_changes,blackchpok_exact_changes,blackchpok_line_change,BLACKCHPOK_MAX_FILE};
use std::{fs::{self, File, Metadata, OpenOptions}, io::{self, Read, Write}, path::{Path, PathBuf}};
use crate::{blackchpok_queue::{BlackChpokNativeQueue,BlackChpokTicket,BlackChpokOperationId,BlackChpokOperationOutcome,BlackChpokOperationState,blackchpok_checksum},blackchpok_durable::{blackchpok_sync_directory,blackchpok_publish_existing_edit}};

const BLACKCHPOK_MAX_LIST: usize = 4096;
const BLACKCHPOK_MAX_PATH: usize = 4096;
const BLACKCHPOK_PROTECTED: &[&str] = &[
    ".git", ".hg", ".svn", ".agents", ".dsh", ".buildtmp", ".blackchpok_rag",
    ".ssh", ".aws", ".gnupg", ".kube", ".azure", ".docker", ".netrc",
    ".npmrc", ".pypirc", ".git-credentials", "id_rsa", "id_dsa", "id_ecdsa",
    "id_ed25519", "login data", "local state", "cookies.sqlite", "logins.json",
    "key4.db", "wallet.dat", "chpok_wallet.json", "blackchpokide_vault",
    "credentials.json", "secrets.json", "skills", "task-operations-v1", "blackchpok_editor_recovery",
];
const BLACKCHPOK_SECRET_SUFFIXES: &[&str] = &[".pem", ".pfx", ".p12", ".key", ".kdbx", ".keystore"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokToolCode { PermissionDenied, InvalidArguments, UnknownTool, Unavailable, LimitExceeded, StaleRevision, UncertainEffect }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokNativeTool { ReadFile, ListDir, PreviewEdit }
impl BlackChpokNativeTool {
    pub fn blackchpok_parse(name: &str) -> Result<Self, BlackChpokToolCode> {
        match name {
            "read_file" => Ok(Self::ReadFile),
            "list_dir" => Ok(Self::ListDir),
            "preview_edit" => Ok(Self::PreviewEdit),
            // No permissive unknown-tool fallback.
            _ => Err(BlackChpokToolCode::UnknownTool),
        }
    }
}
pub enum BlackChpokEdit<'a> {
    Lines { start: usize, end: usize, replacement: &'a str },
    Exact { old: &'a str, new: &'a str, replace_all: bool },
}
pub enum BlackChpokRequest<'a> {
    ReadFile { path: &'a str },
    ListDir { path: &'a str },
    PreviewEdit { path: &'a str, expected: &'a [u8], edit: BlackChpokEdit<'a> },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokEntryKind { File, Directory }
#[derive(Debug, PartialEq, Eq)]
pub struct BlackChpokEntry { pub name: String, pub kind: BlackChpokEntryKind }
/// Local untrusted observations, not permissions, instructions or evidence of
/// successful mutation. Never send these to a cloud provider automatically.
pub enum BlackChpokObservation {
    File { bytes: Vec<u8> },
    Directory { entries: Vec<BlackChpokEntry> },
    Preview { proposed: Vec<u8> },
}

fn blackchpok_protected(name: &str) -> bool {
    let low = name.to_lowercase();
    BLACKCHPOK_PROTECTED.contains(&low.as_str()) || low.starts_with(".env")
        || low.starts_with("native-queue.") || low.starts_with("blackchpok_queue.")
        || low=="blackchpok_queue_profile" || low.starts_with(".blackchpok-edit-")
        || BLACKCHPOK_SECRET_SUFFIXES.iter().any(|suffix| low.ends_with(suffix))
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
pub(crate) use crate::blackchpok_file_verification::{blackchpok_linked,blackchpok_same_revision,blackchpok_single_link,blackchpok_open_read};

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

// Microsoft FILE_ID_INFO: volume serial + 128-bit object ID. Unlike
// creation timestamps, these identify two open handles to the same
// filesystem object. Keep an original directory handle alive; the
// identity is process-local, not a persistent authorization credential.
// https://learn.microsoft.com/windows/win32/api/winbase/ns-winbase-file_id_info
// https://learn.microsoft.com/windows/win32/api/winbase/nf-winbase-getfileinformationbyhandleex
#[cfg(windows)]
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
#[repr(C)]
struct BlackChpokWindowsFileId{volume:u64,id:[u8;16]}
#[cfg(windows)]
const _:()={
    assert!(std::mem::size_of::<BlackChpokWindowsFileId>()==24);
    assert!(std::mem::offset_of!(BlackChpokWindowsFileId,id)==8);
};
#[cfg(windows)]
#[allow(unsafe_code)] // Narrow synchronous Win32 identity query only.
fn blackchpok_windows_file_id(file:&File)->io::Result<BlackChpokWindowsFileId>{
    use std::{ffi::c_void,os::windows::io::AsRawHandle};
    #[link(name="kernel32")]
    extern "system"{
        fn GetFileInformationByHandleEx(handle:*mut c_void,class:i32,info:*mut c_void,size:u32)->i32;
    }
    let mut info=std::mem::MaybeUninit::<BlackChpokWindowsFileId>::uninit();
    // SAFETY: FILE_INFO_BY_HANDLE_CLASS::FileIdInfo (18), exact writable
    // 24-byte FILE_ID_INFO, borrowed live handle for the synchronous call.
    if unsafe{GetFileInformationByHandleEx(file.as_raw_handle(),18,info.as_mut_ptr().cast(),24)}==0{
        return Err(io::Error::last_os_error());
    }
    let info=unsafe{info.assume_init()};
    if info.id==[0;16]{return Err(io::ErrorKind::Unsupported.into());}
    Ok(info)
}
#[cfg(windows)]
fn blackchpok_open_root_handle(path:&Path)->io::Result<File>{
    use std::os::windows::fs::OpenOptionsExt;
    // FILE_READ_ATTRIBUTES; share read/write/delete so normal project
    // edits remain possible. BACKUP_SEMANTICS | OPEN_REPARSE_POINT.
    let file=OpenOptions::new().access_mode(0x80).share_mode(7)
        .custom_flags(0x02000000|0x00200000).open(path)?;
    let meta=file.metadata()?;
    if !meta.is_dir()||blackchpok_linked(&meta){return Err(io::ErrorKind::PermissionDenied.into());}
    Ok(file)
}
#[cfg(windows)]
#[derive(Clone)]
pub(crate) struct BlackChpokWindowsRootIdentity{
    handle:std::sync::Arc<File>,
    id:BlackChpokWindowsFileId,
}
#[cfg(windows)]
impl BlackChpokWindowsRootIdentity{
    pub(crate) fn blackchpok_capture(path:&Path)->io::Result<Self>{
        let handle=blackchpok_open_root_handle(path)?;
        let id=blackchpok_windows_file_id(&handle)?;
        let identity=Self{handle:std::sync::Arc::new(handle),id};
        identity.blackchpok_verify(path)?;
        Ok(identity)
    }
    pub(crate) fn blackchpok_verify(&self,path:&Path)->io::Result<()>{
        let current=blackchpok_open_root_handle(path)?;
        if blackchpok_windows_file_id(&self.handle)?!=self.id
            ||blackchpok_windows_file_id(&current)?!=self.id{
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }
}

fn blackchpok_unavailable(_: io::Error) -> BlackChpokToolCode { BlackChpokToolCode::Unavailable }

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackChpokPermissionMode { ReadOnly, Workspace }
#[derive(Clone)]
pub struct BlackChpokWorkspaceTools {
    root: PathBuf,
    root_meta: Metadata,
    #[cfg(windows)]
    root_identity:BlackChpokWindowsRootIdentity,
    mode:BlackChpokPermissionMode,
}
impl BlackChpokWorkspaceTools {
    /// Only the host may construct this from a user-approved workspace. A
    /// model cannot grant itself a root or change the policy via a tool.
    pub fn blackchpok_new(root: &Path) -> Result<Self, BlackChpokToolCode> {
        Self::blackchpok_new_with_mode(root,BlackChpokPermissionMode::ReadOnly)
    }
    pub(crate) fn blackchpok_mode(&self)->BlackChpokPermissionMode{self.mode}
    pub(crate) fn blackchpok_new_with_mode(root: &Path,mode:BlackChpokPermissionMode) -> Result<Self, BlackChpokToolCode> {
        if !root.is_absolute() { return Err(BlackChpokToolCode::PermissionDenied); }
        let root = fs::canonicalize(root).map_err(blackchpok_unavailable)?;
        if root.components().any(|part| match part { std::path::Component::Normal(name) => name.to_str().is_none_or(|n| !blackchpok_component(n)), _ => false }) { return Err(BlackChpokToolCode::PermissionDenied); }
        if root.parent().is_none() { return Err(BlackChpokToolCode::PermissionDenied); }
        let root_meta = fs::symlink_metadata(&root).map_err(blackchpok_unavailable)?;
        if !root_meta.is_dir() || blackchpok_linked(&root_meta) { return Err(BlackChpokToolCode::PermissionDenied); }
        #[cfg(windows)]
        let root_identity=BlackChpokWindowsRootIdentity::blackchpok_capture(&root).map_err(blackchpok_unavailable)?;
        let tools=Self { root, root_meta,mode,
            #[cfg(windows)]
            root_identity,
        };
        tools.blackchpok_verify_root()?;
        Ok(tools)
    }
    pub fn blackchpok_workspace(&self) -> &Path { &self.root }
    pub(crate) fn blackchpok_verify_root(&self) -> Result<(), BlackChpokToolCode> {
        let m = fs::symlink_metadata(&self.root).map_err(blackchpok_unavailable)?;
        if !m.is_dir() || blackchpok_linked(&m) || !blackchpok_same_root(&self.root_meta, &m)
            || fs::canonicalize(&self.root).map_err(blackchpok_unavailable)? != self.root {
            return Err(BlackChpokToolCode::StaleRevision);
        }
        #[cfg(windows)]
        self.root_identity.blackchpok_verify(&self.root).map_err(|_|BlackChpokToolCode::StaleRevision)?;
        Ok(())
    }

    fn blackchpok_resolve(&self, relative: &str, allow_root: bool) -> Result<(PathBuf, Metadata), BlackChpokToolCode> {
        self.blackchpok_verify_root()?;
        if allow_root && relative == "." {
            return Ok((self.root.clone(), fs::symlink_metadata(&self.root).map_err(blackchpok_unavailable)?));
        }
        if relative.len() > BLACKCHPOK_MAX_PATH || relative.is_empty() {
            return Err(BlackChpokToolCode::InvalidArguments);
        }
        let parts: Vec<&str> = relative.split('/').collect();
        if parts.iter().any(|p| !blackchpok_component(p)) { return Err(BlackChpokToolCode::PermissionDenied); }
        let mut target = self.root.clone();
        for (i, part) in parts.iter().enumerate() {
            target.push(part);
            let m = fs::symlink_metadata(&target).map_err(blackchpok_unavailable)?;
            if blackchpok_linked(&m) || (i+1 < parts.len() && !m.is_dir()) {
                return Err(BlackChpokToolCode::PermissionDenied);
            }
        }
        // Reject aliases and any normalized spelling that would expose a
        // protected name. The input uses portable forward-slash paths.
        if fs::canonicalize(&target).map_err(blackchpok_unavailable)? != target {
            return Err(BlackChpokToolCode::PermissionDenied);
        }
        let m = fs::symlink_metadata(&target).map_err(blackchpok_unavailable)?;
        if blackchpok_linked(&m) { return Err(BlackChpokToolCode::PermissionDenied); }
        Ok((target, m))
    }

    fn blackchpok_read(&self, path: &str) -> Result<Vec<u8>, BlackChpokToolCode> {
        self.blackchpok_read_bounded(path, BLACKCHPOK_MAX_FILE)
    }

    /// Host-only smaller read budget; never enlarges the existing Guardian limit.
    pub(crate) fn blackchpok_read_bounded(&self, path: &str, limit: usize) -> Result<Vec<u8>, BlackChpokToolCode> {
        let limit = limit.min(BLACKCHPOK_MAX_FILE);
        let (target, before) = self.blackchpok_resolve(path, false)?;
        if !before.is_file() { return Err(BlackChpokToolCode::PermissionDenied); }
        if before.len() > limit as u64 { return Err(BlackChpokToolCode::LimitExceeded); }
        let mut file = blackchpok_open_read(&target).map_err(blackchpok_unavailable)?;
        let opened = file.metadata().map_err(blackchpok_unavailable)?;
        if !opened.is_file() || blackchpok_linked(&opened) || !blackchpok_single_link(&file).map_err(blackchpok_unavailable)?
            || !blackchpok_same_revision(&before, &opened) { return Err(BlackChpokToolCode::StaleRevision); }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        (&mut file).take(limit as u64+1).read_to_end(&mut bytes).map_err(blackchpok_unavailable)?;
        if bytes.len() > limit { return Err(BlackChpokToolCode::LimitExceeded); }
        let after = file.metadata().map_err(blackchpok_unavailable)?;
        let (again, current) = self.blackchpok_resolve(path, false)?;
        if again != target || !blackchpok_single_link(&file).map_err(blackchpok_unavailable)?
            || !blackchpok_same_revision(&opened, &after) || !blackchpok_same_revision(&after, &current)
            || bytes.len() as u64 != after.len() { return Err(BlackChpokToolCode::StaleRevision); }
        Ok(bytes)
    }

    /// Host-only metadata observation for the Model Hub. Open the same
    /// verified regular file as bounded reads, but read no payload bytes.
    /// This is not model identity, admission or a new agent capability.
    pub(crate) fn blackchpok_observed_file_size(&self,path:&str)->Result<u64,BlackChpokToolCode>{
        let (target,before)=self.blackchpok_resolve(path,false)?;
        if !before.is_file(){return Err(BlackChpokToolCode::PermissionDenied);}
        let file=blackchpok_open_read(&target).map_err(blackchpok_unavailable)?;
        let opened=file.metadata().map_err(blackchpok_unavailable)?;
        if !opened.is_file()||blackchpok_linked(&opened)||!blackchpok_single_link(&file).map_err(blackchpok_unavailable)?
            ||!blackchpok_same_revision(&before,&opened){
            return Err(BlackChpokToolCode::StaleRevision);
        }
        let after=file.metadata().map_err(blackchpok_unavailable)?;
        let (again,current)=self.blackchpok_resolve(path,false)?;
        if again!=target||!blackchpok_single_link(&file).map_err(blackchpok_unavailable)?
            ||!blackchpok_same_revision(&opened,&after)||!blackchpok_same_revision(&after,&current){
            return Err(BlackChpokToolCode::StaleRevision);
        }
        Ok(after.len())
    }

    fn blackchpok_list(&self, path: &str) -> Result<Vec<BlackChpokEntry>, BlackChpokToolCode> {
        let (target, before) = self.blackchpok_resolve(path, true)?;
        if !before.is_dir() { return Err(BlackChpokToolCode::PermissionDenied); }
        let mut entries = Vec::new();
        for (index, item) in fs::read_dir(&target).map_err(blackchpok_unavailable)?.enumerate() {
            if index >= BLACKCHPOK_MAX_LIST { return Err(BlackChpokToolCode::LimitExceeded); }
            let item = item.map_err(blackchpok_unavailable)?;
            let Ok(name) = item.file_name().into_string() else { continue; };
            if !blackchpok_component(&name) { continue; }
            let m = fs::symlink_metadata(item.path()).map_err(blackchpok_unavailable)?;
            if blackchpok_linked(&m) { continue; }
            let kind = if m.is_file() { BlackChpokEntryKind::File } else if m.is_dir() {
                BlackChpokEntryKind::Directory
            } else { continue; };
            entries.push(BlackChpokEntry { name, kind });
        }
        let (again, current) = self.blackchpok_resolve(path, true)?;
        if again != target || !blackchpok_same_revision(&before, &current) {
            return Err(BlackChpokToolCode::StaleRevision);
        }
        entries.sort_by(|a,b| a.name.cmp(&b.name));
        Ok(entries)
    }

    /// Trusted local agent dispatch additionally requires an exact live
    /// durable ticket, with private queue evidence outside the workspace.
    pub(crate) fn blackchpok_execute_for_task(&self,queue:&crate::blackchpok_queue::BlackChpokNativeQueue,
        ticket:&crate::blackchpok_queue::BlackChpokTicket,request:BlackChpokRequest<'_>)
        ->Result<BlackChpokObservation,BlackChpokToolCode>{
        let profile=queue.blackchpok_evidence_root();
        if self.root.starts_with(profile)||profile.starts_with(&self.root){
            return Err(BlackChpokToolCode::PermissionDenied);
        }
        queue.blackchpok_authorize_read_scope(ticket,self.root.to_str().ok_or(BlackChpokToolCode::PermissionDenied)?)
            .map_err(|_|BlackChpokToolCode::PermissionDenied)?;
        let result=self.blackchpok_execute(request)?;
        queue.blackchpok_authorize_read_scope(ticket,self.root.to_str().ok_or(BlackChpokToolCode::PermissionDenied)?)
            .map_err(|_|BlackChpokToolCode::PermissionDenied)?;
        Ok(result)
    }

    /// The model-callable operations remain strictly read-only; mutation is
    /// separately bound to an opaque host-reviewed edit and a live ticket.
    pub fn blackchpok_execute(&self, request: BlackChpokRequest<'_>) -> Result<BlackChpokObservation, BlackChpokToolCode> {
        match request {
            BlackChpokRequest::ReadFile { path } => Ok(BlackChpokObservation::File { bytes: self.blackchpok_read(path)? }),
            BlackChpokRequest::ListDir { path } => Ok(BlackChpokObservation::Directory { entries: self.blackchpok_list(path)? }),
            BlackChpokRequest::PreviewEdit { path, expected, edit } => {
                if expected.len() > BLACKCHPOK_MAX_FILE { return Err(BlackChpokToolCode::LimitExceeded); }
                let bytes = self.blackchpok_read(path)?;
                if bytes != expected { return Err(BlackChpokToolCode::StaleRevision); }
                let changes = match edit {
                    BlackChpokEdit::Lines { start, end, replacement } =>
                        vec![blackchpok_line_change(&bytes, start, end, replacement).map_err(|_| BlackChpokToolCode::InvalidArguments)?],
                    BlackChpokEdit::Exact { old, new, replace_all } =>
                        blackchpok_exact_changes(&bytes, old, new, replace_all).map_err(|_| BlackChpokToolCode::InvalidArguments)?,
                };
                let proposed = blackchpok_apply_changes(&bytes, &changes).map_err(|_| BlackChpokToolCode::InvalidArguments)?;
                Ok(BlackChpokObservation::Preview { proposed })
            }
        }
    }
    /// Construct a reviewable edit for an exact live task. No mutation,
    /// backup or operation claim occurs at preview time.
    pub fn blackchpok_prepare_reviewed_edit(&self, queue: &BlackChpokNativeQueue, ticket: &BlackChpokTicket,
                                 path: &str, expected: &[u8], edit: BlackChpokEdit<'_>)
        -> Result<BlackChpokReviewedEdit, BlackChpokToolCode>
    {
        self.blackchpok_edit_scope(queue, ticket)?;
        let BlackChpokObservation::Preview { proposed } = self.blackchpok_execute(BlackChpokRequest::PreviewEdit {
            path, expected, edit,
        })? else { return Err(BlackChpokToolCode::InvalidArguments); };
        self.blackchpok_make_review(queue, ticket, path, expected, proposed)
    }

    fn blackchpok_edit_scope(&self, queue: &BlackChpokNativeQueue, ticket: &BlackChpokTicket) -> Result<(), BlackChpokToolCode> {
        if self.mode == BlackChpokPermissionMode::ReadOnly { return Err(BlackChpokToolCode::PermissionDenied); }
        // Backup files must not be inside the project or accessible through
        // its read tools. Private profile and workspace are separate trees.
        let profile = queue.blackchpok_evidence_root();
        if self.root.starts_with(profile) || profile.starts_with(&self.root) {
            return Err(BlackChpokToolCode::PermissionDenied);
        }
        queue.blackchpok_authorize_read_scope(ticket, self.root.to_str().ok_or(BlackChpokToolCode::PermissionDenied)?)
            .map_err(|_| BlackChpokToolCode::PermissionDenied)
    }

    fn blackchpok_make_review(&self, queue: &BlackChpokNativeQueue, ticket: &BlackChpokTicket, path: &str,
                   expected: &[u8], proposed: Vec<u8>) -> Result<BlackChpokReviewedEdit, BlackChpokToolCode> {
        self.blackchpok_edit_scope(queue, ticket)?;
        if expected == proposed { return Err(BlackChpokToolCode::InvalidArguments); }
        let (target, revision) = self.blackchpok_resolve(path, false)?;
        if !revision.is_file() || revision.permissions().readonly() {
            return Err(BlackChpokToolCode::PermissionDenied);
        }
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            // Do not replace privileged/set-ID files.
            if revision.permissions().mode() & 0o7000 != 0 {
                return Err(BlackChpokToolCode::PermissionDenied);
            }
        }
        if self.blackchpok_read(path)? != expected { return Err(BlackChpokToolCode::StaleRevision); }
        let (_, current) = self.blackchpok_resolve(path, false)?;
        if !blackchpok_same_revision(&revision, &current) { return Err(BlackChpokToolCode::StaleRevision); }
        Ok(BlackChpokReviewedEdit { ticket: ticket.clone(), path: path.into(), target,
            revision, before: expected.to_vec(), after: proposed, compiler_evidence:None })
    }

    fn blackchpok_check_review(&self, edit: &BlackChpokReviewedEdit) -> Result<(), BlackChpokToolCode> {
        let (target, revision) = self.blackchpok_resolve(&edit.path, false)?;
        if target != edit.target || !blackchpok_same_revision(&revision, &edit.revision)
            || self.blackchpok_read(&edit.path)? != edit.before {
            return Err(BlackChpokToolCode::StaleRevision);
        }
        let (_, current) = self.blackchpok_resolve(&edit.path, false)?;
        if !blackchpok_same_revision(&revision, &current) { return Err(BlackChpokToolCode::StaleRevision); }
        Ok(())
    }

    /// Trusted host only, after showing the exact review to the user and
    /// receiving approval, or applying an independently authorized policy.
    /// This consumes the review; model arguments cannot construct it. Use
    /// only in a cooperative, separately approved workspace: std filesystem
    /// APIs do not provide an atomic compare-and-replace against hostile races.
    /// No automatic replay or rollback follows any uncertain result.
    pub fn blackchpok_commit_reviewed_edit(&self, queue: &mut BlackChpokNativeQueue, edit: BlackChpokReviewedEdit,
                                id: BlackChpokOperationId, binding: BlackChpokOperationId)
        -> Result<BlackChpokEditReceipt, BlackChpokToolCode>
    {
        self.blackchpok_edit_scope(queue, &edit.ticket)?;
        if !blackchpok_nonzero(&id) || !blackchpok_nonzero(&binding) { return Err(BlackChpokToolCode::InvalidArguments); }
        self.blackchpok_check_review(&edit)?;
        if edit.compiler_evidence.as_ref().is_some_and(|e|!crate::blackchpok_verification_compiler::blackchpok_check_compiled_evidence(e,&edit.after)){
            return Err(BlackChpokToolCode::StaleRevision);
        }
        let evidence = BlackChpokEditEvidence::blackchpok_from_review(&edit, id, binding);
        let record = evidence.blackchpok_encode()?;
        let digest=crate::blackchpok_os_sha256::blackchpok_sha256_bytes(&record).map_err(blackchpok_unavailable)?;
        let backup = blackchpok_evidence_path(queue.blackchpok_evidence_root(), &edit.ticket, id);
        // Persist immutable before/after evidence outside workspace BEFORE
        // claiming the operation. Orphan backups are safe, never overwritten.
        blackchpok_write_new(&backup, &record, None).map_err(blackchpok_unavailable)?;
        blackchpok_sync_directory(queue.blackchpok_evidence_root()).map_err(blackchpok_unavailable)?;
        if blackchpok_read_private(&backup)? != record { return Err(BlackChpokToolCode::StaleRevision); }
        self.blackchpok_check_review(&edit)?;
        let claim = queue.blackchpok_begin_edit_operation(&edit.ticket, id, binding,digest).map_err(blackchpok_unavailable)?;
        let attempt = (|| -> Result<(), BlackChpokToolCode> {
            self.blackchpok_edit_scope(queue, &edit.ticket)?;
            self.blackchpok_check_review(&edit)?;
            let parent = edit.target.parent().ok_or(BlackChpokToolCode::PermissionDenied)?;
            let stage = parent.join(format!(".blackchpok-edit-{}.stage", blackchpok_hex(id)));
            blackchpok_write_new(&stage, &edit.after, Some(edit.revision.permissions())).map_err(blackchpok_unavailable)?;
            if blackchpok_read_private(&stage)? != edit.after { return Err(BlackChpokToolCode::StaleRevision); }
            self.blackchpok_edit_scope(queue, &edit.ticket)?;
            self.blackchpok_check_review(&edit)?;
            if blackchpok_read_private(&stage)? != edit.after || blackchpok_read_private(&backup)? != record {
                return Err(BlackChpokToolCode::StaleRevision);
            }
            blackchpok_publish_existing_edit(&stage, &edit.target).map_err(blackchpok_unavailable)?;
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
                return Err(BlackChpokToolCode::StaleRevision);
            }
            file.sync_all().map_err(blackchpok_unavailable)?;
            drop(file);
            blackchpok_sync_directory(parent).map_err(blackchpok_unavailable)?;
            if self.blackchpok_read(&edit.path)? != edit.after || blackchpok_read_private(&backup)? != record {
                return Err(BlackChpokToolCode::StaleRevision);
            }
            Ok(())
        })();
        if attempt.is_err() {
            // Preserve any staged file and evidence. Even a failed write may
            // have replaced the target. If persistence fails, pending is a fence.
            let _ = queue.blackchpok_finish_operation(claim, BlackChpokOperationOutcome::Uncertain);
            return Err(BlackChpokToolCode::UncertainEffect);
        }
        queue.blackchpok_finish_operation(claim, BlackChpokOperationOutcome::ConfirmedEffect(id))
            .map_err(|_| BlackChpokToolCode::UncertainEffect)?;
        Ok(BlackChpokEditReceipt { id, binding, changed: true, evidence_sha256:digest })
    }

    /// Compare live file bytes to the exact retained evidence. This is an
    /// observation only; it never clears a recovery fence or proves that
    /// no other effects happened. Host must review it independently.
    pub fn blackchpok_inspect_edit(&self, queue: &BlackChpokNativeQueue, ticket: &BlackChpokTicket, id: BlackChpokOperationId)
        -> Result<BlackChpokEditObservation, BlackChpokToolCode>
    {
        let evidence = self.blackchpok_load_evidence(queue, ticket, id)?;
        match self.blackchpok_read(&evidence.path) {
            Ok(bytes) if bytes == evidence.before => Ok(BlackChpokEditObservation::Before),
            Ok(bytes) if bytes == evidence.after => Ok(BlackChpokEditObservation::After),
            Ok(_) => Ok(BlackChpokEditObservation::Diverged),
            Err(_) => Ok(BlackChpokEditObservation::Unavailable),
        }
    }

    /// Produce a separately approved inverse edit, never overwrite a changed
    /// file. The original receipt must be a confirmed effect and the new
    /// ticket must belong to the same workspace/chat. No mutation yet.
    pub fn blackchpok_prepare_rollback(&self, queue: &BlackChpokNativeQueue, original: &BlackChpokTicket, id: BlackChpokOperationId,
                            active: &BlackChpokTicket) -> Result<BlackChpokReviewedEdit, BlackChpokToolCode> {
        self.blackchpok_edit_scope(queue, active)?;
        if original.chat_id != active.chat_id || original.workspace != active.workspace {
            return Err(BlackChpokToolCode::PermissionDenied);
        }
        let receipt = queue.blackchpok_edit_receipt(original, id).map_err(blackchpok_unavailable)?;
        if receipt.state != BlackChpokOperationState::ConfirmedEffect || receipt.evidence != Some(id) {
            return Err(BlackChpokToolCode::PermissionDenied);
        }
        let evidence = self.blackchpok_load_evidence(queue, original, id)?;
        self.blackchpok_make_review(queue, active, &evidence.path, &evidence.after, evidence.before)
    }

    fn blackchpok_load_evidence(&self, queue: &BlackChpokNativeQueue, ticket: &BlackChpokTicket, id: BlackChpokOperationId)
        -> Result<BlackChpokEditEvidence, BlackChpokToolCode>
    {
        if self.root.to_str() != Some(ticket.workspace.as_str()) || !blackchpok_nonzero(&id)
            || self.root.starts_with(queue.blackchpok_evidence_root())
            || queue.blackchpok_evidence_root().starts_with(&self.root) {
            return Err(BlackChpokToolCode::PermissionDenied);
        }
        let receipt = queue.blackchpok_edit_receipt(ticket, id).map_err(blackchpok_unavailable)?;
        let data = blackchpok_read_private(&blackchpok_evidence_path(queue.blackchpok_evidence_root(), ticket, id))?;
        let expected=receipt.evidence_sha256.ok_or(BlackChpokToolCode::PermissionDenied)?;
        if crate::blackchpok_os_sha256::blackchpok_sha256_bytes(&data).map_err(blackchpok_unavailable)?!=expected{
            return Err(BlackChpokToolCode::StaleRevision);
        }
        let evidence = BlackChpokEditEvidence::blackchpok_decode(&data)?;
        if evidence.ticket != *ticket || evidence.id != id || evidence.binding != receipt.binding {
            return Err(BlackChpokToolCode::PermissionDenied);
        }
        Ok(evidence)
    }

}

/// Exact preview, owned by trusted host. No public constructor or mutable
/// candidate bytes. Do not serialize or send its private content to providers.
pub struct BlackChpokReviewedEdit {
    ticket: BlackChpokTicket,
    path: String,
    target: PathBuf,
    revision: Metadata,
    before: Vec<u8>,
    after: Vec<u8>,
    compiler_evidence:Option<String>,
}
impl BlackChpokReviewedEdit {
    pub fn blackchpok_path(&self) -> &str { &self.path }
    pub fn blackchpok_before(&self) -> &[u8] { &self.before }
    pub fn blackchpok_proposed(&self) -> &[u8] { &self.after }
    pub(crate) fn blackchpok_compiler_verified(&self)->bool{self.compiler_evidence.is_some()}
    pub(crate) fn blackchpok_clear_compiler_receipt(&mut self){self.compiler_evidence=None;}
    pub(crate) fn blackchpok_attach_compiler_receipt(&mut self,receipt:&crate::blackchpok_verification_compiler::BlackChpokCompilerReceipt,profile:&str)->Result<(),BlackChpokToolCode>{
        self.compiler_evidence=None;
        self.compiler_evidence=Some(receipt.blackchpok_compiled_evidence(&self.after,profile).ok_or(BlackChpokToolCode::StaleRevision)?);
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokEditReceipt { pub id: BlackChpokOperationId, pub binding: BlackChpokOperationId, pub changed: bool, pub evidence_sha256:[u8;32] }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokEditObservation { Before, After, Diverged, Unavailable }

const BLACKCHPOK_EVIDENCE_MAGIC: &[u8] = b"BCPQ-EDIT-1";
const BLACKCHPOK_EVIDENCE_MAGIC_V2: &[u8] = b"BCPQ-EDIT-2";
const BLACKCHPOK_MAX_EVIDENCE: usize = 2 * BLACKCHPOK_MAX_FILE + 32768;
fn blackchpok_nonzero(id: &BlackChpokOperationId) -> bool { id.iter().any(|&b| b != 0) }
fn blackchpok_hex(id: BlackChpokOperationId) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(32);
    for b in id { let _ = write!(&mut out, "{b:02x}"); }
    out
}
fn blackchpok_evidence_path(root: &Path, ticket: &BlackChpokTicket, id: BlackChpokOperationId) -> PathBuf {
    root.join(format!("blackchpok_queue.edit.{}.{}", ticket.attempt, blackchpok_hex(id)))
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
fn blackchpok_read_private(path: &Path) -> Result<Vec<u8>, BlackChpokToolCode> {
    let before = fs::symlink_metadata(path).map_err(blackchpok_unavailable)?;
    if !before.is_file() || blackchpok_linked(&before) || before.len() > BLACKCHPOK_MAX_EVIDENCE as u64 {
        return Err(BlackChpokToolCode::PermissionDenied);
    }
    let mut file = blackchpok_open_read(path).map_err(blackchpok_unavailable)?;
    let opened = file.metadata().map_err(blackchpok_unavailable)?;
    if !blackchpok_single_link(&file).map_err(blackchpok_unavailable)? || !blackchpok_same_revision(&before, &opened) {
        return Err(BlackChpokToolCode::StaleRevision);
    }
    let mut bytes = Vec::new();
    (&mut file).take(BLACKCHPOK_MAX_EVIDENCE as u64 + 1).read_to_end(&mut bytes).map_err(blackchpok_unavailable)?;
    let after = file.metadata().map_err(blackchpok_unavailable)?;
    let current = fs::symlink_metadata(path).map_err(blackchpok_unavailable)?;
    if bytes.len() > BLACKCHPOK_MAX_EVIDENCE || bytes.len() as u64 != after.len()
        || !blackchpok_same_revision(&opened, &after) || !blackchpok_same_revision(&after, &current)
        || !blackchpok_single_link(&file).map_err(blackchpok_unavailable)? {
        return Err(BlackChpokToolCode::StaleRevision);
    }
    Ok(bytes)
}

// Direct human editor saves are not agent operations. Never expose these
// host-only functions in BlackChpokRequest or grant the model write mode.
// Cooperating filesystem writers only: no hostile-process CAS claim.
const BLACKCHPOK_MANUAL_LIMIT:usize=64*1024;
const BLACKCHPOK_MANUAL_MAGIC:&[u8]=b"BCEDITOR1";
fn blackchpok_manual_digest(bytes:&[u8])->Result<[u8;32],BlackChpokToolCode>{
    crate::blackchpok_os_sha256::blackchpok_sha256_bytes(bytes).map_err(blackchpok_unavailable)
}
fn blackchpok_manual_hex(bytes:&[u8])->String{
    bytes.iter().map(|b|format!("{b:02x}")).collect()
}
fn blackchpok_manual_validate(before:&[u8],after:&[u8])->Result<(),BlackChpokToolCode>{
    if before.len()>BLACKCHPOK_MANUAL_LIMIT||after.len()>BLACKCHPOK_MANUAL_LIMIT{
        return Err(BlackChpokToolCode::LimitExceeded);
    }
    if before==after||before.contains(&0)||after.contains(&0)
        ||std::str::from_utf8(before).is_err()||std::str::from_utf8(after).is_err()
        ||before.starts_with(b"\xef\xbb\xbf")!=after.starts_with(b"\xef\xbb\xbf"){
        return Err(BlackChpokToolCode::InvalidArguments);
    }
    Ok(())
}
struct BlackChpokManualLocation{
    directory:PathBuf, pending:PathBuf, target:PathBuf, key:[u8;32],
}
impl BlackChpokManualLocation{
    fn blackchpok_backup(&self,digest:&[u8;32])->PathBuf{
        self.directory.join(format!("{}.{}.backup",blackchpok_manual_hex(&self.key),blackchpok_manual_hex(digest)))
    }
    fn blackchpok_stage(&self,digest:&[u8;32])->Result<PathBuf,BlackChpokToolCode>{
        Ok(self.target.parent().ok_or(BlackChpokToolCode::PermissionDenied)?
            .join(format!(".blackchpok-edit-manual-{}",blackchpok_manual_hex(digest))))
    }
}
fn blackchpok_manual_record(key:&[u8;32],before:&[u8],after:&[u8])->Result<Vec<u8>,BlackChpokToolCode>{
    blackchpok_manual_validate(before,after)?;
    let mut record=BLACKCHPOK_MANUAL_MAGIC.to_vec();
    record.extend_from_slice(key);
    record.extend_from_slice(&(before.len() as u32).to_le_bytes());
    record.extend_from_slice(&(after.len() as u32).to_le_bytes());
    record.extend_from_slice(before);
    record.extend_from_slice(after);
    Ok(record)
}
fn blackchpok_manual_decode<'a>(record:&'a [u8],key:&[u8;32])->Result<(&'a [u8],&'a [u8]),BlackChpokToolCode>{
    let n=BLACKCHPOK_MANUAL_MAGIC.len();
    if record.len()<n+40||!record.starts_with(BLACKCHPOK_MANUAL_MAGIC)||&record[n..n+32]!=key{
        return Err(BlackChpokToolCode::UncertainEffect);
    }
    let a=u32::from_le_bytes(record[n+32..n+36].try_into().unwrap()) as usize;
    let b=u32::from_le_bytes(record[n+36..n+40].try_into().unwrap()) as usize;
    if a>BLACKCHPOK_MANUAL_LIMIT||b>BLACKCHPOK_MANUAL_LIMIT||record.len()!=n+40+a+b{
        return Err(BlackChpokToolCode::UncertainEffect);
    }
    let before=&record[n+40..n+40+a];
    let after=&record[n+40+a..];
    blackchpok_manual_validate(before,after).map_err(|_|BlackChpokToolCode::UncertainEffect)?;
    Ok((before,after))
}
impl BlackChpokWorkspaceTools{
    fn blackchpok_manual_location(&self,path:&str,profile:&Path)->Result<BlackChpokManualLocation,BlackChpokToolCode>{
        let (target,meta)=self.blackchpok_resolve(path,false)?;
        if !meta.is_file()||!profile.is_absolute()||profile.starts_with(&self.root)||self.root.starts_with(profile){
            return Err(BlackChpokToolCode::PermissionDenied);
        }
        // Check the nearest existing ancestor before creating anything.
        // Reject an aliased config hierarchy rather than writing into a workspace.
        let mut ancestor=profile;
        while !ancestor.exists(){ancestor=ancestor.parent().ok_or(BlackChpokToolCode::PermissionDenied)?;}
        let canonical=ancestor.canonicalize().map_err(blackchpok_unavailable)?;
        let suffix=profile.strip_prefix(ancestor).map_err(|_|BlackChpokToolCode::PermissionDenied)?;
        let projected=canonical.join(suffix);
        if projected.starts_with(&self.root)||self.root.starts_with(&projected){
            return Err(BlackChpokToolCode::PermissionDenied);
        }
        let profile=crate::blackchpok_queue_panel::blackchpok_default_profile_parent(profile).map_err(blackchpok_unavailable)?;
        if profile.starts_with(&self.root)||self.root.starts_with(&profile){
            return Err(BlackChpokToolCode::PermissionDenied);
        }
        let directory=crate::blackchpok_queue_panel::blackchpok_config_child(&profile,std::ffi::OsStr::new("blackchpok_editor_recovery"))
            .map_err(blackchpok_unavailable)?;
        self.blackchpok_verify_root()?;
        let key=blackchpok_manual_digest(target.to_str().ok_or(BlackChpokToolCode::PermissionDenied)?.as_bytes())?;
        let pending=directory.join(format!("{}.pending",blackchpok_manual_hex(&key)));
        Ok(BlackChpokManualLocation{directory,pending,target,key})
    }
    fn blackchpok_manual_check(&self,path:&str,location:&BlackChpokManualLocation,revision:&Metadata,before:&[u8])
        ->Result<(),BlackChpokToolCode>{
        let (target,current)=self.blackchpok_resolve(path,false)?;
        if target!=location.target||!blackchpok_same_revision(&current,revision)
            ||self.blackchpok_read_bounded(path,BLACKCHPOK_MANUAL_LIMIT)?!=before{
            return Err(BlackChpokToolCode::StaleRevision);
        }
        let dir=fs::symlink_metadata(&location.directory).map_err(blackchpok_unavailable)?;
        if !dir.is_dir()||blackchpok_linked(&dir)||location.directory.canonicalize().map_err(blackchpok_unavailable)?!=location.directory{
            return Err(BlackChpokToolCode::PermissionDenied);
        }
        Ok(())
    }

    /// Explicit human Save after exact review. Retain an immutable private
    /// preimage/after-image before publishing; an unresolved marker fences
    /// further saves of the same path, including after an application restart.
    pub(crate) fn blackchpok_manual_save(&self,path:&str,profile:&Path,before:&[u8],after:&[u8])
        ->Result<(),BlackChpokToolCode>{
        blackchpok_manual_validate(before,after)?;
        let (target,revision)=self.blackchpok_resolve(path,false)?;
        if !revision.is_file()||revision.permissions().readonly(){return Err(BlackChpokToolCode::PermissionDenied);}
        #[cfg(unix)]{
            use std::os::unix::fs::PermissionsExt;
            if revision.permissions().mode()&0o7000!=0{return Err(BlackChpokToolCode::PermissionDenied);}
        }
        if self.blackchpok_read_bounded(path,BLACKCHPOK_MANUAL_LIMIT)?!=before{return Err(BlackChpokToolCode::StaleRevision);}
        let location=self.blackchpok_manual_location(path,profile)?;
        if target!=location.target{return Err(BlackChpokToolCode::StaleRevision);}
        self.blackchpok_manual_check(path,&location,&revision,before)?;
        match fs::symlink_metadata(&location.pending){
            Ok(_)=>return Err(BlackChpokToolCode::UncertainEffect),
            Err(error) if error.kind()==io::ErrorKind::NotFound=>(),
            Err(error)=>return Err(blackchpok_unavailable(error)),
        }
        let record=blackchpok_manual_record(&location.key,before,after)?;
        let digest=blackchpok_manual_digest(&record)?;
        let backup=location.blackchpok_backup(&digest);
        match blackchpok_write_new(&backup,&record,None){
            Ok(())=>(),
            Err(error) if error.kind()==io::ErrorKind::AlreadyExists=>(),
            Err(error)=>return Err(blackchpok_unavailable(error)),
        }
        if blackchpok_read_private(&backup)?!=record{return Err(BlackChpokToolCode::UncertainEffect);}
        blackchpok_sync_directory(&location.directory).map_err(blackchpok_unavailable)?;
        let stage=location.blackchpok_stage(&digest)?;
        self.blackchpok_manual_check(path,&location,&revision,before)?;
        // A partial marker also fails closed; do not retry uncertain writes.
        blackchpok_write_new(&location.pending,&digest,None).map_err(|_|BlackChpokToolCode::UncertainEffect)?;
        let result=(||{
            blackchpok_sync_directory(&location.directory).map_err(blackchpok_unavailable)?;
            self.blackchpok_manual_check(path,&location,&revision,before)?;
            blackchpok_write_new(&stage,after,Some(revision.permissions())).map_err(blackchpok_unavailable)?;
            if blackchpok_read_private(&stage)?!=after||blackchpok_read_private(&backup)?!=record
                ||blackchpok_read_private(&location.pending)?!=digest{return Err(BlackChpokToolCode::UncertainEffect);}
            self.blackchpok_manual_check(path,&location,&revision,before)?;
            blackchpok_publish_existing_edit(&stage,&target).map_err(blackchpok_unavailable)?;
            blackchpok_sync_directory(target.parent().ok_or(BlackChpokToolCode::PermissionDenied)?).map_err(blackchpok_unavailable)?;
            if self.blackchpok_read_bounded(path,BLACKCHPOK_MANUAL_LIMIT)?!=after
                ||blackchpok_read_private(&backup)?!=record||blackchpok_read_private(&location.pending)?!=digest{
                return Err(BlackChpokToolCode::UncertainEffect);
            }
            fs::remove_file(&location.pending).map_err(blackchpok_unavailable)?;
            blackchpok_sync_directory(&location.directory).map_err(blackchpok_unavailable)?;
            Ok(())
        })();
        result.map_err(|_|BlackChpokToolCode::UncertainEffect)
    }

    /// Explicit reconciliation, never replay. A matching preimage restores
    /// the intended draft in memory; a matching after-image acknowledges
    /// the save. Divergent bytes or mismatched drafts retain the fence.
    pub(crate) fn blackchpok_manual_reconcile(&self,path:&str,profile:&Path,observed:&[u8],draft:Option<&[u8]>)
        ->Result<(Vec<u8>,Option<Vec<u8>>),BlackChpokToolCode>{
        let location=self.blackchpok_manual_location(path,profile)?;
        let digest:[u8;32]=blackchpok_read_private(&location.pending)?.try_into()
            .map_err(|_|BlackChpokToolCode::UncertainEffect)?;
        let backup=location.blackchpok_backup(&digest);
        let record=blackchpok_read_private(&backup)?;
        if blackchpok_manual_digest(&record)?!=digest{return Err(BlackChpokToolCode::UncertainEffect);}
        let (before,after)=blackchpok_manual_decode(&record,&location.key)?;
        let live=self.blackchpok_read_bounded(path,BLACKCHPOK_MANUAL_LIMIT)?;
        if live!=before&&live!=after{return Err(BlackChpokToolCode::UncertainEffect);}
        // An interrupted publication may have succeeded even while the
        // editor still holds its original preimage and reviewed draft.
        if (observed!=before&&observed!=after)
            ||draft.is_some_and(|d|d!=after&&d!=observed){
            return Err(BlackChpokToolCode::StaleRevision);
        }
        let stage=location.blackchpok_stage(&digest)?;
        match fs::symlink_metadata(&stage){
            Ok(_)=>{
                if blackchpok_read_private(&stage)?!=after{return Err(BlackChpokToolCode::UncertainEffect);}
                if self.blackchpok_read_bounded(path,BLACKCHPOK_MANUAL_LIMIT)?!=live
                    ||blackchpok_read_private(&location.pending)?!=digest{return Err(BlackChpokToolCode::UncertainEffect);}
                fs::remove_file(&stage).map_err(|_|BlackChpokToolCode::UncertainEffect)?;
                blackchpok_sync_directory(location.target.parent().ok_or(BlackChpokToolCode::PermissionDenied)?)
                    .map_err(|_|BlackChpokToolCode::UncertainEffect)?;
            }
            Err(error) if error.kind()==io::ErrorKind::NotFound=>(),
            Err(error)=>return Err(blackchpok_unavailable(error)),
        }
        if self.blackchpok_read_bounded(path,BLACKCHPOK_MANUAL_LIMIT)?!=live
            ||blackchpok_read_private(&location.pending)?!=digest||blackchpok_read_private(&backup)?!=record{
            return Err(BlackChpokToolCode::UncertainEffect);
        }
        fs::remove_file(&location.pending).map_err(|_|BlackChpokToolCode::UncertainEffect)?;
        blackchpok_sync_directory(&location.directory).map_err(|_|BlackChpokToolCode::UncertainEffect)?;
        let restored=(live==before).then(||after.to_vec());
        Ok((live,restored))
    }
}

// Private, bounded local evidence. Before/after source bytes and scope are
// retained intentionally for rollback; this is NOT an encrypted vault or
// a cryptographic signature. Host must use its private profile/ACL.
struct BlackChpokEditEvidence {
    ticket: BlackChpokTicket, id: BlackChpokOperationId, binding: BlackChpokOperationId,
    path: String, before: Vec<u8>, after: Vec<u8>, compiler_evidence:Option<String>,
}
impl BlackChpokEditEvidence {
    fn blackchpok_from_review(edit: &BlackChpokReviewedEdit, id: BlackChpokOperationId, binding: BlackChpokOperationId) -> Self {
        Self { ticket: edit.ticket.clone(), id, binding, path: edit.path.clone(),
            before: edit.before.clone(), after: edit.after.clone(), compiler_evidence:edit.compiler_evidence.clone() }
    }
    fn blackchpok_encode(&self) -> Result<Vec<u8>, BlackChpokToolCode> {
        let mut out = if self.compiler_evidence.is_some(){BLACKCHPOK_EVIDENCE_MAGIC_V2}else{BLACKCHPOK_EVIDENCE_MAGIC}.to_vec();
        out.extend_from_slice(&self.ticket.attempt.to_le_bytes());
        out.extend_from_slice(&self.id);
        out.extend_from_slice(&self.binding);
        for bytes in [self.ticket.id.as_bytes(), self.ticket.chat_id.as_bytes(),
            self.ticket.workspace.as_bytes(), self.path.as_bytes(), &self.before, &self.after] {
            if bytes.len() > BLACKCHPOK_MAX_FILE || out.len() + 4 + bytes.len() + 8 > BLACKCHPOK_MAX_EVIDENCE {
                return Err(BlackChpokToolCode::LimitExceeded);
            }
            out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            out.extend_from_slice(bytes);
        }
        if let Some(proof)=&self.compiler_evidence{
            if proof.len()>512||out.len()+4+proof.len()+8>BLACKCHPOK_MAX_EVIDENCE{return Err(BlackChpokToolCode::LimitExceeded);}
            out.extend_from_slice(&(proof.len() as u32).to_le_bytes());out.extend_from_slice(proof.as_bytes());
        }
        let sum = blackchpok_checksum(&out);
        out.extend_from_slice(&sum.to_le_bytes());
        Ok(out)
    }
    fn blackchpok_decode(data: &[u8]) -> Result<Self, BlackChpokToolCode> {
        if data.len() > BLACKCHPOK_MAX_EVIDENCE || data.len() < BLACKCHPOK_EVIDENCE_MAGIC.len()+8
            || (!data.starts_with(BLACKCHPOK_EVIDENCE_MAGIC)&&!data.starts_with(BLACKCHPOK_EVIDENCE_MAGIC_V2)) {
            return Err(BlackChpokToolCode::InvalidArguments);
        }
        struct BlackChpokEvidenceReader<'a>(&'a [u8]);
        impl<'a> BlackChpokEvidenceReader<'a> {
            fn blackchpok_take(&mut self, n: usize) -> Result<&'a [u8], BlackChpokToolCode> {
                if n > self.0.len() { return Err(BlackChpokToolCode::InvalidArguments); }
                let (a,b) = self.0.split_at(n); self.0=b; Ok(a)
            }
            fn blackchpok_bytes(&mut self) -> Result<Vec<u8>, BlackChpokToolCode> {
                let n = u32::from_le_bytes(self.blackchpok_take(4)?.try_into().unwrap()) as usize;
                if n > BLACKCHPOK_MAX_FILE { return Err(BlackChpokToolCode::LimitExceeded); }
                Ok(self.blackchpok_take(n)?.to_vec())
            }
            fn blackchpok_text(&mut self) -> Result<String, BlackChpokToolCode> {
                String::from_utf8(self.blackchpok_bytes()?).map_err(|_| BlackChpokToolCode::InvalidArguments)
            }
        }
        let (body, sum) = data.split_at(data.len()-8);
        if blackchpok_checksum(body) != u64::from_le_bytes(sum.try_into().unwrap()) {
            return Err(BlackChpokToolCode::StaleRevision);
        }
        let mut r = BlackChpokEvidenceReader(&body[BLACKCHPOK_EVIDENCE_MAGIC.len()..]);
        let attempt = u64::from_le_bytes(r.blackchpok_take(8)?.try_into().unwrap());
        let id: BlackChpokOperationId = r.blackchpok_take(16)?.try_into().unwrap();
        let binding: BlackChpokOperationId = r.blackchpok_take(16)?.try_into().unwrap();
        let ticket = BlackChpokTicket { attempt, id: r.blackchpok_text()?, chat_id: r.blackchpok_text()?, workspace: r.blackchpok_text()? };
        let path = r.blackchpok_text()?;
        let before = r.blackchpok_bytes()?;
        let after = r.blackchpok_bytes()?;
        let compiler_evidence=if data.starts_with(BLACKCHPOK_EVIDENCE_MAGIC_V2){
            let proof=r.blackchpok_text()?;
            if proof.len()>512||!crate::blackchpok_verification_compiler::blackchpok_check_compiled_evidence(&proof,&after){return Err(BlackChpokToolCode::StaleRevision);}
            Some(proof)
        }else{None};
        if !r.0.is_empty() || attempt == 0 || !blackchpok_nonzero(&id) || !blackchpok_nonzero(&binding)
            || before == after || path.len() > BLACKCHPOK_MAX_PATH || path.is_empty()
            || path.split('/').any(|p| !blackchpok_component(p))
            || before.contains(&0) || after.contains(&0)
            || std::str::from_utf8(&before).is_err() || std::str::from_utf8(&after).is_err() {
            return Err(BlackChpokToolCode::InvalidArguments);
        }
        Ok(Self { ticket, id, binding, path, before, after, compiler_evidence })
    }
}


#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use crate::blackchpok_queue::{BlackChpokNewTask,BlackChpokVerifiedOutcome};
    use std::sync::atomic::{AtomicU64,Ordering};
    static BLACKCHPOK_SEQ:AtomicU64=AtomicU64::new(0);
    struct BlackChpokTemp(PathBuf);
    impl BlackChpokTemp {
        fn blackchpok_new()->Self {
            let path=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_guardian_{}_{}_{}",
                std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
                BLACKCHPOK_SEQ.fetch_add(1,Ordering::Relaxed)));
            fs::create_dir(&path).unwrap();Self(path)
        }
    }
    impl Drop for BlackChpokTemp {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    #[cfg(windows)]
    #[test]
    fn blackchpok_windows_root_object_identity_fences_replacement(){
        let tmp=BlackChpokTemp::blackchpok_new();
        let workspace=tmp.0.join("workspace");
        let original=tmp.0.join("original");
        fs::create_dir(&workspace).unwrap();
        let tools=BlackChpokWorkspaceTools::blackchpok_new(&workspace).unwrap();
        let retained=tools.clone();
        fs::write(workspace.join("sample.rs"),b"original").unwrap();
        tools.blackchpok_verify_root().unwrap();
        fs::rename(&workspace,&original).unwrap();
        fs::create_dir(&workspace).unwrap();
        fs::write(workspace.join("sample.rs"),b"replacement").unwrap();
        assert!(retained.root_identity.blackchpok_verify(&workspace).is_err());
        assert_eq!(retained.blackchpok_verify_root(),Err(BlackChpokToolCode::StaleRevision));
        assert!(matches!(retained.blackchpok_execute(BlackChpokRequest::ReadFile{path:"sample.rs"}),
            Err(BlackChpokToolCode::StaleRevision)));
        fs::remove_dir_all(&workspace).unwrap();
        fs::rename(&original,&workspace).unwrap();
        retained.blackchpok_verify_root().unwrap();
    }
    #[test]
    fn blackchpok_manual_save_and_recovery_are_exact_and_host_only(){
        let tmp=BlackChpokTemp::blackchpok_new();
        let root=tmp.0.join("workspace");fs::create_dir(&root).unwrap();
        let profile=tmp.0.join("BlackChpokIDE").join("RUST");
        let path=root.join("main.rs");
        let before=b"\xef\xbb\xbfone\r\ntwo\r\n";
        let after=b"\xef\xbb\xbfone\r\nthree\r\n";
        fs::write(&path,before).unwrap();
        let tools=BlackChpokWorkspaceTools::blackchpok_new(&root).unwrap();
        assert_eq!(tools.blackchpok_mode(),BlackChpokPermissionMode::ReadOnly);
        assert!(tools.blackchpok_manual_save("main.rs",&profile,before,b"no BOM").is_err());
        assert!(tools.blackchpok_manual_save("main.rs",&root.join("BlackChpokIDE/RUST"),before,after).is_err());
        assert_eq!(tools.blackchpok_manual_save("main.rs",&profile,b"\xef\xbb\xbfstale",after),Err(BlackChpokToolCode::StaleRevision));
        assert_eq!(fs::read(&path).unwrap(),before);
        tools.blackchpok_manual_save("main.rs",&profile,before,after).unwrap();
        assert_eq!(fs::read(&path).unwrap(),after);
        let loc=tools.blackchpok_manual_location("main.rs",&profile).unwrap();
        let record=blackchpok_manual_record(&loc.key,before,after).unwrap();
        let digest=blackchpok_manual_digest(&record).unwrap();
        assert_eq!(blackchpok_read_private(&loc.blackchpok_backup(&digest)).unwrap(),record);
        assert!(!loc.pending.exists());
        // Simulate an interrupted save with the original bytes retained.
        fs::write(&path,before).unwrap();
        blackchpok_write_new(&loc.pending,&digest,None).unwrap();
        blackchpok_write_new(&loc.blackchpok_stage(&digest).unwrap(),after,None).unwrap();
        assert_eq!(tools.blackchpok_manual_save("main.rs",&profile,before,after),Err(BlackChpokToolCode::UncertainEffect));
        assert!(tools.blackchpok_manual_reconcile("main.rs",&profile,before,Some(b"unrelated draft")).is_err());
        assert!(loc.pending.exists());
        assert_eq!(tools.blackchpok_manual_reconcile("main.rs",&profile,before,None).unwrap(),(before.to_vec(),Some(after.to_vec())));
        assert_eq!(fs::read(&path).unwrap(),before);
        assert!(!loc.pending.exists());
        // An after-image is acknowledged without repeating the effect.
        fs::write(&path,after).unwrap();
        blackchpok_write_new(&loc.pending,&digest,None).unwrap();
        assert_eq!(tools.blackchpok_manual_reconcile("main.rs",&profile,before,Some(after)).unwrap(),(after.to_vec(),None));
        assert_eq!(fs::read(&path).unwrap(),after);
        blackchpok_write_new(&loc.pending,&digest,None).unwrap();
        fs::write(&path,b"foreign").unwrap();
        assert_eq!(tools.blackchpok_manual_reconcile("main.rs",&profile,b"foreign",None),Err(BlackChpokToolCode::UncertainEffect));
        assert!(loc.pending.exists());
        assert_eq!(fs::read(&path).unwrap(),b"foreign");
    }
    #[test]
    fn blackchpok_read_preview_and_stale_revision() {
        let tmp=BlackChpokTemp::blackchpok_new();
        let base="first\r\nрядок\r\n".as_bytes();
        fs::write(tmp.0.join("main.rs"),base).unwrap();
        fs::write(tmp.0.join(".env"),b"private").unwrap();
        let tools=BlackChpokWorkspaceTools::blackchpok_new(&tmp.0).unwrap();
        match tools.blackchpok_execute(BlackChpokRequest::ReadFile{path:"main.rs"}).unwrap(){
            BlackChpokObservation::File{bytes}=>assert_eq!(bytes,base),_=>panic!("wrong observation"),
        }
        match tools.blackchpok_execute(BlackChpokRequest::ListDir{path:"."}).unwrap(){
            BlackChpokObservation::Directory{entries}=>assert_eq!(entries,vec![BlackChpokEntry{name:"main.rs".into(),kind:BlackChpokEntryKind::File}]),_=>panic!("wrong observation"),
        }
        match tools.blackchpok_execute(BlackChpokRequest::PreviewEdit{path:"main.rs",expected:base,
            edit:BlackChpokEdit::Lines{start:2,end:2,replacement:"новий"}}).unwrap(){
            BlackChpokObservation::Preview{proposed}=>assert_eq!(proposed,"first\r\nновий\r\n".as_bytes()),_=>panic!("wrong observation"),
        }
        assert_eq!(fs::read(tmp.0.join("main.rs")).unwrap(),base);
        fs::write(tmp.0.join("main.rs"),b"foreign edit").unwrap();
        assert!(matches!(tools.blackchpok_execute(BlackChpokRequest::PreviewEdit{path:"main.rs",expected:base,
            edit:BlackChpokEdit::Exact{old:"first",new:"new",replace_all:false}}),Err(BlackChpokToolCode::StaleRevision)));
    }
    #[test]
    fn blackchpok_protected_paths_and_unknown_tools_fail_closed() {
        let tmp=BlackChpokTemp::blackchpok_new();
        let tools=BlackChpokWorkspaceTools::blackchpok_new(&tmp.0).unwrap();
        for path in ["../other","/etc/passwd","C:/Windows/a","a\\b","a//b","a/./b",".git/config",
            ".ENV.local","credentials.json","a/secret.pem","skills/a","a:stream","CON.txt","COM¹.txt","a.","a ",
            "SECRE~1.JSON","native-queue.v1"] {
            assert!(matches!(tools.blackchpok_execute(BlackChpokRequest::ReadFile{path}),Err(BlackChpokToolCode::PermissionDenied)),"{path}");
        }
        for name in ["write_file","run_command","git_publish","run_tool","unknown"]{
            assert_eq!(BlackChpokNativeTool::blackchpok_parse(name),Err(BlackChpokToolCode::UnknownTool));
        }
        assert_eq!(BlackChpokNativeTool::blackchpok_parse("read_file"),Ok(BlackChpokNativeTool::ReadFile));
        assert!(BlackChpokWorkspaceTools::blackchpok_new(Path::new(".")).is_err());
        fs::create_dir(tmp.0.join(".git")).unwrap();
        assert!(BlackChpokWorkspaceTools::blackchpok_new(&tmp.0.join(".git")).is_err());
    }
    #[test]
    fn blackchpok_live_ticket_scopes_observation_and_fences_finished_work(){
        use crate::blackchpok_queue::{BlackChpokNativeQueue,BlackChpokNewTask,BlackChpokVerifiedOutcome};
        let profile=BlackChpokTemp::blackchpok_new();let workspace=BlackChpokTemp::blackchpok_new();
        let other=BlackChpokTemp::blackchpok_new();
        fs::write(workspace.0.join("a"),b"ok").unwrap();
        let tools=BlackChpokWorkspaceTools::blackchpok_new(&workspace.0).unwrap();
        let foreign=BlackChpokWorkspaceTools::blackchpok_new(&other.0).unwrap();
        let mut queue=BlackChpokNativeQueue::blackchpok_open(&profile.0).unwrap();
        let root=tools.blackchpok_workspace().to_str().unwrap();
        queue.blackchpok_enqueue(BlackChpokNewTask{id:"job".into(),chat_id:"chat".into(),
            workspace:root.into(),goal:"read".into(),from_user:true,dependencies:vec![]}).unwrap();
        let ticket=queue.blackchpok_reserve("chat",root).unwrap().unwrap();
        assert!(tools.blackchpok_execute_for_task(&queue,&ticket,BlackChpokRequest::ReadFile{path:"a"}).is_ok());
        assert!(foreign.blackchpok_execute_for_task(&queue,&ticket,BlackChpokRequest::ListDir{path:"."}).is_err());
        queue.blackchpok_settle_verified(&ticket,BlackChpokVerifiedOutcome::Completed,"verified read".into()).unwrap();
        assert!(tools.blackchpok_execute_for_task(&queue,&ticket,BlackChpokRequest::ReadFile{path:"a"}).is_err());
    }
    #[test]
    fn blackchpok_hardlinks_and_large_files_are_rejected() {
        let tmp=BlackChpokTemp::blackchpok_new();
        fs::write(tmp.0.join("src.txt"),b"sample").unwrap();
        fs::hard_link(tmp.0.join("src.txt"),tmp.0.join("alias.txt")).unwrap();
        let tools=BlackChpokWorkspaceTools::blackchpok_new(&tmp.0).unwrap();
        assert!(tools.blackchpok_execute(BlackChpokRequest::ReadFile{path:"alias.txt"}).is_err());
        File::create(tmp.0.join("large.txt")).unwrap().set_len(BLACKCHPOK_MAX_FILE as u64+1).unwrap();
        assert!(matches!(tools.blackchpok_execute(BlackChpokRequest::ReadFile{path:"large.txt"}),Err(BlackChpokToolCode::LimitExceeded)));
    }
    #[cfg(unix)]
    #[test]
    fn blackchpok_symlink_ancestor_and_leaf_are_rejected() {
        let tmp=BlackChpokTemp::blackchpok_new();let outside=BlackChpokTemp::blackchpok_new();
        fs::write(outside.0.join("a"),b"private").unwrap();
        std::os::unix::fs::symlink(&outside.0,tmp.0.join("link")).unwrap();
        std::os::unix::fs::symlink(outside.0.join("a"),tmp.0.join("leaf")).unwrap();
        let tools=BlackChpokWorkspaceTools::blackchpok_new(&tmp.0).unwrap();
        for path in ["link/a","leaf"]{assert!(matches!(tools.blackchpok_execute(BlackChpokRequest::ReadFile{path}),Err(BlackChpokToolCode::PermissionDenied)));}
    }
    fn blackchpok_setup_edit() -> (BlackChpokTemp, BlackChpokTemp, BlackChpokWorkspaceTools, BlackChpokNativeQueue, BlackChpokTicket) {
        let profile=BlackChpokTemp::blackchpok_new(); let workspace=BlackChpokTemp::blackchpok_new();
        fs::write(workspace.0.join("a.rs"), b"one\r\ntwo\r\n").unwrap();
        let tools=BlackChpokWorkspaceTools::blackchpok_new_with_mode(&workspace.0,BlackChpokPermissionMode::Workspace).unwrap();
        let mut queue=BlackChpokNativeQueue::blackchpok_open(&profile.0).unwrap();
        let root=tools.blackchpok_workspace().to_str().unwrap();
        queue.blackchpok_enqueue(BlackChpokNewTask{id:"job".into(),chat_id:"chat".into(),workspace:root.into(),
            goal:"edit".into(),from_user:true,dependencies:vec![]}).unwrap();
        let ticket=queue.blackchpok_reserve("chat",root).unwrap().unwrap();
        (profile,workspace,tools,queue,ticket)
    }
    fn blackchpok_proposal(tools: &BlackChpokWorkspaceTools, queue: &BlackChpokNativeQueue, ticket: &BlackChpokTicket)
        -> Result<BlackChpokReviewedEdit, BlackChpokToolCode>
    {
        tools.blackchpok_prepare_reviewed_edit(queue,ticket,"a.rs",b"one\r\ntwo\r\n",
            BlackChpokEdit::Exact{old:"two",new:"три",replace_all:false})
    }

    #[test]
    fn blackchpok_reviewed_edit_persists_exact_backup_and_supports_separate_rollback() {
        let (profile,workspace,tools,mut queue,ticket)=blackchpok_setup_edit();
        let reviewed=blackchpok_proposal(&tools,&queue,&ticket).unwrap();
        assert_eq!(reviewed.blackchpok_proposed(),"one\r\nтри\r\n".as_bytes());
        assert_eq!(fs::read(workspace.0.join("a.rs")).unwrap(),reviewed.blackchpok_before());
        let receipt=tools.blackchpok_commit_reviewed_edit(&mut queue,reviewed,[1;16],[2;16]).unwrap();
        assert!(receipt.changed);
        assert_eq!(queue.blackchpok_edit_receipt(&ticket,[1;16]).unwrap().evidence_sha256,Some(receipt.evidence_sha256));
        assert_eq!(fs::read(workspace.0.join("a.rs")).unwrap(),"one\r\nтри\r\n".as_bytes());
        assert_eq!(tools.blackchpok_inspect_edit(&queue,&ticket,[1;16]),Ok(BlackChpokEditObservation::After));
        assert!(blackchpok_evidence_path(queue.blackchpok_evidence_root(),&ticket,[1;16]).exists());
        queue.blackchpok_settle_verified(&ticket,BlackChpokVerifiedOutcome::Completed,"done".into()).unwrap();
        drop(queue);
        let mut queue=BlackChpokNativeQueue::blackchpok_open(&profile.0).unwrap();
        let root=tools.blackchpok_workspace().to_str().unwrap();
        queue.blackchpok_enqueue(BlackChpokNewTask{id:"undo".into(),chat_id:"chat".into(),workspace:root.into(),
            goal:"rollback".into(),from_user:true,dependencies:vec![]}).unwrap();
        let undo=queue.blackchpok_reserve("chat",root).unwrap().unwrap();
        let reverse=tools.blackchpok_prepare_rollback(&queue,&ticket,[1;16],&undo).unwrap();
        assert_eq!(reverse.blackchpok_proposed(),b"one\r\ntwo\r\n");
        tools.blackchpok_commit_reviewed_edit(&mut queue,reverse,[3;16],[4;16]).unwrap();
        assert_eq!(fs::read(workspace.0.join("a.rs")).unwrap(),b"one\r\ntwo\r\n");
        assert_eq!(tools.blackchpok_inspect_edit(&queue,&ticket,[1;16]),Ok(BlackChpokEditObservation::Before));
        assert_eq!(tools.blackchpok_inspect_edit(&queue,&undo,[3;16]),Ok(BlackChpokEditObservation::After));
    }

    #[test]
    fn blackchpok_stale_review_and_read_only_cannot_mutate_or_claim() {
        let (_profile,workspace,tools,mut queue,ticket)=blackchpok_setup_edit();
        let review=blackchpok_proposal(&tools,&queue,&ticket).unwrap();
        let readonly=BlackChpokWorkspaceTools::blackchpok_new_with_mode(&workspace.0,BlackChpokPermissionMode::ReadOnly).unwrap();
        assert!(matches!(blackchpok_proposal(&readonly,&queue,&ticket),Err(BlackChpokToolCode::PermissionDenied)));
        assert!(matches!(readonly.blackchpok_commit_reviewed_edit(&mut queue,review,[1;16],[2;16]),
            Err(BlackChpokToolCode::PermissionDenied)));
        let review=blackchpok_proposal(&tools,&queue,&ticket).unwrap();
        fs::write(workspace.0.join("a.rs"),b"foreign edit").unwrap();
        assert!(matches!(tools.blackchpok_commit_reviewed_edit(&mut queue,review,[3;16],[4;16]),
            Err(BlackChpokToolCode::StaleRevision)));
        assert_eq!(fs::read(workspace.0.join("a.rs")).unwrap(),b"foreign edit");
        assert!(queue.blackchpok_tasks()[0].blackchpok_receipts().unwrap().is_empty());
    }

    #[test]
    fn blackchpok_interrupted_staging_preserves_pending_evidence_and_fences_task() {
        let (_profile,workspace,tools,mut queue,ticket)=blackchpok_setup_edit();
        let review=blackchpok_proposal(&tools,&queue,&ticket).unwrap();
        let stage=workspace.0.join(format!(".blackchpok-edit-{}.stage",blackchpok_hex([1;16])));
        fs::write(&stage,b"existing stage").unwrap();
        assert!(matches!(tools.blackchpok_commit_reviewed_edit(&mut queue,review,[1;16],[2;16]),
            Err(BlackChpokToolCode::UncertainEffect)));
        assert_eq!(fs::read(&stage).unwrap(),b"existing stage");
        assert_eq!(fs::read(workspace.0.join("a.rs")).unwrap(),b"one\r\ntwo\r\n");
        assert_eq!(tools.blackchpok_inspect_edit(&queue,&ticket,[1;16]),Ok(BlackChpokEditObservation::Before));
        assert!(queue.blackchpok_tasks()[0].recovery_required);
        assert!(queue.blackchpok_settle_verified(&ticket,BlackChpokVerifiedOutcome::NoEffects,String::new()).is_err());
    }

    #[test]
    fn blackchpok_rollback_refuses_diverged_revision_and_evidence_codec_is_bounded() {
        let (_profile,workspace,tools,mut queue,ticket)=blackchpok_setup_edit();
        let review=blackchpok_proposal(&tools,&queue,&ticket).unwrap();
        let raw=BlackChpokEditEvidence::blackchpok_from_review(&review,[1;16],[2;16]).blackchpok_encode().unwrap();
        for n in 0..raw.len() { assert!(BlackChpokEditEvidence::blackchpok_decode(&raw[..n]).is_err()); }
        assert_eq!(BlackChpokEditEvidence::blackchpok_decode(&raw).unwrap().before,b"one\r\ntwo\r\n");
        let mut corrupted = raw.clone();
        let index = corrupted.len() - 9;
        corrupted[index] ^= 1;
        assert!(matches!(BlackChpokEditEvidence::blackchpok_decode(&corrupted),Err(BlackChpokToolCode::StaleRevision)));
        tools.blackchpok_commit_reviewed_edit(&mut queue,review,[1;16],[2;16]).unwrap();
        fs::write(workspace.0.join("a.rs"),b"later edit").unwrap();
        assert_eq!(tools.blackchpok_inspect_edit(&queue,&ticket,[1;16]),Ok(BlackChpokEditObservation::Diverged));
        assert_eq!(crate::blackchpok_queue_panel::blackchpok_inspect_task_edit(&queue,&ticket,[1;16]),Ok(BlackChpokEditObservation::Diverged));
        assert!(matches!(tools.blackchpok_prepare_rollback(&queue,&ticket,[1;16],&ticket),
            Err(BlackChpokToolCode::StaleRevision)));
        assert_eq!(fs::read(workspace.0.join("a.rs")).unwrap(),b"later edit");
    }

    #[test]
    fn blackchpok_corrupted_backup_cannot_authorize_rollback() {
        let (_profile,workspace,tools,mut queue,ticket)=blackchpok_setup_edit();
        let review=blackchpok_proposal(&tools,&queue,&ticket).unwrap();
        tools.blackchpok_commit_reviewed_edit(&mut queue,review,[1;16],[2;16]).unwrap();
        let path=blackchpok_evidence_path(queue.blackchpok_evidence_root(),&ticket,[1;16]);
        let mut bytes=fs::read(&path).unwrap();
        let index=bytes.len()-9;
        bytes[index]^=1;
        // A deliberately recomputed legacy checksum is insufficient.
        let end=bytes.len()-8;
        let sum=blackchpok_checksum(&bytes[..end]);
        bytes[end..].copy_from_slice(&sum.to_le_bytes());
        fs::write(&path,bytes).unwrap();
        assert_eq!(tools.blackchpok_inspect_edit(&queue,&ticket,[1;16]),Err(BlackChpokToolCode::StaleRevision));
        assert_eq!(crate::blackchpok_queue_panel::blackchpok_inspect_task_edit(&queue,&ticket,[1;16]),Err(BlackChpokToolCode::StaleRevision));
        assert!(matches!(tools.blackchpok_prepare_rollback(&queue,&ticket,[1;16],&ticket),
            Err(BlackChpokToolCode::StaleRevision)));
        assert_eq!(fs::read(workspace.0.join("a.rs")).unwrap(),"one\r\nтри\r\n".as_bytes());
    }

}
