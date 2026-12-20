//! M29 owner workbench. Only detached development drafts, no running-install writes.
use super::*;
use blackchpok_point_edit::{
    native_migration_compiler::{Compiler, Error as CheckError, Receipt},
    native_module_migration::Plan,
};
use std::sync::{atomic::AtomicBool, Arc};

#[derive(Clone)]
pub(super) struct Tree {
    ws: Workspace,
    revision: String,
    repo: PathBuf,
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
    fn write(&self, base: &Buffer, draft: String) -> io::Result<Saved> {
        if self.open(&base.path)?.raw != base.raw {
            return Err(invalid("Source changed"));
        }
        self.ws.save(base, draft)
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
    root: String,
    tree: Option<Tree>,
    filter: String,
    selected: usize,
    tab: Option<Tab>,
    goal: String,
    request: Option<(usize, String, String)>,
    proposal: Option<String>,
    receipt: Option<Result<Receipt, CheckError>>,
    cancel: Option<Arc<AtomicBool>>,
    failed: bool,
    notice: bool,
}
impl Studio {
    pub fn dirty(&self) -> bool {
        self.tab.as_ref().is_some_and(Tab::dirty)
    }
    pub fn receive(&mut self, result: io::Result<ResultMsg>) {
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
    pub(super) fn development(&mut self, ctx: &egui::Context, uk: bool) {
        let tr = |en: &'static str, ua: &'static str| if uk { ua } else { en };
        let busy = self.pending.is_some() || self.discard.is_some();
        let tool = &mut self.studio;
        if tool.root.is_empty() {
            if let Some(home) = std::env::home_dir() {
                tool.root = home.join("BlackChpokIDE-Dev").display().to_string();
            }
        }
        let shortcut = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S));
        let mut visible = true;
        let mut command = None;
        egui::Window::new(tr("Develop IDE","Розробка IDE")).id(egui::Id::new("M29.owner.workbench"))
            .default_width(990.).default_height(740.).resizable(true).open(&mut visible).vscroll(true).show(ctx,|ui|{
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
            ui.horizontal_top(|ui|{
                ui.vertical(|ui|{
                    ui.set_width(260.);
                    ui.add(egui::TextEdit::singleline(&mut tool.filter).desired_width(246.).hint_text(tr("Module, capability, source…","Модуль, функція, файл…")));
                    let query=tool.filter.trim().to_lowercase();
                    egui::ScrollArea::vertical().id_salt("module-list").max_height(180.).show(ui,|ui|{
                        for (i,m) in plan.modules().iter().enumerate(){
                            if !query.is_empty()&&!m.id.to_lowercase().contains(&query)&&!m.label.to_lowercase().contains(&query)
                                &&!m.capabilities.iter().chain(&m.paths).any(|v|v.to_lowercase().contains(&query))
                                &&!plan.mapped(&m.id).any(|r|r.source_path.to_lowercase().contains(&query)){continue;}
                            let label=format!("{}  {}",m.id,m.label);
                            if ui.add(egui::Button::selectable(tool.selected==i,&label).truncate()).on_hover_text(&label).clicked(){tool.selected=i;}
                        }
                    });
                });
                ui.separator();
                ui.vertical(|ui|{
                    let m=&plan.modules()[tool.selected];
                    ui.strong(format!("{} · {}",m.id,m.label));
                    ui.monospace(m.capabilities.join("  "));
                    ui.label(format!("{} · {}",tr("Depends on","Залежить від"),m.depends.join(" ")));
                    ui.label(format!("{} · {}",tr("Affected modules in plan","Залежні модулі за планом"),m.consumers.join(" ")));
                    egui::ScrollArea::vertical().id_salt(("sources",&m.id)).max_height(97.).show(ui,|ui|{
                        for path in &m.paths{
                            if ui.add_enabled(!busy&&!dirty&&tool.tree.is_some(),egui::Button::new(path)).clicked(){command=Some(Command::Open(path.clone()));}
                        }
                    });
                    ui.collapsing(format!("Python → Rust · {}",plan.mapped(&m.id).count()),|ui|{
                        egui::ScrollArea::vertical().max_height(135.).show(ui,|ui|{
                            for row in plan.mapped(&m.id){ui.label(format!("{} → {}",row.source_path,row.candidate_capabilities.join(", ")));}
                        });
                    });
                });
            });
            ui.separator();
            let Some(tab)=&mut tool.tab else{return};
            ui.strong(tab.buffer.path.display().to_string());
            let editing=!busy&&tool.request.is_none()&&tool.proposal.is_none();
            egui::ScrollArea::vertical().id_salt("development-editor").max_height(245.).show(ui,|ui|{
                tab.edit_ui(ui,!editing,self.editor);
            });
            if let Some((id,question,old))=&tool.request{
                if self.local.waiting!=Some(*id){
                    let answer=self.local.cards.get(id).and_then(|v|v.get(0..2))
                        .filter(|pair|pair[0].blocks.first().is_some_and(|b|b.body==*question)&&pair[1].role==2)
                        .and_then(|pair|{
                            let mut parts=pair[1].blocks.iter().filter(|b|b.code);
                            let body=&parts.next()?.body;
                            parts.next().is_none().then_some(body)
                        });
                    if let Some(answer)=answer{
                        let replacement=if old.ends_with('\n'){answer.as_str()}else{answer.trim_end_matches(['\r','\n'])};
                        tool.proposal=Studio::proposal_for(tab,old,replacement).ok();
                    }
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
                ui.label(format!("Point Edit · {line}   −{}  +{}",removed.len(),added.len()));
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
            if ui.add_enabled(!busy&&tool.request.is_none(),egui::Button::new(tr("Guardian · isolated metadata check","Guardian · ізольована перевірка метаданих"))).clicked(){
                command=Some(Command::Check(candidate.clone()));
            }
            if let Some(cancel)=&tool.cancel{if ui.button(tr("Cancel check","Скасувати перевірку")).clicked(){cancel.store(true,Ordering::Release);}}
            if let Some(receipt)=&tool.receipt{
                match receipt{
                    Ok(r) if r.sha256==blackchpok_point_edit::native_migration_compiler::sha256(candidate.as_bytes())=>{ui.monospace(format!("Guardian · {:?}  {}",r.state,r.codes.join(" ")));},
                    Ok(_)=>{ui.weak(tr("Source changed · recheck","Код змінився · потрібна перевірка"));},
                    Err(e)=>{ui.label(format!("Guardian · {e:?}"));},
                }
            }
        });
        tool.open = visible;
        match command {
            Some(Command::Connect) => {
                let path = PathBuf::from(&tool.root);
                self.start(ctx, move |ws| {
                    Ok(Reply::Development(
                        Tree::connect(&ws.root, &path).map(ResultMsg::Connected),
                    ))
                });
            }
            Some(Command::Open(path)) => {
                let tree = tool.tree.clone().unwrap();
                self.start(ctx, move |_| {
                    Ok(Reply::Development(
                        tree.open(Path::new(&path)).map(ResultMsg::Opened),
                    ))
                });
            }
            Some(Command::Save) => {
                let tree = tool.tree.clone().unwrap();
                let tab = tool.tab.as_ref().unwrap();
                let (base, draft) = (tab.buffer.clone(), tab.draft.clone());
                self.start(ctx, move |_| {
                    Ok(Reply::Development(
                        tree.write(&base, draft).map(ResultMsg::Written),
                    ))
                });
            }
            Some(Command::Ask(old)) => {
                let tab = tool.tab.as_ref().unwrap();
                if point_edit::exact_changes(tab.draft.as_bytes(), &old, "", false).is_err() {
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
                let id = self.messages.len();
                self.messages.push(text.clone());
                self.current_message = id;
                self.agent = true;
                self.archive_view = false;
                self.local.send(id, &text, uk);
                tool.request = Some((id, text, old));
                tool.failed = false;
                tool.receipt = None;
            }
            Some(Command::Check(source)) => {
                let cancel = Arc::new(AtomicBool::new(false));
                tool.cancel = Some(cancel.clone());
                tool.receipt = None;
                self.start(ctx, move |_| {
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
                        compiler.check(&source, &|| cancel.load(Ordering::Acquire))
                    })();
                    Ok(Reply::Development(Ok(ResultMsg::Checked(result))))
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
    #[ignore = "requires a linked detached IDE checkout"]
    fn linked_workspace_render() {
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
        let path = Path::new("rust/context_policy.rs");
        let source = tree.ws.root.join(path);
        fs::write(&source, "fn a() -> u8 { 1 }\n").unwrap();
        let tab = Tab::new(tree.open(path).unwrap());
        assert!(tree.open(Path::new("rust/not_registered.rs")).is_err());
        let proposal = Studio::proposal_for(&tab, "{ 1 }", "{ 2 }").unwrap();
        assert_eq!(proposal, "fn a() -> u8 { 2 }\n");
        assert_eq!(fs::read_to_string(&source).unwrap(), tab.draft);
        let saved = tree.write(&tab.buffer, proposal).unwrap();
        assert!(saved.backup.is_some());
        assert!(tree.write(&tab.buffer, "old".into()).is_err());
        fs::write(tree.repo.join(".git/worktrees/dev/HEAD"), "b".repeat(40)).unwrap();
        assert!(tree.write(&saved.buffer, "stale".into()).is_err());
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
    fn ambiguous_edit_stays_inert() {
        let (_tmp, tree) = fixture();
        let path = Path::new("rust/context_policy.rs");
        fs::write(tree.ws.root.join(path), "let a=1; let b=1;").unwrap();
        let tab = Tab::new(tree.open(path).unwrap());
        assert!(Studio::proposal_for(&tab, "=1", "=2").is_err());
    }
}
