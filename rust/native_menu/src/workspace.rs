//! Standalone IDE-06 candidate: manual workspace editing, independent of Tk/IPC.
//! Explicitly selected trusted local directories only; not an agent sandbox.
//! All filesystem work runs off the render thread.
#![forbid(unsafe_code)]

use eframe::egui;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

const MAX_FILE: usize = 512 * 1024;
const MAX_ENTRIES: usize = 512;
const MAX_SCAN: usize = 8192;
const MAX_MATCHES: usize = 400;
const MAX_TABS: usize = 32;
const MAX_SESSION: usize = 128 * 1024;
const SEARCH_BYTES: usize = 64 * 1024 * 1024;
const SEARCH_DEPTH: usize = 64;
const SESSION_NAME: &str = ".chpok-native-session";
static NONCE: AtomicU64 = AtomicU64::new(0);

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn linked(meta: &Metadata) -> bool {
    if meta.file_type().is_symlink() { return true; }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 { return true; }
    }
    false
}

fn regular(meta: &Metadata) -> bool {
    if linked(meta) || !meta.is_file() { return false; }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 { return false; }
    }
    true
}

fn same_revision(a: &Metadata, b: &Metadata) -> bool {
    if a.len() != b.len() || a.modified().ok() != b.modified().ok() { return false; }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (a.dev(), a.ino(), a.ctime(), a.ctime_nsec()) !=
           (b.dev(), b.ino(), b.ctime(), b.ctime_nsec()) { return false; }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if a.creation_time() != b.creation_time() || a.last_write_time() != b.last_write_time() {
            return false;
        }
    }
    true
}

fn private_entry(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy().to_ascii_lowercase();
    matches!(name.as_str(), ".git" | ".hg" | ".svn" | "node_modules" |
        "target" | ".venv" | "venv" | "__pycache__" | ".blackchpok_rag")
        || name.starts_with(".chpok-native-")
}

#[derive(Clone)]
struct Workspace { root: PathBuf }

struct Entry { path: PathBuf, directory: bool }

struct Listing { entries: Vec<Entry>, limited: bool }

#[derive(Debug)]
struct SearchHit { path: PathBuf, line: usize, preview: String }
#[derive(Default)]
struct SearchResult { hits: Vec<SearchHit>, files: usize, skipped: usize, limited: bool }

fn new_name(name: &str) -> io::Result<()> {
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || ["COM", "LPT"].iter().any(|prefix| stem.strip_prefix(*prefix)
            .is_some_and(|n| matches!(n, "1"|"2"|"3"|"4"|"5"|"6"|"7"|"8"|"9"|"¹"|"²"|"³")));
    if name.is_empty() || name.len() > 240 || name != name.trim()
        || name.ends_with('.') || device
        || name.chars().any(|c| c.is_control() || "/\\:<>\"|?*".contains(c))
        || !matches!(Path::new(name).components().collect::<Vec<_>>().as_slice(), [Component::Normal(_)])
        || private_entry(name.as_ref()) {
        return Err(invalid("Invalid or reserved file name"));
    }
    Ok(())
}

fn search_excluded(name: &std::ffi::OsStr) -> bool {
    let n = name.to_string_lossy().to_ascii_lowercase();
    private_entry(name) || n.starts_with('.') || n.starts_with("owner_master")
        || n.contains(".bak") || n.ends_with("_secret.json")
        || matches!(n.as_str(), "userdata" | "logs" | "build" | "dist" |
            "downloads" | "chats.json" | "queue.json" | "session.json" | "secrets.json" |
            "credentials.json" | "wallet.json" | "tokens.json")
}

fn searchable(path: &Path) -> bool {
    let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "rs"|"py"|"pyi"|"js"|"jsx"|"ts"|"tsx"|"md"|"txt"|
        "toml"|"json"|"yaml"|"yml"|"html"|"css"|"c"|"h"|"cpp"|"hpp"|
        "java"|"kt"|"go"|"rb"|"php"|"sh"|"ps1"|"bat"|"sql"|"xml"|"swift")
}

#[derive(Clone)]
struct Buffer {
    path: PathBuf,
    raw: Vec<u8>,
    text: String,
    bom: bool,
}

struct Saved { buffer: Buffer, backup: Option<PathBuf> }

impl Workspace {
    fn new(path: &Path) -> io::Result<Self> {
        if linked(&fs::symlink_metadata(path)?) { return Err(invalid("Linked workspace")); }
        let root = path.canonicalize()?;
        if !root.is_dir() { return Err(invalid("Expected directory")); }
        Ok(Self { root })
    }

    fn checked(&self, relative: &Path) -> io::Result<PathBuf> {
        let root_meta = fs::symlink_metadata(&self.root)?;
        if linked(&root_meta) || !root_meta.is_dir() || self.root.canonicalize()? != self.root {
            return Err(invalid("Workspace changed"));
        }
        let mut full = self.root.clone();
        for part in relative.components() {
            let Component::Normal(name) = part else { return Err(invalid("Invalid relative path")); };
            if private_entry(name) { return Err(invalid("Excluded workspace entry")); }
            full.push(name);
            if linked(&fs::symlink_metadata(&full)?) { return Err(invalid("Linked workspace entry")); }
        }
        let canonical = full.canonicalize()?;
        if !canonical.starts_with(&self.root) { return Err(invalid("Outside workspace")); }
        Ok(full)
    }

    fn list(&self, relative: &Path) -> io::Result<Listing> {
        let path = self.checked(relative)?;
        if !path.is_dir() { return Err(invalid("Expected directory")); }
        let mut entries = Vec::new();
        let mut limited = false;
        for (index, item) in fs::read_dir(path)?.enumerate() {
            if index >= MAX_SCAN || entries.len() >= MAX_ENTRIES {
                limited = true;
                break;
            }
            let item = item?;
            if private_entry(&item.file_name()) { continue; }
            let Ok(meta) = fs::symlink_metadata(item.path()) else { continue; };
            if linked(&meta) || (!meta.is_dir() && !regular(&meta)) { continue; }
            entries.push(Entry { path: relative.join(item.file_name()), directory: meta.is_dir() });
        }
        entries.sort_by(|a,b| b.directory.cmp(&a.directory).then(a.path.cmp(&b.path)));
        Ok(Listing { entries, limited })
    }

    fn create(&self, folder: &Path, name: &str, directory: bool) -> io::Result<PathBuf> {
        new_name(name)?;
        let parent = self.checked(folder)?;
        if !parent.is_dir() { return Err(invalid("Expected directory")); }
        let path = parent.join(name);
        // Exclusive creation: never replace existing files, folders or links.
        if directory {
            fs::create_dir(&path)?;
        } else {
            let mut opts = OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            opts.open(&path)?.sync_all()?;
        }
        #[cfg(unix)]
        File::open(&parent)?.sync_all()?;
        let relative = folder.join(name);
        self.checked(&relative)?;
        Ok(relative)
    }

    fn search(&self, query: &str, insensitive: bool) -> io::Result<SearchResult> {
        if query.trim().is_empty() || query.len() > 1024 || query.chars().any(|c| matches!(c, '\0' | '\n' | '\r')) {
            return Err(invalid("Invalid search query"));
        }
        let needle = if insensitive { query.to_lowercase() } else { query.to_owned() };
        let mut result = SearchResult::default();
        let mut pending = vec![(PathBuf::new(), 0usize)];
        let mut entries = 0;
        let mut bytes = 0;
        'scan: while let Some((folder, depth)) = pending.pop() {
            let path = match self.checked(&folder) {
                Ok(p) => p,
                Err(_) => { result.skipped += 1; continue; }
            };
            let list = match fs::read_dir(path) {
                Ok(list) => list,
                Err(_) => { result.skipped += 1; continue; }
            };
            let mut children = Vec::new();
            for entry in list {
                if entries == MAX_SCAN { result.limited = true; break; }
                entries += 1;
                let Ok(entry) = entry else { result.skipped += 1; continue; };
                if search_excluded(&entry.file_name()) { continue; }
                let Ok(meta) = fs::symlink_metadata(entry.path()) else { result.skipped += 1; continue; };
                if linked(&meta) { continue; }
                let relative = folder.join(entry.file_name());
                if meta.is_dir() {
                    if depth < SEARCH_DEPTH { children.push(relative); }
                    else { result.limited = true; }
                    continue;
                }
                if !regular(&meta) || !searchable(&relative) || meta.len() > MAX_FILE as u64 { continue; }
                // Charge the maximum possible read, even if file changes.
                if bytes + MAX_FILE > SEARCH_BYTES { result.limited = true; break 'scan; }
                bytes += MAX_FILE;
                let Ok(buffer) = self.open(&relative) else { result.skipped += 1; continue; };
                bytes -= MAX_FILE - buffer.raw.len();
                result.files += 1;
                for (index, line) in buffer.text.lines().enumerate() {
                    let found = if insensitive { line.to_lowercase().contains(&needle) } else { line.contains(&needle) };
                    if found {
                        if result.hits.len() == MAX_MATCHES { result.limited = true; break 'scan; }
                        result.hits.push(SearchHit { path: relative.clone(), line: index+1,
                            preview: line.chars().take(240).collect() });
                    }
                }
            }
            if entries == MAX_SCAN { result.limited = true; break; }
            children.sort();
            pending.extend(children.into_iter().rev().map(|p| (p, depth+1)));
        }
        result.hits.sort_by(|a,b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)));
        Ok(result)
    }

    fn bytes(&self, relative: &Path) -> io::Result<(Vec<u8>, Metadata)> {
        let path = self.checked(relative)?;
        let before = fs::symlink_metadata(&path)?;
        if !regular(&before) || before.len() > MAX_FILE as u64 {
            return Err(invalid("Unsupported or oversized file"));
        }
        let file = File::open(&path)?;
        let opened = file.metadata()?;
        if !regular(&opened) || !same_revision(&before, &opened) {
            return Err(invalid("File changed before read"));
        }
        let mut data = Vec::new();
        (&file).take(MAX_FILE as u64 + 1).read_to_end(&mut data)?;
        let after = fs::symlink_metadata(self.checked(relative)?)?;
        if data.len() > MAX_FILE || data.len() as u64 != opened.len()
            || !regular(&after) || !same_revision(&opened, &file.metadata()?)
            || !same_revision(&opened, &after) {
            return Err(invalid("File changed during read"));
        }
        Ok((data, after))
    }

    fn open(&self, path: &Path) -> io::Result<Buffer> {
        let (raw, _) = self.bytes(path)?;
        let bom = raw.starts_with(&[0xef, 0xbb, 0xbf]);
        let text = std::str::from_utf8(&raw[if bom {3} else {0}..])
            .map_err(|_| invalid("Only UTF-8 text is supported"))?;
        if text.contains('\0') { return Err(invalid("Binary file")); }
        Ok(Buffer { path: path.to_owned(), text: text.to_owned(), raw, bom })
    }

    fn save(&self, original: &Buffer, text: String) -> io::Result<Saved> {
        let mut raw = Vec::new();
        if original.bom { raw.extend_from_slice(&[0xef,0xbb,0xbf]); }
        raw.extend_from_slice(text.as_bytes());
        if raw.len() > MAX_FILE || text.contains('\0') {
            return Err(invalid("Invalid or oversized text"));
        }
        let (current, meta) = self.bytes(&original.path)?;
        if current != original.raw { return Err(invalid("External changes; save refused")); }
        if raw == current {
            return Ok(Saved { buffer: original.clone(), backup: None });
        }
        if meta.permissions().readonly() { return Err(invalid("Read-only file")); }
        let destination = self.checked(&original.path)?;
        let directory = destination.parent().ok_or_else(|| invalid("No parent"))?;
        // Retain a unique durable preimage instead of overwriting a legacy .bak.
        let mut backup = Staged::create(directory, "backup")?;
        backup.file.as_mut().unwrap().write_all(&current)?;
        backup.file.as_ref().unwrap().sync_all()?;
        backup.close_file();
        backup.keep = true;
        let backup_path = backup.path.clone();
        let mut stage = Staged::create(directory, "stage")?;
        stage.file.as_mut().unwrap().write_all(&raw)?;
        stage.file.as_ref().unwrap().set_permissions(meta.permissions())?;
        stage.file.as_ref().unwrap().sync_all()?;
        // Cooperative revision fence, not an OS-level compare-and-swap.
        let (observed, latest) = self.bytes(&original.path)?;
        if observed != current || !same_revision(&meta, &latest)
            || self.checked(&original.path)? != destination {
            return Err(invalid("External changes before replace; backup retained"));
        }
        // Windows does not allow renaming every open file. Close our handle.
        stage.close_file();
        fs::rename(&stage.path, &destination)?;
        stage.keep = true;
        #[cfg(unix)]
        {
            // Ensure directory metadata is flushed where supported.
            File::open(directory)?.sync_all()?;
        }
        let saved = self.open(&original.path)?;
        if saved.raw != raw { return Err(invalid("Post-save revision changed; backup retained")); }
        Ok(Saved { buffer: saved, backup: Some(backup_path) })
    }
}

// The path is created exclusively, with restrictive Unix permissions.
// Never delete another writer's existing file.
struct Staged { path: PathBuf, file: Option<File>, keep: bool }

impl Staged {
    fn create(directory: &Path, kind: &str) -> io::Result<Self> {
        for _ in 0..64 {
            let id = NONCE.fetch_add(1, Ordering::Relaxed);
            let path = directory.join(format!(".chpok-native-{kind}-{}-{id}", std::process::id()));
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            match options.open(&path) {
                Ok(file) => return Ok(Self { path, file: Some(file), keep: false }),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(invalid("Cannot allocate a unique staging file"))
    }

    fn close_file(&mut self) {
        self.file.take();
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        self.close_file();
        if !self.keep { let _ = fs::remove_file(&self.path); }
    }
}

struct Tab {
    buffer: Buffer,
    draft: String,
    query: String,
    backup: Option<PathBuf>,
    id: u64,
}
impl Tab {
    fn new(buffer: Buffer) -> Self {
        Self { draft: buffer.text.clone(), buffer, query: String::new(), backup: None,
               id: NONCE.fetch_add(1, Ordering::Relaxed) }
    }
    fn dirty(&self) -> bool { self.draft != self.buffer.text }
}

#[derive(Default)]
struct Tabs { items: Vec<Tab>, active: usize }
impl Tabs {
    fn current(&self) -> Option<&Tab> { self.items.get(self.active) }
    fn current_mut(&mut self) -> Option<&mut Tab> { self.items.get_mut(self.active) }
    fn dirty(&self) -> bool { self.items.iter().any(Tab::dirty) }
    fn select_path(&mut self, path: &Path) -> bool {
        if let Some(i) = self.items.iter().position(|t| t.buffer.path == path) {
            self.active = i; true
        } else { false }
    }
    fn insert(&mut self, buffer: Buffer) {
        if self.select_path(&buffer.path) || self.items.len() >= MAX_TABS { return; }
        self.items.push(Tab::new(buffer));
        self.active = self.items.len()-1;
    }
    fn remove(&mut self, index: usize) {
        if index >= self.items.len() { return; }
        self.items.remove(index);
        if self.active > index { self.active -= 1; }
        self.active = self.active.min(self.items.len().saturating_sub(1));
    }
    fn apply_saved(&mut self, saved: Saved) {
        if let Some(tab) = self.items.iter_mut().find(|t| t.buffer.path == saved.buffer.path) {
            tab.draft.clone_from(&saved.buffer.text);
            tab.buffer = saved.buffer;
            tab.backup = saved.backup;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Session { paths: Vec<PathBuf>, active: usize, uk: bool, theme: String }
impl Session {
    fn encode(&self) -> io::Result<Vec<u8>> {
        if self.paths.len() > MAX_TABS || self.active >= self.paths.len().max(1) {
            return Err(invalid("Session bounds"));
        }
        let theme = match self.theme.as_str() {
            "dark" => 0, "light" => 1, "black" => 2, _ => return Err(invalid("Session theme")),
        };
        let mut bytes = b"BCSESSION1\0".to_vec();
        bytes.extend_from_slice(&[self.uk as u8, theme, self.active as u8, self.paths.len() as u8]);
        let mut seen = std::collections::BTreeSet::new();
        for path in &self.paths {
            let name = path.to_str().ok_or_else(|| invalid("Non-Unicode session path"))?;
            if !session_path(path) || !seen.insert(path) || name.len() > 4096 {
                return Err(invalid("Invalid session path"));
            }
            bytes.extend_from_slice(&(name.len() as u16).to_le_bytes());
            bytes.extend_from_slice(name.as_bytes());
        }
        if bytes.len() > MAX_SESSION { return Err(invalid("Session size")); }
        Ok(bytes)
    }
    fn decode(raw: &[u8]) -> io::Result<Self> {
        if raw.len() > MAX_SESSION { return Err(invalid("Session size")); }
        let mut r = super::Reader(raw);
        let parsed = (|| -> Result<Self, &'static str> {
            if r.take(11)? != b"BCSESSION1\0" { return Err("Session version"); }
            let uk = match r.byte()? { 0 => false, 1 => true, _ => return Err("Session language") };
            let theme = match r.byte()? { 0 => "dark", 1 => "light", 2 => "black", _ => return Err("Session theme") };
            let active = r.byte()? as usize;
            let count = r.byte()? as usize;
            if count > MAX_TABS || active >= count.max(1) { return Err("Session bounds"); }
            let mut paths = Vec::new();
            for _ in 0..count {
                let path = PathBuf::from(r.text()?);
                if !session_path(&path) || paths.contains(&path) { return Err("Session path"); }
                paths.push(path);
            }
            if !r.0.is_empty() { return Err("Trailing session data"); }
            Ok(Self { paths, active, uk, theme: theme.into() })
        })();
        parsed.map_err(invalid)
    }
}

fn session_path(path: &Path) -> bool {
    !path.as_os_str().is_empty() && path.components().all(|c|
        matches!(c, Component::Normal(name) if !private_entry(name)
            && !name.to_string_lossy().contains('\0')))
}

impl Workspace {
    fn session_file(&self) -> io::Result<PathBuf> {
        self.checked(Path::new(""))?;
        Ok(self.root.join(SESSION_NAME))
    }
    fn read_session_bytes(&self) -> io::Result<Option<Vec<u8>>> {
        let path = self.session_file()?;
        let before = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        if !regular(&before) || before.len() > MAX_SESSION as u64 {
            return Err(invalid("Invalid session file"));
        }
        let f = File::open(&path)?;
        let opened = f.metadata()?;
        if !regular(&opened) || !same_revision(&before, &opened) {
            return Err(invalid("Session changed"));
        }
        let mut bytes = Vec::new();
        (&f).take(MAX_SESSION as u64+1).read_to_end(&mut bytes)?;
        if bytes.len() > MAX_SESSION || bytes.len() as u64 != opened.len()
            || !same_revision(&opened, &f.metadata()?)
            || !same_revision(&opened, &fs::symlink_metadata(self.session_file()?)?) {
            return Err(invalid("Session changed"));
        }
        Ok(Some(bytes))
    }
    fn save_session(&self, session: &Session) -> io::Result<()> {
        let bytes = session.encode()?;
        let destination = self.session_file()?;
        let previous = self.read_session_bytes()?;
        // Refuse to overwrite a foreign or corrupted file.
        if let Some(raw) = &previous { Session::decode(raw)?; }
        let mut stage = Staged::create(&self.root, "session")?;
        stage.file.as_mut().unwrap().write_all(&bytes)?;
        stage.file.as_ref().unwrap().sync_all()?;
        stage.close_file();
        if self.read_session_bytes()? != previous { return Err(invalid("Session changed")); }
        if previous.is_none() {
            fs::hard_link(&stage.path, &destination)?;
            fs::remove_file(&stage.path)?;
        } else {
            fs::rename(&stage.path, &destination)?;
        }
        stage.keep = true;
        #[cfg(unix)]
        File::open(&self.root)?.sync_all()?;
        if self.read_session_bytes()?.as_deref() != Some(bytes.as_slice()) {
            return Err(invalid("Session verification failed"));
        }
        Ok(())
    }
    fn restore_session(&self) -> io::Result<(Session, Vec<Buffer>, usize)> {
        let raw = self.read_session_bytes()?.ok_or_else(|| invalid("No saved session"))?;
        let session = Session::decode(&raw)?;
        let mut buffers = Vec::new();
        let mut missing = 0;
        for path in &session.paths {
            match self.open(path) {
                Ok(buffer) => buffers.push(buffer),
                Err(_) => missing += 1,
            }
        }
        Ok((session, buffers, missing))
    }
}

// Exact common prefix/suffix; the middle is a changed range, not a minimal diff.
fn changed_range<'a>(old: &'a str, new: &'a str) -> (usize, Vec<&'a str>, Vec<&'a str>) {
    let a: Vec<_> = old.split_inclusive('\n').collect();
    let b: Vec<_> = new.split_inclusive('\n').collect();
    let prefix = a.iter().zip(&b).take_while(|(x,y)| x == y).count();
    let suffix = a[prefix..].iter().rev().zip(b[prefix..].iter().rev())
        .take_while(|(x,y)| x == y).count();
    (prefix+1, a[prefix..a.len()-suffix].to_vec(), b[prefix..b.len()-suffix].to_vec())
}

enum Reply {
    List(PathBuf, Listing),
    Open(Buffer),
    Save(Saved),
    SessionSaved,
    Restored(Session, Vec<Buffer>, usize),
    Created(PathBuf, bool),
    Search(String, SearchResult),
}

#[derive(Clone, Copy)]
enum Discard { Current, Tab(usize), Exit }

struct NativeApp {
    workspace: Workspace,
    folder: PathBuf,
    entries: Vec<Entry>,
    limited: bool,
    tabs: Tabs,
    pending: Option<Receiver<io::Result<Reply>>>,
    status: String,
    uk: bool,
    theme: String,
    discard: Option<Discard>,
    show_diff: bool,
    create_name: String,
    create_directory: bool,
    show_search: bool,
    project_query: String,
    insensitive: bool,
    search_result: Option<(String, SearchResult)>,
    smoke: bool,
    smoke_frames: usize,
    smoke_ok: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl NativeApp {
    fn new(workspace: Workspace, ctx: &egui::Context, smoke: bool,
           smoke_ok: std::sync::Arc<std::sync::atomic::AtomicBool>) -> Self {
        let mut app = Self {
            workspace, folder: PathBuf::new(), entries: Vec::new(), limited: false,
            tabs: Tabs::default(), pending: None, status: String::new(),
            uk: false, theme: "dark".into(),
            discard: None, show_diff: false,
            create_name: String::new(), create_directory: false, show_search: false,
            project_query: String::new(), insensitive: false, search_result: None,
            smoke, smoke_frames: 0, smoke_ok,
        };
        app.paint(ctx);
        if smoke { app.open(PathBuf::from("smoke.txt"), ctx); }
        else { app.list(PathBuf::new(), ctx); }
        app
    }

    fn tr(&self, en: &'static str, uk: &'static str) -> &'static str {
        if self.uk { uk } else { en }
    }

    fn paint(&self, ctx: &egui::Context) {
        // Reuse the existing IDE palette; no second design system.
        super::DeskState { theme: self.theme.clone(), ..Default::default() }.paint_theme(ctx);
    }

    fn dirty(&self) -> bool {
        self.tabs.dirty()
    }

    fn start(&mut self, ctx: &egui::Context,
             job: impl FnOnce(Workspace) -> io::Result<Reply> + Send + 'static) {
        if self.pending.is_some() { return; }
        let (tx, rx) = mpsc::sync_channel(1);
        let workspace = self.workspace.clone();
        let ctx = ctx.clone();
        self.pending = Some(rx);
        self.status.clear();
        std::thread::spawn(move || {
            let _ = tx.send(job(workspace));
            ctx.request_repaint();
        });
    }

    fn list(&mut self, folder: PathBuf, ctx: &egui::Context) {
        self.start(ctx, move |w| Ok(Reply::List(folder.clone(), w.list(&folder)?)));
    }

    fn open(&mut self, path: PathBuf, ctx: &egui::Context) {
        if self.tabs.select_path(&path) { return; }
        if self.tabs.items.len() >= MAX_TABS {
            self.status = self.tr("Tab limit reached", "Досягнуто ліміту вкладок").into();
            return;
        }
        self.start(ctx, move |w| Ok(Reply::Open(w.open(&path)?)));
    }

    fn save(&mut self, ctx: &egui::Context) {
        if let Some(tab) = self.tabs.current().filter(|t| t.dirty()) {
            let buffer = tab.buffer.clone();
            let text = tab.draft.clone();
            self.start(ctx, move |w| Ok(Reply::Save(w.save(&buffer, text)?)));
        }
    }

    fn create_entry(&mut self, ctx: &egui::Context) {
        let folder = self.folder.clone();
        let name = self.create_name.clone();
        let directory = self.create_directory;
        self.start(ctx, move |w| Ok(Reply::Created(w.create(&folder, &name, directory)?, directory)));
    }

    fn project_search(&mut self, ctx: &egui::Context) {
        let query = self.project_query.clone();
        let insensitive = self.insensitive;
        self.search_result = None;
        self.start(ctx, move |w| {
            let result = w.search(&query, insensitive)?;
            Ok(Reply::Search(query, result))
        });
    }

    fn save_session(&mut self, ctx: &egui::Context) {
        if self.dirty() { return; }
        let session = Session {
            paths: self.tabs.items.iter().map(|t| t.buffer.path.clone()).collect(),
            active: self.tabs.active, uk: self.uk, theme: self.theme.clone(),
        };
        self.start(ctx, move |w| { w.save_session(&session)?; Ok(Reply::SessionSaved) });
    }

    fn restore_session(&mut self, ctx: &egui::Context) {
        if self.dirty() { return; }
        self.start(ctx, |w| {
            let (session, buffers, missing) = w.restore_session()?;
            Ok(Reply::Restored(session, buffers, missing))
        });
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.pending else { return; };
        let result = match rx.try_recv() {
            Ok(value) => value,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(invalid("Workspace worker stopped")),
        };
        self.pending = None;
        match result {
            Ok(Reply::List(folder, listing)) => {
                self.folder = folder;
                self.entries = listing.entries;
                self.limited = listing.limited;
            }
            Ok(Reply::Open(buffer)) => self.tabs.insert(buffer),
            Ok(Reply::Save(saved)) => {
                self.tabs.apply_saved(saved);
                self.status = self.tr("Saved and verified", "Збережено й перевірено").into();
            }
            Ok(Reply::Created(path, directory)) => {
                self.create_name.clear();
                self.status = format!("{}: {}", self.tr("Created", "Створено"), path.display());
                self.search_result = None;
                // Refresh on the worker; creation success is not undone by a listing error.
                let parent = path.parent().unwrap_or(Path::new("")).to_owned();
                self.list(parent, ctx);
                if !directory { self.status = format!("{}: {}", self.tr("File created", "Файл створено"), path.display()); }
            }
            Ok(Reply::Search(query, result)) => self.search_result = Some((query, result)),
            Ok(Reply::SessionSaved) => {
                self.status = self.tr("Session saved (paths only)", "Сеанс збережено (лише шляхи)").into();
            }
            Ok(Reply::Restored(session, buffers, missing)) => {
                self.tabs = Tabs::default();
                for buffer in buffers { self.tabs.insert(buffer); }
                if let Some(path) = session.paths.get(session.active) { self.tabs.select_path(path); }
                self.uk = session.uk;
                self.theme = session.theme;
                self.paint(ctx);
                self.status = format!("{}: {} · {}: {missing}",
                    self.tr("Restored tabs", "Відновлені вкладки"), self.tabs.items.len(),
                    self.tr("Unavailable", "Недоступні"));
            }
            Err(error) => self.status = format!("{}: {error}", self.tr("Operation refused", "Операцію відхилено")),
        }
    }

    fn draw(&mut self, ctx: &egui::Context) {
        self.poll(ctx);
        let uk = self.uk;
        let tr = |en: &'static str, ua: &'static str| if uk { ua } else { en };
        let busy = self.pending.is_some();
        let dirty = self.dirty();
        let active_dirty = self.tabs.current().is_some_and(Tab::dirty);
        let locked = busy || self.discard.is_some();
        if ctx.input(|i| i.viewport().close_requested()) && (busy || dirty) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if !busy { self.discard = Some(Discard::Exit); }
        }
        let mut save = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S));
        let mut refresh = false;
        let mut save_session = false;
        let mut restore_session = false;
        egui::TopBottomPanel::top("native-workspace-header").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                super::emblem(ui, 32., 1.);
                ui.heading("BLACK CH·POK IDE");
                ui.separator();
                ui.label(tr("Native workspace", "Нативний проєкт"));
                if super::language_button(ui, "en", "English", !uk).clicked() { self.uk = false; }
                if super::language_button(ui, "uk", "Українська", uk).clicked() { self.uk = true; }
                let old = self.theme.clone();
                egui::ComboBox::from_id_salt("native-workspace-theme")
                    .selected_text(&self.theme).show_ui(ui, |ui| {
                        for (key, label) in [("dark",tr("Dark","Темна")),
                                             ("light",tr("Light","Світла")),
                                             ("black",tr("Black","Чорна"))] {
                            ui.selectable_value(&mut self.theme, key.into(), label);
                        }
                    });
                if old != self.theme { self.paint(ctx); }
                save |= ui.add_enabled(active_dirty && !locked, egui::Button::new(tr("Save", "Зберегти"))).clicked();
                if ui.add_enabled(active_dirty && !locked, egui::Button::new(tr("Discard changes", "Відкинути зміни"))).clicked() {
                    self.discard = Some(Discard::Current);
                }
                save_session = ui.add_enabled(!dirty && !locked, egui::Button::new(tr("Save session", "Зберегти сеанс"))).clicked();
                restore_session = ui.add_enabled(!dirty && !locked, egui::Button::new(tr("Restore session", "Відновити сеанс"))).clicked();
                ui.toggle_value(&mut self.show_diff, tr("Changes", "Зміни"));
                ui.toggle_value(&mut self.show_search, tr("Project search", "Пошук у проєкті"));
                if busy { ui.spinner(); }
                ui.weak(tr("Local Rust · no Python", "Локальний Rust · без Python"));
            });
        });
        egui::TopBottomPanel::bottom("native-workspace-status").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(&self.status);
                if let Some(path) = self.tabs.current().and_then(|t| t.backup.as_ref()) {
                    ui.weak(format!("{}: {}", tr("Backup", "Резервна копія"), path.display()));
                }
                if dirty { ui.label(format!("{}: {}", tr("Unsaved tabs", "Незбережені вкладки"), self.tabs.items.iter().filter(|t| t.dirty()).count())); }
            });
        });
        let mut folder = None;
        let mut file = None;
        let mut create = false;
        let mut search = false;
        egui::SidePanel::left("native-workspace-tree").resizable(true).default_width(300.).show(ctx, |ui| {
            ui.heading(tr("Files", "Файли"));
            ui.label(self.workspace.root.display().to_string());
            ui.label(self.folder.display().to_string());
            ui.horizontal(|ui| {
                if ui.add_enabled(!locked && !self.folder.as_os_str().is_empty(), egui::Button::new("↑")).clicked() {
                    folder = Some(self.folder.parent().unwrap_or(Path::new("")).to_owned());
                }
                refresh = ui.add_enabled(!locked, egui::Button::new(tr("Refresh","Оновити"))).clicked();
            });
            ui.separator();
            ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.create_name)
                .hint_text(tr("New name", "Нова назва")).char_limit(240));
            ui.horizontal(|ui| {
                ui.add_enabled(!locked, egui::Checkbox::new(&mut self.create_directory, tr("Folder", "Папка")));
                create = ui.add_enabled(!locked && !self.create_name.is_empty(),
                    egui::Button::new(tr("Create", "Створити"))).clicked();
            });
            if self.limited { ui.weak(tr("Listing limited to 512 entries", "Список обмежено 512 записами")); }
            egui::ScrollArea::vertical().show(ui, |ui| {
                for entry in &self.entries {
                    let name = entry.path.file_name().unwrap_or_default().to_string_lossy();
                    let label = format!("{} {name}", if entry.directory { "▸" } else { "  " });
                    if ui.add_enabled(!locked, egui::Button::new(label)).clicked() {
                        if entry.directory { folder = Some(entry.path.clone()); }
                        else { file = Some(entry.path.clone()); }
                    }
                }
            });
        });
        if self.show_search {
            egui::SidePanel::right("native-project-search").resizable(true).default_width(340.).show(ctx, |ui| {
                ui.heading(tr("Project search", "Пошук у проєкті"));
                ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.project_query)
                    .hint_text(tr("Literal text", "Точний текст")).char_limit(256));
                ui.add_enabled(!locked, egui::Checkbox::new(&mut self.insensitive,
                    tr("Ignore case", "Без урахування регістру")));
                search = ui.add_enabled(!locked && !self.project_query.trim().is_empty(),
                    egui::Button::new(tr("Search disk files", "Шукати у файлах на диску"))).clicked();
                ui.weak(tr("Saved UTF-8 files only; excludes common private and build paths.",
                    "Лише збережені UTF-8 файли; типові приватні та службові шляхи виключено."));
                if let Some((query, result)) = &self.search_result {
                    ui.label(format!("{query} · {} {} · {} {}", result.hits.len(), tr("matches","збігів"),
                        result.files, tr("files","файлів")));
                    if result.limited || result.skipped > 0 {
                        ui.weak(format!("{} · {}: {}", if result.limited { tr("Partial results","Часткові результати") }
                            else { tr("Search finished","Пошук завершено") }, tr("Unreadable","Недоступні"), result.skipped));
                    }
                    egui::ScrollArea::vertical().id_salt("native-project-results").show(ui, |ui| {
                        for hit in &result.hits {
                            if ui.add_enabled(!locked, egui::Button::new(format!("{}:{}", hit.path.display(), hit.line))).clicked() {
                                file = Some(hit.path.clone());
                            }
                            ui.label(&hit.preview);
                            ui.separator();
                        }
                    });
                }
            });
        }
        let mut select = None;
        let mut close = None;
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::horizontal().id_salt("native-tabs").show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (i, tab) in self.tabs.items.iter().enumerate() {
                        let name = tab.buffer.path.file_name().unwrap_or_default().to_string_lossy();
                        if ui.add_enabled(!locked, egui::Button::new(format!("{}{}", name, if tab.dirty() {" *"} else {""}))
                            .selected(i == self.tabs.active)).on_hover_text(tab.buffer.path.display().to_string()).clicked() {
                            select = Some(i);
                        }
                        if ui.add_enabled(!locked, egui::Button::new("×")).clicked() { close = Some(i); }
                    }
                });
            });
            ui.separator();
            let show_diff = self.show_diff;
            if let Some(tab) = self.tabs.current_mut() {
                ui.heading(tab.buffer.path.display().to_string());
                ui.horizontal(|ui| {
                    ui.label(tr("Find in file", "Пошук у файлі"));
                    ui.add(egui::TextEdit::singleline(&mut tab.query).char_limit(256));
                    ui.weak(format!("{} B", tab.draft.len()));
                });
                if !tab.query.is_empty() {
                    egui::ScrollArea::vertical().id_salt("native-find").max_height(120.).show(ui, |ui| {
                        let mut count = 0;
                        for (i, line) in tab.draft.lines().enumerate() {
                            if line.contains(&tab.query) {
                                count += 1;
                                if count > MAX_MATCHES { ui.weak(tr("More matches", "Є інші збіги")); break; }
                                ui.monospace(format!("{}: {}", i+1, line.chars().take(180).collect::<String>()));
                            }
                        }
                        if count == 0 { ui.weak(tr("No matches", "Немає збігів")); }
                    });
                }
                if show_diff && tab.dirty() {
                    let (line, removed, added) = changed_range(&tab.buffer.text, &tab.draft);
                    ui.label(format!("{} {line} · -{} / +{}", tr("Changed range from line", "Змінений діапазон від рядка"), removed.len(), added.len()));
                    ui.weak(tr("Range counts, not minimal diff", "Розмір діапазону, не мінімальний diff"));
                    egui::ScrollArea::vertical().id_salt(("native-diff", tab.id)).max_height(180.).show(ui, |ui| {
                        for text in removed.iter().take(100) {
                            ui.colored_label(egui::Color32::from_rgb(225,95,95), format!("- {}", text.chars().take(240).collect::<String>()));
                        }
                        for text in added.iter().take(100) {
                            ui.colored_label(egui::Color32::from_rgb(45,170,105), format!("+ {}", text.chars().take(240).collect::<String>()));
                        }
                        if removed.len() > 100 || added.len() > 100 { ui.weak(tr("Preview truncated", "Перегляд скорочено")); }
                    });
                }
                egui::ScrollArea::both().id_salt(("native-editor", tab.id)).show(ui, |ui| {
                    ui.add_enabled(!locked, egui::TextEdit::multiline(&mut tab.draft)
                        .code_editor().id_salt(tab.id).char_limit(MAX_FILE).desired_width(f32::INFINITY)
                        .desired_rows(26).layouter(&mut super::highlight));
                });
            } else {
                ui.vertical_centered(|ui| {
                    ui.add_space(60.);
                    super::emblem(ui, 72., 1.);
                    ui.heading(tr("Open a text file", "Відкрийте текстовий файл"));
                    ui.label(tr("UTF-8 · 512 KiB · revision-checked save",
                                "UTF-8 · 512 КіБ · збереження з перевіркою ревізії"));
                    ui.weak(tr("Agent and network features remain in the existing IDE.",
                               "Агент і мережеві функції залишаються в наявній IDE."));
                });
            }
        });
        if !locked && self.discard.is_none() {
            if save { self.save(ctx); }
            else if save_session { self.save_session(ctx); }
            else if restore_session { self.restore_session(ctx); }
            else if create { self.create_entry(ctx); }
            else if search { self.project_search(ctx); }
            else if let Some(i) = close {
                if self.tabs.items[i].dirty() { self.discard = Some(Discard::Tab(i)); }
                else { self.tabs.remove(i); }
            }
            else if let Some(i) = select { self.tabs.active = i; }
            else if let Some(path) = file { self.open(path, ctx); }
            else if let Some(path) = folder { self.list(path, ctx); }
            else if refresh { self.list(self.folder.clone(), ctx); }
        }
        if self.discard.is_some() {
            let mut discard = false;
            let mut cancel = false;
            egui::Window::new(tr("Discard unsaved changes?", "Відкинути незбережені зміни?"))
                .collapsible(false).show(ctx, |ui| {
                    if matches!(self.discard, Some(Discard::Exit)) {
                        ui.label(tr("All unsaved tabs will be discarded.", "Усі незбережені вкладки буде відкинуто."));
                    }
                    discard = ui.button(tr("Discard", "Відкинути")).clicked();
                    cancel = ui.button(tr("Keep editing", "Продовжити")).clicked();
                });
            if discard {
                match self.discard.take() {
                    Some(Discard::Current) => if let Some(tab) = self.tabs.current_mut() {
                        tab.draft.clone_from(&tab.buffer.text);
                        tab.id = NONCE.fetch_add(1, Ordering::Relaxed);
                    },
                    Some(Discard::Tab(i)) => self.tabs.remove(i),
                    Some(Discard::Exit) => {
                        self.tabs = Tabs::default();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    None => {}
                }
            }
            if cancel { self.discard = None; }
        }
        if self.smoke && self.pending.is_none() {
            self.smoke_frames += 1;
            if self.smoke_frames >= 3 {
                self.smoke_ok.store(self.tabs.current().is_some_and(|t| t.buffer.text == "native smoke\n"),
                                    Ordering::Release);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else { ctx.request_repaint(); }
        }
    }
}

impl eframe::App for NativeApp {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) { self.draw(ctx); }
}

pub fn run(root: PathBuf, smoke: bool) -> Result<(), Box<dyn std::error::Error>> {
    let workspace = Workspace::new(&root)?;
    let smoke_ok = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let result = smoke_ok.clone();
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_icon(super::atom_icon())
            .with_inner_size([1390.,880.]).with_min_inner_size([640.,420.]),
        renderer: eframe::Renderer::Glow, multisampling: 0, ..Default::default()
    };
    eframe::run_native("BLACK CH·POK IDE / Native Workspace", opts, Box::new(move |cc|
        Ok(Box::new(NativeApp::new(workspace, &cc.egui_ctx, smoke, result)))))?;
    if smoke {
        if !smoke_ok.load(Ordering::Acquire) { return Err("Native workspace smoke failed".into()); }
        println!("NATIVE_WORKSPACE_OK");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("chpok-workspace-test-{}-{}",
                std::process::id(), NONCE.fetch_add(1,Ordering::Relaxed)));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Fixture { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

    #[test]
    fn real_unicode_file_save_keeps_preimage_and_detects_external_edit() {
        let f = Fixture::new();
        let path = f.0.join("код.rs");
        let old = b"\xef\xbb\xbf// old\r\n";
        fs::write(&path, old).unwrap();
        let w = Workspace::new(&f.0).unwrap();
        let b = w.open(Path::new("код.rs")).unwrap();
        assert_eq!(b.text, "// old\r\n");
        assert!(w.save(&b, b.text.clone()).unwrap().backup.is_none());
        let result = w.save(&b, "// новий\r\n".into()).unwrap();
        assert_eq!(fs::read(result.backup.unwrap()).unwrap(), old);
        assert_eq!(fs::read(&path).unwrap(), result.buffer.raw);
        assert!(result.buffer.bom);
        fs::write(&path, "external").unwrap();
        assert!(w.save(&result.buffer, "overwrite".into()).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "external");
    }

    #[test]
    fn rejects_binary_oversize_traversal_and_excluded_paths() {
        let f = Fixture::new();
        fs::write(f.0.join("binary"), [0, 1]).unwrap();
        fs::write(f.0.join("large"), vec![b'a'; MAX_FILE+1]).unwrap();
        fs::create_dir(f.0.join(".git")).unwrap();
        let w = Workspace::new(&f.0).unwrap();
        for p in ["binary", "large", "../outside", ".git", "missing"] {
            assert!(w.open(Path::new(p)).is_err(), "{p}");
        }
        assert!(w.open(&f.0.join("binary")).is_err());
        assert_eq!(w.list(Path::new("")).unwrap().entries.len(), 2);
    }

    #[test]
    fn tabs_keep_independent_drafts_and_route_save_by_path() {
        let f = Fixture::new();
        fs::write(f.0.join("a"), "a\n").unwrap();
        fs::write(f.0.join("b"), "b\n").unwrap();
        let w = Workspace::new(&f.0).unwrap();
        let mut tabs = Tabs::default();
        tabs.insert(w.open(Path::new("a")).unwrap());
        tabs.current_mut().unwrap().draft.push_str("edited\n");
        tabs.insert(w.open(Path::new("b")).unwrap());
        tabs.current_mut().unwrap().draft.push_str("second\n");
        assert!(tabs.dirty());
        tabs.select_path(Path::new("a"));
        let t = tabs.current().unwrap();
        assert_eq!(t.draft, "a\nedited\n");
        let saved = w.save(&t.buffer, t.draft.clone()).unwrap();
        tabs.select_path(Path::new("b"));
        tabs.apply_saved(saved);
        assert_eq!(tabs.current().unwrap().draft, "b\nsecond\n");
        assert!(tabs.current().unwrap().dirty());
        assert!(!tabs.items[0].dirty());
        tabs.insert(w.open(Path::new("b")).unwrap());
        assert_eq!(tabs.items.len(), 2);
        assert_eq!(tabs.current().unwrap().draft, "b\nsecond\n");
        tabs.remove(0);
        assert_eq!(tabs.active, 0);
    }

    #[test]
    fn session_roundtrip_and_missing_files_and_foreign_data() {
        let f = Fixture::new();
        fs::write(f.0.join("a.rs"), "private source").unwrap();
        fs::write(f.0.join("b.rs"), "second").unwrap();
        let w = Workspace::new(&f.0).unwrap();
        let state = Session { paths: vec!["a.rs".into(), "b.rs".into()], active: 1,
                              uk: true, theme: "black".into() };
        w.save_session(&state).unwrap();
        let raw = fs::read(f.0.join(SESSION_NAME)).unwrap();
        assert!(!raw.windows(14).any(|b| b == b"private source"));
        assert_eq!(Session::decode(&raw).unwrap(), state);
        for n in 0..raw.len() { assert!(Session::decode(&raw[..n]).is_err()); }
        let mut bad = state.clone();
        bad.paths[0] = "../outside".into();
        assert!(bad.encode().is_err());
        fs::remove_file(f.0.join("b.rs")).unwrap();
        let (restored, buffers, missing) = w.restore_session().unwrap();
        assert_eq!(restored, state);
        assert_eq!(buffers.len(), 1);
        assert_eq!(missing, 1);
        w.save_session(&state).unwrap();
        fs::write(f.0.join(SESSION_NAME), "foreign").unwrap();
        assert!(w.save_session(&state).is_err());
        assert_eq!(fs::read_to_string(f.0.join(SESSION_NAME)).unwrap(), "foreign");
    }

    #[test]
    fn changed_range_handles_insert_delete_and_final_newline() {
        assert_eq!(changed_range("a\nb\nc\n", "a\nx\nc\n"), (2, vec!["b\n"], vec!["x\n"]));
        assert_eq!(changed_range("a\n", "a\nb"), (2, vec![], vec!["b"]));
        assert_eq!(changed_range("a\n", "a"), (1, vec!["a\n"], vec!["a"]));
        assert_eq!(changed_range("a\nb", "a\n"), (2, vec!["b"], vec![]));
        assert_eq!(changed_range("same", "same"), (2, vec![], vec![]));
    }

    #[test]
    fn create_never_replaces_and_rejects_reserved_names() {
        let f = Fixture::new();
        let w = Workspace::new(&f.0).unwrap();
        let folder = w.create(Path::new(""), "тести", true).unwrap();
        let file = w.create(&folder, "main.rs", false).unwrap();
        fs::write(f.0.join(&file), "keep").unwrap();
        assert!(w.create(&folder, "main.rs", false).is_err());
        assert_eq!(w.open(&file).unwrap().text, "keep");
        for name in ["", "..", "../out", "a/b", "a\\b", "C:foo", "NUL.txt", "COM¹", "a.", " a", ".git", ".chpok-native-session"] {
            assert!(w.create(Path::new(""), name, false).is_err(), "{name}");
        }
        assert!(w.create(Path::new("../"), "outside.rs", false).is_err());
    }

    #[test]
    fn project_search_real_utf8_scope_and_result_bounds() {
        let f = Fixture::new();
        fs::create_dir(f.0.join("src")).unwrap();
        fs::create_dir(f.0.join("userdata")).unwrap();
        fs::write(f.0.join("src/a.rs"), "Привіт\nHELLO\nhello\n").unwrap();
        fs::write(f.0.join("userdata/private.txt"), "hello").unwrap();
        fs::write(f.0.join(".env.txt"), "hello").unwrap();
        fs::write(f.0.join("secret.key"), "hello").unwrap();
        fs::write(f.0.join("binary.rs"), b"hello\0").unwrap();
        let w = Workspace::new(&f.0).unwrap();
        let exact = w.search("hello", false).unwrap();
        assert_eq!(exact.hits.len(), 1);
        assert_eq!(exact.hits[0].line, 3);
        let folded = w.search("hello", true).unwrap();
        assert_eq!(folded.hits.iter().map(|h| h.line).collect::<Vec<_>>(), [2,3]);
        assert_eq!(w.search("ПРИВІТ", true).unwrap().hits.len(), 1);
        fs::write(f.0.join("many.txt"), "hello\n".repeat(MAX_MATCHES+1)).unwrap();
        let many = w.search("hello", false).unwrap();
        assert_eq!(many.hits.len(), MAX_MATCHES);
        assert!(many.limited);
        assert!(w.search("", false).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symbolic_and_hard_links() {
        let f = Fixture::new();
        fs::write(f.0.join("real"), "safe").unwrap();
        std::os::unix::fs::symlink(f.0.join("real"), f.0.join("sym")).unwrap();
        fs::hard_link(f.0.join("real"), f.0.join("hard")).unwrap();
        let w = Workspace::new(&f.0).unwrap();
        assert!(w.open(Path::new("sym")).is_err());
        assert!(w.open(Path::new("hard")).is_err());
        assert!(w.open(Path::new("real")).is_err());
    }
}
