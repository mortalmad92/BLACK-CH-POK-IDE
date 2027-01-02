//! First-party BCCL-1.0. Presentation adapted from main 143591b and STABLE
//! 40d1559 blackchpok_ide/chat_list_panel.py, chat_panel.py and 10-chat-history.png.
//! Chat selection never starts a worker, approves an edit or changes a task.
use super::*;
use egui::{Button, Color32, Frame, RichText};
use std::collections::BTreeSet;

use crate::blackchpok_queue::BLACKCHPOK_CHAT_PAGE_SIZE;

#[derive(Default)]
pub(super) struct BlackChpokConversations {
    filter: String,
    archived: bool,
    pending_new: Option<std::sync::Arc<BlackChpokWorkspaceTools>>,
    expanded: Option<String>,
    search_cursors: Vec<String>,
    search_changed: Option<std::time::Instant>,
    search_cache: Option<BlackChpokChatSearch>,
    transcript_cursors: Vec<String>,
    transcript_cache: Option<BlackChpokTranscript>,
    search_pending: Option<BlackChpokChatSearchPending>,
}

struct BlackChpokChatSearch {
    query: String,
    before: Option<String>,
    archived: bool,
    rows: Option<Vec<BlackChpokDisplayRow>>,
}

struct BlackChpokTranscript {
    chat: String,
    workspace: String,
    before: Option<String>,
    rows: Option<Vec<BlackChpokDisplayRow>>,
}

enum BlackChpokChatRead {
    Search(BlackChpokChatSearch),
    Transcript(BlackChpokTranscript),
}

struct BlackChpokChatSearchPending {
    read: BlackChpokChatRead,
    previous_rows: Option<Vec<BlackChpokDisplayRow>>,
}

impl BlackChpokConversations {
    fn blackchpok_search_query(&self) -> String {
        self.filter.trim().to_lowercase()
    }

    fn blackchpok_search_cache(&self) -> Option<&BlackChpokChatSearch> {
        self.search_cache.as_ref().filter(|cache| {
            cache.before.as_ref() == self.search_cursors.last()
                && cache.query == self.blackchpok_search_query()
                && cache.archived == self.archived
        })
    }

    fn blackchpok_transcript_cache(&self, chat: &str, workspace: &str) -> Option<&BlackChpokTranscript> {
        self.transcript_cache.as_ref().filter(|cache| {
            cache.chat == chat && cache.workspace == workspace
                && cache.before.as_ref() == self.transcript_cursors.last()
        })
    }

    pub(super) fn blackchpok_search_contains(&self, ticket: &BlackChpokTicket) -> bool {
        self.blackchpok_search_cache()
            .and_then(|cache| cache.rows.as_ref())
            .is_some_and(|rows| rows.iter().any(|row| blackchpok_ticket(row) == *ticket))
    }

    pub(super) fn blackchpok_reset_transcript(&mut self) {
        self.transcript_cursors.clear();
        self.transcript_cache = None;
        self.expanded = None;
    }

    pub(super) fn blackchpok_invalidate_search(&mut self) {
        self.search_cache = None;
        self.search_cursors.clear();
        self.blackchpok_reset_transcript();
    }

    pub(super) fn blackchpok_abort_search(&mut self) {
        self.search_pending = None;
        self.blackchpok_invalidate_search();
    }

    pub(super) fn blackchpok_read_pending(&self) -> bool {
        self.search_pending.is_some()
    }

    pub(super) fn blackchpok_finish_search(
        &mut self,
        rows: Option<Vec<BlackChpokDisplayRow>>,
        committed: bool,
    ) -> Option<Vec<BlackChpokDisplayRow>> {
        let Some(pending) = self.search_pending.take() else {
            return rows;
        };
        let rows = if committed { rows } else { None };
        match pending.read {
            BlackChpokChatRead::Search(mut cache) => {
                cache.rows = rows;
                self.search_cache = Some(cache);
            }
            BlackChpokChatRead::Transcript(mut cache) => {
                cache.rows = rows;
                self.transcript_cache = Some(cache);
            }
        }
        pending.previous_rows
    }

    fn blackchpok_changed_search(&mut self) {
        self.search_cursors.clear();
        self.search_cache = None;
        self.search_changed = Some(std::time::Instant::now());
    }
}

fn blackchpok_ticket(row: &BlackChpokDisplayRow) -> BlackChpokTicket {
    let t = &row.task;
    BlackChpokTicket {
        id: t.spec.id.clone(),
        chat_id: t.spec.chat_id.clone(),
        workspace: t.spec.workspace.clone(),
        attempt: t.attempt,
    }
}
// Opaque UI preference only. Never use this value for identity checks or authorization.
fn blackchpok_archive_key(profile: &Path, workspace: &str, chat: &str) -> u64 {
    egui::Id::new(("blackchpok_chat_archive", profile, workspace, chat)).value()
}
fn blackchpok_status(s: BlackChpokTaskStatus) -> &'static str {
    use BlackChpokTaskStatus::*;
    match s {
        Pending => "blackchpok_queue_pending",
        Active => "blackchpok_queue_active",
        Done => "blackchpok_queue_done",
        Failed => "blackchpok_queue_failed",
        Paused => "blackchpok_queue_paused",
        Cancelled => "blackchpok_queue_cancelled",
    }
}
fn blackchpok_card(
    ui: &mut egui::Ui,
    name: &str,
    text: &str,
    accent: Color32,
    more: &str,
    expanded: &mut Option<String>,
    id: String,
) {
    let full = expanded.as_ref() == Some(&id);
    let mut chars = text.chars();
    let preview: String = chars.by_ref().take(1600).collect();
    let long = chars.next().is_some();
    let response = Frame::group(ui.style())
        .fill(ui.visuals().widgets.inactive.bg_fill)
        .inner_margin(12.)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(name).strong().color(accent));
            ui.add_space(5.);
            if full && long {
                egui::ScrollArea::both()
                    .id_salt(&id)
                    .max_height(260.)
                    .show(ui, |ui| {
                        let mut value = text;
                        ui.add(
                            egui::TextEdit::multiline(&mut value)
                                .desired_width(f32::INFINITY)
                                .frame(false),
                        );
                    });
            } else {
                ui.add(egui::Label::new(preview).wrap().selectable(true));
            }
            if long && ui.selectable_label(full, more).clicked() {
                *expanded = (!full).then_some(id);
            }
        });
    let r = response.response.rect.shrink(3.);
    ui.painter().line_segment(
        [r.left_top(), r.left_bottom()],
        egui::Stroke::new(2_f32, accent),
    );
    ui.add_space(7.);
}
impl BlackChpokQueuePanel {
    fn blackchpok_open_chats(&mut self, ctx: &egui::Context) {
        let Some(parent) = self.default_parent.clone() else {
            return;
        };
        if self.queue.is_some()
            || self.blackchpok_shutdown_busy()
            || self.staged.is_some()
            || self.prepared_agent.is_some()
            || self.agent_resume.is_some()
        {
            return;
        }
        self.parent = parent.to_string_lossy().into_owned();
        self.task_page = 0;
        self.history_exact = None;
        self.blackchpok_launch(ctx, move || {
            match blackchpok_open_default_profile(&parent) {
                Ok(queue) => (Some(queue), Ok(()), None, None, None, None),
                Err(e) => (None, Err(e), None, None, None, None),
            }
        });
    }
    pub(super) fn blackchpok_load_page(&mut self, ctx: &egui::Context) {
        if self.display_rows.is_some() || self.queue.is_none() || self.worker.is_some() {
            return;
        }
        let page = self.task_page;
        let exact = self.history_exact.clone();
        self.blackchpok_launch_queue(ctx, move |queue, _, _| {
            let result = match exact {
                Some(id) => queue.blackchpok_display_exact(&id),
                None => queue.blackchpok_display_page(page),
            };
            match result {
                Ok(rows) => (Some(queue), Ok(()), None, None, None, Some(rows)),
                Err(e) => (Some(queue), Err(e), None, None, None, Some(Vec::new())),
            }
        });
        if self.worker.is_none() {
            self.display_rows = Some(Vec::new());
        }
    }
    fn blackchpok_can_read_chat(&self) -> bool {
        self.worker.is_none() && self.queue.is_some() && self.staged.is_none()
            && self.prepared_agent.is_none() && !self.blackchpok_host_busy()
    }

    // Borrow the existing exclusive writer on the I/O thread, but do
    // not reset task-center inspection or either independent chat cache.
    fn blackchpok_start_chat_read(
        &mut self,
        ctx: &egui::Context,
        read: BlackChpokChatRead,
        work: impl FnOnce(&BlackChpokNativeQueue) -> io::Result<Vec<BlackChpokDisplayRow>> + Send + 'static,
    ) {
        if !self.blackchpok_can_read_chat() { return; }
        let Some(queue) = self.queue.take() else { return; };
        let mut input = Some((queue, self.history_view.take()));
        match blackchpok_spawn_io(&mut input, ctx, move |(queue, history)| {
            match work(&queue) {
                Ok(rows) => (Some(queue), Ok(()), None, None, history, Some(rows)),
                Err(error) => (Some(queue), Err(error), None, None, history, None),
            }
        }, blackchpok_spawn_queue_io) {
            Ok(rx) => {
                self.error = false;
                self.worker = Some(rx);
                self.conversations.search_pending = Some(BlackChpokChatSearchPending {
                    read,
                    previous_rows: self.display_rows.take(),
                });
            }
            Err(_) => {
                let (queue, history) = input.expect("failed read retains queue");
                self.queue = Some(queue);
                self.history_view = history;
                self.error = true;
                self.conversations.search_pending = Some(BlackChpokChatSearchPending {
                    read,
                    previous_rows: self.display_rows.take(),
                });
                self.display_rows = self.conversations.blackchpok_finish_search(None, false);
            }
        }
    }

    fn blackchpok_start_chat_search(&mut self, ctx: &egui::Context, archive: &BTreeSet<u64>) {
        let query = self.conversations.blackchpok_search_query();
        let before = self.conversations.search_cursors.last().cloned();
        let archived = self.conversations.archived;
        let search = self.conversations.filter.clone();
        let cursor = before.clone();
        let archive = archive.clone();
        self.blackchpok_start_chat_read(ctx, BlackChpokChatRead::Search(BlackChpokChatSearch {
            query, before, archived, rows: None,
        }), move |queue| {
            queue.blackchpok_global_chat_page(&search, cursor.as_deref(), |task| {
                archive.contains(&blackchpok_archive_key(
                    queue.blackchpok_evidence_root(), &task.spec.workspace, &task.spec.chat_id
                )) == archived
            })
        });
    }

    fn blackchpok_start_transcript(&mut self, ctx: &egui::Context) {
        let chat = self.chat.clone();
        let workspace = self.workspace.clone();
        let before = self.conversations.transcript_cursors.last().cloned();
        let cursor = before.clone();
        self.blackchpok_start_chat_read(ctx, BlackChpokChatRead::Transcript(BlackChpokTranscript {
            chat: chat.clone(), workspace: workspace.clone(), before, rows: None,
        }), move |queue| {
            queue.blackchpok_chat_transcript_page(&chat, &workspace, cursor.as_deref())
        });
    }

    pub(super) fn blackchpok_new_conversation(
        &mut self,
        scope: std::sync::Arc<BlackChpokWorkspaceTools>,
    ) -> bool {
        let Ok(now) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) else {
            return false;
        };
        if !self.blackchpok_select_editor_scope(scope) {
            return false;
        }
        self.chat = format!("chat-{:x}", now.as_nanos());
        self.task_page = 0;
        self.history_exact = None;
        self.display_rows = None;
        self.conversations = Default::default();
        self.goal_notice = None;
        true
    }
    pub(crate) fn blackchpok_conversation_title(&self) -> &str {
        &self.chat
    }
    pub(crate) fn blackchpok_request_new_chat(
        &mut self,
        ctx: &egui::Context,
        scope: std::sync::Arc<BlackChpokWorkspaceTools>,
    ) {
        if self.queue.is_none() {
            self.blackchpok_open_chats(ctx);
        }
        if self.queue.is_some() || self.worker.is_some() {
            self.conversations.pending_new = Some(scope);
        }
    }
    pub(crate) fn blackchpok_chat_sidebar(
        &mut self,
        ui: &mut egui::Ui,
        lang: &BlackChpokLanguage,
        accent: Color32,
        scope: Option<std::sync::Arc<BlackChpokWorkspaceTools>>,
        archive: &mut BTreeSet<u64>,
    ) -> Option<usize> {
        let tr = |k| lang.blackchpok_text(k);
        let mut action = None;
        ui.heading(tr("blackchpok_chats"));
        ui.add_space(7.);
        let can_new = self.blackchpok_can_select_history_scope()
            || (self.queue.is_none()
                && !self.blackchpok_shutdown_busy()
                && self.default_parent.is_some()
                && self.staged.is_none()
                && self.prepared_agent.is_none()
                && self.agent_resume.is_none()
                && self.goal.is_empty()
                && self.agent_goal.is_empty());
        let fg = if ui.visuals().dark_mode {
            Color32::BLACK
        } else {
            Color32::WHITE
        };
        let new = ui
            .add_enabled_ui(can_new, |ui| {
                ui.add_sized(
                    [ui.available_width(), 42.],
                    Button::new(
                        RichText::new(format!("+   {}", tr("blackchpok_chat_new")))
                            .strong()
                            .color(fg),
                    )
                    .fill(accent),
                )
            })
            .inner;
        if new.clicked() {
            let Some(scope) = scope else {
                return Some(11);
            };
            self.blackchpok_request_new_chat(ui.ctx(), scope);
        }
        if self.worker.is_none() {
            if let Some(scope) = self.conversations.pending_new.take() {
                if self.blackchpok_new_conversation(scope) {
                    action = Some(8);
                } else {
                    self.error = true;
                }
            }
        }
        ui.add_space(8.);
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 32.).max(1.);
            let input = ui.add(
                egui::TextEdit::singleline(&mut self.conversations.filter)
                    .hint_text(tr("blackchpok_chat_find"))
                    .char_limit(128)
                    .desired_width(width),
            );
            let clear = ui
                .add_enabled(!self.conversations.filter.is_empty(), Button::new("×"))
                .on_hover_text(tr("blackchpok_chat_clear_search"))
                .clicked()
                || (input.has_focus() && ui.input_mut(|i| {
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                }));
            if clear {
                self.conversations.filter.clear();
                input.request_focus();
            }
            if clear || input.changed() {
                self.conversations.blackchpok_changed_search();
            }
        });
        ui.add_space(7.);
        ui.horizontal(|ui| {
            ui.strong(tr("blackchpok_chat_history"));
            if let Some(q) = &self.queue {
                ui.weak(q.blackchpok_task_count().to_string())
                    .on_hover_text(tr("blackchpok_queue_total"));
            }
        });
        ui.separator();
        if self.worker.is_some() {
            ui.spinner();
            return action;
        }
        if self.queue.is_none() {
            if self.agent_worker.is_some()
                || self.prepared_agent.is_some()
                || self.staged.is_some()
                || self.agent_resume.is_some()
                || self.blackchpok_host_busy()
            {
                if ui.button(tr("blackchpok_panel_queue")).clicked() {
                    return Some(5);
                }
            } else if self.default_parent.is_some()
                && ui.button(tr("blackchpok_queue_default_open")).clicked()
            {
                self.blackchpok_open_chats(ui.ctx());
            }
            if self.error {
                ui.label(tr("blackchpok_queue_error"));
            }
            ui.weak(tr("blackchpok_chat_open_hint"));
            return action;
        }
        let can_select = self.blackchpok_can_select_history_scope();
        if self.conversations.blackchpok_search_cache().is_none() {
            if let Some(changed) = self.conversations.search_changed {
                let debounce = std::time::Duration::from_millis(140);
                if let Some(remaining) = debounce.checked_sub(changed.elapsed()) {
                    ui.ctx().request_repaint_after(remaining);
                    ui.spinner();
                    return action;
                }
            }
            if self.blackchpok_can_read_chat() {
                self.blackchpok_start_chat_search(ui.ctx(), archive);
                ui.spinner();
            } else {
                ui.weak(tr("blackchpok_queue_busy"));
            }
            return action;
        }
        let queue = self.queue.as_ref().unwrap();
        let mut selected = None;
        let mut seen = BTreeSet::new();
        let mut archive_changed = false;
        let height = (ui.available_height() - 102.).max(62.);
        let rows = self.conversations.blackchpok_search_cache()
            .and_then(|cache| cache.rows.as_deref()).unwrap_or_default();
        let next_cursor = (rows.len() > BLACKCHPOK_CHAT_PAGE_SIZE)
            .then(|| rows[BLACKCHPOK_CHAT_PAGE_SIZE - 1].task.spec.chat_id.clone());
        let search_failed = self.conversations.blackchpok_search_cache()
            .is_some_and(|cache| cache.rows.is_none());
        egui::ScrollArea::vertical()
            .id_salt("blackchpok_chats")
            .auto_shrink([false, false])
            .max_height(height)
            .show(ui, |ui| {
                for row in rows.iter().take(BLACKCHPOK_CHAT_PAGE_SIZE) {
                    let spec = &row.task.spec;
                    let id = blackchpok_archive_key(
                        queue.blackchpok_evidence_root(),
                        &spec.workspace,
                        &spec.chat_id,
                    );
                    if archive.contains(&id) != self.conversations.archived {
                        continue;
                    }
                    if !seen.insert((&spec.workspace, &spec.chat_id)) {
                        continue;
                    }
                    let active = spec.workspace == self.workspace && spec.chat_id == self.chat;
                    let fill = if active {
                        ui.visuals().widgets.active.bg_fill
                    } else {
                        ui.visuals().widgets.inactive.bg_fill
                    };
                    ui.push_id(id, |ui| {
                        Frame::group(ui.style())
                            .fill(fill)
                            .inner_margin(8.)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                let title = spec
                                    .goal
                                    .lines()
                                    .next()
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or(&spec.chat_id);
                                if ui
                                    .add_enabled(
                                        can_select,
                                        Button::new(
                                            RichText::new(
                                                title.chars().take(45).collect::<String>(),
                                            )
                                            .strong(),
                                        )
                                        .frame(false)
                                        .wrap(),
                                    )
                                    .on_hover_text(format!("{}\n{}", spec.chat_id, spec.workspace))
                                    .clicked()
                                {
                                    selected = Some(blackchpok_ticket(row));
                                }
                                ui.horizontal_wrapped(|ui| {
                                    ui.small(tr(blackchpok_status(row.task.status)));
                                    let archived = self.conversations.archived;
                                    if ui
                                        .add_enabled(
                                            archived || archive.len() < 512,
                                            Button::new(tr(if archived {
                                                "blackchpok_chat_restore"
                                            } else {
                                                "blackchpok_chat_archive"
                                            }))
                                            .small(),
                                        )
                                        .clicked()
                                    {
                                        if archived {
                                            archive.remove(&id);
                                        } else {
                                            archive.insert(id);
                                        }
                                        archive_changed = true;
                                    }
                                });
                            });
                    });
                    ui.add_space(4.);
                }
                if search_failed {
                    ui.colored_label(ui.visuals().error_fg_color, tr("blackchpok_queue_error"));
                } else if seen.is_empty() {
                    ui.weak(tr("blackchpok_chat_search_empty"));
                }
            });
        if let Some(ticket) = selected {
            if self.blackchpok_select_history_scope(&ticket) {
                action = Some(8);
            }
        }
        let was_archived = self.conversations.archived;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.conversations.archived, false, tr("blackchpok_chat_active"));
            ui.selectable_value(&mut self.conversations.archived, true, tr("blackchpok_chat_archived"));
        });
        if archive_changed || was_archived != self.conversations.archived {
            self.conversations.blackchpok_changed_search();
        } else {
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!self.conversations.search_cursors.is_empty(), Button::new("◀")).clicked() {
                    self.conversations.search_cursors.pop();
                    self.conversations.search_cache = None;
                }
                ui.label(format!("{} {}", tr("blackchpok_chat_search_page"), self.conversations.search_cursors.len() + 1));
                if ui.add_enabled(next_cursor.is_some(), Button::new("▶")).clicked() {
                    if let Some(cursor) = next_cursor {
                        self.conversations.search_cursors.push(cursor);
                        self.conversations.search_cache = None;
                    }
                }
                if search_failed && ui.button(tr("blackchpok_chat_retry_search")).clicked() {
                    self.conversations.search_cache = None;
                }
            });
        }
        action
    }
    pub(crate) fn blackchpok_conversation(
        &mut self,
        ui: &mut egui::Ui,
        lang: &BlackChpokLanguage,
        accent: Color32,
    ) {
        let tr = |k| lang.blackchpok_text(k);
        let mut load = None;
        let mut shown = false;
        if self.goal_notice == Some(false) {
            ui.colored_label(
                ui.visuals().error_fg_color,
                tr("blackchpok_queue_agent_goal_failed"),
            );
        }
        if !self.chat.is_empty() {
            ui.add(egui::Label::new(RichText::new(&self.workspace).small().weak()).truncate())
                .on_hover_text(&self.workspace);
        }
        if let Some(worker) = self.agent_worker.as_ref() {
            if let Some(stats) = worker.blackchpok_metrics() {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(tr("blackchpok_chat_progress"));
                    ui.label(format!(
                        "{}  {}",
                        tr("blackchpok_queue_agent_completed"),
                        stats.accepted_tasks
                    ));
                    ui.label(format!(
                        "{}  {}",
                        tr("blackchpok_queue_agent_reviews"),
                        stats.review_count
                    ));
                    if let Some(model) = stats.model {
                        ui.label(format!(
                            "{}  {}",
                            tr("blackchpok_queue_agent_generated_tokens"),
                            model.generated_tokens
                        ));
                    }
                });
            }
            if let Some(review) = worker.blackchpok_review() {
                blackchpok_card(
                    ui,
                    tr(if worker.blackchpok_review_is_edit() {
                        "blackchpok_queue_agent_edit_review"
                    } else {
                        "blackchpok_queue_agent_review"
                    }),
                    review,
                    accent,
                    tr("blackchpok_chat_more"),
                    &mut self.conversations.expanded,
                    "review".into(),
                );
            } else {
                if !worker.blackchpok_idle() {
                    ui.spinner();
                }
                ui.label(self.blackchpok_workbench_status(lang));
            }
            return;
        }
        if !self.chat.is_empty() && self.queue.is_some()
            && self.conversations.blackchpok_transcript_cache(&self.chat, &self.workspace).is_none()
            && self.blackchpok_can_read_chat()
        {
            self.blackchpok_start_transcript(ui.ctx());
            ui.spinner();
            return;
        }
        // Borrow the cache field directly so card expansion remains an
        // independent mutable presentation preference.
        let transcript = self.conversations.transcript_cache.as_ref().filter(|cache| {
            cache.chat == self.chat && cache.workspace == self.workspace
                && cache.before.as_ref() == self.conversations.transcript_cursors.last()
        });
        let transcript_failed = transcript.is_some_and(|cache| cache.rows.is_none());
        let rows = transcript.and_then(|cache| cache.rows.as_deref()).unwrap_or_default();
        let next_cursor = (rows.len() > BLACKCHPOK_CHAT_PAGE_SIZE)
            .then(|| rows[BLACKCHPOK_CHAT_PAGE_SIZE - 1].task.spec.id.clone());
        if transcript_failed {
            ui.colored_label(ui.visuals().error_fg_color, tr("blackchpok_queue_error"));
            if ui.button(tr("blackchpok_chat_retry_search")).clicked() {
                self.conversations.transcript_cache = None;
            }
            return;
        }
        if !rows.is_empty() {
            let mut total = 0;
            let mut accepted = 0;
            for row in rows.iter().take(BLACKCHPOK_CHAT_PAGE_SIZE) {
                total += 1;
                if row.task.status == BlackChpokTaskStatus::Done && !row.task.recovery_required {
                    accepted += 1;
                }
            }
            if total > 0 {
                ui.label(format!(
                    "{}   {accepted} / {total}",
                    tr("blackchpok_chat_page_progress")
                ));
                ui.add(
                    egui::ProgressBar::new(accepted as f32 / total as f32)
                        .fill(accent)
                        .desired_height(4.),
                );
                ui.add_space(7.);
            }
        }
        for row in rows.iter().take(BLACKCHPOK_CHAT_PAGE_SIZE).rev() {
            let task = &row.task;
            if self.chat != task.spec.chat_id || self.workspace != task.spec.workspace {
                continue;
            }
            shown = true;
            let ticket = blackchpok_ticket(row);
            let view = self.history_view.as_ref().filter(|v| v.ticket == ticket);
            let goal = view
                .and_then(|v| v.goal.as_deref())
                .unwrap_or(&task.spec.goal);
            let result = view
                .and_then(|v| v.result.as_deref())
                .unwrap_or(&task.result);
            ui.push_id(&ticket.id, |ui| {
                if !goal.is_empty() {
                    blackchpok_card(
                        ui,
                        tr(if task.spec.from_user {
                            "blackchpok_chat_you"
                        } else {
                            "blackchpok_wb_tasks"
                        }),
                        goal,
                        ui.visuals().strong_text_color(),
                        tr("blackchpok_chat_more"),
                        &mut self.conversations.expanded,
                        format!("g{}", ticket.id),
                    );
                }
                let done = task.status == BlackChpokTaskStatus::Done && !task.recovery_required;
                if done && !result.is_empty() {
                    blackchpok_card(
                        ui,
                        tr("blackchpok_panel_agent"),
                        result,
                        accent,
                        tr("blackchpok_chat_more"),
                        &mut self.conversations.expanded,
                        format!("r{}", ticket.id),
                    );
                } else {
                    ui.weak(tr(if task.recovery_required {
                        "blackchpok_queue_fenced"
                    } else {
                        blackchpok_status(task.status)
                    }));
                }
                if (goal.is_empty() || (done && result.is_empty() && row.result_len > 0))
                    && ui.button(tr("blackchpok_chat_load")).clicked()
                {
                    load = Some((ticket.clone(), done));
                }
            });
        }
        if shown {
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!self.conversations.transcript_cursors.is_empty(), Button::new(tr("blackchpok_chat_newer"))).clicked() {
                    self.conversations.transcript_cursors.pop();
                    self.conversations.transcript_cache = None;
                }
                ui.label(format!("{} {}", tr("blackchpok_chat_search_page"), self.conversations.transcript_cursors.len() + 1));
                if ui.add_enabled(next_cursor.is_some(), Button::new(tr("blackchpok_chat_older"))).clicked() {
                    if let Some(cursor) = next_cursor {
                        self.conversations.transcript_cursors.push(cursor);
                        self.conversations.transcript_cache = None;
                    }
                }
            });
        }
        if !shown {
            if self.blackchpok_shutdown_busy() {
                ui.spinner();
                ui.label(self.blackchpok_workbench_status(lang));
            } else {
                blackchpok_card(
                    ui,
                    tr("blackchpok_wb_tip"),
                    tr(if self.chat.is_empty() {
                        "blackchpok_chat_open_hint"
                    } else {
                        "blackchpok_chat_ready"
                    }),
                    accent,
                    "",
                    &mut self.conversations.expanded,
                    "hint".into(),
                );
            }
        }
        if let Some((ticket, done)) = load {
            self.blackchpok_launch_queue(ui.ctx(), move |q, _, rows| {
                let mut v = BlackChpokHistoryView {
                    ticket: ticket.clone(),
                    goal: None,
                    result: None,
                    receipts: None,
                    dependencies: None,
                };
                let result = (|| -> io::Result<()> {
                    v.goal = Some(q.blackchpok_read_display_spec(&ticket)?.goal);
                    if done {
                        v.result = Some(q.blackchpok_read_display_result(&ticket)?);
                    }
                    Ok(())
                })();
                let view = result.is_ok().then_some(v);
                (Some(q), result, None, None, view, rows)
            });
        }
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    #[test]
    fn blackchpok_failed_submission_preserves_both_drafts() {
        for draft in ["", "new"] {
            let mut panel = BlackChpokQueuePanel::default();
            panel.workbench_draft = draft.into();
            panel.goal = "old".into();
            panel.pending_goal = Some(panel.goal.clone());
            panel.workbench_submission = true;
            panel.blackchpok_ack_draft(false);
            assert_eq!(
                panel.workbench_draft,
                if draft.is_empty() { "old" } else { "new" }
            );
            assert_eq!(panel.goal, if draft.is_empty() { "" } else { "old" });
            assert!(!panel.workbench_submission);
        }
    }

    #[test]
    fn blackchpok_conversations_use_actual_queue_and_preserve_drafts() {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "blackchpok_chat_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        struct BlackChpokTemp(PathBuf);
        impl Drop for BlackChpokTemp {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let tmp = BlackChpokTemp(root);
        let workspace = tmp.0.join("project");
        fs::create_dir(&workspace).unwrap();
        let parent = tmp.0.join("config").join("BlackChpokIDE").join("RUST");
        let scope =
            std::sync::Arc::new(BlackChpokWorkspaceTools::blackchpok_new(&workspace).unwrap());
        let mut panel = BlackChpokQueuePanel::default();
        panel.queue = Some(blackchpok_open_default_profile(&parent).unwrap());
        assert!(panel.blackchpok_new_conversation(scope.clone()));
        let chat = panel.chat.clone();
        let ctx = egui::Context::default();
        let lang = crate::blackchpok_language::BlackChpokLanguages::blackchpok_bundled()
            .blackchpok_current("uk");
        let mut archive = BTreeSet::new();
        panel.goal = "Перевір файл".into();
        assert!(!panel.blackchpok_new_conversation(scope.clone()));
        assert!(panel.blackchpok_submit_draft(&ctx));
        let wait = |panel: &mut BlackChpokQueuePanel| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while panel.worker.is_some() {
                panel.blackchpok_poll();
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        wait(&mut panel);
        assert_eq!(panel.goal_notice, Some(true));
        let q = panel.queue.as_mut().unwrap();
        let t = q
            .blackchpok_reserve(&chat, &panel.workspace)
            .unwrap()
            .unwrap();
        q.blackchpok_settle_verified(
            &t,
            crate::blackchpok_queue::BlackChpokVerifiedOutcome::Completed,
            "Готово".into(),
        )
        .unwrap();
        let key = blackchpok_archive_key(q.blackchpok_evidence_root(), &panel.workspace, &chat);
        assert_ne!(
            key,
            blackchpok_archive_key(q.blackchpok_evidence_root(), "other", &chat)
        );
        drop(panel.queue.take());
        panel.queue = Some(blackchpok_open_default_profile(&parent).unwrap());
        panel.blackchpok_load_page(&ctx);
        wait(&mut panel);
        let row = &panel.display_rows.as_ref().unwrap()[0];
        assert_eq!(blackchpok_ticket(row), t);
        assert_eq!(row.task.spec.goal, "Перевір файл");
        assert_eq!(
            panel
                .queue
                .as_ref()
                .unwrap()
                .blackchpok_read_display_result(&t)
                .unwrap(),
            "Готово"
        );
        assert!(panel.blackchpok_select_history_scope(&t));
        panel.workbench_draft = "unsent".into();
        let q = panel.queue.as_ref().unwrap();
        let count = q.blackchpok_task_count();
        for query in ["пЕРЕВІР", "гОТОВО"] {
            let rows = q.blackchpok_search_display_window(query, 0).unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(blackchpok_ticket(&rows[0]), t);
            assert!(rows[0].task.result.is_empty());
        }
        assert!(q.blackchpok_search_display_window("unmatched", 0).unwrap().is_empty());
        assert!(q.blackchpok_search_display_window("Готово", 1).unwrap().is_empty());
        assert_eq!(q.blackchpok_task_count(), count);
        panel.conversations.filter = "Перевір".into();
        panel.blackchpok_start_chat_search(&ctx, &archive);
        wait(&mut panel);
        assert!(panel.conversations.blackchpok_search_contains(&t));
        assert_eq!(blackchpok_ticket(&panel.display_rows.as_ref().unwrap()[0]), t);
        for archived in [false, true, false] {
            if archived {
                archive.insert(key);
            } else {
                archive.remove(&key);
            }
            panel.conversations.archived = archived;
            panel.conversations.blackchpok_changed_search();
            panel.blackchpok_start_chat_search(&ctx, &archive);
            wait(&mut panel);
            assert!(panel.conversations.blackchpok_search_contains(&t));
            panel.blackchpok_start_transcript(&ctx);
            wait(&mut panel);
            let _ = ctx.run(Default::default(), |ctx| {
                egui::SidePanel::left("test_chats").show(ctx, |ui| {
                    panel.blackchpok_chat_sidebar(
                        ui,
                        &lang,
                        Color32::GREEN,
                        Some(scope.clone()),
                        &mut archive,
                    );
                });
                egui::CentralPanel::default().show(ctx, |ui| {
                    panel.blackchpok_conversation(ui, &lang, Color32::GREEN);
                    panel.blackchpok_workbench_composer(ui, &lang, Color32::GREEN);
                });
            });
        }
        assert_eq!(panel.queue.as_ref().unwrap().blackchpok_task_count(), 1);
        assert!(panel.blackchpok_shutdown_has_draft());
        assert_eq!(panel.workbench_draft, "unsent");
        panel.blackchpok_start_transcript(&ctx);
        wait(&mut panel);
        let view = panel.conversations.blackchpok_transcript_cache(&panel.chat, &panel.workspace).unwrap();
        let rows = view.rows.as_ref().unwrap();
        assert_eq!(blackchpok_ticket(&rows[0]), t);
        assert_eq!(rows[0].task.result, "Готово");
        assert_eq!(panel.workbench_draft, "unsent");
        assert_eq!(panel.queue.as_ref().unwrap().blackchpok_task_count(), 1);
    }
}
