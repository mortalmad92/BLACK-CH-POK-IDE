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
mod blackchpok_preferences;
use blackchpok_preferences::{BlackChpokPreferences, BlackChpokTheme, blackchpok_preferences_path, blackchpok_load_preferences, blackchpok_save_preferences};
use std::{path::PathBuf, time::{Duration, Instant}};
use blackchpok_language::{BlackChpokLanguage, BlackChpokLanguages};
use blackchpok_visual::{blackchpok_atom_icon, blackchpok_emblem, blackchpok_language_button, blackchpok_panel_icon, blackchpok_quick_action};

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
    preferences: BlackChpokPreferences,
    languages: BlackChpokLanguages,
    preference_path: Option<PathBuf>,
    saved: BlackChpokPreferences,
    observed: BlackChpokPreferences,
    changed_at: Instant,
    save_failed: bool,
    last_attempt: Option<Instant>,
}
impl Default for BlackChpokVisualFoundation {
    fn default() -> Self {
        let preferences = BlackChpokPreferences::default();
        Self {
            saved: preferences.clone(), observed: preferences.clone(), preferences,
            languages: BlackChpokLanguages::blackchpok_bundled(), preference_path: None,
            changed_at: Instant::now(), save_failed: false, last_attempt: None,
        }
    }
}
impl BlackChpokVisualFoundation {
    // BLACKCHPOK_AI: BOUNDARY=UI_PREFERENCES_ONLY; no wallet or chain authority.
    fn blackchpok_flush_preferences(&mut self) {
        if self.preferences == self.saved { return; }
        self.last_attempt = Some(Instant::now());
        let result = self.preference_path.as_ref()
            .ok_or(std::io::ErrorKind::NotFound.into())
            .and_then(|path| blackchpok_save_preferences(path, &self.preferences));
        match result {
            Ok(()) => { self.saved = self.preferences.clone(); self.save_failed = false; }
            Err(_) => self.save_failed = true,
        }
    }

    fn blackchpok_capture_window(&mut self, ctx: &egui::Context) {
        ctx.input(|input| {
            let viewport = input.viewport();
            if viewport.minimized == Some(true) || viewport.fullscreen == Some(true) { return; }
            if let Some(maximized) = viewport.maximized { self.preferences.maximized = maximized; }
            if !self.preferences.maximized {
                if let Some(rect) = viewport.inner_rect {
                    let size = rect.size();
                    if size.x.is_finite() && size.y.is_finite() && size.x >= 100. && size.y >= 100. {
                        self.preferences.window_size = [size.x.round().clamp(100., 16384.) as u32, size.y.round().clamp(100., 16384.) as u32];
                    }
                }
            }
        });
    }

    fn blackchpok_record_panel(&mut self, index: usize, size: f32) {
        if size.is_finite() && size >= 44. {
            self.preferences.panel_sizes[index] = size.round().clamp(44., 8192.) as u32;
        }
    }

    fn blackchpok_autosave(&mut self, ctx: &egui::Context) {
        if self.preferences != self.observed {
            self.observed = self.preferences.clone();
            self.changed_at = Instant::now();
        }
        if self.preferences == self.saved { return; }
        let discrete = self.preferences.language != self.saved.language
            || self.preferences.theme != self.saved.theme || self.preferences.visible != self.saved.visible
            || self.preferences.maximized != self.saved.maximized;
        let retry_allowed = !self.save_failed || self.last_attempt.is_none_or(|at| at.elapsed() >= Duration::from_secs(2));
        if retry_allowed && (discrete || self.changed_at.elapsed() >= Duration::from_millis(350)) {
            let previous_error = self.save_failed;
            self.blackchpok_flush_preferences();
            if discrete || previous_error != self.save_failed { ctx.request_repaint(); }
        }
        if self.preferences != self.saved {
            ctx.request_repaint_after(if self.save_failed { Duration::from_secs(2) } else { Duration::from_millis(350) });
        }
    }

    fn blackchpok_toggle(&mut self, index: usize) {
        if !self.preferences.visible[index] || self.preferences.visible.iter().filter(|&&value| value).count() > 1 {
            self.preferences.visible[index] = !self.preferences.visible[index];
        }
    }
}
impl Drop for BlackChpokVisualFoundation {
    fn drop(&mut self) { self.blackchpok_flush_preferences(); }
}

impl eframe::App for BlackChpokVisualFoundation {
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        let [r, g, b, _] = visuals.panel_fill.to_array();
        egui::Rgba::from(egui::Color32::from_rgb(r, g, b)).to_array()
    }
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.blackchpok_capture_window(ctx);
        let initial_language = self.preferences.language.clone();
        let locale = self.languages.blackchpok_current(&initial_language);
        let tr = |key: &str| locale.blackchpok_text(key);
        let labels = [tr("blackchpok_panel_activity"), tr("blackchpok_panel_files"), tr("blackchpok_panel_terminal"), tr("blackchpok_panel_agent"), tr("blackchpok_panel_queue"), tr("blackchpok_panel_editor")];
        let accent = if self.preferences.theme == BlackChpokTheme::Light { egui::Color32::from_rgb(180, 83, 43) }
            else { egui::Color32::from_rgb(101, 231, 172) };
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.set_min_height(38.);
                blackchpok_emblem(ui, 32., 1.);
                ui.label(egui::RichText::new("BLACK CH·POK").strong().size(16.));
                ui.separator();
                for kind in [0, 1, 3, 5, 2, 4] {
                    if blackchpok_panel_icon(ui, kind, labels[kind], self.preferences.visible[kind], accent) { self.blackchpok_toggle(kind); }
                }
                ui.menu_button(tr("blackchpok_layout"), |ui| {
                    if ui.button(tr("blackchpok_restore_layout")).clicked() {
                        self.preferences.visible = BlackChpokPreferences::default().visible;
                        ui.close();
                    }
                    for (kind, label) in labels.iter().enumerate() {
                        if ui.selectable_label(self.preferences.visible[kind], *label).clicked() { self.blackchpok_toggle(kind); }
                    }
                });
                for code in ["uk", "en"] {
                    let pack = self.languages.blackchpok_current(code);
                    let name = pack.blackchpok_text("blackchpok_meta_name");
                    if blackchpok_language_button(ui, code, name, self.preferences.language == code).clicked() {
                        self.preferences.language = code.to_owned();
                    }
                }
                let choices = self.languages.blackchpok_choices();
                if choices.len() > 2 {
                    egui::ComboBox::from_id_salt("blackchpok-language")
                        .selected_text(tr("blackchpok_language_menu"))
                        .show_ui(ui, |ui| {
                            for (code, name) in choices {
                                ui.selectable_value(&mut self.preferences.language, code, name);
                            }
                        });
                }
                let previous = self.preferences.theme;
                egui::ComboBox::from_id_salt("desktop-theme").selected_text(self.preferences.theme.blackchpok_label(&locale)).width(92.)
                    .show_ui(ui, |ui| {
                        for value in [BlackChpokTheme::Dark, BlackChpokTheme::Light, BlackChpokTheme::Black] {
                            ui.selectable_value(&mut self.preferences.theme, value, value.blackchpok_label(&locale));
                        }
                    });
                if previous != self.preferences.theme { ctx.set_visuals(self.preferences.theme.blackchpok_visuals()); }
            });
        });
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.label(tr("blackchpok_status_foundation"));
            if self.save_failed { ui.label(tr("blackchpok_preferences_error")); }
            if self.languages.blackchpok_rejected() > 0 {
                ui.label(format!("{} {}", tr("blackchpok_language_invalid"), self.languages.blackchpok_rejected()));
            }
        });
        if self.preferences.visible[2] {
            let response = egui::TopBottomPanel::bottom("terminal").resizable(true).default_height(self.preferences.panel_sizes[2] as f32).show(ctx, |ui| { ui.heading(labels[2]); });
            self.blackchpok_record_panel(2, response.response.rect.height());
        }
        if self.preferences.visible[4] {
            let response = egui::TopBottomPanel::bottom("queue").resizable(true).default_height(self.preferences.panel_sizes[4] as f32).show(ctx, |ui| { ui.heading(labels[4]); });
            self.blackchpok_record_panel(4, response.response.rect.height());
        }
        if self.preferences.visible[0] {
            let response = egui::SidePanel::left("activity").resizable(true).default_width(self.preferences.panel_sizes[0] as f32).show(ctx, |ui| { ui.heading(labels[0]); });
            self.blackchpok_record_panel(0, response.response.rect.width());
        }
        if self.preferences.visible[1] {
            let response = egui::SidePanel::left("files").resizable(true).default_width(self.preferences.panel_sizes[1] as f32).show(ctx, |ui| { ui.heading(labels[1]); });
            self.blackchpok_record_panel(1, response.response.rect.width());
        }
        if self.preferences.visible[3] {
            let response = egui::SidePanel::right("agent").resizable(true).default_width(self.preferences.panel_sizes[3] as f32).show(ctx, |ui| { ui.heading(labels[3]); });
            self.blackchpok_record_panel(3, response.response.rect.width());
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            if self.preferences.visible[5] {
                ui.heading(labels[5]);
                ui.vertical_centered(|ui| {
                    ui.add_space(36.);
                    blackchpok_emblem(ui, 96., 1.);
                    ui.heading("BlackChpok IDE");
                    ui.label(tr("blackchpok_foundation"));
                    ui.add_space(12.);
                    if blackchpok_quick_action(ui, tr("blackchpok_action_files"), "", 1, accent) { self.blackchpok_toggle(1); }
                    if blackchpok_quick_action(ui, tr("blackchpok_action_agent"), "", 2, accent) { self.blackchpok_toggle(3); }
                });
            }
        });
        if self.preferences.language != initial_language { ctx.request_repaint(); }
        self.blackchpok_autosave(ctx);
    }
}
fn main() -> eframe::Result<()> {
    blackchpok_run()
}

fn blackchpok_run() -> eframe::Result<()> {
    let path = blackchpok_preferences_path();
    let loaded = path.as_ref().ok_or(std::io::Error::from(std::io::ErrorKind::NotFound))
        .and_then(|path| blackchpok_load_preferences(path));
    let load_failed = loaded.is_err();
    let preferences = loaded.unwrap_or_default();
    let window_size = preferences.window_size.map(|n| n as f32);
    let maximized = preferences.maximized;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size(window_size).with_maximized(maximized).with_icon(blackchpok_atom_icon()),
        renderer: eframe::Renderer::Glow,
        vsync: true,
        multisampling: 0,
        hardware_acceleration: eframe::HardwareAcceleration::Preferred,
        ..Default::default()
    };
    eframe::run_native("BlackChpok IDE", options, Box::new(move |cc| {
        let languages = BlackChpokLanguages::blackchpok_load();
        let app = BlackChpokVisualFoundation {
            saved: preferences.clone(), observed: preferences.clone(), preferences,
            languages, preference_path: path, save_failed: load_failed,
            changed_at: Instant::now(), last_attempt: None,
        };
        cc.egui_ctx.set_visuals(app.preferences.theme.blackchpok_visuals());
        Ok(Box::new(app))
    }))
}
#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    #[test]
    fn blackchpok_cannot_hide_last_panel() {
        let mut app = BlackChpokVisualFoundation::default();
        for i in 0..6 { if app.preferences.visible[i] { app.blackchpok_toggle(i); } }
        assert_eq!(app.preferences.visible.iter().filter(|&&value| value).count(), 1);
    }
}
