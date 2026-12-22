//! Rust desktop and popup renderer for Windows/Linux/macOS.
//! Compatibility renderer and opt-in standalone local workspace.
//! Standalone migration panel invokes an explicitly approved native supervisor; no shell or embedded Python interpreter.
#![forbid(unsafe_code)]

use eframe::egui;
mod blackchpok_workspace;
use self::blackchpok_workspace as workspace;
mod blackchpok_migration_panel;
use self::blackchpok_migration_panel as migration_panel;
mod blackchpok_github_progress;
use self::blackchpok_github_progress as github_progress;
use blackchpok_point_edit::{context_policy, native_gguf};
mod blackchpok_local_chat;
use self::blackchpok_local_chat as local_chat;
mod blackchpok_chain_panel;
use self::blackchpok_chain_panel as chain_panel;
use std::io::{self, Read};
use std::sync::{Arc, Mutex};

const MAGIC: &[u8] = b"BCMENU2\0";
const MAX_WIRE: usize = 256 * 1024;
const MAX_ROWS: usize = 512;
const MAX_TEXT: usize = 4096;

#[derive(Debug, Clone)]
struct Row {
    kind: u8, // 0 separator, 1 action, 2 heading/disabled
    label: String,
}

#[derive(Debug)]
struct Menu {
    dark: bool,
    ukrainian: bool,
    title: String,
    rows: Vec<Row>,
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], &'static str> {
        if n > self.0.len() {
            return Err("truncated menu");
        }
        let (value, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(value)
    }
    fn byte(&mut self) -> Result<u8, &'static str> {
        Ok(self.take(1)?[0])
    }
    fn count(&mut self) -> Result<usize, &'static str> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()) as usize)
    }
    fn text(&mut self) -> Result<String, &'static str> {
        let len = self.count()?;
        if len > MAX_TEXT {
            return Err("long menu text");
        }
        String::from_utf8(self.take(len)?.to_vec()).map_err(|_| "invalid UTF-8")
    }
}

fn parse(data: &[u8]) -> Result<Menu, &'static str> {
    if data.len() > MAX_WIRE {
        return Err("menu too large");
    }
    let mut r = Reader(data);
    if r.take(MAGIC.len())? != MAGIC {
        return Err("invalid menu version");
    }
    let dark = match r.byte()? {
        0 => false,
        1 => true,
        _ => return Err("invalid theme"),
    };
    let ukrainian = match r.byte()? {
        0 => false,
        1 => true,
        _ => return Err("invalid language"),
    };
    let title = r.text()?;
    let count = r.count()?;
    if !(1..=MAX_ROWS).contains(&count) {
        return Err("invalid menu count");
    }
    let mut rows = Vec::with_capacity(count);
    for _ in 0..count {
        let kind = r.byte()?;
        let label = r.text()?;
        if kind > 2 || (kind == 0) != label.is_empty() {
            return Err("invalid menu row");
        }
        rows.push(Row { kind, label });
    }
    if !r.0.is_empty() {
        return Err("trailing menu data");
    }
    Ok(Menu {
        dark,
        ukrainian,
        title,
        rows,
    })
}

struct App {
    menu: Menu,
    search: String,
    selection: Option<usize>,
    result: Arc<Mutex<Option<usize>>>,
    first: bool,
    smoke: bool,
    frames: usize,
}

impl App {
    fn new(menu: Menu, result: Arc<Mutex<Option<usize>>>, smoke: bool) -> Self {
        Self {
            menu,
            search: String::new(),
            selection: None,
            result,
            first: true,
            smoke,
            frames: 0,
        }
    }

    fn actions(&self) -> Vec<usize> {
        let needle = self.search.trim().to_lowercase();
        self.menu
            .rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                (row.kind == 1 && row.label.to_lowercase().contains(&needle)).then_some(index)
            })
            .collect()
    }

    fn move_selection(&mut self, actions: &[usize], down: bool) {
        if actions.is_empty() {
            self.selection = None;
            return;
        }
        let position = self
            .selection
            .and_then(|s| actions.iter().position(|&a| a == s));
        let next = match (position, down) {
            (Some(p), true) => (p + 1) % actions.len(),
            (Some(p), false) => (p + actions.len() - 1) % actions.len(),
            (None, true) => 0,
            (None, false) => actions.len() - 1,
        };
        self.selection = Some(actions[next]);
    }

    fn choose(&self, ctx: &egui::Context, index: usize) {
        if self.menu.rows.get(index).is_some_and(|row| row.kind == 1) {
            *self.result.lock().unwrap() = Some(index);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn draw(&mut self, ctx: &egui::Context) {
        let accent = if self.menu.dark {
            egui::Color32::from_rgb(77, 221, 198)
        } else {
            egui::Color32::from_rgb(0, 108, 95)
        };
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("BLACK CH·POK").size(19.0).strong());
                ui.label(egui::RichText::new("IDE").size(16.0).strong().color(accent));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("×").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
            });
            ui.separator();
            ui.heading(&self.menu.title);
            let search = ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text(if self.menu.ukrainian {
                        "Пошук"
                    } else {
                        "Search"
                    })
                    .desired_width(f32::INFINITY),
            );
            if self.first {
                search.request_focus();
                self.first = false;
            }
            if search.changed() {
                self.selection = None;
            }
            let actions = self.actions();
            let (up, down, enter, escape) = ctx.input(|i| {
                (
                    i.key_pressed(egui::Key::ArrowUp),
                    i.key_pressed(egui::Key::ArrowDown),
                    i.key_pressed(egui::Key::Enter),
                    i.key_pressed(egui::Key::Escape),
                )
            });
            if up || down {
                self.move_selection(&actions, down);
            }
            if escape {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            if enter {
                if let Some(index) = self.selection.or_else(|| actions.first().copied()) {
                    self.choose(ctx, index);
                }
            }
            ui.label(
                egui::RichText::new(format!(
                    "{} / {}",
                    actions.len(),
                    self.menu.rows.iter().filter(|r| r.kind == 1).count()
                ))
                .color(accent),
            );
            ui.separator();
            let needle = self.search.trim().to_lowercase();
            let mut picked = None;
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (index, row) in self.menu.rows.iter().enumerate() {
                        match row.kind {
                            0 if needle.is_empty() => {
                                ui.separator();
                            }
                            2 if needle.is_empty()
                                || row.label.to_lowercase().contains(&needle) =>
                            {
                                ui.label(egui::RichText::new(&row.label).weak());
                            }
                            1 if actions.contains(&index) => {
                                let selected = self.selection == Some(index);
                                let response = ui.add_sized(
                                    [ui.available_width(), 32.0],
                                    egui::Button::new(egui::RichText::new(&row.label).size(14.0))
                                        .selected(selected),
                                );
                                if response.clicked() {
                                    picked = Some(index);
                                }
                                if selected && (up || down) {
                                    response.scroll_to_me(Some(egui::Align::Center));
                                }
                            }
                            _ => {}
                        }
                    }
                    if actions.is_empty() {
                        ui.label(if self.menu.ukrainian {
                            "Нічого не знайдено"
                        } else {
                            "No results"
                        });
                    }
                });
            if let Some(index) = picked {
                self.choose(ctx, index);
            }
        });
    }
}

impl eframe::App for App {
    fn clear_color(&self,visuals:&egui::Visuals)->[f32;4]{opaque_clear_color(visuals)}
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.draw(ctx);
        if !self.smoke{pace_native_frame(ctx);}
        if self.smoke {
            self.frames += 1;
            if self.frames >= 3 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ctx.request_repaint();
            }
        }
    }
}

// Host-wide across workspace roots, installations and user profiles sharing
// the OS network namespace. No packets are sent, read or acted upon. The OS
// releases this reservation on exit, including a crash. No stale PID files.
fn reserve_desktop(port: u16) -> io::Result<std::net::UdpSocket> {
    std::net::UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, port))
}

const DESKTOP_PORT: u16 = 47831;

fn single_desktop(
    open: impl FnOnce() -> Result<(), Box<dyn std::error::Error>>,
) -> Result<(), Box<dyn std::error::Error>> {
    let _reservation = match reserve_desktop(DESKTOP_PORT) {
        Ok(socket) => socket,
        Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
            eprintln!("BLACK CH·POK IDE is already running or local UDP port 47831 is busy. / IDE вже запущено або локальний порт UDP 47831 зайнято.");
            return Ok(());
        }
        Err(e) => return Err(e.into()),
    };
    open()
}

#[test]
fn desktop_reservation_excludes_competitors_and_releases_on_drop() {
    let guard = reserve_desktop(0).unwrap();
    let port = guard.local_addr().unwrap().port();
    let other = std::thread::spawn(move || reserve_desktop(port)).join().unwrap();
    assert_eq!(other.unwrap_err().kind(), io::ErrorKind::AddrInUse);
    drop(guard);
    let _next = reserve_desktop(port).unwrap();
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    if let Some(mode) = args.next() {
        if mode == "--native-workspace" || mode == "--native-workspace-smoke" {
            let root = args.next().ok_or("Expected an explicit workspace directory")?;
            if args.next().is_some() { return Err("Unexpected workspace argument".into()); }
            let smoke = mode == "--native-workspace-smoke";
            let launch = || workspace::run(std::path::PathBuf::from(root), smoke);
            // A skipped smoke run must never produce a successful test exit.
            if smoke {
                let _reservation = reserve_desktop(DESKTOP_PORT)?;
                return launch();
            }
            return single_desktop(launch);
        }
    }
    if std::env::args().nth(1).as_deref() == Some("--desktop") {
        return single_desktop(desktop);
    }
    let smoke = std::env::args().nth(1).as_deref() == Some("--smoke-window");
    let mut wire = Vec::new();
    io::stdin()
        .take((MAX_WIRE + 1) as u64)
        .read_to_end(&mut wire)?;
    let menu =
        parse(&wire).map_err(|message| io::Error::new(io::ErrorKind::InvalidData, message))?;
    let dark = menu.dark;
    let result = Arc::new(Mutex::new(None));
    let shared = result.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(atom_icon())
            .with_inner_size([440.0, 520.0])
            .with_min_inner_size([300.0, 240.0]),
        ..stable_native_options()
    };
    eframe::run_native(
        "BLACK CH·POK IDE — Menu",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_visuals(if dark {
                egui::Visuals::dark()
            } else {
                egui::Visuals::light()
            });
            Ok(Box::new(App::new(menu, shared, smoke)))
        }),
    )?;
    match *result.lock().unwrap() {
        Some(index) => println!("SELECT {index}"),
        None => println!("CANCEL"),
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("Rust menu: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Vec<u8> {
        let mut data = MAGIC.to_vec();
        data.extend_from_slice(&[1, 1]);
        fn field(data: &mut Vec<u8>, text: &str) {
            data.extend_from_slice(&(text.len() as u16).to_le_bytes());
            data.extend_from_slice(text.as_bytes());
        }
        field(&mut data, "Файл");
        data.extend_from_slice(&4u16.to_le_bytes());
        for (kind, label) in [(1, "Відкрити"), (0, ""), (2, "Недоступно"), (1, "Зберегти")]
        {
            data.push(kind);
            field(&mut data, label);
        }
        data
    }

    #[test]
    fn wire_and_keyboard_preserve_original_indices() {
        let data = fixture();
        let menu = parse(&data).unwrap();
        assert_eq!(menu.title, "Файл");
        assert!(menu.ukrainian);
        let mut english = data.clone();
        english[MAGIC.len() + 1] = 0;
        assert!(!parse(&english).unwrap().ukrainian);
        english[MAGIC.len() + 1] = 2;
        assert!(parse(&english).is_err());
        for n in 0..data.len() {
            assert!(parse(&data[..n]).is_err());
        }
        let mut trailing = data.clone();
        trailing.push(0);
        assert!(parse(&trailing).is_err());
        let mut app = App::new(menu, Arc::new(Mutex::new(None)), false);
        let actions = app.actions();
        assert_eq!(actions, [0, 3]);
        app.move_selection(&actions, false);
        assert_eq!(app.selection, Some(3));
        app.move_selection(&actions, true);
        assert_eq!(app.selection, Some(0));
        app.search = "ЗБЕР".into();
        assert_eq!(app.actions(), [3]);
    }

    #[test]
    fn headless_draw_produces_actual_egui_shapes_and_rejects_disabled_action() {
        let result = Arc::new(Mutex::new(None));
        let mut app = App::new(parse(&fixture()).unwrap(), result.clone(), false);
        let ctx = egui::Context::default();
        let output = ctx.run(egui::RawInput::default(), |ctx| app.draw(ctx));
        assert!(!output.shapes.is_empty());
        app.choose(&ctx, 2);
        assert_eq!(*result.lock().unwrap(), None);
        app.choose(&ctx, 3);
        assert_eq!(*result.lock().unwrap(), Some(3));
    }
}

use std::io::Write;
use std::sync::mpsc;
use std::time::{Duration, Instant};

type Frame = (u8, Vec<u8>);
fn receive(input: &mut impl Read) -> io::Result<Frame> {
    let mut header = [0; 5];
    input.read_exact(&mut header)?;
    let len = u32::from_le_bytes(header[1..].try_into().unwrap()) as usize;
    if len > MAX_WIRE {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes)?;
    Ok((header[0], bytes))
}

fn desktop() -> Result<(), Box<dyn std::error::Error>> {
    let start = Instant::now();
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(atom_icon())
            .with_inner_size([1390., 880.])
            .with_min_inner_size([640., 420.]),
        ..stable_native_options()
    };
    eframe::run_native(
        "BLACK CH·POK IDE  /  Rust",
        opts,
        Box::new(move |cc| {
            let (tx, rx) = mpsc::sync_channel(32);
            let (out, requests) = mpsc::sync_channel::<Frame>(16);
            let ctx = cc.egui_ctx.clone();
            std::thread::spawn(move || {
                let mut input = io::stdin().lock();
                while let Ok(msg) = receive(&mut input) {
                    if tx.send(msg).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
                drop(tx);
                ctx.request_repaint();
            });
            std::thread::spawn(move || {
                let mut stdout = io::stdout().lock();
                for (tag, data) in requests {
                    if stdout
                        .write_all(&[tag])
                        .and_then(|_| stdout.write_all(&(data.len() as u32).to_le_bytes()))
                        .and_then(|_| stdout.write_all(&data))
                        .and_then(|_| stdout.flush())
                        .is_err()
                    {
                        break;
                    }
                }
            });
            Ok(Box::new(Desktop {
                rx,
                out,
                start,
                ui: DeskState::default(),
            }))
        }),
    )?;
    Ok(())
}

struct Desktop {
    rx: mpsc::Receiver<Frame>,
    out: mpsc::SyncSender<Frame>,
    start: Instant,
    ui: DeskState,
}
#[derive(Default)]
struct DeskState {
    connections: [u8; 3],
    theme: String,
    dock: Dock,
    sent: String,
    tab_order: Vec<usize>,
    queue: String,
    branch: String,
    line: String,
    benchmark: Option<(Instant, u32)>,
    stats: String,
    menus: std::collections::BTreeMap<u8, (u32, Menu)>,
    uk: bool,
    ready: bool,
    palette: bool,
    query: String,
    chat: Vec<ChatCard>,
    snippet: Option<Snippet>,
    copied: Option<(egui::Id, Instant)>,
    prompt: String,
    log: String,
    base: String,
    draft: String,
    rev: String,
    editable: bool,
    saving: bool,
    conflict: Option<String>,
    error: bool,
    confirm: bool,
    generating: Option<Instant>,
    startup: u128,
}

fn highlight(ui: &egui::Ui, text: &dyn egui::TextBuffer, width: f32) -> Arc<egui::Galley> {
    highlight_sized(ui,text,width,15.,"")
}

// Each token is a slice of the input, including all whitespace. The editor's
// Unicode cursor offsets must still point into exactly the same text.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum Token { Word, String, Comment, Call, Plain }

fn token<'a>(input:&'a str,lang:&str)->(&'a str,Token){
    let b=input.as_bytes();
    let Some(&first)=b.first() else{return ("",Token::Plain)};
    let python=matches!(lang,"py"|"python"|"pyw");
    let hashes=python || matches!(lang,"sh"|"bash"|"toml"|"yaml"|"yml"|"ps1");
    if (hashes && first==b'#') || (!hashes && input.starts_with("//")){
        return (&input[..input.find('\n').unwrap_or(input.len())],Token::Comment);
    }
    if !hashes && input.starts_with("/*"){
        let end=input[2..].find("*/").map_or(input.len(),|i|i+4);
        return (&input[..end],Token::Comment);
    }
    let rust=matches!(lang,"rs"|"rust");
    let single=first==b'\'' && (!rust || input[1..].chars().next().is_some_and(|c|
        c=='\\'||input[1+c.len_utf8()..].starts_with('\'')));
    if first==b'"'||single||first==96 {
        let triple=python && b.get(1)==Some(&first) && b.get(2)==Some(&first);
        let n=if triple{3}else{1};
        let mut escaped=false;
        for (i,c) in input[n..].char_indices(){
            if !triple && first!=96 && c=='\n'{return (&input[..n+i],Token::String);}
            if escaped{escaped=false;continue;}
            if c=='\\'{escaped=true;continue;}
            if c==first as char && input[n+i..].starts_with(&input[..n]){
                return (&input[..n+i+n],Token::String);
            }
        }
        return (input,Token::String);
    }
    let word=|c:char|c.is_alphanumeric()||c=='_';
    if input.starts_with(word){
        let end=input.find(|c|!word(c)).unwrap_or(input.len());
        let call=input[end..].starts_with('(')||input[end..].starts_with("!(");
        return (&input[..end],if call{Token::Call}else{Token::Word});
    }
    if input.starts_with(char::is_whitespace){
        return (&input[..input.find(|c:char|!c.is_whitespace()).unwrap_or(input.len())],Token::Plain);
    }
    (&input[..input.chars().next().unwrap().len_utf8()],Token::Plain)
}

#[test]
fn tokens_preserve_unicode_comments_escapes_and_lifetimes(){
    for (lang,source) in [
        ("rs","fn café<'a>(s: &'a str){println!(\"// 🦀\");} // тест\r\n"),
        ("py","print(\"a\\\"#x\") # note\nn = 4 // 2\n"),
        ("rs","/* тест */ let msg = \"🧩\";"),
        ("py","\"\"\"multi\n# text\"\"\"\n"),
    ]{
        let mut remaining=source;
        let mut rebuilt=String::new();
        while !remaining.is_empty(){
            let (piece,_)=token(remaining,lang);
            assert!(!piece.is_empty());
            rebuilt.push_str(piece);
            remaining=&remaining[piece.len()..];
        }
        assert_eq!(rebuilt,source);
    }
    assert_eq!(token("println!(x)","rs"),("println",Token::Call));
    assert_eq!(token("'a str","rs"),("'",Token::Plain));
    assert_eq!(token("// 2","py").1,Token::Plain);
    assert_eq!(token("# тест\nx","py"),("# тест",Token::Comment));
    assert_eq!(token("\"x\\\"y\" // z","rs"),("\"x\\\"y\"",Token::String));
}

fn highlight_sized(ui:&egui::Ui,text:&dyn egui::TextBuffer,width:f32,size:f32,lang:&str)->Arc<egui::Galley>{
    highlight_style(ui,text,width,size,lang,Default::default())
}
fn highlight_style(ui:&egui::Ui,text:&dyn egui::TextBuffer,width:f32,size:f32,lang:&str,style:workspace::blackchpok_workbench_live_views::Style)->Arc<egui::Galley>{
    let dark=ui.visuals().dark_mode;
    let key=(text.as_str(),lang,size.to_bits(),dark,ui.visuals().text_color(),style.accent(dark));
    // Cache token colors only. Wrapping, DPI and font atlas remain egui's responsibility.
    let cached=ui.ctx().memory_mut(|m|m.caches.cache::<SyntaxCache>().get(key));
    let mut job=if cached.text==key.0{(*cached).clone()}else{syntax_job(key)};
    job.wrap.max_width=width;
    ui.fonts_mut(|f|f.layout_job(job))
}

type SyntaxKey<'a>=(&'a str,&'a str,u32,bool,egui::Color32,egui::Color32);
type SyntaxCache=egui::cache::FrameCache<Arc<egui::text::LayoutJob>,SyntaxComputer>;
#[derive(Default)]
struct SyntaxComputer;
impl egui::cache::ComputerMut<SyntaxKey<'_>,Arc<egui::text::LayoutJob>> for SyntaxComputer{
    fn compute(&mut self,key:SyntaxKey<'_>)->Arc<egui::text::LayoutJob>{Arc::new(syntax_job(key))}
}
fn syntax_job((source,lang,size,dark,base,accent):SyntaxKey<'_>)->egui::text::LayoutJob{
    let size=f32::from_bits(size);
    let mut job=egui::text::LayoutJob::default();
    let mut remaining=source;
    let mut start=0;
    let mut previous=base;
    let mut offset=0;
    let lang=lang.to_ascii_lowercase();
    let rgb=egui::Color32::from_rgb;
    while !remaining.is_empty(){
        let (word,kind)=token(remaining,&lang);
        let color = match word {
            _ if kind==Token::String=>if dark{rgb(163,222,162)}else{rgb(31,112,60)},
            _ if kind==Token::Comment=>if dark{rgb(144,163,184)}else{rgb(90,103,109)},
            "enum"|"mod"|"trait"|"where"|"as"|"loop"|"break"|"continue"|"move"|"ref"|"crate"|"super"|"static"|"unsafe"|"extern"|"raise"|"with"|"yield"|"pass"|"lambda"|"and"|"or"|"not"|
            "pub" | "fn" | "struct" | "impl" | "let" | "mut" | "use" | "def" | "from"
            | "import" | "class" | "return" | "for" | "in" | "while" | "if" | "else" | "elif"
            | "try" | "except" | "match" | "async" | "await" | "const" | "function" | "var" => {
                accent
            }
            "true" | "false" | "True" | "False" | "None" | "null" | "self" | "Self" | "String"
            | "str" | "int" | "bool" => {
                if dark {
                    egui::Color32::from_rgb(185, 173, 250)
                } else {
                    egui::Color32::from_rgb(124, 92, 191)
                }
            }
            _ if word.starts_with(|c: char| c.is_ascii_digit()) => {
                if dark {
                    egui::Color32::from_rgb(255, 193, 122)
                } else {
                    egui::Color32::from_rgb(160, 73, 21)
                }
            }
            _ if kind==Token::Call=>if dark{rgb(125,187,255)}else{rgb(22,91,161)},
            _ => base,
        };
        if color!=previous{
            if offset>start{
                job.append(&source[start..offset],0.,egui::TextFormat::simple(egui::FontId::monospace(size),previous));
            }
            start=offset;
            previous=color;
        }
        offset+=word.len();
        remaining=&remaining[word.len()..];
    }
    if start<offset{
        job.append(&source[start..offset],0.,egui::TextFormat::simple(egui::FontId::monospace(size),previous));
    }
    job
}

#[test]
fn syntax_cache_reuses_unchanged_consumers(){
    let mut cache=SyntaxCache::default();
    let key=("fn run() {}","rs",15f32.to_bits(),true,egui::Color32::WHITE,egui::Color32::GREEN);
    let first=cache.get(key);
    let mut changed=key;
    changed.5=egui::Color32::YELLOW;
    let next=cache.get(changed);
    assert_ne!(first.sections[0].format.color,next.sections[0].format.color);
    assert!(Arc::ptr_eq(&first,&cache.get(key)));
    changed.0="fn next() {}";
    assert_eq!(cache.get(changed).text,changed.0);
}

fn request(out: &mpsc::SyncSender<Frame>, tag: u8, value: &str) -> bool {
    value.len() <= MAX_WIRE
        && !value.contains('\0')
        && out.try_send((tag, value.as_bytes().to_vec())).is_ok()
}
impl DeskState {
    fn dirty(&self) -> bool {
        self.base != self.draft
    }
    fn buffer(&mut self, v: String) {
        if self.dirty() || self.saving {
            self.conflict = Some(v);
            return;
        }
        if let Some((rev, body)) = v.split_once('\n') {
            self.rev = rev.into();
            self.editable = body.starts_with('+');
            self.draft = body.strip_prefix('+').unwrap_or_default().to_owned();
            self.base.clone_from(&self.draft);
        }
    }
    fn paint_theme(&self, ctx: &egui::Context) {
        ctx.set_theme(if self.theme != "light" {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        });
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            ctx.style_mut_of(theme, |style| {
                use egui::Color32 as Color;
                let dark = theme == egui::Theme::Dark;
                style.animation_time = 0.18;
                style.spacing.window_margin = egui::Margin::same(12);
                style.visuals.widgets.noninteractive.fg_stroke.color = if dark {
                    Color::from_rgb(229, 233, 240)
                } else {
                    Color::from_rgb(38, 37, 30)
                };
                style.visuals.widgets.noninteractive.bg_stroke.color = if dark {
                    Color::from_rgb(51, 61, 75)
                } else {
                    Color::from_rgb(229, 227, 216)
                };
                style.visuals.widgets.hovered.bg_fill = if dark {
                    Color::from_rgb(48, 56, 69)
                } else {
                    Color::from_rgb(236, 234, 222)
                };
                style.spacing.button_padding = egui::vec2(9., 5.);
                style.spacing.item_spacing = egui::vec2(6., 5.);
                style.visuals.panel_fill = if dark {
                    Color::from_rgb(29, 34, 44)
                } else {
                    Color::from_rgb(240, 239, 233)
                };
                style.visuals.extreme_bg_color = if dark {
                    Color::from_rgb(20, 24, 32)
                } else {
                    Color::WHITE
                };
                style.visuals.selection.bg_fill = if dark {
                    Color::from_rgb(24, 87, 88)
                } else {
                    Color::from_rgb(244, 228, 218)
                };
                style.visuals.widgets.inactive.bg_fill = if dark {
                    Color::from_rgb(37, 43, 54)
                } else {
                    Color::from_rgb(255, 255, 255)
                };
                if dark && self.theme == "black" {
                    let v = &mut style.visuals;
                    v.panel_fill = Color::from_gray(9);
                    v.window_fill = Color::from_gray(14);
                    v.extreme_bg_color = Color::BLACK;
                    v.widgets.inactive.bg_fill = Color::from_rgb(23, 23, 27);
                    v.widgets.hovered.bg_fill = Color::from_rgb(37, 37, 43);
                    v.widgets.noninteractive.bg_stroke.color = Color::from_gray(48);
                    v.widgets.noninteractive.fg_stroke.color = Color::from_gray(244);
                    v.selection.bg_fill = Color::from_rgb(19, 76, 61);
                } else {
                    style.visuals.window_fill = style.visuals.panel_fill;
                }
                style.visuals.widgets.inactive.weak_bg_fill =
                    style.visuals.widgets.inactive.bg_fill;
                style.visuals.widgets.hovered.weak_bg_fill = style.visuals.widgets.hovered.bg_fill;
                style.visuals.widgets.inactive.fg_stroke.color =
                    style.visuals.widgets.noninteractive.fg_stroke.color;
            });
        }
    }
    fn apply(&mut self, ctx: &egui::Context, (tag, data): Frame) -> Result<(), &'static str> {
        if matches!(tag, b'M' | b'F' | b'T' | b'H' | b'N') {
            let mut r = Reader(&data);
            let rev = u32::from_le_bytes(r.take(4)?.try_into().unwrap());
            let menu = parse(r.0)?;
            if tag == b'M' {
                self.uk = menu.ukrainian;
                if self.theme.is_empty() {
                    self.theme = if menu.dark { "dark" } else { "light" }.into();
                }
                self.paint_theme(ctx);
            }
            self.menus.insert(tag, (rev, menu));
            return Ok(());
        }
        if tag == b'C' {
            self.chat = parse_chat(&data)?;
            return Ok(());
        }
        let s = String::from_utf8(data).map_err(|_| "utf8")?;
        match tag {
            b'U' if matches!(s.as_str(), "light" | "dark" | "black") => {
                self.theme = s;
                self.paint_theme(ctx);
            }
            b'P' => {
                self.dock = Dock::parse(&s).unwrap_or_else(|| {
                    let mut layout = Dock::default();
                    if ctx.content_rect().width() < 980. {
                        layout.visible[3] = false;
                    }
                    if ctx.content_rect().width() < 760. {
                        layout.visible[0] = false;
                    }
                    layout
                });
                self.sent = self.dock.encode();
            }
            b'B' => self.branch = s,
            b'V' => self.connections = s.as_bytes().try_into().map_err(|_| "status")?,
            b'Q' => self.queue = s,
            b'E' => self.buffer(s),
            b'L' => self.log = s,
            b'G' => {
                if s == "1" {
                    self.generating.get_or_insert_with(Instant::now);
                } else {
                    self.generating = None;
                }
            }
            b'K' => {
                self.base.clone_from(&self.draft);
                self.saving = false;
                self.error = false;
            }
            b'!' => {
                self.error = true;
                self.saving = false;
            }
            _ => return Err("tag"),
        }
        Ok(())
    }
}
impl eframe::App for Desktop {
    fn clear_color(&self,visuals:&egui::Visuals)->[f32;4]{opaque_clear_color(visuals)}
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.draw(ctx);
        pace_native_frame(ctx);
    }
}
impl Desktop {
    fn draw(&mut self, ctx: &egui::Context) {
        let s = &mut self.ui;
        loop {
            match self.rx.try_recv() {
                Ok(frame) => {
                    if s.apply(ctx, frame).is_err() {
                        s.error = true;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => {
                    if !s.dirty() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    s.saving = false;
                    s.error = true;
                    break;
                }
            }
        }
        let uk = s.uk;
        let tr = |en: &'static str, ua: &'static str| if uk { ua } else { en };
        if !s.ready && s.menus.len() >= 3 && !s.rev.is_empty() {
            s.startup = self.start.elapsed().as_millis();
            s.ready = request(&self.out, b'R', "");
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            if let Some(snippet) = s.snippet.as_mut() {
                if snippet.original != snippet.draft {
                    snippet.confirm = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                }
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && s.dirty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            s.confirm = true;
        }
        let mut action = None;
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::N)) {
            action = Some((b'M', 1));
        }
        let mut save = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S));
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::P)) {
            s.palette = !s.palette;
        }
        let labels = [
            tr("Activity", "Навігація"),
            tr("Files", "Файли"),
            tr("Terminal", "Термінал"),
            tr("Agent", "Агент"),
            tr("Queue", "Черга"),
            tr("Editor", "Редактор"),
        ];
        let dark = ctx.style().visuals.dark_mode;
        let accent = if dark {
            egui::Color32::from_rgb(101, 231, 172)
        } else {
            egui::Color32::from_rgb(180, 83, 43)
        };
        let violet = if dark {
            egui::Color32::from_rgb(185, 173, 250)
        } else {
            egui::Color32::from_rgb(124, 92, 191)
        };
        let surface = if s.theme == "black" {
            egui::Color32::BLACK
        } else if dark {
            egui::Color32::from_rgb(20, 24, 32)
        } else {
            egui::Color32::from_rgb(251, 250, 247)
        };
        let intro = (self.start.elapsed().as_secs_f32() / 0.82).min(1.);
        if intro < 1. {
            ctx.request_repaint();
        }
        let ease = 1. - (1. - intro).powi(3);
        if let Some((then, n)) = s.benchmark {
            let elapsed = then.elapsed().as_secs_f64();
            if elapsed >= 2.0 {
                s.stats = format!(
                    "{:.1} FPS · {:.2} ms/frame",
                    n as f64 / elapsed,
                    1000. * elapsed / n.max(1) as f64
                );
                s.benchmark = None;
            } else {
                s.benchmark = Some((then, n + 1));
                ctx.request_repaint();
            }
        }
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.set_min_height(38.);
                emblem(ui, 32., ease);
                ui.label(egui::RichText::new("BLACK CH·POK").strong().size(16.));
                ui.separator();
                ui.toggle_value(&mut s.palette, tr("Commands", "Команди"));

                for kind in [0, 1, 3, 5, 2, 4] {
                    if panel_icon(ui, kind, labels[kind], s.dock.visible[kind], accent) {
                        s.dock.toggle(kind);
                    }
                }
                ui.menu_button(tr("Layout", "Панелі"), |ui| {
                    if ui
                        .button(tr("Restore Python layout", "Повернути розкладку Python"))
                        .clicked()
                    {
                        let next = s.dock.epoch.wrapping_add(1);
                        s.dock = Dock::default();
                        s.dock.epoch = next;
                        ui.close();
                    }
                    for (i, name) in labels.iter().enumerate() {
                        if ui.selectable_label(s.dock.visible[i], *name).clicked() {
                            s.dock.toggle(i);
                        }
                    }
                    ui.label(tr(
                        "Drag a panel title onto another panel. Drag edges to resize.",
                        "Тягніть заголовок на іншу панель. Розмір змінюйте за межі.",
                    ));
                });
                save |= ui
                    .add_enabled(
                        s.dirty() && !s.saving,
                        egui::Button::new(tr("Save", "Зберегти")),
                    )
                    .clicked();
                ui.horizontal(|ui| {
                    if ui.button("Tk").clicked() {
                        action = Some((b'M', 0));
                    }
                    let label = |value: &str| match value {
                        "light" => tr("Light", "Світла"),
                        "black" => tr("Black", "Чорна"),
                        _ => tr("Dark", "Темна"),
                    };
                    for (code, name) in [("uk", "Українська"), ("en", "English")] {
                        if language_button(ui, code, name, uk == (code == "uk")).clicked()
                            && uk != (code == "uk")
                        {
                            s.error = !request(&self.out, b'I', code);
                        }
                    }
                    egui::ComboBox::from_id_salt("desktop-theme")
                        .selected_text(label(&s.theme))
                        .width(92.)
                        .show_ui(ui, |ui| {
                            for (value, tone) in [
                                ("dark", egui::Color32::from_rgb(45, 56, 72)),
                                ("light", egui::Color32::from_rgb(250, 240, 218)),
                                ("black", egui::Color32::BLACK),
                            ] {
                                ui.horizontal(|ui| {
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::vec2(16., 16.),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().circle(
                                        rect.center(),
                                        6.,
                                        tone,
                                        egui::Stroke::new(1_f32, egui::Color32::GRAY),
                                    );
                                    if ui
                                        .selectable_label(s.theme == value, label(value))
                                        .clicked()
                                    {
                                        s.theme = value.into();
                                        s.paint_theme(ctx);
                                        s.error = !request(&self.out, b'U', value);
                                        ui.close();
                                    }
                                });
                            }
                        });
                });
            });
        });
        egui::TopBottomPanel::top("menubar").show(ctx, |ui| {
            if let Some((_, m)) = s.menus.get(&b'M') {
                egui::MenuBar::new().ui(ui, |ui| {
                    let mut seen = std::collections::BTreeSet::new();
                    for r in &m.rows {
                        if let Some((name, _)) = r.label.split_once("   /   ") {
                            if !seen.insert(name) {
                                continue;
                            }
                            ui.menu_button(name, |ui| {
                                egui::ScrollArea::vertical()
                                    .max_height(420.)
                                    .show(ui, |ui| {
                                        for (i, item) in m.rows.iter().enumerate() {
                                            if let Some((group, title)) =
                                                item.label.split_once("   /   ")
                                            {
                                                if name == group && ui.button(title).clicked() {
                                                    action = Some((b'M', i));
                                                    if name == "Git" {
                                                        s.dock.visible[2] = true;
                                                    }
                                                    ui.close();
                                                }
                                            }
                                        }
                                    });
                            });
                        }
                    }
                });
            }
        });
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (i,title) in [tr("CHPOK chain","Блокчейн CHPOK"),tr("Global chat","Глобальний чат"),tr("AI chat","Чат ШІ")].iter().enumerate(){
                    let (state,color)=match s.connections[i]{
                        b'L'=>(tr("Online · local node","Онлайн · локальний вузол"),accent),
                        b'R'=>(tr("Local · read only","Локально · лише читання"),violet),
                        b'1'=>(tr("Online","Онлайн"),accent),
                        b'0'=>(tr("Offline","Офлайн"),ui.visuals().error_fg_color),
                        b'S'=>(tr("Starting","Запуск"),ui.visuals().warn_fg_color),
                        _=>(tr("Unconfirmed","Не підтверджено"),ui.visuals().weak_text_color()),
                    };
                    let response=ui.add(egui::Button::new(egui::RichText::new(format!("●  {title}   {state}")).color(color)).frame(false))
                        .on_hover_text(match i{
                            0=>tr("Local relay health and audit. Public network connectivity is not verified.","Стан вузла й аудиту. З’єднання з публічною мережею не перевірено."),
                            1=>tr("Open local history. Global message delivery is not verified.","Відкрити локальну історію. Доставку в глобальну мережу не підтверджено."),
                            _=>tr("Model status. Show or hide agent.","Стан моделі. Показати або сховати агента."),
                        });
                    if response.clicked(){if i==2{s.dock.toggle(3);}else{action=Some((b'N',9+i));}}
                    ui.separator();
                }
            });
            ui.horizontal(|ui| {
                ui.colored_label(accent, "Rust  /  egui");
                if ui.small_button("FPS").clicked() {
                    s.benchmark = Some((Instant::now(), 0));
                }
                ui.label(&s.stats);
                ui.label(format!(
                    "{} ms  ·  {} {}",
                    s.startup,
                    s.draft.len(),
                    tr("bytes", "байт")
                ));
                if s.conflict.is_some() {
                    ui.colored_label(
                        violet,
                        tr(
                            "Host changed · copy draft before discarding",
                            "Стан змінено · скопіюйте чернетку перед відкиданням",
                        ),
                    );
                } else if s.error {
                    ui.label(tr("Check host state", "Перевірте стан IDE"));
                }
                if s.dirty() && ui.button(tr("Discard…", "Відкинути…")).clicked() {
                    s.confirm = true;
                }
                if let Some(t) = s.generating {
                    ui.spinner();
                    ui.label(format!("{} s", t.elapsed().as_secs()));
                    ctx.request_repaint_after(Duration::from_secs(1));
                }
                ui.add(egui::Label::new(&s.branch).truncate());
            });
        });
        let visible = s.dock.visible;
        let center = s.dock.order.iter().rposition(|&k| visible[k]).unwrap_or(5);
        let mut swap = None;
        let order = s.dock.order;
        for (slot, kind) in order.into_iter().enumerate() {
            if slot > center {
                break;
            }
            let show = visible[kind];
            let size = s.dock.size[slot] as f32;
            let available = ctx.available_rect();
            let id = egui::Id::new(("dock", slot, s.dock.epoch));
            let mut body = |ui: &mut egui::Ui| {
                let bounds = ui.max_rect();
                let color = if kind % 2 == 0 { violet } else { accent };
                ui.push_id(("pane", kind), |ui| {
                    ui.horizontal(|ui| {
                        let handle = ui
                            .add(
                                egui::Label::new(
                                    egui::RichText::new(format!("     {}", labels[kind]))
                                        .color(color)
                                        .strong()
                                        .size(13.),
                                )
                                .sense(egui::Sense::click_and_drag()),
                            )
                            .on_hover_cursor(egui::CursorIcon::Grab)
                            .on_hover_text(tr(
                                "Drag onto another panel to swap positions",
                                "Перетягніть на іншу панель, щоб поміняти місцями",
                            ));
                        for x in [4., 8.] {
                            for y in [-4., 0., 4.] {
                                ui.painter().circle_filled(
                                    handle.rect.left_center() + egui::vec2(x, y),
                                    1.15,
                                    color,
                                );
                            }
                        }
                        handle.dnd_set_drag_payload(PanelDrag(slot));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .small_button("×")
                                .on_hover_text(tr("Hide panel", "Сховати панель"))
                                .clicked()
                            {
                                s.dock.toggle(kind);
                            }
                        });
                        if handle.dragged() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                        }
                        handle.context_menu(|ui| {
                            for (other, &index) in order.iter().enumerate() {
                                if other != slot && ui.button(labels[index]).clicked() {
                                    swap = Some((slot, other));
                                    ui.close();
                                }
                            }
                        });
                    });
                    ui.separator();
                    match kind {
                        0 => {
                            let names = [
                                tr("Chats", "Чати"),
                                tr("Files", "Файли"),
                                tr("Tasks", "Завдання"),
                                "Git",
                                tr("Memory", "Пам’ять"),
                                tr("Tools", "Засоби"),
                                "MCP",
                                tr("Runtime", "Рушій"),
                                tr("Settings", "Параметри"),
                            ];
                            egui::ScrollArea::vertical().show(ui, |ui| {
                                let space = ui.available_height();
                                for (i, name) in names.iter().enumerate() {
                                    if i == 8 {
                                        ui.add_space((space - 365.).max(0.));
                                    }
                                    let selected = match i {
                                        0 => visible[3],
                                        1 => visible[1],
                                        2 => visible[4],
                                        _ => false,
                                    };
                                    if ui
                                        .add_sized(
                                            [ui.available_width(), 34.],
                                            egui::Button::selectable(selected, *name),
                                        )
                                        .clicked()
                                    {
                                        match i {
                                            0 => s.dock.toggle(3),
                                            1 => s.dock.toggle(1),
                                            2 => s.dock.toggle(4),
                                            _ => action = Some((b'N', i)),
                                        }
                                    }
                                }
                            });
                        }
                        1 => {
                            if let Some((_, files)) = s.menus.get(&b'F') {
                                ui.add_space(6.);
                                ui.strong(&files.title);
                                if files.rows.iter().all(|r| r.kind != 1) {
                                    ui.add_space(10.);
                                    ui.weak(tr("No files to display", "Немає файлів для показу"));
                                    if ui.button(tr("Open folder…", "Відкрити папку…")).clicked()
                                    {
                                        action = Some((b'M', 2));
                                    }
                                }
                                ui.separator();
                                egui::ScrollArea::both().show(ui, |ui| {
                                    for (i, r) in files.rows.iter().enumerate() {
                                        if r.kind != 1 {
                                            continue;
                                        }
                                        let trimmed = r.label.trim_start();
                                        let pad = (r.label.len() - trimmed.len()) as f32 * 5.;
                                        let folder = trimmed.starts_with(['▾', '▸']);
                                        let title = if folder {
                                            trimmed[3..].trim_start()
                                        } else {
                                            trimmed
                                        };
                                        ui.horizontal(|ui| {
                                            ui.add_space(pad);
                                            let (rect, _) = ui.allocate_exact_size(
                                                egui::vec2(14., 14.),
                                                egui::Sense::hover(),
                                            );
                                            let p = ui.painter();
                                            let at = |x, y| rect.center() + egui::vec2(x, y);
                                            if folder {
                                                let open = trimmed.starts_with('▾');
                                                let line = if open {
                                                    vec![at(-5., -2.), at(0., 3.), at(5., -2.)]
                                                } else {
                                                    vec![at(-2., -5.), at(3., 0.), at(-2., 5.)]
                                                };
                                                p.add(egui::Shape::line(
                                                    line,
                                                    egui::Stroke::new(1.7_f32, violet),
                                                ));
                                            } else {
                                                p.rect_stroke(
                                                    rect.shrink2(egui::vec2(2., 1.)),
                                                    2.,
                                                    egui::Stroke::new(1.2_f32, accent),
                                                    egui::StrokeKind::Inside,
                                                );
                                                p.line_segment(
                                                    [at(-2., 0.), at(2., 0.)],
                                                    egui::Stroke::new(1_f32, accent),
                                                );
                                            }
                                            let response = ui.selectable_label(false, title);
                                            if response.clicked() {
                                                action = Some((b'F', i));
                                            }
                                            response.context_menu(|ui| {
                                                if ui.button(tr("Open", "Відкрити")).clicked()
                                                {
                                                    action = Some((b'F', i));
                                                    ui.close();
                                                }
                                                if ui
                                                    .button(tr("Copy name", "Копіювати назву"))
                                                    .clicked()
                                                {
                                                    ui.ctx().copy_text(title.into());
                                                    ui.close();
                                                }
                                            });
                                        });
                                    }
                                });
                            }
                        }
                        2 => {
                            ui.horizontal(|ui| {
                                ui.text_edit_singleline(&mut s.line);
                                if ui
                                    .button(tr(
                                        "Review in Tk terminal",
                                        "Перевірити у терміналі Tk",
                                    ))
                                    .clicked()
                                    && !s.line.is_empty()
                                {
                                    s.error = !request(&self.out, b'D', &s.line);
                                }
                            });
                            egui::ScrollArea::both()
                                .stick_to_bottom(true)
                                .show(ui, |ui| {
                                    ui.monospace(&s.log);
                                });
                        }
                        3 => {
                            if let Some((_, models)) = s.menus.get(&b'H') {
                                egui::ComboBox::from_id_salt("chat-model")
                                    .selected_text(&models.title)
                                    .width(ui.available_width())
                                    .truncate()
                                    .show_ui(ui, |ui| {
                                        for (i, r) in models.rows.iter().enumerate() {
                                            if r.kind == 1
                                                && ui
                                                    .selectable_label(
                                                        r.label == models.title,
                                                        &r.label,
                                                    )
                                                    .clicked()
                                            {
                                                action = Some((b'H', i));
                                            }
                                        }
                                    });
                            }
                            ui.separator();
                            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                                ui.add_space(10.);
                                ui.horizontal(|ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(tr("Send", "Надіслати"))
                                                    .color(surface)
                                                    .strong(),
                                            )
                                            .fill(accent),
                                        )
                                        .clicked()
                                        && !s.prompt.trim().is_empty()
                                    {
                                        if s.prompt.chars().count() <= 16000
                                            && request(&self.out, b'C', &s.prompt)
                                        {
                                            s.prompt.clear();
                                        } else {
                                            s.error = true;
                                        }
                                    }
                                    if ui.button(tr("Stop", "Зупинити")).clicked() {
                                        request(&self.out, b'X', "");
                                    }
                                });
                                let h = (s.dock.size[5] as f32)
                                    .min((ui.available_height() * 0.55).max(44.));
                                ui.allocate_ui_with_layout(
                                    egui::vec2(ui.available_width(), h),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        egui::ScrollArea::vertical()
                                            .id_salt("draft-scroll")
                                            .max_height(h)
                                            .show(ui, |ui| {
                                                ui.add_sized(
                                                    [ui.available_width(), h],
                                                    egui::TextEdit::multiline(&mut s.prompt)
                                                        .hint_text(tr(
                                                            "Message the agent…",
                                                            "Повідомлення агенту…",
                                                        )),
                                                );
                                            });
                                    },
                                );
                                let (bar, grip) = ui.allocate_exact_size(
                                    egui::vec2(ui.available_width(), 7.),
                                    egui::Sense::drag(),
                                );
                                let grip = grip.on_hover_cursor(egui::CursorIcon::ResizeVertical);
                                ui.painter().hline(
                                    bar.center().x - 24.0..=bar.center().x + 24.,
                                    bar.center().y,
                                    egui::Stroke::new(
                                        2_f32,
                                        if grip.hovered() || grip.dragged() {
                                            accent
                                        } else {
                                            ui.visuals().weak_text_color()
                                        },
                                    ),
                                );
                                if grip.dragged() {
                                    s.dock.size[5] =
                                        (h - grip.drag_delta().y).clamp(44., 1200.).round() as u32;
                                }
                                egui::ScrollArea::vertical()
                                    .stick_to_bottom(true)
                                    .show(ui, |ui| {
                                        ui.with_layout(
                                            egui::Layout::top_down(egui::Align::Min),
                                            |ui| transcript(ui, s, accent, violet),
                                        );
                                    });
                            });
                        }
                        4 => {
                            egui::ScrollArea::vertical().show(ui, |ui| {
                                for line in s.queue.lines() {
                                    ui.label(line);
                                }
                            });
                        }
                        _ => {
                            egui::ScrollArea::horizontal().show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    if let Some((_, tabs)) = s.menus.get(&b'T') {
                                        if s.tab_order.len() != tabs.rows.len() {
                                            s.tab_order = (0..tabs.rows.len()).collect();
                                        }
                                        let mut reorder = None;
                                        for (position, &i) in s.tab_order.iter().enumerate() {
                                            let r = &tabs.rows[i];
                                            if r.kind != 1 {
                                                continue;
                                            }
                                            let response = ui.add(
                                                egui::Button::selectable(
                                                    r.label.starts_with('●'),
                                                    &r.label,
                                                )
                                                .sense(egui::Sense::click_and_drag()),
                                            );
                                            if response.clicked() {
                                                action = Some((b'T', i));
                                            }
                                            response.dnd_set_drag_payload(TabDrag(position));
                                            if response.dnd_hover_payload::<TabDrag>().is_some() {
                                                ui.painter().vline(
                                                    response.rect.left(),
                                                    response.rect.y_range(),
                                                    egui::Stroke::new(2_f32, accent),
                                                );
                                            }
                                            if let Some(from) =
                                                response.dnd_release_payload::<TabDrag>()
                                            {
                                                reorder = Some((from.0, position));
                                            }
                                        }
                                        if let Some((from, to)) = reorder {
                                            if from < s.tab_order.len() {
                                                let item = s.tab_order.remove(from);
                                                s.tab_order.insert(to, item);
                                            }
                                        }
                                    }
                                });
                            });
                            ui.separator();
                            if s.editable {
                                egui::ScrollArea::both().id_salt(&s.rev).show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::multiline(&mut s.draft)
                                            .id_salt(&s.rev)
                                            .code_editor()
                                            .interactive(!s.saving)
                                            .desired_width(f32::INFINITY)
                                            .desired_rows(24)
                                            .layouter(&mut highlight),
                                    );
                                });
                            } else {
                                let room = ui.available_height();
                                egui::ScrollArea::vertical().show(ui, |ui| {
                                    ui.vertical_centered(|ui| {
                                        ui.add_space(
                                            ((room - 348.) * 0.42).max(0.) + (1. - ease) * 14.,
                                        );
                                        emblem(ui, 100., ease);
                                        ui.add_space(8.);
                                        ui.label(
                                            egui::RichText::new("BLACK CH·POK").size(27.).strong(),
                                        );
                                        ui.colored_label(
                                            violet,
                                            egui::RichText::new("I D E    /    R U S T").size(12.),
                                        );
                                        ui.add_space(24.);
                                        if quick_action(
                                            ui,
                                            tr("New file", "Новий файл"),
                                            "Ctrl N",
                                            0,
                                            accent,
                                        ) {
                                            action = Some((b'M', 1));
                                        }
                                        if quick_action(
                                            ui,
                                            tr("Open folder…", "Відкрити папку…"),
                                            "",
                                            1,
                                            violet,
                                        ) {
                                            action = Some((b'M', 2));
                                        }
                                        if quick_action(
                                            ui,
                                            tr("Commands", "Команди"),
                                            "Ctrl P",
                                            2,
                                            accent,
                                        ) {
                                            s.palette = true;
                                        }
                                        if s.menus.get(&b'T').is_some_and(|(_, m)| {
                                            m.rows.iter().any(|r| r.kind == 1)
                                        }) {
                                            ui.weak(tr(
                                                "Use Tk for large files",
                                                "Для великих файлів відкрийте Tk",
                                            ));
                                        }
                                    });
                                });
                            }
                        }
                    }
                });
                if let Some(drag) = egui::DragAndDrop::payload::<PanelDrag>(ui.ctx()) {
                    if drag.0 != slot && ui.rect_contains_pointer(bounds) {
                        ui.painter()
                            .rect_filled(bounds, 6., color.gamma_multiply(0.1));
                        ui.painter().rect_stroke(
                            bounds,
                            6.,
                            egui::Stroke::new(2_f32, color),
                            egui::StrokeKind::Inside,
                        );
                        if ui.input(|i| i.pointer.any_released()) {
                            swap = Some((drag.0, slot));
                        }
                    }
                }
            };
            let frame = egui::Frame::new()
                .fill(if kind == 5 {
                    surface
                } else {
                    ctx.style().visuals.panel_fill
                })
                .inner_margin(8);
            let actual = match slot {
                current if current == center => {
                    egui::CentralPanel::default()
                        .frame(frame)
                        .show(ctx, &mut body);
                    None
                }
                2 => egui::TopBottomPanel::bottom(id)
                    .frame(frame)
                    .resizable(true)
                    .default_height(size)
                    .height_range(86.0..=(available.height() - 165.).max(86.))
                    .show_animated(ctx, show, &mut body)
                    .map(|p| p.response.rect.height()),
                _ => {
                    let min = if kind == 0 { 96. } else { 136. };
                    let max = match slot {
                        0 => available.width() * 0.25,
                        1 => available.width() * 0.37,
                        3 => available.width() * 0.61,
                        _ => available.width() - 240.,
                    }
                    .max(min);
                    let panel = if slot == 4 {
                        egui::SidePanel::right(id)
                    } else {
                        egui::SidePanel::left(id)
                    };
                    panel
                        .frame(frame)
                        .resizable(true)
                        .default_width(size.clamp(min, max))
                        .width_range(min..=max)
                        .show_animated(ctx, show, &mut body)
                        .map(|p| p.response.rect.width())
                }
            };
            if let Some(width) = actual {
                if show
                    && ctx.input(|i| i.pointer.any_down())
                    && egui::DragAndDrop::payload::<PanelDrag>(ctx).is_none()
                {
                    s.dock.size[slot] = width.round().clamp(44., 4096.) as u32;
                }
            }
        }
        if let Some((a, b)) = swap {
            s.dock.order.swap(a, b);
            s.dock.epoch = s.dock.epoch.wrapping_add(1);
            ctx.request_repaint();
        }
        if s.ready && !ctx.input(|i| i.pointer.any_down()) {
            let layout = s.dock.encode();
            if layout != s.sent && request(&self.out, b'P', &layout) {
                s.sent = layout;
            }
        }
        snippet_window(ctx,s,violet);
        if s.palette {
            egui::Window::new(tr("Commands  /  Ctrl+P", "Команди  /  Ctrl+P"))
                .open(&mut s.palette)
                .default_width(480.)
                .show(ctx, |ui| {
                    ui.text_edit_singleline(&mut s.query);
                    let q = s.query.to_lowercase();
                    if let Some((_, m)) = s.menus.get(&b'M') {
                        egui::ScrollArea::vertical()
                            .max_height(420.)
                            .show(ui, |ui| {
                                for (i, r) in m.rows.iter().enumerate() {
                                    if r.label.to_lowercase().contains(&q)
                                        && ui.selectable_label(false, &r.label).clicked()
                                    {
                                        action = Some((b'M', i));
                                    }
                                }
                            });
                    }
                });
        }
        if let Some((tag, i)) = action {
            if (tag == b'M' && i == 0) || !s.dirty() {
                if let Some((rev, _)) = s.menus.get(&tag) {
                    s.error = !request(&self.out, b'A', &format!("{}:{rev}:{i}", tag as char));
                    s.palette = false;
                }
            } else {
                s.confirm = true;
            }
        }
        if save && s.dirty() && !s.saving && s.conflict.is_none() {
            s.saving = request(&self.out, b'S', &format!("{}\n{}", s.rev, s.draft));
            s.error = !s.saving;
        }
        if s.confirm {
            egui::Window::new(tr(
                "Discard unsaved changes?",
                "Відкинути незбережені зміни?",
            ))
            .collapsible(false)
            .show(ctx, |ui| {
                if ui
                    .add_enabled(!s.saving, egui::Button::new(tr("Discard", "Відкинути")))
                    .clicked()
                {
                    s.draft.clone_from(&s.base);
                    if let Some(v) = s.conflict.take() {
                        s.buffer(v);
                    }
                    s.confirm = false;
                }
                if ui.button(tr("Cancel", "Скасувати")).clicked() {
                    s.confirm = false;
                }
            });
        }
    }
}

#[cfg(test)]
mod desktop_tests {
    use super::*;

    #[test]
    fn third_theme_can_return_to_independent_dark_palette() {
        let ctx = egui::Context::default();
        let mut s = DeskState::default();
        s.apply(&ctx, (b'U', b"black".to_vec())).unwrap();
        assert_eq!(ctx.style().visuals.extreme_bg_color, egui::Color32::BLACK);
        s.apply(&ctx, (b'U', b"dark".to_vec())).unwrap();
        assert_ne!(ctx.style().visuals.extreme_bg_color, egui::Color32::BLACK);
        assert!(s.apply(&ctx, (b'U', b"bogus".to_vec())).is_err());
    }
    #[test]
    fn reject_large_and_short_frames_before_dispatch() {
        assert!(receive(&mut &[b'M', 0, 0, 5, 0][..]).is_err());
        assert!(receive(&mut &[b'C', 2, 0, 0, 0, b'x'][..]).is_err());
        assert_eq!(
            receive(&mut &[b'C', 1, 0, 0, 0, b'x'][..]).unwrap(),
            (b'C', vec![b'x'])
        );
    }

    #[test]
    fn stale_host_update_cannot_replace_local_changes() {
        let mut s = DeskState::default();
        s.buffer("1\n+початок".into());
        s.draft.push('!');
        s.buffer("2\n+other tab".into());
        assert_eq!(s.draft, "початок!");
        assert_eq!(s.rev, "1");
        assert!(s.conflict.is_some());
        let ctx = egui::Context::default();
        s.apply(&ctx, (b'!', vec![])).unwrap();
        assert!(s.error && s.dirty());
    }
}

// One supersampled mark for the native window, header and start screen.
fn opaque_clear_color(visuals:&egui::Visuals)->[f32;4]{
    let [r,g,b,_]=visuals.panel_fill.to_array();
    egui::Rgba::from(egui::Color32::from_rgb(r,g,b)).to_array()
}
// Regular repaint requests for the focused Windows window are a controlled
// presentation trial, not a claim of fixed GPU FPS or a change to inference.
fn steady_frame_delay(windows:bool,enabled:bool,focused:bool,minimized:bool)->Option<Duration>{
    (windows&&enabled&&focused&&!minimized).then_some(Duration::from_millis(33))
}
fn pace_native_frame(ctx:&egui::Context){
    // The owner's physical test showed that periodic presentation did
    // not cure flashing. Keep it only as an explicit A/B trial.
    let enabled=std::env::var("BLACKCHPOK_UI_STEADY_FRAMES").as_deref()==Ok("1");
    let (focused,minimized)=ctx.input(|i|(i.viewport().focused.unwrap_or(true),i.viewport().minimized.unwrap_or(false)));
    if let Some(delay)=steady_frame_delay(cfg!(windows),enabled,focused,minimized){ctx.request_repaint_after(delay);}
}
#[cfg(test)]
#[test]
fn steady_presentation_is_bounded_to_focused_visible_windows(){
    assert_eq!(steady_frame_delay(true,true,true,false),Some(Duration::from_millis(33)));
    assert_eq!(steady_frame_delay(true,true,false,false),None);
    assert_eq!(steady_frame_delay(true,true,true,true),None);
    assert_eq!(steady_frame_delay(true,false,true,false),None);
    assert_eq!(steady_frame_delay(false,true,true,false),None);
}
fn native_acceleration(software_trial:bool)->eframe::HardwareAcceleration{
    if software_trial{eframe::HardwareAcceleration::Off}else{eframe::HardwareAcceleration::Preferred}
}
pub(crate) fn ui_presentation_mode()->&'static str{
    if std::env::var("BLACKCHPOK_UI_SOFTWARE").as_deref()==Ok("1"){"software_requested"}
    else{"hardware_preferred"}
}
fn stable_native_options()->eframe::NativeOptions{
    eframe::NativeOptions{renderer:eframe::Renderer::Glow,vsync:true,multisampling:0,
        hardware_acceleration:native_acceleration(ui_presentation_mode()=="software_requested"),
        ..Default::default()}
}
#[cfg(test)]
#[test]
fn native_presentation_is_opaque_and_synchronized_for_all_themes(){
    for visuals in [egui::Visuals::dark(),egui::Visuals::light()]{
        assert_eq!(opaque_clear_color(&visuals)[3],1.);
    }
    let options=stable_native_options();
    assert!(options.vsync);
    assert_eq!(options.multisampling,0);
    assert_eq!(native_acceleration(false),eframe::HardwareAcceleration::Preferred);
    assert_eq!(native_acceleration(true),eframe::HardwareAcceleration::Off);
}
fn atom_icon() -> egui::IconData {
    const N: usize = 128;
    let mut rgba = Vec::with_capacity(N * N * 4);
    let colors = [[86, 240, 178], [107, 198, 255], [193, 150, 255]];
    let axes = [(0_f32, 1_f32), (0.8660254, -0.5), (0.8660254, 0.5)];
    for j in 0..N {
        for i in 0..N {
            let mut rgb = [0_u32; 3];
            let mut count = 0_u32;
            for sub in 0..4 {
                let x = (i as f32 + 0.25 + 0.5 * (sub % 2) as f32) * 2. / N as f32 - 1.;
                let y = (j as f32 + 0.25 + 0.5 * (sub / 2) as f32) * 2. / N as f32 - 1.;
                let r = x * x + y * y;
                if r > 1. {
                    continue;
                }
                let mut color = [10, 16, 27];
                for (k, (c, s)) in axes.iter().copied().enumerate() {
                    let u = x * c + y * s;
                    let v = y * c - x * s;
                    let dist = ((u / 0.93).powi(2) + (v / 0.404).powi(2)).sqrt();
                    if (dist - 1.).abs() < 0.065 {
                        color = colors[k];
                    }
                    let side = if k == 2 { -1. } else { 1. };
                    if (u - side * 0.815).powi(2) + (v - 0.195).powi(2) < 0.0064 {
                        color = colors[k];
                    }
                }
                if r < 0.135 {
                    color = [12, 19, 31];
                    let bowl = (x - 0.032).max(0.).powi(2) + (y.abs() - 0.109).powi(2);
                    if (-0.158..=-0.065).contains(&x) && y.abs() <= 0.258
                        || x >= -0.066 && (0.004..=0.0222).contains(&bowl)
                    {
                        color = [240, 255, 249];
                    }
                }
                for k in 0..3 {
                    rgb[k] += color[k];
                }
                count += 1;
            }
            rgba.extend(rgb.map(|n| (n / count.max(1)) as u8));
            rgba.push((count * 255 / 4) as u8);
        }
    }
    egui::IconData {
        rgba,
        width: N as u32,
        height: N as u32,
    }
}
fn emblem(ui: &mut egui::Ui, size: f32, progress: f32) {
    let id = egui::Id::new("blackchpok-atom");
    let texture = ui
        .ctx()
        .data(|d| d.get_temp::<egui::TextureHandle>(id))
        .unwrap_or_else(|| {
            let icon = atom_icon();
            let pixels = egui::ColorImage::from_rgba_unmultiplied(
                [icon.width as usize, icon.height as usize],
                &icon.rgba,
            );
            let tex = ui
                .ctx()
                .load_texture("CHPOK", pixels, egui::TextureOptions::LINEAR);
            ui.ctx().data_mut(|d| d.insert_temp(id, tex.clone()));
            tex
        });
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(size), egui::Sense::hover());
    ui.painter().image(
        texture.id(),
        rect.shrink(size * 0.18 * (1. - progress)),
        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
        egui::Color32::WHITE,
    );
}

fn quick_action(ui: &mut egui::Ui, label: &str, key: &str, icon: u8, color: egui::Color32) -> bool {
    use egui::{vec2, Button, RichText, Stroke};
    let width = ui.available_width().min(332.);
    let response = ui.add_sized(
        [width, 44.],
        Button::new(RichText::new(label).size(15.)).corner_radius(9.),
    );
    let t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("lift"), response.hovered(), 0.16);
    let rect = response.rect;
    let p = ui.painter();
    let center = rect.left_center() + vec2(24. + t * 3., 0.);
    let pos = |x, y| center + vec2(x, y);
    let stroke = Stroke::new(1.6_f32, color);
    p.rect_stroke(
        rect,
        9.,
        Stroke::new(1_f32, color.gamma_multiply(0.16 + t * 0.64)),
        egui::StrokeKind::Inside,
    );
    match icon {
        0 => {
            p.rect_stroke(
                egui::Rect::from_center_size(center, vec2(14., 17.)),
                2.,
                stroke,
                egui::StrokeKind::Inside,
            );
            p.line_segment([pos(-3., 0.), pos(3., 0.)], stroke);
            p.line_segment([pos(0., -3.), pos(0., 3.)], stroke);
        }
        1 => {
            p.add(egui::Shape::closed_line(
                vec![
                    pos(-9., -7.),
                    pos(-2., -7.),
                    pos(1., -4.),
                    pos(9., -4.),
                    pos(9., 7.),
                    pos(-9., 7.),
                ],
                stroke,
            ));
            p.line_segment([pos(-9., -1.), pos(9., -1.)], stroke);
        }
        _ => {
            p.circle_stroke(pos(-2., -2.), 6., stroke);
            p.line_segment([pos(2., 2.), pos(8., 8.)], stroke);
        }
    }
    if width > 280. {
        p.text(
            rect.right_center() - vec2(14., 0.),
            egui::Align2::RIGHT_CENTER,
            key,
            egui::FontId::monospace(12.),
            ui.visuals().weak_text_color(),
        );
    }
    response.clicked()
}

fn snippet_window(ctx:&egui::Context,s:&mut DeskState,violet:egui::Color32){
    let uk=s.uk;
    let tr=|en:&'static str,ua:&'static str|if uk{ua}else{en};
        if let Some(snippet) = s.snippet.as_mut() {
            let mut close = false;
            egui::Window::new(tr("Edit code copy", "Редагування копії коду"))
                .default_size([620., 400.])
                .resizable(true)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.colored_label(violet, &snippet.language);
                        if code_action(ui, false, uk, &mut s.copied) {
                            ui.ctx().copy_text(snippet.draft.clone());
                        }
                        if ui.button(tr("Reset", "Скинути")).clicked() {
                            snippet.draft.clone_from(&snippet.original);
                        }
                        if ui.button(tr("Close", "Закрити")).clicked() {
                            snippet.confirm = snippet.draft != snippet.original;
                            close = !snippet.confirm;
                        }
                    });
                    if snippet.confirm {
                        ui.horizontal(|ui| {
                            if ui.button(tr("Discard edits", "Відкинути правки")).clicked()
                            {
                                close = true;
                            }
                            if ui.button(tr("Keep editing", "Продовжити")).clicked() {
                                snippet.confirm = false;
                            }
                        });
                    }
                    egui::ScrollArea::both().show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut snippet.draft)
                                .code_editor()
                                .id_salt(snippet.id)
                                .desired_width(f32::INFINITY)
                                .desired_rows(18)
                                .layouter(&mut highlight),
                        );
                    });
                });
            if close {
                s.snippet = None;
            }
        }
}

struct ChatCard {
    role: u8,
    blocks: Vec<ChatBlock>,
}
struct ChatBlock {
    code: bool,
    language: String,
    body: String,
}
struct Snippet {
    language: String,
    original: String,
    draft: String,
    confirm: bool,
    id: egui::Id,
}

fn parse_chat(data: &[u8]) -> Result<Vec<ChatCard>, &'static str> {
    let mut r = Reader(data);
    let mut cards = Vec::new();
    while !r.0.is_empty() {
        let role = r.byte()?;
        let count = r.count()?;
        if role > 2 || cards.len() >= 17 || count > 256 {
            return Err("chat limits");
        }
        let mut blocks = Vec::with_capacity(count);
        for _ in 0..count {
            let code = match r.byte()? {
                0 => false,
                1 => true,
                _ => return Err("block type"),
            };
            let len = r.byte()? as usize;
            let size = u32::from_le_bytes(r.take(4)?.try_into().unwrap()) as usize;
            let language = std::str::from_utf8(r.take(len)?)
                .map_err(|_| "language")?
                .to_owned();
            let body = std::str::from_utf8(r.take(size)?)
                .map_err(|_| "text")?
                .to_owned();
            blocks.push(ChatBlock {
                code,
                language,
                body,
            });
        }
        cards.push(ChatCard { role, blocks });
    }
    Ok(cards)
}

fn code_action(
    ui: &mut egui::Ui,
    edit: bool,
    uk: bool,
    copied: &mut Option<(egui::Id, Instant)>,
) -> bool {
    let title = match (edit, uk) {
        (true, true) => "Редагувати копію",
        (true, false) => "Edit copy",
        (false, true) => "Копіювати код",
        _ => "Copy code",
    };
    let r = ui
        .add_sized([27., 25.], egui::Button::new(""))
        .on_hover_text(title);
    #[cfg(test)]
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("code-button", edit)), r.rect.center()));
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
    let p = ui.painter();
    let xy = |x, y| r.rect.center() + egui::vec2(x, y);
    let stroke = egui::Stroke::new(1.5_f32, ui.visuals().text_color());
    if edit {
        p.add(egui::Shape::closed_line(
            vec![
                xy(-7., 7.),
                xy(-6., 3.),
                xy(3., -6.),
                xy(6., -3.),
                xy(-3., 6.),
            ],
            stroke,
        ));
        p.line_segment([xy(1., -4.), xy(4., -1.)], stroke);
    } else {
        if r.clicked() {
            *copied = Some((r.id, Instant::now()));
        }
        if copied.is_some_and(|(id, t)| id == r.id && t.elapsed() < Duration::from_millis(1200)) {
            p.add(egui::Shape::line(
                vec![xy(-6., 0.), xy(-2., 4.), xy(6., -5.)],
                stroke,
            ));
            ui.ctx().request_repaint_after(Duration::from_millis(1200));
        } else {
            for offset in [-2., 2.] {
                let rect = egui::Rect::from_center_size(xy(offset, offset), egui::vec2(10., 11.));
                p.rect(
                    rect,
                    2.,
                    ui.visuals().widgets.inactive.bg_fill,
                    stroke,
                    egui::StrokeKind::Inside,
                );
            }
        }
    }
    r.clicked()
}

fn transcript(ui: &mut egui::Ui, s: &mut DeskState, mint: egui::Color32, lilac: egui::Color32) {
    transcript_at(ui,s,mint,lilac,&[],0..s.chat.len());
}

fn transcript_at(ui: &mut egui::Ui, s: &mut DeskState, mint: egui::Color32, lilac: egui::Color32, times:&[String], indices:impl Iterator<Item=usize>) {
    let uk = s.uk;
    for index in indices {
        let Some(card)=s.chat.get(index) else {continue};
        use workspace::blackchpok_workbench_live_views;
        let style=blackchpok_workbench_live_views::style(ui.ctx(),if card.role==0{blackchpok_workbench_live_views::CODE}else{blackchpok_workbench_live_views::CHAT});
        let mint=if style.palette==0{mint}else{style.accent(ui.visuals().dark_mode)};
        let mine=card.role==1;
        let bg=if ui.visuals().dark_mode && s.theme!="black" {
            if mine{egui::Color32::from_rgb(40,48,59)}else{egui::Color32::from_rgb(34,40,50)}
        }else{ui.visuals().widgets.inactive.bg_fill};
        egui::Frame::new()
            .inner_margin(10)
            .corner_radius(5.)
            .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
            .fill(bg)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if card.role != 0 {
                    let title = match (card.role, uk) {
                        (1,true)=>"Ви",(1,false)=>"You",
                        (3,true)=>"Інструмент",(3,false)=>"Tool",
                        (4,true)=>"Система",(4,false)=>"System",
                        (5,true)=>"Агент · перервано",(5,false)=>"Agent · interrupted",
                        (6,true)=>"Агент · генерація…",(6,false)=>"Agent · generating…",
                        (_,true)=>"Агент",(_,false)=>"Agent",
                    };
                    ui.horizontal(|ui|{
                        let (rect,_)=ui.allocate_exact_size(egui::vec2(28.,28.),egui::Sense::hover());
                        let p=ui.painter();
                        let center=rect.center();
                        let at=|x,y|center+egui::vec2(x,y);
                        let ink=if mine{ui.visuals().strong_text_color()}else{mint};
                        let pen=egui::Stroke::new(1.4_f32,ink);
                        p.circle_filled(center,14.,mint.gamma_multiply(0.14));
                        if mine{
                            p.circle_stroke(at(0.,-3.),3.5,pen);
                            p.add(egui::Shape::line(vec![at(-7.,6.),at(-5.,3.),at(0.,2.),at(5.,3.),at(7.,6.)],pen));
                        }else{
                            p.rect_stroke(egui::Rect::from_min_max(at(-7.,-5.),at(7.,6.)),2.,pen,egui::StrokeKind::Inside);
                            p.line_segment([at(0.,-5.),at(0.,-8.)],pen);
                            for x in [-3.,3.]{p.circle_filled(at(x,0.),1.2,ink);}
                        }
                        ui.colored_label(if mine{lilac}else{mint},egui::RichText::new(title).strong().size(15.));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                            if ui.small_button(if uk{"Копіювати"}else{"Copy"}).clicked(){
                                ui.ctx().copy_text(card.blocks.iter().map(|b|b.body.as_str()).collect::<Vec<_>>().join("\n"));
                            }
                            if let Some(stamp)=times.get(index){
                                ui.weak(stamp.rsplit(' ').next().unwrap_or("")).on_hover_text(stamp);
                            }
                        });
                    });
                }
                ui.horizontal_top(|ui|{
                if card.role!=0 {ui.add_space(28.);}
                ui.vertical(|ui|{
                ui.set_width(ui.available_width());
                for (part, block) in card.blocks.iter().enumerate() {
                    if !block.code {
                        ui.add(
                            egui::Label::new(egui::RichText::new(block.body.trim()).size(style.size as f32))
                                .wrap()
                                .selectable(true),
                        );
                        continue;
                    }
                    ui.push_id((index, part), |ui| {
                        egui::Frame::new()
                            .fill(ui.visuals().extreme_bg_color)
                            .inner_margin(3+style.gap as i8)
                            .corner_radius(7.)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    if code_action(ui, false, uk, &mut s.copied) {
                                        ui.ctx().copy_text(block.body.clone());
                                    }
                                    if ui
                                        .add_enabled_ui(s.snippet.is_none(), |ui| {
                                            code_action(ui, true, uk, &mut s.copied)
                                        })
                                        .inner
                                    {
                                        s.snippet = Some(Snippet {
                                            language: block.language.clone(),
                                            original: block.body.clone(),
                                            draft: block.body.clone(),
                                            confirm: false,
                                            id: ui.id().with(&block.body),
                                        });
                                    }
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(if block.language.is_empty() {
                                                if uk {
                                                    "Код"
                                                } else {
                                                    "Code"
                                                }
                                            } else {
                                                &block.language
                                            })
                                            .monospace()
                                            .color(mint),
                                        )
                                        .truncate(),
                                    );
                                });
                                ui.separator();
                                egui::ScrollArea::both()
                                    .max_height(300.)
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        let galley = highlight_style(ui, &block.body, f32::INFINITY,style.size as f32,&block.language,style);
                                        ui.add(egui::Label::new(galley).selectable(true));
                                    });
                            });
                    });
                }
                });
                });
            });
        ui.add_space(style.gap as f32);
    }
}

struct PanelDrag(usize);
struct TabDrag(usize);

#[derive(Debug, PartialEq)]
struct Dock {
    visible: [bool; 6],
    order: [usize; 6],
    size: [u32; 6],
    epoch: u32,
}
impl Default for Dock {
    fn default() -> Self {
        Self {
            visible: [true, true, false, true, false, true],
            order: [0, 1, 2, 3, 4, 5],
            size: [118, 244, 194, 376, 248, 85],
            epoch: 0,
        }
    }
}
impl Dock {
    fn toggle(&mut self, kind: usize) {
        if !self.visible[kind] || self.visible.iter().filter(|&&x| x).count() > 1 {
            self.visible[kind] = !self.visible[kind];
        }
    }
    fn encode(&self) -> String {
        let order = self.order.map(|i| i.to_string()).join("");
        let mask = self.visible.map(|b| if b { "1" } else { "0" }).join("");
        format!(
            "{}:{}:{}",
            order,
            mask,
            self.size.map(|n| n.to_string()).join(",")
        )
    }
    fn parse(s: &str) -> Option<Self> {
        let (order, size) = s.split_once(':')?;
        let (mask, size) = size.split_once(':')?;
        if mask.len() != 6 || !mask.contains('1') || !mask.bytes().all(|b| matches!(b, b'0' | b'1'))
        {
            return None;
        }
        let visible = std::array::from_fn(|i| mask.as_bytes()[i] == b'1');
        let order: [usize; 6] = order
            .chars()
            .map(|c| c.to_digit(10).map(|n| n as usize))
            .collect::<Option<Vec<_>>>()?
            .try_into()
            .ok()?;
        let mut sorted = order;
        sorted.sort_unstable();
        if sorted != [0, 1, 2, 3, 4, 5] {
            return None;
        }
        let size: [u32; 6] = size
            .split(',')
            .map(|n| n.parse().ok())
            .collect::<Option<Vec<_>>>()?
            .try_into()
            .ok()?;
        if !size.iter().all(|x| (44..=4096).contains(x)) {
            return None;
        }
        Some(Self {
            visible,
            order,
            size,
            epoch: 0,
        })
    }
}
#[test]
fn layout_round_trip_rejects_missing_panels_and_extreme_sizes() {
    let mut dock = Dock::default();
    dock.order.swap(3, 5);
    assert_eq!(Dock::parse(&dock.encode()), Some(dock));
    assert!(Dock::parse("001234:110101:122,220,180,420,250,80").is_none());
    assert!(Dock::parse("012345:110101:122,220,180,420,250,9999").is_none());
}

fn panel_icon(
    ui: &mut egui::Ui,
    kind: usize,
    name: &str,
    shown: bool,
    accent: egui::Color32,
) -> bool {
    use egui::{vec2, Rect, Shape, Stroke};
    let response = ui
        .add_sized([31., 29.], egui::Button::selectable(shown, ""))
        .on_hover_text(name);
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, shown, name));
    let p = ui.painter();
    let center = response.rect.center();
    let xy = |x, y| center + vec2(x, y);
    let color = if shown || response.hovered() {
        accent
    } else {
        ui.visuals().text_color()
    };
    let stroke = Stroke::new(1.4_f32, color);
    let outline = |w, h| {
        p.rect_stroke(
            Rect::from_center_size(center, vec2(w, h)),
            2.,
            stroke,
            egui::StrokeKind::Inside,
        );
    };
    let line = |a, b| {
        p.line_segment([a, b], stroke);
    };
    match kind {
        0 => {
            outline(17., 15.);
            line(xy(-3., -7.), xy(-3., 7.));
        }
        1 => {
            p.add(Shape::closed_line(
                vec![
                    xy(-8., -6.),
                    xy(-2., -6.),
                    xy(1., -3.),
                    xy(8., -3.),
                    xy(8., 6.),
                    xy(-8., 6.),
                ],
                stroke,
            ));
        }
        2 => {
            outline(18., 15.);
            line(xy(-5., -3.), xy(-2., 0.));
            line(xy(-2., 0.), xy(-5., 3.));
            line(xy(0., 3.), xy(5., 3.));
        }
        3 => {
            p.add(Shape::closed_line(
                vec![
                    xy(-8., -6.),
                    xy(8., -6.),
                    xy(8., 4.),
                    xy(-1., 4.),
                    xy(-5., 8.),
                    xy(-5., 4.),
                    xy(-8., 4.),
                ],
                stroke,
            ));
            for x in [-4., 0., 4.] {
                p.circle_filled(xy(x, -1.), 1., color);
            }
        }
        4 => {
            for y in [-5., 0., 5.] {
                p.circle_filled(xy(-6., y), 1.4, color);
                line(xy(-2., y), xy(7., y));
            }
        }
        _ => {
            for side in [-1., 1.] {
                line(xy(4. * side, -5.), xy(8. * side, 0.));
                line(xy(8. * side, 0.), xy(4. * side, 5.));
            }
            line(xy(-2., 7.), xy(2., -7.));
        }
    }
    response.clicked()
}

#[test]
fn desktop_drag_and_visibility_restore() {
    use egui::{pos2, vec2, Event, PointerButton, RawInput, Rect};
    let ctx = egui::Context::default();
    let (_tx, rx) = mpsc::sync_channel(8);
    let (out, _events) = mpsc::sync_channel(16);
    let mut app = Desktop {
        rx,
        out,
        start: Instant::now(),
        ui: DeskState::default(),
    };
    let mut tick = 0;
    let mut draw = |app: &mut Desktop, events: Vec<Event>| {
        tick += 1;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1390., 880.))),
            time: Some(tick as f64 * 0.1),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| app.draw(ctx));
    };
    for _ in 0..7 {
        draw(&mut app, vec![]);
    }
    let start = pos2(159., 82.);
    let end = pos2(970., 190.);
    let press = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    draw(&mut app, vec![Event::PointerMoved(start)]);
    draw(&mut app, vec![press(start, true)]);
    draw(&mut app, vec![Event::PointerMoved(start + vec2(25., 0.))]);
    draw(&mut app, vec![Event::PointerMoved(end)]);
    draw(&mut app, vec![press(end, false)]);
    assert_eq!(app.ui.dock.order, [0, 5, 2, 3, 4, 1]);
    for kind in 0..6 {
        app.ui.dock.toggle(kind);
        draw(&mut app, vec![]);
    }
    assert!(app.ui.dock.visible.iter().any(|&v| v));
    assert_eq!(
        Dock::parse(&app.ui.dock.encode()).unwrap().visible,
        app.ui.dock.visible
    );
}

fn language_button(ui: &mut egui::Ui, code: &str, name: &str, active: bool) -> egui::Response {
    use egui::{vec2, Color32 as C, Rect, Stroke};
    let uk = code == "uk";
    let id = if uk { "UA" } else { "EN" };
    let button = ui
        .add_sized(
            [63., 28.],
            egui::Button::selectable(active, format!("        {id}")),
        )
        .on_hover_text(name);
    button.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, active, name));
    let flag = Rect::from_center_size(button.rect.left_center() + vec2(18., 0.), vec2(22., 14.));
    let p = ui.painter().with_clip_rect(flag.intersect(ui.clip_rect()));
    if uk {
        p.rect_filled(flag, 0., C::from_rgb(0, 87, 183));
        p.rect_filled(
            Rect::from_min_max(flag.left_center(), flag.max),
            0.,
            C::from_rgb(255, 215, 0),
        );
    } else {
        p.rect_filled(flag, 0., C::from_rgb(1, 33, 105));
        for (width, col) in [(3_f32, C::WHITE), (1.15, C::from_rgb(200, 16, 46))] {
            p.line_segment(
                [flag.left_top(), flag.right_bottom()],
                Stroke::new(width, col),
            );
            p.line_segment(
                [flag.left_bottom(), flag.right_top()],
                Stroke::new(width, col),
            );
        }
        for (width, col) in [(5_f32, C::WHITE), (2.6, C::from_rgb(200, 16, 46))] {
            p.line_segment(
                [flag.left_center(), flag.right_center()],
                Stroke::new(width, col),
            );
            p.line_segment(
                [flag.center_top(), flag.center_bottom()],
                Stroke::new(width, col),
            );
        }
    }
    button
}

#[test]
fn chat_block_roundtrip_and_truncation() {
    let mut raw = vec![2, 1, 0, 1, 2, 5, 0, 0, 0];
    raw.extend_from_slice(b"rs  x\n ");
    for n in 1..raw.len() {
        assert!(parse_chat(&raw[..n]).is_err());
    }
    let cards = parse_chat(&raw).unwrap();
    let block = &cards[0].blocks[0];
    assert!(block.code);
    assert_eq!(block.body, "  x\n ");
    assert_eq!(block.language, "rs");
    let ctx = egui::Context::default();
    let mut s = DeskState {
        chat: cards,
        ..Default::default()
    };
    let out = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            transcript(ui, &mut s, egui::Color32::GREEN, egui::Color32::BLUE)
        });
    });
    assert!(!out.shapes.is_empty());
}

#[test]
fn pointer_clicks_copy_exact_code_and_edit_an_independent_draft() {
    let ctx = egui::Context::default();
    let mut state = DeskState::default();
    let body = "  fn main() {}\n";
    state.chat = vec![ChatCard { role: 0, blocks: vec![ChatBlock {
        code: true, language: "rs".into(), body: body.into(),
    }]}];
    let mut draw = |events| {
        ctx.run(egui::RawInput { events, ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                transcript(ui, &mut state, egui::Color32::WHITE, egui::Color32::WHITE);
            });
        })
    };
    let _ = draw(vec![]);
    for edit in [false, true] {
        let pos = ctx.data(|d| d.get_temp::<egui::Pos2>(egui::Id::new(("code-button", edit))).unwrap());
        let click = |pressed| egui::Event::PointerButton {
            pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default(),
        };
        let _ = draw(vec![egui::Event::PointerMoved(pos), click(true)]);
        let output = draw(vec![click(false)]);
        if !edit {
            assert!(output.platform_output.commands.iter().any(|c|
                matches!(c, egui::OutputCommand::CopyText(text) if text == body)));
        }
    }
    let copy = state.snippet.as_mut().unwrap();
    assert_eq!(copy.draft, body);
    copy.draft.clear();
    assert_eq!(state.chat[0].blocks[0].body, body);
}
