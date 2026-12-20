//! Native CHPOK account entry and truthful local node indicator.
use blackchpok_point_edit::native_chain::{self as chain,Health,Mode,Error};
use eframe::egui;
use std::{sync::mpsc::{self,Receiver,TryRecvError},time::{Duration,Instant}};
#[derive(Clone,Copy,PartialEq,Eq)]
enum Job{Probe(bool),Open}
enum Reply{Health(Result<Health,Error>),Opened(Result<(),Error>)}
pub(super) struct Panel{
    pub open:bool,authenticated:bool,last:Option<(Result<Health,Error>,Instant)>,
    next:Instant,worker:Option<(Job,Receiver<Reply>)>,opened:Option<Result<(),Error>>,
}
impl Default for Panel{
    fn default()->Self{Self{open:false,authenticated:false,last:None,next:Instant::now(),worker:None,opened:None}}
}
impl Panel{
    fn start(&mut self,ctx:&egui::Context,job:Job){
        if self.worker.is_some(){return;}
        let(tx,rx)=mpsc::channel();let ctx=ctx.clone();self.worker=Some((job,rx));
        std::thread::spawn(move||{
            let reply=match job{
                Job::Probe(true)=>Reply::Health(chain::authenticated_health()),
                Job::Probe(false)=>Reply::Health(chain::read_health()),
                Job::Open=>Reply::Opened(chain::open_existing_cabinet()),
            };
            let _=tx.send(reply);ctx.request_repaint();
        });
    }
    pub fn poll(&mut self,ctx:&egui::Context){
        let event=self.worker.as_ref().map(|(job,rx)|(*job,rx.try_recv()));
        match event{
            Some((job,Ok(reply)))=>{
                self.worker=None;
                match reply{
                    Reply::Health(result) if job==Job::Probe(self.authenticated)=>{
                        self.last=Some((result,Instant::now()));self.next=Instant::now()+Duration::from_secs(15);
                    },
                    Reply::Opened(result)=>{self.opened=Some(result);self.next=Instant::now();},
                    _=>(),
                }
            },
            Some((_,Err(TryRecvError::Disconnected)))=>{
                self.worker=None;self.last=Some((Err(Error::Unavailable),Instant::now()));self.next=Instant::now()+Duration::from_secs(15);
            },_=>(),
        }
        if self.worker.is_none()&&Instant::now()>=self.next{self.start(ctx,Job::Probe(self.authenticated));}
        ctx.request_repaint_after(Duration::from_secs(1));
    }
    fn current(&self)->Option<&Result<Health,Error>>{
        self.last.as_ref().filter(|(_,at)|at.elapsed()<Duration::from_secs(35)).map(|(v,_)|v)
    }
    fn presentation(&self,uk:bool)->(&'static str,egui::Color32){
        use egui::Color32;
        let tr=|en,ua|if uk{ua}else{en};
        let amber=Color32::from_rgb(219,161,57);
        match self.current(){
            Some(Ok(h)) if !h.audit_pass=>(tr("Audit blocked","Аудит заблоковано"),amber),
            Some(Ok(h)) if h.mode==Mode::HistoricalReview=>(tr("History only","Лише історія"),amber),
            Some(Ok(h)) if h.authenticated()=>(tr("Online · local verified","Онлайн · локально підтверджено"),Color32::from_rgb(63,177,112)),
            Some(Ok(_))=>(tr("Local reply · unverified","Локальна відповідь · не підтверджено"),amber),
            Some(Err(_))=>(tr("Unavailable / unverified","Недоступно / не підтверджено"),Color32::from_rgb(222,103,102)),
            None=>(tr("Not verified","Не підтверджено"),Color32::GRAY),
        }
    }
    pub fn badge(&mut self,ui:&mut egui::Ui,uk:bool){
        let(label,color)=self.presentation(uk);
        if ui.add(egui::Button::new(egui::RichText::new(format!("● BlackChpok Chain · {label}")).color(color)).frame(false))
            .on_hover_text(if uk{"Лише стан локального вузла. Публічна мережа та права гаманця не підтверджені."}else{"Local node only. Public network and wallet authority are not verified."}).clicked(){self.open=true;}
    }
    pub fn draw(&mut self,ctx:&egui::Context,uk:bool,enabled:bool){
        if !self.open{return;}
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
            if ui.add_enabled(enabled&&chain::supports_control(),egui::Checkbox::new(&mut self.authenticated,tr("Verify local service session","Перевіряти локальну сесію сервісу"))).changed(){
                self.last=None;self.next=Instant::now();ctx.request_repaint();
            }
            ui.separator();ui.heading(tr("Existing wallet","Наявний гаманець"));
            ui.label(tr("Account access is verified in the existing protected cabinet. This panel does not authenticate users, display a private balance, or grant signing permissions.","Доступ перевіряється в наявному захищеному кабінеті. Ця панель не авторизує користувачів, не показує приватний баланс і не надає дозволу на підпис."));
            let can_open=enabled&&self.worker.is_none()&&chain::supports_control()&&matches!(self.current(),Some(Ok(h)) if h.authenticated()&&h.audit_pass&&h.mode==Mode::LocalRelay);
            if ui.add_enabled(can_open,egui::Button::new(tr("Open existing protected cabinet","Відкрити наявний захищений кабінет"))).clicked(){self.opened=None;self.start(ctx,Job::Open);}
            if !chain::supports_control(){ui.weak(tr("Authenticated control adapter is not available on this platform yet.","Автентифікований адаптер ще недоступний на цій платформі."));}
            else{ui.weak(tr("Requires a verified IDE-owned chain service. No new wallet or chain process is started.","Потрібен підтверджений сервіс блокчейну, запущений IDE. Новий гаманець або процес не створюється."));}
            match &self.opened{
                Some(Ok(()))=>{ui.label(tr("Display request accepted. Complete verification in the service window.","Запит на показ прийнято. Заверши перевірку у вікні сервісу."));},
                Some(Err(_))=>{ui.colored_label(ui.visuals().error_fg_color,tr("Cabinet request unavailable or refused. No authorization granted.","Запит кабінету недоступний або відхилений. Дозвіл не надано."));},None=>(),
            }
        });
        self.open=opened;
        // Session verification is opt-in while the panel is open; no persisted setting.
        if !opened{self.opened=None;if self.authenticated{self.authenticated=false;self.last=None;self.next=Instant::now();ctx.request_repaint();}}
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn initial_and_expired_health_never_show_online(){
        let mut p=Panel::default();assert_eq!(p.presentation(false).0,"Not verified");
        p.last=Some((Err(Error::Unavailable),Instant::now()));assert_eq!(p.presentation(false).0,"Unavailable / unverified");
        p.last=Some((Err(Error::Unavailable),Instant::now()-Duration::from_secs(36)));assert_eq!(p.presentation(false).0,"Not verified");
        assert!(!p.authenticated&&p.opened.is_none());
    }
}
