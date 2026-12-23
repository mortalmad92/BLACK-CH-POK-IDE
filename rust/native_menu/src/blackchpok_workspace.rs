//! Standalone IDE-06 candidate: manual workspace editing, independent of Tk/IPC.
//! Explicitly selected trusted local directories only; not an agent sandbox.
//! All filesystem work runs off the render thread.
#![forbid(unsafe_code)]

use eframe::egui;
use blackchpok_point_edit::blackchpok_exact_edit;
#[path="blackchpok_studio.rs"]
mod studio;
#[path="blackchpok_live_view.rs"]
pub(crate) mod live_view;
// One implementation; keep the original module path and descriptor IDs.
pub(crate) use live_view as blackchpok_workbench_live_views;
#[allow(unused_imports)]
pub(crate) use live_view as workbench_live_views;
use egui::text::{CCursor, CCursorRange};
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

    fn save_as(&self, folder:&Path, name:&str, text:&str, bom:bool) -> io::Result<Buffer>{
        new_name(name)?;
        let parent=self.checked(folder)?;
        if !parent.is_dir() || text.contains('\0') || text.len()+3*usize::from(bom)>MAX_FILE {
            return Err(invalid("Invalid destination or text"));
        }
        let path=folder.join(name);
        let mut stage=Staged::create(&parent,"copy")?;
        let file=stage.file.as_mut().unwrap();
        if bom{file.write_all(blackchpok_exact_edit::BOM)?;}
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        stage.close_file();
        // Publish atomically without ever replacing a destination, including links.
        fs::hard_link(&stage.path,self.checked(folder)?.join(name))?;
        fs::remove_file(&stage.path)?;
        stage.keep=true;
        #[cfg(unix)]
        File::open(&parent)?.sync_all()?;
        let copy=self.open(&path)?;
        if copy.text!=text || copy.bom!=bom{return Err(invalid("Save As verification failed"));}
        Ok(copy)
    }

    fn save(&self, original: &Buffer, text: String) -> io::Result<Saved> {
        self.save_checked(original,text,||Ok(()))
    }
    fn save_checked(&self, original:&Buffer, text:String, authorize:impl Fn()->io::Result<()>) -> io::Result<Saved> {
        authorize()?;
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
        authorize()?;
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
    replacement: String,
    go: String,
    jump: Option<(usize, usize)>,
    cursor: (usize, usize),
    backup: Option<PathBuf>,
    id: u64,
}
impl Tab {
    fn new(buffer: Buffer) -> Self {
        Self { draft: buffer.text.clone(), buffer, query: String::new(), replacement:String::new(), go:String::new(), jump:None,cursor:(1,1), backup: None,
               id: NONCE.fetch_add(1, Ordering::Relaxed) }
    }
    fn line_target(&mut self, line: usize, needle: Option<&str>) -> bool {
        let start = match line {
            0 => return false,
            1 => 0,
            _ => match self.draft.match_indices('\n').nth(line-2) {
                None => return false, Some((i,_)) => i+1,
            },
        };
        let row=self.draft[start..].split('\n').next().unwrap_or("");
        let (offset,len)=needle.and_then(|q|row.find(q).map(|pos|(pos,q.chars().count()))).unwrap_or((0,0));
        let index=self.draft[..start+offset].chars().count();
        self.jump=Some((index,index+len));
        true
    }

    fn replace_exact(&mut self, all:bool)->Result<usize,&'static str>{
        let source=self.draft.as_bytes();
        let edits=blackchpok_exact_edit::blackchpok_exact_changes(source,&self.query,&self.replacement,all)?;
        let result=blackchpok_exact_edit::blackchpok_apply_changes(source,&edits)?;
        if result.len()+usize::from(self.buffer.bom)*3>MAX_FILE {return Err("File limit");}
        let first=&edits[0];
        let start=self.draft[..first.start].chars().count();
        let end=start+std::str::from_utf8(&first.replacement).map_err(|_|"Encoding")?.chars().count();
        self.draft=String::from_utf8(result).map_err(|_|"Encoding")?;
        self.jump=Some((start,end));
        Ok(edits.len())
    }

    fn editor_id(&self)->egui::Id {egui::Id::new(("workspace-code",self.id))}

    fn history(&mut self,ctx:&egui::Context,redo:bool){
        let id=self.editor_id();
        let Some(mut state)=egui::TextEdit::load_state(ctx,id) else{return;};
        let mut undo=state.undoer();
        let current=(state.cursor.char_range().unwrap_or_default(),self.draft.clone());
        let change=if redo{undo.redo(&current)}else{undo.undo(&current)};
        if let Some((cursor,text))=change{
            self.draft.clone_from(text);
            state.cursor.set_char_range(Some(*cursor));
            self.jump=None;
            ctx.memory_mut(|m|m.request_focus(id));
        }
        state.set_undoer(undo);
        state.store(ctx,id);
    }

    fn edit_ui(&mut self,ui:&mut egui::Ui,locked:bool,prefs:EditorPrefs){
        let id=self.editor_id();
        let lines=self.draft.matches('\n').count()+1;
        let gutter=if prefs.numbers{18.+lines.to_string().len() as f32*prefs.size as f32*0.7}else{0.};
        let target=self.jump.take();
        if let Some((a,b))=target {
            let mut state=egui::TextEdit::load_state(ui.ctx(),id).unwrap_or_default();
            state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a),CCursor::new(b))));
            state.store(ui.ctx(),id);
            ui.memory_mut(|m|m.request_focus(id));
        }
        egui::ScrollArea::both().id_salt(("native-editor", self.id)).show(ui, |ui| {
            ui.horizontal_top(|ui|{
                ui.add_space(gutter);
                let lang=self.buffer.path.extension().and_then(|v|v.to_str()).unwrap_or("");
                let mut syntax=|ui:&egui::Ui,text:&dyn egui::TextBuffer,width:f32|super::highlight_style(ui,text,width,prefs.size as f32,lang,blackchpok_workbench_live_views::style(ui.ctx(),blackchpok_workbench_live_views::EDITOR));
                let edit=egui::TextEdit::multiline(&mut self.draft)
                    .code_editor().id(id).char_limit(MAX_FILE).desired_width(f32::INFINITY)
                    .desired_rows(26).layouter(&mut syntax);
                let out=ui.add_enabled_ui(!locked,|ui|edit.show(ui)).inner;
                let caret=out.cursor_range.or_else(||out.state.cursor.char_range()).unwrap_or_default().primary;
                let pos=out.galley.layout_from_cursor(caret);
                self.cursor=(pos.row+1,pos.column+1);
                let clip=ui.clip_rect();
                for (n,row) in out.galley.rows.iter().enumerate(){
                    let y=out.galley_pos.y+row.pos.y;
                    if y>clip.bottom(){break;}
                    if y+row.size.y<clip.top(){continue;}
                    if n==pos.row && prefs.active_line {
                        ui.painter().rect_filled(egui::Rect::from_min_size(egui::pos2(clip.left(),y),egui::vec2(clip.width(),row.size.y)),0.,ui.visuals().selection.bg_fill.gamma_multiply(0.18));
                    }
                    if !prefs.numbers{continue;}
                    let color=if n==pos.row {ui.visuals().strong_text_color()}else{ui.visuals().weak_text_color()};
                    ui.painter().text(egui::pos2(out.galley_pos.x-16.,y),egui::Align2::RIGHT_TOP,
                        (n+1).to_string(),egui::FontId::monospace(prefs.size as f32-1.),color);
                }
                if target.is_some(){
                    let rect=out.galley.pos_from_cursor(caret).translate(out.galley_pos.to_vec2());
                    ui.scroll_to_rect(rect,Some(egui::Align::Center));
                }
            });
        });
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
    fn reorder(&mut self,from:usize,to:usize){
        if from==to||from>=self.items.len()||to>=self.items.len(){return;}
        let active=self.items[self.active].id;
        let tab=self.items.remove(from);
        self.items.insert(to,tab);
        self.active=self.items.iter().position(|t|t.id==active).unwrap();
    }

    fn apply_saved(&mut self, saved: Saved) {
        if let Some(tab) = self.items.iter_mut().find(|t| t.buffer.path == saved.buffer.path) {
            tab.draft.clone_from(&saved.buffer.text);
            tab.buffer = saved.buffer;
            tab.backup = saved.backup;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EditorPrefs {
    size: u8,
    numbers: bool,
    active_line: bool,
}
impl Default for EditorPrefs {
    fn default() -> Self { Self { size:15, numbers:true, active_line:true } }
}

// Dimensions are egui points, not device pixels. Zero selects adaptive sizing.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct Layout {
    visible:u8,
    sides:u8,
    widths:[u16;4],
    composer:u16,
}
impl Default for Layout {
    fn default()->Self{Self{visible:0b10011,sides:0,widths:[0;4],composer:0}}
}
impl Layout{
    fn valid(self)->bool{
        self.visible&!63==0 && self.sides&!15==0 &&
            self.widths.iter().all(|&v|v==0||(64..=8192).contains(&v)) &&
            (self.composer==0||(56..=8192).contains(&self.composer))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Session { layout:Layout, editor:EditorPrefs, paths: Vec<PathBuf>, active: usize, uk: bool, theme: String }
impl Session {
    fn encode(&self) -> io::Result<Vec<u8>> {
        if self.paths.len() > MAX_TABS || self.active >= self.paths.len().max(1) {
            return Err(invalid("Session bounds"));
        }
        let theme = match self.theme.as_str() {
            "dark" => 0, "light" => 1, "black" => 2, _ => return Err(invalid("Session theme")),
        };
        let mut bytes = b"BCSESSION1\0".to_vec();
        if self.editor != EditorPrefs::default() || self.layout!=Layout::default() {
            if !(10..=32).contains(&self.editor.size){return Err(invalid("Editor font size"));}
            bytes[9]=b'2';
            bytes.extend_from_slice(&[self.editor.size,self.editor.numbers as u8 | (self.editor.active_line as u8)<<1]);
        }
        if self.layout!=Layout::default(){
            if !self.layout.valid(){return Err(invalid("Session layout"));}
            bytes[9]=b'3';
            bytes.extend([self.layout.visible,self.layout.sides]);
            for v in self.layout.widths.into_iter().chain([self.layout.composer]){
                bytes.extend(v.to_le_bytes());
            }
        }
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
            let version=r.take(11)?;
            let editor=match version {
                b"BCSESSION1\0"=>EditorPrefs::default(),
                b"BCSESSION2\0"|b"BCSESSION3\0"=>{
                    let size=r.byte()?;
                    let flags=r.byte()?;
                    if !(10..=32).contains(&size)||flags>3{return Err("Editor settings");}
                    EditorPrefs{size,numbers:flags&1!=0,active_line:flags&2!=0}
                }
                _=>return Err("Session version"),
            };
            let mut layout=Layout::default();
            if version==b"BCSESSION3\0"{
                layout.visible=r.byte()?;
                layout.sides=r.byte()?;
                for v in layout.widths.iter_mut().chain([&mut layout.composer]){
                    *v=u16::from_le_bytes([r.byte()?,r.byte()?]);
                }
                if !layout.valid(){return Err("Session layout");}
            }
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
            Ok(Self { layout,editor,paths, active, uk, theme: theme.into() })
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
    fn state_file(&self,name:&str) -> io::Result<PathBuf> {
        self.checked(Path::new(""))?;
        Ok(self.root.join(name))
    }
    fn read_session_bytes(&self) -> io::Result<Option<Vec<u8>>> {
        self.read_state_bytes(SESSION_NAME)
    }
    fn read_state_bytes(&self,name:&str)->io::Result<Option<Vec<u8>>>{
        let path = self.state_file(name)?;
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
            || !same_revision(&opened, &fs::symlink_metadata(self.state_file(name)?)?) {
            return Err(invalid("Session changed"));
        }
        Ok(Some(bytes))
    }
    fn save_session(&self, session: &Session) -> io::Result<()> {
        let bytes = session.encode()?;
        let previous = self.read_session_bytes()?;
        // Refuse to overwrite a foreign or corrupted file.
        if let Some(raw) = &previous { Session::decode(raw)?; }
        self.publish_state(SESSION_NAME,&bytes,previous)
    }
    fn publish_state(&self,name:&str,bytes:&[u8],previous:Option<Vec<u8>>)->io::Result<()>{
        let destination=self.state_file(name)?;
        let mut stage = Staged::create(&self.root, "session")?;
        stage.file.as_mut().unwrap().write_all(&bytes)?;
        stage.file.as_ref().unwrap().sync_all()?;
        stage.close_file();
        if self.read_state_bytes(name)? != previous { return Err(invalid("Session changed")); }
        if previous.is_none() {
            fs::hard_link(&stage.path, &destination)?;
            fs::remove_file(&stage.path)?;
        } else {
            fs::rename(&stage.path, &destination)?;
        }
        stage.keep = true;
        #[cfg(unix)]
        File::open(&self.root)?.sync_all()?;
        if self.read_state_bytes(name)?.as_deref() != Some(bytes) {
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

enum ModelReport{
    Layout(crate::native_gguf::TensorLayout),
    Header(crate::native_gguf::ModelMetadata),
}
impl ModelReport{
    fn metadata(&self)->&crate::native_gguf::ModelMetadata{
        match self{Self::Layout(layout)=>&layout.metadata,Self::Header(meta)=>meta}
    }
}

// Read-only observations, collected on the existing workspace worker.
struct HardwareSnapshot {
    cpu:blackchpok_point_edit::native_local_model::HostCpu,
    ram:blackchpok_point_edit::native_resources::HostMemory,
    gpus:Option<Vec<blackchpok_point_edit::native_resources::GpuObservation>>,
}
impl HardwareSnapshot {
    fn detect()->Self{
        use blackchpok_point_edit::{native_local_model::HostCpu,native_resources::{HostMemory,gpu_observations}};
        Self{cpu:HostCpu::detect(),ram:HostMemory::detect(),gpus:gpu_observations()}
    }
}
fn observed_mib(bytes:Option<u64>,unknown:&str)->String{
    bytes.map(|v|format!("{:.1} MiB",v as f64/1048576.)).unwrap_or_else(||unknown.to_owned())
}
struct ModelPanel {
    open:bool,
    files:Vec<PathBuf>,
    limited:bool,
    selection:Option<(PathBuf,ModelReport)>,
    tokens:u32,
    slots:u32,
    budget_mib:u32,
    hardware:Option<HardwareSnapshot>,
    extended_profiles:bool,
    failed:bool,
}

impl Default for ModelPanel {
    fn default()->Self{
        Self{open:false,files:Vec::new(),limited:false,selection:None,
            tokens:4096,slots:1,budget_mib:0,hardware:None,extended_profiles:false,failed:false}
    }
}

impl Workspace {
    fn model_list(&self)->io::Result<Listing>{
        let mut list=self.list(Path::new("models"))?;
        list.entries.retain(|f|!f.directory && f.path.extension().is_some_and(|ext|ext.eq_ignore_ascii_case("gguf")));
        Ok(list)
    }
    fn inspect_model(&self,path:&Path)->io::Result<ModelReport>{
        if path.parent()!=Some(Path::new("models")) || !path.extension().is_some_and(|ext|ext.eq_ignore_ascii_case("gguf")){
            return Err(invalid("Invalid model path"));
        }
        let full=self.checked(path)?;
        match crate::native_gguf::inspect_layout(&full){
            Ok(layout)=>Ok(ModelReport::Layout(layout)),
            Err(_)=>crate::native_gguf::inspect(&self.checked(path)?).map(ModelReport::Header),
        }
    }
}

enum Reply {
    Development(blackchpok_point_edit::native_chain::OwnerDevelopmentGrant,io::Result<studio::ResultMsg>),
    Views(io::Result<blackchpok_workbench_live_views::Snapshot>),
    Startup(io::Result<blackchpok_workbench_live_views::Snapshot>,io::Result<Listing>),
    Models(io::Result<Listing>,HardwareSnapshot),
    Metadata(PathBuf,io::Result<ModelReport>),
    Export(Option<ExportView>),
    List(PathBuf, Listing),
    Open(Buffer),
    Save(Saved),
    SessionSaved,
    Copy(Buffer),
    Restored(Session, Vec<Buffer>, usize),
    Created(PathBuf, bool),
    Search(String, SearchResult),
}

#[derive(Clone, Copy)]
enum Discard { Current, Tab(usize), Exit }

fn saved_ukrainian() -> bool {
    let env=|key|std::env::var_os(key).filter(|v|!v.is_empty()).map(PathBuf::from);
    let home=env("USERPROFILE").or_else(||env("HOME"));
    let primary=env("BLACKCHPOK_HOME")
        .or_else(||env("APPDATA").or_else(||env("XDG_CONFIG_HOME")).map(|p|p.join("BlackChpokIDE")))
        .or_else(||home.as_ref().map(|p|p.join(".blackchpokide")));
    for path in [primary.map(|p|p.join("lang.txt")),home.map(|p|p.join(".blackchpok_lang"))].into_iter().flatten(){
        if !fs::symlink_metadata(&path).is_ok_and(|m|m.is_file()&&m.len()<=32){continue;}
        if let Ok(language)=fs::read_to_string(path){
            match language.trim().to_ascii_lowercase().as_str(){"uk"=>return true,"en"=>return false,_=>{}}
        }
    }
    false
}

fn dock_grip(ui:&mut egui::Ui,index:usize,sides:&mut u8,reverse:bool,uk:bool,accent:egui::Color32){
    let hint=if uk{"Перетягніть ліворуч або праворуч · натисніть для зміни боку"}else{"Drag left or right · click to switch sides"};
    let r=ui.add_sized([20.,22.],egui::Button::new("").frame(false).sense(egui::Sense::click_and_drag()))
        .on_hover_cursor(egui::CursorIcon::Grab).on_hover_text(hint);
    r.widget_info(||egui::WidgetInfo::labeled(egui::WidgetType::Button,true,hint));
    let color=if r.hovered()||r.dragged(){accent}else{ui.visuals().weak_text_color()};
    for x in [-2.5,2.5]{for y in [-5.,0.,5.]{ui.painter().circle_filled(r.rect.center()+egui::vec2(x,y),1.3,color);}}
    let bit=1<<index;
    if r.clicked(){*sides^=bit;}
    if r.dragged()||r.drag_stopped(){
        let Some(pos)=ui.input(|i|i.pointer.latest_pos()) else{return};
        let area=ui.ctx().content_rect();
        let right=pos.x>area.center().x;
        if r.drag_stopped(){
            if right^(index>=2)^reverse{*sides|=bit;}else{*sides&=!bit;}
            ui.ctx().request_repaint();
        }else{
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            let x=if right{area.right()-3.}else{area.left()+3.};
            ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground,r.id)).vline(x,area.y_range(),(4.,accent));
        }
    }
}

fn agent_glyph(ui:&mut egui::Ui, color:egui::Color32){
    let (rect,_)=ui.allocate_exact_size(egui::vec2(26.,28.),egui::Sense::hover());
    let p=ui.painter();
    let at=|x,y|rect.center()+egui::vec2(x,y);
    let stroke=egui::Stroke::new(1.7_f32,color);
    p.rect_stroke(egui::Rect::from_min_max(at(-9.,-6.),at(9.,9.)),3.,stroke,egui::StrokeKind::Inside);
    p.line_segment([at(0.,-6.),at(0.,-11.)],stroke);
    for x in [-4.,4.]{p.circle_filled(at(x,0.),1.3,color);}
    p.line_segment([at(-4.,5.),at(4.,5.)],stroke);
}

#[derive(Clone,Copy)]
enum Glyph { Layers, Progress, Engine, Expand, Refresh, Wallet, Modules, Chats, Files, Search, Changes, Code, Commands, Journal, Settings, Bot }

fn action(ui:&mut egui::Ui, kind:Glyph, label:&str, width:f32, height:f32, selected:bool, accent:egui::Color32)->bool {
    use egui::{vec2,Stroke,Rect,StrokeKind};
    let (rect,r)=ui.allocate_exact_size(vec2(width,height),egui::Sense::click());
    r.widget_info(||egui::WidgetInfo::selected(egui::WidgetType::Button,true,selected,label));
    #[cfg(test)]
    ui.ctx().data_mut(|d|d.insert_temp(egui::Id::new(("action-test",label,height as u32)),rect));
    #[cfg(test)]
    if matches!(kind,Glyph::Journal)&&height==38.{
        ui.ctx().data_mut(|d|d.insert_temp(egui::Id::new("journal-button"),rect.center()));
    }
    let p=ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let v=ui.visuals();
    let hot=r.hovered()||r.has_focus();
    if hot||selected {
        p.rect_filled(rect,2.,if hot{v.widgets.hovered.bg_fill}else{v.selection.bg_fill});
    }
    let color=if selected{accent}else if hot{v.strong_text_color()}else if v.dark_mode{egui::Color32::from_rgb(186,199,216)}else{v.text_color()};
    let center=rect.left_center()+vec2(15.,0.);
    let at=|x,y|center+vec2(x,y);
    let pen=Stroke::new(1.35_f32,color);
    let line=|a,b,c,d|{p.line_segment([at(a,b),at(c,d)],pen);};
    let outline=|x,y,w,h|{p.rect_stroke(Rect::from_min_size(at(x,y),vec2(w,h)),1.,pen,StrokeKind::Inside);};
    match kind{
        Glyph::Layers=>{for sign in [-1.,1.]{line(0.,-7.,8.*sign,-3.);for y in [-3.,1.,5.]{line(8.*sign,y,0.,y+3.);}}}
        Glyph::Progress=>{outline(-6.,-7.,12.,14.);for y in [-3.,2.]{line(-4.,y,-3.,y+1.);line(-3.,y+1.,-1.,y-1.);line(1.,y,4.,y);}}
        Glyph::Engine=>{outline(-6.,-6.,12.,12.);outline(-3.,-3.,6.,6.);for sign in [-1.,1.]{for a in [-3.,0.,3.]{line(a,6.*sign,a,8.*sign);line(6.*sign,a,8.*sign,a);}}}
        Glyph::Expand=>{for x in [-1.,1.]{for y in [-1.,1.]{line(7.*x,7.*y,7.*x,3.*y);line(7.*x,7.*y,3.*x,7.*y);}}}
        Glyph::Refresh=>{let points=(0..25).map(|i|center+egui::Vec2::angled(i as f32*0.22)*6.).collect();p.add(egui::Shape::line(points,pen));line(3.,-8.,4.,-5.);line(4.,-5.,0.,-5.);}
        Glyph::Wallet=>{outline(-8.,-5.,16.,11.);line(-8.,-5.,4.,-8.);line(4.,-8.,5.,-5.);outline(2.,-2.,6.,5.);}
        Glyph::Modules=>{for x in [-8.,1.]{for y in [-8.,1.]{outline(x,y,7.,7.);}}}
        Glyph::Chats=>{outline(-7.,-6.,14.,11.);line(-6.,4.,-6.,7.);line(-6.,7.,-2.,4.);line(-4.,-2.,4.,-2.);line(-4.,1.,1.,1.);}
        Glyph::Files=>{outline(-7.,-7.,10.,11.);line(-3.,5.,-3.,7.);line(-3.,7.,7.,7.);line(7.,7.,7.,-3.);line(7.,-3.,4.,-3.);}
        Glyph::Search=>{p.circle_stroke(at(-2.,-2.),5.,pen);line(2.,2.,7.,7.);}
        Glyph::Changes=>{for (x,y) in [(-4.,-5.),(-4.,5.),(5.,-5.)]{p.circle_stroke(at(x,y),1.7,pen);}line(-4.,-3.,-4.,3.);line(-4.,2.,5.,-3.);}
        Glyph::Code=>{line(-4.,-4.,-8.,0.);line(-8.,0.,-4.,4.);line(4.,-4.,8.,0.);line(8.,0.,4.,4.);line(-2.,7.,2.,-7.);}
        Glyph::Journal=>{outline(-6.,-7.,12.,14.);for y in [-3.,0.,3.]{line(-3.,y,3.,y);}}
        Glyph::Commands=>{outline(-8.,-6.,16.,12.);line(-5.,-3.,-2.,0.);line(-2.,0.,-5.,3.);line(0.,3.,5.,3.);}
        Glyph::Settings=>{p.circle_stroke(center,5.5,pen);p.circle_stroke(center,2.,pen);for n in 0..8{let d=egui::Vec2::angled(n as f32*std::f32::consts::FRAC_PI_4);p.line_segment([center+d*5.,center+d*8.],pen);}}
        Glyph::Bot=>{outline(-7.,-5.,14.,11.);line(0.,-5.,0.,-8.);for x in [-3.,3.]{p.circle_filled(at(x,0.),1.2,color);}}
    }
    if width>38.{
        p.text(at(11.,0.),egui::Align2::LEFT_CENTER,label,egui::FontId::proportional(if height<34.{14.}else{15.}),color);
    }
    r.on_hover_text(label).clicked()
}

// Public recipient approved by the owner. This local UI has no payment or network API.
const SUPPORT_PAYPAL: &str = "mortalmad92@gmail.com";

fn support_title(uk: bool) -> &'static str {
    if uk { "Добровільна підтримка" } else { "Voluntary Support" }
}

fn support_terms(uk: bool) -> &'static str {
    if uk {
        "Внески цілком добровільні, сума довільна. Автор і розробник може використовувати кошти на власний розсуд для розвитку проєкту, обладнання, інфраструктури, часу на розробку або особистих потреб.\n\nВнесок не є купівлею програми, послуг чи пріоритетного доступу, не надає права власності, прав інтелектуальної власності, токенів чи інвестиційного доходу. Це не благодійний збір і не обіцянка постачання продукту. Участь у спільноті та всі функції IDE не залежать від оплати."
    } else {
        "Contributions are entirely voluntary, in any amount. The author and developer may use the funds at their discretion for project development, equipment, infrastructure, development time or personal needs.\n\nA contribution is not a purchase of software, services or priority access and grants no ownership, intellectual property rights, tokens or investment returns. This is not a charitable fundraiser or a promise of delivery. Community participation and all IDE features are independent of payment."
    }
}

// Both the Help/About window and Settings use exactly the same recipient and terms.
fn support_content(ui: &mut egui::Ui, uk: bool) -> egui::Response {
    ui.heading(support_title(uk));
    ui.label(if uk { "Підтримайте автора BLACK CH·POK IDE за бажанням." }
        else { "Support the author of BLACK CH·POK IDE if you wish." });
    ui.separator();
    ui.label("PayPal");
    ui.label(egui::RichText::new(SUPPORT_PAYPAL).monospace().strong());
    let copy = ui.button(if uk { "Копіювати адресу PayPal" } else { "Copy PayPal address" });
    if copy.clicked() {
        ui.ctx().copy_text(SUPPORT_PAYPAL.to_owned());
    }
    ui.separator();
    ui.label(support_terms(uk));
    ui.weak(if uk { "Переказ здійснюється самостійно поза IDE. Дякуємо за підтримку!" }
        else { "Make any transfer independently outside the IDE. Thank you for your support!" });
    copy
}

// Read only explicit ChatStore.iter_markdown exports. This is presentation data,
// never a source of tool permissions, model instructions or authenticated roles.
struct ExportView {
    title:String,
    cards:Vec<super::ChatCard>,
    times:Vec<String>,
    query:String,
    only_code:bool,
    hits:Vec<usize>,
    page:usize,
    scroll_to_start:bool,
}

impl ExportView {
    const PAGE:usize=24;

    fn filter_messages(&mut self){
        let needle=self.query.trim().to_lowercase();
        self.hits.clear();
        for (i,card) in self.cards.iter().enumerate(){
            if self.only_code && !card.blocks.iter().any(|b|b.code){continue;}
            if needle.is_empty() || self.times[i].to_lowercase().contains(&needle)
                || card.blocks.iter().any(|b|b.body.to_lowercase().contains(&needle)
                    || b.language.to_lowercase().contains(&needle)){
                self.hits.push(i);
            }
        }
        self.page=0;
        self.scroll_to_start=true;
    }

    fn visible_indices(&self)->&[usize]{
        let start=(self.page*Self::PAGE).min(self.hits.len());
        &self.hits[start..(start+Self::PAGE).min(self.hits.len())]
    }

    fn navigation(&mut self,ui:&mut egui::Ui,uk:bool)->bool{
        let tr=|en,ua|if uk{ua}else{en};
        let mut close=false;
        ui.horizontal_wrapped(|ui|{
            let width=(ui.available_width()-276.).clamp(90.,340.);
            if ui.add(egui::TextEdit::singleline(&mut self.query).desired_width(width)
                .hint_text(tr("Find text or code…","Пошук тексту чи коду…"))).changed(){
                self.filter_messages();
            }
            if !self.query.is_empty() && ui.small_button("×").on_hover_text(tr("Clear search","Очистити пошук")).clicked(){
                self.query.clear();
                self.filter_messages();
            }
            if ui.selectable_label(self.only_code,"</>").on_hover_text(tr("Messages with code only","Лише повідомлення з кодом")).clicked(){
                self.only_code=!self.only_code;
                self.filter_messages();
            }
            let total=self.hits.len();
            let last=total.saturating_sub(1)/Self::PAGE;
            let old=self.page;
            let mut step=|ui:&mut egui::Ui,label:&str,hint:&str,target:usize|{
                if ui.add_enabled(target!=old,egui::Button::new(label)).on_hover_text(hint).clicked(){
                    self.page=target;
                    self.scroll_to_start=true;
                }
            };
            step(ui,"«",tr("First","На початок"),0);
            step(ui,"‹",tr("Previous","Назад"),old.saturating_sub(1));
            ui.label(format!("{}–{} / {}",(old*Self::PAGE+1).min(total),((old+1)*Self::PAGE).min(total),total));
            step(ui,"›",tr("Next","Далі"),(old+1).min(last));
            step(ui,"»",tr("Last","У кінець"),last);
            close=ui.small_button(tr("Close","Закрити")).on_hover_text(tr("Close exported conversation","Закрити експорт розмови")).clicked();
        });
        close
    }

    fn parse(text:&str)->Option<Self>{
        if text.len()>MAX_FILE{return None;}
        let normalized=text.replace("\r\n","\n");
        let (meta,rest)=normalized.split_once("- **Повідомлень:** ")?;
        let title=meta.lines().next()?.strip_prefix("# ")?.to_owned();
        let (count,body)=rest.split_once("\n\n")?;
        let count=count.parse::<usize>().ok()?;
        if count==0||count>512||title.len()>1024{return None;}
        let mut cards=Vec::new();
        let mut times=Vec::new();
        let mut remaining=body.strip_suffix("\n\n---\n")?;
        let mut blocks_total=0;
        loop{
            let (header,tail)=remaining.split_once("\n\n")?;
            let (name,time)=header.strip_prefix("**")?.split_once("** · ")?;
            let role=match name{"ВИ"=>1,"АГЕНТ"=>2,"ІНСТРУМЕНТ"=>3,"СИСТЕМА"=>4,_=>return None};
            if time.len()>32||!time.bytes().all(|b|b.is_ascii_digit()||b". :".contains(&b)){return None;}
            let mut fence=false;
            let mut blocks=Vec::new();
            let mut body=String::new();
            let mut language=String::new();
            let mut next=None;
            let mut lines=tail;
            while !lines.is_empty(){
                if !fence && lines.starts_with("---\n\n**") && tail[..tail.len()-lines.len()].ends_with("\n\n"){
                    next=Some(&lines[5..]);
                    break;
                }
                let end=lines.find('\n').map(|i|i+1).unwrap_or(lines.len());
                let line=&lines[..end];
                lines=&lines[end..];
                if let Some(tag)=line.trim_end().strip_prefix("```"){
                    if fence&&!tag.is_empty(){body.push_str(line);continue;}
                    if !body.is_empty(){
                        blocks.push(super::ChatBlock{code:fence,language:std::mem::take(&mut language),body:std::mem::take(&mut body)});
                        if blocks.len()>512{return None;}
                    }
                    if !fence{language=tag.chars().take(48).collect();}
                    fence=!fence;
                }else{body.push_str(line);}
            }
            if fence{return None;}
            if !body.trim().is_empty(){blocks.push(super::ChatBlock{code:false,language:String::new(),body:body.trim_end().into()});}
            blocks_total+=blocks.len();
            if blocks_total>1024||cards.len()>=count{return None;}
            cards.push(super::ChatCard{role,blocks});
            times.push(time.to_owned());
            if let Some(rest)=next{remaining=rest;}else{break;}
        }
        (cards.len()==count).then_some(Self{title,cards,times,query:String::new(),only_code:false,hits:(0..count).collect(),page:0,scroll_to_start:true})
    }
}

fn remembered_panel_width(previous:u16,measured:f32,user_resize:bool)->u16{
    if user_resize&&measured.is_finite(){measured.round().clamp(64.,8192.) as u16}else{previous}
}
#[cfg(test)]
#[test]
fn automatic_layout_clamps_do_not_overwrite_requested_panel_width(){
    assert_eq!(remembered_panel_width(330,180.,false),330);
    assert_eq!(remembered_panel_width(0,110.,false),0);
    assert_eq!(remembered_panel_width(330,280.,true),280);
    assert_eq!(remembered_panel_width(330,f32::NAN,true),330);
}
struct NativeApp {
    studio:studio::Studio,
    views:blackchpok_workbench_live_views::Live,
    workspace: Workspace,
    migration: super::migration_panel::Panel,
    chain: super::chain_panel::Panel,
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
    journal:std::collections::VecDeque<(&'static str,f64)>,show_journal:bool,agent_detail:Option<bool>,
    panel_widths:[u16;4], panel_sides:u8, layout_epoch:u32,
    composer_height:Option<f32>,
    exports:std::collections::BTreeMap<usize,ExportView>,
    archived:std::collections::BTreeSet<usize>, archive_view:bool,
    chats:bool, agent:bool, messages:Vec<String>, current_message:usize,
    filter:String, picker:Option<usize>, lookup:String,
    show_files:bool,
    editor:EditorPrefs,settings_open:bool,settings_page:usize,
    local:super::local_chat::Chat,
    models:ModelPanel,
    support_open: bool,
    show_code:bool,
    code:super::DeskState,
    reverse:bool,
    copy_name:Option<String>,
    started:std::time::Instant,
    job_start:Option<std::time::Instant>,
    elapsed:Option<std::time::Duration>,
    create_name: String,
    create_directory: bool,
    show_search: bool,
    project_query: String,
    navigate:Option<(PathBuf,usize,String)>,
    insensitive: bool,
    search_result: Option<(String, SearchResult)>,
    smoke: bool,
    maximize:u8,
    smoke_frames: usize,
    smoke_capture: Option<PathBuf>,
    smoke_requested: bool,
    smoke_ok: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl NativeApp {
    fn new(workspace: Workspace, ctx: &egui::Context, smoke: bool,
           smoke_ok: std::sync::Arc<std::sync::atomic::AtomicBool>) -> Self {
        let mut app = Self {
            studio:Default::default(),
            views:Default::default(),
            migration: super::migration_panel::Panel::new(&workspace.root),
            chain: Default::default(),
            workspace, folder: PathBuf::new(), entries: Vec::new(), limited: false,
            tabs: Tabs::default(), pending: None, status: String::new(),
            uk: !smoke && saved_ukrainian(), theme: "dark".into(),
            discard: None, show_diff: false,
            journal:Default::default(),show_journal:false,agent_detail:None,panel_widths:[0;4],panel_sides:0,layout_epoch:0,composer_height:None,exports:Default::default(),archived:Default::default(),archive_view:false,chats:true,agent:true,messages:vec![String::new()],current_message:0,
            filter:String::new(),picker:None,lookup:String::new(),
            editor:EditorPrefs::default(),settings_open:false,settings_page:0,
            local:Default::default(),
            models:ModelPanel::default(),
            support_open: false,
            show_files:true,show_code:false,code:super::DeskState::default(),reverse:false,
            copy_name:None,started:std::time::Instant::now(),job_start:None,elapsed:None,
            create_name: String::new(), create_directory: false, show_search: false,
            project_query: String::new(), navigate:None, insensitive: false, search_result: None,
            smoke, maximize:0, smoke_frames: 0, smoke_capture:None,smoke_requested:false,smoke_ok,
        };
        // Use the platform UI typeface when available, retaining egui glyph fallbacks.
        let candidates: &[&str] = if cfg!(windows) { &["C:/Windows/Fonts/segoeui.ttf","C:/Windows/Fonts/segoeuib.ttf"] }
            else if cfg!(target_os="macos"){ &["/System/Library/Fonts/Supplemental/Arial.ttf","/System/Library/Fonts/Supplemental/Arial Bold.ttf"] }
            else { &["/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf","/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"] };
        let mut fonts=egui::FontDefinitions::default();
        for (idx,path) in candidates.iter().enumerate(){
            if let Ok(data)=fs::read(path){
                let family=if idx==0{egui::FontFamily::Proportional}else{egui::FontFamily::Name("heading".into())};
                let key=format!("platform-ui-{idx}");
                fonts.font_data.insert(key.clone(),egui::FontData::from_owned(data).into());
                let mut names=fonts.families[&egui::FontFamily::Proportional].clone();
                names.insert(0,key);
                fonts.families.insert(family,names);
            }
        }
        let fallback=fonts.families[&egui::FontFamily::Proportional].clone();
        fonts.families.entry(egui::FontFamily::Name("heading".into())).or_insert(fallback);
        ctx.set_fonts(fonts);
        app.paint(ctx);
        if smoke {
            if let Some(path)=std::env::var_os("BLACKCHPOK_UI_SMOKE_CAPTURE"){
                app.smoke_capture=Some(PathBuf::from(path));
                app.uk=true;
                app.migration.seed_visual_smoke();
            }
            app.open(PathBuf::from("smoke.txt"), ctx);
        }
        else { app.start(ctx,|w|Ok(Reply::Startup(w.view_snapshot(Default::default(),blackchpok_workbench_live_views::Action::Recover),w.list(Path::new(""))))); }
        app
    }

    fn tr(&self, en: &'static str, uk: &'static str) -> &'static str {
        if self.uk { uk } else { en }
    }

    fn paint(&self, ctx: &egui::Context) {
        // Reuse the existing IDE palette; no second design system.
        super::DeskState { theme: self.theme.clone(), ..Default::default() }.paint_theme(ctx);
        ctx.style_mut(|style| {
            style.spacing.item_spacing=egui::vec2(7.,7.);
            style.spacing.button_padding=egui::vec2(10.,6.);
            style.spacing.interact_size.y=29.;
            for key in [egui::TextStyle::Body,egui::TextStyle::Button] {
                style.text_styles.get_mut(&key).unwrap().size=15.;
            }
            let v=&mut style.visuals;
            if self.theme=="dark" {
                v.override_text_color=None;
                v.widgets.inactive.fg_stroke.color=egui::Color32::from_rgb(229,233,240);
                v.panel_fill=egui::Color32::from_rgb(29,34,44);
                v.extreme_bg_color=egui::Color32::from_rgb(37,43,54);
                v.widgets.inactive.weak_bg_fill=egui::Color32::from_rgb(34,40,50);
                v.widgets.noninteractive.bg_stroke.color=egui::Color32::from_rgb(51,61,75);
                v.selection.bg_fill=egui::Color32::from_rgb(43,69,62);
            }
        });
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
        self.job_start=Some(std::time::Instant::now());
        self.status.clear();
        std::thread::spawn(move || {
            let _ = tx.send(job(workspace));
            ctx.request_repaint();
        });
    }

    fn list(&mut self, folder: PathBuf, ctx: &egui::Context) {
        self.start(ctx, move |w| Ok(Reply::List(folder.clone(), w.list(&folder)?)));
    }

    fn show_export(&mut self, view:Option<ExportView>){
        if self.exports.len()>=16 {
            self.status=self.tr("Close an export first","Спочатку закрийте один з експортів").into();
            return;
        }
        let Some(view)=view else {
            self.status=self.tr("Unsupported chat export","Непідтримуваний формат експорту чату").into();
            return;
        };
        if self.local.cards.contains_key(&self.current_message) || !self.messages[self.current_message].is_empty() || self.archived.contains(&self.current_message)
            || self.exports.contains_key(&self.current_message) {
            self.current_message=self.messages.len();
            self.messages.push(String::new());
        }
        self.exports.insert(self.current_message,view);
        self.chats=true;
        self.show_files=true;
        self.agent=true;
        self.archive_view=false;
        self.filter.clear();
        self.status=self.tr("Read-only export snapshot","Копія експорту для перегляду").into();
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

    fn layout(&self)->Layout{
        let mut visible=0;
        for (i,show) in [self.show_files,self.agent,self.show_search,self.show_code,self.chats,self.show_diff].into_iter().enumerate(){
            if show{visible|=1<<i;}
        }
        Layout{visible,sides:self.panel_sides^if self.reverse{15}else{0},
            widths:self.panel_widths,composer:self.composer_height.map_or(0,|v|v.round().clamp(56.,8192.) as u16)}
    }

    fn apply_layout(&mut self,layout:Layout){
        self.layout_epoch=self.layout_epoch.wrapping_add(1);
        self.reverse=false;
        self.panel_sides=layout.sides;
        self.panel_widths=layout.widths;
        self.composer_height=(layout.composer>0).then_some(layout.composer as f32);
        self.show_files=layout.visible&1!=0;
        self.agent=layout.visible&2!=0;
        self.show_search=layout.visible&4!=0;
        self.show_code=layout.visible&8!=0;
        self.chats=layout.visible&16!=0;
        self.show_diff=layout.visible&32!=0;
    }

    fn save_session(&mut self, ctx: &egui::Context) {
        if self.dirty() { return; }
        let session = Session { layout:self.layout(),editor:self.editor,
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
        self.elapsed=self.job_start.take().map(|t|t.elapsed());
        let operation=match &result{
            Ok(Reply::Development(..))=>self.tr("IDE development","Розробка IDE"),
            Ok(Reply::Views(Err(_)))=>self.tr("View update rejected","Оновлення вигляду відхилено"),
            Ok(Reply::Views(Ok(_)))=>self.tr("View settings","Параметри вигляду"),
            Ok(Reply::Startup(..))|Ok(Reply::List(..))=>self.tr("Read folder","Читання теки"),
            Ok(Reply::Models(Err(_),_)|Reply::Metadata(_,Err(_)))=>self.tr("Model inspection failed","Помилка перевірки моделі"),
            Ok(Reply::Models(..))=>self.tr("Local models","Локальні моделі"),
            Ok(Reply::Metadata(..))=>self.tr("Read GGUF metadata","Читання метаданих GGUF"),
            Ok(Reply::Export(_))=>self.tr("Read chat export","Читання експорту чату"),
            Ok(Reply::Open(..))=>self.tr("Open file","Відкриття файлу"),
            Ok(Reply::Copy(..))=>self.tr("Save as","Збереження копії"),
            Ok(Reply::Save(..))=>self.tr("Save file","Збереження файлу"),
            Ok(Reply::Created(..))=>self.tr("Create","Створення"),
            Ok(Reply::Search(..))=>self.tr("Project search","Пошук у проєкті"),
            Ok(Reply::SessionSaved)=>self.tr("Save session","Збереження сеансу"),
            Ok(Reply::Restored(..))=>self.tr("Restore session","Відновлення сеансу"),
            Err(_)=>self.tr("Operation failed","Помилка операції"),
        };
        if let Some(t)=self.elapsed{
            if self.journal.len()>=128{self.journal.pop_front();}
            self.journal.push_back((operation,t.as_secs_f64()*1000.));
        }
        match result {
            Ok(Reply::Development(grant,value))=>{if grant.current(){self.studio.receive(&grant,value);}},
            Ok(Reply::Startup(views,listing))=>{
                self.views.accept(ctx,views,self.elapsed);
                if let Ok(list)=listing{self.entries=list.entries;self.limited=list.limited;}
                else{self.status=self.tr("Cannot list workspace","Не вдалося прочитати робочу область").into();}
            }
            Ok(Reply::Views(result))=>self.views.accept(ctx,result,self.elapsed),
            Ok(Reply::List(folder, listing)) => {
                self.folder = folder;
                self.entries = listing.entries;
                self.limited = listing.limited;
            }
            Ok(Reply::Models(Ok(list),hardware))=>{
                self.models.hardware=Some(hardware);
                self.models.limited=list.limited;
                self.models.files=list.entries.into_iter().map(|f|f.path).collect();
            }
            Ok(Reply::Metadata(path,Ok(meta)))=>self.models.selection=Some((path,meta)),
            Ok(Reply::Models(Err(_),hardware))=>{self.models.hardware=Some(hardware);self.models.failed=true;}
            Ok(Reply::Metadata(_,Err(_)))=>self.models.failed=true,
            Ok(Reply::Export(view))=>self.show_export(view),
            Ok(Reply::Open(buffer)) => self.tabs.insert(buffer),
            Ok(Reply::Copy(buffer))=>{
                let index=self.tabs.active;
                self.tabs.items[index]=Tab::new(buffer);
                self.copy_name=None;
                self.search_result=None;
                self.list(self.folder.clone(),ctx);
                self.status=self.tr("Copy saved and verified","Копію збережено й перевірено").into();
            }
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
                self.editor=session.editor;
                self.apply_layout(session.layout);
                self.paint(ctx);
                self.status = format!("{}: {} · {}: {missing}",
                    self.tr("Restored tabs", "Відновлені вкладки"), self.tabs.items.len(),
                    self.tr("Unavailable", "Недоступні"));
            }
            Err(error) => self.status = format!("{}: {error}", self.tr("Operation refused", "Операцію відхилено")),
        }
    }

    fn refresh_models(&mut self,ctx:&egui::Context){
        self.models.open=true;
        self.models.files.clear();
        self.models.limited=false;
        self.models.selection=None;
        self.models.failed=false;
        self.models.hardware=None;
        self.start(ctx,|w|Ok(Reply::Models(w.model_list(),HardwareSnapshot::detect())));
    }

    fn model_window(&mut self,ctx:&egui::Context){
        use crate::context_policy::{estimate_kv,KvFormat};
        let uk=self.uk;
        let tr=|en:&'static str,ua:&'static str|if uk{ua}else{en};
        let busy=self.pending.is_some();
        let mut open=true;
        let mut refresh=false;
        let mut selected=None;
        let mut load=None;
        let mut migration_load=false;
        let mut benchmark=None;
        let panel=&mut self.models;
        egui::Window::new(tr("BlackChpok Models · GGUF","BlackChpok Models · GGUF"))
            .id(egui::Id::new("local-models")).open(&mut open).default_width(560.).vscroll(true).show(ctx,|ui|{
            ui.horizontal(|ui|{
                ui.strong("models/");
                refresh=ui.add_enabled(!busy,egui::Button::new(tr("Refresh","Оновити"))).clicked();
                if busy{ui.spinner();}
            });
            ui.weak(tr("Inspect models without loading weights; load and benchmark are explicit actions.","Перевірка моделей без завантаження ваг; запуск і тестування — окремі дії."));
            if let Some(h)=&panel.hardware{
                ui.collapsing(tr("Adaptive AI · Hardware","Adaptive AI · Обладнання"),|ui|{
                    let unknown=tr("Unknown","Невідомо");
                    ui.label(format!("{} / {} · {}: {}",h.cpu.os,h.cpu.arch,tr("CPU threads","Потоки CPU"),h.cpu.threads.map(|v|v.to_string()).unwrap_or_else(||unknown.into())));
                    let simd=[("AVX2",h.cpu.avx2),("AVX-512F",h.cpu.avx512f),("NEON",h.cpu.neon)].into_iter().filter_map(|(n,on)|on.then_some(n)).collect::<Vec<_>>().join(" · ");
                    ui.label(if simd.is_empty(){tr("No listed optional SIMD detected","Перелічені додаткові SIMD не виявлено").to_owned()}else{simd});
                    ui.label(format!("RAM · {}: {} · {}: {}",tr("Total","Всього"),observed_mib(h.ram.total_bytes,unknown),tr("Available","Доступно"),observed_mib(h.ram.available_bytes,unknown)));
                    match &h.gpus{
                        None=>{ui.label(tr("GPU inventory unavailable","Перелік GPU недоступний"));}
                        Some(gpus)=>{
                            ui.label(format!("{}: {}",tr("Observed GPU adapters","Виявлено GPU"),gpus.len()));
                            for g in gpus{
                                let vendor=match g.vendor_id{0x10de=>"NVIDIA",0x1002=>"AMD",0x8086=>"Intel",_=>tr("Other","Інший")};
                                ui.label(format!("{vendor} {:04x}:{:04x} · VRAM {} · {} {}",g.vendor_id,g.device_id,observed_mib(g.dedicated_bytes,unknown),tr("Unused","Незайнято"),observed_mib(g.unused_device_bytes,unknown)));
                            }
                        }
                    }
                    ui.weak(tr("Snapshot, not a model allocation budget or backend capability test. Refresh to update.","Знімок стану, не бюджет моделі й не тест підтримки рушія. Оновіть для свіжих даних."));
                });
            }
            if panel.failed{
                ui.colored_label(ui.visuals().error_fg_color,tr("Cannot read models/ or the selected GGUF header.","Не вдалося прочитати models/ або заголовок GGUF."));
            }else if panel.files.is_empty() && !busy{
                ui.label(tr("No GGUF files in models/","У models/ немає файлів GGUF"));
            }
            if panel.limited{ui.label(tr("Directory listing truncated","Список файлів обмежено"));}
            egui::ScrollArea::vertical().max_height(145.).id_salt("gguf-files").show(ui,|ui|{
                ui.add_enabled_ui(!busy,|ui|{
                    for path in &panel.files{
                        let active=panel.selection.as_ref().is_some_and(|(p,_)|p==path);
                        if ui.selectable_label(active,path.file_name().unwrap_or_default().to_string_lossy()).clicked(){
                            selected=Some(path.clone());
                        }
                    }
                });
            });
            if self.local.active(){
                ui.horizontal_wrapped(|ui|{
                    ui.label(&self.local.name);
                    if self.local.benchmarking {
                        use crate::local_chat::BenchmarkPhase;
                        ui.spinner();
                        ui.label(match self.local.benchmark_phase{
                            Some(BenchmarkPhase::Baseline)=>tr("Testing F16 baseline","Тест базового F16"),
                            Some(BenchmarkPhase::Candidate{..})=>tr("Testing candidate","Тест кандидата"),
                            Some(BenchmarkPhase::Recheck)=>tr("Rechecking F16 baseline","Повторний тест базового F16"),
                            Some(BenchmarkPhase::Confirming)=>tr("Confirming candidate after restart","Перевірка кандидата після перезапуску"),
                            _=>tr("Inspecting runtime and model","Перевірка рушія та моделі"),
                        });
                        if let Some(BenchmarkPhase::Candidate{index,total})=self.local.benchmark_phase{ui.weak(format!("{index}/{total}"));}
                        if let Some(s)=self.local.since{ui.weak(format!("{:.1} s",s.elapsed().as_secs_f64()));}
                    }
                    if let Some(n)=self.local.runtime_context{ui.label(format!("{}: {n}",tr("Runtime context","Контекст рушія")));}
                    if ui.add_enabled(!self.migration.reserves_model(),egui::Button::new(if self.local.benchmarking{tr("Cancel benchmark","Скасувати тест")}else{tr("Unload model","Вивантажити модель")})).clicked(){self.local.stop();}
                });
            }
            let Some((path,report))=&panel.selection else{return};
            if !self.local.active() && !self.migration.reserves_model() && matches!(report,ModelReport::Layout(_)){
                ui.weak(tr("Local llama-server · 4096 tokens · 1 slot · estimates below do not change launch settings","Локальний llama-server · 4096 токенів · 1 слот · оцінки нижче не змінюють запуск"));
                let load_button=ui.add_enabled(!busy,egui::Button::new(tr("Load for local chat","Завантажити для чату")));
                #[cfg(test)] ctx.data_mut(|d|d.insert_temp(egui::Id::new("model-load"),load_button.rect));
                if load_button.clicked(){
                    load=Some(path.clone());
                }
                if ui.add_enabled(!busy&&report.metadata().context_length.is_some_and(|n|n>=16384),
                    egui::Button::new(tr("Load for migration · 16K context","Завантажити для міграції · контекст 16K"))).clicked(){
                    load=Some(path.clone());migration_load=true;
                }
            }
            if let Some(r)=&self.local.benchmark_result{
                use blackchpok_point_edit::native_local_model::ProfileDecision;
                ui.label(format!("{} · {}: {} · F16: {:?} / {:?} ms",self.local.name,tr("Test context","Тестовий контекст"),r.context,r.baseline_ms,r.repeat_ms));
                ui.label(format!("{}: {} · {}: {}",tr("Tested","Перевірено"),r.rows.len(),tr("Rejected before launch","Відхилено до запуску"),r.rejected));
                ui.label(format!("{}: {}/{} · {}/{}",tr("Baseline Rust smoke checks","Базові перевірки Rust"),r.baseline_quality.passed,r.baseline_quality.total,r.repeat_quality.passed,r.repeat_quality.total));
                ui.label(if r.winner.is_some(){tr("Candidate confirmed after restart and smoke checks; not activated","Кандидата підтверджено після перезапуску й базових перевірок; не активовано")}else{tr("No repeatable winner; retain existing profile","Стабільного переможця немає; зберегти наявний профіль")});
                ui.collapsing(tr("Profile results","Результати профілів"),|ui|{
                    for (i,row) in r.rows.iter().enumerate(){
                        let outcome=match row.decision{
                            ProfileDecision::RecommendCandidate=>tr("Improved","Покращення"),
                            ProfileDecision::KeepBaseline=>tr("Keep baseline","Зберегти базовий"),
                            ProfileDecision::Incomparable=>tr("Inconclusive","Непорівнюваний"),
                        };
                        let marker=if r.winner==Some(i){"★ "}else{""};
                        ui.label(format!("{marker}{:?} · {:?} · FA={} · N-gram={} · {:?} ms · {outcome}",
                            row.request.cache,row.request.loading,row.request.flash_attention,row.request.ngram,row.median_ms));
                        ui.weak(format!("{}: {}/{} · {}: {:?} ms",tr("Rust smoke checks","Перевірки Rust"),row.quality.passed,row.quality.total,tr("Restart median","Медіана після перезапуску"),row.confirmation_ms));
                    }
                });
            }
            if let Some(e)=self.local.error{ui.label(format!("{}: {e:?}",tr("Local runtime","Локальний рушій")));}
            if !self.local.active() && !self.migration.running() && matches!(report,ModelReport::Layout(_)){
                ui.weak(tr("Optional F16 vs Q8 + Flash test uses the context and KV budget below, one slot. Stop other model workloads first; reserve weights and buffers separately. No automatic activation.",
                    "Тест F16 проти Q8 + Flash використовує контекст і бюджет KV нижче, один слот. Зупиніть інші моделі; окремо зарезервуйте ваги й буфери. Без автоматичної активації."));
                ui.checkbox(&mut panel.extended_profiles,tr("Extended experimental profiles (Q4, mmap, lazy, N-gram)","Розширені експериментальні профілі (Q4, mmap, lazy, N-gram)"));
                if panel.extended_profiles{ui.weak(tr("Tests every eligible distinct combination sequentially; a failed runtime test stops the comparison.","Послідовно тестує всі придатні різні комбінації; помилка рушія зупиняє порівняння."));}
                let valid_context=panel.tokens>=256&&report.metadata().context_length.is_some_and(|n|panel.tokens<=n);
                if ui.add_enabled(!busy&&panel.budget_mib>0&&panel.slots==1&&valid_context,egui::Button::new(tr("Compare local profiles","Порівняти локальні профілі"))).clicked(){
                    benchmark=Some((path.clone(),u64::from(panel.budget_mib)*1048576,panel.tokens,panel.extended_profiles));
                }
            }
            let m=report.metadata();
            ui.separator();
            ui.heading(format!("{}   ·   GGUF v{}   ·   {:.2} GiB",m.architecture,m.version,m.file_bytes as f64/1073741824.));
            match report{
                ModelReport::Layout(layout)=>{
                    ui.collapsing(format!("{} · {:.2} MiB",tr("Tensor payload","Дані тензорів"),layout.tensor_data_bytes as f64/1048576.),|ui|{
                        ui.label(format!("{} · {} B",tr("Data offset","Початок даних"),layout.data_start));
                        ui.label(format!("{} · {} B",tr("Span including gaps","Обсяг з проміжками"),layout.data_span_bytes));
                        for (kind,count) in &layout.storage_type_counts{
                            ui.monospace(format!("GGML #{kind}  ×  {count}"));
                        }
                    });
                }
                ModelReport::Header(_)=>{
                    ui.colored_label(ui.visuals().warn_fg_color,tr("Tensor directory unverified. Header only.","Каталог тензорів не підтверджено. Лише заголовок."));
                }
            }
            egui::Grid::new("gguf-geometry").striped(true).show(ui,|ui|{
                for (name,value) in [
                    (tr("Tensors","Тензори"),Some(m.tensor_count)),
                    (tr("Layers","Шари"),m.layers.map(u64::from)),
                    (tr("Model context","Контекст моделі"),m.context_length.map(u64::from)),
                    (tr("Attention heads","Голови уваги"),m.heads.map(u64::from)),
                    (tr("KV heads","Голови KV"),m.kv_heads.map(u64::from)),
                    (tr("GGUF parts","Частини GGUF"),m.split_count.map(u64::from))]{
                    if let Some(v)=value{ui.label(name);ui.monospace(v.to_string());ui.end_row();}
                }
            });
            ui.separator();
            ui.strong(tr("KV cache estimate","Оцінка KV-кешу"));
            ui.horizontal_wrapped(|ui|{
                ui.label(tr("Tokens per slot","Токенів на слот"));
                ui.add(egui::DragValue::new(&mut panel.tokens).range(1..=u32::MAX));
                ui.label(tr("Slots","Слоти"));
                ui.add(egui::DragValue::new(&mut panel.slots).range(1..=u32::MAX));
            });
            if m.context_length.is_some_and(|limit|panel.tokens>limit){
                ui.colored_label(ui.visuals().warn_fg_color,tr("Above model context","Перевищено контекст моделі"));
            }
            ui.horizontal_wrapped(|ui|{
                ui.label(tr("KV budget in MiB (0 = unset)","Бюджет KV у MiB (0 = не задано)"));
                ui.add(egui::DragValue::new(&mut panel.budget_mib));
            });
            ui.weak(tr("Payload only. Excludes weights, buffers and overhead. Formats are estimates, not runtime support.","Лише дані кешу без ваг, буферів і накладних витрат. Підтримка форматів не перевірена."));
            let Some(shape)=m.uniform_kv_shape(panel.slots) else{
                ui.label(tr("No uniform KV estimate for this architecture.","Для цієї архітектури немає оцінки однорідного KV."));return;
            };
            egui::Grid::new("kv-formats").striped(true).show(ui,|ui|{
                for (name,format) in [("F16",KvFormat::F16),("Q8_0",KvFormat::Q8_0),("Q4_0",KvFormat::Q4_0)]{
                    ui.strong(name);
                    if let Some(kv)=estimate_kv(shape,format,format,panel.tokens,u64::from(panel.budget_mib)*1048576){
                        ui.monospace(format!("{:.2} MiB",kv.payload_bytes as f64/1048576.));
                        if panel.budget_mib>0{
                            ui.label(if kv.fits_payload_budget{tr("Within budget","У межах бюджету")}else{tr("Over budget","Понад бюджет")});
                        }
                    }else{ui.label(tr("Unavailable","Недоступно"));}
                    ui.end_row();
                }
            });
        });
        self.models.open=open;
        if let Some(path)=load{
            if let Ok(full)=self.workspace.checked(&path){
                if migration_load{self.local.load_for_migration(full,ctx.clone());self.migration.open=true;}
                else{self.local.load(full,ctx.clone());}
                self.models.open=false;
                self.agent=true;
                if self.exports.contains_key(&self.current_message){
                    self.current_message=self.messages.len();self.messages.push(String::new());
                }
            }else{self.models.failed=true;}
        }else if let Some((path,budget,context,extended))=benchmark{
            if let Ok(full)=self.workspace.checked(&path){self.local.benchmark(full,budget,context,extended,ctx.clone());}
            else{self.models.failed=true;}
        }else if refresh{self.refresh_models(ctx);}
        else if let Some(path)=selected{
            self.models.failed=false;
            self.models.selection=None;
            self.start(ctx,move|w|Ok(Reply::Metadata(path.clone(),w.inspect_model(&path))));
        }
    }

    fn draw(&mut self, ctx: &egui::Context) {
        if self.maximize>0{
            self.maximize-=1;
            if self.maximize==0 {ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));}
            else{ctx.request_repaint();}
        }
        self.poll(ctx);
        self.studio.expire(&mut self.local);
        self.migration.poll(ctx);
        self.local.reserve_migration(self.migration.reserves_model());
        self.local.poll(ctx,&mut self.messages);
        self.migration.sync_runtime(self.local.migration_session());
        if !self.smoke { self.chain.poll(ctx); }
        if self.pending.is_none(){
            if let Some((path,line,q))=self.navigate.take(){
                if let Some(tab)=self.tabs.current_mut().filter(|t|t.buffer.path==path){
                    if !tab.line_target(line,Some(&q)){self.status=self.tr("Line unavailable","Рядок недоступний").into();}
                }
            }
        }
        let uk = self.uk;
        let tr = |en: &'static str, ua: &'static str| if uk { ua } else { en };
        let busy = self.pending.is_some();
        self.code.uk=uk;
        if self.migration.running() && ctx.input(|i|i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.migration.open = true;
        }
        if !self.migration.running() && ctx.input(|i|i.viewport().close_requested()){
            if let Some(copy)=self.code.snippet.as_mut(){
                if copy.original!=copy.draft{
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    copy.confirm=true;
                }
            }
        }
        let changed_copy=self.code.snippet.as_ref().is_some_and(|t|t.original!=t.draft);
        let dirty = self.dirty();
        let active_dirty = self.tabs.current().is_some_and(Tab::dirty);
        let locked = busy || self.discard.is_some();
        if !self.migration.running() && ctx.input(|i| i.viewport().close_requested()) && !changed_copy && (busy || dirty || self.studio.dirty() || !self.local.cards.is_empty() || self.messages.iter().any(|m|!m.is_empty())) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if !busy { self.discard = Some(Discard::Exit); }
        }
        let mut save = !self.studio.open && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S));
        let mut refresh = false;
        let mut save_session = false;
        let mut restore_session = false;
        use egui::{Color32,RichText};
        let accent=if self.theme=="light"{Color32::from_rgb(180,83,43)}else{Color32::from_rgb(101,231,172)};
        let canvas=match self.theme.as_str(){"light"=>Color32::from_rgb(251,250,247),"black"=>Color32::BLACK,_=>Color32::from_rgb(20,24,32)};
        let project=self.workspace.root.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if ctx.input_mut(|i|i.consume_key(egui::Modifiers::COMMAND,egui::Key::B)){self.show_files=!self.show_files;}
        if ctx.input_mut(|i|i.consume_key(egui::Modifiers::COMMAND|egui::Modifiers::SHIFT,egui::Key::F)){self.show_search=!self.show_search;}
        let wide=ctx.content_rect().width()>=1100.;
        let mut chain_in_header=false;
        let panoramic=ctx.content_rect().width()>=2050.;
        let fullscreen=ctx.input(|i|i.viewport().fullscreen.unwrap_or(false));
        if ctx.input_mut(|i|i.consume_key(egui::Modifiers::NONE,egui::Key::F11)){
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fullscreen));
        }
        egui::TopBottomPanel::top("native-workspace-header").frame(egui::Frame::side_top_panel(&ctx.style()).inner_margin(9)).show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                let phase=(self.started.elapsed().as_secs_f32()/0.48).min(1.);
                if phase<1.{ctx.request_repaint();}
                ui.visuals_mut().button_frame=false;ui.spacing_mut().item_spacing.x=if ctx.content_rect().width()>1600.{15.}else{7.};ui.set_min_height(34.);
                super::emblem(ui,34.,phase);
                ui.label(RichText::new("BLACKCHPOK").family(egui::FontFamily::Name("heading".into())).size(16.));
                ui.colored_label(accent,"IDE");
                ui.add(egui::Label::new(&project).truncate().sense(egui::Sense::hover())).on_hover_text(self.workspace.root.display().to_string());
                ui.menu_button(tr("File","Файл"),|ui|{
                    let before=(save,save_session,restore_session,self.copy_name.is_some(),self.discard.is_some());
                save |= ui.add_enabled(active_dirty && !locked, egui::Button::new(tr("Save", "Зберегти"))).clicked();
                if ui.add_enabled(active_dirty && !locked, egui::Button::new(tr("Discard changes", "Відкинути зміни"))).clicked() {
                    self.discard = Some(Discard::Current);
                }
                if ui.add_enabled(!locked && self.tabs.current().is_some(),egui::Button::new(tr("Save as…","Зберегти як…"))).clicked(){
                    self.copy_name=Some(String::new());
                }
                save_session = ui.add_enabled(!dirty && !locked, egui::Button::new(tr("Save session", "Зберегти сеанс"))).clicked();
                restore_session = ui.add_enabled(!dirty && !locked, egui::Button::new(tr("Restore session", "Відновити сеанс"))).clicked();
                    if before!=(save,save_session,restore_session,self.copy_name.is_some(),self.discard.is_some()){ui.close();}
                });
                ui.menu_button(tr("Edit","Правка"),|ui|{
                    if let Some(t)=self.tabs.current_mut(){
                        for (redo,name) in [(false,tr("Undo","Скасувати")),(true,tr("Redo","Повторити"))]{
                            if ui.add_enabled(!locked,egui::Button::new(name)).clicked(){t.history(ctx,redo);ui.close();}
                        }
                    }
                    if ui.button(tr("Project search","Пошук у проєкті")).clicked(){self.show_search=true;ui.close();}
                });
                ui.menu_button(tr("View","Вигляд"),|ui|{
                    if ui.button(tr("Live appearance…","Вигляд наживо…")).clicked(){self.settings_page=3;self.settings_open=true;ui.close();}
                    if ui.button(tr("Settings…","Налаштування…")).clicked(){self.settings_open=true;ui.close();}
                    ui.checkbox(&mut self.show_files,tr("Files","Файли"));
                    ui.checkbox(&mut self.show_code,tr("Code cards","Блоки коду"));
                    ui.checkbox(&mut self.reverse,tr("Swap panel sides","Поміняти панелі місцями"));
                    if ui.button(tr("Reset layout","Скинути розкладку")).clicked(){
                        self.apply_layout(Layout::default());ui.close();
                    }
                });
                ui.menu_button(tr("Mode","Режим"),|ui|{
                    if ui.button(tr("Code","Код")).clicked(){self.show_files=true;self.agent=false;self.chats=false;self.show_code=false;self.show_search=false;ui.close();}
                    if ui.button(tr("Focus","Фокус")).clicked(){self.agent=false;self.show_files=false;self.show_code=false;self.show_search=false;ui.close();}
                });
                ui.menu_button(tr("Agent","Агент"),|ui|{
                    if ui.button(tr("Open chat export…","Відкрити експорт чату…")).clicked(){self.picker=Some(3);self.lookup.clear();ui.close();}
                    if ui.add_enabled(self.tabs.current().is_some()&&!locked,egui::Button::new(tr("View open chat export (.md)","Переглянути відкритий експорт чату (.md)"))).clicked(){
                        let source=self.tabs.current().unwrap().draft.clone();
                        self.start(ctx,move |_|Ok(Reply::Export(ExportView::parse(&source))));
                        ui.close();
                    }
                    ui.checkbox(&mut self.agent,tr("Agent panel","Панель агента"));
                    if ui.button(tr("Chats","Чати")).clicked(){self.archive_view=false;self.chats=true;self.show_files=true;self.agent=true;ui.close();}
                    if ui.button(tr("Archive","Архів")).clicked(){self.archive_view=true;self.chats=true;self.show_files=true;ui.close();}
                    ui.checkbox(&mut self.show_journal,tr("Workspace journal","Журнал робочої області"));
                });
                ui.menu_button(tr("Tools","Інструменти"),|ui|{
                    if ui.button(tr("IDE modules","Модулі IDE")).clicked(){self.studio.open=true;ui.close();}
                    if ui.button(tr("Autonomous mode / Rust migration","Автономний режим / міграція на Rust")).clicked(){self.migration.open=true;ui.close();}
                    ui.checkbox(&mut self.show_search,tr("Project search","Пошук у проєкті"));
                    ui.checkbox(&mut self.show_diff,tr("Changes","Зміни"));
                    ui.checkbox(&mut self.show_code,tr("Code cards","Блоки коду"));
                });
                ui.menu_button("CHPOK",|ui|{
                    if ui.button(tr("Account cabinet…","Кабінет користувача…")).clicked(){self.chain.open=true;ui.close();}
                    if ui.button(tr("Local chain status…","Стан локального блокчейну…")).clicked(){self.chain.open=true;ui.close();}
                });
                ui.menu_button(tr("Model","Модель"),|ui|{
                    if ui.add_enabled(!busy,egui::Button::new(tr("BlackChpok Models · GGUF","BlackChpok Models · GGUF"))).clicked(){
                        self.refresh_models(ctx);
                        ui.close();
                    }
                });
                ui.menu_button(tr("Help","Довідка"),|ui|{
                    if ui.button(tr("Support Development","Підтримати розробку")).clicked() {
                        self.support_open = true;
                        ui.close();
                    }
                    ui.menu_button(tr("About","Про програму"), |ui| {
                        ui.label("BLACK CH·POK IDE");
                        if ui.button(tr("Donate","Добровільний внесок")).clicked() {
                            self.support_open = true;
                            ui.close();
                        }
                    });
                    ui.separator();
                    ui.label(tr("Keyboard shortcuts","Гарячі клавіші"));
                    for (key,label) in [("B",tr("Files","Файли")),("F",tr("Find","Знайти")),("G",tr("Go to line","Рядок")),("S",tr("Save","Зберегти"))]{
                        ui.label(format!("{}+{key}    {label}",if cfg!(target_os="macos"){"Cmd"}else{"Ctrl"}));
                    }
                });
                if active_dirty {
                    save |= ui.add_enabled(!locked,egui::Button::new(RichText::new(tr("Save","Зберегти")).color(Color32::BLACK)).fill(accent)).clicked();
                }
                if busy {ui.spinner();}
                if panoramic && ui.available_size_before_wrap().x>1150.{
                    ui.add_space((ui.available_size_before_wrap().x-1040.).max(0.));
                    self.chain.badge(ui,uk);
                    chain_in_header=true;
                    if action(ui,Glyph::Wallet,tr("Wallet","Гаманець"),116.,32.,self.chain.open,accent){self.chain.open=true;}
                }
                if ui.available_size_before_wrap().x>590.{
                    ui.add_space((ui.available_size_before_wrap().x-535.).max(0.));
                    if action(ui,Glyph::Commands,tr("Commands","Команди"),108.,32.,false,accent){self.picker=Some(2);self.lookup.clear();}
                    if action(ui,Glyph::Settings,tr("Settings","Налаштування"),32.,32.,self.settings_open,accent){self.settings_open=!self.settings_open;}
                    ui.separator();
                }
                if super::language_button(ui, "en", "English", !uk).clicked() { self.uk = false; }
                if super::language_button(ui, "uk", "Українська", uk).clicked() { self.uk = true; }
                let old = self.theme.clone();
                egui::ComboBox::from_id_salt("native-workspace-theme")
                    .selected_text(match self.theme.as_str(){"black"=>tr("Black","Чорна"),"light"=>tr("Light","Світла"),_=>tr("Dark","Темна")}).show_ui(ui, |ui| {
                        for (key, label) in [("dark",tr("Dark","Темна")),
                                             ("light",tr("Light","Світла")),
                                             ("black",tr("Black","Чорна"))] {
                            ui.selectable_value(&mut self.theme, key.into(), label);
                        }
                    });
                if old != self.theme { self.paint(ctx); }
            });
        });
        egui::TopBottomPanel::top("workspace-tools").show(ctx,|ui|{
            ui.horizontal_wrapped(|ui|{
                ui.visuals_mut().button_frame=false;ui.set_min_height(41.);ui.spacing_mut().button_padding=egui::vec2(7.,4.);
                if ui.button(if self.show_files{"«"}else{"»"}).on_hover_text(tr("Toggle files","Показати або сховати файли")).clicked(){self.show_files=!self.show_files;}
                if action(ui,Glyph::Refresh,tr("Refresh files","Оновити файли"),30.,34.,false,accent)&&!locked{refresh=true;}
                if ui.button("A−").clicked(){ctx.set_zoom_factor((ctx.zoom_factor()-0.1).max(0.7));}
                if ui.button("A+").clicked(){ctx.set_zoom_factor((ctx.zoom_factor()+0.1).min(2.));}
                if ui.button(format!("{:.0}%",ctx.zoom_factor()*100.)).clicked(){ctx.set_zoom_factor(1.);}
                ui.separator();
                if action(ui,Glyph::Expand,tr("Full screen · F11","На весь екран · F11"),30.,34.,fullscreen,accent){ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fullscreen));}
                if action(ui,Glyph::Code,tr("Code","Код"),74.,36.,false,accent){self.studio.open=false;self.show_files=true;self.chats=false;self.agent=false;self.show_search=false;}
                if action(ui,Glyph::Bot,tr("AI agent","AI агент"),104.,36.,false,accent){self.agent=!self.agent;}
                if action(ui,Glyph::Chats,tr("Chat","Чат"),76.,36.,false,accent){self.agent=true;self.chats=true;self.show_files=true;}
                if action(ui,Glyph::Layers,tr("Models","Моделі"),104.,36.,self.models.open,accent)&&!locked{self.refresh_models(ctx);}
                if action(ui,Glyph::Search,tr("Search","Пошук"),96.,36.,self.show_search,accent){self.show_search=!self.show_search;}
                if action(ui,Glyph::Changes,tr("Changes","Зміни"),94.,36.,self.show_diff,accent){self.show_diff=!self.show_diff;}
                if action(ui,Glyph::Commands,tr("Commands","Команди"),118.,36.,false,accent){self.picker=Some(2);self.lookup.clear();}
                if action(ui,Glyph::Modules,tr("Modules","Модулі"),108.,36.,self.studio.open,accent){self.studio.open=!self.studio.open;}
                if ui.available_size_before_wrap().x>180.{ui.add_space(ui.available_size_before_wrap().x-140.);}
                if super::panel_icon(ui,3,tr("Agent","Агент"),self.agent,accent){self.agent=!self.agent;}
                if super::panel_icon(ui,1,tr("Files","Файли"),self.show_files&&!self.chats,accent){self.show_files=self.chats||!self.show_files;self.chats=false;}
                if super::panel_icon(ui,5,tr("Code cards","Блоки коду"),self.show_code,accent){self.show_code=!self.show_code;}
            });
        });
        egui::TopBottomPanel::bottom("native-workspace-status").show(ctx, |ui| {
            ui.spacing_mut().interact_size.y=19.;
            ui.style_mut().text_styles.get_mut(&egui::TextStyle::Body).unwrap().size=13.;
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(accent,RichText::new("BlackChpok IDE").family(egui::FontFamily::Name("heading".into())));
                ui.separator();
                if !chain_in_header{self.chain.badge(ui,uk);ui.separator();}
                if let Some(timer)=self.job_start{ui.label(format!("{:.1} s",timer.elapsed().as_secs_f32()));}
                else if let Some(t)=self.elapsed{ui.weak(format!("{} {:.2} ms",tr("Last I/O","Остання операція"),t.as_secs_f64()*1000.));}
                ui.label(&self.status);
                if let Some(path) = self.tabs.current().and_then(|t| t.backup.as_ref()) {
                    ui.weak(format!("{}: {}", tr("Backup", "Резервна копія"), path.display()));
                }
                if dirty { ui.label(format!("{}: {}", tr("Unsaved tabs", "Незбережені вкладки"), self.tabs.items.iter().filter(|t| t.dirty()).count())); }
                if ui.available_size_before_wrap().x>340. {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                        if let Some(t)=self.tabs.current(){ui.monospace(format!("{} {}    {} {}",tr("Ln","Ряд."),t.cursor.0,tr("Col","Ст."),t.cursor.1));}
                        ui.label(if self.local.stopping(){tr("Unloading","Вивантаження")}else if self.local.ready{tr("Local model ready","Модель готова")}else if self.local.active(){tr("Loading model","Завантаження моделі")}else{tr("Agent offline","Агент офлайн")});
                        ui.separator();
                        ui.add(egui::Label::new(&project).truncate()).on_hover_text(self.workspace.root.display().to_string());
                    });
                }
            });
        });
        let mut folder = None;
        let mut file = None;
        let mut export_file=None;
        let mut create = false;
        let mut search = false;
        if ctx.input_mut(|i|i.consume_key(egui::Modifiers::COMMAND,egui::Key::Comma)){self.settings_open=true;}
        if self.show_journal{
            egui::Window::new(tr("Workspace journal","Журнал робочої області")).open(&mut self.show_journal)
                .default_width(400.).show(ctx,|ui|{
                    egui::ScrollArea::vertical().max_height(390.).show(ui,|ui|{
                        for (label,ms) in self.journal.iter().rev(){
                            ui.horizontal(|ui|{
                                ui.label(*label);
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{ui.monospace(format!("{ms:.2} ms"));});
                            });
                        }
                    });
                });
        }
        if self.settings_open{
            let mut opened=true;
            let previous=self.theme.clone();
            egui::Window::new(tr("Settings","Налаштування")).id(egui::Id::new("native-settings")).open(&mut opened)
                .default_width(720.).collapsible(false).show(ctx,|ui|{
                    ui.heading(tr("Settings","Налаштування"));
                    ui.separator();
                    ui.horizontal_top(|ui|{
                        ui.vertical(|ui|{
                            ui.set_width(155.);
                            for (idx,title) in [tr("Editor","Редактор"),tr("Workspace","Робоча область"),support_title(uk),tr("Live appearance","Вигляд наживо"),tr("Cloud AI / API","Хмарні ШІ / API")].into_iter().enumerate(){
                                ui.selectable_value(&mut self.settings_page,idx,title);
                            }
                        });
                        ui.separator();
                        ui.vertical(|ui|{
                            if self.settings_page==0{
                                ui.heading(tr("Editor","Редактор"));
                                ui.horizontal_wrapped(|ui|{
                                    for (key,title) in [("dark",tr("Dark","Темна")),("light",tr("Light","Світла")),("black",tr("Black","Чорна"))]{
                                        ui.selectable_value(&mut self.theme,key.to_owned(),title);
                                    }
                                });
                                ui.add(egui::Slider::new(&mut self.editor.size,10..=32).text(tr("Font size","Розмір шрифту")));
                                ui.checkbox(&mut self.editor.numbers,tr("Line numbers","Номери рядків"));
                                ui.checkbox(&mut self.editor.active_line,tr("Highlight current line","Підсвічувати поточний рядок"));
                                ui.label(egui::RichText::new("fn main() {}").monospace().size(self.editor.size as f32));
                                if ui.button(tr("Reset editor","Скинути параметри редактора")).clicked(){self.editor=EditorPrefs::default();}
                            }else if self.settings_page==4{
                                self.migration.draw_gemini_settings(ui,uk,&self.workspace.root);
                            }else if self.settings_page==3{
                                if let Some((expected,action))=self.views.panel(ui,uk,self.pending.is_some()){
                                    self.start(ctx,move|w|Ok(Reply::Views(w.view_snapshot(expected,action))));
                                }
                            }else if self.settings_page==2{
                                egui::ScrollArea::vertical().max_height(300.).show(ui, |ui| {
                                    support_content(ui, uk);
                                });
                            }else{
                                ui.heading(tr("Workspace","Робоча область"));
                                ui.checkbox(&mut self.show_files,tr("Sidebar","Бічна панель"));
                                ui.checkbox(&mut self.agent,tr("AI agent","AI агент"));
                                ui.checkbox(&mut self.show_code,tr("Code cards","Блоки коду"));
                                ui.checkbox(&mut self.reverse,tr("Swap panel sides","Поміняти панелі місцями"));
                            }
                        });
                    });
                    ui.separator();
                    if self.settings_page!=3&&self.settings_page!=4{
                    ui.label(tr("Changes apply immediately. Save session keeps editor preferences, layout, theme and language.","Зміни діють одразу. Сеанс зберігає параметри редактора, розкладку, тему й мову."));
                    save_session|=ui.add_enabled(!locked&&!dirty,egui::Button::new(tr("Save session","Зберегти сеанс"))).clicked();
                    }
                });
            self.settings_open=opened;
            if previous!=self.theme{self.paint(ctx);}
        }
        if self.models.open {self.model_window(ctx);}

        if self.support_open {
            egui::Window::new(support_title(uk))
                .id(egui::Id::new("native-voluntary-support"))
                .open(&mut self.support_open)
                .default_width(480.)
                .collapsible(false)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().max_height(320.).show(ui, |ui| {
                        support_content(ui, uk);
                    });
                });
        }
        let rail_color=match self.theme.as_str(){"dark"=>Color32::from_rgb(22,27,35),"light"=>Color32::from_rgb(240,239,233),_=>Color32::BLACK};
        if wide {
            egui::SidePanel::left("workspace-navigation").resizable(false).exact_width(114.).frame(egui::Frame::NONE.fill(rail_color).inner_margin(5)).show(ctx,|ui|{
                ui.add_space(2.);
                ui.spacing_mut().item_spacing.y=4.;
                for (id,icon,label) in [(0,Glyph::Chats,tr("Chats","Чати")),(1,Glyph::Files,tr("Files","Файли"))]{
                    let selected=self.show_files&&self.chats==(id==0);
                    if action(ui,icon,label,104.,38.,selected,accent){
                        self.show_files=!selected;self.chats=id==0;
                        if self.chats&&self.show_files{self.agent=true;}
                    }
                }
                for (icon,label,shown) in [
                    (Glyph::Search,tr("Search","Пошук"),&mut self.show_search),
                    (Glyph::Changes,tr("Changes","Зміни"),&mut self.show_diff),
                    (Glyph::Code,tr("Code cards","Код"),&mut self.show_code),
                    (Glyph::Bot,tr("Agent","Агент"),&mut self.agent),
                    (Glyph::Journal,tr("Journal","Журнал"),&mut self.show_journal)]{
                    if action(ui,icon,label,104.,38.,*shown,accent){*shown=!*shown;}
                }
                if action(ui,Glyph::Engine,tr("Engine","Рушій"),104.,38.,self.models.open,accent)&&!locked{self.refresh_models(ctx);}
                if ui.selectable_label(self.migration.open,tr("Autonomous","Автономний")).clicked(){self.migration.open=!self.migration.open;}
                ui.add_space((ui.available_height()-42.).max(0.));
                ui.horizontal(|ui|{
                    ui.add_space(30.);
                    if action(ui,Glyph::Settings,tr("Settings","Налаштування"),32.,34.,self.settings_open,accent){self.settings_open=!self.settings_open;}
                });
            });
        }
        if ctx.input_mut(|i|i.consume_key(egui::Modifiers::COMMAND|egui::Modifiers::SHIFT,egui::Key::P)){self.picker=Some(2);self.lookup.clear();}
        else if ctx.input_mut(|i|i.consume_key(egui::Modifiers::COMMAND,egui::Key::P)){self.picker=Some(1);self.lookup.clear();}
        else if ctx.input_mut(|i|i.consume_key(egui::Modifiers::COMMAND,egui::Key::N)){self.picker=Some(0);self.create_directory=false;}
        let model_idle=!self.local.active()||(self.local.ready&&self.local.waiting.is_none()&&!self.local.stopping());
        self.migration.draw(ctx, uk, &self.workspace.root, self.discard.is_none()&&!self.local.benchmarking&&model_idle&&!self.smoke,self.local.active());
        self.local.reserve_migration(self.migration.reserves_model());
        let layout=self.layout();
        let epoch=self.layout_epoch;
        let side_panel=|index:usize|{
            let right=(index>=2)^(layout.sides&(1<<index)!=0);
            let id=egui::Id::new(("workspace-dock",index,epoch,right));
            if right{egui::SidePanel::right(id)}else{egui::SidePanel::left(id)}
        };
        let panel_width=|i:usize,default:f32|if layout.widths[i]==0{default}else{layout.widths[i] as f32};
        // Same persisted-layout rule as Desktop: transient animation or
        // window-size constraints must not become the next requested width.
        let resize_active=ctx.input(|i|i.pointer.any_down())&&egui::DragAndDrop::payload::<super::PanelDrag>(ctx).is_none();
        let tree=side_panel(0);
        let tree_result=tree.resizable(true).default_width(panel_width(0,281.)).max_width(ctx.content_rect().width()*0.43).show_animated(ctx,self.show_files, |ui| {
            ui.add_space(10.);
            if self.chats{
                ui.horizontal(|ui|{
                    dock_grip(ui,0,&mut self.panel_sides,self.reverse,uk,accent);
                    ui.label(RichText::new(tr("Chats","Чати")).family(egui::FontFamily::Name("heading".into())).size(22.));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                        if action(ui,Glyph::Files,tr("Open chat export…","Відкрити експорт чату…"),32.,30.,false,accent){self.picker=Some(3);self.lookup.clear();}
                    });
                });
                ui.add_space(7.);
                if ui.add_sized([ui.available_width(),54.],egui::Button::new(RichText::new(tr("+   New chat","+   Новий чат")).family(egui::FontFamily::Name("heading".into())).size(19.).color(Color32::from_rgb(16,30,36))).fill(if self.theme=="light"{Color32::from_rgb(246,193,151)}else{accent})).clicked(){
                    self.archive_view=false;
                    if self.local.cards.contains_key(&(self.messages.len()-1))||self.local.waiting==Some(self.messages.len()-1)||self.messages.last().is_some_and(|m|!m.is_empty())||self.exports.contains_key(&(self.messages.len()-1))||self.archived.contains(&(self.messages.len()-1)){self.messages.push(String::new());}
                    self.current_message=self.messages.len()-1;self.agent=true;self.filter.clear();
                }
                ui.add_space(10.);
                let heading=egui::FontFamily::Name("heading".into());
                let muted=if ui.visuals().dark_mode{Color32::from_rgb(178,192,212)}else{ui.visuals().text_color()};
                let edge=ui.visuals().widgets.noninteractive.bg_stroke;
                ui.add_sized([ui.available_width(),38.],egui::TextEdit::singleline(&mut self.filter).margin(10).hint_text(tr("Search chats…","Пошук у чатах…")));
                ui.add_space(8.);
                ui.horizontal(|ui|{
                    ui.label(RichText::new(tr("Conversation history","Історія розмов")).family(heading.clone()).color(muted));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                        ui.label(if self.archive_view{self.archived.len()}else{self.messages.len()-self.archived.len()}.to_string());
                    });
                });
                ui.add_space(9.);
                let q=self.filter.to_lowercase();
                let available=(ui.available_height()-105.).max(42.);
                egui::ScrollArea::vertical().max_height(available).auto_shrink([false,false]).show(ui,|ui|{
                    for (i,m) in self.messages.iter().enumerate().rev(){
                        if self.archived.contains(&i)!=self.archive_view{continue;}
                        let export=self.exports.get(&i);
                        let title=export.map_or(project.as_str(),|v|v.title.as_str());
                        if !q.is_empty()&&!m.to_lowercase().contains(&q)&&!title.to_lowercase().contains(&q)
                            &&!self.local.cards.get(&i).is_some_and(|v|v.iter().flat_map(|c|&c.blocks).any(|b|b.body.to_lowercase().contains(&q)))
                            &&!export.is_some_and(|v|v.cards.iter().flat_map(|c|&c.blocks).any(|b|b.body.to_lowercase().contains(&q))){continue;}
                        let selected=i==self.current_message;
                        let (rect,response)=ui.allocate_exact_size(egui::vec2(ui.available_width(),90.),egui::Sense::click());
                        response.widget_info(||egui::WidgetInfo::selected(egui::WidgetType::Button,true,selected,format!("{project} {}",i+1)));
                        let p=ui.painter().with_clip_rect(rect.shrink(1.).intersect(ui.clip_rect()));
                        let fill=if selected{ui.visuals().selection.bg_fill}else if response.hovered(){ui.visuals().widgets.hovered.bg_fill}else{ui.visuals().panel_fill};
                        p.rect(rect.shrink(1.),5.,fill,if selected{egui::Stroke::new(1_f32,accent)}else{edge},egui::StrokeKind::Inside);
                        let origin=rect.min+egui::vec2(26.,10.);
                        p.circle_filled(origin+egui::vec2(-14.,8.),3.,accent);
                        p.text(origin,egui::Align2::LEFT_TOP,title,egui::FontId::new(15.,heading.clone()),ui.visuals().strong_text_color());
                        let preview=self.local.cards.get(&i).and_then(|cards|cards.last()?.blocks.first()?.body.lines().next()).or_else(||export.and_then(|v|v.cards.last()?.blocks.first()?.body.lines().next())).or_else(||m.lines().next()).filter(|v|!v.is_empty()).unwrap_or(tr("New chat","Новий чат"));
                        p.text(origin+egui::vec2(0.,26.),egui::Align2::LEFT_TOP,preview.chars().take(72).collect::<String>(),egui::FontId::proportional(15.),muted);
                        p.text(origin+egui::vec2(0.,54.),egui::Align2::LEFT_TOP,if export.is_some(){tr("Markdown export","Експорт Markdown")}else{tr("Local draft","Локальна чернетка")},egui::FontId::proportional(13.),accent);
                        if response.clicked(){self.current_message=i;self.agent=true;}
                    }
                });
                ui.horizontal_wrapped(|ui|{
                    ui.selectable_value(&mut self.archive_view,false,tr("Active","Активні"));
                    ui.selectable_value(&mut self.archive_view,true,tr("Archive","Архів"));
                    let id=self.current_message;
                    let archived=self.archived.contains(&id);
                    if archived==self.archive_view && ui.small_button(if archived{tr("Restore","Відновити")}else{tr("Archive draft","Сховати")}).clicked(){
                        if archived{self.archived.remove(&id);}else{self.archived.insert(id);}
                        self.archive_view=!archived;
                    }
                });
                ui.separator();
                ui.label(&project);
                ui.weak(tr("• Local session","• Локальний сеанс"));
                return;
            }
            ui.horizontal(|ui|{dock_grip(ui,0,&mut self.panel_sides,self.reverse,uk,accent);ui.colored_label(accent,RichText::new(tr("EXPLORER","ПРОВІДНИК")).family(egui::FontFamily::Name("heading".into())).size(12.));});
            ui.add(egui::Label::new(RichText::new(&project).family(egui::FontFamily::Name("heading".into())).size(16.)).truncate()).on_hover_text(self.workspace.root.display().to_string());
            if !self.folder.as_os_str().is_empty(){ui.label(self.folder.display().to_string());}
            ui.horizontal(|ui| {
                if ui.add_enabled(!locked && !self.folder.as_os_str().is_empty(), egui::Button::new("..")).clicked() {
                    folder = Some(self.folder.parent().unwrap_or(Path::new("")).to_owned());
                }
                refresh = ui.add_enabled(!locked, egui::Button::new(tr("Refresh","Оновити"))).clicked();
            });
            ui.separator();
            ui.collapsing(tr("New file or folder","Новий файл або папка"),|ui|{
            ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.create_name)
                .hint_text(tr("New name", "Нова назва")).char_limit(240));
            ui.horizontal(|ui| {
                ui.add_enabled(!locked, egui::Checkbox::new(&mut self.create_directory, tr("Folder", "Папка")));
                create = ui.add_enabled(!locked && !self.create_name.is_empty(),
                    egui::Button::new(tr("Create", "Створити"))).clicked();
            });
            });
            ui.separator();
            if self.limited { ui.weak(tr("Listing limited to 512 entries", "Список обмежено 512 записами")); }
            egui::ScrollArea::vertical().show(ui, |ui| {
                for entry in &self.entries {
                    let name = entry.path.file_name().unwrap_or_default().to_string_lossy();
                    let selected=self.tabs.current().is_some_and(|t|t.buffer.path==entry.path);
                    let ext=entry.path.extension().and_then(|e|e.to_str()).unwrap_or("");
                    let tint=if entry.directory{accent}else{match ext{"rs"=>Color32::from_rgb(235,141,96),"py"=>Color32::from_rgb(102,174,246),_=>ui.visuals().text_color()}};
                    let label=format!("{}  {name}",if entry.directory{">"}else{match ext{"rs"=>"RS","py"=>"Py","md"=>"M","json"=>"{}",_=>"·"}});
                    if ui.add_enabled(!locked,egui::Button::new(RichText::new(label).color(tint)).frame(selected).selected(selected).truncate()).on_hover_text(&*name).clicked(){
                        if entry.directory { folder = Some(entry.path.clone()); }
                        else { file = Some(entry.path.clone()); }
                    }
                }
            });
        });
        if let Some(p)=tree_result{self.panel_widths[0]=remembered_panel_width(self.panel_widths[0],p.response.rect.width(),resize_active&&self.show_files);}
        {
            let width=ctx.content_rect().width();
            let mut pick_model=false;
            let agent_result=side_panel(1).default_width(panel_width(1,(width*0.311).max(310.)))
                .max_width((ctx.available_rect().width()*0.62).max(220.)).resizable(true)
                .frame(egui::Frame::NONE.fill(if self.theme=="dark"{Color32::from_rgb(25,29,38)}else{ctx.style().visuals.panel_fill}).inner_margin(12))
                .show_animated(ctx,self.agent,|ui|{
                    let heading=egui::FontFamily::Name("heading".into());
                    let border=ui.visuals().widgets.noninteractive.bg_stroke;
                    let card=if self.theme=="dark"{Color32::from_rgb(34,40,50)}else{ui.visuals().extreme_bg_color};
                    ui.horizontal(|ui|{
                        dock_grip(ui,1,&mut self.panel_sides,self.reverse,uk,accent);
                        agent_glyph(ui,accent);
                        ui.vertical(|ui|{
                            ui.label(RichText::new(tr("AI AGENT","AI АГЕНТ")).family(heading.clone()).size(20.));
                            ui.label(self.exports.get(&self.current_message).map_or(project.as_str(),|v|v.title.as_str()));
                            if self.local.active(){ui.add(egui::Label::new(&self.local.name).truncate());}
                            else{ui.weak(tr("CHPOK · model not connected","CHPOK · модель не підключено"));}
                        });
                        if ui.available_width()>96. {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                                let label=if self.local.stopping(){tr("Unloading","Вивантаження")}else if self.local.waiting.is_some(){tr("Generating","Генерація")}else if self.local.ready{tr("Ready","Готово")}else if self.local.active(){tr("Loading","Завантаження")}else{tr("Models","Моделі")};
                                if ui.add_enabled(!busy,egui::Button::new(RichText::new(label).family(heading.clone())).fill(card).stroke(border)).clicked(){self.refresh_models(ctx);}
                            });
                        }
                    });
                    ui.add_space(9.);
                    egui::Frame::NONE.fill(card).stroke(border).inner_margin(6).show(ui,|ui|{
                        ui.set_width(ui.available_width());
                        ui.collapsing(RichText::new(tr("Session context","Контекст сеансу")).family(heading.clone()),|ui|{
                            ui.label(self.workspace.root.display().to_string());
                            ui.label(format!("{}  {}",tr("Open files","Відкриті файли"),self.tabs.items.len()));
                        });
                    });
                    let default_h=(ui.available_height()*0.17).clamp(56.,178.);
                    let max_h=(ui.available_height()-282.).max(56.);
                    let h=self.composer_height.unwrap_or(default_h).clamp(56.,max_h);
                    if self.exports.get_mut(&self.current_message).is_some_and(|v|v.navigation(ui,uk)){
                        self.exports.remove(&self.current_message);
                    }
                    if let Some(e)=self.local.error{
                        use blackchpok_point_edit::native_local_model::Error;
                        let msg=match e{
                            Error::ContextFull=>tr("Message exceeds context","Запит перевищує контекст"),
                            Error::Truncated=>tr("Reply exceeded limit. Request a shorter answer.","Ліміт відповіді. Попросіть коротшу відповідь."),
                            _=>tr("Check local runtime and model","Перевірте локальний рушій і модель")
                        };
                        ui.colored_label(ui.visuals().error_fg_color,format!("{msg} · {e:?}"));
                    }
                    let m=&mut self.messages[self.current_message];
                    let space=(ui.available_height()-h-if ui.available_width()<530.{192.}else{214.}).max(0.);
                    ui.allocate_ui(egui::vec2(ui.available_width(),space),|ui|{
                        ui.set_min_height(space);
                        #[cfg(test)]
                        ctx.data_mut(|d|d.insert_temp(egui::Id::new("chat-space"),space));
                        if let Some(results)=self.agent_detail{
                            egui::ScrollArea::vertical().id_salt(("agent-detail",results,self.current_message)).max_height(space).show(ui,|ui|{
                                ui.horizontal(|ui|{
                                    ui.heading(if results{tr("Results","Результати")}else{tr("Progress","Хід роботи")});
                                    if ui.button(tr("← Chat","← Чат")).clicked(){self.agent_detail=None;}
                                });
                                ui.separator();
                                if results{
                                    let mut found=false;
                                    if let Some(cards)=self.local.cards.get_mut(&self.current_message){
                                        let indices:Vec<_>=cards.iter().enumerate().rev().filter_map(|(i,c)|(c.role==2).then_some(i)).collect();
                                        found=!indices.is_empty();
                                        std::mem::swap(&mut self.code.chat,cards);
                                        self.code.theme.clone_from(&self.theme);
                                        super::transcript_at(ui,&mut self.code,accent,ui.visuals().strong_text_color(),&[],indices.into_iter());
                                        std::mem::swap(&mut self.code.chat,cards);
                                    }
                                    if !found{ui.weak(tr("No completed local replies in this chat.","У цьому чаті ще немає завершених локальних відповідей."));}
                                }else{
                                    if let Some(t)=self.local.since{
                                        ui.horizontal(|ui|{ui.spinner();ui.label(format!("{} · {:.1} s",tr("Local runtime","Локальний рушій"),t.elapsed().as_secs_f32()));});
                                    }
                                    if let Some((n,seconds))=self.local.metrics.get(&self.current_message){ui.label(format!("{} · {n} {} · {seconds:.2} s",tr("Last response","Остання відповідь"),tr("tokens","ток.")));}
                                    ui.strong(tr("Workspace operations","Операції робочої області"));
                                    if self.journal.is_empty(){ui.weak(tr("No completed operations.","Завершених операцій немає."));}
                                    for (label,ms) in self.journal.iter().rev().take(16){
                                        ui.horizontal(|ui|{ui.label(*label);ui.weak(format!("{ms:.2} ms"));});
                                    }
                                }
                            });
                        }else if let Some(view)=self.exports.get_mut(&self.current_message){
                            let mut scroll=egui::ScrollArea::vertical().id_salt(("export",self.current_message)).max_height(space);
                            if std::mem::take(&mut view.scroll_to_start){scroll=scroll.vertical_scroll_offset(0.);}
                            scroll.show(ui,|ui|{
                                if view.hits.is_empty(){ui.label(tr("No matching messages","Повідомлень не знайдено"));}
                                std::mem::swap(&mut self.code.chat,&mut view.cards);
                                self.code.theme.clone_from(&self.theme);
                                super::transcript_at(ui,&mut self.code,accent,ui.visuals().strong_text_color(),&view.times,view.visible_indices().iter().copied());
                                std::mem::swap(&mut self.code.chat,&mut view.cards);
                            });
                        }else if let Some(cards)=self.local.cards.get_mut(&self.current_message){
                            egui::ScrollArea::vertical().id_salt(("live-chat",self.current_message)).stick_to_bottom(true).max_height(space).show(ui,|ui|{
                                std::mem::swap(&mut self.code.chat,cards);
                                self.code.theme.clone_from(&self.theme);
                                super::transcript(ui,&mut self.code,accent,ui.visuals().strong_text_color());
                                std::mem::swap(&mut self.code.chat,cards);
                            });
                        }else if !m.is_empty() && space>65.{
                            egui::ScrollArea::vertical().max_height(space).show(ui,|ui|{
                                egui::Frame::NONE.fill(ui.visuals().widgets.inactive.bg_fill).stroke(border).corner_radius(5.).inner_margin(12).show(ui,|ui|{
                                    ui.set_width(ui.available_width());
                                    ui.label(RichText::new(tr("You · Draft","Ви · Чернетка")).family(heading).color(accent));
                                    ui.label(m.as_str());
                                });
                            });
                        }
                    });
                    let compact=ui.available_width()<530.;
                    ui.horizontal(|ui|{
                        ui.spacing_mut().item_spacing.x=3.;
                        let width=if compact{32.}else{(ui.available_width()-12.)/5.};
                        for (index,(icon,title)) in [
                            (Glyph::Progress,tr("Progress","Хід роботи")),(Glyph::Files,tr("Files","Файли")),
                            (Glyph::Commands,tr("Commands","Команди")),(Glyph::Layers,tr("Results","Результати")),
                            (Glyph::Journal,tr("Journal","Журнал"))].into_iter().enumerate(){
                            let bg=ui.available_rect_before_wrap().min;
                            ui.painter().rect_filled(egui::Rect::from_min_size(bg,egui::vec2(width,31.)),1.,card);
                            let active=matches!((index,self.agent_detail),(0,Some(false))|(3,Some(true)));
                            if action(ui,icon,title,width,31.,active,accent){
                                match index{
                                    0|3=>self.agent_detail=if active{None}else{Some(index==3)},
                                    1=>{self.chats=false;self.show_files=true;}
                                    2=>{self.picker=Some(2);self.lookup.clear();}
                                    _=>self.show_journal=!self.show_journal,
                                }
                            }
                        }
                    });
                    let id=self.current_message;
                    let exported=self.exports.contains_key(&id);
                    if !exported{
                        ui.horizontal(|ui|{
                            let remember=!self.local.isolated.contains(&id);
                            let count=self.local.history.get(&id).map_or(0,Vec::len);
                            let label=if remember{tr("Memory ON","Пам’ять ВКЛ")}else{tr("Memory OFF","Пам’ять ВИКЛ")};
                            let hint=tr("In memory only · up to 8 complete turns from this chat. Turning off clears its context.","Лише в пам’яті · до 8 завершених обмінів цього чату. Вимкнення очищає контекст.");
                            let context_button=ui.add_enabled_ui(self.local.waiting.is_none(),|ui|{
                                let (rect,mut response)=ui.allocate_exact_size(egui::vec2(156.,25.),egui::Sense::click());
                                response.widget_info(||egui::WidgetInfo::selected(egui::WidgetType::Checkbox,true,remember,label));
                                let t=ui.ctx().animate_bool(response.id,remember);
                                let rail=egui::Rect::from_center_size(rect.left_center()+egui::vec2(17.,0.),egui::vec2(30.,14.));
                                let paint=ui.painter();
                                paint.rect_filled(rail,7.,if remember{accent}else{ui.visuals().weak_text_color()});
                                paint.circle_filled(rail.left_center()+egui::vec2(7.+16.*t,0.),5.,card);
                                paint.text(rect.left_center()+egui::vec2(39.,0.),egui::Align2::LEFT_CENTER,label,egui::FontId::proportional(14.),ui.visuals().text_color());
                                if response.has_focus()||response.hovered(){paint.rect_stroke(rect,3.,egui::Stroke::new(1.,accent),egui::StrokeKind::Inside);}
                                if response.clicked(){response.mark_changed();}
                                response
                            }).inner.on_hover_text(hint);
                            #[cfg(test)] ctx.data_mut(|d|d.insert_temp(egui::Id::new("model-context"),context_button.rect));
                            if context_button.changed(){
                                if remember{self.local.isolated.insert(id);self.local.history.remove(&id);self.local.last_context.remove(&id);}
                                else{self.local.isolated.remove(&id);}
                            }
                            if !compact{
                                ui.weak(format!("{} · {count}",tr("Retained turns","Збережено обмінів")));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                                    ui.weak(tr("Local model","Локальна модель"));
                                });
                            }
                        });
                    }
                    let (bar,drag)=ui.allocate_exact_size(egui::vec2(ui.available_width(),7.),egui::Sense::click_and_drag());
                    let drag=drag.on_hover_cursor(egui::CursorIcon::ResizeVertical)
                        .on_hover_text(tr("Drag to resize · double-click to reset","Потягніть для зміни висоти · подвійне клацання скидає розмір"));
                    let hot=drag.hovered()||drag.dragged()||drag.has_focus();
                    ui.painter().rect_filled(bar.shrink2(egui::vec2(0.,2.)),1.,if hot{accent}else{border.color});
                    if drag.double_clicked(){self.composer_height=None;}
                    else if drag.dragged(){self.composer_height=Some((h-drag.drag_delta().y).clamp(56.,max_h));}
                    egui::Frame::NONE.fill(card).stroke(border).inner_margin(12).corner_radius(6.).show(ui,|ui|{
                        let draft_id=egui::Id::new(("agent-draft",self.current_message));
                        let shortcut=!exported && self.local.since.is_none() && !self.local.stopping()
                            && self.discard.is_none() && !self.models.open && self.picker.is_none()
                            && ui.memory(|mem|mem.has_focus(draft_id)) && ui.input_mut(|i|{
                                i.consume_key(egui::Modifiers::COMMAND,egui::Key::Enter)
                                || i.consume_key(egui::Modifiers::NONE,egui::Key::Enter)
                            });
                        ui.add_sized([ui.available_width(),h],egui::TextEdit::multiline(m).id(draft_id).frame(false).font(egui::FontId::proportional(17.)).char_limit(32768).hint_text(tr("Draft a message to the agent…","Напишіть повідомлення агенту…")));
                        ui.horizontal(|ui|{
                            if action(ui,Glyph::Files,tr("Copy draft","Копіювати чернетку"),30.,30.,false,accent)&&!m.is_empty(){ctx.copy_text(m.clone());}
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                                if let Some(t)=self.local.since{
                                    let stop_button=ui.button(RichText::new("■").color(ui.visuals().error_fg_color).size(20.)).on_hover_text(tr("Stop and unload","Зупинити й вивантажити"));
                                    #[cfg(test)] ctx.data_mut(|d|d.insert_temp(egui::Id::new("model-stop"),stop_button.rect));
                                    if stop_button.clicked(){self.local.stop();}
                                    ui.spinner();ui.label(format!("{:.1} s",t.elapsed().as_secs_f32()));
                                }else if !exported{
                                    let ready=self.local.ready&&!self.migration.reserves_model();
                                    let enabled=ready&&!m.trim().is_empty()&&!self.local.stopping();
                                    let hint=tr("Send · Enter    New line · Shift+Enter","Надіслати · Enter    Новий рядок · Shift+Enter");
                                    let send_button=ui.add_enabled(enabled,egui::Button::new(RichText::new("↑").size(22.).color(if self.theme=="light"{Color32::WHITE}else{Color32::BLACK})).min_size(egui::vec2(32.,30.)).fill(accent)).on_hover_text(hint);
                                    #[cfg(test)] ctx.data_mut(|d|d.insert_temp(egui::Id::new("model-send"),send_button.rect));
                                    if enabled&&(send_button.clicked()||shortcut){
                                        self.agent_detail=None;
                                        self.local.send(id,m,uk);
                                    }
                                    let name=if self.local.active(){self.local.name.as_str()}else{tr("Select model","Обрати модель")};
                                    let choose=ui.add_enabled(!busy,egui::Button::new(format!("{name} ▾")).truncate()).on_hover_text(name);
                                    pick_model=choose.clicked()||(!busy&&!self.local.active()&&shortcut);
                                }else{ui.weak(tr("Read-only export","Експорт лише для читання"));}
                            });
                        });
                        if !compact&&!exported{ui.weak(tr("Enter · send    Shift+Enter · new line","Enter · надіслати    Shift+Enter · новий рядок"));}
                    });
                    ui.horizontal(|ui|{
                        if let Some(&(n,secs))=self.local.metrics.get(&self.current_message){
                            let used=self.local.last_context.get(&self.current_message).copied().unwrap_or(0);
                            let rate=if secs.is_finite()&&secs>0.{format!(" · {:.1} t/s",f64::from(n)/secs)}else{String::new()};
                            ui.weak(format!("{n} {} · {secs:.2} s{rate}",tr("tokens","ток."))).on_hover_text(format!("{}: {used}\n{}",tr("Previous turns used","Використано попередніх обмінів"),tr("End-to-end rate, includes prompt processing","Загальна швидкість, включно з обробкою запиту")));
                        }
                        ui.weak(format!("{}  {} / 32768",tr("Characters","Символів"),m.chars().count()));
                        if !compact{
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                                ui.weak(format!("{}  {}",tr("Open files","Відкриті файли"),self.tabs.items.len()));
                            });
                        }
                    });
                });
            if pick_model{self.refresh_models(ctx);}
            if let Some(p)=agent_result{self.panel_widths[1]=remembered_panel_width(self.panel_widths[1],p.response.rect.width(),resize_active&&self.agent);}
        }
        {
            let search_result=side_panel(2).resizable(true).default_width(panel_width(2,330.)).max_width((ctx.available_rect().width()*0.48).max(140.)).show_animated(ctx,self.show_search, |ui| {
                ui.horizontal(|ui|{dock_grip(ui,2,&mut self.panel_sides,self.reverse,uk,accent);ui.heading(tr("Project search", "Пошук у проєкті"));});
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
                                file = Some(hit.path.clone()); self.navigate=Some((hit.path.clone(),hit.line,query.clone())); ctx.request_repaint();
                            }
                            ui.label(&hit.preview);
                            ui.separator();
                        }
                    });
                }
            });
            if let Some(p)=search_result{self.panel_widths[2]=remembered_panel_width(self.panel_widths[2],p.response.rect.width(),resize_active&&self.show_search);}
        }
        {
            let cards_result=side_panel(3).resizable(true).default_width(panel_width(3,212.)).max_width((ctx.available_rect().width()*0.44).max(96.)).show_animated(ctx,self.show_code,|ui|{
                ui.add_space(10.);
                ui.horizontal(|ui|{
                    dock_grip(ui,3,&mut self.panel_sides,self.reverse,uk,accent);
                    ui.colored_label(accent,RichText::new(tr("CODE CARDS","БЛОКИ КОДУ")).family(egui::FontFamily::Name("heading".into())).size(12.));
                    if ui.small_button("×").clicked(){self.show_code=false;}
                });
                ui.separator();
                if let Some(tab)=self.tabs.current(){
                    let lang=tab.buffer.path.extension().unwrap_or_default().to_string_lossy();
                    if self.code.chat.first().and_then(|c|c.blocks.first()).is_none_or(|b|b.body!=tab.draft || b.language!=lang){
                        self.code.chat=vec![super::ChatCard{role:0,blocks:vec![super::ChatBlock{code:true,language:lang.into_owned(),body:tab.draft.clone()}]}];
                    }
                    ui.label(tab.buffer.path.display().to_string());
                    super::transcript(ui,&mut self.code,ui.visuals().text_color(),ui.visuals().text_color());
                }else{
                    ui.add_space(12.);
                    ui.strong(tr("Code preview","Перегляд коду"));
                    ui.label(tr("Open a file to copy code or edit a separate copy.","Відкрийте файл, щоб скопіювати код або редагувати окрему копію."));
                    ui.separator();
                    for (key,label) in [("Ctrl+F",tr("Find and replace","Знайти й замінити")),("Ctrl+G",tr("Go to line","Перейти до рядка")),("Ctrl+S",tr("Save","Зберегти"))]{
                        ui.horizontal(|ui|{ui.colored_label(accent,if cfg!(target_os="macos"){key.replace("Ctrl","Cmd")}else{key.into()});ui.label(label);});
                    }
                }
            });
            if let Some(p)=cards_result{self.panel_widths[3]=remembered_panel_width(self.panel_widths[3],p.response.rect.width(),resize_active&&self.show_code);}
        }
        self.local.reserve_migration(self.migration.reserves_model());
        self.chain.draw(ctx,uk,!self.smoke&&self.discard.is_none());
        super::snippet_window(ctx,&mut self.code,ctx.style().visuals.text_color());
        let mut do_copy=false;
        let mut cancel_copy=false;
        if let Some(name)=self.copy_name.as_mut(){
            egui::Window::new(tr("Save as…","Зберегти як…")).collapsible(false).show(ctx,|ui|{
                if let Some(t)=self.tabs.current(){ui.strong(t.buffer.path.display().to_string());}
                ui.label(self.workspace.root.join(&self.folder).display().to_string());
                ui.text_edit_singleline(name);
                ui.label(tr("Creates a new file here. The original stays on disk.","Створює тут новий файл. Оригінал залишається на диску."));
                do_copy=ui.add_enabled(!locked && !name.is_empty(),egui::Button::new(tr("Create copy","Створити копію"))).clicked();
                cancel_copy=ui.button(tr("Cancel","Скасувати")).clicked();
            });
        }
        if cancel_copy{self.copy_name=None;}
        let mut reorder=None;
        let mut select = None;
        let mut close = None;
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(canvas).inner_margin(14)).show(ctx, |ui| {
            if self.studio.open && file.is_none() { self.development(ctx,ui,uk,accent); return; }
            if !self.tabs.items.is_empty(){
            egui::ScrollArea::horizontal().id_salt("native-tabs").show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (i, tab) in self.tabs.items.iter().enumerate() {
                        let name = tab.buffer.path.file_name().unwrap_or_default().to_string_lossy();
                        let button=egui::Button::new(format!("{}{}", name, if tab.dirty() {" *"} else {""}))
                            .selected(i==self.tabs.active).sense(egui::Sense::click_and_drag());
                        let response=ui.add_enabled(!locked,button).on_hover_text(tab.buffer.path.display().to_string());
                        if response.clicked(){select=Some(i);}
                        if !locked{
                            response.dnd_set_drag_payload(super::TabDrag(i));
                            if response.dnd_hover_payload::<super::TabDrag>().is_some(){
                                ui.painter().line_segment([response.rect.left_top(),response.rect.left_bottom()],egui::Stroke::new(2_f32,accent));
                            }
                            if let Some(from)=response.dnd_release_payload::<super::TabDrag>(){reorder=Some((from.0,i));}
                            if response.middle_clicked(){close=Some(i);}
                        }
                        if ui.add_enabled(!locked, egui::Button::new("×")).clicked() { close = Some(i); }
                    }
                });
            });
            ui.separator();
            }
            let show_diff = self.show_diff;
            if let Some(tab) = self.tabs.current_mut() {
                ui.horizontal_wrapped(|ui|{
                    ui.strong(tab.buffer.path.display().to_string());
                    ui.monospace(format!("{} {}  {} {}",tr("Ln","Ряд."),tab.cursor.0,tr("Col","Ст."),tab.cursor.1));
                    if ui.add_enabled(!locked,egui::Button::new(tr("Undo","Скасувати"))).clicked(){tab.history(ctx,false);}
                    if ui.add_enabled(!locked,egui::Button::new(tr("Redo","Повторити"))).clicked(){tab.history(ctx,true);}
                    let go=ui.add(egui::TextEdit::singleline(&mut tab.go).desired_width(58.).char_limit(7).hint_text(tr("Line","Рядок")));
                    if ctx.input_mut(|i|i.consume_key(egui::Modifiers::COMMAND,egui::Key::G)){go.request_focus();}
                    if ui.button(tr("Go","Перейти")).clicked() || (go.lost_focus() && ui.input(|i|i.key_pressed(egui::Key::Enter))){
                        if !tab.line_target(tab.go.parse().unwrap_or(0),None){self.status=tr("Line unavailable","Рядок недоступний").into();}
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(tr("Find in file", "Пошук у файлі"));
                    let find=ui.add(egui::TextEdit::singleline(&mut tab.query).char_limit(256).desired_width(175.));
                    if ctx.input_mut(|i|i.consume_key(egui::Modifiers::COMMAND,egui::Key::F)){find.request_focus();}
                    ui.weak(format!("{} B", tab.draft.len()));
                });
                if !tab.query.is_empty() {
                    ui.horizontal_wrapped(|ui|{
                        ui.label("BlackChpok Exact Edit");
                        ui.add(egui::TextEdit::singleline(&mut tab.replacement).char_limit(4096).desired_width(175.).hint_text(tr("Replacement","Заміна")));
                        for (all,label) in [(false,tr("Replace unique","Замінити єдиний збіг")),(true,tr("Replace all","Замінити всі"))]{
                            if ui.add_enabled(!locked,egui::Button::new(label)).clicked(){
                                let id=tab.editor_id();
                                let mut state=egui::TextEdit::load_state(ctx,id).unwrap_or_default();
                                let mut undo=state.undoer();
                                undo.add_undo(&(state.cursor.char_range().unwrap_or_default(),tab.draft.clone()));
                                match tab.replace_exact(all){
                                    Ok(count)=>{
                                        state.set_undoer(undo);
                                        state.store(ctx,id);
                                        self.show_diff=true;
                                        self.status=format!("BlackChpok Exact Edit · {} {count}",tr("Replacements:","Замін:"));
                                    }
                                    Err(_)=>self.status=tr("Refused. Check exact match, ambiguity and size limits.","Відхилено. Перевірте збіги, неоднозначність і розмір.").into()
                                }
                            }
                        }
                    });
                    let mut jump=None;
                    egui::ScrollArea::vertical().id_salt("native-find").max_height(120.).show(ui, |ui| {
                        let mut count = 0;
                        for (i, line) in tab.draft.lines().enumerate() {
                            if line.contains(&tab.query) {
                                count += 1;
                                if count > MAX_MATCHES { ui.weak(tr("More matches", "Є інші збіги")); break; }
                                if ui.selectable_label(false,format!("{}: {}", i+1, line.chars().take(180).collect::<String>())).clicked(){jump=Some(i+1);}
                            }
                        }
                        if count == 0 { ui.weak(tr("No matches", "Немає збігів")); }
                    });
                    if let Some(n)=jump{tab.line_target(n,Some(&tab.query.clone()));}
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
                tab.edit_ui(ui,locked,self.editor);
            } else {
                let actions=[
                    (tr("New file","Новий файл"),tr("Create a file in the editor.","Створи файл у редакторі."),"Ctrl+N"),
                    (tr("Open file","Відкрити файл"),tr("Find a file in the project.","Знайди файл у проєкті."),"Ctrl+P"),
                    (tr("Command palette","Палітра команд"),tr("Search IDE actions.","Усі дії IDE в одному пошуку."),"Ctrl+Shift+P"),
                    (tr("Sidebar","Бічна панель"),tr("Toggle navigation and files.","Перемкни навігацію та файли."),"Ctrl+B"),
                ];
                egui::ScrollArea::vertical().show(ui,|ui|{
                    let width=ui.available_width().min(678.);
                    let cols=if width>=490.{2}else{1};
                    let height=if cols==2{165.}else{126.};
                    let left=(ui.available_width()-width)*0.5;
                    ui.add_space(((ui.available_height()-480.)*0.5).max(4.));
                    ui.horizontal_top(|ui|{
                        ui.add_space(left.max(0.));
                        ui.vertical(|ui|{
                            ui.set_width((width-8.).max(1.));
                            ui.colored_label(accent,RichText::new(tr("WORKSPACE","РОБОЧА ОБЛАСТЬ")).family(egui::FontFamily::Name("heading".into())).size(15.).strong());
                            ui.add_space(10.);
                            ui.label(RichText::new(tr("Start working on your project","Почни роботу над проєктом")).family(egui::FontFamily::Name("heading".into())).size(if width>=620.{30.}else{22.}).strong());
                            ui.add_space(8.);
                            ui.label(RichText::new(tr("Open a file in Explorer or choose an action below.","Відкрий файл у провіднику або вибери одну з дій нижче.")).size(17.));
                            ui.add_space(18.);
                            let w=((ui.available_width()-12.*(cols-1) as f32)/cols as f32).max(1.);
                            ui.spacing_mut().item_spacing=egui::vec2(12.,12.);
                            for (row,chunk) in actions.chunks(cols).enumerate(){
                                ui.horizontal(|ui|{
                                    for (column,(title,description,key)) in chunk.iter().enumerate(){
                                        let idx=row*cols+column;
                                        let (rect,response)=ui.allocate_exact_size(egui::vec2(w,height),egui::Sense::click());
                                        #[cfg(test)]
                                        ctx.data_mut(|d|{
                                            d.insert_temp(egui::Id::new(("workspace-action",idx)),rect);
                                            d.insert_temp(egui::Id::new(("workspace-action-hovered",idx)),response.hovered());
                                        });
                                        response.widget_info(||egui::WidgetInfo::labeled(egui::WidgetType::Button,!locked,*title));
                                        let hot=response.hovered()||response.has_focus();
                                        let p=ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                                        let v=ui.visuals();
                                        let base=if self.theme=="dark"{Color32::from_rgb(34,40,50)}else{v.widgets.inactive.weak_bg_fill};
                                        let hover=ctx.animate_bool_with_time(response.id,hot,0.13);
                                        let fill=base.lerp_to_gamma(v.widgets.hovered.bg_fill,hover);
                                        p.rect(rect,5.,fill,egui::Stroke::new(1_f32,if hot{accent}else{v.widgets.noninteractive.bg_stroke.color}),egui::StrokeKind::Inside);
                                        let pos=rect.min+egui::vec2(17.,14.);
                                        let icon=egui::Rect::from_min_size(pos,egui::vec2(17.,16.));
                                        let pen=egui::Stroke::new(1.5_f32,accent);
                                        let line=|x,y,u,v|{p.line_segment([pos+egui::vec2(x,y),pos+egui::vec2(u,v)],pen);};
                                        match idx{
                                            0=>{
                                                for (a,b,c,d) in [(2.,0.,10.,0.),(10.,0.,16.,6.),(16.,6.,16.,18.),(16.,18.,2.,18.),(2.,18.,2.,0.),(10.,0.,10.,6.),(10.,6.,16.,6.),(9.,9.,9.,15.),(6.,12.,12.,12.)]{line(a,b,c,d);}
                                            }
                                            1=>{
                                                for (a,b,c,d) in [(0.,16.,0.,2.),(0.,2.,7.,2.),(7.,2.,10.,5.),(10.,5.,17.,5.),(17.,5.,17.,8.),(4.,8.,19.,8.),(19.,8.,15.,16.),(15.,16.,0.,16.),(0.,16.,4.,8.)]{line(a,b,c,d);}
                                            }
                                            2=>{
                                                for x in [2.,15.] {for y in [2.,15.] {p.circle_stroke(pos+egui::vec2(x,y),2.,pen);}}
                                                p.rect_stroke(egui::Rect::from_min_size(pos+egui::vec2(5.,5.),egui::vec2(7.,7.)),1.,pen,egui::StrokeKind::Inside);
                                            }
                                            _=>{p.rect_stroke(icon,2.,pen,egui::StrokeKind::Inside);line(6.,0.,6.,16.);}
                                        }
                                        let offset=if cols==2{36.}else{25.};
                                        if cols==2{
                                            let chip=egui::Rect::from_min_size(pos+egui::vec2(-5.,height-49.),egui::vec2(if idx==2{111.}else{65.},26.));
                                            p.rect_filled(chip,2.,v.faint_bg_color);
                                        }
                                        for (label,y,size,color) in [(*title,offset,18.,v.strong_text_color()),(*description,offset*2.,15.,v.text_color()),(*key,height-44.,13.,v.weak_text_color())]{
                                            p.text(pos+egui::vec2(0.,y),egui::Align2::LEFT_TOP,if cfg!(target_os="macos"){label.replace("Ctrl","Cmd")}else{label.to_owned()},if y==offset{egui::FontId::new(size,egui::FontFamily::Name("heading".into()))}else{egui::FontId::proportional(size)},color);
                                        }
                                        if response.clicked()&&!locked {
                                            if idx==3{self.show_files=!self.show_files;}
                                            else{self.picker=Some(idx);self.lookup.clear();self.create_directory=false;}
                                        }
                                    }
                                });
                            }
                        });
                    });
                });
            }
        });
        if let Some(kind)=self.picker{
            let mut next=self.picker;
            let mut visible=true;
            let title=[tr("New file","Новий файл"),tr("Open file","Відкрити файл"),tr("Command palette","Палітра команд"),tr("Open chat export…","Відкрити експорт чату…")][kind];
            egui::Window::new(title).open(&mut visible).default_width(420.).collapsible(false).show(ctx,|ui|{
                let focus=ui.add(egui::TextEdit::singleline(if kind==0{&mut self.create_name}else{&mut self.lookup}).desired_width(f32::INFINITY).hint_text(if kind==0{tr("File name","Назва файлу")}else{tr("Search","Пошук")}));
                if kind==0{
                    ui.label(self.folder.display().to_string());
                    if !locked&&!self.create_name.is_empty()&&(ui.button(tr("Create","Створити")).clicked()||(focus.lost_focus()&&ui.input(|i|i.key_pressed(egui::Key::Enter)))){
                        self.create_directory=false;create=true;next=None;
                    }
                }else{
                    let q=self.lookup.to_lowercase();
                    egui::ScrollArea::vertical().max_height(360.).show(ui,|ui|{
                        if kind==1||kind==3{
                            if kind==3{ui.label(tr("Select a Markdown export from this workspace.","Виберіть Markdown-експорт із цього проєкту."));}
                            if ui.button("..").clicked()&&!locked{folder=Some(self.folder.parent().unwrap_or(Path::new("")).to_owned());self.lookup.clear();}
                            for entry in &self.entries{
                                if kind==3&&!entry.directory&&!entry.path.extension().is_some_and(|e|e.eq_ignore_ascii_case("md")){continue;}
                                let label=entry.path.display().to_string();
                                if label.to_lowercase().contains(&q)&&ui.button(if entry.directory{format!("{label}/")}else{label}).clicked()&&!locked{
                                    if entry.directory{folder=Some(entry.path.clone());self.lookup.clear();}
                                    else if kind==3{export_file=Some(entry.path.clone());next=None;}
                                    else{file=Some(entry.path.clone());next=None;}
                                }
                            }
                        }else{
                            for (id,name) in [tr("New file","Новий файл"),tr("Open file","Відкрити файл"),tr("Project search","Пошук у проєкті"),tr("Sidebar","Бічна панель"),tr("Code cards","Блоки коду"),tr("Changes","Зміни"),tr("AI agent","AI агент"),tr("Open chat export…","Відкрити експорт чату…")].into_iter().enumerate(){
                                if name.to_lowercase().contains(&q)&&ui.button(name).clicked(){
                                    next=None;self.lookup.clear();
                                    match id{0|1=>next=Some(id),2=>self.show_search=true,3=>self.show_files=!self.show_files,4=>self.show_code=!self.show_code,5=>self.show_diff=!self.show_diff,7=>next=Some(3),_=>self.agent=!self.agent}
                                }
                            }
                        }
                    });
                }
            });
            self.picker=if visible&&!ctx.input(|i|i.key_pressed(egui::Key::Escape)){next}else{None};
        }
        if !locked && self.discard.is_none() && (self.copy_name.is_none() || do_copy) {
            if do_copy{
                if let (Some(tab),Some(name))=(self.tabs.current(),self.copy_name.clone()){
                    let folder=self.folder.clone();
                    let draft=tab.draft.clone();
                    let bom=tab.buffer.bom;
                    if self.tabs.items.iter().any(|t|t.buffer.path==folder.join(&name)){
                        self.status=tr("Destination already open","Цільовий файл уже відкрито").into();
                    }else{
                        self.start(ctx,move|w|Ok(Reply::Copy(w.save_as(&folder,&name,&draft,bom)?)));
                    }
                }
            }
            else if save { self.save(ctx); }
            else if save_session { self.save_session(ctx); }
            else if restore_session { self.restore_session(ctx); }
            else if create { self.create_entry(ctx); }
            else if search { self.project_search(ctx); }
            else if let Some(i) = close {
                if self.tabs.items[i].dirty() { self.discard = Some(Discard::Tab(i)); }
                else { self.tabs.remove(i); }
            }
            else if let Some((from,to))=reorder{self.tabs.reorder(from,to);}
            else if let Some(i) = select { self.tabs.active = i; }
            else if let Some(path)=export_file{
                self.start(ctx,move|w|Ok(Reply::Export(ExportView::parse(&w.open(&path)?.text))));
            }
            else if let Some(path) = file { self.studio.open=false; self.open(path, ctx); }
            else if let Some(path) = folder { self.list(path, ctx); }
            else if refresh { self.list(self.folder.clone(), ctx); }
        }
        if self.discard.is_some() {
            let mut discard = false;
            let mut cancel = false;
            egui::Window::new(tr("Discard unsaved changes?", "Відкинути незбережені зміни?"))
                .collapsible(false).show(ctx, |ui| {
                    if matches!(self.discard, Some(Discard::Exit)) {
                        ui.label(tr("Unsaved tabs, chat drafts and local session messages will be discarded.", "Незбережені вкладки, чернетки й повідомлення локального сеансу буде відкинуто."));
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
                    Some(Discard::Exit) => { self.studio=Default::default(); self.local.stop(); self.local.cards.clear(); self.messages.iter_mut().for_each(String::clear);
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
            if let Some(path)=&self.smoke_capture{
                if let Some(image)=ctx.input(|i|i.events.iter().find_map(|event|match event{
                    egui::Event::Screenshot{image,..}=>Some(image.clone()),_=>None
                })){
                    let saved=(||->std::io::Result<()>{
                        use std::io::Write;
                        let mut out=std::io::BufWriter::new(std::fs::OpenOptions::new().write(true).create_new(true).open(path)?);
                        writeln!(out,"P6\n{} {}\n255",image.size[0],image.size[1])?;
                        for pixel in &image.pixels{out.write_all(&[pixel.r(),pixel.g(),pixel.b()])?;}
                        out.flush()
                    })();
                    if let Err(e)=&saved{eprintln!("Migration visual capture failed: {e}");}
                    self.smoke_ok.store(saved.is_ok()&&self.tabs.current().is_some_and(|t|t.buffer.text=="native smoke\n"),Ordering::Release);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }else{
                    if self.smoke_frames>=5&&!self.smoke_requested{
                        self.smoke_requested=true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                    }
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
            }else if self.smoke_frames >= 3 {
                self.smoke_ok.store(self.tabs.current().is_some_and(|t| t.buffer.text == "native smoke\n"),
                                    Ordering::Release);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else { ctx.request_repaint(); }
        }
    }
}

impl eframe::App for NativeApp {
    fn clear_color(&self,visuals:&egui::Visuals)->[f32;4]{super::opaque_clear_color(visuals)}
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let began=std::time::Instant::now();
        self.draw(ctx);
        self.migration.record_workspace_draw(began.elapsed());
        if !self.smoke{super::pace_native_frame(ctx);}
    }
}

pub fn run(root: PathBuf, smoke: bool) -> Result<(), Box<dyn std::error::Error>> {
    let workspace = Workspace::new(&root)?;
    let smoke_ok = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let result = smoke_ok.clone();
    let viewport=egui::ViewportBuilder::default().with_icon(super::atom_icon()).with_min_inner_size([640.,420.]);
    let size=if smoke&&std::env::var_os("BLACKCHPOK_UI_SMOKE_CAPTURE").is_some(){
        match std::env::var("BLACKCHPOK_UI_SMOKE_SIZE").as_deref(){
            Ok("980x1276")=>[980.,1276.],Ok("1366x768")=>[1366.,768.],Ok("1920x1080")=>[1920.,1080.],Ok("3440x1440")=>[3440.,1440.],
            _=>return Err("Explicit supported visual smoke size required".into()),
        }
    }else{[1390.,880.]};
    let opts = eframe::NativeOptions {
        viewport: if smoke {viewport.with_inner_size(size)} else {viewport.with_maximized(true)},
        ..super::stable_native_options()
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

    #[test]
    fn voluntary_support_terms_and_exact_clipboard_in_both_languages() {
        assert_eq!(SUPPORT_PAYPAL, "mortalmad92@gmail.com");
        assert!(support_terms(false).contains("personal needs"));
        assert!(support_terms(false).contains("independent of payment"));
        assert!(support_terms(false).contains("no ownership"));
        assert!(support_terms(true).contains("особистих потреб"));
        assert!(support_terms(true).contains("не залежать від оплати"));
        assert!(support_terms(true).contains("не надає права власності"));
        for uk in [false, true] {
            let ctx = egui::Context::default();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640., 480.));
            let mut center = egui::Pos2::ZERO;
            let mut draw = |events| {
                ctx.run(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        center = support_content(ui, uk).rect.center();
                    });
                })
            };
            let idle = draw(vec![]);
            assert!(!idle.platform_output.commands.iter().any(|c|
                matches!(c, egui::OutputCommand::CopyText(_))));
            // Drop the first closure's mutable capture before reading the position.
            drop(draw);
            let pos = center;
            assert!(screen.contains(pos));
            let click = |pressed| egui::Event::PointerButton {
                pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default(),
            };
            let draw_click = |events| {
                ctx.run(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| { support_content(ui, uk); });
                })
            };
            let pressed = draw_click(vec![egui::Event::PointerMoved(pos), click(true)]);
            assert!(!pressed.platform_output.commands.iter().any(|c|
                matches!(c, egui::OutputCommand::CopyText(_))));
            let released = draw_click(vec![click(false)]);
            assert!(released.platform_output.commands.iter().any(|c|
                matches!(c, egui::OutputCommand::CopyText(text) if text == SUPPORT_PAYPAL)));
            let idle_again = draw_click(vec![]);
            assert!(!idle_again.platform_output.commands.iter().any(|c|
                matches!(c, egui::OutputCommand::CopyText(_))));
        }
    }

    #[test]
    fn native_editor_unicode_and_exclusive_copy(){
        let f=Fixture::new();
        let w=Workspace::new(&f.0).unwrap();
        let original="їжак\nlet x = 42;\n42";
        let mut t=Tab::new(w.save_as(Path::new(""),"original.rs",original,true).unwrap());
        assert!(t.line_target(2,Some("42")));
        assert_eq!(t.jump,Some((13,15)));
        t.query="42".into(); t.replacement="7".into();
        assert!(t.replace_exact(false).is_err());
        assert_eq!(t.replace_exact(true),Ok(2));
        assert!(w.save_as(Path::new(""),"original.rs",&t.draft,false).is_err());
        assert_eq!(w.open(Path::new("original.rs")).unwrap().text,original);
        assert_eq!(w.save_as(Path::new(""),"copy.rs",&t.draft,true).unwrap().text,"їжак\nlet x = 7;\n7");
    }

    #[test]
    #[ignore="requires trusted installed llama-server and explicitly selected local GGUF"]
    fn real_chat_buttons(){
        let root=PathBuf::from(std::env::var_os("BLACKCHPOK_MODEL_TEST_ROOT").unwrap());
        let model=PathBuf::from(std::env::var_os("BLACKCHPOK_MODEL_TEST_FILE").unwrap());
        let ctx=egui::Context::default();
        let mut app=NativeApp::new(Workspace::new(&root).unwrap(),&ctx,false,
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let report=app.workspace.inspect_model(&model).unwrap();
        app.models.files=vec![model.clone()];
        app.models.selection=Some((model,report));
        app.models.open=true;
        let screen=egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(3440.,1440.));
        let frame=|app:&mut NativeApp,events|{
            let _=ctx.run(egui::RawInput{screen_rect:Some(screen),events,..Default::default()},|ctx|app.draw(ctx));
        };
        let click=|app:&mut NativeApp,key:&str|{
            for _ in 0..4{frame(app,vec![]);}
            let pos=ctx.data(|d|d.get_temp::<egui::Rect>(egui::Id::new(key)).unwrap()).center();
            assert!(screen.contains(pos));
            for pressed in [true,false]{
                frame(app,vec![egui::Event::PointerMoved(pos),egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:Default::default()}]);
            }
        };
        let wait=|app:&mut NativeApp|{
            let start=std::time::Instant::now();
            while app.local.since.is_some()||app.local.stopping()||app.pending.is_some(){
                assert!(start.elapsed().as_secs()<140);
                std::thread::sleep(std::time::Duration::from_millis(60));
                frame(app,vec![]);
            }
            assert_eq!(app.local.error,None);
        };
        wait(&mut app);
        click(&mut app,"model-load");
        wait(&mut app);
        assert!(app.local.ready);
        app.messages[0]="What is 23 plus 19? Output only the integer.".into();
        click(&mut app,"model-send");
        wait(&mut app);
        assert!(app.messages[0].is_empty());
        assert_eq!(app.local.cards[&0][1].blocks[0].body.trim(),"42");
        println!("real chat completion {:?}",app.local.metrics);
        app.messages[0]="Repeat your previous answer exactly. Output only the integer.".into();
        ctx.memory_mut(|mem|mem.request_focus(egui::Id::new(("agent-draft",0usize))));
        frame(&mut app,vec![egui::Event::Key{key:egui::Key::Enter,physical_key:None,pressed:true,repeat:false,modifiers:egui::Modifiers::NONE}]);
        assert_eq!(app.local.waiting,Some(0));
        assert!(!app.messages[0].contains('\n'));
        wait(&mut app);
        assert_eq!(app.local.last_context[&0],1);
        assert_eq!(app.local.cards[&0][3].blocks[0].body.trim(),"42");
        app.messages.push("What is 5 plus 6? Answer only with the number.".into());
        app.current_message=1;
        click(&mut app,"model-send");
        wait(&mut app);
        assert_eq!(app.local.last_context[&1],0);
        assert_eq!(app.local.history[&1].len(),1);
        click(&mut app,"model-context");
        assert!(app.local.isolated.contains(&1));
        assert!(!app.local.history.contains_key(&1));
        assert_eq!(app.local.history[&0].len(),2);
        app.current_message=0;
        app.messages[0]="Write a long essay of at least 1000 words about the Rust programming language.".into();
        click(&mut app,"model-send");
        assert_eq!(app.local.waiting,Some(0));
        let begin=std::time::Instant::now();
        while app.local.cards[&0].len()<6{
            assert!(begin.elapsed().as_secs()<30);
            assert_eq!(app.local.error,None);
            std::thread::sleep(std::time::Duration::from_millis(30));
            frame(&mut app,vec![]);
        }
        assert_eq!(app.local.waiting,Some(0));
        assert!(!app.local.cards[&0][5].blocks[0].body.is_empty());
        println!("first visible fragment after {:?}",begin.elapsed());
        click(&mut app,"model-stop");
        wait(&mut app);
        assert!(!app.messages[0].is_empty());
        assert_eq!(app.local.cards[&0].len(),6);
        assert_eq!(app.local.history[&0].len(),2);
        assert_eq!(app.local.cards[&0][5].role,5);
        assert!(!app.local.active());
    }

    #[test]
    fn python_agent_controls_navigate_and_keep_draft_at_desktop_sizes(){
        for (width,height,uk) in [(1390.,880.,false),(3440.,1440.,true)]{
            let fixture=Fixture::new();
            let ctx=egui::Context::default();
            let mut app=NativeApp::new(Workspace::new(&fixture.0).unwrap(),&ctx,false,
                std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
            app.uk=uk;
            app.messages[0]="draft retained".into();
            app.local.history.insert(0,vec![("question".into(),"answer".into())]);
            let screen=egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(width,height));
            let frame=|app:&mut NativeApp,events|{
                let _=ctx.run(egui::RawInput{screen_rect:Some(screen),events,..Default::default()},|ctx|app.draw(ctx));
            };
            for _ in 0..5{frame(&mut app,vec![]);}
            let click=|app:&mut NativeApp,id:egui::Id|{
                let rect=ctx.data(|d|d.get_temp::<egui::Rect>(id)).unwrap();
                assert!(screen.contains_rect(rect),"{rect:?} {screen:?}");
                let pos=rect.center();
                for pressed in [true,false]{
                    frame(app,vec![egui::Event::PointerMoved(pos),egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:Default::default()}]);
                }
            };
            for (label,expected) in [(if uk{"Хід роботи"}else{"Progress"},Some(false)),(if uk{"Результати"}else{"Results"},Some(true)),(if uk{"Результати"}else{"Results"},None)]{
                click(&mut app,egui::Id::new(("action-test",label,31u32)));
                assert_eq!(app.agent_detail,expected);
            }
            click(&mut app,egui::Id::new("model-context"));
            assert!(app.local.isolated.contains(&0)&&!app.local.history.contains_key(&0));
            click(&mut app,egui::Id::new("model-context"));
            assert!(!app.local.isolated.contains(&0));
            assert_eq!(app.messages[0],"draft retained");
        }
    }

    #[test]
    fn workspace_grid_and_palette_at_desktop_sizes(){
        for (width,height) in [(1390.,880.),(3440.,1440.)]{
            let fixture=Fixture::new();
            let ctx=egui::Context::default();
            let mut app=NativeApp::new(Workspace::new(&fixture.0).unwrap(),&ctx,false,
                std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
            app.uk=true;
            let screen=egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(width,height));
            let mut frame=|events| {
                let _=ctx.run(egui::RawInput{screen_rect:Some(screen),events,..Default::default()},|ctx|app.draw(ctx));
            };
            for _ in 0..5 {frame(vec![]);}
            let rects:Vec<_>=(0usize..4).map(|idx|ctx.data(|d|d.get_temp::<egui::Rect>(egui::Id::new(("workspace-action",idx))).unwrap())).collect();
            assert!(rects.iter().all(|r|screen.contains_rect(*r)));
            assert!(ctx.data(|d|d.get_temp::<f32>(egui::Id::new("chat-space")).unwrap())>100.);
            assert!(rects[0].right()<rects[1].left()&&rects[0].bottom()<rects[2].top());
            let journal=ctx.data(|d|d.get_temp::<egui::Pos2>(egui::Id::new("journal-button")).unwrap());
            for pressed in [true,false]{
                frame(vec![egui::Event::PointerMoved(journal),egui::Event::PointerButton{pos:journal,button:egui::PointerButton::Primary,pressed,modifiers:Default::default()}]);
            }
            // A nonmodal window can overlap the original card center.
            // Refresh layout/hit testing after opening it, and click an
            // actually hovered card location instead of stale geometry.
            for _ in 0..5{frame(vec![]);}
            let rect=ctx.data(|d|d.get_temp::<egui::Rect>(egui::Id::new(("workspace-action",2usize)))).unwrap();
            assert!(screen.contains_rect(rect));
            let mut target=None;
            'hit: for y in [0.5,0.15,0.85,0.3,0.7]{
                for x in [0.5,0.15,0.85,0.3,0.7]{
                    let pos=rect.min+egui::vec2(rect.width()*x,rect.height()*y);
                    frame(vec![egui::Event::PointerMoved(pos)]);
                    frame(vec![]);
                    if ctx.data(|d|d.get_temp::<bool>(egui::Id::new(("workspace-action-hovered",2usize)))).unwrap_or(false){
                        target=Some(pos);
                        break 'hit;
                    }
                }
            }
            let pos=target.expect("Command palette card has no exposed interactive point with journal open");
            for pressed in [true,false]{
                frame(vec![egui::Event::PointerMoved(pos),egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:Default::default()}]);
            }
            assert!(app.show_journal);
            assert_eq!(app.picker,Some(2),"Exposed palette card click failed at {width}x{height}, point={pos:?}");
        }
    }

    #[test]
    fn editor_preferences_read_legacy_and_validate_custom_state(){
        let mut session=Session{layout:Layout::default(),editor:EditorPrefs::default(),paths:vec![],active:0,uk:true,theme:"dark".into()};
        let legacy=session.encode().unwrap();
        assert_eq!(&legacy[..11],b"BCSESSION1\0");
        assert_eq!(Session::decode(&legacy).unwrap(),session);
        session.editor=EditorPrefs{size:22,numbers:false,active_line:true};
        let mut bytes=session.encode().unwrap();
        assert_eq!(Session::decode(&bytes).unwrap(),session);
        bytes[12]=4;
        assert!(Session::decode(&bytes).is_err());
        bytes[12]=0;
        session.layout=Layout{visible:37,sides:13,widths:[0,321,440,256],composer:210};
        let layout=session.encode().unwrap();
        assert_eq!(Session::decode(&layout).unwrap(),session);
        for end in 0..layout.len(){assert!(Session::decode(&layout[..end]).is_err());}
        for i in [13,14]{let mut bad=layout.clone(); bad[i]=255;assert!(Session::decode(&bad).is_err());}
        session.layout.widths[0]=12;
        assert!(session.encode().is_err());
        bytes[11]=255;
        assert!(Session::decode(&bytes).is_err());
    }

    #[test]
    fn hardware_observations_preserve_unknown_and_zero(){
        assert_eq!(observed_mib(None,"Unknown"),"Unknown");
        assert_eq!(observed_mib(Some(0),"Unknown"),"0.0 MiB");
        assert_eq!(observed_mib(Some(1048576),"Unknown"),"1.0 MiB");
        assert!(ModelPanel::default().hardware.is_none());
    }
    #[test]
    fn local_model_list_is_scoped_and_rejects_invalid_metadata(){
        let f=Fixture::new();
        let w=Workspace::new(&f.0).unwrap();
        assert!(w.model_list().is_err());
        fs::create_dir(f.0.join("models")).unwrap();
        fs::create_dir(f.0.join("models/dir.gguf")).unwrap();
        fs::write(f.0.join("models/readme.md"),"data").unwrap();
        fs::write(f.0.join("models/model.GGUF"),"bad").unwrap();
        let list=w.model_list().unwrap();
        assert_eq!(list.entries.len(),1);
        assert!(w.inspect_model(&list.entries[0].path).is_err());
        assert!(w.inspect_model(Path::new("models/../outside.gguf")).is_err());
    }

    #[test]
    #[ignore="requires an explicit local workspace containing GGUF files"]
    fn inspect_local_models_smoke(){
        let root=PathBuf::from(std::env::var_os("BLACKCHPOK_MODEL_TEST_ROOT").unwrap());
        let w=Workspace::new(&root).unwrap();
        let files=w.model_list().unwrap();
        assert!(!files.entries.is_empty());
        for file in files.entries{
            let report=w.inspect_model(&file.path).unwrap();
            let m=report.metadata();
            if let ModelReport::Layout(layout)=&report{
                assert_eq!(layout.storage_type_counts.values().sum::<u64>(),m.tensor_count);
                println!("tensor bytes={}",layout.tensor_data_bytes);
            }
            use crate::context_policy::{estimate_kv,KvFormat};
            let mib=m.uniform_kv_shape(1).and_then(|s|estimate_kv(s,KvFormat::F16,KvFormat::F16,4096,0))
                .map(|v|v.payload_bytes/1048576);
            println!("{} layers={:?} context={:?} F16 MiB={:?}",m.architecture,m.layers,m.context_length,mib);
        }
    }

    #[test]
    fn export_filter_preserves_original_indices_and_resets_page(){
        let mut md="# Demo\n\n- **Повідомлень:** 51\n\n".to_owned();
        for i in 0..51{
            md.push_str(&format!("**ВИ** · 01.01.2026 12:{i:02}\n\nПривіт {i}\n\n---\n\n"));
        }
        let mut view=ExportView::parse(&md[..md.len()-1]).unwrap();
        assert_eq!(view.visible_indices().len(),24);
        view.page=2;
        assert_eq!(view.visible_indices(),[48,49,50]);
        view.query=" ПРИВІТ 49 ".into();
        view.filter_messages();
        assert_eq!(view.visible_indices(),[49]);
        view.query="missing".into();
        view.filter_messages();
        assert!(view.visible_indices().is_empty());
        view.query.clear();
        view.filter_messages();
        assert_eq!(view.hits.len(),51);
    }

    #[test]
    fn exported_chat_validates_roles_count_and_code_boundaries(){
        let md="# Demo\n\n- **Створено:** 01.01.2026 12:00\n- **Повідомлень:** 2\n\n**ВИ** · 01.01.2026 12:00\n\nПривіт\n\n---\n\n**АГЕНТ** · 01.01.2026 12:01\n\nText\n```rs\nlet x=1;\n\n---\n\n**ВИ** · 00:00\n```\n\n---\n";
        let export=ExportView::parse(&md.replace('\n',"\r\n")).unwrap();
        let followed=md.replace("** 2\n","** 3\n")+"\n**ІНСТРУМЕНТ** · 01.01.2026 12:02\n\nOK\n\n---\n";
        let mut three=ExportView::parse(&followed).unwrap();
        three.only_code=true;
        three.filter_messages();
        assert_eq!(three.visible_indices(),[1]);
        three.query="LET X".into();
        three.filter_messages();
        assert_eq!(three.visible_indices(),[1]);
        three.query="OK".into();
        three.filter_messages();
        assert!(three.visible_indices().is_empty());
        assert_eq!(three.cards.len(),3);
        assert_eq!(three.cards[2].role,3);
        assert_eq!(three.cards[2].blocks[0].body,"OK");
        assert_eq!(export.cards.len(),2);
        assert_eq!(export.cards[1].role,2);
        assert_eq!(export.cards[1].blocks[1].language,"rs");
        assert!(export.cards[1].blocks[1].body.contains("---"));
        assert!(ExportView::parse(&md.replace("** 2\n","** 3\n")).is_none());
        assert!(ExportView::parse(&md.replace("АГЕНТ","OTHER")).is_none());
        assert!(ExportView::parse(&md[..md.len()-4]).is_none());
    }

    #[test]
    fn export_does_not_replace_draft_or_open_editor(){
        let fixture=Fixture::new();
        let ctx=egui::Context::default();
        let mut app=NativeApp::new(Workspace::new(&fixture.0).unwrap(),&ctx,false,
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
        app.messages[0]="unsent".into();
        let text="# Test\n\n- **Повідомлень:** 1\n\n**ВИ** · 01.01.2026 01:02\n\nHi\n\n---\n";
        app.show_export(ExportView::parse(text));
        assert_eq!(app.current_message,1);
        assert_eq!(app.messages[0],"unsent");
        assert_eq!(app.exports[&1].title,"Test");
        assert!(app.tabs.current().is_none());
        app.show_export(None);
        assert_eq!(app.exports.len(),1);
    }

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
        let id=tabs.current_mut().unwrap().id;
        tabs.reorder(1,0);
        assert_eq!(tabs.active,0);
        assert_eq!(tabs.current_mut().unwrap().id,id);
        tabs.reorder(0,1);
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
        let state = Session { layout:Layout::default(),editor:EditorPrefs::default(),paths: vec!["a.rs".into(), "b.rs".into()], active: 1,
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
