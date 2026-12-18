//! Standalone Rust-rendered main-menu candidate for Windows/Linux/macOS.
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
        if n > self.0.len() { return Err("truncated menu"); }
        let (value, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(value)
    }
    fn byte(&mut self) -> Result<u8, &'static str> { Ok(self.take(1)?[0]) }
    fn count(&mut self) -> Result<usize, &'static str> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()) as usize)
    }
    fn text(&mut self) -> Result<String, &'static str> {
        let len = self.count()?;
        if len > MAX_TEXT { return Err("long menu text"); }
        String::from_utf8(self.take(len)?.to_vec()).map_err(|_| "invalid UTF-8")
    }
}

fn parse(data: &[u8]) -> Result<Menu, &'static str> {
    if data.len() > MAX_WIRE { return Err("menu too large"); }
    let mut r = Reader(data);
    if r.take(MAGIC.len())? != MAGIC { return Err("invalid menu version"); }
    let dark = match r.byte()? { 0 => false, 1 => true, _ => return Err("invalid theme") };
    let ukrainian = match r.byte()? { 0 => false, 1 => true, _ => return Err("invalid language") };
    let title = r.text()?;
    let count = r.count()?;
    if !(1..=MAX_ROWS).contains(&count) { return Err("invalid menu count"); }
    let mut rows = Vec::with_capacity(count);
    for _ in 0..count {
        let kind = r.byte()?;
        let label = r.text()?;
        if kind > 2 || (kind == 0) != label.is_empty() {
            return Err("invalid menu row");
        }
        rows.push(Row { kind, label });
    }
    if !r.0.is_empty() { return Err("trailing menu data"); }
    Ok(Menu { dark, ukrainian, title, rows })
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
        Self { menu, search: String::new(), selection: None, result, first: true, smoke, frames: 0 }
    }

    fn actions(&self) -> Vec<usize> {
        let needle = self.search.trim().to_lowercase();
        self.menu.rows.iter().enumerate().filter_map(|(index, row)|
            (row.kind == 1 && row.label.to_lowercase().contains(&needle)).then_some(index)).collect()
    }

    fn move_selection(&mut self, actions: &[usize], down: bool) {
        if actions.is_empty() { self.selection = None; return; }
        let position = self.selection.and_then(|s| actions.iter().position(|&a| a == s));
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
        let accent = if self.menu.dark { egui::Color32::from_rgb(77, 221, 198) }
                     else { egui::Color32::from_rgb(0, 108, 95) };
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("BLACK CH·POK").size(19.0).strong());
                ui.label(egui::RichText::new("IDE").size(16.0).strong().color(accent));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("×").clicked() { ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
                });
            });
            ui.separator();
            ui.heading(&self.menu.title);
            let search = ui.add(egui::TextEdit::singleline(&mut self.search)
                .hint_text(if self.menu.ukrainian { "Пошук" } else { "Search" }).desired_width(f32::INFINITY));
            if self.first { search.request_focus(); self.first = false; }
            if search.changed() { self.selection = None; }
            let actions = self.actions();
            let (up, down, enter, escape) = ctx.input(|i| (
                i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
            if up || down { self.move_selection(&actions, down); }
            if escape { ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
            if enter {
                if let Some(index) = self.selection.or_else(|| actions.first().copied()) {
                    self.choose(ctx, index);
                }
            }
            ui.label(egui::RichText::new(format!("{} / {}", actions.len(),
                self.menu.rows.iter().filter(|r| r.kind == 1).count())).color(accent));
            ui.separator();
            let needle = self.search.trim().to_lowercase();
            let mut picked = None;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for (index, row) in self.menu.rows.iter().enumerate() {
                    match row.kind {
                        0 if needle.is_empty() => { ui.separator(); }
                        2 if needle.is_empty() || row.label.to_lowercase().contains(&needle) => {
                            ui.label(egui::RichText::new(&row.label).weak());
                        }
                        1 if actions.contains(&index) => {
                            let selected = self.selection == Some(index);
                            let response = ui.add_sized([ui.available_width(), 32.0],
                                egui::Button::new(egui::RichText::new(&row.label).size(14.0))
                                    .selected(selected));
                            if response.clicked() { picked = Some(index); }
                            if selected && (up || down) {
                                response.scroll_to_me(Some(egui::Align::Center));
                            }
                        }
                        _ => {}
                    }
                }
                if actions.is_empty() { ui.label(if self.menu.ukrainian { "Нічого не знайдено" } else { "No results" }); }
            });
            if let Some(index) = picked { self.choose(ctx, index); }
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
    let smoke = std::env::args().nth(1).as_deref() == Some("--smoke-window");
    let mut wire = Vec::new();
    io::stdin().take((MAX_WIRE + 1) as u64).read_to_end(&mut wire)?;
    let menu = parse(&wire).map_err(|message| io::Error::new(io::ErrorKind::InvalidData, message))?;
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
    eframe::run_native("BLACK CH·POK IDE — Menu", options, Box::new(move |cc| {
        cc.egui_ctx.set_visuals(if dark { egui::Visuals::dark() } else { egui::Visuals::light() });
        Ok(Box::new(App::new(menu, shared, smoke)))
    }))?;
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
        for (kind, label) in [(1, "Відкрити"), (0, ""), (2, "Недоступно"), (1, "Зберегти")] {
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
        english[MAGIC.len()+1] = 0;
        assert!(!parse(&english).unwrap().ukrainian);
        english[MAGIC.len()+1] = 2;
        assert!(parse(&english).is_err());
        for n in 0..data.len() { assert!(parse(&data[..n]).is_err()); }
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
