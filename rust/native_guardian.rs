//! First native Guardian slice: bounded local, read-only workspace tools.
//! Host supplies the trusted workspace and policy, never the model. This
//! is not an adversarial filesystem sandbox: concurrent hostile renames,
//! mount changes, hostile same-user processes and cloud disclosure need
//! independent confinement. No write, shell, network or nested dispatch.
use crate::{apply_changes, exact_changes, line_change, native_queue::{NativeQueue, Ticket}, MAX_FILE};
use std::{fs::{self, File, Metadata, OpenOptions}, io::{self, Read}, path::{Path, PathBuf}};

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
pub enum ToolCode { PermissionDenied, InvalidArguments, UnknownTool, Unavailable, LimitExceeded, StaleRevision }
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

fn protected(name: &str) -> bool {
    let low = name.to_lowercase();
    PROTECTED.contains(&low.as_str()) || low.starts_with(".env")
        || low.starts_with("native-queue.")
        || SECRET_SUFFIXES.iter().any(|suffix| low.ends_with(suffix))
}
fn reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || ["COM", "LPT"].iter().any(|p| stem.strip_prefix(p).is_some_and(|s|
            matches!(s, "0"|"1"|"2"|"3"|"4"|"5"|"6"|"7"|"8"|"9"|"¹"|"²"|"³")))
}
fn component(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.ends_with([' ', '.'])
        && !name.starts_with(' ') && !name.chars().any(|c| c.is_control() ||
            matches!(c, '\\' | ':' | '/' | '<' | '>' | '"' | '|' | '?' | '*' | '~'))
        && !reserved(name) && !protected(name)
}
fn linked(m: &Metadata) -> bool {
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
fn same_revision(a: &Metadata, b: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    (a.dev(), a.ino(), a.mode(), a.nlink(), a.len(), a.mtime(), a.mtime_nsec(), a.ctime(), a.ctime_nsec())
        == (b.dev(), b.ino(), b.mode(), b.nlink(), b.len(), b.mtime(), b.mtime_nsec(), b.ctime(), b.ctime_nsec())
}
#[cfg(windows)]
fn same_revision(a: &Metadata, b: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    (a.file_attributes(), a.creation_time(), a.last_write_time(), a.file_size())
        == (b.file_attributes(), b.creation_time(), b.last_write_time(), b.file_size())
}
#[cfg(not(any(unix, windows)))]
fn same_revision(_: &Metadata, _: &Metadata) -> bool { false }

#[cfg(unix)]
fn same_root(a: &Metadata, b: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    a.dev() == b.dev() && a.ino() == b.ino()
}
#[cfg(windows)]
fn same_root(a: &Metadata, b: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    a.creation_time() == b.creation_time() && a.file_attributes() == b.file_attributes()
}
#[cfg(not(any(unix, windows)))]
fn same_root(_: &Metadata, _: &Metadata) -> bool { false }

#[cfg(windows)]
fn single_link(file: &File) -> io::Result<bool> {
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
fn single_link(file: &File) -> io::Result<bool> { Ok(!linked(&file.metadata()?)) }

fn open_read(path: &Path) -> io::Result<File> {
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
fn unavailable(_: io::Error) -> ToolCode { ToolCode::Unavailable }

pub struct WorkspaceTools {
    root: PathBuf,
    root_meta: Metadata,
    mode: PermissionMode,
}
impl WorkspaceTools {
    /// Only the host may construct this from a user-approved workspace. A
    /// model cannot grant itself a root or change the policy via a tool.
    pub fn new(root: &Path, mode: PermissionMode) -> Result<Self, ToolCode> {
        let root = fs::canonicalize(root).map_err(unavailable)?;
        if root.parent().is_none() { return Err(ToolCode::PermissionDenied); }
        let root_meta = fs::symlink_metadata(&root).map_err(unavailable)?;
        if !root_meta.is_dir() || linked(&root_meta) { return Err(ToolCode::PermissionDenied); }
        Ok(Self { root, root_meta, mode })
    }
    pub fn mode(&self) -> PermissionMode { self.mode }
    pub fn workspace(&self) -> &Path { &self.root }
    fn verify_root(&self) -> Result<(), ToolCode> {
        let m = fs::symlink_metadata(&self.root).map_err(unavailable)?;
        if !m.is_dir() || linked(&m) || !same_root(&self.root_meta, &m)
            || fs::canonicalize(&self.root).map_err(unavailable)? != self.root {
            return Err(ToolCode::StaleRevision);
        }
        Ok(())
    }

    fn resolve(&self, relative: &str, allow_root: bool) -> Result<(PathBuf, Metadata), ToolCode> {
        self.verify_root()?;
        if allow_root && relative == "." {
            return Ok((self.root.clone(), fs::symlink_metadata(&self.root).map_err(unavailable)?));
        }
        if relative.len() > MAX_PATH || relative.is_empty() {
            return Err(ToolCode::InvalidArguments);
        }
        let parts: Vec<&str> = relative.split('/').collect();
        if parts.iter().any(|p| !component(p)) { return Err(ToolCode::PermissionDenied); }
        let mut target = self.root.clone();
        for (i, part) in parts.iter().enumerate() {
            target.push(part);
            let m = fs::symlink_metadata(&target).map_err(unavailable)?;
            if linked(&m) || (i+1 < parts.len() && !m.is_dir()) {
                return Err(ToolCode::PermissionDenied);
            }
        }
        // Reject aliases and any normalized spelling that would expose a
        // protected name. The input uses portable forward-slash paths.
        if fs::canonicalize(&target).map_err(unavailable)? != target {
            return Err(ToolCode::PermissionDenied);
        }
        let m = fs::symlink_metadata(&target).map_err(unavailable)?;
        if linked(&m) { return Err(ToolCode::PermissionDenied); }
        Ok((target, m))
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ToolCode> {
        let (target, before) = self.resolve(path, false)?;
        if !before.is_file() { return Err(ToolCode::PermissionDenied); }
        if before.len() > MAX_FILE as u64 { return Err(ToolCode::LimitExceeded); }
        let mut file = open_read(&target).map_err(unavailable)?;
        let opened = file.metadata().map_err(unavailable)?;
        if !opened.is_file() || linked(&opened) || !single_link(&file).map_err(unavailable)?
            || !same_revision(&before, &opened) { return Err(ToolCode::StaleRevision); }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        (&mut file).take(MAX_FILE as u64+1).read_to_end(&mut bytes).map_err(unavailable)?;
        if bytes.len() > MAX_FILE { return Err(ToolCode::LimitExceeded); }
        let after = file.metadata().map_err(unavailable)?;
        let (again, current) = self.resolve(path, false)?;
        if again != target || !single_link(&file).map_err(unavailable)?
            || !same_revision(&opened, &after) || !same_revision(&after, &current)
            || bytes.len() as u64 != after.len() { return Err(ToolCode::StaleRevision); }
        Ok(bytes)
    }

    fn list(&self, path: &str) -> Result<Vec<Entry>, ToolCode> {
        let (target, before) = self.resolve(path, true)?;
        if !before.is_dir() { return Err(ToolCode::PermissionDenied); }
        let mut entries = Vec::new();
        for (index, item) in fs::read_dir(&target).map_err(unavailable)?.enumerate() {
            if index >= MAX_LIST { return Err(ToolCode::LimitExceeded); }
            let item = item.map_err(unavailable)?;
            let Ok(name) = item.file_name().into_string() else { continue; };
            if !component(&name) { continue; }
            let m = fs::symlink_metadata(item.path()).map_err(unavailable)?;
            if linked(&m) { continue; }
            let kind = if m.is_file() { EntryKind::File } else if m.is_dir() {
                EntryKind::Directory
            } else { continue; };
            entries.push(Entry { name, kind });
        }
        let (again, current) = self.resolve(path, true)?;
        if again != target || !same_revision(&before, &current) {
            return Err(ToolCode::StaleRevision);
        }
        entries.sort_by(|a,b| a.name.cmp(&b.name));
        Ok(entries)
    }

    /// Direct local chat path. Preview generates candidate bytes only;
    /// permission modes never authorize a filesystem mutation in this slice.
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
}
