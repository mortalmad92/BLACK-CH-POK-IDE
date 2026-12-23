//! Native CHPOK account entry and truthful local node indicator.
use blackchpok_point_edit::native_chain::{self as chain,Health,Mode,Error};
use chain::blackchpok_recovery_phrase::{self as recovery,BlackchpokRecoveryRole,BlackchpokRecoveryError};
use eframe::egui;
#[path="blackchpok_dht.rs"]
mod blackchpok_dht;
use blackchpok_dht::BlackchpokReport;
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

struct BlackchpokLookup{
    deadline:Instant,
    cancel:Arc<AtomicBool>,
    rx:Receiver<Option<BlackchpokReport>>,
}
impl Drop for BlackchpokLookup{
    fn drop(&mut self){self.cancel.store(true,Ordering::Release);}
}
#[derive(Clone,Copy)]
enum BlackchpokDiscovery{Idle,Checking,Timeout,Failed,Report(BlackchpokReport,Instant)}
impl BlackchpokDiscovery{
    fn blackchpok_label(self,uk:bool)->(String,egui::Color32){
        self.blackchpok_label_at(uk,Instant::now())
    }
    fn blackchpok_label_at(self,uk:bool,now:Instant)->(String,egui::Color32){
        use egui::Color32;
        let tr=|en:&'static str,ua:&'static str|if uk{ua}else{en};
        let amber=Color32::from_rgb(219,161,57);
        match self{
            Self::Checking=>(tr("Checking…","Перевірка…").into(),amber),
            Self::Timeout=>(tr("Timed out","Час вичерпано").into(),amber),
            Self::Failed=>(tr("Unavailable","Недоступно").into(),amber),
            Self::Report(_,at) if !now.checked_duration_since(at).is_some_and(|age|age<Duration::from_secs(300))=>(tr("Stale","Застаріло").into(),Color32::GRAY),
            Self::Report(r,_) if r.replies==0=>(tr("No replies","Без відповіді").into(),amber),
            Self::Report(r,_) =>(format!("{}/{}",r.replies,r.sent),Color32::from_rgb(63,177,112)),
            Self::Idle=>(tr("Not checked","Без перевірки").into(),Color32::GRAY),
        }
    }
}
use std::{sync::mpsc::{self,Receiver,TryRecvError},time::{Duration,Instant}};
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
enum BlackchpokStartError{History,Wallet,Installation,Occupied,Stopped}
impl BlackchpokStartError{
    fn blackchpok_text(self,uk:bool)->&'static str{
        match (self,uk){
            (Self::History,true)=>"Немає доступу до оригіналу chpok_ledger.json. Потрібне відновлення історії.",
            (Self::History,false)=>"Original chpok_ledger.json unavailable. Restore the existing history.",
            (Self::Wallet,true)=>"Наявний гаманець недоступний. Новий не створюється.",
            (Self::Wallet,false)=>"Existing wallet unavailable. No replacement will be created.",
            (Self::Installation,true)=>"Перевірте інсталяцію сервісу та середовище .venv.",
            (Self::Installation,false)=>"Check service installation and .venv.",
            (Self::Occupied,true)=>"Порт зайнятий. Оновіть стан вузла.",
            (Self::Occupied,false)=>"Port occupied. Refresh node health.",
            (Self::Stopped,true)=>"Сервіс зупинено. Перевірте аудит і доступ до сховища.",
            (Self::Stopped,false)=>"Service stopped. Check audit and storage access.",
        }
    }
}
fn blackchpok_existing_chain(directory:&std::path::Path)->Result<(),BlackchpokStartError>{
    use chain::BlackchpokChainEvidenceError as E;
    chain::blackchpok_existing_chain_evidence(directory).map_err(|error|match error{
        E::History=>BlackchpokStartError::History,E::Wallet=>BlackchpokStartError::Wallet,
    })
}
fn blackchpok_local_files()->Result<(),BlackchpokStartError>{
    let directory=chain::blackchpok_chain_directory().ok_or(BlackchpokStartError::History)?;
    blackchpok_existing_chain(&directory)
}

// Parent stdin is the service lease. Never signal a foreign process, even
// if a different server binds the port after an unexpected exit.
struct BlackchpokLease(Option<std::process::Child>);
impl Drop for BlackchpokLease{
    fn drop(&mut self){
        if let Some(mut child)=self.0.take(){
            drop(child.stdin.take());
            let _=std::thread::Builder::new().name("blackchpok-chain-drain".into()).spawn(move||{let _=child.wait();});
        }
    }
}
fn blackchpok_start_service()->Result<BlackchpokLease,BlackchpokStartError>{
    use std::{path::Path,process::{Command,Stdio}};
    use BlackchpokStartError::*;
    blackchpok_local_files()?;
    let root=Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().map_err(|_|Installation)?;
    let executable=std::env::current_exe().and_then(|p|p.canonicalize()).map_err(|_|Installation)?;
    if !blackchpok_point_edit::blackchpok_process::blackchpok_release_executable_matches(&root,&executable){
        return Err(Installation);
    }
    for (file,pinned) in [
        ("main.py",include_bytes!("../../../main.py").as_slice()),
        ("blackchpok_ide/chain_server.py",include_bytes!("../../../blackchpok_ide/chain_server.py").as_slice()),
        ("blackchpok_ide/chain_supervisor.py",include_bytes!("../../../blackchpok_ide/chain_supervisor.py").as_slice()),
    ]{
        let path=root.join(file);
        if path.canonicalize().map_err(|_|Installation)?!=path||std::fs::metadata(&path).map_err(|_|Installation)?.len()!=pinned.len() as u64
            ||std::fs::read(path).map_err(|_|Installation)?!=pinned{return Err(Installation);}
    }
    let python=root.join(if cfg!(windows){".venv/Scripts/python.exe"}else{".venv/bin/python"});
    if !python.is_file(){return Err(Installation);}
    if std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST,chain::PORT)).is_err(){return Err(Occupied);}
    let mut command=Command::new(&python);
    command.current_dir(python.parent().ok_or(Installation)?).arg("-I").arg(root.join("main.py"))
        .args(["--chain-service","serve","--port",&chain::PORT.to_string(),"--authenticated"])
        .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]{use std::os::windows::process::CommandExt;command.creation_flags(0x08000000);}
    command.spawn().map(|child|BlackchpokLease(Some(child))).map_err(|_|Installation)
}
// Automatically verify our own service, not an arbitrary discovered listener.
fn blackchpok_should_verify_service(owned:bool, requested:bool, supported:bool)->bool{
    supported && (owned || requested)
}
#[derive(Clone,Copy,PartialEq,Eq)]
enum Job{Probe(bool),Open,Launch}
enum Reply{Health(Result<Health,Error>,Option<BlackchpokStartError>),Launched(Result<BlackchpokLease,BlackchpokStartError>),Opened(Result<(),Error>)}
fn blackchpok_vault_label(status:Option<chain::BlackchpokVaultStatus>,uk:bool)->&'static str{
    use chain::BlackchpokVaultStatus as S;
    match (status,uk){
        (Some(S::Located),true)=>"Сховище знайдено · синхронізацію не підтверджено",
        (Some(S::Located),false)=>"Vault located · sync not verified",
        (Some(S::InitializationRequired),true)=>"Каталог сховища ще не створено",
        (Some(S::InitializationRequired),false)=>"Vault folder not initialized",
        (Some(S::Unavailable),true)=>"Сховище недоступне",
        (Some(S::Unavailable),false)=>"Vault unavailable",
        (Some(S::Ambiguous),true)=>"Кілька можливих сховищ · потрібне уточнення",
        (Some(S::Ambiguous),false)=>"Multiple possible vaults · selection required",
        (Some(S::InvalidConfiguration),true)=>"Налаштоване сховище недоступне або некоректне",
        (Some(S::InvalidConfiguration),false)=>"Configured vault unavailable or invalid",
        (Some(S::InspectionIncomplete),true)=>"Перевірку сховища не завершено",
        (Some(S::InspectionIncomplete),false)=>"Vault inspection incomplete",
        (Some(S::PinnedCopiesMatch),true)=>"Зашифровані копії збігаються · автентифікацію не підтверджено",
        (Some(S::PinnedCopiesMatch),false)=>"Pinned ciphertext copies match · unlock not verified",
        (Some(S::PinnedCopiesMissing),true)=>"Відсутні зашифровані копії · потрібне відновлення",
        (Some(S::PinnedCopiesMissing),false)=>"Pinned encrypted copies missing · recovery required",
        (Some(S::PinnedCopiesConflict),true)=>"Конфлікт зашифрованих копій · змін не внесено",
        (Some(S::PinnedCopiesConflict),false)=>"Encrypted copies conflict · no changes made",
        (Some(S::NativeCheckpointUnavailable),true)=>"Нативна контрольна точка не підтверджена",
        (Some(S::NativeCheckpointUnavailable),false)=>"Native checkpoint not verified",
        (None,true)=>"Стан сховища не підтверджено",
        (None,false)=>"Vault status not verified",
    }
}
fn blackchpok_fresh_vault(value:Option<(chain::BlackchpokVaultStatus,Instant)>,now:Instant)->Option<chain::BlackchpokVaultStatus>{
    value.filter(|(_,at)|now.checked_duration_since(*at).is_some_and(|age|age<Duration::from_secs(35))).map(|(status,_)|status)
}
pub(super) struct Panel{
    lease:Option<BlackchpokLease>,launch_error:Option<BlackchpokStartError>,
    lookup:Option<BlackchpokLookup>,discovery:BlackchpokDiscovery,
    pub open:bool,authenticated:bool,last:Option<(Result<Health,Error>,Instant)>,
    next:Instant,worker:Option<(Job,Receiver<Reply>)>,opened:Option<Result<(),Error>>,
    vault_worker:Option<(Receiver<chain::BlackchpokVaultStatus>,Instant,bool)>,
    vault_result:Option<(chain::BlackchpokVaultStatus,Instant)>,vault_next:Instant,
    auto_launch_attempted:bool,
    recovery_role:BlackchpokRecoveryRole,
    recovery_path:String,
    recovery_worker:Option<(Receiver<Result<(),BlackchpokRecoveryError>>,bool)>,
    recovery_result:Option<Result<(),BlackchpokRecoveryError>>,
}
impl Default for Panel{
    fn default()->Self{Self{lease:None,launch_error:None,lookup:None,discovery:BlackchpokDiscovery::Idle,open:false,authenticated:false,last:None,next:Instant::now(),worker:None,opened:None,
        vault_worker:None,vault_result:None,vault_next:Instant::now(),auto_launch_attempted:false,
        recovery_role:BlackchpokRecoveryRole::History,recovery_path:String::new(),recovery_worker:None,recovery_result:None}}
}
impl Panel{
    fn blackchpok_lookup(&mut self,ctx:&egui::Context){
        if self.lookup.is_some(){return;}
        let deadline=Instant::now()+Duration::from_secs(7);
        let cancel=Arc::new(AtomicBool::new(false));
        let stopped=cancel.clone();let (tx,rx)=mpsc::channel();let gui=ctx.clone();
        if std::thread::Builder::new().name("blackchpok-dht".into()).spawn(move||{
            let result=blackchpok_dht::blackchpok_check(deadline,&stopped);
            let _=tx.send(result);gui.request_repaint();
        }).is_err(){self.discovery=BlackchpokDiscovery::Failed;return;}
        self.discovery=BlackchpokDiscovery::Checking;
        self.lookup=Some(BlackchpokLookup{deadline,cancel,rx});
        ctx.request_repaint_after(Duration::from_secs(7));
    }
    fn blackchpok_poll_lookup(&mut self){
        let Some(task)=self.lookup.as_ref() else{return};
        if !self.open&&!task.cancel.swap(true,Ordering::AcqRel){self.discovery=BlackchpokDiscovery::Idle;}
        if Instant::now()>=task.deadline&&!task.cancel.swap(true,Ordering::AcqRel){
            self.discovery=BlackchpokDiscovery::Timeout;
        }
        let event=task.rx.try_recv();
        if matches!(event,Err(TryRecvError::Empty)){return;}
        if !task.cancel.load(Ordering::Acquire){
            self.discovery=match event{
                Ok(Some(report))=>BlackchpokDiscovery::Report(report,Instant::now()),
                _=>BlackchpokDiscovery::Failed,
            };
        }
        self.lookup=None;
    }
    fn blackchpok_verify_service(&self)->bool{
        blackchpok_should_verify_service(self.lease.is_some(),self.authenticated,chain::supports_control())
    }
    fn blackchpok_can_open(&self)->bool{
        self.worker.is_none() && chain::supports_control() &&
            matches!(self.current(),Some(Ok(h)) if h.blackchpok_cabinet_ready(self.lease.is_some()))
    }
    fn blackchpok_auto_launch_ready(&self,enabled:bool,supported:bool)->bool{
        self.blackchpok_auto_launch_ready_at(enabled,supported,Instant::now())
    }
    fn blackchpok_auto_launch_ready_at(&self,enabled:bool,supported:bool,now:Instant)->bool{
        enabled&&supported&&self.open&&!self.auto_launch_attempted&&self.lease.is_none()
            &&self.worker.is_none()&&self.launch_error.is_none()
            &&matches!(self.blackchpok_current_at(now),Some(Err(Error::Unavailable)))
    }
    fn start(&mut self,ctx:&egui::Context,job:Job){
        if self.worker.is_some() || (job==Job::Open && !self.blackchpok_can_open()){return;}
        if job==Job::Launch{self.auto_launch_attempted=true;}
        let(tx,rx)=mpsc::channel();let ctx=ctx.clone();self.worker=Some((job,rx));
        std::thread::spawn(move||{
            let reply=match job{
                Job::Launch=>Reply::Launched(blackchpok_start_service()),
                Job::Probe(auth)=>{
                    // Public health fallback is diagnostic only; it cannot
                    // satisfy blackchpok_cabinet_ready.
                    let result=if auth{chain::authenticated_health().or_else(|_|chain::read_health())}else{chain::read_health()};
                    let missing=if matches!(result,Err(Error::Unavailable)){blackchpok_local_files().err()}else{None};
                    Reply::Health(result,missing)
                },
                Job::Open=>Reply::Opened(chain::open_existing_cabinet()),
            };
            let _=tx.send(reply);ctx.request_repaint();
        });
    }
    fn blackchpok_poll_vault(&mut self,ctx:&egui::Context){
        if !self.open{
            if let Some((_,_,valid))=self.vault_worker.as_mut(){*valid=false;}
        }
        let event=self.vault_worker.as_ref().map(|(rx,started,valid)|(rx.try_recv(),*started,*valid));
        match event{
            Some((Ok(status),started,valid))=>{
                self.vault_worker=None;
                if self.open&&valid&&Instant::now().checked_duration_since(started).is_some_and(|age|age<Duration::from_secs(35)){
                    self.vault_result=Some((status,started));
                }else{self.vault_result=None;}
                self.vault_next=Instant::now()+Duration::from_secs(10);
            },
            Some((Err(TryRecvError::Disconnected),_,_))=>{
                self.vault_worker=None;self.vault_result=None;
                self.vault_next=Instant::now()+Duration::from_secs(10);
            },
            _=>(),
        }
        if !self.open{self.vault_result=None;return;}
        if self.vault_worker.is_none()&&Instant::now()>=self.vault_next{
            let (tx,rx)=mpsc::channel();let gui=ctx.clone();let started=Instant::now();
            if std::thread::Builder::new().name("blackchpok-vault-diagnostic".into()).spawn(move||{
                // Never send paths, credentials or any private wallet metadata to UI.
                let _=tx.send(chain::blackchpok_inspect_drive_replicas());
                gui.request_repaint();
            }).is_ok(){self.vault_worker=Some((rx,started,true));}
            else{self.vault_result=None;self.vault_next=Instant::now()+Duration::from_secs(10);}
        }
    }
    fn blackchpok_poll_recovery(&mut self){
        if !self.open{
            self.recovery_path.clear();self.recovery_result=None;
            if let Some((_,valid))=self.recovery_worker.as_mut(){*valid=false;}
        }
        let event=self.recovery_worker.as_ref().map(|(rx,valid)|(rx.try_recv(),*valid));
        match event{
            Some((Ok(result),valid))=>{
                self.recovery_worker=None;
                self.recovery_result=if self.open&&valid{Some(result)}else{None};
            },
            Some((Err(TryRecvError::Disconnected),valid))=>{
                self.recovery_worker=None;
                self.recovery_result=if self.open&&valid{Some(Err(BlackchpokRecoveryError::FileUnavailable))}else{None};
            },
            _=>(),
        }
    }
    fn blackchpok_check_recovery(&mut self,ctx:&egui::Context){
        if !self.open||self.recovery_worker.is_some()||self.recovery_path.trim().is_empty(){return;}
        let path=std::path::PathBuf::from(std::mem::take(&mut self.recovery_path));
        let role=self.recovery_role;
        self.recovery_result=None;
        let (tx,rx)=mpsc::channel();let gui=ctx.clone();
        if std::thread::Builder::new().name("blackchpok-recovery-txt".into()).spawn(move||{
            let _=tx.send(recovery::blackchpok_validate_recovery_file(&path,role));gui.request_repaint();
        }).is_ok(){self.recovery_worker=Some((rx,true));}
        else{self.recovery_result=Some(Err(BlackchpokRecoveryError::FileUnavailable));}
    }
    fn blackchpok_draw_recovery(&mut self,ui:&mut egui::Ui,ctx:&egui::Context,uk:bool,enabled:bool){
        let tr=|en,ua|if uk{ua}else{en};
        ui.collapsing(tr("Recovery TXT · native validation","TXT відновлення · нативна перевірка"),|ui|{
            ui.small(tr("Enter the absolute local TXT path, not recovery words. This does not unlock a wallet.",
                "Введіть абсолютний локальний шлях до TXT, не слова відновлення. Гаманець не розблоковується."));
            let idle=enabled&&self.recovery_worker.is_none();
            ui.add_enabled_ui(idle,|ui|{
                let previous=self.recovery_role;
                egui::ComboBox::from_id_salt("blackchpok-recovery-role").selected_text(self.recovery_role.blackchpok_label()).show_ui(ui,|ui|{
                    for role in [BlackchpokRecoveryRole::History,BlackchpokRecoveryRole::Member,BlackchpokRecoveryRole::Owner,BlackchpokRecoveryRole::NewMember]{
                        ui.selectable_value(&mut self.recovery_role,role,role.blackchpok_label());
                    }
                });
                if previous!=self.recovery_role{self.recovery_result=None;}
                if ui.add(egui::TextEdit::singleline(&mut self.recovery_path).hint_text(tr("Local TXT path","Локальний шлях до TXT"))).changed(){
                    self.recovery_result=None;
                }
                if ui.add_enabled(!self.recovery_path.trim().is_empty(),egui::Button::new(tr("Validate TXT","Перевірити TXT"))).clicked(){
                    self.blackchpok_check_recovery(ctx);
                }
            });
            if self.recovery_worker.is_some(){ui.spinner();}
            match self.recovery_result{
                Some(Ok(()))=>{ui.label(tr("Role, format and checksum match. Recovery authentication is still required.",
                    "Роль, формат і контрольна сума збігаються. Автентифікація відновлення ще потрібна."));},
                Some(Err(_))=>{ui.colored_label(ui.visuals().error_fg_color,tr("Recovery TXT unavailable or invalid for the selected role.",
                    "TXT недоступний або неправильний для вибраної ролі."));},
                None=>(),
            }
        });
    }
    pub fn poll(&mut self,ctx:&egui::Context){
        self.blackchpok_poll_recovery();
        self.blackchpok_poll_lookup();
        self.blackchpok_poll_vault(ctx);
        if let Some(child)=self.lease.as_mut().and_then(|l|l.0.as_mut()){
            if !matches!(child.try_wait(),Ok(None)){
                self.lease=None;self.last=None;self.authenticated=false;self.opened=None;
                self.launch_error=Some(BlackchpokStartError::Stopped);self.next=Instant::now();
            }
        }
        let event=self.worker.as_ref().map(|(job,rx)|(*job,rx.try_recv()));
        match event{
            Some((job,Ok(reply)))=>{
                self.worker=None;
                match reply{
                    Reply::Launched(Ok(lease))=>{
                        self.lease=Some(lease);self.last=None;self.next=Instant::now()+Duration::from_secs(1);
                    }
                    Reply::Launched(Err(reason))=>{self.launch_error=Some(reason);self.next=Instant::now();}
                    Reply::Health(result,missing) if job==Job::Probe(self.blackchpok_verify_service())=>{
                        if result.is_ok(){self.launch_error=None;}
                        else if missing.is_some()||matches!(self.launch_error,Some(BlackchpokStartError::History|BlackchpokStartError::Wallet)){
                            self.launch_error=missing;
                        }
                        self.last=Some((result,Instant::now()));self.next=Instant::now()+Duration::from_secs(15);
                    },
                    Reply::Opened(result) if self.lease.is_some()&&self.open=>{self.opened=Some(result);self.next=Instant::now();},
                    _=>(),
                }
            },
            Some((_,Err(TryRecvError::Disconnected)))=>{
                self.worker=None;self.last=Some((Err(Error::Unavailable),Instant::now()));self.next=Instant::now()+Duration::from_secs(15);
            },_=>(),
        }
        if self.worker.is_none()&&Instant::now()>=self.next{
            self.start(ctx,Job::Probe(self.blackchpok_verify_service()));
        }
        ctx.request_repaint_after(Duration::from_secs(1));
    }
    fn current(&self)->Option<&Result<Health,Error>>{
        self.blackchpok_current_at(Instant::now())
    }
    fn blackchpok_current_at(&self,now:Instant)->Option<&Result<Health,Error>>{
        self.last.as_ref().filter(|(_,at)|now.checked_duration_since(*at).is_some_and(|age|age<Duration::from_secs(35))).map(|(v,_)|v)
    }
    fn presentation(&self,uk:bool)->(&'static str,egui::Color32){
        self.blackchpok_presentation_at(uk,Instant::now())
    }
    fn blackchpok_presentation_at(&self,uk:bool,now:Instant)->(&'static str,egui::Color32){
        use egui::Color32;
        let tr=|en,ua|if uk{ua}else{en};
        let amber=Color32::from_rgb(219,161,57);
        match self.blackchpok_current_at(now){
            Some(Ok(h)) if !h.audit_pass=>(tr("Audit blocked","Аудит заблоковано"),amber),
            Some(Ok(h)) if h.mode==Mode::HistoricalReview=>(tr("History only","Лише історія"),amber),
            Some(Ok(h)) if h.authenticated()=>(tr("Online · local verified","Онлайн · локально підтверджено"),Color32::from_rgb(63,177,112)),
            Some(Ok(_))=>(tr("Local reply · unverified","Локальна відповідь · не підтверджено"),amber),
            Some(Err(Error::Unavailable))=>(tr("Offline","Офлайн"),Color32::from_rgb(222,103,102)),
            Some(Err(_))=>(tr("Unavailable / unverified","Недоступно / не підтверджено"),Color32::from_rgb(222,103,102)),
            None=>(tr("Not verified","Не підтверджено"),Color32::GRAY),
        }
    }
    pub fn badge(&mut self,ui:&mut egui::Ui,uk:bool){
        let(label,color)=self.presentation(uk);
        if ui.add(egui::Button::new(egui::RichText::new(format!("● Chain · {label}")).color(color)).frame(false))
            .on_hover_text(if uk{"Лише стан локального вузла. Публічна мережа та права гаманця не підтверджені."}else{"Local node only. Public network and wallet authority are not verified."}).clicked(){self.open=true;}
        let (text,fg)=self.discovery.blackchpok_label(uk);
        if ui.add(egui::Button::new(egui::RichText::new(format!("DHT · {text}")).color(fg)).frame(false))
            .on_hover_text(if uk{"Відповіді DHT / запити. Перевірити в кабінеті."}else{"DHT replies / queries. Check in cabinet."}).clicked(){self.open=true;}
    }
    pub fn draw(&mut self,ctx:&egui::Context,uk:bool,enabled:bool){
        if !self.open{return;}
        // An explicitly opened cabinet requests the installed service once.
        // The worker repeats disk/port/install checks. Manual retry remains.
        if self.blackchpok_auto_launch_ready(enabled,chain::supports_control()){
            self.start(ctx,Job::Launch);
        }
        let tr=|en,ua|if uk{ua}else{en};
        let mut opened=true;let(label,color)=self.presentation(uk);
        egui::Window::new(tr("CHPOK · Account cabinet","CHPOK · Кабінет користувача"))
            .id(egui::Id::new("native-chain-cabinet")).open(&mut opened).default_width(440.).show(ctx,|ui|{
            ui.heading(tr("Local chain connection","Підключення локального блокчейну"));ui.colored_label(color,label);
            if let Some(Ok(h))=self.current(){
                ui.label(format!("{}: {}",tr("Blocks reported","Блоків за звітом"),h.block_count));
                ui.label(format!("{}: {}",tr("Audit code","Код аудиту"),h.code));
                if let Some(n)=h.first_block{ui.label(format!("{}: {n}",tr("First rejected block","Перший відхилений блок")));}
            }
            ui.weak(tr("Public network and transaction finality are not verified.","Публічна мережа та фінальність транзакцій не підтверджені."));
            ui.horizontal(|ui|{
                if ui.add_enabled(enabled&&self.worker.is_none(),egui::Button::new(tr("Refresh","Оновити"))).clicked(){self.next=Instant::now();ctx.request_repaint();}
                if self.worker.is_some(){ui.spinner();}
            });
            if let Some(reason)=self.launch_error{ui.colored_label(ui.visuals().warn_fg_color,reason.blackchpok_text(uk));}
            if self.lease.is_none()&&matches!(self.current(),Some(Err(Error::Unavailable))){
                let ready=enabled&&self.worker.is_none()&&!matches!(self.launch_error,Some(BlackchpokStartError::History|BlackchpokStartError::Wallet));
                if ui.add_enabled(ready,egui::Button::new(tr("Start local node","Запустити вузол"))).on_hover_text(tr("Start the installed chain service with its existing wallet and audit checks.","Запустити встановлений сервіс із наявним гаманцем і перевіркою історії.")).clicked(){
                    self.launch_error=None;self.start(ctx,Job::Launch);
                }
            }
            if self.lease.is_some(){
                ui.label(tr("Local service session · automatic verification","Локальна сесія сервісу · автоматична перевірка"));
            }else if ui.add_enabled(enabled&&chain::supports_control()&&self.worker.is_none()&&(self.authenticated||matches!(self.current(),Some(Ok(h)) if h.mode==Mode::LocalRelay&&h.audit_pass)),egui::Checkbox::new(&mut self.authenticated,tr("Verify external local service (diagnostics only)","Перевірити сторонню локальну сесію (лише діагностика)"))).changed(){
                self.last=None;self.next=Instant::now();ctx.request_repaint();
            }
            ui.separator();
            ui.horizontal_wrapped(|ui|{
                let (text,fg)=self.discovery.blackchpok_label(uk);
                ui.strong("DHT");ui.colored_label(fg,text);
                if ui.add_enabled(enabled&&self.lookup.is_none(),egui::Button::new(tr("Check DHT","Перевірити DHT"))).clicked(){self.blackchpok_lookup(ctx);}
                if let BlackchpokDiscovery::Report(r,at)=self.discovery{
                    if let Some(age)=Instant::now().checked_duration_since(at).filter(|age|*age<Duration::from_secs(300)){
                        ui.label(format!("{} {} · {} s",tr("Candidates","Кандидати"),r.candidates,age.as_secs()));
                    }
                }
            });
            ui.small(tr("Read-only public lookup. Candidates are unverified.","Публічна перевірка без публікації вузла. Кандидатів не перевірено."));
            ui.separator();ui.heading(tr("Existing wallet","Наявний гаманець"));
            ui.label(format!("Google Drive · {}",blackchpok_vault_label(
                blackchpok_fresh_vault(self.vault_result,Instant::now()),uk)));
            if self.vault_worker.is_some(){ui.spinner();}
            self.blackchpok_draw_recovery(ui,ctx,uk,enabled);
            ui.label(tr("Account access is verified in the existing protected cabinet. This panel does not authenticate users, display a private balance, or grant signing permissions.","Доступ перевіряється в наявному захищеному кабінеті. Ця панель не авторизує користувачів, не показує приватний баланс і не надає дозволу на підпис."));
            let can_open=enabled&&self.blackchpok_can_open();
            if ui.add_enabled(can_open,egui::Button::new(tr("Open existing protected cabinet","Відкрити наявний захищений кабінет"))).clicked(){self.opened=None;self.start(ctx,Job::Open);}
            if !chain::supports_control(){ui.weak(tr("Authenticated control adapter is not available on this platform yet.","Автентифікований адаптер ще недоступний на цій платформі."));}
            else if self.lease.is_some(){ui.weak(tr("The owned service session is verified automatically before account entry.","Сесія власного сервісу перевіряється автоматично перед входом."));}
            else{ui.weak(tr("Account entry requires the IDE-owned audited service. External listeners are diagnostic only.","Для входу потрібен власний перевірений сервіс IDE. Сторонні вузли — лише діагностика."));}
            match &self.opened{
                Some(Ok(()))=>{ui.label(tr("Display request accepted. Complete verification in the service window.","Запит на показ прийнято. Заверши перевірку у вікні сервісу."));},
                Some(Err(_))=>{ui.colored_label(ui.visuals().error_fg_color,tr("Cabinet request unavailable or refused. No authorization granted.","Запит кабінету недоступний або відхилений. Дозвіл не надано."));},None=>(),
            }
        });
        self.open=opened;
        // Only the optional external diagnostic is scoped to the open panel.
        // The owned service keeps automatic verification for its entire lease.
        if !opened{self.opened=None;self.vault_result=None;self.vault_next=Instant::now();
            self.recovery_path.clear();self.recovery_result=None;
            if let Some((_,valid))=self.recovery_worker.as_mut(){*valid=false;}
            if let Some((_,_,valid))=self.vault_worker.as_mut(){*valid=false;}
            if self.authenticated{self.authenticated=false;self.last=None;self.next=Instant::now();ctx.request_repaint();}}
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn blackchpok_native_recovery_result_is_not_a_login_and_expires_on_close(){
        let mut p=Panel::default();p.open=true;
        let (tx,rx)=mpsc::channel();p.recovery_worker=Some((rx,true));
        tx.send(Ok(())).unwrap();p.blackchpok_poll_recovery();
        assert_eq!(p.recovery_result,Some(Ok(())));
        assert!(!p.blackchpok_can_open()&&chain::blackchpok_owner_development_grant().is_none());
        p.open=false;p.recovery_path="synthetic-path".into();p.blackchpok_poll_recovery();
        assert!(p.recovery_result.is_none()&&p.recovery_path.is_empty());
        let (tx,rx)=mpsc::channel();p.recovery_worker=Some((rx,true));p.blackchpok_poll_recovery();
        p.open=true;tx.send(Ok(())).unwrap();p.blackchpok_poll_recovery();
        assert!(p.recovery_result.is_none()&&p.recovery_worker.is_none());
    }
    #[test]
    fn blackchpok_drive_diagnostic_never_claims_sync_and_expires(){
        use chain::BlackchpokVaultStatus as S;
        let now=Instant::now();
        assert_eq!(blackchpok_fresh_vault(Some((S::Located,now)),now),Some(S::Located));
        assert_eq!(blackchpok_fresh_vault(Some((S::Located,now)),now+Duration::from_secs(35)),None);
        assert_eq!(blackchpok_fresh_vault(Some((S::Located,now+Duration::from_secs(1))),now),None);
        assert!(blackchpok_vault_label(Some(S::Located),false).contains("sync not verified"));
        assert!(blackchpok_vault_label(Some(S::Located),true).contains("не підтверджено"));
        assert!(blackchpok_vault_label(Some(S::Ambiguous),false).contains("selection required"));
        assert!(blackchpok_vault_label(Some(S::PinnedCopiesMatch),false).contains("unlock not verified"));
        assert!(blackchpok_vault_label(Some(S::PinnedCopiesMissing),true).contains("відновлення"));
        assert!(blackchpok_vault_label(Some(S::PinnedCopiesConflict),false).contains("no changes made"));
        let mut p=Panel::default();
        p.vault_result=Some((S::Located,now));
        p.blackchpok_poll_vault(&egui::Context::default());
        assert!(p.vault_result.is_none()&&p.vault_worker.is_none()&&!p.blackchpok_can_open());
        let (tx,rx)=mpsc::channel();
        p.vault_worker=Some((rx,now,true));
        p.blackchpok_poll_vault(&egui::Context::default());
        assert!(p.vault_worker.as_ref().is_some_and(|(_,_,valid)|!*valid));
        p.open=true;
        tx.send(S::Located).unwrap();
        p.blackchpok_poll_vault(&egui::Context::default());
        assert!(p.vault_result.is_none()&&p.vault_worker.is_none());
    }
    #[test]
    fn blackchpok_automatic_launch_requires_fresh_unavailable_and_no_prior_attempt(){
        let mut p=Panel::default();
        p.open=true;
        assert!(!p.blackchpok_auto_launch_ready(true,true));
        p.last=Some((Err(Error::Unavailable),Instant::now()));
        assert!(p.blackchpok_auto_launch_ready(true,true));
        assert!(!p.blackchpok_auto_launch_ready(false,true));
        assert!(!p.blackchpok_auto_launch_ready(true,false));
        p.launch_error=Some(BlackchpokStartError::History);
        assert!(!p.blackchpok_auto_launch_ready(true,true));
        p.launch_error=Some(BlackchpokStartError::Wallet);
        assert!(!p.blackchpok_auto_launch_ready(true,true));
        p.launch_error=None;p.auto_launch_attempted=true;
        assert!(!p.blackchpok_auto_launch_ready(true,true));
        p.auto_launch_attempted=false;
        let observed=Instant::now();
        p.last=Some((Err(Error::Unavailable),observed));
        assert!(!p.blackchpok_auto_launch_ready_at(true,true,observed+Duration::from_secs(35)));
        p.last=Some((Err(Error::InvalidResponse),Instant::now()));
        assert!(!p.blackchpok_auto_launch_ready(true,true));
        p.last=Some((Err(Error::Unavailable),Instant::now()));
        p.open=false;
        assert!(!p.blackchpok_auto_launch_ready(true,true));
    }
    #[test]
    fn blackchpok_owned_service_verification_is_automatic(){
        for owned in [false,true]{
            for requested in [false,true]{
                assert_eq!(blackchpok_should_verify_service(owned,requested,true),owned||requested);
                assert!(!blackchpok_should_verify_service(owned,requested,false));
            }
        }
        let mut p=Panel::default();
        p.authenticated=true;
        assert!(!p.blackchpok_can_open());
        p.start(&egui::Context::default(),Job::Open);
        assert!(p.worker.is_none());
    }
    #[test]
    fn blackchpok_missing_history_explains_offline_state(){
        let root=tempfile::tempdir().unwrap();
        assert_eq!(blackchpok_existing_chain(root.path()),Err(BlackchpokStartError::History));
        let mut panel=Panel::default();panel.open=true;
        panel.launch_error=Some(BlackchpokStartError::History);
        panel.last=Some((Err(Error::Unavailable),Instant::now()));
        let ctx=egui::Context::default();
        let mut shown=false;
        for _ in 0..3{
            let output=ctx.run(egui::RawInput::default(),|ctx|panel.draw(ctx,true,true));
            shown|=output.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(t) if t.galley.text().contains("Запустити вузол")));
        }
        assert!(shown);
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(),0);
        std::fs::write(root.path().join("chpok_ledger.json"),b"[]").unwrap();
        assert_eq!(blackchpok_existing_chain(root.path()),Err(BlackchpokStartError::Wallet));
        std::fs::write(root.path().join("chpok_wallet.key"),b"fixture").unwrap();
        assert_eq!(blackchpok_existing_chain(root.path()),Ok(()));
    }
    #[test]
    fn blackchpok_dht_expiry_cancel_and_stale_result(){
        let mut p=Panel::default();p.open=true;
        let (tx,rx)=mpsc::channel();
        let cancel=Arc::new(AtomicBool::new(false));
        p.lookup=Some(BlackchpokLookup{deadline:Instant::now(),cancel:cancel.clone(),rx});
        p.blackchpok_poll_lookup();
        assert!(cancel.load(Ordering::Acquire)&&p.lookup.is_some());
        let data=BlackchpokReport{sent:4,replies:2,candidates:1};
        tx.send(Some(data)).unwrap();
        p.blackchpok_poll_lookup();
        assert!(p.lookup.is_none()&&matches!(p.discovery,BlackchpokDiscovery::Timeout));
        let observed=Instant::now();
        let report=BlackchpokDiscovery::Report(data,observed);
        assert_eq!(report.blackchpok_label_at(false,observed).0,"2/4");
        assert_eq!(report.blackchpok_label_at(true,observed+Duration::from_secs(300)).0,"Застаріло");
        assert_eq!(BlackchpokDiscovery::Report(data,observed+Duration::from_secs(1)).blackchpok_label_at(true,observed).0,"Застаріло");
        assert!(!p.authenticated&&p.current().is_none());
    }
    #[test]
    fn blackchpok_offline_cabinet_is_explicit(){
        let mut panel=Panel::default();
        panel.last=Some((Err(Error::Unavailable),Instant::now()));
        assert!(panel.presentation(true).0.contains("Офлайн"));
        assert!(panel.presentation(false).0.contains("Offline"));
        assert!(panel.opened.is_none()&&!panel.authenticated);
    }
    #[test]
    fn initial_and_expired_health_never_show_online(){
        let mut p=Panel::default();assert_eq!(p.presentation(false).0,"Not verified");
        let observed=Instant::now();
        p.last=Some((Err(Error::Unavailable),observed));assert_eq!(p.blackchpok_presentation_at(false,observed).0,"Offline");
        assert_eq!(p.blackchpok_presentation_at(false,observed+Duration::from_secs(35)).0,"Not verified");
        p.last=Some((Err(Error::Unavailable),observed+Duration::from_secs(1)));
        assert_eq!(p.blackchpok_presentation_at(false,observed).0,"Not verified");
        assert!(!p.authenticated&&p.opened.is_none());
    }
}
