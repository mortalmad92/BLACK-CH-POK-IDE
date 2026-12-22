//! M29 owner workbench. Only detached development drafts, no running-install writes.
use super::*;
use blackchpok_point_edit::native_chain::{owner_development_grant, OwnerDevelopmentGrant};
use blackchpok_point_edit::{
    blackchpok_verification_compiler::{Compiler, Error as CheckError, Receipt},
    blackchpok_rust_migration_plan::Plan,
};
use std::sync::{atomic::AtomicBool, Arc};

#[derive(Clone)]
pub(super) struct Tree {
    ws: Workspace,
    revision: String,
    repo: PathBuf,
}
fn check_session(grant: &OwnerDevelopmentGrant) -> io::Result<()> {
    if grant.current() {
        Ok(())
    } else {
        Err(io::ErrorKind::PermissionDenied.into())
    }
}
fn small(path: &Path) -> io::Result<String> {
    let meta = fs::symlink_metadata(path)?;
    if !regular(&meta) || meta.len() > 4096 {
        return Err(invalid("Invalid worktree metadata"));
    }
    let mut text = String::new();
    File::open(path)?.take(4097).read_to_string(&mut text)?;
    if text.len() > 4096 {
        return Err(invalid("Oversized worktree metadata"));
    }
    Ok(text.trim().to_owned())
}
impl Tree {
    fn connect(repo: &Path, path: &Path) -> io::Result<Self> {
        let ws = Workspace::new(path)?;
        if ws.root.starts_with(repo) || repo.starts_with(&ws.root) {
            return Err(invalid("Separate worktree required"));
        }
        let link = ws.root.join(".git");
        let admin = small(&link)?;
        let dir = PathBuf::from(
            admin
                .strip_prefix("gitdir: ")
                .ok_or_else(|| invalid("Linked checkout required"))?,
        )
        .canonicalize()?;
        if dir.parent() != Some(repo.join(".git/worktrees").canonicalize()?.as_path())
            || Path::new(&small(&dir.join("gitdir"))?).canonicalize()? != link.canonicalize()?
            || dir.join(small(&dir.join("commondir"))?).canonicalize()?
                != repo.join(".git").canonicalize()?
        {
            return Err(invalid("Different repository"));
        }
        let revision = small(&dir.join("HEAD"))?;
        if !matches!(revision.len(), 40 | 64) || !revision.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid("Detached revision required"));
        }
        Ok(Self {
            ws,
            repo: repo.to_owned(),
            revision,
        })
    }
    fn verify(&self) -> io::Result<()> {
        let other = Self::connect(&self.repo, &self.ws.root)?;
        if self.revision != other.revision || self.ws.root != other.ws.root {
            return Err(invalid("Revision changed"));
        }
        Ok(())
    }
    fn open(&self, path: &Path) -> io::Result<Buffer> {
        self.verify()?;
        let plan = Plan::shared().map_err(invalid)?;
        if !plan
            .modules()
            .iter()
            .any(|m| m.paths.iter().any(|p| Path::new(p) == path))
        {
            return Err(invalid("Unregistered path"));
        }
        self.ws.open(path)
    }
    fn write(
        &self,
        base: &Buffer,
        draft: String,
        authorize: impl Fn() -> io::Result<()>,
    ) -> io::Result<Saved> {
        authorize()?;
        if self.open(&base.path)?.raw != base.raw {
            return Err(invalid("Source changed"));
        }
        self.ws.save_checked(base, draft, || {
            self.verify()?;
            authorize()
        })
    }
}

pub(super) enum ResultMsg {
    Connected(Tree),
    Opened(Buffer),
    Written(Saved),
    Checked(Result<Receipt, CheckError>),
}
#[derive(Default)]
pub(super) struct Studio {
    pub open: bool,
    session: Option<OwnerDevelopmentGrant>,
    root: String,
    tree: Option<Tree>,
    filter: String,
    matched: Option<String>,
    hits: Vec<usize>,
    reveal: bool,
    selected: usize,
    tab: Option<Tab>,
    goal: String,
    request: Option<String>,
    proposal: Option<String>,
    receipt: Option<Result<Receipt, CheckError>>,
    cancel: Option<Arc<AtomicBool>>,
    failed: bool,
    notice: bool,
}
impl Studio {
    pub(super) fn expire(&mut self, chat: &mut crate::local_chat::Chat) {
        if self.session.as_ref().is_some_and(|g| !g.current()) {
            if let Some(cancel) = &self.cancel {
                cancel.store(true, Ordering::Release);
            }
            chat.clear_owner();
            *self = Self {
                open: self.open,
                selected: self.selected,
                filter: std::mem::take(&mut self.filter),
                ..Default::default()
            };
        }
    }
    // The embedded plan is immutable. Do not re-scan Python bindings on every token/frame.
    fn update_matches(&mut self, plan: &Plan) {
        if self.matched.as_deref() == Some(self.filter.as_str()) {
            return;
        }
        let query = self.filter.trim().to_lowercase();
        self.hits.clear();
        for (i, m) in plan.modules().iter().enumerate() {
            if query.is_empty()
                || m.id.to_lowercase().contains(&query)
                || m.label.to_lowercase().contains(&query)
                || m.capabilities
                    .iter()
                    .chain(&m.paths)
                    .any(|v| v.to_lowercase().contains(&query))
                || plan
                    .mapped(&m.id)
                    .any(|r| r.source_path.to_lowercase().contains(&query))
            {
                self.hits.push(i);
            }
        }
        if let Some(&first) = self.hits.first() {
            if !self.hits.contains(&self.selected) {
                self.selected = first;
            }
            if let Some(i) = self.hits.iter().copied().find(|&i| {
                let m = &plan.modules()[i];
                m.id.eq_ignore_ascii_case(&query)
                    || m.capabilities
                        .iter()
                        .chain(&m.paths)
                        .any(|v| v.eq_ignore_ascii_case(&query))
            }) {
                self.selected = i;
            }
        }
        self.matched = Some(self.filter.clone());
        self.reveal = true;
    }
    // Same plan and navigation in both modes. Public mode returns no file commands.
    fn catalog(
        &mut self,
        ui: &mut egui::Ui,
        uk: bool,
        plan: &Plan,
        can_open: bool,
    ) -> Option<String> {
        let tr = |en: &'static str, ua: &'static str| if uk { ua } else { en };
        let mut open = None;
        let narrow = ui.available_width() < 635.;
        let height = if owner_development_grant().is_some() {
            190.
        } else if narrow {
            155.
        } else {
            (ui.available_height() - 60.).clamp(240., 850.)
        };
        let layout = if narrow {
            egui::Layout::top_down(egui::Align::Min)
        } else {
            egui::Layout::left_to_right(egui::Align::Min)
        };
        ui.with_layout(layout, |ui| {
            ui.vertical(|ui| {
                ui.set_width(if narrow {
                    ui.available_width()
                } else {
                    (ui.available_width() * 0.34).clamp(234., 370.)
                });
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.filter)
                            .desired_width((ui.available_width() - 34.).max(30.))
                            .hint_text(tr("Module, capability, source…", "Модуль, функція, файл…")),
                    );
                    if ui
                        .button("×")
                        .on_hover_text(tr("Clear search", "Очистити пошук"))
                        .clicked()
                    {
                        self.filter.clear();
                    }
                });
                self.update_matches(plan);
                ui.weak(format!("{} / {}", self.hits.len(), plan.modules().len()));
                egui::ScrollArea::vertical()
                    .id_salt("module-list")
                    .max_height(height)
                    .show(ui, |ui| {
                        for &i in &self.hits {
                            let m = &plan.modules()[i];
                            let label = format!("{}  {}", m.id, m.label);
                            let button = ui.add_sized(
                                [ui.available_width(), 29.],
                                egui::Button::selectable(i == self.selected, &label).truncate(),
                            );
                            #[cfg(test)]
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(egui::Id::new(("catalog-item", i)), button.rect)
                            });
                            if self.reveal && i == self.selected {
                                button.scroll_to_me(Some(egui::Align::Center));
                                self.reveal = false;
                            }
                            if button.on_hover_text(label).clicked() {
                                self.selected = i;
                            }
                        }
                        if self.hits.is_empty() {
                            ui.weak(tr("No matching modules", "Модулів не знайдено"));
                        }
                    });
            });
            if self.hits.is_empty() {
                return;
            }
            ui.separator();
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                let Some(m) = plan.modules().get(self.selected) else {
                    return;
                };
                ui.heading(format!("{}  {}", m.id, m.label));
                ui.add_space(6.);
                ui.strong(tr("Planned capabilities", "Заплановані функції"));
                ui.horizontal_wrapped(|ui| {
                    for id in &m.capabilities {
                        ui.monospace(id);
                    }
                });
                for (label, ids) in [
                    (tr("Depends on", "Залежить від"), &m.depends),
                    (tr("Affected modules", "Залежні модулі"), &m.consumers),
                ] {
                    ui.horizontal_wrapped(|ui| {
                        ui.weak(label);
                        if ids.is_empty() {
                            ui.weak("—");
                        }
                        for id in ids {
                            if ui.link(id).clicked() {
                                if let Some(i) = plan.modules().iter().position(|v| v.id == *id) {
                                    self.selected = i;
                                    self.filter.clear();
                                    self.reveal = true;
                                }
                            }
                        }
                    });
                }
                ui.separator();
                ui.strong(format!("Rust · {}", m.paths.len()));
                egui::ScrollArea::vertical()
                    .id_salt(("sources", &m.id))
                    .max_height(height.min(200.))
                    .show(ui, |ui| {
                        for path in &m.paths {
                            if can_open {
                                if ui.button(path).clicked() {
                                    open = Some(path.clone());
                                }
                            } else {
                                ui.monospace(path);
                            }
                        }
                    });
                ui.collapsing(
                    format!("Python → Rust · {}", plan.mapped(&m.id).count()),
                    |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt(("mapping", &m.id))
                            .max_height(170.)
                            .show(ui, |ui| {
                                for row in plan.mapped(&m.id) {
                                    ui.label(format!(
                                        "{} → {}",
                                        row.source_path,
                                        row.candidate_capabilities.join(", ")
                                    ));
                                }
                            });
                    },
                );
            });
        });
        open
    }
    pub fn dirty(&self) -> bool {
        self.tab.as_ref().is_some_and(Tab::dirty)
    }
    pub fn receive(&mut self, _grant: &OwnerDevelopmentGrant, result: io::Result<ResultMsg>) {
        self.cancel = None;
        self.failed = result.is_err();
        if let Ok(msg) = result {
            match msg {
                ResultMsg::Connected(tree) => {
                    self.tree = Some(tree);
                    self.tab = None;
                    self.reset();
                }
                ResultMsg::Opened(buffer) => {
                    self.tab = Some(Tab::new(buffer));
                    self.reset();
                }
                ResultMsg::Written(saved) => {
                    let mut tab = Tab::new(saved.buffer);
                    tab.backup = saved.backup;
                    self.tab = Some(tab);
                    self.reset();
                    self.notice = true;
                }
                ResultMsg::Checked(result) => self.receipt = Some(result),
            }
        }
    }
    fn reset(&mut self) {
        self.request = None;
        self.proposal = None;
        self.receipt = None;
        self.notice = false;
    }
    fn model_proposal(tab: &Tab, old: &str, reply: &str) -> Result<String, &'static str> {
        let (tag, code) = reply.trim().split_once('\n').ok_or("Missing fence")?;
        if !matches!(tag.trim(), "```rust" | "```rs" | "```") {
            return Err("Unexpected language");
        }
        let body = code
            .strip_suffix("```")
            .filter(|body| body.ends_with('\n') && !body.contains("```") && !body.contains('\0'))
            .ok_or("Invalid code fence")?;
        let body = if old.ends_with('\n') {
            body
        } else {
            body.strip_suffix("\r\n")
                .or_else(|| body.strip_suffix('\n'))
                .unwrap_or(body)
        };
        if body.len() > MAX_FILE {
            return Err("Oversize reply");
        }
        Self::proposal_for(tab, old, body)
    }
    fn proposal_for(tab: &Tab, old: &str, new: &str) -> Result<String, &'static str> {
        if old.is_empty() || new.trim().is_empty() || old == new {
            return Err("Empty replacement");
        }
        let mut candidate = Tab::new(tab.buffer.clone());
        candidate.draft.clone_from(&tab.draft);
        candidate.query = old.to_owned();
        candidate.replacement = new.to_owned();
        if candidate.replace_exact(false)? != 1 || candidate.draft == tab.draft {
            return Err("Ambiguous replacement");
        }
        Ok(candidate.draft)
    }
}

enum Command {
    Connect,
    Open(String),
    Save,
    Ask(String),
    Check(String),
}
impl NativeApp {
    pub(super) fn development(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        uk: bool,
        accent: egui::Color32,
    ) {
        let tr = |en: &'static str, ua: &'static str| if uk { ua } else { en };
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr("← Editor", "← Редактор")).clicked() {
                self.studio.open = false;
            }
            ui.separator();
            ui.heading(tr("IDE modules", "Модулі IDE"));
        });
        ui.separator();
        if !self.studio.open {
            return;
        }
        let Some(grant) = owner_development_grant() else {
            if let Some(cancel) = &self.studio.cancel {
                cancel.store(true, Ordering::Release);
            }
            let Ok(plan) = Plan::shared() else {
                ui.label(tr("Invalid module plan", "Помилка плану модулів"));
                return;
            };
            egui::ScrollArea::vertical().id_salt("public-modules").show(ui,|ui|{
                ui.horizontal_wrapped(|ui|{
                    ui.colored_label(accent,egui::RichText::new(format!("{} {}  ·  {} Python",plan.modules().len(),tr("modules","модулів"),plan.mapped_count())).strong());
                    ui.weak(tr("Architecture plan · read only","Архітектурний план · лише перегляд"));
                });
                ui.add_space(8.);
                egui::Frame::group(ui.style()).show(ui,|ui|{
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui|{
                        ui.strong(tr("OWNER · Agent changes to IDE source locked","OWNER · керування кодом IDE через агента заблоковано"));
                        let chain=ui.button(tr("Open blockchain","Відкрити блокчейн"));
                        #[cfg(test)]
                        ctx.data_mut(|d|d.insert_temp(egui::Id::new("owner-chain-link"),chain.rect));
                        if chain.clicked(){self.chain.open=true;}
                    });
                    ui.weak(tr("Native OWNER verification is unavailable. Connecting to a node does not grant access.","Нативна перевірка OWNER поки недоступна. Підключення до вузла не надає прав власника."));
                });
                ui.add_space(12.);
                self.studio.catalog(ui,uk,plan,false);
            });
            return;
        };
        if grant.current() {
            self.studio.session = Some(grant.clone());
            self.owner_workbench(ctx, ui, uk, &grant);
        }
    }

    fn owner_workbench(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        uk: bool,
        _grant: &OwnerDevelopmentGrant,
    ) {
        let tr = |en: &'static str, ua: &'static str| if uk { ua } else { en };
        let busy = self.pending.is_some() || self.discard.is_some();
        let tool = &mut self.studio;
        if tool.root.is_empty() {
            if let Some(home) = std::env::home_dir() {
                tool.root = home.join("BlackChpokIDE-Dev").display().to_string();
            }
        }
        let shortcut = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S));

        let mut command = None;
        egui::ScrollArea::both().id_salt("M29.owner.workbench").show(ui,|ui|{
            ui.strong(tr("Shared capabilities · development copy","Спільні функції · копія для розробки"));
            ui.weak(tr("Plan references are not runtime availability. Saving changes only the detached checkout.","План не підтверджує готовність функцій. Запис лише в окрему копію."));
            let Ok(plan)=Plan::shared()else{ui.label(tr("Invalid module plan","Помилка плану модулів"));return;};
            let dirty=tool.dirty()||tool.request.is_some()||tool.proposal.is_some();
            ui.horizontal_wrapped(|ui|{
                ui.add_enabled(!busy&&!dirty,egui::TextEdit::singleline(&mut tool.root).desired_width(410.));
                if ui.add_enabled(!busy&&!dirty,egui::Button::new(tr("Connect worktree","Відкрити робочу копію"))).clicked(){command=Some(Command::Connect);}
                ui.label(format!("{} {} · {} Python",plan.modules().len(),tr("modules","модулів"),plan.mapped_count()));
            });
            if let Some(tree)=&tool.tree{
                ui.monospace(format!("{} · {}",tree.ws.root.display(),tree.revision));
            }
            if tool.failed{ui.colored_label(ui.visuals().warn_fg_color,tr("Operation refused. Check the detached checkout, revision and file.","Операцію відхилено. Перевірте робочу копію, ревізію та файл."));}
            if tool.notice{ui.label(tr("Saved with backup in the development copy","Записано з резервною копією в робочій копії"));}
            ui.separator();
            if let Some(path)=tool.catalog(ui,uk,plan,!busy&&!dirty&&tool.tree.is_some()) {command=Some(Command::Open(path));}
            ui.separator();
            let Some(tab)=&mut tool.tab else{return};
            ui.strong(tab.buffer.path.display().to_string());
            let editing=!busy&&tool.request.is_none()&&tool.proposal.is_none();
            egui::ScrollArea::vertical().id_salt("development-editor").max_height(245.).show(ui,|ui|{
                tab.edit_ui(ui,!editing,self.editor);
            });
            if let Some(old)=&tool.request{
                if !self.local.owner_busy(){
                    tool.proposal=self.local.take_owner_reply(_grant)
                        .and_then(|answer|Studio::model_proposal(tab,old,&answer).ok());
                    tool.failed=tool.proposal.is_none();
                    tool.request=None;
                }else{
                    ui.spinner();
                    if ui.button(tr("Stop and unload","Зупинити й вивантажити")).clicked(){self.local.stop();}
                }
            }
            if tool.proposal.is_none()&&tool.request.is_none(){
                ui.label(tr("Select a unique Rust fragment in the editor. Module IDs, capability hints, selection and instruction go to the local model.","Виділіть унікальний фрагмент Rust. Локальна модель отримає ідентифікатори модуля й функцій, виділення та інструкцію."));
                ui.add(egui::TextEdit::singleline(&mut tool.goal).char_limit(1024).desired_width(560.).hint_text(tr("Requested change","Бажана зміна")));
                ui.horizontal_wrapped(|ui|{
                    let state=egui::TextEdit::load_state(ctx,tab.editor_id());
                    let selected=state.and_then(|s|s.cursor.char_range()).filter(|r|!r.is_empty()).map(|r|r.as_sorted_char_range());
                    let ready=editing&&self.local.ready&&self.local.waiting.is_none()&&!tool.goal.trim().is_empty();
                    if ui.add_enabled(ready&&selected.as_ref().is_some_and(|r|r.len()<=4096),egui::Button::new(tr("Ask local model","Запитати локальну модель"))).clicked(){
                        let r=selected.unwrap();
                        command=Some(Command::Ask(tab.draft.chars().skip(r.start).take(r.len()).collect()));
                    }
                    if !self.local.ready{ui.weak(tr("Load a model in Model first","Спочатку завантажте модель у меню Модель"));}
                    if ui.add_enabled(editing&&dirty,egui::Button::new(tr("Save development file","Зберегти у копії"))).clicked() || (editing&&dirty&&shortcut){command=Some(Command::Save);}
                    if ui.add_enabled(editing&&dirty,egui::Button::new(tr("Undo","Скасувати"))).clicked(){tab.history(ctx,false);}
                });
            }
            if let Some(proposed)=&tool.proposal{
                let (line,removed,added)=changed_range(&tab.draft,proposed);
                ui.label(format!("BlackChpok Exact Edit · {line}   −{}  +{}",removed.len(),added.len()));
                egui::ScrollArea::both().id_salt("proposal").max_height(200.).show(ui,|ui|{
                    for (prefix,color,rows) in [("−",egui::Color32::from_rgb(232,94,104),removed),("+",egui::Color32::from_rgb(64,190,133),added)]{
                        for row in rows{ui.colored_label(color,egui::RichText::new(format!("{prefix} {}",row.trim_end_matches(['\r','\n']))).monospace());}
                    }
                });
                ui.horizontal_wrapped(|ui|{
                    if ui.add_enabled(!busy,egui::Button::new(tr("Accept into draft","Прийняти в чернетку"))).clicked(){tab.draft=tool.proposal.take().unwrap();}
                    if ui.add_enabled(!busy,egui::Button::new(tr("Reject","Відхилити"))).clicked(){tool.proposal=None;}
                });
            }
            let candidate=tool.proposal.as_ref().unwrap_or(&tab.draft);
            if ui.add_enabled(!busy&&tool.request.is_none(),egui::Button::new(tr("BlackChpok Verification · isolated metadata check","BlackChpok Verification · ізольована перевірка метаданих"))).clicked(){
                command=Some(Command::Check(candidate.clone()));
            }
            if let Some(cancel)=&tool.cancel{if ui.button(tr("Cancel check","Скасувати перевірку")).clicked(){cancel.store(true,Ordering::Release);}}
            if let Some(receipt)=&tool.receipt{
                match receipt{
                    Ok(r) if r.sha256==blackchpok_point_edit::blackchpok_verification_compiler::sha256(candidate.as_bytes())=>{ui.monospace(format!("BlackChpok Verification · {:?}  {}",r.state,r.codes.join(" ")));},
                    Ok(_)=>{ui.weak(tr("Source changed · recheck","Код змінився · потрібна перевірка"));},
                    Err(e)=>{ui.label(format!("BlackChpok Verification · {e:?}"));},
                }
            }
        });
        let grant = _grant.clone();
        if !grant.current() {
            return;
        }
        match command {
            Some(Command::Connect) => {
                let path = PathBuf::from(&tool.root);
                self.start(ctx, move |ws| {
                    check_session(&grant)?;
                    let tree = Tree::connect(&ws.root, &path);
                    Ok(Reply::Development(grant, tree.map(ResultMsg::Connected)))
                });
            }
            Some(Command::Open(path)) => {
                let tree = tool.tree.clone().unwrap();
                self.start(ctx, move |_| {
                    check_session(&grant)?;
                    let buffer = tree.open(Path::new(&path));
                    Ok(Reply::Development(grant, buffer.map(ResultMsg::Opened)))
                });
            }
            Some(Command::Save) => {
                let tree = tool.tree.clone().unwrap();
                let tab = tool.tab.as_ref().unwrap();
                let (base, draft) = (tab.buffer.clone(), tab.draft.clone());
                self.start(ctx, move |_| {
                    let saved = tree.write(&base, draft, || check_session(&grant));
                    Ok(Reply::Development(grant, saved.map(ResultMsg::Written)))
                });
            }
            Some(Command::Ask(old)) => {
                let tab = tool.tab.as_ref().unwrap();
                if blackchpok_exact_edit::blackchpok_exact_changes(tab.draft.as_bytes(), &old, "", false).is_err() {
                    tool.failed = true;
                    return;
                }
                let Ok(plan) = Plan::shared() else {
                    tool.failed = true;
                    return;
                };
                let hints = plan
                    .modules()
                    .iter()
                    .filter(|m| m.paths.iter().any(|p| tab.buffer.path.ends_with(p)))
                    .map(|m| format!("{}: {}", m.id, m.capabilities.join(", ")))
                    .collect::<Vec<_>>()
                    .join("; ");
                let text=format!("Module plan (hints only): {hints}. Reuse existing functions. Do not duplicate tools or assume planned APIs exist. Edit the selected Rust fragment. Return only its replacement in one fenced rust block. No file operations. Request: {}\nFragment:\n{}",tool.goal,old);
                if !self.local.ask_owner(&grant, &text, uk) {
                    tool.failed = true;
                    return;
                }
                tool.request = Some(old);
                tool.failed = false;
                tool.receipt = None;
            }
            Some(Command::Check(source)) => {
                let cancel = Arc::new(AtomicBool::new(false));
                tool.cancel = Some(cancel.clone());
                tool.receipt = None;
                self.start(ctx, move |_| {
                    check_session(&grant)?;
                    let result = (|| {
                        Compiler::configured_image()?;
                        let profile = std::env::home_dir()
                            .ok_or(CheckError::Approval)?
                            .join(".blackchpok-dev-guardian");
                        if !profile.exists() {
                            fs::create_dir(&profile).map_err(|_| CheckError::Approval)?;
                        }
                        if linked(
                            &fs::symlink_metadata(&profile).map_err(|_| CheckError::Approval)?,
                        ) {
                            return Err(CheckError::Approval);
                        }
                        let mut compiler = Compiler::from_env(&profile)?;
                        compiler.check(&source, &|| {
                            cancel.load(Ordering::Acquire) || !grant.current()
                        })
                    })();
                    Ok(Reply::Development(grant, Ok(ResultMsg::Checked(result))))
                });
            }
            None => (),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_finds_canonical_owner_without_stale_selection() {
        let plan = Plan::shared().unwrap();
        let mut studio = Studio::default();
        for query in ["M29", "rust/native_menu/src/studio.rs"] {
            studio.filter = query.into();
            studio.update_matches(plan);
            assert_eq!(plan.modules()[studio.selected].id, "M29");
        }
        studio.filter = "NO MATCH 100000".into();
        studio.update_matches(plan);
        assert!(studio.hits.is_empty());
        studio.filter.clear();
        studio.update_matches(plan);
        assert_eq!(studio.hits.len(), plan.modules().len());
    }
    #[test]
    fn public_catalog_navigates_without_development_rights() {
        assert!(owner_development_grant().is_none());
        for (width, uk) in [(440., true), (1480., false)] {
            let mut tool = Studio::default();
            let ctx = egui::Context::default();
            let plan = Plan::shared().unwrap();
            let mut frame = |events| {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 840.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            assert!(tool.catalog(ui, uk, plan, false).is_none());
                        });
                    },
                );
            };
            for _ in 0..3 {
                frame(vec![]);
            }
            let rect = ctx.data(|d| {
                d.get_temp::<egui::Rect>(egui::Id::new(("catalog-item", 1usize)))
                    .unwrap()
            });
            assert!(rect.right() <= width);
            let pos = rect.center();
            for pressed in [true, false] {
                frame(vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ]);
            }
            assert_eq!(tool.selected, 1);
            assert!(tool.tree.is_none() && tool.tab.is_none() && tool.request.is_none());
        }
    }
    #[test]
    #[ignore = "requires a linked detached IDE checkout"]
    fn linked_workspace_stays_locked() {
        let repo = PathBuf::from(std::env::var_os("BC_TEST_REPO").unwrap());
        let dev = PathBuf::from(std::env::var_os("BC_TEST_DEV").unwrap());
        let tree = Tree::connect(&repo, &dev).unwrap();
        let buf = tree
            .open(Path::new("rust/native_menu/src/workspace.rs"))
            .unwrap();
        let ctx = egui::Context::default();
        let mut app = NativeApp::new(
            Workspace::new(&repo).unwrap(),
            &ctx,
            false,
            Arc::new(AtomicBool::new(false)),
        );
        app.studio.open = true;
        app.studio.tree = Some(tree);
        app.studio.tab = Some(Tab::new(buf));
        for width in [3440., 1366.] {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 850.),
                    )),
                    ..Default::default()
                },
                |ctx| app.draw(ctx),
            );
            assert!(!out.shapes.is_empty());
            assert!(ctx
                .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("owner-chain-link")))
                .is_some());
            assert!(app.studio.root.is_empty());
            assert!(app.studio.open && !app.studio.dirty());
        }
    }
    fn fixture() -> (tempfile::TempDir, Tree) {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        let root = temp.path().join("dev");
        let admin = repo.join(".git/worktrees/dev");
        fs::create_dir_all(&admin).unwrap();
        fs::create_dir_all(root.join("rust")).unwrap();
        fs::write(root.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
        fs::write(admin.join("HEAD"), "a".repeat(40)).unwrap();
        fs::write(admin.join("commondir"), "../..").unwrap();
        fs::write(
            admin.join("gitdir"),
            root.join(".git").display().to_string(),
        )
        .unwrap();
        let tree = Tree::connect(&repo.canonicalize().unwrap(), &root).unwrap();
        (temp, tree)
    }
    #[test]
    fn detached_edit_rechecks_preimage_and_revision() {
        let (_tmp, tree) = fixture();
        let path = Path::new("rust/blackchpok_context_policy.rs");
        let source = tree.ws.root.join(path);
        fs::write(&source, "fn a() -> u8 { 1 }\n").unwrap();
        let tab = Tab::new(tree.open(path).unwrap());
        assert!(tree.open(Path::new("rust/not_registered.rs")).is_err());
        let proposal = Studio::proposal_for(&tab, "{ 1 }", "{ 2 }").unwrap();
        assert_eq!(proposal, "fn a() -> u8 { 2 }\n");
        assert_eq!(fs::read_to_string(&source).unwrap(), tab.draft);
        let saved = tree.write(&tab.buffer, proposal, || Ok(())).unwrap();
        assert!(saved.backup.is_some());
        assert!(tree.write(&tab.buffer, "old".into(), || Ok(())).is_err());
        fs::write(tree.repo.join(".git/worktrees/dev/HEAD"), "b".repeat(40)).unwrap();
        assert!(tree
            .write(&saved.buffer, "stale".into(), || Ok(()))
            .is_err());
        assert_eq!(fs::read_to_string(&source).unwrap(), saved.buffer.text);
        assert!(Tree::connect(&tree.repo, &tree.repo).is_err());
        fs::write(
            tree.repo.join(".git/worktrees/dev/HEAD"),
            "ref: refs/heads/STABLE",
        )
        .unwrap();
        assert!(Tree::connect(&tree.repo, &tree.ws.root).is_err());
    }
    #[test]
    fn revocation_after_staging_preserves_source() {
        let (_tmp, tree) = fixture();
        let path = Path::new("rust/blackchpok_context_policy.rs");
        let source = tree.ws.root.join(path);
        fs::write(&source, "fn answer(){1}").unwrap();
        let buf = tree.open(path).unwrap();
        let checks = std::cell::Cell::new(0);
        let refused = tree.write(&buf, "fn answer(){2}".into(), || {
            checks.set(checks.get() + 1);
            if checks.get() == 3 {
                Err(io::ErrorKind::PermissionDenied.into())
            } else {
                Ok(())
            }
        });
        assert_eq!(checks.get(), 3);
        assert!(matches!(refused,Err(e) if e.kind()==io::ErrorKind::PermissionDenied));
        assert_eq!(fs::read_to_string(source).unwrap(), buf.text);
    }
    #[test]
    fn only_complete_single_rust_replacements_reach_preview() {
        let (_tmp, tree) = fixture();
        let path = Path::new("rust/blackchpok_context_policy.rs");
        fs::write(tree.ws.root.join(path), "fn answer(){1}").unwrap();
        let tab = Tab::new(tree.open(path).unwrap());
        let preview = |s| Studio::model_proposal(&tab, "{1}", s);
        assert_eq!(preview("```rust\n{2}\n```").unwrap(), "fn answer(){2}");
        for bad in [
            "{2}",
            "```rust\n{2}",
            "```sh\n{2}\n```",
            "```rust\n{2}\n```\ntext",
            "```rust\n{2}\n```\n```rs\n{3}\n```",
        ] {
            assert!(preview(bad).is_err());
        }
        assert_eq!(tab.draft, "fn answer(){1}");
    }
    #[test]
    fn ambiguous_edit_stays_inert() {
        let (_tmp, tree) = fixture();
        let path = Path::new("rust/blackchpok_context_policy.rs");
        fs::write(tree.ws.root.join(path), "let a=1; let b=1;").unwrap();
        let tab = Tab::new(tree.open(path).unwrap());
        assert!(Studio::proposal_for(&tab, "=1", "=2").is_err());
    }
}
