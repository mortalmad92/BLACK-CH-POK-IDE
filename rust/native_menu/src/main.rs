//! Rust desktop and popup renderer for Windows/Linux/macOS.
//! No command execution, networking, filesystem or Python interpreter.
#![forbid(unsafe_code)]

use eframe::egui;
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
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.draw(ctx);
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

fn run() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().nth(1).as_deref() == Some("--desktop") {
        return desktop();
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
            .with_inner_size([440.0, 520.0])
            .with_min_inner_size([300.0, 240.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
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
            .with_inner_size([1390., 880.])
            .with_min_inner_size([640., 420.]),
        renderer: eframe::Renderer::Glow,
        multisampling: 0,
        ..Default::default()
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
    theme: String,
    sizes: [u32; 3],
    sent: [u32; 3],
    queue: String,
    branch: String,
    tasks: bool,
    line: String,
    benchmark: Option<(Instant, u32)>,
    stats: String,
    menus: std::collections::BTreeMap<u8, (u32, Menu)>,
    uk: bool,
    ready: bool,
    hide_files: bool,
    hide_chat: bool,
    terminal: bool,
    palette: bool,
    query: String,
    chat: String,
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
    let mut job = egui::text::LayoutJob::default();
    let dark = ui.visuals().dark_mode;
    let accent = if dark {
        egui::Color32::from_rgb(105, 211, 204)
    } else {
        egui::Color32::from_rgb(0, 105, 112)
    };
    for word in text
        .as_str()
        .split_inclusive(|c: char| !c.is_alphanumeric() && c != '_')
    {
        let key = word.trim_end_matches(|c: char| !c.is_alphanumeric() && c != '_');
        let color = match key {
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
            _ if key.starts_with(|c: char| c.is_ascii_digit()) => {
                if dark {
                    egui::Color32::from_rgb(255, 193, 122)
                } else {
                    egui::Color32::from_rgb(160, 73, 21)
                }
            }
            _ => ui.visuals().text_color(),
        };
        job.append(
            word,
            0.,
            egui::TextFormat::simple(egui::FontId::monospace(15.), color),
        );
    }
    job.wrap.max_width = width;
    ui.fonts_mut(|f| f.layout_job(job))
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
        if matches!(tag, b'M' | b'F' | b'T' | b'H') {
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
        let s = String::from_utf8(data).map_err(|_| "utf8")?;
        match tag {
            b'U' if matches!(s.as_str(), "light" | "dark" | "black") => {
                self.theme = s;
                self.paint_theme(ctx);
            }
            b'P' => {
                let dims = s
                    .split(',')
                    .filter_map(|x| x.parse::<u32>().ok())
                    .collect::<Vec<_>>();
                self.sizes = if dims.len() == 3 && dims.iter().all(|x| (80..=1600).contains(x)) {
                    [dims[0], dims[1], dims[2]]
                } else {
                    [225, 345, 165]
                };
                self.sent = self.sizes;
            }
            b'B' => self.branch = s,
            b'Q' => self.queue = s,
            b'E' => self.buffer(s),
            b'L' => self.log = s,
            b'C' => self.chat = s,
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
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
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
        let wide = ctx.content_rect().width() > 940.;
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
                emblem(ui, 28., ease, accent, violet);
                ui.label(egui::RichText::new("BLACK CH·POK").strong().size(16.));
                ui.separator();
                ui.toggle_value(&mut s.palette, tr("Commands", "Команди"));
                if ui.button(tr("Files", "Файли")).clicked() {
                    s.hide_files = !s.hide_files;
                }
                if ui.button(tr("Chat", "Чат")).clicked() {
                    s.hide_chat = !s.hide_chat;
                }
                ui.toggle_value(&mut s.terminal, tr("Terminal", "Термінал"));
                ui.toggle_value(&mut s.tasks, tr("Queue", "Черга"));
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
                                                        s.terminal = true;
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
        if s.tasks {
            egui::Window::new(tr("Tasks and migration", "Завдання та міграція"))
                .open(&mut s.tasks)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for line in s.queue.lines() {
                            ui.label(line);
                        }
                    });
                });
        }
        {
            let panel = egui::TopBottomPanel::bottom("output")
                .resizable(true)
                .default_height(s.sizes[2] as f32)
                .show_animated(ctx, s.terminal, |ui| {
                    ui.strong(tr("TERMINAL   /   Output", "ТЕРМІНАЛ   /   Вивід"));
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(&mut s.line);
                        if ui
                            .button(tr("Review in Tk terminal", "Перевірити у терміналі Tk"))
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
                });
            if let Some(panel) = panel {
                if s.terminal && ctx.input(|i| i.pointer.any_down()) {
                    s.sizes[2] = panel.response.rect.height().round() as u32;
                }
            }
        }
        {
            let panel = egui::SidePanel::left("workspace")
                .resizable(true)
                .default_width(s.sizes[0] as f32)
                .max_width(ctx.content_rect().width() * 0.33)
                .show_animated(ctx, !s.hide_files, |ui| {
                    if let Some((_, files)) = s.menus.get(&b'F') {
                        ui.add_space(10.);
                        ui.colored_label(
                            violet,
                            egui::RichText::new(tr("EXPLORER", "ПРОВІДНИК"))
                                .size(11.)
                                .strong(),
                        );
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
                                        if ui.button(tr("Open", "Відкрити")).clicked() {
                                            action = Some((b'F', i));
                                            ui.close();
                                        }
                                        if ui.button(tr("Copy name", "Копіювати назву")).clicked()
                                        {
                                            ui.ctx().copy_text(title.into());
                                            ui.close();
                                        }
                                    });
                                });
                            }
                        });
                    }
                });
            if let Some(panel) = panel {
                if !s.hide_files && ctx.input(|i| i.pointer.any_down()) {
                    s.sizes[0] = panel.response.rect.width().round() as u32;
                }
            }
        }
        {
            let panel = egui::SidePanel::right("assistant")
                .resizable(true)
                .default_width(s.sizes[1] as f32)
                .max_width(ctx.content_rect().width() * 0.42)
                .show_animated(ctx, wide != s.hide_chat, |ui| {
                    ui.add_space(10.);
                    ui.colored_label(
                        accent,
                        egui::RichText::new(tr("AGENT   /   Chat", "АГЕНТ   /   Чат")).strong(),
                    );
                    if let Some((_, models)) = s.menus.get(&b'H') {
                        egui::ComboBox::from_id_salt("chat-model")
                            .selected_text(&models.title)
                            .width(ui.available_width())
                            .truncate()
                            .show_ui(ui, |ui| {
                                for (i, r) in models.rows.iter().enumerate() {
                                    if r.kind == 1
                                        && ui
                                            .selectable_label(r.label == models.title, &r.label)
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
                        ui.add(
                            egui::TextEdit::multiline(&mut s.prompt)
                                .desired_width(f32::INFINITY)
                                .desired_rows(3)
                                .hint_text(tr("Message the agent…", "Повідомлення агенту…")),
                        );
                        egui::ScrollArea::vertical()
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                    transcript(ui, &s.chat, uk, accent, violet)
                                });
                            });
                    });
                });
            if let Some(panel) = panel {
                if wide != s.hide_chat && ctx.input(|i| i.pointer.any_down()) {
                    s.sizes[1] = panel.response.rect.width().round() as u32;
                }
            }
        }
        if s.ready && s.sizes != s.sent && !ctx.input(|i| i.pointer.any_down()) {
            let [a, b, c] = s.sizes;
            if request(&self.out, b'P', &format!("{a},{b},{c}")) {
                s.sent = s.sizes;
            }
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::central_panel(&ctx.style())
                    .fill(surface)
                    .inner_margin(14),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::horizontal().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if let Some((_, tabs)) = s.menus.get(&b'T') {
                            for (i, r) in tabs.rows.iter().enumerate() {
                                if r.kind == 1
                                    && ui
                                        .selectable_label(r.label.starts_with('●'), &r.label)
                                        .clicked()
                                {
                                    action = Some((b'T', i));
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
                            ui.add_space(((room - 348.) * 0.42).max(0.) + (1. - ease) * 14.);
                            emblem(ui, 84., ease, accent, violet);
                            ui.add_space(8.);
                            ui.label(egui::RichText::new("BLACK CH·POK").size(27.).strong());
                            ui.colored_label(
                                violet,
                                egui::RichText::new("I D E    /    R U S T").size(12.),
                            );
                            ui.add_space(24.);
                            if quick_action(ui, tr("New file", "Новий файл"), "Ctrl N", 0, accent)
                            {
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
                            if quick_action(ui, tr("Commands", "Команди"), "Ctrl P", 2, accent)
                            {
                                s.palette = true;
                            }
                            if s.menus
                                .get(&b'T')
                                .is_some_and(|(_, m)| m.rows.iter().any(|r| r.kind == 1))
                            {
                                ui.weak(tr(
                                    "Use Tk for large files",
                                    "Для великих файлів відкрийте Tk",
                                ));
                            }
                        });
                    });
                }
            });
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

// Resolution-independent folded ribbon, drawn at both header and welcome sizes.
fn emblem(ui: &mut egui::Ui, size: f32, progress: f32, mint: egui::Color32, lilac: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let p = ui.painter();
    let at = |x: f32, y: f32| rect.center() + egui::vec2(x, y) * size;
    let gap = (1. - progress) * 0.14;
    for (side, color) in [(-1., mint), (1., lilac)] {
        let pt = |x: f32, y: f32| at(side * (x + gap), side * y);
        p.add(egui::Shape::convex_polygon(
            vec![
                pt(0.06, -0.39),
                pt(0.43, -0.17),
                pt(0.43, 0.04),
                pt(0.06, -0.18),
            ],
            color,
            egui::Stroke::NONE,
        ));
        p.add(egui::Shape::convex_polygon(
            vec![
                pt(0.43, 0.04),
                pt(0.43, 0.22),
                pt(0.06, 0.44),
                pt(0.06, 0.25),
            ],
            color.gamma_multiply(0.8),
            egui::Stroke::NONE,
        ));
        p.add(egui::Shape::convex_polygon(
            vec![
                pt(0.06, -0.18),
                pt(0.22, -0.08),
                pt(0.22, 0.14),
                pt(0.06, 0.25),
            ],
            color.gamma_multiply(0.6),
            egui::Stroke::NONE,
        ));
    }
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

fn transcript(ui: &mut egui::Ui, chat: &str, uk: bool, mint: egui::Color32, lilac: egui::Color32) {
    let mut role = "";
    let mut body = String::new();
    for line in chat.lines().chain(std::iter::once("АГЕНТ")) {
        if matches!(line, "ВИ" | "АГЕНТ") {
            if !body.trim().is_empty() {
                let mine = role == "ВИ";
                let color = if mine { lilac } else { mint };
                let bg = ui.visuals().widgets.inactive.bg_fill;
                egui::Frame::new()
                    .inner_margin(12)
                    .corner_radius(12.)
                    .fill(bg)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if !role.is_empty() {
                            let name = if uk {
                                role
                            } else if mine {
                                "YOU"
                            } else {
                                "AGENT"
                            };
                            ui.colored_label(color, egui::RichText::new(name).strong().size(11.));
                        }
                        ui.add(
                            egui::Label::new(egui::RichText::new(body.trim()).size(14.))
                                .wrap()
                                .selectable(true),
                        );
                    });
                ui.add_space(5.);
            }
            role = line;
            body.clear();
        } else {
            body.push_str(line);
            body.push('\n');
        }
    }
}
