//! Native desktop layout adapted from STABLE 40d1559 rust/native_menu/src/blackchpok_workspace.rs
//! and docs/tk-reference/main-explorer.png. UI actions use the existing guarded adapters.
use super::*;
use egui::{vec2, Align2, Color32, FontId, RichText, Stroke};
#[derive(Default)]
pub(super) struct BlackChpokWorkbench {
    pub files: bool,
    pub new_chat: bool,
    pub opening_chat: bool,
    pub models: bool,
    pub editor: bool,
    pub commands: bool,
    pub search: bool,
    pub filter: String,
    palette_selection: usize,
    palette_focus: bool,
    pub project: bool,
    pub project_path: String,
}
pub(super) fn blackchpok_nav(
    ui: &mut egui::Ui,
    kind: usize,
    title: &str,
    active: bool,
    accent: Color32,
    rail: bool,
) -> bool {
    let w = if rail {
        ui.available_width()
    } else {
        ui.painter()
            .layout_no_wrap(title.into(), FontId::proportional(14.), accent)
            .size()
            .x
            + 43.
    };
    let (r, response) =
        ui.allocate_exact_size(vec2(w, if rail { 38. } else { 32. }), egui::Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, active, title));
    let hot = response.hovered() || response.has_focus();
    if active || hot {
        ui.painter().rect_filled(
            r,
            2.,
            if hot {
                ui.visuals().widgets.hovered.bg_fill
            } else {
                ui.visuals().widgets.active.bg_fill
            },
        );
    }
    let c = if active || hot {
        accent
    } else {
        ui.visuals().text_color()
    };
    crate::blackchpok_visual::blackchpok_draw_icon(
        ui.painter(),
        r.left_center() + vec2(16., 0.),
        kind,
        c,
    );
    ui.painter().text(
        r.left_center() + vec2(33., 0.),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(14.),
        c,
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}
pub(super) fn blackchpok_welcome(
    ui: &mut egui::Ui,
    lang: &BlackChpokLanguage,
    accent: Color32,
) -> Option<usize> {
    let tr = |k| lang.blackchpok_text(k);
    let actions = [
        (
            "blackchpok_wb_project",
            "blackchpok_wb_project_desc",
            "Ctrl+O",
            1,
        ),
        ("blackchpok_wb_file", "blackchpok_wb_file_desc", "Ctrl+P", 5),
        (
            "blackchpok_wb_palette",
            "blackchpok_wb_palette_desc",
            "Ctrl+Shift+P",
            4,
        ),
        ("blackchpok_wb_side", "blackchpok_wb_side_desc", "Ctrl+B", 0),
    ];
    let mut action = None;
    let width = ui.available_width().min(680.);
    let cols = if width >= 490. { 2 } else { 1 };
    let h = if cols == 2 { 165. } else { 128. };
    let left = ((ui.available_width() - width) * 0.5 - 4.).max(0.);
    ui.add_space(((ui.available_height() - 480.) * 0.5).max(4.));
    ui.horizontal_top(|ui| {
        ui.add_space(left);
        ui.vertical(|ui| {
            ui.set_width((width - 10.).max(1.));
            ui.label(
                RichText::new(tr("blackchpok_wb_workspace"))
                    .family(egui::FontFamily::Name("heading".into()))
                    .color(accent)
                    .size(15.)
                    .strong(),
            );
            ui.add_space(10.);
            ui.label(
                RichText::new(tr("blackchpok_wb_start"))
                    .family(egui::FontFamily::Name("heading".into()))
                    .size(if width >= 620. { 30. } else { 22. })
                    .strong(),
            );
            ui.add_space(8.);
            ui.label(RichText::new(tr("blackchpok_wb_intro")).size(17.));
            ui.add_space(18.);
            ui.spacing_mut().item_spacing = vec2(12., 12.);
            let w = ((ui.available_width() - 12. * (cols - 1) as f32) / cols as f32).max(1.);
            for (row, chunk) in actions.chunks(cols).enumerate() {
                ui.horizontal(|ui| {
                    for (col, &(title, desc, key, kind)) in chunk.iter().enumerate() {
                        let (r, res) = ui.allocate_exact_size(vec2(w, h), egui::Sense::click());
                        res.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr(title))
                        });
                        let hot = res.hovered() || res.has_focus();
                        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
                        let v = ui.visuals();
                        let base = if v.panel_fill == Color32::from_rgb(25, 29, 38) {
                            Color32::from_rgb(34, 40, 50)
                        } else {
                            v.widgets.inactive.weak_bg_fill
                        };
                        p.rect_filled(r, 5., if hot { v.widgets.hovered.bg_fill } else { base });
                        p.rect_stroke(
                            r,
                            5.,
                            Stroke::new(
                                1_f32,
                                if hot {
                                    accent
                                } else {
                                    v.widgets.noninteractive.bg_stroke.color
                                },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        crate::blackchpok_visual::blackchpok_draw_icon(
                            &p,
                            r.min + vec2(27., 24.),
                            kind,
                            accent,
                        );
                        p.text(
                            r.min + vec2(16., 43.),
                            Align2::LEFT_TOP,
                            tr(title),
                            FontId::new(18., egui::FontFamily::Name("heading".into())),
                            v.strong_text_color(),
                        );
                        let text = p.layout(
                            tr(desc).into(),
                            FontId::proportional(14.),
                            v.text_color(),
                            (w - 26.).max(1.),
                        );
                        p.galley(
                            r.min + vec2(16., if cols == 2 { 80. } else { 66. }),
                            text,
                            v.text_color(),
                        );
                        let key_rect = egui::Rect::from_min_size(
                            r.left_bottom() + vec2(16., -36.),
                            vec2(key.len() as f32 * 7.5 + 14., 24.),
                        );
                        p.rect_filled(key_rect, 3., v.widgets.inactive.bg_fill);
                        p.text(
                            key_rect.center(),
                            Align2::CENTER_CENTER,
                            key,
                            FontId::monospace(12.),
                            v.text_color(),
                        );
                        if res
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            action = Some(row * cols + col);
                        }
                    }
                });
            }
        });
    });
    action
}
// main 143591b / STABLE 40d1559, blackchpok_ide/palette.py:
// match every search token against the label and shortcut; clamp selection.
const BLACKCHPOK_PALETTE_COMMANDS: &[(usize, &str, &str)] = &[
    (0, "blackchpok_wb_project", "Ctrl+O"),
    (12, "blackchpok_wb_file", "Ctrl+P"),
    (3, "blackchpok_wb_side", "Ctrl+B"),
    (4, "blackchpok_model_catalog_title", ""),
    (5, "blackchpok_panel_queue", ""),
    (6, "blackchpok_review_title", ""),
    (7, "blackchpok_editor_search_title", "Ctrl+Shift+F"),
    (8, "blackchpok_panel_agent", ""),
];

fn blackchpok_palette_matches(label: &str, hint: &str, query: &str) -> bool {
    let searchable = format!("{label} {hint}").to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|token| searchable.contains(token))
}

fn blackchpok_palette_selection(index: usize, count: usize, step: i32) -> usize {
    index
        .min(count.saturating_sub(1))
        .saturating_add_signed(step as isize)
        .min(count.saturating_sub(1))
}

impl BlackChpokVisualFoundation {
    pub(super) fn blackchpok_workbench_action(&mut self, action: usize) {
        match action {
            0 | 11 => {
                self.editor.blackchpok_close_quick_open();
                self.workbench.new_chat = action == 11;
                self.workbench.project_path = self.editor.blackchpok_root().to_owned();
                self.workbench.project = true;
            }
            1 => {
                self.preferences.visible[5] = true;
                self.workbench.editor = true;
                self.workbench.search = false;
            }
            2 => {
                self.editor.blackchpok_close_quick_open();
                self.workbench.filter.clear();
                self.workbench.palette_selection = 0;
                self.workbench.palette_focus = true;
                self.workbench.commands = true;
            }
            3 => {
                let show = !self.preferences.visible[1];
                self.preferences.visible[0] = show;
                self.preferences.visible[1] = show;
                if !show {
                    self.preferences.visible[5] = true;
                }
            }
            12 => {
                self.workbench.commands = false;
                self.editor.blackchpok_begin_quick_open();
            }
            4 => self.workbench.models = true,
            5 => self.preferences.visible[4] = true,
            6 => self.review_open = true,
            7 => {
                self.preferences.visible[5] = true;
                self.workbench.search = true;
                self.workbench.editor = true;
            }
            8 => self.preferences.visible[3] = true,
            9 | 10 => {
                self.workbench.files = action == 9;
                self.preferences.visible[1] = true;
            }
            _ => {}
        }
    }
    pub(super) fn blackchpok_workbench_dialogs(
        &mut self,
        ctx: &egui::Context,
        lang: &BlackChpokLanguage,
    ) {
        let tr = |k| lang.blackchpok_text(k);
        let mut chosen = None;
        if self.workbench.commands {
            let mut open = true;
            let mut cancelled = false;
            let mut escape = false;
            let field_id = egui::Id::new("blackchpok_palette_filter");
            egui::Window::new(tr("blackchpok_wb_palette"))
                .id(egui::Id::new("blackchpok_palette"))
                .default_width(640.)
                .collapsible(false)
                .anchor(Align2::CENTER_TOP, [0., 90.])
                .open(&mut open)
                .show(ctx, |ui| {
                    // Only consume navigation when this palette owns keyboard focus.
                    let focused = self.workbench.palette_focus
                        || ctx.memory(|m| m.has_focus(field_id));
                    let (up, down, enter) = if focused {
                        ui.input_mut(|i| {
                            escape = i.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
                            (
                                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                            )
                        })
                    } else {
                        (false, false, false)
                    };
                    ui.label(tr("blackchpok_wb_filter"));
                    let input = ui.add(
                        egui::TextEdit::singleline(&mut self.workbench.filter)
                            .id(field_id)
                            .char_limit(128)
                            .desired_width(f32::INFINITY),
                    );
                    if self.workbench.palette_focus {
                        input.request_focus();
                        self.workbench.palette_focus = false;
                    }
                    if input.changed() {
                        self.workbench.palette_selection = 0;
                    }
                    let matches: Vec<_> = BLACKCHPOK_PALETTE_COMMANDS
                        .iter()
                        .copied()
                        .filter(|(_, key, hint)| {
                            blackchpok_palette_matches(tr(key), hint, &self.workbench.filter)
                        })
                        .collect();
                    let step = i32::from(down) - i32::from(up);
                    self.workbench.palette_selection = blackchpok_palette_selection(
                        self.workbench.palette_selection,
                        matches.len(),
                        step,
                    );
                    ui.add_space(8.);
                    egui::Frame::group(ui.style()).inner_margin(8.).show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("blackchpok_palette_results")
                            .max_height(290.)
                            .show(ui, |ui| {
                                ui.set_min_height(260.);
                                if matches.is_empty() {
                                    ui.weak(tr("blackchpok_wb_no_commands"));
                                }
                                for (index, &(action, key, hint)) in matches.iter().enumerate() {
                                    let selected = index == self.workbench.palette_selection;
                                    let label = if hint.is_empty() {
                                        tr(key).to_owned()
                                    } else {
                                        format!("{}    {hint}", tr(key))
                                    };
                                    let row = ui.add_sized(
                                        [ui.available_width(), 28.],
                                        egui::Button::new(label).selected(selected),
                                    );
                                    if selected && (step != 0 || input.changed()) {
                                        row.scroll_to_me(Some(egui::Align::Center));
                                    }
                                    if row.clicked() {
                                        self.workbench.palette_selection = index;
                                        input.request_focus();
                                    }
                                    if row.double_clicked() {
                                        chosen = Some(action);
                                    }
                                }
                            });
                    });
                    ui.add_space(6.);
                    ui.horizontal_wrapped(|ui| {
                        ui.weak(format!("{}: {}", tr("blackchpok_wb_results"), matches.len()));
                        if ui.button(tr("blackchpok_review_cancel")).clicked() {
                            cancelled = true;
                        }
                        let execute = ui.add_enabled(
                            !matches.is_empty(),
                            egui::Button::new(tr("blackchpok_wb_execute"))
                                .fill(ui.visuals().selection.bg_fill),
                        );
                        if execute.clicked() || enter {
                            chosen = matches
                                .get(self.workbench.palette_selection)
                                .map(|(action, _, _)| *action);
                        }
                    });
                });
            if !open || cancelled || escape {
                chosen = None;
            }
            self.workbench.commands = open && !cancelled && !escape && chosen.is_none();
        }
        if let Some(action) = chosen {
            self.blackchpok_workbench_action(action);
        }
        if !self.workbench.project && !self.workbench.commands && !self.review_open {
            if let Some(action) = self.editor.blackchpok_quick_open_dialog(ctx, lang) {
                self.blackchpok_workbench_action(action);
            }
        }
        if self.workbench.project {
            let mut open = true;
            let mut accept = false;
            egui::Window::new(tr("blackchpok_wb_project"))
                .id(egui::Id::new("blackchpok_project"))
                .default_width(490.)
                .collapsible(false)
                .anchor(Align2::CENTER_CENTER, [0., 0.])
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label(tr("blackchpok_editor_root"));
                    let input = ui.add(
                        egui::TextEdit::singleline(&mut self.workbench.project_path)
                            .char_limit(4096)
                            .desired_width(f32::INFINITY),
                    );
                    if let Some(source) = std::env::current_exe()
                        .ok()
                        .and_then(|p| p.parent().map(|p| p.join("source")))
                    {
                        if source.is_dir()
                            && ui
                                .selectable_label(false, source.display().to_string())
                                .clicked()
                        {
                            self.workbench.project_path = source.display().to_string();
                        }
                    }
                    let ready = self.editor.blackchpok_can_navigate()
                        && std::path::Path::new(&self.workbench.project_path).is_absolute();
                    if !self.editor.blackchpok_can_navigate() {
                        ui.weak(tr("blackchpok_editor_draft_navigation"));
                    }
                    accept = ui
                        .add_enabled(ready, egui::Button::new(tr("blackchpok_wb_project")))
                        .clicked()
                        || (ready
                            && input.lost_focus()
                            && ctx.input(|i| i.key_pressed(egui::Key::Enter)));
                });
            if accept {
                self.editor
                    .blackchpok_project(ctx, self.workbench.project_path.clone());
                self.workbench.files = true;
                self.workbench.opening_chat = self.workbench.new_chat;
                self.preferences.visible[1] = true;
            }
            self.workbench.project =
                open && !accept && !ctx.input(|i| i.key_pressed(egui::Key::Escape));
        }
    }
}
pub(super) fn blackchpok_fonts(ctx: &egui::Context) {
    use std::fs;
    let candidates: &[&str] = if cfg!(windows) {
        &[
            "C:/Windows/Fonts/segoeui.ttf",
            "C:/Windows/Fonts/segoeuib.ttf",
        ]
    } else if cfg!(target_os = "macos") {
        &[
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
        ]
    } else {
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        ]
    };
    let mut fonts = egui::FontDefinitions::default();
    for (idx, path) in candidates.iter().enumerate() {
        if let Ok(data) = fs::read(path) {
            let family = if idx == 0 {
                egui::FontFamily::Proportional
            } else {
                egui::FontFamily::Name("heading".into())
            };
            let key = format!("platform-ui-{idx}");
            fonts
                .font_data
                .insert(key.clone(), egui::FontData::from_owned(data).into());
            let mut names = fonts.families[&egui::FontFamily::Proportional].clone();
            names.insert(0, key);
            fonts.families.insert(family, names);
        }
    }
    let fallback = fonts.families[&egui::FontFamily::Proportional].clone();
    fonts
        .families
        .entry(egui::FontFamily::Name("heading".into()))
        .or_insert(fallback);
    ctx.set_fonts(fonts);
    ctx.style_mut(|s| {
        s.text_styles
            .insert(egui::TextStyle::Body, FontId::proportional(15.));
        s.text_styles
            .insert(egui::TextStyle::Button, FontId::proportional(15.));
        s.text_styles.insert(
            egui::TextStyle::Heading,
            FontId::new(19., egui::FontFamily::Name("heading".into())),
        );
        s.spacing.button_padding = vec2(8., 5.);
    });
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    #[test]
    fn blackchpok_palette_filters_tokens_and_shortcuts_in_both_languages() {
        let languages = BlackChpokLanguages::blackchpok_bundled();
        for code in ["uk", "en"] {
            let lang = languages.blackchpok_current(code);
            let label = lang.blackchpok_text("blackchpok_wb_project");
            let first = label.split_whitespace().next().unwrap();
            assert!(blackchpok_palette_matches(
                label,
                "Ctrl+O",
                &format!("CTRL+O {first}")
            ));
            assert!(!blackchpok_palette_matches(label, "Ctrl+O", "ctrl+p"));
            assert!(blackchpok_palette_matches(label, "Ctrl+O", "  "));
        }
        assert_eq!(blackchpok_palette_selection(0, 0, 1), 0);
        assert_eq!(blackchpok_palette_selection(0, 3, -1), 0);
        assert_eq!(blackchpok_palette_selection(0, 3, 1), 1);
        assert_eq!(blackchpok_palette_selection(2, 3, 1), 2);
        assert_eq!(blackchpok_palette_selection(7, 2, 0), 1);
    }
    #[test]
    fn blackchpok_workspace_cards_fit_desktop_widths() {
        let ctx = egui::Context::default();
        blackchpok_fonts(&ctx);
        let languages = BlackChpokLanguages::blackchpok_bundled();
        for code in ["uk", "en"] {
            for width in [360., 560., 1280., 1710.] {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(width, 900.),
                    )),
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let right = ui.max_rect().right();
                        assert!(blackchpok_welcome(
                            ui,
                            &languages.blackchpok_current(code),
                            Color32::GREEN
                        )
                        .is_none());
                        assert!(ui.min_rect().right() <= right + 1., "{width} {code}");
                    });
                });
            }
        }
    }
    #[test]
    fn blackchpok_workspace_actions_preserve_other_panels() {
        let mut app = BlackChpokVisualFoundation::default();
        app.blackchpok_workbench_action(7);
        assert!(app.workbench.search && app.workbench.editor);
        app.blackchpok_workbench_action(1);
        assert!(!app.workbench.search && app.workbench.editor);
        app.blackchpok_workbench_action(3);
        assert!(!app.preferences.visible[1] && app.preferences.visible[5]);
        app.blackchpok_workbench_action(3);
        assert!(app.preferences.visible[1] && app.preferences.visible[0]);
        app.blackchpok_workbench_action(4);
        assert!(app.workbench.models && app.preferences.visible[3]);
    }
}
