//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-UI-SHELL; STATE=IMPLEMENTED_UNVERIFIED
//! BLACKCHPOK_AI: PURPOSE=Connect the visual shell to centralized translations.
//! BLACKCHPOK_AI: INVARIANT=The UI does not own chain state or execute translation content.
//! BLACKCHPOK_AI: HANDOFF=docs/blackchpok_handoff.md
//! Independent presentation-only starting point for the new Rust product.
#![forbid(unsafe_code)]
use eframe::egui;
mod blackchpok_visual;
mod blackchpok_language;
use blackchpok_language::{BlackChpokLanguage, BlackChpokLanguages};
use blackchpok_visual::{blackchpok_atom_icon, blackchpok_emblem, blackchpok_language_button, blackchpok_panel_icon, blackchpok_quick_action};

#[derive(Clone, Copy, PartialEq, Eq)]
enum BlackChpokTheme { Dark, Light, Black }
impl BlackChpokTheme {
    fn blackchpok_visuals(self) -> egui::Visuals {
        let mut v = match self { Self::Light => egui::Visuals::light(), _ => egui::Visuals::dark() };
        v.panel_fill = match self {
            Self::Dark => egui::Color32::from_rgb(20, 24, 32),
            Self::Light => egui::Color32::from_rgb(251, 250, 247),
            Self::Black => egui::Color32::BLACK,
        };
        v
    }
    fn blackchpok_label(self, language: &BlackChpokLanguage) -> &str {
        language.blackchpok_text(match self {
            Self::Dark => "blackchpok_theme_dark",
            Self::Light => "blackchpok_theme_light",
            Self::Black => "blackchpok_theme_black",
        })
    }
}
struct BlackChpokVisualFoundation {
    language: String,
    languages: BlackChpokLanguages,
    theme: BlackChpokTheme,
    visible: [bool; 6],
}
impl Default for BlackChpokVisualFoundation {
    fn default() -> Self {
        Self { language: "uk".to_owned(), languages: BlackChpokLanguages::blackchpok_bundled(), theme: BlackChpokTheme::Dark, visible: [true, true, false, true, false, true] }
    }
}
impl BlackChpokVisualFoundation {
    fn blackchpok_toggle(&mut self, index: usize) {
        if !self.visible[index] || self.visible.iter().filter(|&&value| value).count() > 1 {
            self.visible[index] = !self.visible[index];
        }
    }
}
impl eframe::App for BlackChpokVisualFoundation {
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        let [r, g, b, _] = visuals.panel_fill.to_array();
        egui::Rgba::from(egui::Color32::from_rgb(r, g, b)).to_array()
    }
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let locale = self.languages.blackchpok_current(&self.language);
        let tr = |key: &str| locale.blackchpok_text(key);
        let labels = [tr("blackchpok_panel_activity"), tr("blackchpok_panel_files"), tr("blackchpok_panel_terminal"), tr("blackchpok_panel_agent"), tr("blackchpok_panel_queue"), tr("blackchpok_panel_editor")];
        let accent = if self.theme == BlackChpokTheme::Light { egui::Color32::from_rgb(180, 83, 43) }
            else { egui::Color32::from_rgb(101, 231, 172) };
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.set_min_height(38.);
                blackchpok_emblem(ui, 32., 1.);
                ui.label(egui::RichText::new("BLACK CH·POK").strong().size(16.));
                ui.separator();
                for kind in [0, 1, 3, 5, 2, 4] {
                    if blackchpok_panel_icon(ui, kind, labels[kind], self.visible[kind], accent) { self.blackchpok_toggle(kind); }
                }
                ui.menu_button(tr("blackchpok_layout"), |ui| {
                    if ui.button(tr("blackchpok_restore_layout")).clicked() {
                        self.visible = Self::default().visible;
                        ui.close();
                    }
                    for (kind, label) in labels.iter().enumerate() {
                        if ui.selectable_label(self.visible[kind], *label).clicked() { self.blackchpok_toggle(kind); }
                    }
                });
                for code in ["uk", "en"] {
                    let pack = self.languages.blackchpok_current(code);
                    let name = pack.blackchpok_text("blackchpok_meta_name");
                    if blackchpok_language_button(ui, code, name, self.language == code).clicked() {
                        self.language = code.to_owned();
                    }
                }
                let choices = self.languages.blackchpok_choices();
                if choices.len() > 2 {
                    egui::ComboBox::from_id_salt("blackchpok-language")
                        .selected_text(tr("blackchpok_language_menu"))
                        .show_ui(ui, |ui| {
                            for (code, name) in choices {
                                ui.selectable_value(&mut self.language, code, name);
                            }
                        });
                }
                let previous = self.theme;
                egui::ComboBox::from_id_salt("desktop-theme").selected_text(self.theme.blackchpok_label(&locale)).width(92.)
                    .show_ui(ui, |ui| {
                        for value in [BlackChpokTheme::Dark, BlackChpokTheme::Light, BlackChpokTheme::Black] {
                            ui.selectable_value(&mut self.theme, value, value.blackchpok_label(&locale));
                        }
                    });
                if previous != self.theme { ctx.set_visuals(self.theme.blackchpok_visuals()); }
            });
        });
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.label(tr("blackchpok_status_foundation"));
            if self.languages.blackchpok_rejected() > 0 {
                ui.label(format!("{} {}", tr("blackchpok_language_invalid"), self.languages.blackchpok_rejected()));
            }
        });
        if self.visible[2] {
            egui::TopBottomPanel::bottom("terminal").resizable(true).default_height(194.).show(ctx, |ui| { ui.heading(labels[2]); });
        }
        if self.visible[4] {
            egui::TopBottomPanel::bottom("queue").resizable(true).default_height(120.).show(ctx, |ui| { ui.heading(labels[4]); });
        }
        if self.visible[0] {
            egui::SidePanel::left("activity").resizable(true).default_width(118.).show(ctx, |ui| { ui.heading(labels[0]); });
        }
        if self.visible[1] {
            egui::SidePanel::left("files").resizable(true).default_width(244.).show(ctx, |ui| { ui.heading(labels[1]); });
        }
        if self.visible[3] {
            egui::SidePanel::right("agent").resizable(true).default_width(376.).show(ctx, |ui| { ui.heading(labels[3]); });
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            if self.visible[5] {
                ui.heading(labels[5]);
                ui.vertical_centered(|ui| {
                    ui.add_space(36.);
                    blackchpok_emblem(ui, 96., 1.);
                    ui.heading("BLACK CH·POK IDE");
                    ui.label(tr("blackchpok_foundation"));
                    ui.add_space(12.);
                    if blackchpok_quick_action(ui, tr("blackchpok_action_files"), "", 1, accent) { self.blackchpok_toggle(1); }
                    if blackchpok_quick_action(ui, tr("blackchpok_action_agent"), "", 2, accent) { self.blackchpok_toggle(3); }
                });
            }
        });
    }
}
fn main() -> eframe::Result<()> {
    blackchpok_run()
}

fn blackchpok_run() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1390., 880.]).with_icon(blackchpok_atom_icon()),
        renderer: eframe::Renderer::Glow,
        vsync: true,
        multisampling: 0,
        hardware_acceleration: eframe::HardwareAcceleration::Preferred,
        ..Default::default()
    };
    eframe::run_native("BLACK CH·POK IDE", options, Box::new(|cc| {
        let app = BlackChpokVisualFoundation { languages: BlackChpokLanguages::blackchpok_load(), ..Default::default() };
        cc.egui_ctx.set_visuals(app.theme.blackchpok_visuals());
        Ok(Box::new(app))
    }))
}
#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    #[test]
    fn blackchpok_cannot_hide_last_panel() {
        let mut app = BlackChpokVisualFoundation::default();
        for i in 0..6 { if app.visible[i] { app.blackchpok_toggle(i); } }
        assert_eq!(app.visible.iter().filter(|&&value| value).count(), 1);
    }
}
