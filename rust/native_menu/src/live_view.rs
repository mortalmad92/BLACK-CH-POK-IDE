//! M28 data/configuration boundary. No executable paths or commands in a descriptor.
use super::{invalid, Workspace};
use eframe::egui;
use std::io;

const NAME: &str = ".chpok-native-views";
const VERSION: &[u8; 8] = b"BCVIEW01";
pub(crate) const EDITOR: &str = "M28.editor.syntax";
pub(crate) const CHAT: &str = "M28.chat.transcript";
pub(crate) const CODE: &str = "M28.code.cards";
const VIEWS: [&str; 3] = [EDITOR, CHAT, CODE];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Style {
    pub palette: u8,
    pub size: u8,
    pub gap: u8,
}
impl Default for Style {
    fn default() -> Self {
        Self {
            palette: 0,
            size: 15,
            gap: 5,
        }
    }
}
impl Style {
    pub fn accent(self, dark: bool) -> egui::Color32 {
        use egui::Color32 as C;
        match (self.palette, dark) {
            (1, true) => C::from_rgb(102, 231, 176),
            (1, false) => C::from_rgb(4, 106, 72),
            (2, true) => C::from_rgb(186, 162, 255),
            (2, false) => C::from_rgb(101, 58, 161),
            (3, true) => C::from_rgb(255, 189, 111),
            (3, false) => C::from_rgb(145, 67, 7),
            (_, true) => C::from_rgb(105, 211, 204),
            (_, false) => C::from_rgb(0, 105, 112),
        }
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Profile {
    editor: u8,
    chat: Style,
    code: Style,
}
impl Profile {
    fn views(self) -> [Style; 3] {
        [
            Style {
                palette: self.editor,
                ..Default::default()
            },
            self.chat,
            self.code,
        ]
    }
    fn bytes(self) -> [u8; 7] {
        [
            self.editor,
            self.chat.palette,
            self.chat.size,
            self.chat.gap,
            self.code.palette,
            self.code.size,
            self.code.gap,
        ]
    }
    fn parse(v: &[u8]) -> io::Result<Self> {
        let [editor, a, b, c, d, e, f] = *v else {
            return Err(invalid("View schema"));
        };
        let result = Self {
            editor,
            chat: Style {
                palette: a,
                size: b,
                gap: c,
            },
            code: Style {
                palette: d,
                size: e,
                gap: f,
            },
        };
        if result
            .views()
            .iter()
            .any(|v| v.palette > 3 || !(11..=26).contains(&v.size) || !(2..=20).contains(&v.gap))
        {
            return Err(invalid("View bounds"));
        }
        Ok(result)
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Snapshot {
    generation: u64,
    current: Profile,
    previous: Profile,
}
impl Snapshot {
    fn encode(self) -> Vec<u8> {
        let mut b = VERSION.to_vec();
        b.extend(self.generation.to_le_bytes());
        b.extend(self.current.bytes());
        b.extend(self.previous.bytes());
        // Redundancy detects torn writes, not an artifact signature.
        for i in 8..30 {
            b.push(!b[i]);
        }
        b
    }
    fn decode(b: &[u8]) -> io::Result<Self> {
        if b.len() != 52 || &b[..8] != VERSION || (8..30).any(|i| b[i] != !b[i + 22]) {
            return Err(invalid("Invalid view snapshot"));
        }
        let generation = u64::from_le_bytes(b[8..16].try_into().unwrap());
        let current = Profile::parse(&b[16..23])?;
        let previous = Profile::parse(&b[23..30])?;
        if generation == 0 || current == previous {
            return Err(invalid("Invalid view generation"));
        }
        Ok(Self {
            generation,
            current,
            previous,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    Recover,
    Apply(Profile),
    Rollback,
}
impl Workspace {
    pub(super) fn view_snapshot(&self, expected: Snapshot, action: Action) -> io::Result<Snapshot> {
        let raw = self.read_state_bytes(NAME)?;
        let before = raw
            .as_deref()
            .map(Snapshot::decode)
            .transpose()?
            .unwrap_or_default();
        if matches!(action, Action::Recover) {
            return Ok(before);
        }
        if before != expected {
            return Err(invalid("Stale view generation"));
        }
        let current = match action {
            Action::Apply(p) => p,
            Action::Rollback => before.previous,
            Action::Recover => unreachable!(),
        };
        let next = Snapshot {
            generation: before
                .generation
                .checked_add(1)
                .ok_or_else(|| invalid("Generation overflow"))?,
            current,
            previous: before.current,
        };
        let bytes = next.encode();
        if Snapshot::decode(&bytes)? != next {
            return Err(invalid("Invalid candidate"));
        }
        self.publish_state(NAME, &bytes, raw)?;
        Ok(next)
    }
}

#[derive(Default)]
pub(super) struct Live {
    active: Snapshot,
    staged: Profile,
    affected: u8,
    failed: bool,
    duration: Option<std::time::Duration>,
    selected: usize,
}
pub(crate) fn style(ctx: &egui::Context, view: &'static str) -> Style {
    ctx.data(|d| d.get_temp::<Style>(egui::Id::new(view)))
        .unwrap_or_default()
}
impl Live {
    pub(super) fn accept(
        &mut self,
        ctx: &egui::Context,
        result: io::Result<Snapshot>,
        elapsed: Option<std::time::Duration>,
    ) {
        let Ok(next) = result else {
            self.failed = true;
            return;
        };
        if next.generation < self.active.generation
            || (next.generation == self.active.generation && next != self.active)
        {
            self.failed = true;
            return;
        }
        self.failed = false;
        if next == self.active {
            return;
        }
        let old = self.active.current.views();
        let styles = next.current.views();
        self.affected = 0;
        for (i, key) in VIEWS.into_iter().enumerate() {
            if old[i] != styles[i] {
                self.affected |= 1 << i;
                ctx.data_mut(|d| d.insert_temp(egui::Id::new(key), styles[i]));
            }
        }
        self.active = next;
        self.staged = next.current;
        self.duration = elapsed;
        ctx.request_repaint();
    }

    pub(super) fn panel(
        &mut self,
        ui: &mut egui::Ui,
        uk: bool,
        busy: bool,
    ) -> Option<(Snapshot, Action)> {
        let tr = |en: &'static str, ua: &'static str| if uk { ua } else { en };
        let names = [
            tr("Editor", "Редактор"),
            tr("Chat", "Чат"),
            tr("Code cards", "Блоки коду"),
        ];
        let mut request = None;
        ui.heading(tr("Live appearance", "Вигляд наживо"));
        ui.weak(tr(
            "Workspace only · visual settings · no code execution",
            "Лише ця робоча область · параметри вигляду без виконання коду",
        ));
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (i, name) in names.iter().enumerate() {
                    ui.selectable_value(&mut self.selected, i, *name);
                }
            });
            let mut candidate = self.staged.views()[self.selected];
            ui.horizontal_wrapped(|ui| {
                for (i, name) in [
                    tr("Teal", "Бірюза"),
                    tr("Mint", "М’ята"),
                    tr("Violet", "Фіалка"),
                    tr("Amber", "Бурштин"),
                ]
                .into_iter()
                .enumerate()
                {
                    let color = Style {
                        palette: i as u8,
                        ..candidate
                    }
                    .accent(ui.visuals().dark_mode);
                    ui.selectable_value(
                        &mut candidate.palette,
                        i as u8,
                        egui::RichText::new(format!("● {name}")).color(color),
                    );
                }
            });
            if self.selected != 0 {
                ui.add(
                    egui::Slider::new(&mut candidate.size, 11..=26)
                        .text(tr("Text size", "Розмір тексту")),
                );
                ui.add(
                    egui::Slider::new(&mut candidate.gap, 2..=20)
                        .text(tr("Card spacing", "Відступ карток")),
                );
            }
            match self.selected {
                0 => self.staged.editor = candidate.palette,
                1 => self.staged.chat = candidate,
                _ => self.staged.code = candidate,
            }
            let color = candidate.accent(ui.visuals().dark_mode);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_min_width(270.);
                ui.weak(tr("Preview", "Попередній перегляд"));
                ui.add_space(candidate.gap as f32);
                if self.selected == 1 {
                    ui.colored_label(color, egui::RichText::new(tr("Agent", "Агент")).strong());
                    ui.label(
                        egui::RichText::new(tr("Example message", "Приклад повідомлення"))
                            .size(candidate.size as f32),
                    );
                }
                ui.horizontal(|ui| {
                    ui.colored_label(
                        color,
                        egui::RichText::new("fn")
                            .monospace()
                            .size(candidate.size as f32),
                    );
                    ui.label(
                        egui::RichText::new("main() {}")
                            .monospace()
                            .size(candidate.size as f32),
                    );
                });
            });
            let pending: Vec<_> = self
                .staged
                .views()
                .into_iter()
                .zip(self.active.current.views())
                .enumerate()
                .filter_map(|(i, (a, b))| (a != b).then_some(names[i]))
                .collect();
            if !pending.is_empty() {
                ui.label(format!(
                    "{} · {}",
                    tr("Pending", "Очікують змін"),
                    pending.join(", ")
                ));
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !self.failed && self.staged != self.active.current,
                        egui::Button::new(tr("Apply live", "Застосувати")),
                    )
                    .clicked()
                {
                    request = Some(Action::Apply(self.staged));
                }
                if ui
                    .add_enabled(
                        !self.failed && self.active.generation > 0,
                        egui::Button::new(tr("Roll back", "Відкотити")),
                    )
                    .clicked()
                {
                    request = Some(Action::Rollback);
                }
                if ui.button(tr("Reload", "Перечитати")).clicked() {
                    self.staged = self.active.current;
                    request = Some(Action::Recover);
                }
                if ui.button(tr("Defaults", "Типові")).clicked() {
                    self.staged = Profile::default();
                }
            });
        });
        if busy {
            ui.spinner();
        }
        if self.failed {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                tr(
                    "Settings not applied. Check the file and reload.",
                    "Зміни не застосовано. Перевірте файл і перечитайте.",
                ),
            );
        }
        ui.separator();
        ui.label(format!(
            "{}  {}",
            tr("Active generation", "Активне покоління"),
            self.active.generation
        ));
        if let Some(elapsed) = self.duration {
            let list = names
                .into_iter()
                .enumerate()
                .filter_map(|(i, n)| (self.affected & (1 << i) != 0).then_some(n))
                .collect::<Vec<_>>()
                .join(", ");
            ui.weak(format!(
                "{} · {:.2} ms",
                list,
                elapsed.as_secs_f64() * 1000.
            ));
        }
        request.map(|a| (self.active, a))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{NativeApp, Tab};
    use super::*;
    use std::{
        fs,
        sync::{atomic::AtomicBool, Arc},
        time::Instant,
    };

    #[test]
    fn committed_refresh_rolls_back_and_reconciles_without_losing_edits() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("buffer.rs"), "fn main() {}").unwrap();
        let ws = Workspace::new(root.path()).unwrap();
        let ctx = egui::Context::default();
        let mut app = NativeApp::new(ws.clone(), &ctx, false, Arc::new(AtomicBool::new(false)));
        let mut tab = Tab::new(ws.open(std::path::Path::new("buffer.rs")).unwrap());
        tab.draft.push_str(" // unsaved");
        let stable = tab.editor_id();
        app.tabs.items.push(tab);
        app.messages[0] = "незбережена чернетка".into();
        let layout = app.layout();
        let initial = Snapshot::default();
        let mut profile = Profile::default();
        profile.chat.size = 21;
        let start = Instant::now();
        let first = ws.view_snapshot(initial, Action::Apply(profile)).unwrap();
        assert_eq!(style(&ctx, CHAT).size, 15);
        app.views.accept(&ctx, Ok(first), None);
        println!(
            "local config commit and UI accept {:?}, view mask {}",
            start.elapsed(),
            app.views.affected
        );
        assert_eq!(app.views.affected, 2);
        assert_eq!(style(&ctx, CHAT).size, 21);
        assert_eq!(style(&ctx, EDITOR), Style::default());
        assert_eq!(style(&ctx, CODE), Style::default());
        assert!(ws.view_snapshot(initial, Action::Rollback).is_err());
        let mut bad = profile;
        bad.code.size = 99;
        assert!(ws.view_snapshot(first, Action::Apply(bad)).is_err());
        assert_eq!(ws.view_snapshot(initial, Action::Recover).unwrap(), first);
        let second = ws.view_snapshot(first, Action::Rollback).unwrap();
        assert_eq!(second.generation, 2);
        // Simulate losing notification after the atomic commit.
        app.views
            .accept(&ctx, ws.view_snapshot(first, Action::Recover), None);
        assert_eq!(style(&ctx, CHAT), Style::default());
        app.views.accept(&ctx, Ok(first), None);
        assert_eq!(app.views.active, second);
        assert_eq!(style(&ctx, CHAT), Style::default());
        app.views.accept(&ctx, Ok(second), None);
        assert_eq!(app.tabs.items[0].editor_id(), stable);
        assert_eq!(app.tabs.items[0].draft, "fn main() {} // unsaved");
        assert_eq!(app.messages[0], "незбережена чернетка");
        assert_eq!(app.layout(), layout);
        assert!(!root.path().join(".chpok-native-session").exists());
    }

    #[test]
    fn invalid_generation_cannot_replace_foreign_state() {
        let root = tempfile::tempdir().unwrap();
        let ws = Workspace::new(root.path()).unwrap();
        let path = root.path().join(NAME);
        let record = Snapshot {
            generation: 1,
            current: Profile {
                editor: 2,
                ..Default::default()
            },
            previous: Profile::default(),
        };
        let bytes = record.encode();
        for i in 0..bytes.len() {
            let mut corrupt = bytes.clone();
            corrupt[i] ^= 1;
            assert!(Snapshot::decode(&corrupt).is_err());
            assert!(Snapshot::decode(&bytes[..i]).is_err());
        }
        fs::write(&path, b"foreign").unwrap();
        assert!(ws
            .view_snapshot(Snapshot::default(), Action::Apply(record.current))
            .is_err());
        assert_eq!(fs::read(path).unwrap(), b"foreign");
    }
}
