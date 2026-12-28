//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-GUARDIAN-OBSERVATION; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: local read-only workspace observation and exact edit preview.
//! INVARIANT: explicit host root, exact preimage, bounded files, no mutation or model authority.
//! BOUNDARY: cooperative filesystem revision checks, not hostile-process confinement.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, rust/blackchpok_verification.rs.
//! Durable queue, write/rollback authority and compilation Guardian remain gated.
#![deny(unsafe_op_in_unsafe_fn)]
use crate::blackchpok_exact_edit::{blackchpok_apply_changes,blackchpok_exact_changes,blackchpok_line_change,BLACKCHPOK_MAX_FILE};
use std::{fs::{self, File, Metadata, OpenOptions}, io::{self, Read}, path::{Path, PathBuf}};

const BLACKCHPOK_MAX_LIST: usize = 4096;
const BLACKCHPOK_MAX_PATH: usize = 4096;
const BLACKCHPOK_PROTECTED: &[&str] = &[
    ".git", ".hg", ".svn", ".agents", ".dsh", ".buildtmp", ".blackchpok_rag",
    ".ssh", ".aws", ".gnupg", ".kube", ".azure", ".docker", ".netrc",
    ".npmrc", ".pypirc", ".git-credentials", "id_rsa", "id_dsa", "id_ecdsa",
    "id_ed25519", "login data", "local state", "cookies.sqlite", "logins.json",
    "key4.db", "wallet.dat", "chpok_wallet.json", "blackchpokide_vault",
    "credentials.json", "secrets.json", "skills", "task-operations-v1",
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
#[allow(unsafe_code)]
pub(crate) fn blackchpok_single_link(file: &File) -> io::Result<bool> {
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
pub(crate) fn blackchpok_single_link(file: &File) -> io::Result<bool> { Ok(!blackchpok_linked(&file.metadata()?)) }

pub(crate) fn blackchpok_open_read(path: &Path) -> io::Result<File> {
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
fn blackchpok_unavailable(_: io::Error) -> BlackChpokToolCode { BlackChpokToolCode::Unavailable }

pub struct BlackChpokWorkspaceTools {
    root: PathBuf,
    root_meta: Metadata,
}
impl BlackChpokWorkspaceTools {
    /// Only the host may construct this from a user-approved workspace. A
    /// model cannot grant itself a root or change the policy via a tool.
    pub fn blackchpok_new(root: &Path) -> Result<Self, BlackChpokToolCode> {
        if !root.is_absolute() { return Err(BlackChpokToolCode::PermissionDenied); }
        let root = fs::canonicalize(root).map_err(blackchpok_unavailable)?;
        if root.components().any(|part| match part { std::path::Component::Normal(name) => name.to_str().is_none_or(|n| !blackchpok_component(n)), _ => false }) { return Err(BlackChpokToolCode::PermissionDenied); }
        if root.parent().is_none() { return Err(BlackChpokToolCode::PermissionDenied); }
        let root_meta = fs::symlink_metadata(&root).map_err(blackchpok_unavailable)?;
        if !root_meta.is_dir() || blackchpok_linked(&root_meta) { return Err(BlackChpokToolCode::PermissionDenied); }
        Ok(Self { root, root_meta })
    }
    pub fn blackchpok_workspace(&self) -> &Path { &self.root }
    fn blackchpok_verify_root(&self) -> Result<(), BlackChpokToolCode> {
        let m = fs::symlink_metadata(&self.root).map_err(blackchpok_unavailable)?;
        if !m.is_dir() || blackchpok_linked(&m) || !blackchpok_same_root(&self.root_meta, &m)
            || fs::canonicalize(&self.root).map_err(blackchpok_unavailable)? != self.root {
            return Err(BlackChpokToolCode::StaleRevision);
        }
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
        let (target, before) = self.blackchpok_resolve(path, false)?;
        if !before.is_file() { return Err(BlackChpokToolCode::PermissionDenied); }
        if before.len() > BLACKCHPOK_MAX_FILE as u64 { return Err(BlackChpokToolCode::LimitExceeded); }
        let mut file = blackchpok_open_read(&target).map_err(blackchpok_unavailable)?;
        let opened = file.metadata().map_err(blackchpok_unavailable)?;
        if !opened.is_file() || blackchpok_linked(&opened) || !blackchpok_single_link(&file).map_err(blackchpok_unavailable)?
            || !blackchpok_same_revision(&before, &opened) { return Err(BlackChpokToolCode::StaleRevision); }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        (&mut file).take(BLACKCHPOK_MAX_FILE as u64+1).read_to_end(&mut bytes).map_err(blackchpok_unavailable)?;
        if bytes.len() > BLACKCHPOK_MAX_FILE { return Err(BlackChpokToolCode::LimitExceeded); }
        let after = file.metadata().map_err(blackchpok_unavailable)?;
        let (again, current) = self.blackchpok_resolve(path, false)?;
        if again != target || !blackchpok_single_link(&file).map_err(blackchpok_unavailable)?
            || !blackchpok_same_revision(&opened, &after) || !blackchpok_same_revision(&after, &current)
            || bytes.len() as u64 != after.len() { return Err(BlackChpokToolCode::StaleRevision); }
        Ok(bytes)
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
        self.blackchpok_execute(request)
    }

    /// The only available operations are read-only. A future durable
    /// reviewed mutation path requires a separate acceptance gate.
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
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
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
}
