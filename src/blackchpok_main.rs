//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-UI-SHELL; STATE=IMPLEMENTED_UNVERIFIED
//! BLACKCHPOK_AI: PURPOSE=Connect the visual shell to centralized translations.
//! BLACKCHPOK_AI: INVARIANT=The UI does not own chain state or execute translation content.
//! BLACKCHPOK_AI: HANDOFF=docs/blackchpok_handoff.md
//! Independent presentation-only starting point for the new Rust product.
#![deny(unsafe_code)]
// Narrow native host lease adapters only; other modules deny unsafe code.
#[cfg(windows)]
#[allow(unsafe_code)]
mod blackchpok_host_lease;
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[path = "blackchpok_unix_host_lease.rs"]
mod blackchpok_host_lease;
mod blackchpok_file_verification;
mod blackchpok_readonly_client;
#[cfg(windows)]
mod blackchpok_service_identity;
mod blackchpok_service_observation;
mod blackchpok_retained_cache;
mod blackchpok_review_cabinet;
mod blackchpok_device_cabinet;
mod blackchpok_native_media;
mod blackchpok_media_events;
mod blackchpok_context;
mod blackchpok_gguf;
mod blackchpok_model_hub;
mod blackchpok_exact_edit;
mod blackchpok_verification;
mod blackchpok_verification_compiler;
#[cfg(all(target_os="linux",target_arch="x86_64"))]
#[allow(unsafe_code)] // Narrow native sandbox kernel ABI; no product execution caller.
mod blackchpok_linux_compiler;
#[cfg(all(windows,target_arch="x86_64"))]
#[allow(unsafe_code)] // Narrow LPAC/Job ABI, gated host-only execution.
mod blackchpok_windows_compiler;
mod blackchpok_editor;
mod blackchpok_autonomous_policy;
mod blackchpok_durable;
mod blackchpok_queue;
mod blackchpok_queue_panel;
mod blackchpok_agent;
mod blackchpok_agent_worker;
mod blackchpok_public_research;
mod blackchpok_runtime_profile;
#[allow(unsafe_code)] // Read-only OS memory observation, historical platform ABI.
mod blackchpok_host_memory;
mod blackchpok_vector_rank;
mod blackchpok_rag;
mod blackchpok_model_json;
mod blackchpok_native_profile;
mod blackchpok_native_engine;
mod blackchpok_native_model;
mod blackchpok_os_sha256;
mod blackchpok_runtime_bundle;
#[cfg(any(all(windows,target_arch="x86_64"),test))]
#[allow(unsafe_code)] // Exact independently reviewed profile only.
mod blackchpok_host_admission;
#[cfg(windows)]
#[allow(unsafe_code)] // Exact independently admitted V5 ABI, no automatic call site.
mod blackchpok_native_bridge;
use blackchpok_review_cabinet::BlackChpokReviewCabinet;
use eframe::egui;
mod blackchpok_visual;
mod blackchpok_syntax;
mod blackchpok_workbench;
mod blackchpok_language;
mod blackchpok_preferences;
use blackchpok_preferences::{BlackChpokPreferences, BlackChpokSavePolicy, BlackChpokTheme, blackchpok_preferences_path, blackchpok_load_preferences, blackchpok_save_preferences};
use std::{path::PathBuf, time::Instant};
use blackchpok_language::{BlackChpokLanguage, BlackChpokLanguages};
use blackchpok_visual::{blackchpok_atom_icon, blackchpok_emblem, blackchpok_language_button, blackchpok_panel_icon};

impl BlackChpokTheme {
    fn blackchpok_visuals(self) -> egui::Visuals {
        let mut v = match self { Self::Light => egui::Visuals::light(), _ => egui::Visuals::dark() };
        // Semantic colors inherited from STABLE blackchpok_ide/theme.py.
        // Keep native widget states and the existing three-mode setting;
        // no periodic repaint, preference migration or legacy UI runtime.
        use egui::Color32 as C;
        let (panel,editor,input,hover,active,fg,border,accent,selection)=match self{
            Self::Dark=>(C::from_rgb(25,29,38),C::from_rgb(20,24,32),C::from_rgb(37,43,54),
                C::from_rgb(48,56,69),C::from_rgb(43,69,62),C::from_rgb(229,233,240),
                C::from_rgb(51,61,75),C::from_rgb(101,231,172),C::from_rgb(48,75,75)),
            Self::Light=>(C::from_rgb(247,246,242),C::from_rgb(251,250,247),C::WHITE,
                C::from_rgb(236,234,222),C::from_rgb(227,225,213),C::from_rgb(38,37,30),
                C::from_rgb(215,212,198),C::from_rgb(180,83,43),C::from_rgb(240,226,207)),
            Self::Black=>(C::BLACK,C::BLACK,C::from_rgb(23,23,27),
                C::from_rgb(37,37,43),C::from_rgb(36,68,60),C::from_rgb(229,233,240),
                C::from_rgb(61,72,86),C::from_rgb(101,231,172),C::from_rgb(48,75,75)),
        };
        v.panel_fill=panel;
        v.window_fill=panel;
        v.extreme_bg_color=editor;
        v.widgets.noninteractive.bg_fill=panel;
        v.widgets.noninteractive.bg_stroke.color=border;
        v.widgets.noninteractive.fg_stroke.color=fg;
        v.widgets.inactive.bg_fill=input;
        v.widgets.inactive.weak_bg_fill=input;
        v.widgets.inactive.bg_stroke.color=border;
        v.widgets.inactive.fg_stroke.color=fg;
        v.widgets.hovered.bg_fill=hover;
        v.widgets.hovered.weak_bg_fill=hover;
        v.widgets.hovered.fg_stroke.color=fg;
        v.widgets.active.bg_fill=active;
        v.widgets.active.weak_bg_fill=active;
        v.widgets.active.fg_stroke.color=fg;
        v.selection.bg_fill=selection;
        v.selection.stroke.color=fg;
        v.hyperlink_color=accent;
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
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
enum BlackChpokCloseState{
    #[default]
    Open,
    Draining,
    Approved,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum BlackChpokCloseAction{KeepOpen,Wait,ReviewDraft,Close}
impl BlackChpokCloseState{
    fn blackchpok_action(self,busy:bool,draft:bool)->BlackChpokCloseAction{
        match self{
            Self::Open=>BlackChpokCloseAction::KeepOpen,
            Self::Approved=>BlackChpokCloseAction::Close,
            Self::Draining if busy=>BlackChpokCloseAction::Wait,
            Self::Draining if draft=>BlackChpokCloseAction::ReviewDraft,
            Self::Draining=>BlackChpokCloseAction::Close,
        }
    }
}
struct BlackChpokVisualFoundation {
    preferences: BlackChpokPreferences,
    languages: BlackChpokLanguages,
    preference_path: Option<PathBuf>,
    save_policy: BlackChpokSavePolicy,
    save_failed: bool,
    window_observed: Option<([u32; 2], bool)>,
    panel_gesture: bool,
    panel_observed: [Option<u32>; 6],
    review_cabinet: BlackChpokReviewCabinet,
    model_hub: blackchpok_model_hub::BlackChpokModelHub,
    editor: blackchpok_editor::BlackChpokEditor,
    queue_panel: blackchpok_queue_panel::BlackChpokQueuePanel,
    workbench:blackchpok_workbench::BlackChpokWorkbench,
    review_open: bool,
    close_state:BlackChpokCloseState,
}
impl Default for BlackChpokVisualFoundation {
    fn default() -> Self {
        let preferences = BlackChpokPreferences::default();
        Self {
            save_policy: BlackChpokSavePolicy::blackchpok_new(&preferences), preferences,
            languages: BlackChpokLanguages::blackchpok_bundled(), preference_path: None,
            save_failed: false, window_observed: None, panel_gesture: false, panel_observed: [None; 6],
            review_cabinet: BlackChpokReviewCabinet::default(), review_open: false,
            workbench:Default::default(),close_state:BlackChpokCloseState::Open,
            model_hub:Default::default(),editor:Default::default(),queue_panel:Default::default(),
        }
    }
}
impl BlackChpokVisualFoundation {
    fn blackchpok_shutdown_busy(&self)->bool{
        self.queue_panel.blackchpok_shutdown_busy()||self.model_hub.blackchpok_shutdown_busy()
            ||self.editor.blackchpok_busy()||self.review_cabinet.blackchpok_shutdown_busy()
    }
    fn blackchpok_shutdown_has_draft(&self)->bool{
        self.queue_panel.blackchpok_shutdown_has_draft()||self.editor.blackchpok_shutdown_has_draft()
    }
    fn blackchpok_begin_shutdown(&mut self){
        self.queue_panel.blackchpok_begin_shutdown();
        self.model_hub.blackchpok_stop_inspection();
        self.review_cabinet.blackchpok_begin_shutdown();
    }
    // No new work may be dispatched while the window is draining.
    // A close request is not approval to discard an unacknowledged draft.
    fn blackchpok_show_shutdown(&mut self,ctx:&egui::Context)->bool{
        let action=self.close_state.blackchpok_action(self.blackchpok_shutdown_busy(),self.blackchpok_shutdown_has_draft());
        match action{
            BlackChpokCloseAction::KeepOpen=>return false,
            BlackChpokCloseAction::Close=>{
                if self.close_state!=BlackChpokCloseState::Approved{
                    self.close_state=BlackChpokCloseState::Approved;
                    self.blackchpok_flush_preferences();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                return true;
            }
            _=>{}
        }
        let locale=self.languages.blackchpok_current(&self.preferences.language);
        let tr=|key:&str|locale.blackchpok_text(key);
        let mut stay=false;let mut discard=false;
        egui::CentralPanel::default().show(ctx,|ui|{
            ui.heading(tr("blackchpok_shutdown_title"));
            if action==BlackChpokCloseAction::Wait{
                ui.spinner();
                ui.label(tr("blackchpok_shutdown_wait"));
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }else{
                ui.label(tr("blackchpok_shutdown_draft"));
                discard=ui.button(tr("blackchpok_shutdown_discard")).clicked();
            }
            stay=ui.button(tr("blackchpok_shutdown_stay")).clicked();
        });
        if stay{
            self.close_state=BlackChpokCloseState::Open;
            ctx.request_repaint();
        }else if discard&&action==BlackChpokCloseAction::ReviewDraft{
            self.close_state=BlackChpokCloseState::Approved;
            self.blackchpok_flush_preferences();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        true
    }
    // BLACKCHPOK_AI: BOUNDARY=UI_PREFERENCES_ONLY; no wallet or chain authority.
    fn blackchpok_flush_preferences(&mut self) {
        self.save_policy.blackchpok_observe(&self.preferences, Instant::now());
        if !self.save_policy.blackchpok_pending() { return; }
        let result = self.preference_path.as_ref()
            .ok_or(std::io::ErrorKind::NotFound.into())
            .and_then(|path| blackchpok_save_preferences(path, &self.preferences));
        self.save_failed = result.is_err();
        self.save_policy.blackchpok_attempt(&self.preferences, result.is_ok());
    }

    fn blackchpok_capture_window(&mut self, ctx: &egui::Context) {
        ctx.input(|input| {
            let viewport = input.viewport();
            if viewport.minimized == Some(true) || viewport.fullscreen == Some(true) { return; }
            let maximized = viewport.maximized.unwrap_or(self.preferences.maximized);
            let Some(rect) = viewport.inner_rect else { return; };
            let size = rect.size();
            if !size.x.is_finite() || !size.y.is_finite() || size.x < 100. || size.y < 100. { return; }
            let measured = ([size.x.round().clamp(100., 16384.) as u32, size.y.round().clamp(100., 16384.) as u32], maximized);
            // First measurement is a baseline, not a preference change.
            if let Some(previous) = self.window_observed.replace(measured) {
                if previous.1 != maximized { self.preferences.maximized = maximized; }
                if !maximized && previous.0 != measured.0 { self.preferences.window_size = measured.0; }
            }
        });
    }

    fn blackchpok_record_panel(&mut self, index: usize, size: f32) {
        if !size.is_finite() || size < 44. { return; }
        let measured = size.round().clamp(44., 8192.) as u32;
        let previous = self.panel_observed[index].replace(measured);
        if self.panel_gesture && previous.is_some_and(|value| value != measured) {
            self.preferences.panel_sizes[index] = measured;
        }
    }

    fn blackchpok_autosave(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.save_policy.blackchpok_observe(&self.preferences, now);
        let gesture_active = ctx.input(|input| input.pointer.primary_down());
        if let Some(delay) = self.save_policy.blackchpok_delay(now, gesture_active) {
            if delay.is_zero() {
                let previous_error = self.save_failed;
                self.blackchpok_flush_preferences();
                if previous_error != self.save_failed { ctx.request_repaint(); }
            } else {
                // One deferred wake-up for a real pending change, not a periodic timer.
                ctx.request_repaint_after(delay);
            }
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
        if ctx.input(|input|input.viewport().close_requested())&&self.close_state!=BlackChpokCloseState::Approved{
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close_state=BlackChpokCloseState::Draining;
        }
        if self.close_state==BlackChpokCloseState::Draining{self.blackchpok_begin_shutdown();}
        self.review_cabinet.blackchpok_poll(ctx);
        self.editor.blackchpok_tick();self.queue_panel.blackchpok_tick(ctx);self.model_hub.blackchpok_tick();
        if self.blackchpok_show_shutdown(ctx){return;}
        if self.workbench.opening_chat&&!self.editor.blackchpok_busy(){
            self.workbench.opening_chat=false;
            if let Some(scope)=self.editor.blackchpok_workspace_draft(){
                self.workbench.files=false;
                self.preferences.visible[1]=true;
                self.preferences.visible[3]=true;
                self.queue_panel.blackchpok_request_new_chat(ctx,scope);
            }
        }
        let review_was_open = self.review_open;
        self.blackchpok_capture_window(ctx);
        let pointer_down = ctx.input(|input| input.pointer.primary_down());
        // Capture a completed panel gesture on its release frame as well.
        self.panel_gesture |= pointer_down;
        let initial_language = self.preferences.language.clone();
        let locale = self.languages.blackchpok_current(&initial_language);
        let tr = |key: &str| locale.blackchpok_text(key);
        let labels = [tr("blackchpok_panel_activity"), tr("blackchpok_panel_files"), tr("blackchpok_panel_terminal"), tr("blackchpok_panel_agent"), tr("blackchpok_panel_queue"), tr("blackchpok_panel_editor")];
        let accent = if self.preferences.theme == BlackChpokTheme::Light { egui::Color32::from_rgb(180, 83, 43) }
            else { egui::Color32::from_rgb(101, 231, 172) };
        use blackchpok_workbench::blackchpok_nav;
        let wb=|key|locale.blackchpok_text(key);
        let width=ctx.content_rect().width();
        let surface=self.preferences.theme.blackchpok_visuals();
        let bar=if self.preferences.theme==BlackChpokTheme::Dark{egui::Color32::from_rgb(29,34,44)}else{surface.panel_fill};
        let mut action=None;
        if !self.workbench.project && !self.review_open{
            ctx.input_mut(|i|{
                for (mods,key,n) in [(egui::Modifiers::COMMAND|egui::Modifiers::SHIFT,egui::Key::P,2),
                    (egui::Modifiers::COMMAND,egui::Key::P,12),(egui::Modifiers::COMMAND,egui::Key::O,0),
                    (egui::Modifiers::COMMAND,egui::Key::B,3),(egui::Modifiers::COMMAND|egui::Modifiers::SHIFT,egui::Key::F,7)]{
                    if i.consume_key(mods,key){action=Some(n);break;}
                }
            });
        }
        egui::TopBottomPanel::top("header").frame(egui::Frame::new().fill(bar).inner_margin(8.)).show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.set_min_height(34.);
                blackchpok_emblem(ui,32.,1.);
                ui.label(egui::RichText::new("BLACKCHPOK").family(egui::FontFamily::Name("heading".into())).strong().size(15.));
                ui.label(egui::RichText::new("IDE").color(accent).family(egui::FontFamily::Name("heading".into())).strong().size(15.));
                let name=std::path::Path::new(self.editor.blackchpok_root()).file_name().and_then(|n|n.to_str()).unwrap_or(tr("blackchpok_wb_none"));
                if ui.add(egui::Button::new(format!("{}  ▾",name.chars().take(26).collect::<String>())).frame(false)).clicked(){action=Some(0);}
                ui.menu_button(tr("blackchpok_wb_menu"),|ui|{
                    for (idx,k) in [(0,"blackchpok_wb_project"),(12,"blackchpok_wb_file"),(7,"blackchpok_editor_search_title")]{
                        if ui.button(tr(k)).clicked(){action=Some(idx);ui.close();}
                    }
                });
                ui.menu_button(tr("blackchpok_layout"), |ui| {
                    if ui.button(tr("blackchpok_restore_layout")).clicked() {
                        self.preferences.visible = BlackChpokPreferences::default().visible;
                        ui.close();
                    }
                    for (kind, label) in labels.iter().enumerate() {
                        if ui.selectable_label(self.preferences.visible[kind], *label).clicked() { self.blackchpok_toggle(kind); }
                    }
                });
                ui.menu_button(tr("blackchpok_wb_agent"),|ui|{
                    for (n,k) in [(8,"blackchpok_panel_agent"),(4,"blackchpok_model_catalog_title"),(5,"blackchpok_panel_queue")]{
                        if ui.button(tr(k)).clicked(){action=Some(n);ui.close();}
                    }
                });
                if width>1350.{ui.add_space((ui.max_rect().right()-ui.next_widget_position().x-640.).max(0.));}
                if ui.button(tr("blackchpok_wb_palette")).clicked(){action=Some(2);}
                if ui.button("BlackChpok Chain").on_hover_text(tr("blackchpok_review_title")).clicked(){self.review_open=!self.review_open;}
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
            ui.add_space(5.);
            ui.separator();
            ui.horizontal_wrapped(|ui|{
                if blackchpok_panel_icon(ui,0,labels[0],self.preferences.visible[0],accent){self.blackchpok_toggle(0);}
                for (idx,key,kind) in [(1,"blackchpok_wb_code",5),(8,"blackchpok_wb_agent",3),(4,"blackchpok_wb_models",0),(5,"blackchpok_wb_tasks",4),(7,"blackchpok_wb_search",6)]{
                    let selected=match idx{1=>self.workbench.editor&&!self.workbench.search&&self.preferences.visible[5],8=>self.preferences.visible[3],4=>self.workbench.models,5=>self.preferences.visible[4],_=>self.workbench.search};
                    if blackchpok_nav(ui,kind,tr(key),selected,accent,false){
                        match idx{8=>self.blackchpok_toggle(3),5=>self.blackchpok_toggle(4),4=>self.workbench.models=!self.workbench.models,_=>action=Some(idx)}
                    }
                }
                if width>880.{ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                    for k in [5,4,3,1]{if blackchpok_panel_icon(ui,k,labels[k],self.preferences.visible[k],accent){self.blackchpok_toggle(k);}}
                });}
            });
        });
        if let Some(idx)=action{self.blackchpok_workbench_action(idx);}
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui|{
                ui.weak(concat!("BlackChpok IDE   ·   Rust   ·   v",env!("CARGO_PKG_VERSION")));
                if self.queue_panel.blackchpok_show_global_status(ui,&locale){self.preferences.visible[4]=true;}
                if self.model_hub.blackchpok_show_global_status(ui,&locale){self.workbench.models=true;}
            });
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
            let response = egui::TopBottomPanel::bottom("queue").resizable(true).default_height(if self.preferences.panel_sizes[4]==120{(ctx.content_rect().height()*0.4).min(420.)}else{self.preferences.panel_sizes[4] as f32}).show(ctx, |ui| { ui.horizontal(|ui|{
                ui.heading(labels[4]);
                if ui.button("×").clicked(){self.blackchpok_toggle(4);}
            }); egui::ScrollArea::vertical().id_salt("blackchpok_queue_panel").show(ui,|ui|{
                self.queue_panel.blackchpok_offer_workspace(ui,&locale,self.editor.blackchpok_workspace_draft());
                self.queue_panel.blackchpok_show_model_review(ui,&locale,self.model_hub.blackchpok_review_observation());
                self.queue_panel.blackchpok_show(ui,&locale,self.model_hub.blackchpok_shutdown_busy()||self.editor.blackchpok_manual_io_busy(),&mut self.preferences.host_profile,
                    self.model_hub.blackchpok_selected_model());
            }); });
            self.blackchpok_record_panel(4, response.response.rect.height());
        }
        if self.preferences.visible[0] && width>=850.{
            egui::SidePanel::left("wb_rail").exact_width(114.).resizable(false).frame(egui::Frame::new().fill(surface.panel_fill).inner_margin(4.)).show(ctx,|ui|{
                for (idx,kind,key) in [(8,3,"blackchpok_chats"),(0,1,"blackchpok_panel_files"),(5,4,"blackchpok_wb_tasks"),(7,6,"blackchpok_wb_search"),(4,0,"blackchpok_wb_models"),(2,7,"blackchpok_wb_tools")]{
                    let active=match idx{8=>self.preferences.visible[1]&&!self.workbench.files,0=>self.preferences.visible[1]&&self.workbench.files,5=>self.preferences.visible[4],7=>self.workbench.search,4=>self.workbench.models,2=>self.workbench.commands,_=>false};
                    if blackchpok_nav(ui,kind,tr(key),active,accent,true){
                        match idx{0|8=>{self.workbench.files=idx==0;self.preferences.visible[1]=true;if idx==8{self.preferences.visible[3]=true;}},5=>self.blackchpok_toggle(4),_=>self.blackchpok_workbench_action(idx)}
                    }
                }
            });
        }
        if self.preferences.visible[1] && (width>=730.||!self.preferences.visible[3]){
            let response=egui::SidePanel::left("files").resizable(true).width_range(176. ..=width.max(730.)*0.33)
                .default_width(self.preferences.panel_sizes[1] as f32).frame(egui::Frame::new().fill(surface.extreme_bg_color).inner_margin(9.)).show(ctx,|ui|{
                if width<850.{
                    ui.horizontal(|ui|{
                        ui.selectable_value(&mut self.workbench.files,false,tr("blackchpok_chats"));
                        ui.selectable_value(&mut self.workbench.files,true,labels[1]);
                    });
                }
                if !self.workbench.files{
                    if let Some(action)=self.queue_panel.blackchpok_chat_sidebar(ui,&locale,accent,self.editor.blackchpok_workspace_draft(),&mut self.preferences.archived_chats){
                        self.blackchpok_workbench_action(action);
                    }
                    return;
                }
                ui.horizontal(|ui|{
                    ui.strong(tr("blackchpok_wb_explorer"));
                    if ui.button("+").on_hover_text(tr("blackchpok_wb_project")).clicked(){self.blackchpok_workbench_action(0);}
                });
                ui.separator();
                if self.editor.blackchpok_show_files(ui,&locale){self.blackchpok_workbench_action(1);}
            });
            self.blackchpok_record_panel(1,response.response.rect.width());
        }
        let free=ctx.available_rect().width();
        if self.preferences.visible[3] && (free>=560.||!self.preferences.visible[5]||!self.workbench.editor){
            let preferred=if self.preferences.panel_sizes[3]==376{free*0.445}else{self.preferences.panel_sizes[3] as f32};
            let agent_width=if free<560.||!self.preferences.visible[5]{free-2.}else{preferred};
            let response=egui::SidePanel::left(egui::Id::new(("wb_agent",width>=1800.,width>=2500.))).resizable(free>=560.).default_width(agent_width)
                .width_range(240_f32.min(free)..=if free>=560.&&self.preferences.visible[5]{free-285.}else{free})
                .frame(egui::Frame::new().fill(surface.panel_fill).inner_margin(12.)).show(ctx,|ui|{
                ui.horizontal(|ui|{
                    let (r,_)=ui.allocate_exact_size(egui::vec2(24.,26.),egui::Sense::hover());
                    blackchpok_visual::blackchpok_draw_icon(ui.painter(),r.center(),8,accent);
                    ui.vertical(|ui|{
                        ui.label(egui::RichText::new(wb("blackchpok_wb_agent")).family(egui::FontFamily::Name("heading".into())).strong().size(19.));
                        let title=self.queue_panel.blackchpok_conversation_title();
                        ui.weak(if title.is_empty(){wb("blackchpok_wb_local").to_owned()}else{title.chars().take(28).collect()});
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                        let status=self.queue_panel.blackchpok_workbench_status(&locale);
                        if ui.add(egui::Button::new(egui::RichText::new(status).strong()).fill(surface.widgets.active.bg_fill)).on_hover_text(labels[4]).clicked(){self.preferences.visible[4]=true;}
                    });
                });
                ui.add_space(12.);
                let feed_height=(ui.available_height()-193.).max(64.);
                egui::ScrollArea::vertical().id_salt("blackchpok_chat_feed").stick_to_bottom(true)
                    .auto_shrink([false,false]).max_height(feed_height).show(ui,|ui|{
                        self.queue_panel.blackchpok_conversation(ui,&locale,accent);
                    });
                let tabs=if ui.available_width()>560.{5}else{3};
                ui.columns(tabs,|cols|{
                    for (col,(idx,key)) in cols.iter_mut().zip([(5,"blackchpok_chat_progress"),(9,"blackchpok_panel_files"),(2,"blackchpok_wb_palette"),(4,"blackchpok_wb_models"),(10,"blackchpok_chat_history")]){
                        if col.add_sized([col.available_width(),30.],egui::Button::new(tr(key))).clicked(){self.blackchpok_workbench_action(idx);}
                    }
                });
                ui.separator();
                if self.queue_panel.blackchpok_workbench_composer(ui,&locale,accent){self.preferences.visible[4]=true;}
            });
            if free>=560.&&self.preferences.visible[5]{self.blackchpok_record_panel(3,response.response.rect.width());}
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(surface.extreme_bg_color).inner_margin(12.)).show(ctx,|ui|{
            if self.preferences.visible[5]&&ui.available_width()>90.{
                ui.horizontal(|ui|{
                    if self.workbench.editor{
                        if ui.button("‹").on_hover_text(tr("blackchpok_wb_workspace")).clicked(){self.workbench.editor=false;self.workbench.search=false;}
                        ui.strong(if self.workbench.search{tr("blackchpok_editor_search_title")}else{labels[5]});
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                        if ui.button("+").on_hover_text(tr("blackchpok_wb_file")).clicked(){self.blackchpok_workbench_action(12);}
                    });
                });
                egui::ScrollArea::vertical().id_salt("blackchpok_editor_panel").show(ui,|ui|{
                    if self.workbench.search{
                        self.editor.blackchpok_search_panel(ui,&locale);
                        if ui.button(labels[5]).clicked(){self.workbench.search=false;}
                    }else if self.workbench.editor{self.editor.blackchpok_show(ui,&locale,self.preference_path.as_deref().and_then(std::path::Path::parent),!self.queue_panel.blackchpok_shutdown_busy()&&!self.queue_panel.blackchpok_model_controls_reserved());}
                    else if let Some(idx)=blackchpok_workbench::blackchpok_welcome(ui,&locale,accent){self.blackchpok_workbench_action(if idx==1{12}else{idx});}
                });
            }
        });
        if self.workbench.models{
            egui::Window::new(tr("blackchpok_model_catalog_title")).id(egui::Id::new("blackchpok_models"))
                .default_width(660.).vscroll(true).open(&mut self.workbench.models).show(ctx,|ui|{
                    let reserved=self.queue_panel.blackchpok_model_controls_reserved();
                    if reserved{ui.label(tr("blackchpok_model_session_reserved"));}
                    ui.add_enabled_ui(!reserved,|ui|{
                        self.model_hub.blackchpok_offer_folder(ui,&locale,self.editor.blackchpok_model_folder_draft());
                        self.model_hub.blackchpok_show(ui,&locale);
                    });
                });
        }
        self.blackchpok_workbench_dialogs(ctx,&locale);
        if self.review_open {
            let mut open = self.review_open;
            egui::Window::new(tr("blackchpok_review_title")).id(egui::Id::new("blackchpok_review_cabinet"))
                .open(&mut open).default_width(460.).vscroll(true).show(ctx, |ui| {
                    self.review_cabinet.blackchpok_show(ui, &locale,&mut self.preferences.service_profiles);
                });
            self.review_open = open;
        }
        if !self.review_open {
            self.review_cabinet.blackchpok_cancel_device();
            if review_was_open { self.review_cabinet.blackchpok_close_review(); }
        }
        if self.preferences.language != initial_language { ctx.request_repaint(); }
        self.blackchpok_autosave(ctx);
        self.panel_gesture = pointer_down;
    }
}
fn main() -> eframe::Result<()> {
    // Acquire before preferences, GUI, or future companion launches.
    let args: Vec<_> = std::env::args_os().skip(1).take(18).collect();
    let service_start=args.first().is_some_and(|arg|arg=="--service-start");
    let service_stop=args.first().is_some_and(|arg|arg=="--service-stop");
    let service_register=args.first().is_some_and(|arg|arg=="--service-register");
    let service_startup=match args.first().and_then(|arg|arg.to_str()){
        Some("--service-startup-status")=>Some(None),
        Some("--service-startup-enable")=>Some(Some(true)),
        Some("--service-startup-disable")=>Some(Some(false)),
        _=>None,
    };
    let service_check=args.first().is_some_and(|arg|arg=="--service-preflight")||service_start||service_stop||service_register||service_startup.is_some();
    let limit=if service_check{17}else{13};
    if args.len()>limit{eprintln!("BLACKCHPOK_IDE_REVIEW_QUERY_ERROR_V1 Arguments");std::process::exit(2);}
    // An inert metadata query does not start a GUI or acquire a role
    // lease. It cannot access project state or authorize another binary.
    if args.len()==1&&args[0]=="--version"{
        println!(concat!("BlackChpok IDE ",env!("CARGO_PKG_VERSION")));
        return Ok(());
    }
    // Local service-manager observation is read-only and deliberately
    // independent of the IDE singleton. A reported state is not admission.
    if args.len()==1&&args[0]=="--service-status"{
        let states=blackchpok_service_observation::blackchpok_observe_services();
        println!("BLACKCHPOK_SCM_STATUS_V1 chain {}",states[0].blackchpok_wire());
        println!("BLACKCHPOK_SCM_STATUS_V1 light-node {}",states[1].blackchpok_wire());
        return Ok(());
    }
    let agent_profile=args.first().is_some_and(|arg|arg=="--agent-profile");
    if agent_profile&&(!cfg!(all(windows,target_arch="x86_64"))||args.len()!=2||!std::path::Path::new(&args[1]).is_absolute()){
        eprintln!("BLACKCHPOK_AGENT_PROFILE_ERROR_V1 UnsupportedOrInvalid");std::process::exit(2);
    }
    let discovery_query=args.first().is_some_and(|arg|arg=="--discovery-proof");
    let device_setup = args.first().is_some_and(|arg| arg == "--device-setup");
    let device_view = args.first().is_some_and(|arg| arg == "--device-view");
    let query = args.first().is_some_and(|arg| arg == "--review-query");
    let pinned_query=args.first().is_some_and(|arg|arg=="--review-pinned-query");
    let view = args.first().is_some_and(|arg| arg == "--review-view");
    let cache_query = args.first().is_some_and(|arg|arg=="--review-cache-query");
    let cache_view = args.first().is_some_and(|arg|arg=="--review-cache-view");
    let direct_cache_query=args.first().is_some_and(|arg|arg=="--retained-cache-query");
    if !args.is_empty()&&!(agent_profile||service_check||discovery_query||device_setup||device_view||query||pinned_query||view||cache_query||cache_view||direct_cache_query){
        eprintln!("BLACKCHPOK_IDE_REVIEW_QUERY_ERROR_V1 Arguments");std::process::exit(2);
    }
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    let _host_lease = match blackchpok_host_lease::BlackChpokHostLease::blackchpok_claim(
        blackchpok_host_lease::BlackChpokHostRole::Ide,
    ) {
        Ok(lease) => lease,
        Err(error) if matches!(error.kind(), std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::WouldBlock) => {
            eprintln!("BlackChpok IDE is already running.");
            if agent_profile || service_check || query || pinned_query || view || cache_query || cache_view || direct_cache_query || device_view || device_setup || discovery_query { std::process::exit(6); }
            return Ok(());
        }
        Err(error) => {
            eprintln!("BlackChpok IDE host lease unavailable: {error}");
            std::process::exit(1);
        }
    };
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        eprintln!("BlackChpok IDE host lease unavailable");
        std::process::exit(1);
    }
    if service_check || query || pinned_query || cache_query || direct_cache_query || discovery_query {
        use std::io::Write;
        let result=if service_start{blackchpok_service_observation::blackchpok_start_registered_service(&args[1..],&std::sync::atomic::AtomicBool::new(false))}
            else if service_stop{blackchpok_service_observation::blackchpok_stop_registered_service(&args[1..],&std::sync::atomic::AtomicBool::new(false))}
            else if service_register{blackchpok_service_observation::blackchpok_register_offline_service(&args[1..],&std::sync::atomic::AtomicBool::new(false))}
            else if let Some(automatic)=service_startup{blackchpok_service_observation::blackchpok_service_startup(&args[1..],automatic,&std::sync::atomic::AtomicBool::new(false))}
            else if service_check{blackchpok_readonly_client::blackchpok_service_check(&args[1..],&std::sync::atomic::AtomicBool::new(false))}
            else if discovery_query{blackchpok_readonly_client::blackchpok_discovery_query(&args[1..],&std::sync::atomic::AtomicBool::new(false))}
            else if pinned_query{blackchpok_readonly_client::blackchpok_pinned_query(&args[1..],&std::sync::atomic::AtomicBool::new(false))}
            else if cache_query{blackchpok_retained_cache::blackchpok_cache_query(&args[1..],None)}
            else if direct_cache_query{blackchpok_retained_cache::blackchpok_direct_cache_observation(&args[1..],None).map(|v|v.bytes)}
            else{blackchpok_readonly_client::blackchpok_query(&args[1..])};
        match result {
            Ok(bytes) => {
                let mut stdout = std::io::stdout().lock();
                if stdout.write_all(&bytes).and_then(|_| stdout.flush()).is_err() {
                    std::process::exit(5);
                }
                return Ok(());
            }
            Err(error) => {
                // Typed local diagnostics only; no untrusted child text.
                eprintln!("BLACKCHPOK_IDE_REVIEW_QUERY_ERROR_V1 {error:?}");
                std::process::exit(2);
            }
        }
    }
    let mut cabinet = match BlackChpokReviewCabinet::blackchpok_new(if view { Some(args[1..].to_vec()) } else { None }) {
        Ok(cabinet) => cabinet,
        Err(error) => {
            eprintln!("BLACKCHPOK_IDE_REVIEW_QUERY_ERROR_V1 {error:?}");
            std::process::exit(2);
        }
    };
    if cache_view && !cabinet.blackchpok_configure_cache(args[1..].to_vec()){
        eprintln!("BLACKCHPOK_IDE_REVIEW_QUERY_ERROR_V1 Arguments");std::process::exit(2);
    }
    if device_view && !cabinet.blackchpok_configure_device(args[1..].to_vec()) {
        eprintln!("BLACKCHPOK_IDE_DEVICE_PROFILE_ERROR_V1");std::process::exit(2);
    }
    if device_setup && !cabinet.blackchpok_configure_device_setup(args[1..].to_vec()) {
        eprintln!("BLACKCHPOK_IDE_DEVICE_PROFILE_ERROR_V1");std::process::exit(2);
    }
    #[allow(unused_mut)]
    let mut panel=blackchpok_queue_panel::BlackChpokQueuePanel::default();
    #[cfg(all(windows,target_arch="x86_64"))]
    if agent_profile{
        let Some(path)=args[1].to_str() else{eprintln!("BLACKCHPOK_AGENT_PROFILE_ERROR_V1 InvalidPath");std::process::exit(2);};
        panel.blackchpok_set_host_profile(path.to_owned());
    }
    blackchpok_run(cabinet, view || cache_view || device_view || device_setup,panel)
}

// The trusted host may pass its already owned queue and prepared agent
// into this very same native IDE window, not another application. It must
// retain the host singleton lease for the complete window lifetime.
// The ordinary main path may stage an independently pinned host profile;
// never derives native execution authority from the GUI or arguments.
fn blackchpok_run(review_cabinet: BlackChpokReviewCabinet, review_open: bool,
    mut queue_panel:blackchpok_queue_panel::BlackChpokQueuePanel) -> eframe::Result<()> {
    let path = blackchpok_preferences_path();
    queue_panel.blackchpok_set_default_parent(path.as_ref().and_then(|p|p.parent()).map(|p|p.to_path_buf()));
    let loaded = path.as_ref().ok_or(std::io::Error::from(std::io::ErrorKind::NotFound))
        .and_then(|path| blackchpok_load_preferences(path));
    let load_failed = loaded.is_err();
    let preferences = loaded.unwrap_or_default();
    #[cfg(all(windows,target_arch="x86_64"))]
    if let Some(saved)=preferences.host_profile.as_ref(){
        // A CLI selection takes priority. The remembered digest only
        // narrows the independent build allowlist; no implicit Start.
        queue_panel.blackchpok_restore_host_preference(saved);
    }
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
    eframe::run_native(concat!("BlackChpok IDE — v",env!("CARGO_PKG_VERSION")), options, Box::new(move |cc| {
        let languages = BlackChpokLanguages::blackchpok_load();
        let mut model_hub=blackchpok_model_hub::BlackChpokModelHub::default();
        model_hub.blackchpok_set_standard_catalogs(path.as_deref().and_then(std::path::Path::parent),std::env::current_exe().ok().as_deref());
        let mut review_cabinet=review_cabinet;
        review_cabinet.blackchpok_restore_service_preferences(&preferences.service_profiles);
        let mut app = BlackChpokVisualFoundation {
            save_policy: BlackChpokSavePolicy::blackchpok_new(&preferences), preferences,
            languages, preference_path: path, save_failed: load_failed,
            window_observed: None, panel_gesture: false, panel_observed: [None; 6],
            review_cabinet, review_open,model_hub,editor:Default::default(),queue_panel,
            workbench:Default::default(),close_state:BlackChpokCloseState::Open,
        };
        if app.queue_panel.blackchpok_has_prepared_agent()||app.queue_panel.blackchpok_has_host_profile(){
            app.preferences.visible[4]=true;
            // Startup layout is a baseline, not a user preference edit.
            app.save_policy=BlackChpokSavePolicy::blackchpok_new(&app.preferences);
        }
        blackchpok_workbench::blackchpok_fonts(&cc.egui_ctx);
        cc.egui_ctx.set_visuals(app.preferences.theme.blackchpok_visuals());
        Ok(Box::new(app))
    }))
}
#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    #[test]
    fn blackchpok_inherited_palette_preserves_readable_text_and_black_mode(){
        fn blackchpok_luminance(color:egui::Color32)->f64{
            let channel=|n:u8|{
                let v=f64::from(n)/255.0;
                if v<=0.04045{v/12.92}else{((v+0.055)/1.055).powf(2.4)}
            };
            0.2126*channel(color.r())+0.7152*channel(color.g())+0.0722*channel(color.b())
        }
        for theme in [BlackChpokTheme::Dark,BlackChpokTheme::Light,BlackChpokTheme::Black]{
            let v=theme.blackchpok_visuals();
            for widget in [v.widgets.noninteractive,v.widgets.inactive,v.widgets.hovered,v.widgets.active]{
                let a=blackchpok_luminance(widget.fg_stroke.color);
                let b=blackchpok_luminance(widget.bg_fill);
                assert!((a.max(b)+0.05)/(a.min(b)+0.05)>=4.5);
            }
            assert_eq!(v.dark_mode,theme!=BlackChpokTheme::Light);
        }
        assert_eq!(BlackChpokTheme::Black.blackchpok_visuals().extreme_bg_color,egui::Color32::BLACK);
    }
    #[test]
    fn blackchpok_close_requires_drained_workers_and_explicit_draft_discard(){
        use BlackChpokCloseAction as A;
        use BlackChpokCloseState as S;
        assert_eq!(S::Open.blackchpok_action(true,true),A::KeepOpen);
        assert_eq!(S::Draining.blackchpok_action(true,false),A::Wait);
        assert_eq!(S::Draining.blackchpok_action(true,true),A::Wait);
        assert_eq!(S::Draining.blackchpok_action(false,true),A::ReviewDraft);
        assert_eq!(S::Draining.blackchpok_action(false,false),A::Close);
        assert_eq!(S::Approved.blackchpok_action(false,true),A::Close);
    }
    #[test]
    fn blackchpok_product_version_matches_changelog_and_component_manifests(){
        let version=env!("CARGO_PKG_VERSION");
        for manifest in [include_str!("../Cargo.toml"),include_str!("../chain/Cargo.toml"),include_str!("../crypto/Cargo.toml")]{
            let expected=format!("version = {version:?}");
            assert_eq!(manifest.lines().find(|line|line.starts_with("version = ")),Some(expected.as_str()));
        }
        let expected=format!("## [{version}]");
        assert!(include_str!("../CHANGELOG.md").lines().any(|line|line.starts_with(&expected)));
    }
    #[test]
    fn blackchpok_cannot_hide_last_panel() {
        let mut app = BlackChpokVisualFoundation::default();
        for i in 0..6 { if app.preferences.visible[i] { app.blackchpok_toggle(i); } }
        assert_eq!(app.preferences.visible.iter().filter(|&&value| value).count(), 1);
    }
}
