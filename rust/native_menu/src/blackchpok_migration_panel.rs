//! Additive native workspace adapter. Existing supervisor owns all domain
//! logic and receipts. Windows may run only the pinned installation bootstrap for native preparation.
use eframe::egui;
use std::{collections::{VecDeque,BTreeMap},ffi::OsString,fs::{self,OpenOptions},io::{self,Read,Write},
    path::{Path,PathBuf},process::{Command,Stdio},sync::{Arc,Mutex,mpsc,atomic::{AtomicBool,Ordering}},
    thread,time::{Duration,Instant}};
const ROWS:usize=240;
const LINE:usize=2048;
const TELEMETRY_REPAINT:Duration=Duration::from_millis(200);
const MODEL_ROWS:usize=4096; // UI only; not a scheduler or provider limit.
fn invalid(s:&str)->io::Error{io::Error::new(io::ErrorKind::InvalidInput,s)}
fn env(k:&str)->String{std::env::var(k).unwrap_or_default()}
fn executable(s:&str)->io::Result<PathBuf>{
    let p=Path::new(s);
    if !p.is_absolute(){return Err(invalid("Absolute trusted file path required"));}
    let p=p.canonicalize()?;
    if !p.is_file(){return Err(invalid("Expected file"));}
    Ok(p)
}
fn profile(root:&Path,s:&str)->io::Result<PathBuf>{
    let p=Path::new(s);if !p.is_absolute(){return Err(invalid("Absolute private profile required"));}
    let p=p.canonicalize()?;let root=root.canonicalize()?;
    if !p.is_dir()||p.starts_with(&root)||root.starts_with(&p){return Err(invalid("Profile must be separate from repository"));}
    Ok(p)
}
fn revision(s:&str)->bool{matches!(s.len(),40|64)&&s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))}
fn positive<T:std::str::FromStr+PartialOrd+Default>(s:&str)->io::Result<T>{
    s.parse::<T>().ok().filter(|n|*n>T::default()).ok_or_else(||invalid("Positive numeric value required"))
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Mode{Inventory,ModulePlan,Local,Compile,Repair,Pipeline,Continuous,EmbeddedContinuous,Probe,Watch,Knowledge,Public,PublicWatch,PublicCompile,PublicRepair,LiveTest}
impl Mode{
    fn flag(self)->&'static str{match self{Self::Inventory=>"--inventory",Self::ModulePlan=>"--migration-module-plan",Self::Local=>"--local-pass",
        Self::Compile=>"--compile-pass",Self::Repair=>"--repair-pass",Self::Pipeline=>"--pipeline-pass",Self::Continuous=>"--pipeline-watch",Self::EmbeddedContinuous=>"--pipeline-native-watch",Self::Probe=>"--watch-once",Self::Watch=>"--watch-pool",Self::Knowledge=>"--knowledge-once",Self::Public=>"--public-pass",Self::PublicWatch=>"--public-watch",Self::PublicCompile=>"--public-compile",Self::PublicRepair=>"--public-local-repair",Self::LiveTest=>"--migration-live-test"}}
    fn inference(self)->bool{matches!(self,Self::Local|Self::Repair|Self::Pipeline|Self::Continuous|Self::EmbeddedContinuous|Self::PublicRepair|Self::LiveTest)}
    fn discovery(self)->bool{matches!(self,Self::Probe|Self::Watch|Self::Knowledge|Self::Public|Self::PublicWatch)}
    fn marker(self)->Option<&'static str>{if self.discovery(){Some("STOP-DISCOVERY")}else if matches!(self,Self::Inventory|Self::ModulePlan){None}else{Some("STOP-MIGRATION")}}
    fn title(self,uk:bool)->&'static str{match (self,uk){
        (Self::Inventory,false)=>"Inventory",(Self::Inventory,true)=>"Інвентаризація",
        (Self::ModulePlan,false)=>"Module review",(Self::ModulePlan,true)=>"Аналіз модулів",
        (Self::Local,false)=>"Local generation",(Self::Local,true)=>"Локальна генерація",
        (Self::Compile,false)=>"Compile",(Self::Compile,true)=>"Компіляція",
        (Self::Repair,false)=>"Repair attempt",(Self::Repair,true)=>"Виправлення",
        (Self::Pipeline,false)=>"Migration pipeline",(Self::Pipeline,true)=>"Конвеєр міграції",
        (Self::Continuous,false)=>"Autonomous Migration 24/7",(Self::Continuous,true)=>"Автономне перенесення 24/7",
        (Self::EmbeddedContinuous,false)=>"Direct native migration 24/7",(Self::EmbeddedContinuous,true)=>"Пряме нативне перенесення 24/7",
        (Self::Probe,false)=>"Discovery once",(Self::Probe,true)=>"Перевірити Discovery",
        (Self::Watch,false)=>"Discovery continuous",(Self::Watch,true)=>"Безперервний Discovery",
        (Self::Knowledge,false)=>"Knowledge exercise",(Self::Knowledge,true)=>"Перевірка знань ШІ",
        (Self::Public,false)=>"Translate public code",(Self::Public,true)=>"Хмарна генерація публічного коду",
        (Self::PublicWatch,false)=>"Public cloud 24/7",(Self::PublicWatch,true)=>"Публічні хмарні ШІ 24/7",
        (Self::PublicCompile,false)=>"Compile cloud drafts",(Self::PublicCompile,true)=>"Компіляція хмарних чернеток",
        (Self::PublicRepair,false)=>"Repair cloud drafts locally",(Self::PublicRepair,true)=>"Локальний ремонт хмарних чернеток",
        (Self::LiveTest,false)=>"Real-file migration test",(Self::LiveTest,true)=>"Реальний тест перенесення файлів",
    }}
}
fn binary_name()->&'static str{if cfg!(windows){"blackchpok-migration.exe"}else{"blackchpok-migration"}}
#[derive(Clone,PartialEq,Eq)]
struct Config{prepared:BTreeMap<String,String>,exe:String,profile:String,revision:String,port:String,model:String,tokens:String,attempt:String,
    native_model:String,curl:String,routes:String,refresh:String,approved:bool,online_knowledge:bool,cloud_with_continuous:bool,session:Option<super::local_chat::RuntimeSession>}
impl Config{
    fn new(root:&Path)->Self{
        let exe=env("BLACKCHPOK_MIGRATION_BINARY");
        Self{prepared:BTreeMap::new(),exe:if exe.is_empty(){root.join("target/release").join(binary_name()).to_string_lossy().into_owned()}else{exe},
            profile:env("BLACKCHPOK_MIGRATION_PROFILE"),revision:env("BLACKCHPOK_MIGRATION_REVISION"),
            port:"8080".into(),model:env("BLACKCHPOK_MIGRATION_MODEL"),tokens:"4096".into(),attempt:"1".into(),
            native_model:env("BLACKCHPOK_NATIVE_MODEL"),curl:env("BLACKCHPOK_MIGRATION_CURL"),routes:env("BLACKCHPOK_MIGRATION_ROUTES"),
            refresh:env("BLACKCHPOK_MIGRATION_REFRESH_SECONDS"),approved:false,
            online_knowledge:env("BLACKCHPOK_MIGRATION_ONLINE_KNOWLEDGE")=="1",cloud_with_continuous:env("BLACKCHPOK_MIGRATION_CLOUD_24_7")=="1",session:None}
    }
    fn runtime_value(&self,key:&str)->String{self.prepared.get(key).cloned().unwrap_or_else(||env(key))}
    fn automatic_start(&self,root:&Path)->bool{
        if env("BLACKCHPOK_MIGRATION_OPEN_PANEL")!="1"||env("BLACKCHPOK_NATIVE_ABI_APPROVED")!="1"||self.session.is_some(){return false;}
        if !revision(&self.revision)||self.revision!=env("BLACKCHPOK_MIGRATION_REVISION")||
            self.profile!=env("BLACKCHPOK_MIGRATION_PROFILE")||self.native_model!=env("BLACKCHPOK_NATIVE_MODEL")||
            self.exe!=env("BLACKCHPOK_MIGRATION_BINARY")||self.curl!=env("BLACKCHPOK_MIGRATION_CURL")||
            self.routes!=env("BLACKCHPOK_MIGRATION_ROUTES")||self.refresh!=env("BLACKCHPOK_MIGRATION_REFRESH_SECONDS")||
            self.tokens!="4096"||self.attempt!="1"||self.port!="8080"||self.model!=env("BLACKCHPOK_MIGRATION_MODEL")||
            self.online_knowledge!=(env("BLACKCHPOK_MIGRATION_ONLINE_KNOWLEDGE")=="1")||
            self.cloud_with_continuous!=(env("BLACKCHPOK_MIGRATION_CLOUD_24_7")=="1"){return false;}
        let expected=root.join("target/release").join(binary_name()).canonicalize();
        executable(&self.exe).ok().zip(expected.ok()).is_some_and(|(a,b)|a==b)
            &&profile(root,&self.profile).is_ok()&&executable(&self.native_model).is_ok()
    }
    fn sync_session(&mut self,session:Option<&super::local_chat::RuntimeSession>){
        if self.session.as_ref()==session{return;}
        if let Some(s)=session{
            self.port=s.port.to_string();self.model=s.model.clone();
        }else if self.session.is_some(){self.port="8080".into();self.model.clear();}
        self.session=session.cloned();self.approved=false;
    }
    fn plan(&self,root:&Path,mode:Mode)->io::Result<Plan>{
        if !self.approved&&!(mode==Mode::EmbeddedContinuous&&self.automatic_start(root)){return Err(invalid("Approve the trusted locally built binary and settings first"));}
        let exe=executable(&self.exe)?;
        if exe.file_name().and_then(|n|n.to_str())!=Some(binary_name()){return Err(invalid("Wrong supervisor binary name"));}
        let root=root.canonicalize()?;
        let mut args=vec![OsString::from(mode.flag())];
        let marker=if let Some(n)=mode.marker(){Some(profile(&root,&self.profile)?.join(n))}else{None};
        if marker.as_ref().is_some_and(|p|!matches!(fs::symlink_metadata(p),Err(e) if e.kind()==io::ErrorKind::NotFound)){
            return Err(invalid("Stop marker present; inspect previous run before removing it"));
        }
        if mode.discovery(){
            let refresh=positive::<u64>(&self.refresh)?;
            if refresh.checked_mul(1000).is_none(){return Err(invalid("Refresh interval overflow"));}
            let private=marker.as_ref().unwrap().parent().unwrap().as_os_str().to_owned();
            if matches!(mode,Mode::Public|Mode::PublicWatch){
                if !revision(&self.revision){return Err(invalid("Full pinned Git SHA required"));}
                args.extend([root.clone().into_os_string(),self.revision.clone().into(),private,
                    executable(&self.curl)?.into_os_string(),executable(&self.routes)?.into_os_string(),refresh.to_string().into()]);
            }else{
                args.extend([executable(&self.curl)?.into_os_string(),executable(&self.routes)?.into_os_string(),private,refresh.to_string().into()]);
            }
        }else{
            if !revision(&self.revision){return Err(invalid("Full pinned Git SHA required"));}
            args.extend([root.clone().into_os_string(),self.revision.clone().into()]);
            if let Some(p)=&marker{args.push(p.parent().unwrap().as_os_str().to_owned());}
            if mode==Mode::EmbeddedContinuous{
                if self.session.is_some(){return Err(invalid("Unload the compatibility model before direct native migration"));}
                if self.runtime_value("BLACKCHPOK_NATIVE_ABI_APPROVED")!="1"||self.runtime_value("BLACKCHPOK_NATIVE_BRIDGE_SHA256").len()!=64||executable(&self.runtime_value("BLACKCHPOK_NATIVE_BRIDGE")).is_err(){
                    return Err(invalid("Matching reviewed native ABI adapter required; no HTTP fallback"));
                }
                let model=executable(&self.native_model)?;
                if !model.extension().is_some_and(|v|v.eq_ignore_ascii_case("gguf")){return Err(invalid("Select an absolute GGUF model path"));}
                args.extend([OsString::from("native://blackchpok"),model.into_os_string(),positive::<u32>(&self.tokens)?.to_string().into()]);
            }else if matches!(mode,Mode::Local|Mode::Repair|Mode::Pipeline|Mode::Continuous|Mode::PublicRepair|Mode::LiveTest){
                let port=positive::<u16>(&self.port)?;let tokens=positive::<u32>(&self.tokens)?;
                if self.model.trim().is_empty()||self.model.len()>4096||self.model.chars().any(char::is_control){return Err(invalid("Exact model ID required"));}
                args.extend([port.to_string().into(),self.model.clone().into(),tokens.to_string().into()]);
            }
            if mode==Mode::LiveTest{
                let refresh=positive::<u64>(&self.refresh)?;
                if refresh.checked_mul(1000).is_none(){return Err(invalid("Refresh interval overflow"));}
                args.extend([executable(&self.curl)?.into_os_string(),executable(&self.routes)?.into_os_string(),refresh.to_string().into()]);
            }
            if matches!(mode,Mode::Repair|Mode::Pipeline|Mode::Continuous|Mode::EmbeddedContinuous){args.push(positive::<u64>(&self.attempt)?.to_string().into());}
        }
        let knowledge_curl=if self.online_knowledge&&matches!(mode,Mode::Local|Mode::Repair|Mode::Pipeline|Mode::Continuous|Mode::EmbeddedContinuous|Mode::Public|Mode::PublicWatch|Mode::PublicRepair|Mode::Knowledge|Mode::LiveTest){
            // Optional reference retrieval must never block independent
            // local migration when the network helper is absent.
            if matches!(mode,Mode::Continuous|Mode::EmbeddedContinuous){executable(&self.curl).ok()}else{Some(executable(&self.curl)?)}
        }else{None};
        let local_key=if mode.inference()&&mode!=Mode::EmbeddedContinuous{
            match &self.session{
                Some(s) if self.port==s.port.to_string()&&self.model==s.model=>Some(s.key.clone()),
                Some(_)=>return Err(invalid("Use the exact active IDE model session; unload it before choosing an external server")),
                None=>None,
            }
        }else{None};
        // Freeze the approved launch identity, not the mutable settings
        // displayed after a worker has exited. No credentials in this value.
        let review_source=if matches!(mode,Mode::Continuous|Mode::EmbeddedContinuous){
            Some(super::github_progress::BlackchpokReviewSource{
                root:root.clone(),exe:exe.clone(),profile:profile(&root,&self.profile)?,
                revision:self.revision.clone(),image:self.runtime_value("BLACKCHPOK_GUARDIAN_IMAGE"),
            })
        }else{None};
        Ok(Plan{exe,root,args,marker,mode,knowledge_curl,local_key,prepared:self.prepared.clone(),review_source})
    }
}
struct Plan{prepared:BTreeMap<String,String>,exe:PathBuf,root:PathBuf,args:Vec<OsString>,marker:Option<PathBuf>,mode:Mode,knowledge_curl:Option<PathBuf>,local_key:Option<String>,review_source:Option<super::github_progress::BlackchpokReviewSource>}

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
enum ModelState{#[default] Unknown,Loading,Generating,Response,Failed,Held,Verified,Draft,Point,Calibrated}
impl ModelState{
    fn label(self,uk:bool)->&'static str{
        match (self,uk){
            (Self::Unknown,false)=>"Unconfirmed",(Self::Unknown,true)=>"Не підтверджено",
            (Self::Loading,false)=>"Loading",(Self::Loading,true)=>"Завантаження",
            (Self::Generating,false)=>"Request / generation",(Self::Generating,true)=>"Запит / генерація",
            (Self::Response,false)=>"Response received",(Self::Response,true)=>"Відповідь отримано",
            (Self::Failed,false)=>"Last event: error",(Self::Failed,true)=>"Остання подія: помилка",
            (Self::Held,false)=>"Held",(Self::Held,true)=>"Відкладено",
            (Self::Verified,false)=>"Verified reply",(Self::Verified,true)=>"Перевірена відповідь",
            (Self::Draft,false)=>"Draft saved",(Self::Draft,true)=>"Чернетку збережено",
            (Self::Point,false)=>"Point draft saved",(Self::Point,true)=>"Точкову чернетку збережено",
            (Self::Calibrated,false)=>"Calibration completed",(Self::Calibrated,true)=>"Калібрування завершено",
        }
    }
    fn color(self,ui:&egui::Ui)->egui::Color32{
        match self{
            Self::Failed=>ui.visuals().error_fg_color,Self::Held=>ui.visuals().warn_fg_color,
            Self::Response|Self::Verified|Self::Draft|Self::Point|Self::Calibrated=>egui::Color32::from_rgb(62,168,106),
            Self::Loading|Self::Generating=>ui.visuals().hyperlink_color,
            Self::Unknown=>ui.visuals().weak_text_color(),
        }
    }
}
// Only the controller's fixed Failure variants enter the privacy-safe
// report. Never retain arbitrary provider text, URLs or model IDs here.
fn cloud_failure_reason(detail:&str)->(&'static str,Option<u16>){
    let kind=match detail{
        "CatalogStopped"=>"CatalogStopped","Quota"=>"Quota","Authorization"=>"Authorization",
        "Dns"=>"Dns","Tls"=>"Tls","UnsafeTarget"=>"UnsafeTarget","Unavailable"=>"Unavailable",
        "Timeout"=>"Timeout","Rejected"=>"Rejected","Worker"=>"Worker",
        _=>{
            if detail.strip_prefix("QuotaRetry(").and_then(|v|v.strip_suffix(')')).and_then(|v|v.parse::<u64>().ok()).is_some(){
                return ("QuotaRetry",None);
            }
            for (prefix,kind) in [("HttpRejected(","HttpRejected"),("HttpTemporary(","HttpTemporary")]{
                if let Some(code)=detail.strip_prefix(prefix).and_then(|v|v.strip_suffix(')')).and_then(|v|v.parse::<u16>().ok()).filter(|n|(100..=599).contains(n)){
                    return (kind,Some(code));
                }
            }
            "Unknown"
        }
    };
    (kind,None)
}
#[derive(Default)]
struct ModelRow{requests:u64,usage_samples:u64,prompt:u64,output:u64,request_ms:Option<u64>,state:ModelState,replies:u64,errors:u64,failures_by_reason:BTreeMap<&'static str,u64>,last_failure:Option<(&'static str,Option<u16>)>,drafts:u64,latency_ms:Option<u64>,detail:String,last:Option<Instant>,last_verified:Option<Instant>,last_request_rate:Option<f64>,last_measured_rate:Option<f64>,generation_rate:Option<f64>,cooldown:Option<(Instant,u32)>}
impl ModelRow{
    // Python migration_monitor.api_toggle_ready uses a 300-second window
    // and rejects recovery-pending evidence. This is display-only.
    fn fresh_reply(&self,now:Instant)->bool{
        !matches!(self.state,ModelState::Failed|ModelState::Held)&&self.last_verified
            .and_then(|stamp|now.checked_duration_since(stamp))
            .is_some_and(|age|age<=Duration::from_secs(300))
    }
    fn cooldown_label(&self,uk:bool)->Option<String>{
        let (due,streak)=self.cooldown?;let seconds=due.saturating_duration_since(Instant::now()).as_secs();
        Some(if uk{format!("Повторна перевірка: {seconds} с · поспіль помилок: {streak}")}else{format!("Recheck: {seconds} s · failure streak: {streak}")})
    }
    fn rate_label(&self,uk:bool)->String{
        let label=if uk{"Ост. генерація з очікуванням"}else{"Last generation incl. wait"};
        self.generation_rate.map_or_else(||format!("{label}: —"),|n|format!("{label}: {n:.1} tok/s"))
    }
}
// SM-15: Python migration_monitor separates failed requests, measured
// generation and review activity. Decode only the native controller's
// fixed redacted fields; never infer counts from an error string or log
// arbitrary model text in the critical report.
#[derive(Clone,Debug,PartialEq,Eq)]
struct RequestFailure{stage:&'static str,outcome:&'static str,prompt:Option<u32>,ready:Option<u32>,generated:Option<u32>,budget:Option<u32>,elapsed_ms:u64}
impl RequestFailure{
    fn parse(row:&str)->Option<Self>{
        let mut fields=row.split('\t');
        let stage=["Preparation","Admission","Identity","Backend","Output"].into_iter()
            .find(|v|Some(*v)==fields.clone().next().and_then(|s|s.strip_prefix("stage=")))?;
        fields.next()?;
        let outcome=fields.next()?.strip_prefix("outcome=Some(")?.strip_suffix(')')?;
        let outcome=["InvalidConfig","Unavailable","InvalidResponse","WrongModel","ContextFull","Cancelled","Truncated","DependencyReady"].into_iter().find(|v|*v==outcome)?;
        fn optional(field:&str,key:&str)->Option<Option<u32>>{
            let value=field.strip_prefix(key)?;
            if value=="None"{Some(None)}else{Some(Some(value.strip_prefix("Some(")?.strip_suffix(')')?.parse().ok()?))}
        }
        let prompt=optional(fields.next()?,"prompt_tokens=")?;
        let ready=optional(fields.next()?,"prompt_ready=")?;
        let generated=optional(fields.next()?,"generated=")?;
        let budget=optional(fields.next()?,"budget=")?;
        let elapsed_ms=fields.next()?.strip_prefix("elapsed_ms=")?.parse().ok()?;
        if fields.next().is_some()||ready.is_some_and(|n|prompt.is_none_or(|p|n>p))||
            generated.is_some_and(|n|budget.is_none_or(|b|n>b))||
            (generated.is_some_and(|n|n>0)&&ready.is_some()&&ready!=prompt){return None;}
        Some(Self{stage,outcome,prompt,ready,generated,budget,elapsed_ms})
    }
    fn summary(&self)->String{
        format!("stage={} outcome={} prompt_tokens={:?} prompt_ready={:?} generated={:?} budget={:?} elapsed_ms={}",
            self.stage,self.outcome,self.prompt,self.ready,self.generated,self.budget,self.elapsed_ms)
    }
}
#[derive(Default)]
struct LocalTelemetry{state:ModelState,context:Option<u32>,address:String,detail:String,progress:Option<(u32,u32,u32,u32,u64)>,progress_at:Option<Instant>,
    gpu_layers:Option<i32>,kv_gpu:Option<bool>,replies:u64,errors:u64,prompt:u64,output:u64,last_ms:Option<u64>,rate:Option<f64>,
    cached:Option<u64>,prefill:Option<u64>,decode:Option<u64>,last:Option<Instant>,
    request_failures:u64,request_cancelled:u64,last_request_failure:Option<RequestFailure>}
fn field<'a>(row:&'a str,key:&str)->Option<&'a str>{row.split_whitespace().find_map(|s|s.strip_prefix(key))}
fn finite_rate(s:&str)->Option<f64>{let n=s.trim_start_matches("Some(").trim_end_matches(')').parse::<f64>().ok()?;(n.is_finite()&&n>=0.).then_some(n)}

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
enum FileDot{#[default] Waiting,Active,Saved,Failed,Held,Passed}
impl FileDot{
    fn parse(s:&str)->Option<Self>{Some(match s{"active"=>Self::Active,"saved"=>Self::Saved,"failed"=>Self::Failed,"held"=>Self::Held,_=>return None})}
    fn color(self,p:MonitorPalette)->egui::Color32{match self{Self::Waiting=>p.border,Self::Active=>egui::Color32::from_rgb(70,146,235),Self::Saved=>p.warn,Self::Failed=>p.error,Self::Held=>p.dim,Self::Passed=>p.success}}
    fn label(self,uk:bool)->&'static str{match (self,uk){
        (Self::Waiting,true)=>"Очікує",(Self::Active,true)=>"У роботі",(Self::Saved,true)=>"Збережено, не перевірено",(Self::Failed,true)=>"Помилка",(Self::Held,true)=>"Відкладено",(Self::Passed,true)=>"Перевірку пройдено",
        (Self::Waiting,false)=>"Waiting",(Self::Active,false)=>"In progress",(Self::Saved,false)=>"Saved, not verified",(Self::Failed,false)=>"Failed",(Self::Held,false)=>"Held",(Self::Passed,false)=>"Check passed"}}
}
#[derive(Default)]
struct FileProgress{index:usize,blob:String,stages:[FileDot;4],chunks:BTreeMap<usize,FileDot>,chunk_total:usize,export:Option<(String,String)>}
impl FileProgress{
    fn phase(&mut self,phase:&str){
        use FileDot::*;
        match phase{
            "Generating"|"Chunking"=>{if self.stages[0]!=Passed{self.stages[0]=Active;}},
            "Drafted"|"DraftRecovered"=>{self.stages[0]=Passed;},
            "Compiling"|"Repairing"=>{self.stages[1]=Active;},
            "RepairDrafted"=>{if self.stages[1]!=Passed{self.stages[1]=Saved;}},
            "DependencyReview"|"InterfaceReview"=>{if self.stages[1]!=Passed{self.stages[1]=Held;}},
            "MetadataReady"=>{self.stages[0]=Passed;self.stages[1]=Passed;},
            "Failed"|"InterfaceFailed"|"DuplicateRepair"=>{self.stages[1]=Failed;},
            "ModelInvalidResponse"|"ModelContextFull"|"ModelTruncated"=>{if self.stages[0]!=Passed{self.stages[0]=Failed;}else if self.stages[1]!=Passed{self.stages[1]=Failed;}},
            "CompilerIncomplete"|"EvidenceHeld"=>{if self.stages[1]!=Passed{self.stages[1]=Held;}},
            "Held"=>{
                if self.stages[0]!=Passed&&self.stages[0]!=Failed{self.stages[0]=Held;}
                else if self.stages[0]==Passed&&matches!(self.stages[1],Active|Saved|Waiting){self.stages[1]=Held;}
            },
            _=>()
        }
    }
    fn percent(&self)->usize{self.stages.iter().filter(|s|**s==FileDot::Passed).count()*100/self.stages.len()}
}
fn file_source_ok(s:&str)->bool{
    !s.is_empty()&&s.len()<=768&&s.ends_with(".py")&&!s.contains('\\')&&!s.chars().any(char::is_control)
        &&s.split('/').all(|v|!v.is_empty()&&v!="."&&v!="..")
}
fn file_hash(s:&str)->bool{s.len()==64&&revision(s)}
#[derive(Default)]
struct Snapshot{file_progress:BTreeMap<String,FileProgress>,cloud_points:BTreeMap<(String,String,String),FileDot>,cloud_checks:BTreeMap<String,FileDot>,online_requested:bool,recovery:BTreeMap<String,&'static str>,schedules:BTreeMap<String,(u64,Option<blackchpok_point_edit::native_discovery_state::Hold>)>,gemini_attested:Option<bool>,gemini_policy_blocked:bool,own_stop:Option<OwnedStop>,processed:BTreeMap<usize,String>,draft_slots:BTreeMap<usize,String>,accepted:Option<usize>,activity:VecDeque<(u64,String)>,local:LocalTelemetry,models:BTreeMap<(String,String),ModelRow>,model_overflow:u64,active_file:Option<(String,usize,usize,String)>,guardian_verified:bool,preflight_done:bool,round_counts:Option<(usize,usize)>,pending_drafts:Option<usize>,rows:VecDeque<String>,lines:u64,drafts:u64,point_drafts:u64,calibrations:u64,replies:u64,compiler:u64,failures:u64,knowledge_fresh:Option<usize>,knowledge_available:Option<usize>,
    import_priority:Option<[usize;3]>,dependency_reviews:u64,interface_reviews:u64,interface_failures:u64,machine_repairs:u64,operator_stopped:bool,inventory:Option<usize>,review:Option<[usize;12]>,imports:Option<[usize;5]>,round:Option<u64>,strategy:Option<String>,last_model_issue:Option<String>,focus_exit:Option<blackchpok_point_edit::native_migration_pipeline::BlackchpokFocusExit>,duplicates:u64,retry_wait:Option<u64>,handoff_count:Option<usize>,contract:Option<[usize;4]>,assembly:Option<[usize;5]>,assembly_repair:Option<[usize;3]>,whole:Option<[usize;4]>,idle_watch:bool,handoff_deferred:bool,schedule:Option<(usize,usize,usize,bool)>,metadata_ready:Option<usize>,stage_queued:Option<usize>,compiler_reconnects:u64,compiler_deferred:bool,memory_pressure:Option<String>,cpu_busy:Option<u8>,cpu_paced:bool,gpu_hot:bool,gpu_temp:Option<u8>,gpu_free:Option<u64>,gpu_busy:Option<u8>,gpu_sample_seen:bool,storage_wait:bool,parts_saved:u64,evidence_held:u64,handoff_invalid:Option<usize>,handoff:Option<String>,outcome:Option<String>,elapsed:Option<Duration>,success:bool,process_exited:bool,exit_code:Option<i32>}
impl Snapshot{
    /// Called only after the process exit was observed and its pipes were
    /// drained. Unfinished work is held, never inferred to be saved,
    /// failed, verified or accepted. The other lane owns its own snapshot.
    fn blackchpok_finish_file_activity(&mut self){
        if !self.process_exited{return;}
        for file in self.file_progress.values_mut(){
            for dot in file.stages.iter_mut().chain(file.chunks.values_mut()){
                if *dot==FileDot::Active{*dot=FileDot::Held;}
            }
        }
        for dot in self.cloud_points.values_mut().chain(self.cloud_checks.values_mut()){
            if *dot==FileDot::Active{*dot=FileDot::Held;}
        }
    }
    fn fresh_cloud_reply(&self,endpoint:&str,row:&ModelRow,running:bool,now:Instant)->bool{
        running&&!self.recovery.contains_key(endpoint)
            &&!self.schedules.get(endpoint).is_some_and(|(_,hold)|hold.is_some())
            &&row.fresh_reply(now)
    }
    fn file_event(&mut self,line:&str){
        let fields:Vec<_>=line.split('\t').collect();
        match fields.as_slice(){
            ["UI_FILE_INVENTORY",index,path,blob] if file_source_ok(path)&&revision(blob)=>{
                let Ok(index)=index.parse::<usize>()else{return;};
                if index==0||!self.inventory.is_some_and(|n|index<=n)||self.file_progress.len()>=10000{return;}
                self.file_progress.entry((*path).to_owned()).or_insert_with(||FileProgress{index,blob:(*blob).to_owned(),..Default::default()});
            },
            ["UI_FILE_RESTORED",index,path,blob,metadata,contract]=>{
                let Ok(index)=index.parse::<usize>()else{return;};
                let metadata=match *metadata{"compiled"=>FileDot::Passed,"failed"=>FileDot::Failed,
                    "held"=>FileDot::Held,"unchecked"=>FileDot::Waiting,_=>return};
                let contract=match *contract{"passed" if metadata==FileDot::Passed=>FileDot::Passed,
                    "failed" if metadata==FileDot::Passed=>FileDot::Failed,"waiting"=>FileDot::Waiting,_=>return};
                if let Some(file)=self.file_progress.get_mut(*path).filter(|f|f.index==index&&f.blob==*blob){
                    file.stages[0]=FileDot::Passed;file.stages[1]=metadata;file.stages[2]=contract;
                    if matches!(metadata,FileDot::Passed|FileDot::Failed){
                        self.processed.entry(index).or_insert_with(||(*path).to_owned());
                    }
                }
            },
            ["UI_FILE_CHUNK",path,ordinal,total,state]=>{
                let (Ok(ordinal),Ok(total),Some(state))=(ordinal.parse::<usize>(),total.parse::<usize>(),FileDot::parse(state))else{return;};
                if ordinal==0||ordinal>total||total>4096{return;}
                if let Some(file)=self.file_progress.get_mut(*path){
                    if file.chunk_total!=0&&file.chunk_total!=total{return;}
                    file.chunk_total=total;file.chunks.insert(ordinal,state);
                }
            },
            ["UI_FILE_CLOUD",path,blob,key,kind,state] if file_source_ok(path)&&revision(blob)&&file_hash(key)&&matches!(*kind,"point"|"whole")=>{
                let Some(state)=FileDot::parse(state)else{return;};
                let key=((*path).to_owned(),(*blob).to_owned(),(*key).to_owned());
                if self.cloud_points.len()<10000||self.cloud_points.contains_key(&key){self.cloud_points.insert(key,state);}
            },
            ["UI_FILE_EXPORT",path,blob,digest,export] if file_hash(digest)&&export.len()<=1024=>{
                if let Some(file)=self.file_progress.get_mut(*path).filter(|f|f.blob==*blob){
                    file.export=Some(((*export).to_owned(),(*digest).to_owned()));
                }
            },
            _=>()
        }
    }
    fn line(&mut self,bytes:&[u8],stderr:bool,truncated:bool){
        // Exact noisy upstream informational line only. Never hide a real
        // cancellation, decode error, warning or truncated message.
        if stderr&&!truncated&&(bytes==b"set_abort_callback: call"||bytes==b"set_abort_callback: call\r"){return;}
        if bytes.starts_with(b"UI_CLOUD_SCHEDULE\t"){
            use blackchpok_point_edit::{native_discovery_state::Hold,native_migration::Endpoint};
            if stderr||truncated{return;}
            let Ok(line)=std::str::from_utf8(bytes) else{return};
            let mut fields=line.trim_end_matches('\r').split('\t').skip(1);
            if let (Some(url),Some(ms),Some(reason),None)=(fields.next(),fields.next(),fields.next(),fields.next()){
                if let (Ok(e),Ok(due),Ok(hold))=(Endpoint::parse(url),ms.parse::<u64>(),Hold::parse(reason)){
                    if !e.horde()&&e.url()==url&&(self.schedules.len()<MODEL_ROWS||self.schedules.contains_key(url)){
                        if hold.is_some(){
                            for ((endpoint,_),row) in &mut self.models{
                                if endpoint==url{row.last_verified=None;}
                            }
                        }
                        self.schedules.insert(url.to_owned(),(due,hold));
                    }
                }
            }
            return;
        }
        if bytes.starts_with(b"MIGRATION_FOCUS_EXIT\t"){
            if !stderr&&!truncated{
                if let Ok(raw)=std::str::from_utf8(bytes){
                    if let Some(exit)=blackchpok_point_edit::native_migration_pipeline::BlackchpokFocusExit::blackchpok_parse(raw.trim_end_matches('\r')){
                        if self.focus_exit.is_none_or(|previous|exit.attempt>=previous.attempt){self.focus_exit=Some(exit);}
                    }
                }
            }
            return;
        }
        if bytes.starts_with(b"UI_FILE_"){
            if !stderr&&!truncated{
                if let Ok(raw)=std::str::from_utf8(bytes){self.file_event(raw.trim_end_matches('\r'));}
            }
            return;
        }
        let raw=String::from_utf8_lossy(bytes);
        let mut text=raw.trim_end_matches('\r').chars().map(|c|if c.is_control()&&c!='\t'{'�'}else{c}).collect::<String>();
        if !stderr&&!truncated{

            match text.as_str(){
                "CONFIGURED_GEMINI\tfree-tier-attestation-present; live catalog required"=>{self.gemini_attested=Some(true);self.gemini_policy_blocked=false;},
                "CONFIGURED_GEMINI\tunavailable-or-free-tier-not-confirmed"=>{self.gemini_attested=Some(false);self.gemini_policy_blocked=false;},
                "CONFIGURED_GEMINI\tblocked-account-key-policy"=>{self.gemini_attested=Some(false);self.gemini_policy_blocked=true;},
                _=>{}
            }
            if let Some(value)=text.strip_prefix("UI_LOCAL_KV\tgpu="){
                self.local.kv_gpu=value.parse().ok();
            }
            if let Some(value)=text.strip_prefix("UI_LOCAL_PROFILE\tgpu_layers="){
                self.local.gpu_layers=value.parse().ok().filter(|n|(-1..=65536).contains(n));
            }
            if let Some(row)=text.strip_prefix("UI_LOCAL_STATE\t"){
                let mut fields=row.splitn(2,'\t');
                let state=match fields.next(){
                    Some("loading")=>Some(ModelState::Loading),Some("generating")=>Some(ModelState::Generating),
                    Some("response")=>Some(ModelState::Response),Some("failed")=>Some(ModelState::Failed),_=>None};
                if let Some(state)=state{
                    self.local.state=state;self.local.last=Some(Instant::now());
                    if state==ModelState::Loading{self.local.gpu_layers=None;self.local.kv_gpu=None;}
                    self.local.progress=None;self.local.progress_at=None;
                    self.local.detail=fields.next().unwrap_or("").to_owned();
                    if state==ModelState::Failed{self.local.errors=self.local.errors.saturating_add(1);}
                    if state==ModelState::Response{self.local.replies=self.local.replies.saturating_add(1);}
                }
            }
            if let Some(row)=text.strip_prefix("UI_LOCAL_PROGRESS\t"){
                let n=|key|field(row,key).and_then(|v|v.parse::<u32>().ok());
                let ms=field(row,"elapsed_ms=").and_then(|v|v.parse::<u64>().ok());
                if let (Some(ready),Some(total),Some(generated),Some(budget),Some(ms))=(n("prompt_ready="),n("prompt_total="),n("generated="),n("budget="),ms){
                    if self.local.state==ModelState::Generating&&total>0&&ready<=total&&budget>0&&generated<=budget&&(generated==0||ready==total){
                        let valid=self.local.progress.is_none_or(|(r,t,g,b,old_ms)|total==t&&budget==b&&ready>=r&&generated>=g&&ms>=old_ms);
                        if valid{self.local.progress=Some((ready,total,generated,budget,ms));self.local.progress_at=Some(Instant::now());self.local.last=self.local.progress_at;}
                    }
                }
            }
            if let Some(row)=text.strip_prefix("LOCAL_RUNTIME\t"){
                if let (Some(address),Some(context))=(field(row,"address="),field(row,"context=").and_then(|v|v.parse::<u32>().ok()).filter(|n|*n>0)){
                    self.local.address=address.to_owned();self.local.context=Some(context);
                }
            }
            if let Some(row)=text.strip_prefix("LOCAL_INFERENCE "){
                if let (Some(p),Some(o),Some(ms))=(field(row,"prompt_tokens=").and_then(|n|n.parse::<u64>().ok()),
                    field(row,"output_tokens=").and_then(|n|n.parse::<u64>().ok()),field(row,"completion_request_ms=").and_then(|n|n.parse::<u64>().ok())){
                    self.local.prompt=self.local.prompt.saturating_add(p);self.local.output=self.local.output.saturating_add(o);
                    self.local.last_ms=Some(ms);self.local.rate=field(row,"output_tokens_per_second=").and_then(finite_rate);
                }
            }
            if let Some(failure)=text.strip_prefix("LOCAL_REQUEST\t").and_then(RequestFailure::parse){
                // These are individual failed/cancelled inference requests,
                // not the outer operation's error count. A retry can recover.
                if failure.outcome=="Cancelled"{self.local.request_cancelled=self.local.request_cancelled.saturating_add(1);}
                else{self.local.request_failures=self.local.request_failures.saturating_add(1);}
                self.local.last_request_failure=Some(failure);
            }
            if let Some(row)=text.strip_prefix("LOCAL_BACKEND_TIMINGS "){
                self.local.cached=field(row,"prompt_cached=").and_then(|n|n.parse().ok());
                self.local.prefill=field(row,"prefill_ms=").and_then(|n|n.parse().ok());
                self.local.decode=field(row,"decode_ms=").and_then(|n|n.parse().ok());
            }
            if text=="MIGRATION_STOPPED\treason=operator\tevidence_retained=1\taccepted=0"{self.operator_stopped=true;}
            if text=="MIGRATION_PREFLIGHT\tguardian=verified"{self.guardian_verified=true;}
            if text.starts_with("MIGRATION_COMPILER_DEFERRED\t")||text.starts_with("MIGRATION_COMPILER_RECONNECT\t"){self.guardian_verified=false;}
            if text.starts_with("NATIVE_PREFLIGHT\tgeneration=completed\t")&&text.ends_with("\taccepted=0"){self.preflight_done=true;}
            if let Some(row)=text.strip_prefix("UI_CLOUD_MODEL\t"){
                let fields:Vec<_>=row.split('\t').collect();
                if let [endpoint,model,kind,detail]=fields.as_slice(){
                    let state=match *kind{"catalog"=>Some(ModelState::Unknown),"queued"=>Some(ModelState::Loading),"probe"=>Some(ModelState::Generating),"verified"=>Some(ModelState::Verified),
                        "failed"=>Some(ModelState::Failed),"held"|"cooldown"=>Some(ModelState::Held),"draft"=>Some(ModelState::Draft),
                        "point"=>Some(ModelState::Point),"calibrated"=>Some(ModelState::Calibrated),_=>None};
                    if let Some(state)=state.filter(|state|{
                        use blackchpok_point_edit::native_migration::{Endpoint,model_id};
                        endpoint.len()<=512&&Endpoint::parse(endpoint).is_ok_and(|e|!e.horde()&&e.url()==*endpoint)
                            &&model_id(model)&&(*state!=ModelState::Verified||detail.parse::<u64>().is_ok())
                    }){
                        let key=(endpoint.to_string(),model.to_string());
                        if self.models.contains_key(&key)||self.models.len()<MODEL_ROWS{
                            let m=self.models.entry(key).or_default();
                            m.state=state;m.last=Some(Instant::now());
                            if state!=ModelState::Held||m.detail=="no_eligible_work"{m.detail.clear();}
                            match state{
                                ModelState::Verified=>{m.replies=m.replies.saturating_add(1);m.latency_ms=detail.parse().ok();m.cooldown=None;m.last_verified=m.last;},
                                ModelState::Failed=>{
                                    m.errors=m.errors.saturating_add(1);m.detail=detail.to_string();m.last_verified=None;
                                    let reason=cloud_failure_reason(detail);
                                    m.last_failure=Some(reason);
                                    let count=m.failures_by_reason.entry(reason.0).or_default();
                                    *count=count.saturating_add(1);
                                },
                                ModelState::Generating=>{m.last_request_rate=None;m.cooldown=None;},
                                ModelState::Held if *kind=="cooldown"=>{
                                    m.last_verified=None;
                                    if let Some((ms,streak))=detail.split_once(' ').and_then(|(a,b)|Some((a.parse::<u64>().ok()?,b.parse::<u32>().ok()?))){
                                        if (1..=1_800_000).contains(&ms)&&(1..=16).contains(&streak){m.cooldown=Instant::now().checked_add(Duration::from_millis(ms)).map(|due|(due,streak));}
                                    }
                                },
                                ModelState::Held=>{
                                    m.last_verified=None;
                                    if *detail=="no_eligible_work"{m.detail="no_eligible_work".into();m.cooldown=None;}
                                },
                                ModelState::Draft|ModelState::Point=>{m.drafts=m.drafts.saturating_add(1);m.generation_rate=m.last_request_rate.take();m.cooldown=None;},
                                _=>(),
                            }
                        }else{self.model_overflow=self.model_overflow.saturating_add(1);}
                    }
                }
            }
            if let Some(row)=text.strip_prefix("UI_CLOUD_REQUEST\t"){
                let fields:Vec<_>=row.split('\t').collect();
                if let [endpoint,model,ms,input,output]=fields.as_slice(){
                    let key=(endpoint.to_string(),model.to_string());
                    if let (Some(m),Ok(ms))=(self.models.get_mut(&key),ms.parse::<u64>()){
                        m.requests=m.requests.saturating_add(1);m.request_ms=Some(ms);
                        if m.state==ModelState::Generating{m.state=ModelState::Unknown;}
                        m.last=Some(Instant::now());
                        m.last_request_rate=None;
                        if let (Ok(p),Ok(o))=(input.parse::<u64>(),output.parse::<u64>()){
                            if p<=10_000_000&&o<=10_000_000{
                                m.usage_samples=m.usage_samples.saturating_add(1);m.prompt=m.prompt.saturating_add(p);m.output=m.output.saturating_add(o);
                                if ms>0{m.last_request_rate=Some(o as f64*1000./ms as f64);m.last_measured_rate=m.last_request_rate;}
                            }
                        }
                    }
                }
            }
            if let Some(row)=text.strip_prefix("UI_CLOUD_CYCLE\t"){
                if let Some((endpoint,fenced))=row.split_once('\t'){
                    let (fenced,tag)=fenced.split_once('\t').unwrap_or((fenced,"-"));
                    if matches!(fenced,"true"|"false"){
                        self.recovery.remove(endpoint);
                        if fenced=="true"&&self.recovery.len()<MODEL_ROWS&&
                            blackchpok_point_edit::native_migration::Endpoint::parse(endpoint).is_ok_and(|e|!e.horde()&&e.url()==endpoint){
                            if let Some(reason)=["dns","tls","target","catalog","quota","temporary"].into_iter().find(|v|*v==tag){
                                self.recovery.insert(endpoint.to_owned(),reason);
                            }
                        }
                        for ((e,_),m) in self.models.iter_mut(){
                            if e!=endpoint{continue;}
                            if fenced=="true"||matches!(m.state,ModelState::Generating|ModelState::Loading){m.state=ModelState::Held;m.last=Some(Instant::now());m.last_verified=None;if m.detail=="no_eligible_work"{m.detail.clear();}}
                        }
                    }
                }
            }
            if let Some(row)=text.strip_prefix("PIPELINE\t"){
                let mut parts=row.splitn(3,'\t');
                if let (Some(phase),Some(pos),Some(path))=(parts.next(),parts.next(),parts.next()){
                    if let Some((index,total))=pos.split_once('/').and_then(|(a,b)|Some((a.parse::<usize>().ok()?,b.parse::<usize>().ok()?))){
                        if index>0&&index<=total&&!path.is_empty(){
                            if !matches!(phase,"AwaitingDraft"|"DraftRecovered"){self.active_file=Some((phase.to_owned(),index,total,path.to_owned()));}
                            if self.inventory==Some(total){
                                if let Some(file)=self.file_progress.get_mut(path).filter(|f|f.index==index){file.phase(phase);}
                                if phase=="InterfaceFailed"{self.interface_failures=self.interface_failures.saturating_add(1);}
                                if phase=="InterfaceReview"{self.interface_reviews=self.interface_reviews.saturating_add(1);}
                                if phase=="DependencyReview"{self.dependency_reviews=self.dependency_reviews.saturating_add(1);}
                                if phase=="MachineRepairDrafted"{self.machine_repairs=self.machine_repairs.saturating_add(1);}
                            }
                            if self.inventory==Some(total){
                                if matches!(phase,"Drafted"|"DraftRecovered"){self.draft_slots.entry(index).or_insert_with(||path.to_owned());}
                                if matches!(phase,"MetadataReady"|"Failed"|"Held"|"CompilerIncomplete"|"EvidenceHeld"|"DuplicateRepair"){
                                    self.processed.entry(index).or_insert_with(||path.to_owned());
                                }
                            }
                        }
                    }
                }
            }
            if let ["MIGRATION_CONTRACT",path,state,_, "accepted=0"]=text.split('\t').collect::<Vec<_>>().as_slice(){
                if let Some(file)=self.file_progress.get_mut(*path){
                    file.stages[2]=match *state{"Passed"=>FileDot::Passed,"Failed"=>FileDot::Failed,"Pending"=>FileDot::Held,_=>FileDot::Held};
                }
            }
            if let [kind,path,state,"accepted=0"]=text.split('\t').collect::<Vec<_>>().as_slice(){
                if matches!(*kind,"PUBLIC_WHOLE"|"PUBLIC_ASSEMBLY")&&self.file_progress.contains_key(*path){
                    self.cloud_checks.insert((*path).to_owned(),match *state{"Compiled"=>FileDot::Passed,"Failed"=>FileDot::Failed,_=>FileDot::Held});
                }
            }
            if text.starts_with("PIPELINE_ROUND\t")&&text.ends_with("\taccepted=0"){
                if let (Some(h),Some(f))=(field(&text,"held=").and_then(|n|n.parse().ok()),field(&text,"failed=").and_then(|n|n.parse().ok())){self.round_counts=Some((h,f));self.pending_drafts=field(&text,"pending=").and_then(|n|n.parse().ok());}
            }
            if text.starts_with("KNOWLEDGE_OFFLINE\t"){
                self.online_requested=false;
                (self.knowledge_fresh,self.knowledge_available)=(None,None);
            }
            if let Some(row)=text.strip_prefix("KNOWLEDGE_REFRESH\t"){
                let mut fields=row.split('\t');
                let fresh=fields.next().and_then(|v|v.strip_prefix("fresh=")?.parse::<usize>().ok());
                let available=fields.next().and_then(|v|v.strip_prefix("available=")?.parse::<usize>().ok());
                if matches!((fresh,available),(Some(f),Some(a)) if f<=a)
                    &&fields.next()==Some("public_reference_only")&&fields.next().is_none(){
                    self.online_requested=true;
                    (self.knowledge_fresh,self.knowledge_available)=(fresh,available);
                }
            }
            if let Some(n)=text.strip_prefix("Eligible Python source files: ").and_then(|v|v.parse().ok()){self.inventory=Some(n);}
            if text=="MIGRATION_IDLE_WATCH\tlocal_metadata_complete=1\taccepted=0"{self.idle_watch=true;}
            if let Some(row)=text.strip_prefix("PUBLIC_ASSEMBLY_REPAIR\t"){
                let mut parts=row.split('\t');let mut values=[0usize;3];let mut valid=true;
                for (slot,key) in values.iter_mut().zip(["compiled=","failed=","held="]){
                    if let Some(n)=parts.next().and_then(|v|v.strip_prefix(key)).and_then(|v|v.parse().ok()){*slot=n;}else{valid=false;break;}
                }
                if valid&&parts.next()==Some("accepted=0")&&parts.next().is_none(){self.assembly_repair=Some(values);}
            }
            if let Some(row)=text.strip_prefix("PUBLIC_WHOLE_SUMMARY\t"){
                let mut parts=row.split('\t');let mut values=[0usize;4];let mut valid=true;
                for (slot,key) in values.iter_mut().zip(["compiled=","failed=","held=","repaired="]){
                    if let Some(n)=parts.next().and_then(|v|v.strip_prefix(key)).and_then(|v|v.parse().ok()){*slot=n;}else{valid=false;break;}
                }
                if valid&&parts.next()==Some("accepted=0")&&parts.next().is_none(){self.whole=Some(values);}
            }
            if let Some(row)=text.strip_prefix("PUBLIC_ASSEMBLY_SUMMARY\t"){
                let keys=["compiled=","failed=","held=","incomplete=","reused="];
                let mut parts=row.split('\t');let mut values=[0usize;5];let mut valid=true;
                for (slot,key) in values.iter_mut().zip(keys){
                    if let Some(n)=parts.next().and_then(|v|v.strip_prefix(key)).and_then(|v|v.parse().ok()){*slot=n;}
                    else{valid=false;break;}
                }
                if valid&&parts.next()==Some("accepted=0")&&parts.next().is_none(){self.assembly=Some(values);}
            }
            if let Some(row)=text.strip_prefix("MIGRATION_CONTRACT_SUMMARY\t"){
                let keys=["passed=","failed=","pending=","held="];
                let mut parts=row.split('\t');let mut values=[0usize;4];let mut valid=true;
                for (slot,key) in values.iter_mut().zip(keys){
                    if let Some(n)=parts.next().and_then(|v|v.strip_prefix(key)).and_then(|v|v.parse().ok()){*slot=n;}
                    else{valid=false;break;}
                }
                if valid&&parts.next()==Some("accepted=0")&&parts.next().is_none(){self.contract=Some(values);}
            }
            if let Some(row)=text.strip_prefix("MODULE_IMPORT_SUMMARY\t"){
                let keys=["tracked=","ambiguous=","unresolved=","self_reference=","partial="];
                let mut parts=row.split('\t');let mut counts=[0usize;5];let mut valid=true;
                for (slot,key) in counts.iter_mut().zip(keys){
                    if let Some(n)=parts.next().and_then(|v|v.strip_prefix(key)).and_then(|v|v.parse().ok()){*slot=n;}
                    else{valid=false;break;}
                }
                if valid&&parts.next()==Some("accepted=0")&&parts.next().is_none(){self.imports=Some(counts);}
            }
            if let Some(n)=text.strip_prefix("MIGRATION_ROUND_RESUME\tattempt=").and_then(|v|v.parse::<u64>().ok()).filter(|n|*n>0){
                self.round=Some(n);
            }
            if let Some(n)=text.strip_prefix("MIGRATION_RETRY_WAIT\tseconds=").and_then(|v|v.parse::<u64>().ok()).filter(|n|*n>0){
                self.retry_wait=Some(n);
            }
            if text=="MIGRATION_HANDOFF_DEFERRED\tstorage_reserve"{self.handoff_deferred=true;}
            if let Some(row)=text.strip_prefix("MODULE_REVIEW_SUMMARY\t"){
                let keys=["sources=","declarations=","referenced=","needs_route=","ambiguous=","unmapped=","non_product=","partial=","incomplete=","unavailable=","unconfirmed_routes=","stale_routes="];
                let mut parts=row.split('\t');
                let mut values=[0usize;12];let mut valid=true;
                for (slot,key) in values.iter_mut().zip(keys){
                    if let Some(n)=parts.next().and_then(|v|v.strip_prefix(key)).and_then(|n|n.parse().ok()){*slot=n;}
                    else{valid=false;break;}
                }
                if valid&&parts.next()==Some("accepted=0")&&parts.next().is_none()
                    &&values[2..8].iter().try_fold(0usize,|a,&b|a.checked_add(b))==Some(values[1])
                    &&values[8].checked_add(values[9]).is_some_and(|n|n<=values[0]){
                    self.review=Some(values);
                }
            }
            if let Some(row)=text.strip_prefix("MIGRATION_IMPORT_PRIORITY\t"){
                let mut fields=row.split('\t');
                let mut values=[0usize;3];let mut valid=true;
                for (slot,key) in values.iter_mut().zip(["scanned=","unavailable=","edges="]){
                    if let Some(n)=fields.next().and_then(|v|v.strip_prefix(key)).and_then(|n|n.parse().ok()){*slot=n;}else{valid=false;break;}
                }
                if valid&&fields.next()==Some("accepted=0")&&fields.next().is_none()&&values[0].checked_add(values[1]).is_some(){
                    self.import_priority=Some(values);
                }
            }
            if let Some(row)=text.strip_prefix("MIGRATION_SCHEDULE\t"){
                let mut fields=row.split('\t');
                let exact=fields.next().and_then(|v|v.strip_prefix("exact=")).and_then(|n|n.parse::<usize>().ok());
                let stale=fields.next().and_then(|v|v.strip_prefix("stale=")).and_then(|n|n.parse::<usize>().ok());
                let unknown=fields.next().and_then(|v|v.strip_prefix("unknown=")).and_then(|n|n.parse::<usize>().ok());
                let fallback=fields.next().and_then(|v|v.strip_prefix("fallback=")).and_then(|n|n.parse::<bool>().ok());
                if let (Some(exact),Some(stale),Some(unknown),Some(fallback))=(exact,stale,unknown,fallback){
                    if fields.next()==Some("index=inventory_slot")&&fields.next()==Some("accepted=0")&&fields.next().is_none()
                        &&exact.checked_add(stale).and_then(|n|n.checked_add(unknown)).is_some()
                        &&(!fallback||(exact==0&&stale==0&&unknown==0)){
                        self.schedule=Some((exact,stale,unknown,fallback));
                    }
                }
            }
            if let Some(n)=text.strip_prefix("PIPELINE_ROUND\tattempt=").and_then(|v|v.split('\t').next()).and_then(|v|v.parse::<u64>().ok()).filter(|n|*n>0){
                self.round=Some(n);
            }
            if text.starts_with("PIPELINE_ROUND\t")||text.starts_with("PIPELINE_SUMMARY\t"){
                self.metadata_ready=text.split('\t').find_map(|v|v.strip_prefix("metadata_ready=").and_then(|n|n.parse().ok()));
                if text.split('\t').any(|v|v=="accepted=0"){self.accepted=Some(0); }
            }
            if let Some(phase)=text.strip_prefix("PIPELINE\t").and_then(|v|v.split('\t').next()){
                match phase{
                    "RepairFocused"|"RepairTraceContract"|"RepairFreshBase"|"RepairTypeFlow"|"RepairMinimalAlternative"|
                    "GenerateDirect"|"GenerateContractFirst"|"GenerateStructureFirst"|"GenerateCompact"=>self.strategy=Some(phase.to_owned()),
                    "ModelInvalidResponse"|"ModelContextFull"|"ModelTruncated"=>self.last_model_issue=Some(phase.to_owned()),
                    "DuplicateRepair"=>self.duplicates=self.duplicates.saturating_add(1),
                    _=>(),
                }
            }
            if text.starts_with("PIPELINE\tGenerating\t")||text.starts_with("PIPELINE\tCompiling\t")||text.starts_with("PIPELINE\tRepairing\t")||text.starts_with("MIGRATION_STAGE\t"){self.retry_wait=None;}
            if text.starts_with("MIGRATION_STAGE\t"){
                self.stage_queued=text.split('\t').find_map(|v|v.strip_prefix("queued=").and_then(|n|n.parse().ok()));
                self.compiler_deferred|=!text.split('\t').any(|v|v=="compiler_error=None");
            }
            if text.starts_with("MIGRATION_COMPILER_DEFERRED\t"){self.compiler_deferred=true;}
            if let Some(state)=text.strip_prefix("MIGRATION_MEMORY_PRESSURE\t"){
                if matches!(state,"Normal"|"Hold"|"Unknown"){self.memory_pressure=Some(state.to_owned());}
            }
            if let Some(row)=text.strip_prefix("MIGRATION_CPU_PACING\t"){
                match row.split('\t').next(){Some("active=true")=>self.cpu_paced=true,Some("active=false")=>self.cpu_paced=false,_=>()}
            }
            if let Some(value)=text.strip_prefix("MIGRATION_CPU_SAMPLE\tbusy_percent="){
                self.cpu_busy=value.strip_prefix("Some(").and_then(|v|v.strip_suffix(')')).and_then(|n|n.parse::<u8>().ok()).filter(|n|*n<=100);
            }
            if let Some(row)=text.strip_prefix("MIGRATION_GPU_SAMPLE\t"){
                let field=|name:&str|row.split('\t').find_map(|v|v.strip_prefix(name)).and_then(|v|v.strip_prefix("Some(")).and_then(|v|v.strip_suffix(')'));
                self.gpu_sample_seen=true;
                self.gpu_hot=row.split('\t').next()==Some("held=true");
                self.gpu_temp=field("temperature_c=").and_then(|v|v.parse::<u8>().ok()).filter(|n|*n<=125);
                self.gpu_free=field("free_mib=").and_then(|v|v.parse::<u64>().ok());
                self.gpu_busy=field("busy_percent=").and_then(|v|v.parse::<u8>().ok()).filter(|n|*n<=100);
            }
            if text.starts_with("MIGRATION_STORAGE_WAIT\t"){self.storage_wait=true;}
            if text.starts_with("MIGRATION_STORAGE_RESUMED\t"){self.storage_wait=false;}
            if text.starts_with("MIGRATION_COMPILER_RECONNECT\t"){
                self.compiler_deferred=true;self.compiler_reconnects=self.compiler_reconnects.saturating_add(1);
            }
            if text.starts_with("PIPELINE\tCompiling\t")||text.starts_with("MIGRATION_PREFLIGHT\tguardian=verified"){
                self.compiler_deferred=false;
            }
            if text.starts_with("PIPELINE\tChunkSaved\t"){self.parts_saved=self.parts_saved.saturating_add(1);}
            if text.starts_with("PIPELINE\tEvidenceHeld\t"){self.evidence_held=self.evidence_held.saturating_add(1);}
            if let Some(n)=text.strip_prefix("MIGRATION_HANDOFF_HELD\tinvalid_evidence=").and_then(|n|n.parse().ok()){self.handoff_invalid=Some(n);}
            if let Some(row)=text.strip_prefix("MIGRATION_HANDOFF\t"){
                let mut fields=row.splitn(3,'\t');
                if let (Some(n),Some("accepted=0"),Some(path))=(fields.next(),fields.next(),fields.next()){
                    if let Some(count)=n.strip_prefix("metadata_compiled=").and_then(|n|n.parse::<usize>().ok()){
                        self.handoff_count=Some(count);self.handoff_deferred=false;
                        self.handoff=Some(path.to_owned());
                    }
                }
            }
            if text.starts_with("LOCAL_DRAFT\t")||text.starts_with("PIPELINE\tDrafted\t")||text.starts_with("PUBLIC_MIGRATION\tProbe(PublicSaved {"){self.drafts=self.drafts.saturating_add(1);}
            if text.starts_with("PUBLIC_MIGRATION\tProbe(PublicPointSaved {"){self.point_drafts=self.point_drafts.saturating_add(1);}
            if text.starts_with("PUBLIC_MIGRATION\tProbe(PublicCalibrated {"){self.calibrations=self.calibrations.saturating_add(1);}
            if text.starts_with("DISCOVERY\tVerified {")||text.starts_with("KNOWLEDGE\tVerified {"){self.replies=self.replies.saturating_add(1);}
            if text.starts_with("METADATA\t")||text.starts_with("REPAIR_METADATA\t")||text.starts_with("PIPELINE\tMetadataReady\t")||text.starts_with("PUBLIC_METADATA\t"){self.compiler=self.compiler.saturating_add(1);}
            if text.starts_with("PIPELINE\tDuplicateRepair\t")||text.starts_with("PIPELINE\tFailed\t")||text.starts_with("LOCAL_FAILED\t")||text.starts_with("REPAIR_FAILED\t")||text.starts_with("PUBLIC_MIGRATION\tProbe(PublicFailed {")||text.starts_with("KNOWLEDGE\tFailed {")||text.starts_with("DISCOVERY\tFailed {")||text.starts_with("STORAGE_FAULT\t"){self.failures=self.failures.saturating_add(1);}
        }
        // Receipt-time UTC, not an invented provider-side timestamp.
        if !stderr&&!truncated&&["UI_LOCAL_STATE\t","UI_CLOUD_MODEL\t","PIPELINE\tMetadataReady\t","PIPELINE\tFailed\t","PIPELINE\tHeld\t","PIPELINE\tDrafted\t","MIGRATION_PREFLIGHT\t","NATIVE_PREFLIGHT\t","MIGRATION_COMPILER_DEFERRED\t"].iter().any(|prefix|text.starts_with(prefix)){
            if let Ok(now)=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH){
                if self.activity.len()>=ROWS{self.activity.pop_front();}
                self.activity.push_back((now.as_secs(),text.clone()));
            }
        }
        if truncated{text.push_str(" … [truncated]");}if stderr{text.insert_str(0,"[stderr] ");}
        self.lines=self.lines.saturating_add(1);if self.rows.len()>=ROWS{self.rows.pop_front();}self.rows.push_back(text);
    }
}

fn live_local_progress(ui:&mut egui::Ui,s:&LocalTelemetry,running:bool,uk:bool){
    if !running||s.state!=ModelState::Generating{return;}
    let tr=|en:&'static str,ua:&'static str|if uk{ua}else{en};
    if let Some((ready,total,generated,budget,ms))=s.progress{
        ui.label(format!("{}: {ready}/{total} · {}: {generated}/{budget} · {:.1} s",tr("Prompt processed","Контекст оброблено"),tr("Generated tokens","Згенеровано токенів"),ms as f64/1000.));
        if ms>0&&generated>0{
            ui.small(format!("{}: {:.2} tok/s",tr("Average including prompt","Середня з обробкою запиту"),generated as f64*1000./ms as f64));
        }
        if let Some(at)=s.progress_at{
            let age=at.elapsed().as_secs();
            if age>=30{ui.colored_label(ui.visuals().warn_fg_color,format!("{}: {age} s",tr("No decoder progress reported","Немає нових даних декодера")));}
        }
    }else if let Some(at)=s.last{
        ui.small(format!("{}: {} s",tr("Waiting for decoder progress","Очікування даних декодера"),at.elapsed().as_secs()));
    }
}

fn draw_telemetry(ui:&mut egui::Ui,s:&Snapshot,mode:Mode,running:bool,uk:bool,filter:&str){
    let tr=|en:&'static str,ua:&'static str|if uk{ua}else{en};
    if mode.inference(){
        ui.group(|ui|{
            ui.horizontal_wrapped(|ui|{
                ui.strong(tr("Local model · priority","Локальна модель · пріоритет"));
                let state=if running{s.local.state}else{ModelState::Unknown};
                ui.colored_label(state.color(ui),format!("● {}",state.label(uk)));
                if !running{ui.small(tr("Historical metrics","Історичні показники"));}
                if let Some(last)=s.local.last{ui.small(format!("{} {} s",tr("Last event","Остання подія"),last.elapsed().as_secs()));}
            });
            ui.horizontal_wrapped(|ui|{
                if !s.local.address.is_empty(){ui.label(&s.local.address);}
                if let Some(n)=s.local.context{ui.label(format!("{}: {n}",tr("Context","Контекст")));}
                ui.label(format!("{}: {}",tr("Responses","Відповіді"),s.local.replies));
                ui.label(format!("{}: {}",tr("Errors","Помилки"),s.local.errors));
                ui.label(format!("{}: {} / {}",tr("Measured input/output tokens","Виміряні вхідні/вихідні токени"),s.local.prompt,s.local.output));
                if let Some(n)=s.local.last_ms{ui.label(format!("{}: {:.2} s",tr("Last request","Останній запит"),n as f64/1000.));}
                if let Some(n)=s.local.rate{ui.label(format!("{n:.2} tok/s"));}
                if let Some(n)=s.local.cached{ui.label(format!("{}: {n}",tr("Cached tokens","Кешовані токени")));}
                if let Some(n)=s.local.prefill{ui.label(format!("Prefill: {n} ms"));}
                if let Some(n)=s.local.decode{ui.label(format!("Decode: {n} ms"));}
            });
            live_local_progress(ui,&s.local,running,uk);
            if !s.local.detail.is_empty(){ui.small(&s.local.detail);}
        });
        ui.horizontal_wrapped(|ui|{
            ui.label(if s.guardian_verified&&running{tr("BlackChpok Verification: preflight verified","BlackChpok Verification: передперевірка пройдена")}
                else if running&&mode==Mode::EmbeddedContinuous&&!s.compiler_deferred{tr("BlackChpok Verification: check pending at compilation","BlackChpok Verification: очікує етапу компіляції")}
                else{tr("BlackChpok Verification: preflight unconfirmed","BlackChpok Verification: передперевірка не підтверджена")});
            if mode==Mode::EmbeddedContinuous{ui.label(if s.preflight_done{tr("Native generation preflight observed","Нативна тестова генерація підтверджена")}else{tr("Native generation preflight pending","Нативна тестова генерація очікує")});}
        });
        if let Some((phase,index,total,path))=&s.active_file{
            ui.label(format!("{} {index}/{total} · {phase}",tr("Last file event","Остання подія файла")));
            ui.monospace(path);
        }
        if let Some((held,failed))=s.round_counts{ui.label(format!("{}: {held} / {failed}",tr("Last round held / failed","Останній прохід: відкладено / помилки")));}
    }
    if mode.discovery(){
        ui.strong(tr("Cloud models · last observed events","Хмарні моделі · останні підтверджені події"));
        ui.small(tr("A verified probe is not a live connection or an accepted translation. Token counts cover only responses reporting valid usage.","Тестова відповідь не є постійним підключенням чи прийнятим перекладом. Токени враховано лише для відповідей із коректним usage."));
        ui.label(format!("{}: {}",tr("Observed model identities","Моделі з подіями"),s.models.len()));
        if s.model_overflow>0{ui.small(format!("{}: {}",tr("UI row overflow events (not a worker limit)","Події переповнення таблиці (не ліміт агентів)"),s.model_overflow));}
        let query=filter.to_lowercase();
        egui::ScrollArea::vertical().id_salt("cloud-model-rows").max_height(290.).show(ui,|ui|{
            for ((endpoint,model),m) in &s.models{
                if !query.is_empty()&&!endpoint.to_lowercase().contains(&query)&&!model.to_lowercase().contains(&query){continue;}
                ui.group(|ui|{
                    ui.horizontal_wrapped(|ui|{
                        ui.strong(model);let state=if running{m.state}else{ModelState::Unknown};
                        ui.colored_label(state.color(ui),format!("● {}",state.label(uk)));
                        ui.small(m.rate_label(uk));
                        if let Some(last)=m.last{ui.small(format!("{} s",last.elapsed().as_secs()));}
                    });
                    ui.small(endpoint);
                    ui.horizontal_wrapped(|ui|{
                        ui.label(format!("{}: {}",tr("Verified probes","Перевірені запити"),m.replies));
                        ui.label(format!("{}: {}",tr("Drafts","Чернетки"),m.drafts));
                        ui.label(format!("{}: {}",tr("Errors","Помилки"),m.errors));
                        if let Some(ms)=m.latency_ms{ui.label(format!("{}: {ms} ms",tr("Probe latency","Час тестового запиту")));}
                        ui.label(format!("{}: {}",tr("Measured requests","Виміряні запити"),m.requests));
                        if let Some(ms)=m.request_ms{ui.label(format!("{}: {ms} ms",tr("Last request","Останній запит")));}
                        if m.usage_samples>0{ui.label(format!("{}: {} / {} ({}/{})",tr("Reported input/output tokens","Повідомлені вхідні/вихідні токени"),m.prompt,m.output,m.usage_samples,m.requests));}
                        else{ui.small(tr("Token usage unavailable","Токени не повідомлено"));}
                    });
                    if let Some(label)=m.cooldown_label(uk){ui.small(label);}
                    if m.detail=="no_eligible_work"{
                        ui.small(tr("No eligible public task for this model; no generation request sent",
                            "Немає доступного дозволеного публічного завдання для цієї моделі; запит генерації не надсилався"));
                    }else if !m.detail.is_empty(){ui.small(&m.detail);}
                });
            }
        });
    }
}

fn lock(s:&Mutex<Snapshot>)->std::sync::MutexGuard<'_,Snapshot>{s.lock().unwrap_or_else(|e|e.into_inner())}
fn drain(mut input:impl Read,state:&Mutex<Snapshot>,stderr:bool,ctx:&egui::Context){
    let mut buf=[0;4096];let mut row=Vec::new();let mut truncated=false;
    loop{match input.read(&mut buf){
        Ok(0)=>break,Ok(n)=>{
            let mut changed=false;
            for &b in &buf[..n]{
                if b==b'\n'{lock(state).line(&row,stderr,truncated);row.clear();truncated=false;changed=true;}
                else if row.len()<LINE{row.push(b);}else{truncated=true;}
            }
            // Consume every event immediately. Coalesce only presentation,
            // using the same cadence as the existing live monitor poll.
            if changed{ctx.request_repaint_after(TELEMETRY_REPAINT);}
        },Err(e) if e.kind()==io::ErrorKind::Interrupted=>continue,
        Err(_)=>{lock(state).line(b"Supervisor output read failed",true,false);break;}
    }}
    if !row.is_empty()||truncated{lock(state).line(&row,stderr,truncated);ctx.request_repaint();}
}
const STOP_TEXT:&[u8]=b"Operator requested stop.\n";
struct OwnedStop{path:PathBuf,modified:std::time::SystemTime}
fn stop_marker(p:&Path)->io::Result<OwnedStop>{
    let mut f=OpenOptions::new().write(true).create_new(true).open(p)?;
    f.write_all(STOP_TEXT)?;f.sync_all()?;drop(f);
    Ok(OwnedStop{path:p.to_owned(),modified:fs::symlink_metadata(p)?.modified()?})
}
impl OwnedStop{
    fn archive(self)->io::Result<()>{
        let p=&self.path;
        let m=fs::symlink_metadata(p)?;
        if !m.is_file()||m.len()!=STOP_TEXT.len() as u64||m.modified()?!=self.modified||fs::read(p)?!=STOP_TEXT{
            return Err(invalid("Stop marker changed; inspect before restart"));
        }
        // Retain evidence, never replace an older receipt.
        let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        let dir=p.with_file_name(format!(".native-stopped-{}-{stamp}",std::process::id()));
        fs::create_dir(&dir)?;
        fs::rename(p,dir.join(p.file_name().ok_or_else(||invalid("Missing marker name"))?))
    }
}
struct Job{mode:Mode,started:Instant,state:Arc<Mutex<Snapshot>>,stop:Arc<AtomicBool>,can_stop:bool,worker:thread::JoinHandle<()>,review_source:Option<super::github_progress::BlackchpokReviewSource>,final_review_submitted:bool,final_review_pending:bool}
impl Job{
    fn running(&self)->bool{!self.worker.is_finished()}
    fn blackchpok_review_due(&self,current:&super::github_progress::BlackchpokReviewSource)->bool{
        if self.review_source.as_ref()!=Some(current){return false;}
        self.running()||(!self.final_review_submitted&&!self.final_review_pending&&lock(&self.state).process_exited)
    }
    // Called before another private submission can replace the status.
    // A failed, cancelled or disconnected worker leaves the final turn
    // eligible for the publisher's existing bounded retry interval.
    fn blackchpok_finish_review(&mut self,in_flight:bool,status:super::github_progress::Status){
        use super::github_progress::Status;
        if self.final_review_pending&&!in_flight{
            self.final_review_pending=false;
            self.final_review_submitted=matches!(status,Status::Published|Status::NoCandidates);
        }
    }
}
fn launch(plan:Plan,ctx:&egui::Context)->io::Result<Job>{
    let state=Arc::new(Mutex::new(Snapshot{online_requested:plan.knowledge_curl.is_some(),..Snapshot::default()}));let stop=Arc::new(AtomicBool::new(false));
    let shared=state.clone();let cancel=stop.clone();let gui=ctx.clone();let mode=plan.mode;
    let can_stop=plan.marker.is_some();let started=Instant::now();
    let review_source=plan.review_source.clone();
    let worker=thread::Builder::new().name("native-migration-ui".into()).spawn(move||{
        let run=||->io::Result<bool>{
            let mut cmd=Command::new(&plan.exe);
            cmd.envs(&plan.prepared);
            if let Some(bridge)=plan.prepared.get("BLACKCHPOK_NATIVE_BRIDGE"){
                let dir=Path::new(bridge).parent().ok_or_else(||invalid("Missing bridge directory"))?;
                let path=std::env::var_os("PATH").unwrap_or_default();
                let paths=std::iter::once(dir.to_owned()).chain(std::env::split_paths(&path));
                cmd.env("PATH",std::env::join_paths(paths).map_err(|_|invalid("Runtime path"))?);
            }
            if plan.mode==Mode::EmbeddedContinuous{cmd.env_remove("CHPOK_LOCAL_API_KEY").env("BLACKCHPOK_MIGRATION_PROGRESS","1");}
            if let Some(key)=&plan.local_key{cmd.env("CHPOK_LOCAL_API_KEY",key);}
            // Explicit UI choice overrides inherited online settings.
            if let Some(curl)=&plan.knowledge_curl{
                cmd.env("BLACKCHPOK_MIGRATION_ONLINE_KNOWLEDGE","1").env("BLACKCHPOK_MIGRATION_CURL",curl);
            }else{cmd.env("BLACKCHPOK_MIGRATION_ONLINE_KNOWLEDGE","0");}
            cmd.args(&plan.args).current_dir(&plan.root).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
            #[cfg(windows)]{use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000);}
            if cancel.load(Ordering::Acquire){return Ok(false);}
            let mut child=cmd.spawn()?;
            let stdout=child.stdout.take().ok_or_else(||invalid("Missing stdout"))?;
            let stderr=child.stderr.take().ok_or_else(||invalid("Missing stderr"))?;
            thread::scope(|scope|{
                let a=scope.spawn(||drain(stdout,&shared,false,&gui));
                let b=scope.spawn(||drain(stderr,&shared,true,&gui));
                let mut sent=false;
                let result=loop{
                    if cancel.load(Ordering::Acquire)&&!sent{
                        sent=true;
                        if let Some(p)=&plan.marker{
                            let note=match stop_marker(p){Ok(marker)=>{lock(&shared).own_stop=Some(marker);"Stop marker written; waiting for operation.".into()},
                                Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>"Stop marker already exists.".into(),
                                Err(e)=>format!("Stop request failed: {e}")};
                            lock(&shared).line(note.as_bytes(),false,false);gui.request_repaint();
                        }
                    }
                    match child.try_wait(){Ok(Some(status))=>{
                        // Retain only fixed process-exit facts, not raw OS
                        // diagnostic text or arguments in copied telemetry.
                        let mut snapshot=lock(&shared);
                        snapshot.process_exited=true;
                        snapshot.exit_code=status.code();
                        break Ok(status.success());
                    },
                        Ok(None)=>thread::sleep(Duration::from_millis(100)),Err(e)=>break Err(e)}
                };
                let _=a.join();let _=b.join();result
            })
        };
        let result=run();let mut s=lock(&shared);if result.is_err(){s.own_stop=None;}s.success=matches!(&result,Ok(true));s.elapsed=Some(started.elapsed());
        s.blackchpok_finish_file_activity();
        s.outcome=Some(match result{Ok(true) if s.operator_stopped=>"Stopped by operator; evidence retained (not migration acceptance).".into(),
            Ok(true)=>"Process finished (not migration acceptance).".into(),
            Ok(false)=>"Process incomplete or stopped; review evidence.".into(),Err(e)=>format!("Process error: {e}")});
        gui.request_repaint();
    })?;
    Ok(Job{mode,started,state,stop,can_stop,worker,review_source,final_review_submitted:false,final_review_pending:false})
}

struct ProviderRow{endpoint:String,enabled:Option<bool>,history:Option<blackchpok_point_edit::native_discovery_state::History>,history_error:bool,activity:Option<VecDeque<blackchpok_point_edit::native_discovery_state::Activity>>,activity_error:bool}
fn provider_snapshot(root:&Path,profile_text:&str,routes_text:&str,change:Option<(String,bool)>,selected:Option<String>)->io::Result<Vec<ProviderRow>>{
    use blackchpok_point_edit::{native_discovery::parse_manifest,native_migration::Endpoint,
        native_public_migration::{api_enabled,set_api_enabled},native_discovery_state::{historical_snapshot,model_activity}};
    let private=profile(root,profile_text)?;
    // No approved list is a normal Discovery state, not an invalid path.
    // It grants no permission and must not allow a toggle or history action.
    if routes_text.is_empty(){
        if change.is_some()||selected.is_some(){return Err(invalid("No approved route list"));}
        return Ok(Vec::new());
    }
    let path=executable(routes_text)?;
    let mut raw=Vec::new();fs::File::open(path)?.take(1024*1024+1).read_to_end(&mut raw)?;
    let routes=parse_manifest(&raw).map_err(|_|invalid("Invalid approved route manifest"))?.iter().filter_map(blackchpok_point_edit::native_discovery::route_policy).collect::<Vec<_>>();
    if let Some((endpoint,enabled))=change{
        let endpoint=Endpoint::parse(&endpoint).map_err(|_|invalid("Invalid API endpoint"))?;
        set_api_enabled(&private,&routes,&endpoint,enabled)?;
    }
    Ok(routes.iter().map(|r|{
        let history=historical_snapshot(&private,&r.endpoint);
        let history_error=history.is_err();
        let endpoint=r.endpoint.url();
        let activity=if selected.as_deref()==Some(endpoint.as_str()){model_activity(&private,&r.endpoint).map(Some)}else{Ok(None)};
        let activity_error=activity.is_err();
        ProviderRow{endpoint,enabled:api_enabled(&private,&r.endpoint).ok(),history:history.ok().flatten(),history_error,activity:activity.ok().flatten(),activity_error}
    }).collect())
}

// Python MigrationProgress reference: progress, current file, six metric
// tiles and elapsed clock. Unknown evidence stays unknown, not zero or 100%.
fn coverage(s:&Snapshot)->Option<(usize,usize)>{
    match (s.metadata_ready,s.inventory){(Some(n),Some(total)) if total>0&&n<=total=>Some((n,total)),_=>None}
}
fn reviewed_route_line(endpoint:&str,rule:&str,parallel:&str,spacing:&str)->io::Result<String>{
    let e=blackchpok_point_edit::native_migration::Endpoint::parse(endpoint.trim()).map_err(|_|invalid("Invalid HTTPS API address"))?;
    if [rule,parallel,spacing].iter().any(|s|s.chars().any(char::is_control)){return Err(invalid("Invalid route fields"));}
    let row=format!("{}\t{}\t{}\t{}\n",e.url(),rule,parallel.trim(),spacing.trim());
    blackchpok_point_edit::blackchpok_discovery::blackchpok_parse_manifest(row.as_bytes()).map_err(|_|invalid("Review provider rule and documented request limits"))?;
    Ok(row)
}
fn clock(d:Duration)->String{
    let n=d.as_secs();format!("{:02}:{:02}:{:02}",n/3600,n/60%60,n%60)
}
// Match the Python monitor's visual hierarchy without changing scheduler
// semantics or manufacturing counters from screenshots.
// Python theme.py DARK/LIGHT values. Black preserves the native black theme.
#[derive(Clone,Copy)]
struct MonitorPalette{bg:egui::Color32,card:egui::Color32,border:egui::Color32,accent:egui::Color32,success:egui::Color32,fg:egui::Color32,dim:egui::Color32,error:egui::Color32,warn:egui::Color32,purple:egui::Color32}
fn monitor_palette(ui:&egui::Ui)->MonitorPalette{
    let c=egui::Color32::from_rgb;
    if !ui.visuals().dark_mode{
        MonitorPalette{bg:c(240,239,233),card:c(255,255,255),border:c(229,227,216),accent:c(180,83,43),success:c(30,127,69),fg:c(38,37,30),dim:c(111,109,94),error:c(192,57,43),warn:c(183,121,31),purple:c(124,92,191)}
    }else{
        let black=ui.visuals().panel_fill.r()<16;
        MonitorPalette{bg:if black{c(9,9,9)}else{c(24,30,40)},card:if black{c(23,23,27)}else{c(34,42,54)},border:if black{c(58,58,64)}else{c(67,82,102)},accent:c(112,239,181),success:c(126,223,153),fg:c(239,243,249),dim:c(192,205,222),error:c(255,125,139),warn:c(255,201,112),purple:c(195,181,255)}
    }
}
// Like Python AutonomousPanel (bd=0, highlightthickness=0), the
// dock has no exterior border or transparent gutter. Internal cards keep
// their own reference strokes; the resize handle remains interactive.
fn monitor_dock_frame(background:egui::Color32)->egui::Frame{
    egui::Frame::NONE.fill(background)
}
fn monitor_green(ui:&egui::Ui)->egui::Color32{monitor_palette(ui).success}
/// Keep local migration and cloud-only activity distinguishable. This is
/// a presentation projection, not a change to worker ownership or Stop.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum BlackchpokMonitorState{Cancelling,Preparing,Stopping,Local,CloudOnly,Stopped}
fn blackchpok_monitor_state(preparing:bool,cancelling:bool,stopping:bool,local:bool,cloud:bool)->BlackchpokMonitorState{
    use BlackchpokMonitorState::*;
    if preparing&&cancelling{Cancelling}else if preparing{Preparing}else if stopping{Stopping}
    else if local{Local}else if cloud{CloudOnly}else{Stopped}
}
impl BlackchpokMonitorState{
    fn blackchpok_label(self,uk:bool)->&'static str{
        use BlackchpokMonitorState::*;
        match (self,uk){
            (Cancelling,true)=>"Скасування підготовки",(Cancelling,false)=>"Cancelling preparation",
            (Preparing,true)=>"Підготовка",(Preparing,false)=>"Preparing",
            (Stopping,true)=>"Зупинка",(Stopping,false)=>"Stopping",
            (Local,true)=>"Локальне перенесення працює",(Local,false)=>"Local migration running",
            (CloudOnly,true)=>"Локальне перенесення зупинено · хмарний процес активний",
            (CloudOnly,false)=>"Local migration stopped · cloud worker active",
            (Stopped,true)=>"Зупинено",(Stopped,false)=>"Stopped",
        }
    }
    fn blackchpok_color(self,ui:&egui::Ui)->egui::Color32{
        match self{
            Self::Local=>monitor_green(ui),
            Self::Stopped=>monitor_palette(ui).dim,
            _=>ui.visuals().warn_fg_color,
        }
    }
}
fn monitor_card(ui:&mut egui::Ui,bordered:bool,body:impl FnOnce(&mut egui::Ui)){
    let p=monitor_palette(ui);
    egui::Frame::new().fill(p.card).stroke(if bordered{egui::Stroke::new(1.,p.border)}else{egui::Stroke::NONE})
        .corner_radius(0.).inner_margin(egui::Margin::same(6)).show(ui,|ui|{
        ui.set_min_width(ui.available_width());
        body(ui);
    });
}
fn monitor_link(ui:&mut egui::Ui,label:&str)->egui::Response{
    ui.add(egui::Button::new(egui::RichText::new(label).size(13.).color(monitor_palette(ui).accent)).frame(false))
}
// Keep clipboard feedback local to the action, with the same transient
// acknowledgement pattern as the existing code-copy control.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum CopyFeedback{Copied,Requested,Failed,Empty}
impl CopyFeedback{
    fn label(self,uk:bool)->&'static str{
        match (self,uk){
            (Self::Copied,true)=>"✓ Скопійовано",(Self::Copied,false)=>"✓ Copied",
            (Self::Requested,true)=>"Запит на копіювання передано",(Self::Requested,false)=>"Copy requested",
            (Self::Failed,true)=>"Не вдалося скопіювати",(Self::Failed,false)=>"Copy failed",
            (Self::Empty,true)=>"Немає даних для копіювання",(Self::Empty,false)=>"Nothing to copy",
        }
    }
}
const COPY_FEEDBACK_TIME:Duration=Duration::from_millis(2500);
fn copy_feedback_remaining(at:Instant,now:Instant)->Option<Duration>{
    COPY_FEEDBACK_TIME.checked_sub(now.checked_duration_since(at)?).filter(|d|!d.is_zero())
}
fn copy_payload(text:String,write:impl FnOnce(String)->CopyFeedback)->CopyFeedback{
    if text.is_empty(){CopyFeedback::Empty}else{write(text)}
}
fn platform_copy(ctx:&egui::Context,text:String)->CopyFeedback{
    // Windows exposes a synchronous result through the already locked
    // clipboard backend. Do not read the clipboard or log its content.
    #[cfg(windows)]
    {
        let _=ctx;
        if arboard::Clipboard::new().and_then(|mut c|c.set_text(text)).is_ok(){
            CopyFeedback::Copied
        }else{CopyFeedback::Failed}
    }
    // Preserve eframe's native selection ownership / Wayland integration.
    // Egui acknowledges the request, not the eventual platform write.
    #[cfg(not(windows))]
    {
        ctx.copy_text(text);
        CopyFeedback::Requested
    }
}
fn copy_action(ui:&mut egui::Ui,label:&str,uk:bool,text:impl FnOnce()->String){
    let response=ui.button(label);
    let id=response.id.with("copy-feedback");
    let now=Instant::now();
    if response.clicked(){
        let outcome=copy_payload(text(),|value|platform_copy(ui.ctx(),value));
        ui.ctx().data_mut(|d|d.insert_temp(id,(outcome,now)));
    }
    let feedback=ui.ctx().data(|d|d.get_temp::<(CopyFeedback,Instant)>(id));
    if let Some((outcome,at))=feedback{
        if let Some(remaining)=copy_feedback_remaining(at,now){
            let color=match outcome{
                CopyFeedback::Copied=>monitor_palette(ui).success,
                CopyFeedback::Requested=>monitor_palette(ui).accent,
                CopyFeedback::Failed=>ui.visuals().error_fg_color,
                CopyFeedback::Empty=>ui.visuals().warn_fg_color,
            };
            ui.colored_label(color,outcome.label(uk));
            ui.ctx().request_repaint_after(remaining);
        }else{ui.ctx().data_mut(|d|d.remove::<(CopyFeedback,Instant)>(id));}
    }
}
// Use eframe's platform clipboard events, preserving the TextEdit selection
// and undo path. Password fields allow paste but never copy their contents.
fn edit_context(response:egui::Response,uk:bool,secret:bool,editable:bool)->egui::Response{
    response.context_menu(|ui|{
        if !secret&&ui.button(if uk{"Копіювати"}else{"Copy"}).clicked(){
            response.request_focus();ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestCopy);ui.close();
        }
        if ui.add_enabled(editable,egui::Button::new(if uk{"Вставити"}else{"Paste"})).clicked(){
            response.request_focus();ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);ui.close();
        }
    });
    response
}
fn monitor_action(ui:&mut egui::Ui,label:&str,enabled:bool,start:bool)->egui::Response{
    let width=if ui.available_width()<205.{76.}else{96.};
    let response=ui.add_enabled(enabled,egui::Button::new(egui::RichText::new(format!("    {label}")).size(14.)).min_size(egui::vec2(width,30.)));
    #[cfg(test)]
    ui.ctx().data_mut(|d|d.insert_temp(egui::Id::new(("monitor-action",start)),(response.rect,response.enabled())));
    let center=egui::pos2(response.rect.left()+10.,response.rect.center().y);
    let color=ui.style().interact(&response).fg_stroke.color;
    let stroke=egui::Stroke::new(1.2,color);
    if start{
        let points=[center+egui::vec2(-3.,-5.),center+egui::vec2(5.,0.),center+egui::vec2(-3.,5.)];
        ui.painter().add(egui::Shape::closed_line(points.to_vec(),stroke));
    }else{ui.painter().rect_stroke(egui::Rect::from_center_size(center,egui::vec2(9.,9.)),0.,stroke,egui::StrokeKind::Inside);}
    response
}
fn processed_coverage(s:&Snapshot)->Option<(usize,usize)>{
    s.inventory.filter(|n|*n>0&&s.processed.len()<=*n).map(|n|(s.processed.len(),n))
}
fn monitor_section(ui:&mut egui::Ui,label:&str){
    ui.label(egui::RichText::new(label).size(13.).strong().color(monitor_palette(ui).dim));
}
fn compact_cloud_cards(ui:&mut egui::Ui,s:&Snapshot,running:bool,uk:bool,filter:&str){
    let tr=|en:&'static str,ua:&'static str|if uk{ua}else{en};
    let q=filter.to_lowercase();
    let observed_now=Instant::now();
    let mut groups:BTreeMap<&str,Vec<(&str,&ModelRow)>>=BTreeMap::new();
    for ((endpoint,model),row) in &s.models{
        if q.is_empty()||endpoint.to_lowercase().contains(&q)||model.to_lowercase().contains(&q){
            groups.entry(endpoint.as_str()).or_default().push((model.as_str(),row));
        }
    }
    let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().map(|d|d.as_millis() as u64);
    for (endpoint,(due,hold)) in &s.schedules{
        if running&&(hold.is_some()||now.is_some_and(|n|n<*due))&&(q.is_empty()||endpoint.to_lowercase().contains(&q)){
            groups.entry(endpoint.as_str()).or_default();
        }
    }
    if groups.is_empty(){ui.small(tr("No model events to display","Ще немає подій моделей"));}
    for (endpoint,rows) in groups{
        let requests=rows.iter().fold(0u64,|n,(_,r)|n.saturating_add(r.requests));
        let replies=rows.iter().fold(0u64,|n,(_,r)|n.saturating_add(r.replies));
        let drafts=rows.iter().fold(0u64,|n,(_,r)|n.saturating_add(r.drafts));
        let errors=rows.iter().fold(0u64,|n,(_,r)|n.saturating_add(r.errors));
        let latest=rows.iter().max_by_key(|(_,r)|r.last);
        let active=rows.iter().filter(|(_,r)|r.state==ModelState::Generating).count();
        let fresh=rows.iter().filter(|(_,r)|s.fresh_cloud_reply(endpoint,r,running,observed_now)).count();
        if fresh>0{ui.ctx().request_repaint_after(Duration::from_secs(1));}
        let state=if !running{ModelState::Unknown}else if active>0{ModelState::Generating}else{latest.map_or(ModelState::Unknown,|(_,r)|r.state)};
        monitor_card(ui,false,|ui|{
            let title=egui::RichText::new(format!("● {endpoint} · {}",state.label(uk))).strong().color(state.color(ui));
            ui.label(title);
            if running{ui.small(format!("{}: {fresh}/{}",tr("Fresh verified replies (5 min)","Свіжі перевірені відповіді (5 хв)"),rows.len()));}
            if running&&active==0{
                use blackchpok_point_edit::native_discovery_state::Hold;
                if let Some((due,hold))=s.schedules.get(endpoint){
                    if let Some(reason)=hold{
                        ui.label(match reason{
                            Hold::Quota=>tr("Review quota","Перевірте квоту"),
                            Hold::Authorization=>tr("Review access","Перевірте доступ"),
                            Hold::Interrupted=>tr("Review interrupted request","Перевірте перерваний запит"),
                            Hold::Worker=>tr("Review worker failure","Перевірте збій виконавця"),
                        });
                    }else if let Some(n)=now.filter(|n|n<due){
                        if let Some(reason)=s.recovery.get(endpoint){
                            ui.label(match *reason{
                                "dns"=>tr("DNS resolution failed","Збій DNS"),
                                "tls"=>tr("TLS connection failed","Збій з’єднання TLS"),
                                "target"=>tr("Non-public address blocked","Заблоковано непублічну адресу"),
                                "catalog"=>tr("No usable catalog of free models","Немає придатного каталогу безкоштовних моделей"),
                                "quota"=>tr("Provider rate limit","Ліміт запитів провайдера"),
                                _=>tr("Temporary connection failure","Тимчасовий збій з’єднання"),
                            });
                        }
                        ui.small(format!("{} {} {}",tr("Next check in","Наступна перевірка через"),(due-n).div_ceil(1000),tr("s","с")));
                        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
                    }
                }
            }
            if rows.is_empty(){return;}
            for (model,r) in &rows{
                if !matches!(r.state,ModelState::Generating|ModelState::Verified|ModelState::Draft|ModelState::Point){continue;}
                let state=if running{r.state}else{ModelState::Unknown};
                ui.horizontal_wrapped(|ui|{
                    ui.colored_label(state.color(ui),format!("● {model} · {}",state.label(uk)));
                    ui.colored_label(ModelState::Draft.color(ui),r.rate_label(uk));
                });
            }
            egui::CollapsingHeader::new(tr("Model details","Деталі моделей")).id_salt(("monitor-provider",endpoint)).default_open(false).show(ui,|ui|{
                for (model,r) in &rows{
                    let state=if running{r.state}else{ModelState::Unknown};
                    ui.colored_label(state.color(ui),format!("● {model} · {}",state.label(uk)));
                    ui.small(format!("{} {} · {} {} · {} {}",tr("Requests","Запити"),r.requests,tr("Drafts","Чернетки"),r.drafts,tr("Errors","Помилки"),r.errors));
                    if let Some(ms)=r.request_ms{ui.small(format!("{}: {ms} ms",tr("Last request","Останній запит")));}
                    if r.usage_samples>0{ui.small(format!("{}: {} / {} ({}/{})",tr("Reported tokens","Повідомлені токени"),r.prompt,r.output,r.usage_samples,r.requests));}
                    else{ui.small(tr("Token usage unavailable","Токени не повідомлено"));}
                    if running&&r.replies>0{
                        ui.small(if s.fresh_cloud_reply(endpoint,r,running,observed_now){
                            tr("Fresh verified reply; not an online guarantee","Свіжа перевірена відповідь; не гарантія онлайн")
                        }else{tr("Historical verification; recheck needed","Історична перевірка; потрібна повторна")});
                    }
                    if let Some(label)=r.cooldown_label(uk){ui.small(label);}
                    if !r.detail.is_empty(){ui.small(&r.detail);}
                }
            });
            ui.small(format!("{} {} · {} {} · {} {} · {} {} · {} {}",tr("Models","Моделі"),rows.len(),tr("Requests","Запити"),requests,tr("Verified","Перевірені"),replies,tr("Drafts","Чернетки"),drafts,tr("Errors","Помилки"),errors));
        });
    }
    ui.small(tr("Last observed events, not proof of current online availability.","Останні підтверджені події, не доказ доступності зараз."));
}
fn critical_report(s:&Snapshot)->String{
    let mut out=format!("guardian_verified={} preflight_done={} compiler_deferred={} compiler_reconnects={} failures={} held_evidence={} local_errors={} storage_wait={} gpu_sample_seen={} gpu_hot={} metadata_ready={:?} accepted={:?}\n",
        s.guardian_verified,s.preflight_done,s.compiler_deferred,s.compiler_reconnects,s.failures,s.evidence_held,s.local.errors,s.storage_wait,s.gpu_sample_seen,s.gpu_hot,s.metadata_ready,s.accepted);
    if let Some(issue)=s.last_model_issue.as_deref().filter(|v|matches!(*v,"ModelInvalidResponse"|"ModelContextFull"|"ModelTruncated")){
        out.push_str(issue);out.push('\n');
    }
    out.push_str(&format!("failed_inference_requests={} cancelled_inference_requests={} dependency_review_events={} machine_repair_events={} import_priority={:?}\n",
        s.local.request_failures,s.local.request_cancelled,s.dependency_reviews,s.machine_repairs,s.import_priority));
    out.push_str(&format!("interface_review_events={} interface_failure_events={}\n",s.interface_reviews,s.interface_failures));
    if let Some(failure)=&s.local.last_request_failure{out.push_str("last_request_failure ");out.push_str(&failure.summary());out.push('\n');}
    for ((endpoint,model),row) in &s.models{
        if row.errors==0{continue;}
        // Only typed counters; remote names and messages can contain secrets.
        let _=(endpoint,model);
        out.push_str(&format!("cloud_model_error_count={} state={:?}",row.errors,row.state));
        if let Some((reason,http))=row.last_failure{
            out.push_str(&format!(" last_reason={reason}"));
            if let Some(code)=http{out.push_str(&format!(" http_status={code}"));}
        }
        if !row.failures_by_reason.is_empty(){
            out.push_str(" reasons=");
            for (i,(reason,n)) in row.failures_by_reason.iter().enumerate(){
                if i>0{out.push(',');}
                out.push_str(&format!("{reason}:{n}"));
            }
        }
        out.push('\n');
    }
    out
}
// Stable diagnostic references correlate rows without exporting arbitrary
// remote identifiers, private source paths, prompts or credentials.
fn diagnostic_id(value:&str)->String{
    blackchpok_point_edit::native_migration_compiler::sha256(value.as_bytes())[..16].to_owned()
}
fn diagnostic_provider(endpoint:&str)->&'static str{
    use blackchpok_point_edit::native_migration::Endpoint;
    let Ok(e)=Endpoint::parse(endpoint)else{return "invalid";};
    match e.host(){
        "ai-gateway.kilo.ai"=>"Kilo",
        "oai.endpoints.kepler.ai.cloud.ovh.net"=>"OVH",
        "generativelanguage.googleapis.com"=>"Gemini",
        "api-inference.modelscope.cn"=>"ModelScope","api.groq.com"=>"Groq",
        "api.sambanova.ai"=>"SambaNova","integrate.api.nvidia.com"=>"NVIDIA",
        "openrouter.ai"=>"OpenRouter","api.llm7.io"=>"LLM7","synap402.com"=>"Synap402",
        _=>"other",
    }
}
fn diagnostic_snapshot(out:&mut String,s:&Snapshot,elapsed:Duration,running:bool){
    use std::fmt::Write as _;
    let l=&s.local;
    let _=writeln!(out,"process_exited={} exit_code={:?} operator_stopped={} process_success={}",s.process_exited,s.exit_code,s.operator_stopped,s.success);
    if let Some(exit)=s.focus_exit{let _=writeln!(out,"{}",exit.blackchpok_encode());}
    let _=writeln!(out,"running={running} elapsed_s={} inventory={:?} processed={} verified_draft_slots={} drafts={} point_drafts={} saved_chunks={} metadata={:?} accepted={:?} replies={} failures={} round={:?} round_held_failed={:?} pending={:?}",
        elapsed.as_secs(),s.inventory,s.processed.len(),s.draft_slots.len(),s.drafts,s.point_drafts,s.parts_saved,s.metadata_ready,s.accepted,s.replies,s.failures,s.round,s.round_counts,s.pending_drafts);
    let _=writeln!(out,"local state={:?} context={:?} gpu_layers={:?} kv_gpu={:?} replies={} errors={} prompt_tokens={} output_tokens={} last_ms={:?} last_measured_tok_s={:?} cached={:?} prefill={:?} decode={:?} progress_ready_total_generated_budget_ms={:?}",
        l.state,l.context,l.gpu_layers,l.kv_gpu,l.replies,l.errors,l.prompt,l.output,l.last_ms,l.rate,l.cached,l.prefill,l.decode,l.progress);
    let _=writeln!(out,"hardware gpu_busy_pct={:?} gpu_temp_c={:?} vram_free_mib={:?} cpu_busy_pct={:?} cpu_paced={} memory_pressure={:?}",
        s.gpu_busy,s.gpu_temp,s.gpu_free,s.cpu_busy,s.cpu_paced,s.memory_pressure.as_deref().filter(|v|matches!(*v,"Normal"|"Hold"|"Unknown")));
    let _=writeln!(out,"knowledge fresh={:?} available={:?} online_requested={} compiler_checks={} queued={:?} contracts_pass_failed_pending_held={:?} whole={:?} assembly={:?} assembly_repair={:?} duplicates={} handoff_count={:?} handoff_invalid={:?} handoff_deferred={} retry_wait={:?}",
        s.knowledge_fresh,s.knowledge_available,s.online_requested,s.compiler,s.stage_queued,s.contract,s.whole,s.assembly,s.assembly_repair,s.duplicates,s.handoff_count,s.handoff_invalid,s.handoff_deferred,s.retry_wait);
    let _=writeln!(out,"cloud models={} model_overflow={} calibrations={} gemini_attested={:?} gemini_policy_blocked={}",
        s.models.len(),s.model_overflow,s.calibrations,s.gemini_attested,s.gemini_policy_blocked);
    for ((endpoint,model),row) in &s.models{
        let _=writeln!(out,"cloud_model provider={} endpoint_id={} model_id={} state={:?} requests={} usage_samples={} prompt_tokens={} output_tokens={} verified={} drafts={} errors={} probe_ms={:?} request_ms={:?} last_completed_tok_s_including_wait={:?} generation_tok_s_including_wait={:?} cooldown_remaining_ms={:?} no_eligible_work={} failure_reason={:?} reason_counts={:?}",
            diagnostic_provider(endpoint),diagnostic_id(endpoint),diagnostic_id(model),row.state,row.requests,row.usage_samples,row.prompt,row.output,row.replies,row.drafts,row.errors,row.latency_ms,row.request_ms,row.last_measured_rate,row.generation_rate,
            row.cooldown.map(|(due,_)|due.saturating_duration_since(Instant::now()).as_millis()),row.detail=="no_eligible_work",row.last_failure,row.failures_by_reason);
    }
    for (endpoint,(due,hold)) in &s.schedules{
        let _=writeln!(out,"schedule provider={} endpoint_id={} next_due_ms={due} hold={hold:?}",diagnostic_provider(endpoint),diagnostic_id(endpoint));
    }
    if let Some((_,index,total,path))=&s.active_file{
        let _=writeln!(out,"active_file index={index} total={total} source_id={}",diagnostic_id(path));
    }
    for (path,file) in &s.file_progress{
        if file.stages.iter().all(|v|*v==FileDot::Waiting)&&file.chunks.is_empty(){continue;}
        let _=writeln!(out,"file index={} source_id={} checks={:?} checkpoint_pct={} chunk_total={} observed_chunks={:?} exported={}",file.index,diagnostic_id(path),file.stages,file.percent(),file.chunk_total,file.chunks,file.export.is_some());
    }
    for ((path,blob,key),dot) in &s.cloud_points{
        let _=writeln!(out,"cloud_file source_id={} blob_id={} task_id={} state={dot:?}",diagnostic_id(path),diagnostic_id(blob),diagnostic_id(key));
    }
    out.push_str(&critical_report(s));
}
fn monitor_activity(ui:&mut egui::Ui,s:Option<&Snapshot>,uk:bool){
    monitor_section(ui,if uk{"ЖУРНАЛ ДІЙ · UTC"}else{"ACTIVITY LOG · UTC"});
    let rows=s.map(|s|s.activity.iter().rev().take(3).collect::<Vec<_>>()).unwrap_or_default();
    if rows.is_empty(){ui.small(if uk{"Ще немає подій"}else{"No events yet"});}
    for (at,row) in rows.into_iter().rev(){
        ui.horizontal_wrapped(|ui|{
            ui.label(egui::RichText::new(clock(Duration::from_secs(at%86400))).size(10.).color(monitor_palette(ui).dim));
            ui.label(egui::RichText::new(row).size(12.).color(monitor_green(ui)));
        });
    }
}
fn recent_model_events(ui:&mut egui::Ui,local:Option<&Snapshot>,cloud:Option<&Snapshot>,uk:bool){
    monitor_section(ui,if uk{"ОСТАННІ ПОДІЇ МОДЕЛЕЙ · UTC"}else{"RECENT MODEL EVENTS · UTC"});
    let mut events=local.into_iter().chain(cloud).flat_map(|s|s.activity.iter()).collect::<Vec<_>>();
    events.sort_by_key(|(at,_)|*at);
    for (at,row) in events.into_iter().rev().take(6){
        ui.label(egui::RichText::new(format!("{} · {row}",clock(Duration::from_secs(at%86400)))).size(12.).color(monitor_palette(ui).dim));
    }
}
// Read-only preview of a specific verified handoff file. Never launch a
// program, write into the repository or follow an arbitrary stdout path.
fn file_preview(root:&Path,private:&str,file:&FileProgress)->io::Result<String>{
    let (path,digest)=file.export.as_ref().ok_or_else(||invalid("No verified handoff"))?;
    let private=profile(root,private)?;
    let path=Path::new(path);
    let handoff=path.parent().ok_or_else(||invalid("Invalid handoff path"))?;
    let store=handoff.parent().ok_or_else(||invalid("Invalid draft path"))?;
    let rev=store.file_name().and_then(|n|n.to_str()).and_then(|n|n.strip_prefix("native-drafts-")).filter(|s|revision(s)).ok_or_else(||invalid("Invalid draft revision"))?;
    let _=rev;
    if !handoff.file_name().and_then(|n|n.to_str()).is_some_and(|n|n.starts_with("handoff-")&&n.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_')){
        return Err(invalid("Invalid handoff"));
    }
    let expected=format!("{:06}-{}.rs",file.index.checked_sub(1).ok_or_else(||invalid("Invalid source index"))?,file.blob);
    if path.file_name().and_then(|n|n.to_str())!=Some(expected.as_str())||store.parent()!=Some(private.as_path()){
        return Err(invalid("Unexpected handoff file"));
    }
    for p in [store,handoff,path]{
        let meta=fs::symlink_metadata(p)?;
        if meta.file_type().is_symlink(){return Err(invalid("Linked handoff refused"));}
        #[cfg(windows)]{use std::os::windows::fs::MetadataExt;if meta.file_attributes()&0x400!=0{return Err(invalid("Reparse point refused"));}}
    }
    if path.canonicalize()?.parent()!=Some(handoff.canonicalize()?.as_path())||!path.is_file(){return Err(invalid("Invalid handoff file"));}
    let mut raw=Vec::new();fs::File::open(path)?.take(4*1024*1024+1).read_to_end(&mut raw)?;
    if raw.len()>4*1024*1024||blackchpok_point_edit::native_migration_compiler::sha256(&raw)!=*digest{return Err(invalid("Handoff changed"));}
    String::from_utf8(raw).map_err(|_|invalid("Invalid UTF-8 handoff"))
}
// Keep rows in pinned inventory order even when generation changes state.
// The existing active-file status above the map continues to show live work.
fn file_has_activity(f:&FileProgress)->bool{
    f.stages.iter().any(|s|*s!=FileDot::Waiting)||!f.chunks.is_empty()||f.export.is_some()
}
fn file_map_rows<'a>(s:&'a Snapshot,cloud:Option<&Snapshot>)->Vec<(&'a String,&'a FileProgress)>{
    let cloud_files=cloud.into_iter().flat_map(|s|s.cloud_points.keys())
        .map(|(path,blob,_)|(path.as_str(),blob.as_str())).collect::<std::collections::BTreeSet<_>>();
    let mut rows=s.file_progress.iter().filter(|(path,f)|file_has_activity(f)
        ||cloud_files.contains(&(path.as_str(),f.blob.as_str()))
        ||s.cloud_checks.contains_key(path.as_str())).collect::<Vec<_>>();
    rows.sort_by_key(|(_,f)|f.index);
    rows
}
const HEAT_ROWS:usize=7;
const HEAT_CELL:f32=6.;
const HEAT_GAP:f32=2.;
const HEAT_HEIGHT:f32=HEAT_ROWS as f32*(HEAT_CELL+HEAT_GAP)-HEAT_GAP;
const HEAT_CARD_HEIGHT:f32=92.;
const HEAT_CARD_MIN_WIDTH:f32=245.;
const HEAT_CARD_MAX_WIDTH:f32=312.;
const HEAT_CARD_GAP:f32=5.;
fn heat_card_layout(width:f32)->(usize,f32){
    let columns=(((width+HEAT_CARD_GAP)/(HEAT_CARD_MIN_WIDTH+HEAT_CARD_GAP)).floor() as usize).clamp(1,4);
    let card_width=((width-HEAT_CARD_GAP*(columns-1) as f32)/columns as f32).clamp(1.,HEAT_CARD_MAX_WIDTH);
    (columns,card_width)
}
fn heat_columns(width:f32)->usize{
    (((width+HEAT_GAP)/(HEAT_CELL+HEAT_GAP)).floor() as usize).clamp(1,36)
}
fn heat_color(dot:FileDot)->egui::Color32{
    use FileDot::*;
    let (r,g,b)=match dot{
        Waiting=>(22,27,35),Active=>(47,129,247),Saved=>(187,128,9),
        Failed=>(248,81,73),Held=>(94,82,47),Passed=>(123,208,107),
    };
    egui::Color32::from_rgb(r,g,b)
}
// A cell is either an exact task or a documented contiguous group of tasks.
// Empty padding is decoration, not another completed or pending task.
fn heat_range(index:usize,tasks:usize,capacity:usize)->std::ops::Range<usize>{
    if tasks<=capacity{index.min(tasks)..(index+1).min(tasks)}
    else{index*tasks/capacity..(index+1)*tasks/capacity}
}
fn heat_group(states:&[(FileDot,String)])->FileDot{
    use FileDot::*;
    for dot in [Failed,Active,Held,Waiting,Saved,Passed]{
        if states.iter().any(|(state,_)|*state==dot){return dot;}
    }
    Waiting
}
fn heat_tooltip(states:&[(FileDot,String)],range:std::ops::Range<usize>,uk:bool)->String{
    use std::fmt::Write as _;
    let tr=|en:&'static str,ua:&'static str|if uk{ua}else{en};
    match states{
        []=>tr("Unused cell · no task or progress","Порожня клітинка · без завдання та прогресу").to_owned(),
        [(state,label)]=>format!("{label}: {}",state.label(uk)),
        _=>{
            let mut out=format!("{} {}–{} · {}: {}",tr("Grouped tasks","Група завдань"),range.start+1,range.end,tr("Overall state","Загальний стан"),heat_group(states).label(uk));
            for (state,label) in states.iter().take(8){let _=writeln!(out,"\n{label}: {}",state.label(uk));}
            if states.len()>8{let _=write!(out,"\n… +{}",states.len()-8);}
            out
        }
    }
}
/// One bilingual legend, drawn with exactly the same palette as the map.
/// Dark unused cells share the waiting color but are not work items.
fn blackchpok_heat_legend(uk:bool)->[(FileDot,&'static str);6]{
    use FileDot::*;
    if uk{[
        (Passed,"Зелений — перевірку етапу пройдено"),
        (Active,"Синій — виконується робота"),
        (Saved,"Жовтий — збережено, ще не перевірено"),
        (Failed,"Червоний — помилка"),
        (Held,"Коричневий — відкладено"),
        (Waiting,"Темний — очікує або клітинка порожня"),
    ]}else{[
        (Passed,"Green — checkpoint passed"),
        (Active,"Blue — work in progress"),
        (Saved,"Amber — saved, not verified yet"),
        (Failed,"Red — failed"),
        (Held,"Brown — held"),
        (Waiting,"Dark — waiting or unused cell"),
    ]}
}
fn blackchpok_heat_hover(ui:&mut egui::Ui,detail:&str,uk:bool){
    ui.label(detail);
    ui.separator();
    ui.strong(if uk{"Кольори живої карти"}else{"Live map colors"});
    for (dot,label) in blackchpok_heat_legend(uk){
        ui.horizontal(|ui|{
            let (rect,_)=ui.allocate_exact_size(egui::vec2(9.,9.),egui::Sense::hover());
            ui.painter().rect_filled(rect,1.,heat_color(dot));
            ui.painter().rect_stroke(rect,1.,egui::Stroke::new(0.5,ui.visuals().text_color()),egui::StrokeKind::Inside);
            ui.label(label);
        });
    }
    ui.small(if uk{"Точки показують етапи та фрагменти, не рядки коду. Зелений не означає прийняту інтеграцію всього файлу."}
        else{"Cells show checkpoints and parts, not code lines. Green does not mean the entire file is accepted."});
}
fn file_card_percent(file:&FileProgress)->usize{
    // Each final checkpoint is worth 25%; verified saved local chunks
    // provide partial evidence of the first checkpoint only.
    let partial=if file.stages[0]!=FileDot::Passed&&file.chunk_total>0{
        (25*file.chunks.values().filter(|s|**s==FileDot::Saved).count()/file.chunk_total).min(24)
    }else{0};
    (file.percent()+partial).min(if file.stages.iter().all(|s|*s==FileDot::Passed){100}else{99})
}
fn draw_file_map(ui:&mut egui::Ui,local:&Snapshot,cloud:Option<&Snapshot>,uk:bool,root:&Path,private:&str){
    let tr=|en:&'static str,ua:&'static str|if uk{ua}else{en};
    let rows=file_map_rows(local,cloud);
    if !rows.is_empty(){
    egui::CollapsingHeader::new(tr("Live file map","Жива карта файлів")).default_open(true).show(ui,|ui|{
        ui.small(tr("Green: verified · red: failed · blue: working · amber: saved · brown: held · dark: waiting or unused. Progress: checkpoints + saved local chunks.",
            "Зелений: перевірено · червоний: помилка · синій: робота · жовтий: збережено · коричневий: відкладено · темний: очікування або порожня клітинка. Прогрес: етапи + збережені фрагменти."));
        let mut grouped:BTreeMap<(&str,&str),Vec<FileDot>>=BTreeMap::new();
        if let Some(s)=cloud{
            for ((path,blob,_),dot) in &s.cloud_points{
                grouped.entry((path.as_str(),blob.as_str())).or_default().push(*dot);
            }
        }
        // Render only visible cards. Each has a stable height and inventory
        // identity; no hundreds of individual label widgets per frame.
        let (cards_per_row,card_width)=heat_card_layout((ui.available_width()-16.).max(1.));
        egui::ScrollArea::vertical().id_salt("live-file-map").max_height(220.)
            .show_rows(ui,HEAT_CARD_HEIGHT,rows.len().div_ceil(cards_per_row),|ui,visible|{
            for row in visible{
                ui.horizontal(|ui|{
                    ui.spacing_mut().item_spacing.x=HEAT_CARD_GAP;
                    for (path,file) in rows.iter().skip(row*cards_per_row).take(cards_per_row).copied(){
                ui.push_id(file.index,|ui|{
                    let (rect,card_hover)=ui.allocate_exact_size(egui::vec2(card_width.min(ui.available_width().max(1.)),HEAT_CARD_HEIGHT),egui::Sense::hover());
                    // Overlay widgets must not grow the virtual row's layout.
                    let mut card=ui.new_child(egui::UiBuilder::new().max_rect(rect));
                    let ui=&mut card;
                    let inner=rect.shrink(3.);
                    ui.painter().rect_filled(rect,3.,egui::Color32::from_rgb(14,17,23));
                    let title_color=egui::Color32::from_rgb(229,233,240);
                    let name=path.rsplit('/').next().unwrap_or(path.as_str());
                    let target=name.strip_suffix(".py").unwrap_or(name);
                    let percent=file_card_percent(file);
                    let pct=if percent>0{format!("{percent}%")}else if file.chunks.values().any(|s|*s==FileDot::Saved){
                        tr("Under 1%","Менше 1%").to_owned()
                    }else{tr("Started","Розпочато").to_owned()};
                    let title_rect=egui::Rect::from_min_max(inner.min,egui::pos2((inner.right()-78.).max(inner.left()),inner.top()+15.));
                    ui.put(title_rect,egui::Label::new(egui::RichText::new(format!("{name} → {target}.rs")).small().color(title_color)).truncate())
                        .on_hover_ui(|ui|blackchpok_heat_hover(ui,&format!("{path}\n{}",tr("Target name is illustrative; canonical module mapping may differ.","Назва цілі умовна; канонічний модуль може відрізнятися.")),uk));
                    ui.put(egui::Rect::from_min_max(egui::pos2(title_rect.right(),inner.top()),egui::pos2(inner.right(),inner.top()+15.)),
                        egui::Label::new(egui::RichText::new(pct).small().strong().color(title_color)).truncate())
                        .on_hover_ui(|ui|blackchpok_heat_hover(ui,&format!("{path}\n{}: {percent}%",tr("Checkpoint progress","Прогрес контрольних етапів")),uk));
                    let mut tasks=Vec::with_capacity(file.chunk_total+8);
                    for (i,stage) in file.stages.iter().enumerate(){
                        let label=match i{0=>tr("Verified draft receipt","Доказ збереження чернетки"),1=>tr("Guardian metadata","Guardian: метадані"),
                            2=>tr("Reference contract","Контракт еталону"),_=>tr("Accepted integration","Прийнята інтеграція")};
                        tasks.push((*stage,label.to_owned()));
                    }
                    for i in 1..=file.chunk_total{
                        tasks.push((file.chunks.get(&i).copied().unwrap_or_default(),format!("{} {i}/{}",tr("Local part","Локальний фрагмент"),file.chunk_total)));
                    }
                    let points=grouped.get(&(path.as_str(),file.blob.as_str()));
                    if let Some(points)=points{
                        for (i,dot) in points.iter().enumerate(){
                            tasks.push((*dot,format!("{} {}",tr("Cloud task","Хмарне завдання"),i+1)));
                        }
                    }
                    if let Some(dot)=local.cloud_checks.get(path){
                        tasks.push((*dot,tr("Cloud candidate check","Перевірка хмарного кандидата").to_owned()));
                    }
                    let cols=heat_columns(inner.width());
                    let capacity=HEAT_ROWS*cols;
                    let origin=egui::pos2(inner.left(),inner.top()+16.);
                    // The cell/label tooltips own their own hit regions. Only
                    // use the card background response in the empty margins.
                    let mut cell_hovered=false;
                    for i in 0..capacity{
                        let range=heat_range(i,tasks.len(),capacity);
                        let states=&tasks[range.clone()];
                        let dot=heat_group(states);
                        let pos=origin+egui::vec2((i/HEAT_ROWS) as f32*(HEAT_CELL+HEAT_GAP),(i%HEAT_ROWS) as f32*(HEAT_CELL+HEAT_GAP));
                        let cell=egui::Rect::from_min_size(pos,egui::vec2(HEAT_CELL,HEAT_CELL));
                        ui.painter().rect_filled(cell,1.,heat_color(dot));
                        let response=ui.interact(cell,ui.id().with(("heat-cell",i)),egui::Sense::hover());
                        if response.hovered(){
                            cell_hovered=true;
                            let hint=heat_tooltip(states,range.clone(),uk);
                            response.on_hover_ui(|ui|blackchpok_heat_hover(ui,&format!("{path}\n{hint}"),uk));
                        }
                    }
                    let saved=file.chunks.values().filter(|s|**s==FileDot::Saved).count();
                    let status=format!("L {saved}/{} · C {} · {}/4",file.chunk_total,points.map_or(0,|v|v.len()),file.stages.iter().filter(|s|**s==FileDot::Passed).count());
                    let bottom=origin.y+HEAT_HEIGHT+1.;
                    let button_width=if file.export.is_some(){95.}else{0.};
                    ui.put(egui::Rect::from_min_max(egui::pos2(inner.left(),bottom),egui::pos2((inner.right()-button_width).max(inner.left()),inner.bottom())),
                        egui::Label::new(egui::RichText::new(status).small().color(title_color)).truncate())
                        .on_hover_ui(|ui|blackchpok_heat_hover(ui,&format!("{path}\n{}",tr("L: saved local parts · C: cloud tasks · passed checkpoints / 4","L: збережені локальні фрагменти · C: хмарні завдання · пройдені етапи / 4")),uk));
                    if !cell_hovered&&card_hover.hover_pos().is_some_and(|pos|{
                        // Exclude title/footer (including preview button).
                        pos.y>=origin.y&&pos.y<bottom
                    }){
                        card_hover.on_hover_ui(|ui|blackchpok_heat_hover(ui,path,uk));
                    }
                    if file.export.is_some(){
                        let label=if percent==100{tr("Open file","Відкрити файл")}else{tr("Preview .rs","Перегляд .rs")};
                        if ui.put(egui::Rect::from_min_max(egui::pos2(inner.right()-button_width,bottom),inner.right_bottom()),egui::Button::new(label).small())
                            .on_hover_text(tr("Verified read-only handoff; not automatic acceptance","Перевірений пакет лише для читання; не автоматичне приймання")).clicked(){
                            let preview=file_preview(root,private,file).map_err(|_|tr("Verified file unavailable or changed","Перевірений файл недоступний або змінений").to_owned());
                            ui.ctx().data_mut(|d|d.insert_temp(egui::Id::new("migration-file-preview"),(path.clone(),preview)));
                        }
                    }
                });
                    }
                });
            }
        });
    });
    }
    let id=egui::Id::new("migration-file-preview");
    if let Some((name,result))=ui.ctx().data(|d|d.get_temp::<(String,Result<String,String>)>(id)){
        let mut open=true;
        egui::Window::new(format!("{} · {name}",tr("Read-only Rust candidate","Rust-кандидат: лише читання"))).id(id.with("window")).open(&mut open).default_width(560.).show(ui.ctx(),|ui|{
            match result{Ok(mut code)=>{egui::ScrollArea::vertical().max_height(440.).show(ui,|ui|{ui.add(egui::TextEdit::multiline(&mut code).font(egui::TextStyle::Monospace).interactive(false).desired_width(f32::INFINITY));});},Err(e)=>{ui.label(e);}}
        });
        if !open{ui.ctx().data_mut(|d|d.remove::<(String,Result<String,String>)>(id));}
    }
}
fn metric_columns(width:f32)->usize{if width>=720.{6}else if width>=360.{3}else if width>=240.{2}else{1}}
fn progress_panel(ui:&mut egui::Ui,s:Option<&Snapshot>,elapsed:Option<Duration>,uk:bool,project:&str,mode:&str,controls:impl FnOnce(&mut egui::Ui)){
    let tr=|en:&'static str,ua:&'static str|if uk{ua}else{en};
    let p=monitor_palette(ui);
    let number=|v:Option<usize>|v.map(|n|n.to_string()).unwrap_or_else(||"—".into());
    monitor_card(ui,true,|ui|{
        ui.horizontal(|ui|{
            ui.label(egui::RichText::new(project).size(15.).color(p.fg));
            ui.add(egui::Label::new(egui::RichText::new(mode).size(13.)).truncate()).on_hover_text(mode);
        });
        let progress=s.and_then(processed_coverage);
        ui.horizontal(|ui|{
            let text=match progress{Some((n,total))=>format!("{} {n} / {total}",tr("Files processed","Оброблено файлів")),None=>tr("Files processed · —","Оброблено файлів · —").into()};
            ui.label(egui::RichText::new(text).size(16.).strong().color(p.fg));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                let value=progress.map(|(n,total)|format!("{:.1}%",n as f64*100./total as f64)).unwrap_or_else(||"—".into());
                ui.label(egui::RichText::new(value).size(18.).strong().color(p.success));
            });
        });
        let fraction=progress.map(|(n,total)|n as f32/total as f32).unwrap_or(0.);
        let (rect,response)=ui.allocate_exact_size(egui::vec2(ui.available_width().max(1.),7.),egui::Sense::hover());
        ui.painter().rect_filled(rect,0.,p.border);
        if fraction>0.{ui.painter().rect_filled(egui::Rect::from_min_size(rect.min,egui::vec2(rect.width()*fraction,rect.height())),0.,p.success);}
        response.on_hover_text(tr("Unique source slots with restored evidence or a terminal event, including held or failed. Not integration.","Унікальні файли з відновленими доказами або кінцевою подією, включно з помилками та відкладеними. Не інтеграція."));
        if let Some((phase,index,total,path))=s.and_then(|s|s.active_file.as_ref()){
            let ended=s.is_some_and(|v|v.process_exited);
            let prefix=if ended{tr("Last event · ","Остання подія · ")}else{""};
            ui.label(egui::RichText::new(format!("{prefix}{index}/{total} · {phase} · {path}")).size(14.).color(if ended{p.dim}else{p.accent}));
        }else if s.is_some_and(|v|v.outcome.is_none()){ui.label(egui::RichText::new(tr("Waiting for file data","Очікування даних про файли")).size(14.).color(p.accent));}
        let metrics=[
            (tr("Drafts","Чернетки"),number(s.map(|s|s.draft_slots.len())),p.accent),
            (tr("Builds (meta)","Збірки (meta)"),number(s.and_then(|s|s.metadata_ready)),p.success),
            (tr("Build failures / round","Збої проходу"),number(s.and_then(|s|s.round_counts).map(|(_,n)|n)),p.error),
            (tr("Held","Відкладено"),number(s.and_then(|s|s.round_counts).map(|(n,_)|n)),p.warn),
            (tr("Awaiting draft","Очікують чернетку"),number(s.and_then(|s|s.pending_drafts)),p.dim),
            (tr("Contracts passed","Контракти"),number(s.and_then(|s|s.contract).map(|v|v[0])),p.purple),
            (tr("Integrated","Інтегровано"),number(s.and_then(|s|s.accepted)),p.success),
        ];
        let columns=metric_columns(ui.available_width());
        for chunk in metrics.chunks(columns){
            ui.columns(columns,|cols|{
                for (column,(label,value,color)) in cols.iter_mut().zip(chunk){
                    egui::Frame::new().fill(p.bg).corner_radius(0.).inner_margin(egui::Margin::same(2)).show(column,|ui|{
                        ui.set_min_width(ui.available_width());
                        ui.vertical_centered(|ui|{
                            ui.label(egui::RichText::new(value).size(18.).strong().color(*color));
                            ui.label(egui::RichText::new(*label).size(13.).color(p.dim));
                        });
                    });
                }
            });
        }
        if let Some((n,total))=s.and_then(|s|s.accepted.zip(s.inventory)).filter(|(n,total)|*total>0&&n<=total){
            ui.label(egui::RichText::new(format!("{}: {n} / {total} ({:.1}%)",tr("Integrated modules","Інтегровано модулів"),n as f64*100./total as f64)).size(14.).color(p.dim));
        }
        egui::CollapsingHeader::new(egui::RichText::new(tr("Details","Деталі")).size(12.).color(p.accent)).id_salt("migration-progress-details").default_open(false).show(ui,|ui|{
        if let Some(d)=elapsed{ui.label(egui::RichText::new(format!("{}: {}",tr("Session","Сеанс"),clock(d))).size(14.).color(p.accent));}
            if let Some(s)=s{
                if let Some((n,total))=coverage(s){ui.label(format!("{}: {n}/{total}",tr("Metadata only","Лише meta")));}
                if let Some(round)=s.round{ui.label(format!("{}: {round}",tr("Round","Прохід")));}
                if let Some(path)=&s.handoff{ui.small(path);}
                ui.label(tr("Metadata and bounded contracts do not establish full parity.","Meta та обмежені контракти не доводять повну відповідність."));
            }else{ui.small(tr("No evidence yet","Доказів ще немає"));}
        });
        controls(ui);
    });
}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
enum SupervisorView{#[default] Monitor,Discovery,Activity,Settings}

// Read-only preflight. Never transfers authority or a launch plan to the renderer.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Preparation{Bootstrap,Checking,Launcher,Supervisor,Profile,Revision,Adapter,Model,Stopped,Invalid,Ready}
impl Preparation{
    fn inspect(c:&Config,root:&Path)->Self{
        if !c.approved&&env("BLACKCHPOK_MIGRATION_OPEN_PANEL")!="1"{
            #[cfg(windows)]
            if std::env::current_exe().is_ok_and(|exe|bootstrap_files(root,&exe).is_ok()){return Self::Bootstrap;}
            return Self::Launcher;
        }
        if !revision(&c.revision){return Self::Revision;}
        if executable(&c.exe).is_err(){return Self::Supervisor;}
        if profile(root,&c.profile).is_err(){return Self::Profile;}
        if executable(&c.native_model).is_err(){return Self::Model;}
        if !c.approved&&!c.automatic_start(root){return Self::Launcher;}
        match c.plan(root,Mode::EmbeddedContinuous){
            Ok(_)=>Self::Ready,
            Err(e)=>match e.to_string().as_str(){
                "Stop marker present; inspect previous run before removing it"=>Self::Stopped,
                "Matching reviewed native ABI adapter required; no HTTP fallback"=>Self::Adapter,
                "Select an absolute GGUF model path"=>Self::Model,
                _=>Self::Invalid,
            }
        }
    }
    fn reason(self,uk:bool)->Result<(),&'static str>{
        let tr=|en,ua|if uk{ua}else{en};
        Err(match self{
            Self::Ready|Self::Bootstrap=>return Ok(()),
            Self::Checking=>tr("Checking local launch settings…","Перевірка параметрів запуску…"),
            Self::Launcher=>tr("Native launcher preparation required","Потрібна підготовка нативного запуску"),
            Self::Supervisor=>tr("Supervisor executable unavailable","Виконуваний файл Supervisor недоступний"),
            Self::Profile=>tr("A separate private profile is required","Потрібен окремий приватний профіль"),
            Self::Revision=>tr("Missing or invalid pinned revision","Немає коректної зафіксованої ревізії"),
            Self::Adapter=>tr("Reviewed native adapter required","Потрібен перевірений нативний адаптер"),
            Self::Model=>tr("Local GGUF file unavailable","Локальний файл GGUF недоступний"),
            Self::Stopped=>tr("Previous stop marker requires review","Перевірте маркер попередньої зупинки"),
            Self::Invalid=>tr("Launch validation failed","Перевірку запуску не пройдено"),
        })
    }
}
// Only the installed IDE at its own build root may invoke the pinned bootstrap.
// Neither opening an arbitrary workspace nor getting an API response can select a script.
fn bootstrap_files(root:&Path,exe:&Path)->io::Result<()>{
    let root=root.canonicalize()?;
    if root!=Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize()?{return Err(invalid("Not the IDE build workspace"));}
    let exe=exe.canonicalize()?;
    let allowed=["blackchpok.exe","blackchpok_dx12.exe","blackchpok-menu.exe"];
    if !allowed.iter().any(|name|root.join("rust/native_menu/target/release").join(name)==exe) ||
        root.join("target/release").join(binary_name())!=root.join("target/release").join(binary_name()).canonicalize()?{
        return Err(invalid("Different native installation"));
    }
    for (relative,expected) in [
        ("tools/start_native_migration.ps1",include_bytes!("../../../tools/start_native_migration.ps1").as_slice()),
        ("rust/native_engine_bridge.c",include_bytes!("../../native_engine_bridge.c").as_slice())
    ]{
        let path=root.join(relative);
        if path.canonicalize()?!=path||fs::metadata(&path)?.len()!=expected.len() as u64||fs::read(path)?!=expected{
            return Err(invalid("Native bootstrap revision mismatch"));
        }
    }
    Ok(())
}
fn decode_prepared(root:&Path,line:&str)->io::Result<Config>{
    let row:Vec<_>=line.split('\t').collect();
    let cargo=match row.as_slice(){
        ["BC_NATIVE_READY_1",_,_,_,_,_,_,_,_,_,_,_,_,"END"]=>"",
        ["BC_NATIVE_READY_2",_,_,_,_,_,_,_,_,_,_,_,_,profile,"END"]=>*profile,
        _=>return Err(invalid("Malformed preparation response")),
    };
    if (!cargo.is_empty()&&(cargo.len()!=64||!cargo.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))))||
        row.iter().any(|v|v.len()>4096||v.chars().any(char::is_control)){
        return Err(invalid("Malformed preparation response"));
    }
    let hash=|v:&str|v.len()==64&&v.bytes().all(|b|b.is_ascii_hexdigit());
    if !revision(row[2])||!hash(row[5])||!matches!(row[7],"0"|"1")||
        !(row[6]=="auto"||row[6].parse::<u32>().is_ok())||
        !row[9].strip_prefix("sha256:").is_some_and(hash){
        return Err(invalid("Invalid native preparation identity"));
    }
    let mut c=Config::new(root);
    c.exe=root.join("target/release").join(binary_name()).display().to_string();
    c.profile=row[1].into();c.revision=row[2].into();c.native_model=row[3].into();
    c.curl=row[10].into();c.routes=row[11].into();c.refresh=row[12].into();
    c.cloud_with_continuous=env("BLACKCHPOK_MIGRATION_CLOUD_24_7")!="0";
    c.online_knowledge=env("BLACKCHPOK_MIGRATION_ONLINE_KNOWLEDGE")!="0";
    for (key,value) in [
        ("NATIVE_BRIDGE",row[4]),("NATIVE_BRIDGE_SHA256",row[5]),("NATIVE_GPU_LAYERS",row[6]),
        ("NATIVE_REQUIRE_GPU",row[7]),("GUARDIAN_DOCKER",row[8]),("GUARDIAN_IMAGE",row[9]),
        ("GUARDIAN_APPROVED","1"),("GUARDIAN_RUST","1"),("NATIVE_ABI_APPROVED","1")
    ]{c.prepared.insert(format!("BLACKCHPOK_{key}"),value.into());}
    // The optional profile is scoped to the exact approved image supplied
    // by the trusted bootstrap. Legacy descriptors carry no cargo grant.
    c.prepared.insert("BLACKCHPOK_GUARDIAN_CARGO_PROFILE".into(),cargo.into());
    let bridge=executable(row[4])?;
    if bridge.file_name().and_then(|n|n.to_str())!=Some("blackchpok_native_bridge.dll")
        ||fs::metadata(&bridge)?.len()>32*1024*1024
        ||blackchpok_point_edit::blackchpok_verification_compiler::sha256(&fs::read(bridge)?)!=row[5]{
        return Err(invalid("Adapter changed after preparation"));
    }
    executable(row[8])?;
    c.approved=true;
    c.plan(root,Mode::EmbeddedContinuous)?;
    Ok(c)
}
#[cfg(windows)]
fn prepare_embedded(root:&Path,stop:&AtomicBool,local_only:bool)->io::Result<Config>{
    use std::os::windows::process::CommandExt;
    bootstrap_files(root,&std::env::current_exe()?)?;
    let candidates=[
        PathBuf::from(env("ProgramFiles")).join("PowerShell/7/pwsh.exe"),
        PathBuf::from(env("LOCALAPPDATA")).join("Microsoft/PowerShell/7/pwsh.exe"),
        std::env::home_dir().unwrap_or_default().join(".cache/codex-runtimes/codex-primary-runtime/dependencies/native/powershell/pwsh.exe"),
        PathBuf::from(env("SystemRoot")).join("System32/WindowsPowerShell/v1.0/powershell.exe")
    ];
    let shell=candidates.iter().find(|p|p.is_absolute()&&p.is_file()).ok_or_else(||invalid("Missing PowerShell"))?;
    if stop.load(Ordering::Acquire){return Err(invalid("Cancelled"));}
    let plain=root.to_str().and_then(|s|s.strip_prefix(r"\\?\")).map(Path::new).unwrap_or(root);
    let job=blackchpok_point_edit::native_process::process_job::Job::new()?;
    let mut child=Command::new(shell).current_dir(plain).creation_flags(0x08000000)
        .args(["-NoProfile","-NonInteractive","-NoLogo","-File"]).arg(plain.join("tools/start_native_migration.ps1"))
        .arg("-PrepareForIde").arg(std::process::id().to_string()).args(local_only.then_some("-LocalOnly"))
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    if let Err(e)=job.attach(&child){let _=child.kill();let _=child.wait();return Err(e);}
    let out=child.stdout.take().ok_or_else(||invalid("Missing setup pipe"))?;
    let reader=thread::spawn(move||{
        let mut bytes=Vec::new();out.take(1024*1024).read_to_end(&mut bytes)?;Ok::<_,io::Error>(bytes)
    });
    let since=Instant::now();
    loop{
        if stop.load(Ordering::Acquire)||since.elapsed()>Duration::from_secs(600){
            let _=child.kill();let _=child.wait();return Err(invalid("Preparation interrupted"));
        }
        if let Some(status)=child.try_wait()?{
            if !status.success(){return Err(invalid("Native preparation failed"));}
            break;
        }
        thread::sleep(Duration::from_millis(120));
    }
    drop(job);
    let bytes=reader.join().map_err(|_|invalid("Preparation channel closed"))??;
    let last=bytes.split(|v|*v==b'\n').rfind(|s|!s.is_empty()).ok_or_else(||invalid("Missing preparation"))?;
    let line=std::str::from_utf8(last).map_err(|_|invalid("Invalid preparation encoding"))?;
    decode_prepared(root,line.trim_end_matches('\r'))
}
#[cfg(not(windows))]
fn prepare_embedded(_root:&Path,_stop:&AtomicBool,_local_only:bool)->io::Result<Config>{Err(invalid("Unsupported bootstrap"))}
struct Setup{stop:Arc<AtomicBool>,rx:mpsc::Receiver<io::Result<Config>>,started:Instant}
struct Preflight{root:PathBuf,config:Config,rx:Option<mpsc::Receiver<Preparation>>,state:Preparation}
#[derive(Default)]
struct DrawTiming{samples:u64,slow:u64,last_us:Option<u64>,max_us:u64}
impl DrawTiming{
    fn record(&mut self,elapsed:Duration){
        let us=elapsed.as_micros().min(u64::MAX as u128) as u64;
        self.samples=self.samples.saturating_add(1);
        self.last_us=Some(us);self.max_us=self.max_us.max(us);
        if us>33_333{self.slow=self.slow.saturating_add(1);}
    }
}
pub struct Panel{draw_timing:DrawTiming,pub open:bool,setup:Option<Setup>,preflight:Option<Preflight>,view:SupervisorView,config:Config,local:Option<Job>,discovery:Option<Job>,message:String,model_filter:String,follow_log:bool,providers:Vec<ProviderRow>,provider_rx:Option<mpsc::Receiver<io::Result<Vec<ProviderRow>>>>,provider_identity:Option<(String,String)>,provider_error:String,history_endpoint:Option<String>,activity_filter:String,route_draft:String,route_endpoint:String,route_rule:String,route_parallel:String,route_spacing:String,route_reviewed:bool,cloud_pending:bool,route_rx:Option<mpsc::Receiver<io::Result<PathBuf>>>,route_identity:Option<(String,String)>,route_error:String,provider_refresh:Option<Instant>,directory_auto:bool,directory_at:Option<Instant>,directory_identity:Option<String>,directory_rx:Option<mpsc::Receiver<io::Result<(Vec<String>,String)>>>,directory_hints:std::collections::BTreeSet<String>,directory_status:String,gemini_input:String,gemini_status:String,github_progress:super::github_progress::Publisher,blackchpok_private_review:super::github_progress::Publisher,blackchpok_review_root:PathBuf,blackchpok_review_key:Option<(PathBuf,String)>,blackchpok_review_setting_error:bool}
impl Panel{
    pub(crate) fn record_workspace_draw(&mut self,elapsed:Duration){self.draw_timing.record(elapsed);}
    fn diagnostics_report(&self)->String{
        use std::fmt::Write as _;
        let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().map(|v|v.as_secs());
        let mut report=format!("native migration diagnostic v2\ncaptured_unix_s={now:?} snapshots=per_lane; historical_states_are_not_live_guarantees\n");
        let _=writeln!(report,"local_running={} cloud_running={} route_configured={} route_error={} provider_error={} preparation_error={} cloud_auto={} directory_auto={} approved={} setup_pending={} cloud_pending={} configured_source_revision={:?}",
            self.lane_running(Mode::Local),self.lane_running(Mode::PublicWatch),!self.config.routes.is_empty(),!self.route_error.is_empty(),!self.provider_error.is_empty(),!self.message.is_empty(),self.config.cloud_with_continuous,self.directory_auto,self.config.approved,self.setup.is_some(),self.cloud_pending,
            Some(self.config.revision.as_str()).filter(|v|revision(v)));
        let model=Path::new(&self.config.native_model).file_name().and_then(|v|v.to_str()).unwrap_or("");
        let label=match model{
            "Qwen2.5-Coder-14B-Instruct-Q4_K_M.gguf"=>"Qwen2.5-Coder-14B-Instruct-Q4_K_M.gguf",
            "Qwen2.5-14B-Instruct-Q4_K_M.gguf"=>"Qwen2.5-14B-Instruct-Q4_K_M.gguf",
            _=>"other_or_unset",
        };
        let _=writeln!(report,"configured_local_model={label} model_id={} requested_output_tokens={:?} refresh_seconds={:?}",diagnostic_id(model),self.config.tokens.parse::<u32>().ok(),self.config.refresh.parse::<u64>().ok());
        for (lane,job) in [("local",&self.local),("cloud",&self.discovery)]{
            match job{
                Some(job)=>{
                    let s=lock(&job.state);
                    let _=writeln!(report,"{} lane={lane}",job.mode.flag());
                    diagnostic_snapshot(&mut report,&s,s.elapsed.unwrap_or_else(||job.started.elapsed()),job.running());
                },
                None=>{let _=writeln!(report,"lane={lane} not_started");}
            }
        }
        let current=self.provider_identity.as_ref()==Some(&(self.config.profile.clone(),self.config.routes.clone()));
        let hints_current=self.directory_identity.as_deref()==Some(self.config.profile.as_str());
        let _=writeln!(report,"discovery provider_snapshot_current={current} hints_current={hints_current} provider_refresh_age_s={:?} directory_refresh_age_s={:?} provider_rows={} directory_hints={} refresh_pending={} directory_pending={}",
            self.provider_refresh.map(|v|v.elapsed().as_secs()),self.directory_at.map(|v|v.elapsed().as_secs()),self.providers.len(),self.directory_hints.len(),self.provider_rx.is_some(),self.directory_rx.is_some());
        for row in &self.providers{
            let _=writeln!(report,"provider={} endpoint_id={} enabled={:?} history_error={} activity_error={} activity_count={:?}",
                diagnostic_provider(&row.endpoint),diagnostic_id(&row.endpoint),row.enabled,row.history_error,row.activity_error,row.activity.as_ref().map(|v|v.len()));
            if let Some(h)=&row.history{
                let _=writeln!(report,"provider_history cycles={} attempted={} verified={} rejected={} in_flight={} next_due_ms={} hold={:?}",h.cycles,h.attempted,h.verified,h.rejected,h.in_flight,h.next_due_ms,h.hold);
            }
        }
        for endpoint in &self.directory_hints{
            let policy=blackchpok_point_edit::native_migration::Endpoint::parse(endpoint).ok()
                .map(|e|blackchpok_point_edit::blackchpok_discovery::blackchpok_free_access(&e).label()).unwrap_or("rejected-invalid");
            let _=writeln!(report,"discovery_hint provider={} endpoint_id={} policy={policy}",diagnostic_provider(endpoint),diagnostic_id(endpoint));
        }
        let _=writeln!(report,"github_public_progress_enabled={} status={:?}",self.github_progress.enabled(),self.github_progress.status());
        let _=writeln!(report,"github_private_review_enabled={} status={:?} preference_error={}",self.blackchpok_private_review.enabled(),self.blackchpok_private_review.status(),self.blackchpok_review_setting_error);
        let _=writeln!(report,"ui_workspace_draw samples={} last_us={:?} max_us={} over_33ms={} scope=CPU-side_workspace_update_not_GPU_present",self.draw_timing.samples,self.draw_timing.last_us,self.draw_timing.max_us,self.draw_timing.slow);
        let _=writeln!(report,"ui_presentation renderer=Glow acceleration_request={} steady_repaint_trial={} vsync_requested=true",super::ui_presentation_mode(),std::env::var("BLACKCHPOK_UI_STEADY_FRAMES").as_deref()==Ok("1"));
        report.push_str("Privacy: raw logs, prompts, source code, arbitrary identifiers, full paths and credentials excluded. Unknown values are None; hashes correlate rows only.\n");
        report
    }
    pub fn new(root:&Path)->Self{
        let mut config=Config::new(root);
        if cfg!(windows)&&env("BLACKCHPOK_MIGRATION_OPEN_PANEL")!="1"{
            config.online_knowledge=env("BLACKCHPOK_MIGRATION_ONLINE_KNOWLEDGE")!="0";
            config.cloud_with_continuous=env("BLACKCHPOK_MIGRATION_CLOUD_24_7")!="0";
        }
        Self{draw_timing:Default::default(),setup:None,preflight:None,open:env("BLACKCHPOK_MIGRATION_OPEN_PANEL")=="1",view:SupervisorView::Monitor,config,local:None,discovery:None,message:String::new(),model_filter:String::new(),follow_log:true,providers:Vec::new(),provider_rx:None,provider_identity:None,provider_error:String::new(),history_endpoint:None,activity_filter:String::new(),route_draft:String::new(),route_endpoint:String::new(),route_rule:String::new(),route_parallel:String::new(),route_spacing:String::new(),route_reviewed:false,cloud_pending:false,route_rx:None,route_identity:None,route_error:String::new(),provider_refresh:None,directory_auto:false,directory_at:None,directory_identity:None,directory_rx:None,directory_hints:std::collections::BTreeSet::new(),directory_status:String::new(),gemini_input:String::new(),gemini_status:String::new(),github_progress:super::github_progress::Publisher::blackchpok_public_default(),blackchpok_private_review:Default::default(),blackchpok_review_root:root.to_owned(),blackchpok_review_key:None,blackchpok_review_setting_error:false}}
    fn lane_running(&self,mode:Mode)->bool{let j=if mode.discovery(){&self.discovery}else{&self.local};j.as_ref().is_some_and(Job::running)}
    fn can_start(&self,mode:Mode)->bool{
        let trial_running=self.local.as_ref().is_some_and(|j|j.mode==Mode::LiveTest&&j.running());
        !trial_running&&!self.lane_running(mode)&&(mode!=Mode::LiveTest||!self.running())
    }
    pub fn running(&self)->bool{self.setup.is_some()||self.lane_running(Mode::Local)||self.lane_running(Mode::Watch)}
    pub(super) fn reserves_model(&self)->bool{self.setup.is_some()||self.local.as_ref().is_some_and(|j|j.mode.inference()&&j.running())}
    pub(super) fn sync_runtime(&mut self,session:Option<&super::local_chat::RuntimeSession>){
        if !self.lane_running(Mode::Local){self.config.sync_session(session);}
    }
    fn public_progress(&self)->super::github_progress::Progress{
        let mut p=super::github_progress::Progress::default();
        if let Some(job)=&self.local{
            let s=lock(&job.state);
            p.local_running=job.running();p.inventory=s.inventory;p.processed=s.processed.len();
            p.drafts=s.draft_slots.len();p.chunks=s.parts_saved;p.metadata=s.metadata_ready;p.accepted=s.accepted;
            p.local_replies=s.local.replies;p.local_errors=s.local.errors;p.failures=s.failures;
            p.local_rate=s.local.rate;p.round=s.round;
        }
        if let Some(job)=&self.discovery{
            let s=lock(&job.state);p.cloud_running=job.running();p.cloud_models=s.models.len();
            p.cloud_requests=s.models.values().fold(0u64,|n,r|n.saturating_add(r.requests));
            p.cloud_errors=s.models.values().fold(0u64,|n,r|n.saturating_add(r.errors));
            p.cloud_saves=s.cloud_points.values().filter(|v|**v==FileDot::Saved).count();
        }
        p
    }
    fn blackchpok_review_profile_text(&self)->String{
        if self.config.profile.is_empty(){
            std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
                .map(|p|p.join("BlackChpokMigration").to_string_lossy().into_owned()).unwrap_or_default()
        }else{self.config.profile.clone()}
    }
    fn blackchpok_refresh_review_preference(&mut self,root:&Path){
        let key=(root.to_owned(),self.blackchpok_review_profile_text());
        if self.blackchpok_review_key.as_ref()==Some(&key){return;}
        self.blackchpok_private_review.set_enabled(false);
        self.blackchpok_review_setting_error=false;
        if let Ok(private)=profile(root,&key.1){
            match super::github_progress::blackchpok_review_preference(&private){
                Ok(enabled)=>self.blackchpok_private_review.set_enabled(enabled),
                Err(_)=>self.blackchpok_review_setting_error=true,
            }
            self.blackchpok_review_key=Some(key);
        }else{
            // A bootstrap may create the profile later; start() invalidates
            // the cached key. Never borrow another profile's permission.
            self.blackchpok_review_key=Some(key);
        }
    }
    pub fn poll(&mut self,ctx:&egui::Context){
        let root=self.blackchpok_review_root.clone();
        self.blackchpok_refresh_review_preference(&root);
        self.github_progress.poll(ctx);
        self.blackchpok_private_review.poll(ctx);
        if let Some(job)=self.local.as_mut(){
            job.blackchpok_finish_review(self.blackchpok_private_review.blackchpok_in_flight(),
                self.blackchpok_private_review.status());
        }
        if self.blackchpok_private_review.ready()&&self.config.approved{
            let root=&self.blackchpok_review_root;
            if let (Some(job),Ok(root),Ok(exe),Ok(private))=(self.local.as_mut(),root.canonicalize(),executable(&self.config.exe),profile(root,&self.config.profile)){
                let source=super::github_progress::BlackchpokReviewSource{root,exe,profile:private,revision:self.config.revision.clone(),image:self.config.runtime_value("BLACKCHPOK_GUARDIAN_IMAGE")};
                if job.blackchpok_review_due(&source){
                    // Capture exit before the decision: a concurrent exit
                    // cannot label a still-running submission as the final
                    // one. The normal publisher interval and live consent
                    // checks continue to govern all private writes.
                    let final_turn=!job.running();
                    if job.blackchpok_review_due(&source){
                        let started=self.blackchpok_private_review.blackchpok_submit_review(source,ctx);
                        if final_turn&&started{job.final_review_pending=true;}
                    }
                }
            }
        }
        if self.github_progress.ready()&&self.running()&&self.config.approved{
            let progress=self.public_progress();
            self.github_progress.submit(progress,ctx);
        }
        if self.setup.is_some(){ctx.request_repaint_after(Duration::from_millis(150));}
        if !self.running(){
            for job in [&self.local,&self.discovery].into_iter().flatten(){
                if !job.stop.load(Ordering::Acquire)||!job.worker.is_finished(){continue;}
                let marker={let mut s=lock(&job.state);if s.outcome.is_none(){continue;}s.own_stop.take()};
                if let Some(marker)=marker{
                    self.preflight=None;
                    if let Err(e)=marker.archive(){self.message=e.to_string();}
                    ctx.request_repaint();
                }
            }
        }

        if self.running()||self.provider_rx.is_some()||self.route_rx.is_some()||self.directory_rx.is_some(){ctx.request_repaint_after(TELEMETRY_REPAINT);}
        match self.directory_rx.as_ref().map(|rx|rx.try_recv()){
            Some(Ok(result))=>{
                self.directory_rx=None;
                if self.directory_identity.as_deref()==Some(self.config.profile.as_str()){
                    match result{Ok((rows,status))=>{self.directory_hints.extend(rows);self.directory_status=status;},Err(e)=>self.directory_status=e.to_string()}
                }
            },
            Some(Err(mpsc::TryRecvError::Disconnected))=>{self.directory_rx=None;self.directory_status="Directory worker disconnected".into();},
            _=>(),
        }
        if self.open&&self.config.approved&&(!self.config.routes.is_empty()||self.directory_auto){ctx.request_repaint_after(Duration::from_secs(5));}
        match self.route_rx.as_ref().map(|rx|rx.try_recv()){
            Some(Ok(result))=>{
                self.route_rx=None;self.route_reviewed=false;
                if self.route_identity.take()!=Some((self.config.profile.clone(),self.config.routes.clone())){return;}
                match result{
                    Ok(path)=>{self.config.routes=path.to_string_lossy().into_owned();self.providers.clear();self.provider_identity=None;self.provider_refresh=None;self.route_error.clear();self.cloud_pending=self.config.approved&&self.directory_auto&&self.config.cloud_with_continuous&&self.lane_running(Mode::Local);},
                    Err(e)=>self.route_error=e.to_string(),
                }
            },
            Some(Err(mpsc::TryRecvError::Disconnected))=>{self.route_rx=None;self.route_error="Route setup worker disconnected".into();},
            _=>(),
        }
        let result=self.provider_rx.as_ref().map(|rx|rx.try_recv());
        match result{
            Some(Ok(result))=>{
                self.provider_rx=None;
                if self.provider_identity.as_ref()!=Some(&(self.config.profile.clone(),self.config.routes.clone())){self.providers.clear();return;}
                match result{Ok(rows)=>{self.providers=rows;self.provider_error.clear();},Err(e)=>self.provider_error=e.to_string()}
            }
            Some(Err(mpsc::TryRecvError::Disconnected))=>{self.provider_rx=None;self.provider_error="Provider control worker disconnected".into();}
            _=>()
        }
    }
    fn refresh_providers(&mut self,root:&Path,ctx:&egui::Context,change:Option<(String,bool)>){
        if self.provider_rx.is_some()||!self.config.approved{return;}
        self.provider_refresh=Some(Instant::now());
        let (tx,rx)=mpsc::channel();
        let root=root.to_owned();let private=self.config.profile.clone();let routes=self.config.routes.clone();let selected=self.history_endpoint.clone();
        self.provider_identity=Some((private.clone(),routes.clone()));
        self.provider_error.clear();let ctx=ctx.clone();
        match thread::Builder::new().name("native-provider-controls".into()).spawn(move||{
            let result=provider_snapshot(&root,&private,&routes,change,selected);
            let _=tx.send(result);ctx.request_repaint();
        }){
            Ok(_)=>self.provider_rx=Some(rx),Err(e)=>self.provider_error=e.to_string()
        }
    }
    fn scan_directories(&mut self,root:&Path,ctx:&egui::Context,fetch:bool){
        if self.directory_rx.is_some()||!self.config.approved{return;}
        let private=match profile(root,&self.config.profile){Ok(p)=>p,Err(e)=>{self.directory_status=e.to_string();return;}};
        self.directory_identity=Some(self.config.profile.clone());
        if !fetch{
            let (tx,rx)=mpsc::channel();let gui=ctx.clone();
            match thread::Builder::new().name("native-directory-history".into()).spawn(move||{
                let seeds=blackchpok_point_edit::native_discovery::DISCOVERY_SEEDS.iter().copied().chain([blackchpok_point_edit::native_discovery::KILO_FREE_BASE]).map(str::to_owned).collect::<Vec<_>>();
                let result=blackchpok_point_edit::blackchpok_discovery_state::blackchpok_merge_directory_hints(&private,&seeds).map(|rows|(rows.into_iter().collect(),"Saved unreviewed hints and owner seeds".into()));
                let _=tx.send(result);gui.request_repaint();
            }){Ok(_)=>self.directory_rx=Some(rx),Err(e)=>self.directory_status=e.to_string()}
            return;
        }
        self.directory_at=Some(Instant::now());
        let paths=executable(&self.config.exe).and_then(|exe|{
            if exe.file_name().and_then(|n|n.to_str())!=Some(binary_name()){return Err(invalid("Wrong supervisor binary name"));}
            Ok((exe,executable(&self.config.curl)?))
        });
        let (exe,curl)=match paths{Ok(p)=>p,Err(e)=>{self.directory_status=e.to_string();return;}};
        let (tx,rx)=mpsc::channel();let gui=ctx.clone();
        match thread::Builder::new().name("native-directory-hints".into()).spawn(move||{
            let result=(||->io::Result<(Vec<String>,String)>{
                let mut cmd=Command::new(exe);
                cmd.arg("--discover-directory-hints").arg(curl).stdin(Stdio::null());
                #[cfg(windows)]{use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000);}
                let output=cmd.output()?;
                let text=std::str::from_utf8(&output.stdout).map_err(|_|invalid("Invalid directory output"))?;
                let mut hints=Vec::new();let mut status=Vec::new();
                for line in text.lines(){
                    if let Some(url)=line.strip_prefix("DIRECTORY_HINT\t"){
                        if let Ok(e)=blackchpok_point_edit::native_migration::Endpoint::parse(url){if e.url()==url&&!e.horde(){hints.push(url.to_owned());}}
                    }else if line.starts_with("DIRECTORY_SCAN\t"){status.push(line.to_owned());}
                }
                if !output.status.success(){status.push("Web/directory scan incomplete; previous hints retained".into());}
                match blackchpok_point_edit::blackchpok_discovery_state::blackchpok_merge_directory_hints(&private,&hints){
                    Ok(rows)=>Ok((rows.into_iter().collect(),status.join("\n"))),
                    Err(e)=>{status.push(format!("Hint storage unavailable: {e}"));Ok((hints,status.join("\n")))}
                }
            })();
            let _=tx.send(result);gui.request_repaint();
        }){Ok(_)=>self.directory_rx=Some(rx),Err(e)=>self.directory_status=e.to_string()}
    }

    fn save_routes(&mut self,root:&Path,ctx:&egui::Context){
        if self.lane_running(Mode::PublicWatch)||!self.config.approved||!self.route_reviewed||self.route_rx.is_some()||self.provider_rx.is_some(){return;}
        let root=root.to_owned();let private=self.config.profile.clone();let raw=self.route_draft.as_bytes().to_vec();
        let (tx,rx)=mpsc::channel();let gui=ctx.clone();
        match thread::Builder::new().name("native-route-setup".into()).spawn(move||{
            let result=profile(&root,&private).and_then(|p|blackchpok_point_edit::blackchpok_discovery::blackchpok_create_reviewed_manifest(&p,&raw));
            let _=tx.send(result);gui.request_repaint();
        }){
            Ok(_)=>{self.route_identity=Some((self.config.profile.clone(),self.config.routes.clone()));self.route_rx=Some(rx);},Err(e)=>self.route_error=e.to_string()
        }
    }
    fn provision_documented_route(&mut self,root:&Path,ctx:&egui::Context){
        if self.route_rx.is_some()||!self.config.approved{return;}
        if !self.directory_auto||!self.config.cloud_with_continuous{return;}
        let existing=self.config.routes.clone();
        let root=root.to_owned();let private=self.config.profile.clone();
        let (tx,rx)=mpsc::channel();let gui=ctx.clone();
        match thread::Builder::new().name("native-documented-route".into()).spawn(move||{
            let result=(||->io::Result<PathBuf>{
                let p=profile(&root,&private)?;
                let raw=if existing.is_empty(){None}else{
                    let mut raw=Vec::new();
                    fs::File::open(executable(&existing)?)?.take(1024*1024+1).read_to_end(&mut raw)?;
                    Some(raw)
                };
                let approved=blackchpok_point_edit::blackchpok_discovery::blackchpok_automatic_free_manifest(raw.as_deref()).map_err(|_|invalid("Invalid previous route manifest; free policy refused"))?;
                blackchpok_point_edit::blackchpok_discovery::blackchpok_create_reviewed_manifest(&p,&approved)
            })();
            let _=tx.send(result);gui.request_repaint();
        }){
            Ok(_)=>{self.route_identity=Some((self.config.profile.clone(),self.config.routes.clone()));self.route_rx=Some(rx);},
            Err(e)=>self.route_error=e.to_string(),
        }
    }
    fn request_stop(&mut self){
        if let Some(s)=&self.setup{s.stop.store(true,Ordering::Release);}
        self.directory_auto=false;self.cloud_pending=false;
        for j in [&self.local,&self.discovery].into_iter().flatten(){
            if j.running()&&j.can_stop{j.stop.store(true,Ordering::Release);}
        }
    }
    fn start(&mut self,root:&Path,mode:Mode,ctx:&egui::Context){
        if self.setup.is_some()||!self.can_start(mode)||self.route_rx.is_some(){return;}
        if mode==Mode::EmbeddedContinuous&&!self.config.approved&&self.preflight.as_ref().is_some_and(|p|p.state==Preparation::Bootstrap&&p.root==root&&p.config==self.config){
            let (tx,rx)=mpsc::channel();let stop=Arc::new(AtomicBool::new(false));
            let halt=stop.clone();let path=root.to_owned();let gui=ctx.clone();
            self.message.clear();
            let local_only=!self.config.cloud_with_continuous&&!self.config.online_knowledge;
            self.setup=Some(Setup{stop,rx,started:Instant::now()});
            let _=thread::Builder::new().name("native-prepare".into()).spawn(move||{
                let _=tx.send(prepare_embedded(&path,&halt,local_only));gui.request_repaint();
            });
            ctx.request_repaint();return;
        }
        match self.config.plan(root,mode).and_then(|p|launch(p,ctx)){
            Ok(j)=>{
                if matches!(mode,Mode::Continuous|Mode::EmbeddedContinuous){self.config.approved=true;self.cloud_pending=false;self.directory_auto=self.config.cloud_with_continuous;self.blackchpok_review_root=root.to_owned();self.blackchpok_review_key=None;}
                if mode.discovery(){self.discovery=Some(j);}else{self.local=Some(j);}
                self.message.clear();
                if matches!(mode,Mode::Continuous|Mode::EmbeddedContinuous)&&self.config.online_knowledge&&executable(&self.config.curl).is_err(){
                    self.message="Local running with bundled knowledge; optional online helper unavailable.".into();
                }
                // Local generation starts first and remains independent of
                // optional cloud configuration or provider failures.
                if matches!(mode,Mode::Continuous|Mode::EmbeddedContinuous)&&self.config.cloud_with_continuous&&!self.lane_running(Mode::PublicWatch){
                    self.provision_documented_route(root,ctx);
                }
            },
            Err(e)=>{self.preflight=None;self.message=e.to_string();},
        }
    }
    /// Explicit display-smoke only. Replays synthetic typed events, never
    /// launches a supervisor, loads a model, connects an API or grants trust.
    pub(crate) fn seed_visual_smoke(&mut self){
        fn fixture(mode:Mode,lines:&[&str])->Job{
            let mut snapshot=Snapshot::default();
            for line in lines{snapshot.line(line.as_bytes(),false,false);}
            snapshot.elapsed=Some(Duration::from_secs(85));
            Job{mode,started:Instant::now(),state:Arc::new(Mutex::new(snapshot)),stop:Arc::new(AtomicBool::new(false)),can_stop:false,worker:thread::spawn(||{}),review_source:None,final_review_submitted:false,final_review_pending:false}
        }
        self.open=true;self.config.approved=false;self.config.routes.clear();self.directory_auto=false;
        self.message="VISUAL SMOKE — SYNTHETIC FIXTURE — NO MIGRATION OR NETWORK".into();
        self.local=Some(fixture(Mode::EmbeddedContinuous,&[
            "Eligible Python source files: 12","PIPELINE\tDrafted\t2/12\tfixture_a.py",
            "PIPELINE\tMetadataReady\t2/12\tfixture_a.py","PIPELINE\tDrafted\t3/12\tfixture_b.py",
            "PIPELINE\tFailed\t3/12\tfixture_b.py","PIPELINE\tHeld\t5/12\tfixture_c.py",
            "PIPELINE_ROUND\tattempt=1\tmetadata_ready=1\theld=1\tfailed=1\taccepted=0",
            "UI_LOCAL_STATE\tresponse","LOCAL_RUNTIME\taddress=native://blackchpok\tcontext=16384",
            "LOCAL_INFERENCE prompt_tokens=60 output_tokens=20 completion_request_ms=500 output_tokens_per_second=Some(40.0)",
        ]));
        self.discovery=Some(fixture(Mode::PublicWatch,&[
            "UI_CLOUD_MODEL\thttps://fixture-a.example/v1\tfixture-model\tverified\t30",
            "UI_CLOUD_MODEL\thttps://fixture-b.example/v1\tfixture-model\tfailed\tQuota",
            "UI_CLOUD_CYCLE\thttps://fixture-b.example/v1\ttrue",
        ]));
        self.directory_identity=Some(self.config.profile.clone());
        self.directory_hints.insert("https://fixture-a.example/v1".into());
        self.directory_hints.insert("https://fixture-b.example/v1".into());
    }
    // Called after UI actions (Stop wins), even when the dock is collapsed.
    fn advance_cloud(&mut self,root:&Path,ctx:&egui::Context,allow_start:bool){
        if !self.directory_auto||!self.config.approved||!self.config.cloud_with_continuous{
            self.cloud_pending=false;
            return;
        }
        if !self.local.as_ref().is_some_and(|job|matches!(job.mode,Mode::Continuous|Mode::EmbeddedContinuous)
            &&job.running()&&!job.stop.load(Ordering::Acquire)){
            self.cloud_pending=false;
            return;
        }
        if !allow_start{return;}
        if self.cloud_pending&&self.route_rx.is_none()&&self.can_start(Mode::PublicWatch){
            self.cloud_pending=false;
            self.start(root,Mode::PublicWatch,ctx);
        }
    }
    fn maintain_directory(&mut self,root:&Path,ctx:&egui::Context){
        if !self.open&&!(self.directory_auto&&self.lane_running(Mode::Local)){return;}
        if self.directory_auto&&!self.lane_running(Mode::Local)&&!self.lane_running(Mode::PublicWatch){self.directory_auto=false;}
            if self.directory_rx.is_none()&&self.directory_identity.as_deref()!=Some(self.config.profile.as_str()){
                self.directory_hints.clear();self.directory_at=None;self.directory_identity=None;
                if self.config.approved{self.scan_directories(root,ctx,false);}
            }
            if self.directory_auto&&self.config.approved&&self.directory_rx.is_none()&&self.directory_identity.as_deref()==Some(self.config.profile.as_str())&&self.directory_at.is_none_or(|t|t.elapsed()>=Duration::from_secs(900)){
                self.scan_directories(root,ctx,true);
            }
    }
    fn preparation(&mut self,root:&Path,ctx:&egui::Context)->Preparation{
        // Compatibility sessions contain a secret and cannot run the embedded lane.
        if self.config.session.is_some(){self.preflight=None;return Preparation::Invalid;}
        if let Some(p)=self.preflight.as_mut().filter(|p|p.root==root&&p.config==self.config){
            if let Some(rx)=&p.rx{
                p.state=match rx.try_recv(){
                    Ok(v)=>v,
                    Err(mpsc::TryRecvError::Empty)=>{ctx.request_repaint_after(Duration::from_millis(200));return Preparation::Checking;}
                    Err(_)=>Preparation::Invalid,
                };
                p.rx=None;
            }
            return p.state;
        }
        let config=self.config.clone();let path=root.to_owned();
        let gui=ctx.clone();let (tx,rx)=mpsc::channel();
        let _=thread::Builder::new().name("migration-preflight".into()).spawn(move||{
            let _=tx.send(Preparation::inspect(&config,&path));gui.request_repaint();
        });
        self.preflight=Some(Preflight{root:root.into(),config:self.config.clone(),rx:Some(rx),state:Preparation::Checking});
        ctx.request_repaint_after(Duration::from_millis(200));
        Preparation::Checking
    }
    fn finish_setup(&mut self,ctx:&egui::Context,root:&Path,allow:bool,uk:bool){
        let Some(setup)=&self.setup else{return;};
        let result=match setup.rx.try_recv(){
            Err(mpsc::TryRecvError::Empty)=>{ctx.request_repaint_after(Duration::from_millis(150));return;}
            Ok(result)=>result,
            _=>Err(invalid("Preparation disconnected")),
        };
        let cancelled=setup.stop.load(Ordering::Acquire);
        self.setup=None;self.preflight=None;ctx.request_repaint();
        if cancelled{return;}
        if let Ok(config)=result{
            if allow&&self.can_start(Mode::EmbeddedContinuous)&&self.route_rx.is_none(){
                // SM-15: preparation supplies trusted paths, never broader network choices.
                self.config=Config{online_knowledge:config.online_knowledge&&self.config.online_knowledge,
                    cloud_with_continuous:config.cloud_with_continuous&&self.config.cloud_with_continuous,..config};
                self.start(root,Mode::EmbeddedContinuous,ctx);return;
            }
        }
        self.message=if uk{"Підготовку не завершено. Перевірте Docker, Guardian, GGUF, MSVC і доступність рушія."}else{"Preparation failed. Check Docker, Guardian, GGUF, MSVC and runtime availability."}.into();
    }
    fn start_status(&self,allow:bool,loaded:bool,preparation:Preparation,uk:bool)->Result<(),&'static str>{
        let tr=|en,ua|if uk{ua}else{en};
        if self.setup.is_some(){return Err(tr("Preparing embedded engine…","Підготовка вбудованого рушія…"));}
        if [&self.local,&self.discovery].into_iter().flatten().any(|j|j.running()&&j.stop.load(Ordering::Acquire)){return Err(tr("Stopping…","Зупинка…"));}
        if !self.can_start(Mode::EmbeddedContinuous){return Err(tr("Local worker busy","Локальний процес зайнятий"));}
        if self.route_rx.is_some(){return Err(tr("Preparing free API routes","Підготовка маршрутів безкоштовних API"));}
        if loaded{return Err(tr("Unload the chat model before starting the dedicated migration runtime.","Спочатку вивантажте модель чату для запуску окремого рушія міграції."));}
        if !allow{return Err(tr("Finish the current operation before starting.","Спочатку завершіть поточну операцію."));}
        preparation.reason(uk)
    }
    pub(crate) fn draw_gemini_settings(&mut self,ui:&mut egui::Ui,uk:bool,root:&Path){
        let tr=|en:&'static str,ua:&'static str|if uk{ua}else{en};
        let running=self.running();
                use blackchpok_point_edit::native_discovery::GeminiConfig;
                ui.strong("Gemini · Free Tier");
                ui.small(tr("Use only a Free Tier project without active billing. Saving confirms this. Only approved public code is sent; Google may use free-tier data. Models and request pacing are automatic.","Лише проєкт Free Tier без активного білінгу. Збереження підтверджує це. Передається лише дозволений публічний код; Google може використовувати дані Free Tier. Моделі та інтервали автоматичні."));
                let profile_path=if self.config.profile.is_empty(){
                    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).map(|p|p.join("BlackChpokMigration"))
                }else{Some(PathBuf::from(&self.config.profile))};
                let private=profile_path.as_ref().and_then(|p|profile(root,&p.to_string_lossy()).ok());
                let saved=private.as_ref().is_some_and(|p|GeminiConfig::load_owner(p).is_ok());
                ui.label(if saved{tr("Key saved · verification on next Start","Ключ збережено · перевірка після Старт")}else{tr("No key saved","Ключ не збережено")});
                ui.add_enabled_ui(cfg!(windows)&&!running,|ui|{
                    edit_context(ui.add(egui::TextEdit::singleline(&mut self.gemini_input).password(true).hint_text(tr("Enter Gemini API key","Вставте ключ Gemini API"))),uk,true,!running);
                    ui.horizontal_wrapped(|ui|{
                        if ui.add_enabled(GeminiConfig::valid_key_format(self.gemini_input.trim()),egui::Button::new(tr("Save Free Tier key","Зберегти ключ Free Tier"))).clicked(){
                            let result=(||->io::Result<()>{
                                let p=profile_path.as_ref().ok_or_else(||invalid("Private profile unavailable"))?;
                                if !p.exists()&&self.config.profile.is_empty(){fs::create_dir(p)?;}
                                let p=profile(root,&p.to_string_lossy())?;
                                GeminiConfig::save_owner_key(&p,self.gemini_input.trim())
                            })();
                            self.gemini_input.clear();
                            self.gemini_status=if result.is_ok(){tr("Saved. Gemini will join automatically on Start.","Збережено. Gemini автоматично підключиться після Старт.").into()}else{tr("Key not saved: invalid profile or credential protection failed.","Ключ не збережено: недоступний профіль або помилка захисту.").into()};
                        }
                        if ui.add_enabled(private.is_some(),egui::Button::new(tr("Remove key","Видалити ключ"))).clicked(){
                            self.gemini_input.clear();
                            self.gemini_status=if private.as_ref().is_some_and(|p|GeminiConfig::remove_owner_key(p).is_ok()){tr("Key removed","Ключ видалено").into()}else{tr("Could not remove key","Не вдалося видалити ключ").into()};
                        }
                    });
                });
                if running{ui.small(tr("Stop migration before changing credentials.","Зупиніть перенесення перед зміною ключа."));}
                if !cfg!(windows){ui.small(tr("Secure key storage is currently Windows-only.","Захищене зберігання ключів наразі лише у Windows."));}
                if !self.gemini_status.is_empty(){ui.label(&self.gemini_status);}
        ui.separator();
        ui.strong(tr("GitHub collaboration","Співпраця через GitHub"));
        ui.small(tr("Public aggregate progress only, every five minutes during an approved run. Enabled by owner default; can be switched off for this session. Uses existing GitHub CLI login. No code or private logs.","Лише публічна зведена статистика кожні п’ять хвилин дозволеного запуску. Увімкнено за замовчуванням за рішенням власника; можна вимкнути на сеанс. Наявний вхід GitHub CLI. Без коду та приватних журналів."));
        let mut enabled=self.github_progress.enabled();
        if ui.checkbox(&mut enabled,tr("Publish public progress","Публікувати зведення прогресу")).changed(){
            self.github_progress.set_enabled(enabled);
        }
        use super::github_progress::Status;
        ui.label(match self.github_progress.status(){
            Status::Disabled=>tr("Off","Вимкнено"),Status::Waiting=>tr("Waiting for approved run","Очікує дозволеного запуску"),
            Status::Sending=>tr("Sending","Передавання"),Status::Published=>tr("Last send succeeded","Остання передача успішна"),
            Status::Unavailable=>tr("GitHub CLI unavailable","GitHub CLI недоступний"),Status::Failed=>tr("Send failed; retry after interval","Помилка передачі; повтор після інтервалу"),
            Status::PrivateDestinationRequired|Status::NoCandidates|Status::SnapshotTooLarge=>tr("Not applicable","Не застосовується"),
        });
        ui.hyperlink_to(tr("Open public progress issue","Відкрити звіт GitHub"),super::github_progress::URL);
        ui.separator();
        ui.strong(tr("Private Rust review","Приватна перевірка Rust"));
        ui.small(tr("Send verified stored original candidates and their best evidenced repair, including failed compiler checks, to the dedicated private repository every five minutes. This shares generated source and source names with its authorized readers. Keep the repository private; no public fallback. One-time permission is saved in this private profile and restored automatically on Start. Turn it off to revoke. No automatic integration.",
            "Надсилати збережені оригінальні чернетки та найкраще підтверджене виправлення, включно з невдалими перевірками, до окремого приватного репозиторію кожні п’ять хвилин. Згенерований код та назви джерел будуть доступні його уповноваженим читачам. Не змінюйте видимість на публічну. Одноразовий дозвіл зберігається у приватному профілі та автоматично відновлюється після Старт. Вимкнення відкликає дозвіл. Без автоматичної інтеграції."));
        self.blackchpok_refresh_review_preference(root);
        let review_profile=profile(root,&self.blackchpok_review_profile_text()).ok();
        let mut review=self.blackchpok_private_review.enabled();
        if ui.add_enabled(review_profile.is_some(),egui::Checkbox::new(&mut review,tr("Automatically send Rust files for private review","Автоматично надсилати Rust-файли на приватну перевірку"))).changed(){
            if !review{self.blackchpok_private_review.set_enabled(false);}
            let saved=review_profile.as_ref().is_some_and(|private|super::github_progress::blackchpok_set_review_preference(private,review).is_ok());
            self.blackchpok_review_setting_error=!saved;
            if saved{self.blackchpok_private_review.set_enabled(review);}
        }
        if self.blackchpok_review_setting_error{
            ui.label(tr("Permission not saved or invalid; verify before the next launch.","Дозвіл не збережено або пошкоджено; перевірте перед наступним запуском."));
        }
        ui.label(match self.blackchpok_private_review.status(){
            Status::Disabled=>tr("Off","Вимкнено"),Status::Waiting=>tr("Waiting for approved run","Очікує дозволеного запуску"),
            Status::Sending=>tr("Preparing / sending snapshot","Підготовка / передавання пакета"),Status::Published=>tr("Snapshot present in private repository","Пакет у приватному репозиторії"),
            Status::Unavailable=>tr("Required executable unavailable","Необхідна програма недоступна"),Status::Failed=>tr("Review send failed; retry after interval","Помилка передачі; повтор після інтервалу"),
            Status::PrivateDestinationRequired=>tr("Private BLACKCHPOK-REVIEW repository and write access required","Потрібен приватний BLACKCHPOK-REVIEW і доступ на запис"),
            Status::NoCandidates=>tr("No complete candidates yet","Повних чернеток ще немає"),
            Status::SnapshotTooLarge=>tr("Snapshot exceeds upload limit; local originals retained","Пакет перевищує ліміт; оригінали збережено"),
        });
        ui.hyperlink_to(tr("Open private review repository","Відкрити приватний репозиторій перевірки"),super::github_progress::BLACKCHPOK_PRIVATE_REVIEW_URL);
        ui.small(super::github_progress::BLACKCHPOK_PRIVATE_REVIEW_REPO);
    }
    pub fn draw(&mut self,ctx:&egui::Context,uk:bool,root:&Path,allow_start:bool,model_loaded:bool){
        if !self.open{
            self.finish_setup(ctx,root,allow_start&&!model_loaded,uk);
            self.advance_cloud(root,ctx,allow_start);
            if allow_start{self.maintain_directory(root,ctx);}
            return;
        }
        let width=ctx.content_rect().width();
        let max_width=(width-40.).max(220.);
        let default_width=(width*0.58).clamp(280.,980.).min(max_width);
        egui::SidePanel::left("native-autonomous-monitor").resizable(true)
            .default_width(default_width).min_width(180.).max_width(max_width)
            .show_separator_line(false)
            .frame(monitor_dock_frame(ctx.style().visuals.panel_fill))
            .show(ctx,|ui|{
                self.draw_body(ui,ctx,uk,root,allow_start,model_loaded);
            });
    }
    pub(crate) fn draw_body(&mut self,ui:&mut egui::Ui,ctx:&egui::Context,uk:bool,root:&Path,allow_start:bool,model_loaded:bool){
        let tr=|en:&'static str,ua:&'static str|if uk{ua}else{en};
        let running=self.running();let mut start=None;let mut stop_requested=false;
        let preparation=if self.lane_running(Mode::Local){self.preflight=None;Preparation::Checking}else{self.preparation(root,ctx)};
        let automatic=matches!(preparation,Preparation::Ready|Preparation::Bootstrap);
        let readiness=self.start_status(allow_start,model_loaded,preparation,uk);
        let can_start=readiness.is_ok();
        let palette=monitor_palette(ui);
        egui::Frame::new().fill(palette.bg).inner_margin(egui::Margin::same(2)).show(ui,|ui|{
        ui.set_min_size(ui.available_size());
        ui.visuals_mut().override_text_color=Some(palette.fg);
        ui.visuals_mut().warn_fg_color=palette.warn;
        ui.visuals_mut().error_fg_color=palette.error;
        let dark_mode=ui.visuals().dark_mode;
        ui.visuals_mut().hyperlink_color=if dark_mode{egui::Color32::from_rgb(116,185,255)}else{egui::Color32::from_rgb(24,91,171)};
        egui::ScrollArea::vertical().id_salt("native-autonomous-scroll").auto_shrink([false,false]).show(ui,|ui|{
            ui.horizontal_wrapped(|ui|{
                for (view,label) in [
                    (SupervisorView::Monitor,tr("Monitor","Моніторинг")),
                    (SupervisorView::Discovery,"Discovery / API"),
                    (SupervisorView::Activity,tr("Log","Журнал")),
                    (SupervisorView::Settings,tr("Settings","Налаштування")),
                ]{ui.selectable_value(&mut self.view,view,label);}
            });ui.separator();
            ui.horizontal_wrapped(|ui|{
                let heading=ui.add(egui::Label::new(egui::RichText::new(tr("Live work","Жива робота")).strong().color(palette.accent)).sense(egui::Sense::click()));
                heading.context_menu(|ui|{
                    if ui.button(tr("Copy diagnostics","Копіювати діагностику")).clicked(){
                        let outcome=copy_payload(self.diagnostics_report(),|value|platform_copy(ui.ctx(),value));
                        ui.ctx().data_mut(|d|d.insert_temp(heading.id,(outcome,Instant::now())));ui.close();
                    }
                });
                if let Some((outcome,at))=ui.ctx().data(|d|d.get_temp::<(CopyFeedback,Instant)>(heading.id)){
                    if let Some(remaining)=copy_feedback_remaining(at,Instant::now()){ui.label(outcome.label(uk));ui.ctx().request_repaint_after(remaining);}
                }
                copy_action(ui,tr("Copy diagnostics","Копіювати діагностику"),uk,||self.diagnostics_report());
                if ui.button(tr("Gemini API key","Ключ API Gemini")).clicked(){self.view=SupervisorView::Settings;}
            });
            if self.view!=SupervisorView::Monitor{
            ui.horizontal_wrapped(|ui|{
                if ui.add_enabled(can_start,egui::Button::new(tr("▷ Start","▷ Старт"))).clicked(){start=Some(Mode::EmbeddedContinuous);}
                if ui.add_enabled(running,egui::Button::new(tr("□ Stop","□ Зупинити"))).clicked(){stop_requested=true;}
            });
            }
            if !automatic&&!self.config.approved&&self.view!=SupervisorView::Monitor{
                ui.horizontal_wrapped(|ui|{
                    ui.label(tr("Review the configured binary and settings before starting.","Перед запуском перевірте збірку та налаштування."));
                    ui.small(tr("Use the native launcher to prepare the trusted runtime.","Нативний запуск автоматично готує довірений рушій."));
                });
            }
            if !self.message.is_empty(){ui.colored_label(ui.visuals().warn_fg_color,&self.message);}
            if self.open&&self.config.approved&&!self.config.routes.is_empty()&&self.route_rx.is_none()&&self.provider_rx.is_none()&&self.provider_refresh.is_none_or(|at|at.elapsed()>=Duration::from_secs(5)){
                self.refresh_providers(root,ctx,None);
            }
            match self.view{
                SupervisorView::Monitor=>{
                    ui.spacing_mut().item_spacing.y=4.;
                    let monitor_state=blackchpok_monitor_state(self.setup.is_some(),
                        self.setup.as_ref().is_some_and(|s|s.stop.load(Ordering::Acquire)),
                        [&self.local,&self.discovery].into_iter().flatten().any(|j|j.running()&&j.stop.load(Ordering::Acquire)),
                        self.lane_running(Mode::Local),self.lane_running(Mode::Watch));
                    ui.horizontal(|ui|{
                        monitor_section(ui,tr("AUTONOMOUS MODE","АВТОНОМНИЙ РЕЖИМ"));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                            let elapsed=self.setup.as_ref().map(|s|clock(s.started.elapsed())).or_else(||self.local.as_ref().map(|j|clock(lock(&j.state).elapsed.unwrap_or_else(||j.started.elapsed()))));
                            let state=monitor_state.blackchpok_label(uk);
                            ui.colored_label(monitor_state.blackchpok_color(ui),format!("● {state}{}",elapsed.map(|v|format!(" · {v}")).unwrap_or_default()))
                                .on_hover_text(tr("Clock: local migration session, not cloud uptime","Час: сеанс локального перенесення, не час роботи хмари"));
                        });
                    });
                    let project=root.file_name().and_then(|s|s.to_str()).unwrap_or("BlackChpokIDE");
                    let mut hide=false;
                    let buttons=|ui:&mut egui::Ui|{
                        ui.horizontal_wrapped(|ui|{
                            if monitor_action(ui,tr("Start","Старт"),can_start,true).clicked(){start=Some(Mode::EmbeddedContinuous);}
                            if monitor_action(ui,tr("Stop","Зупинити"),running,false).clicked(){stop_requested=true;}
                            let close=monitor_link(ui,tr("Hide panel","Сховати панель"));
                            #[cfg(test)] ui.ctx().data_mut(|d|d.insert_temp(egui::Id::new("monitor-hide"),close.rect));
                            hide=close.clicked();
                        });
                    };
                    if self.setup.is_some(){
                        progress_panel(ui,None,None,uk,project,tr("Preparing embedded engine…","Підготовка вбудованого рушія…"),buttons);
                    }else if let Some(job)=&self.local{
                        let s=lock(&job.state);
                        let mode=format!("{}: {} · {}",tr("Now","Зараз"),job.mode.title(uk),if job.running(){tr("running","працює")}else{tr("stopped","зупинено")});
                        progress_panel(ui,Some(&s),Some(s.elapsed.unwrap_or_else(||job.started.elapsed())),uk,project,&mode,buttons);
                        if let Some(note)=&s.outcome{
                            ui.horizontal_wrapped(|ui|{
                                ui.label(note);
                                if s.process_exited{
                                    match s.exit_code{
                                        Some(code)=>{ui.small(format!("{}: {code}",tr("Exit code","Код завершення")));},
                                        None=>{ui.small(tr("Exit code unavailable","Код завершення недоступний"));},
                                    }
                                }
                            });
                        }
                    }else{progress_panel(ui,None,None,uk,project,readiness.err().unwrap_or(if preparation==Preparation::Bootstrap{tr("Start · auto-prepare embedded engine","Старт · автоматична підготовка вбудованого рушія")}else{tr("Ready","Готовий до запуску")}),buttons);}
                    if let Some(job)=&self.local{
                        let s=lock(&job.state);
                        let running=job.running();
                        monitor_card(ui,false,|ui|{
                            let name=Path::new(&self.config.native_model).file_name().and_then(|n|n.to_str()).unwrap_or("");
                            let state=if running{s.local.state}else{ModelState::Unknown};
                            ui.horizontal_wrapped(|ui|{
                                if !name.is_empty(){ui.strong(name);}
                            ui.colored_label(state.color(ui),format!("● {}",state.label(uk)));
                            if let Some(n)=s.local.rate{ui.colored_label(monitor_green(ui),format!("{} {n:.2} tok/s",tr("Last","Остання")));}
                            });
                            live_local_progress(ui,&s.local,running,uk);
                            if running{
                            ui.horizontal_wrapped(|ui|{
                                if let Some(n)=s.gpu_busy{ui.label(format!("GPU {n}%"));}
                                else if s.gpu_sample_seen{ui.label(tr("GPU usage unavailable","Дані завантаження GPU недоступні"));}
                                if let Some(n)=s.gpu_temp{ui.label(format!("GPU ≤ {n} °C"));}
                                if let Some(n)=s.gpu_free{ui.label(format!("VRAM {}: {n} MiB",tr("free","вільно")));}
                                if let Some(n)=s.cpu_busy{ui.label(format!("{} {n}%",tr("System CPU","CPU системи")));}
                                if s.gpu_hot||s.storage_wait||s.compiler_deferred||s.memory_pressure.as_deref()==Some("Hold"){
                                    ui.colored_label(ui.visuals().warn_fg_color,tr("Resource / compiler hold","Очікування ресурсу / компілятора"));
                                }
                            });
                            }
                            egui::CollapsingHeader::new(tr("Requests & hardware","Запити та обладнання")).id_salt("monitor-local-details").default_open(false).show(ui,|ui|{
                            ui.small(format!("{} {} · {} {}",tr("Responses","Відповіді"),s.local.replies,tr("Errors","Помилки"),s.local.errors));
                            if s.local.request_failures>0||s.local.request_cancelled>0{
                                ui.small(format!("{} {} · {} {}",tr("Failed requests","Невдалі запити"),s.local.request_failures,tr("Cancelled","Скасовано"),s.local.request_cancelled));
                            }
                            if let Some(f)=&s.local.last_request_failure{
                                ui.label(format!("{}: {} / {} · {:.2} s · {} {:?}",tr("Last interrupted request","Останній перерваний запит"),f.stage,f.outcome,f.elapsed_ms as f64/1000.,tr("Measured generated tokens","Виміряно токенів"),f.generated));
                            }
                                if let Some(gpu)=s.local.kv_gpu{
                                    ui.label(if gpu{tr("KV profile · GPU","Профіль KV · GPU")}else{tr("KV profile · RAM","Профіль KV · RAM")});
                                }
                                if let Some(n)=s.local.gpu_layers{
                                    if n==0{ui.label(tr("CPU profile","Профіль CPU"));}
                                    else if n==-1{ui.colored_label(monitor_green(ui),tr("GPU profile · all layers requested","Профіль GPU · запитано всі шари"));}
                                    else{ui.colored_label(monitor_green(ui),format!("{} {n}",tr("GPU profile · requested layers","Профіль GPU · запитано шарів")));}
                                }
                            draw_telemetry(ui,&s,job.mode,running,uk,&self.model_filter);
                            });
                        });
                    }else{
                        monitor_card(ui,false,|ui|{
                            ui.strong(tr("Local model · priority","Локальна модель · пріоритет"));
                            ui.colored_label(ui.visuals().weak_text_color(),tr("● Not started","● Не запущено"));
                            if let Some(n)=Path::new(&self.config.native_model).file_name().and_then(|n|n.to_str()){ui.label(n);}
                        });
                    }
                    if let Some(job)=self.discovery.as_ref().filter(|j|j.running()){
                        let s=lock(&job.state);
                        let mut models=s.models.iter().filter(|(_,r)|matches!(r.state,
                            ModelState::Generating|ModelState::Verified|ModelState::Draft|ModelState::Point)).collect::<Vec<_>>();
                        models.sort_by_key(|(_,r)|std::cmp::Reverse((r.state==ModelState::Generating,r.drafts>0,r.errors>0,r.last)));
                        let active=models.iter().filter(|(_,r)|r.state==ModelState::Generating).count();
                        let mut providers=BTreeMap::new();
                        for ((endpoint,_),row) in &models{
                            if row.state==ModelState::Generating{*providers.entry(endpoint.as_str()).or_insert(0usize)+=1;}
                        }
                        ui.horizontal_wrapped(|ui|{
                            ui.strong(format!("{} {} · {} {active}",tr("Cloud models:","Хмарні моделі:"),s.models.len(),tr("Requests in flight:","Активні запити:")));
                            for (url,count) in providers{
                                if let Ok(e)=blackchpok_point_edit::native_migration::Endpoint::parse(url){
                                    ui.colored_label(monitor_green(ui),format!("{} ×{count}",e.host()));
                                }
                            }
                            if active==0{ui.label(tr("No active API requests","Немає активних запитів API"));}
                            let paused=s.models.values().filter(|r|matches!(r.state,ModelState::Held|ModelState::Failed)).count();
                            if paused>0{ui.small(format!("{} {paused}",tr("Paused:","Пауза:")));}
                        });
                        let now_ms=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().map(|d|d.as_millis() as u64);
                        for (endpoint,(due,hold)) in &s.schedules{
                            let active=s.models.iter().filter(|((e,_),r)|e==endpoint&&r.state==ModelState::Generating).count();
                            let queued=s.models.iter().filter(|((e,_),r)|e==endpoint&&r.state==ModelState::Loading).count();
                            ui.horizontal_wrapped(|ui|{
                                ui.strong(diagnostic_provider(endpoint)).on_hover_text(endpoint);
                                ui.colored_label(if active>0{monitor_green(ui)}else{monitor_palette(ui).dim},format!("{} {active} · {} {queued}",tr("In flight","Активні"),tr("Queued","У черзі")));
                                if let Some(reason)=hold{ui.colored_label(monitor_palette(ui).warn,format!("{} {}",tr("Fence:","Обмеження:"),reason.text()));}
                                else if active==0{if let Some(n)=now_ms.filter(|n|n<due){ui.small(format!("{} {} s",tr("Next check:","Перевірка через:"),(due-n).div_ceil(1000)));}}
                            });
                        }
                        ui.small(tr("Live API requests · parallel providers and models · speed is last measured response, not live streaming",
                            "Живі запити API · паралельні провайдери й моделі · швидкість останньої виміряної відповіді, не потік токенів"));
                        egui::ScrollArea::vertical().id_salt("cloud-model-pulse").max_height(165.).show(ui,|ui|{
                            for ((endpoint,model),r) in models{
                                ui.horizontal_wrapped(|ui|{
                                    ui.colored_label(r.state.color(ui),format!("● {} · {model}",diagnostic_provider(endpoint))).on_hover_text(endpoint);
                                    ui.colored_label(r.state.color(ui),if r.state==ModelState::Generating{tr("API request in flight","Активний запит API")}else{r.state.label(uk)});
                                    if r.errors>0{ui.label(format!("{} {}",tr("Errors:","Помилки:"),r.errors));}
                                    if r.state==ModelState::Generating{
                                        if let Some(at)=r.last{ui.small(format!("{} {:.1} s",tr("In flight","У запиті"),at.elapsed().as_secs_f64()));}
                                        if let Some(rate)=r.generation_rate.or(r.last_measured_rate){
                                            ui.colored_label(monitor_palette(ui).dim,format!("{} {rate:.2} tok/s",tr("Last completed (incl. wait):","Останній завершений (з очікуванням):")));
                                        }else{ui.small(tr("Awaiting first measurement","Очікування першого виміру"));}
                                    }else if r.drafts>0{ui.label(format!("{} {} · {}",tr("Saves:","Збережень:"),r.drafts,r.rate_label(uk)));}
                                    else if let Some(rate)=r.last_request_rate{ui.label(format!("{} {rate:.1} tok/s",tr("Last request incl. wait:","Останній запит з очікуванням:")));}
                                });
                            }
                        });
                    }
                    if let Some(job)=&self.local{
                        let local=lock(&job.state);
                        let cloud=self.discovery.as_ref().map(|j|lock(&j.state));
                        draw_file_map(ui,&local,cloud.as_deref(),uk,root,&self.config.profile);
                    }
                    // SM-15: report the launched worker, even if settings change mid-run.
                    ui.horizontal_wrapped(|ui|{
                        ui.strong(tr("Public references","Публічні джерела"));
                        if let Some(job)=self.local.as_ref().filter(|j|j.running()){
                            let s=lock(&job.state);
                            match (s.knowledge_fresh,s.knowledge_available){
                                (Some(_),Some(0))=>{ui.label(tr("No online results · bundled only","Немає онлайн-результатів · вбудовані матеріали"));},
                                (Some(f),Some(a))=>{ui.label(format!("{} {a} · {} {f}",tr("Available","Доступно"),tr("refreshed","оновлено")));},
                                _=>{ui.label(if s.online_requested{tr("Awaiting refresh report","Очікування звіту про оновлення")}else{tr("Bundled only","Тільки вбудовані матеріали")});}
                            }
                        }else{ui.label(if self.config.online_knowledge{tr("Enabled on start","Увімкнено при старті")}else{tr("Offline","Офлайн")});}
                        ui.separator();
                        ui.strong(tr("Cloud subagents","Хмарні субагенти"));
                        if let Some(job)=self.discovery.as_ref().filter(|j|j.running()){
                            ui.label(if matches!(job.mode,Mode::Public|Mode::PublicWatch){tr("Public","Публічні")}else{job.mode.title(uk)});
                            if matches!(job.mode,Mode::Public|Mode::PublicWatch){
                                // Probe replies do not count as saved migration work.
                                let s=lock(&job.state);
                                let saved=s.models.values().fold(0u64,|n,m|n.saturating_add(m.drafts));
                                ui.label(format!("{} {saved}",tr("Saves:","Збережено:")));
                            }
                        }else{
                            let status=if self.route_rx.is_some(){tr("Checking routes","Перевірка маршрутів")}
                            else if !self.config.cloud_with_continuous{tr("Auto-start off","Автозапуск вимкнено")}
                            else if !self.route_error.is_empty(){tr("Route setup failed · check settings","Помилка маршруту · перевірте налаштування")}
                            else if self.cloud_pending{tr("Awaiting clearance","Очікування дозволу")}
                            else{tr("Idle · approved routes only","Неактивні · лише дозволені маршрути")};
                            ui.label(status);
                        }
                    });
                    if !running&&(preparation==Preparation::Bootstrap||!self.config.prepared.is_empty()){
                        ui.horizontal_wrapped(|ui|{
                            let before=(self.config.cloud_with_continuous,self.config.online_knowledge);
                            ui.strong(tr("Local model","Локальна модель"));
                            ui.add_enabled_ui(env("BLACKCHPOK_MIGRATION_CLOUD_24_7")!="0",|ui|{
                                ui.checkbox(&mut self.config.cloud_with_continuous,tr("Approved cloud subagents","Дозволені хмарні субагенти"));
                            });
                            ui.add_enabled_ui(env("BLACKCHPOK_MIGRATION_ONLINE_KNOWLEDGE")!="0",|ui|{
                                ui.checkbox(&mut self.config.online_knowledge,tr("Online Rust references","Онлайн-довідники Rust"));
                            });
                            if before!=(self.config.cloud_with_continuous,self.config.online_knowledge){
                                self.config.approved=false;
                                self.preflight=None;
                            }
                        });
                    }
                    if hide{self.open=false;}
                    if let Some(reason)=readiness.err().filter(|_|self.setup.is_none()&&!self.lane_running(Mode::Local)){
                        ui.horizontal_wrapped(|ui|{
                            if self.local.is_some(){ui.label(reason);}
                            if preparation!=Preparation::Checking{
                                if ui.button(tr("Recheck","Перевірити знову")).clicked(){self.preflight=None;ctx.request_repaint();}
                                ui.collapsing(tr("Launch checklist","Що потрібно для запуску"),|ui|{
                                    ui.label(tr("The native launcher prepares the binary, profile, revision and model. Approval is never inferred from a file name.","Нативний запуск готує програму, профіль, ревізію й модель. Назва файлу не підтверджує дозвіл."));
                                    for (label,present) in [
                                        (tr("Pinned revision","Зафіксована ревізія"),revision(&self.config.revision)),
                                        (tr("Private profile","Приватний профіль"),!self.config.profile.is_empty()),
                                        (tr("Native model","Нативна модель"),!self.config.native_model.is_empty()),
                                        (tr("Runtime approval","Дозвіл на рушій"),env("BLACKCHPOK_NATIVE_ABI_APPROVED")=="1")
                                    ]{ui.label(format!("{label} · {}",if present{tr("provided","вказано")}else{tr("missing","відсутнє")}));}
                                });
                            }
                        });
                    }
                    ui.collapsing(tr("Discovery · API access","Discovery · доступ до API"),|ui|{
                    monitor_card(ui,false,|ui|{
                        ui.horizontal_wrapped(|ui|{
                            ui.strong("Discovery");
                            let active=self.directory_rx.is_some();
                            let state=if active{ModelState::Generating}else{ModelState::Unknown};
                            ui.colored_label(state.color(ui),format!("● {}",if active{tr("Reading directory hints","Пошук у каталогах")}else if self.directory_auto{tr("Automatic search enabled","Автопошук увімкнено")}else{tr("Not started","Не запущено")}));
                            if active{ui.spinner();}
                        });
                        let providers_current=self.provider_identity.as_ref()==Some(&(self.config.profile.clone(),self.config.routes.clone()));
                        let hints_current=self.directory_identity.as_deref()==Some(self.config.profile.as_str());
                        let mut addresses=std::collections::BTreeSet::new();
                        if hints_current{addresses.extend(self.directory_hints.iter().cloned());}
                        if providers_current{addresses.extend(self.providers.iter().map(|r|r.endpoint.clone()));}
                        let enabled=if providers_current{Some(self.providers.iter().filter(|r|r.enabled==Some(true)).count())}else{None};
                        ui.label(format!("{} {} · {} {} · {} {}",tr("Candidates","Кандидати"),if hints_current{self.directory_hints.len().to_string()}else{"—".into()},tr("API addresses","Адреси API"),addresses.len(),tr("Enabled routes","Дозволено API"),enabled.map(|n|n.to_string()).unwrap_or_else(||"—".into())));
                        egui::CollapsingHeader::new(tr("Details","Деталі")).id_salt("monitor-discovery-details").default_open(false).show(ui,|ui|{
                            if !self.directory_status.is_empty(){ui.small(&self.directory_status);}
                            if !self.provider_error.is_empty(){ui.small(&self.provider_error);}
                        });
                        if !self.config.cloud_with_continuous{ui.label(tr("Automatic cloud assistance disabled","Автоматичну хмарну допомогу вимкнено"));}
                        else if self.config.routes.is_empty(){ui.label(tr("Cloud translation requires a verified free API.","Для хмарного перекладу потрібен перевірений безкоштовний API."));}
                        if !self.route_error.is_empty(){ui.colored_label(ui.visuals().warn_fg_color,tr("Free route setup failed. See diagnostics.","Не вдалося підготувати безкоштовний маршрут. Перевірте діагностику."));}
                        else{ui.small(tr("Approved route configuration found; see actual cloud events below.","Знайдено конфігурацію дозволених API; фактичні події нижче."));}
                        if let Some(job)=&self.discovery{let s=lock(&job.state);
                            if let Some(confirmed)=s.gemini_attested{
                                ui.label(if s.gemini_policy_blocked{tr("Gemini excluded: account API keys are not allowed","Gemini виключено: персональні API-ключі заборонені")}
                                    else if confirmed{tr("Gemini · Free Tier confirmed in settings","Gemini · Free Tier підтверджено в налаштуваннях")}
                                    else{tr("Gemini unavailable or Free Tier unconfirmed","Gemini недоступний або Free Tier не підтверджено")});
                            }
                            ui.label(format!("{} {} · {} {}",tr("Cloud drafts saved · modules","Збережені хмарні чернетки · модулі"),s.drafts,tr("fragments","фрагменти"),s.point_drafts));
                            ui.small(format!("{}: {} · {}: {}",tr("Observed models","Моделі з подіями"),s.models.len(),tr("Session","Сеанс"),clock(s.elapsed.unwrap_or_else(||job.started.elapsed()))));
                        }
                    });
                    });
                    ui.collapsing(tr("Cloud · providers and quotas","Хмара · провайдери й квоти"),|ui|{
                    ui.horizontal(|ui|{ui.label(tr("Model / API search","Пошук моделі / API"));edit_context(ui.text_edit_singleline(&mut self.model_filter),uk,false,true);});
                    if let Some(job)=&self.discovery{let s=lock(&job.state);compact_cloud_cards(ui,&s,job.running(),uk,&self.model_filter);}
                    else{ui.group(|ui|{
                        ui.strong(tr("Cloud models","Хмарні моделі"));
                        ui.label(if self.route_rx.is_some(){tr("Checking free API routes","Перевірка маршрутів безкоштовних API")}
                            else if self.cloud_pending{tr("Waiting for local launch clearance","Очікування дозволу на запуск")}
                            else if !self.config.cloud_with_continuous{tr("Automatic start disabled","Автозапуск вимкнено")}
                            else if self.config.routes.is_empty(){tr("Waiting for a reviewed route","Очікують перевіреного API")}
                            else{tr("Cloud worker not started","Хмарний процес не запущено")});
                        if self.route_rx.is_some(){ui.spinner();}
                    });}
                    });
                    ui.collapsing(tr("Log & diagnostics","Журнал і діагностика"),|ui|{
                    ui.separator();
                    if let Some(job)=&self.local{let s=lock(&job.state);monitor_activity(ui,Some(&s),uk);}else{monitor_activity(ui,None,uk);}
                    });
                    ui.collapsing(tr("Model history","Історія моделей"),|ui|{
                    if ui.add_sized([ui.available_width(),28.],egui::Button::new(tr("AI Live Activity · Open","AI Live Activity · Відкрити"))).clicked(){self.view=SupervisorView::Activity;}
                    {
                        let local=self.local.as_ref().map(|j|lock(&j.state));let cloud=self.discovery.as_ref().map(|j|lock(&j.state));
                        recent_model_events(ui,local.as_deref(),cloud.as_deref(),uk);
                    }
                    });
                    ui.separator();
                    ui.horizontal_wrapped(|ui|{
                        ui.small(monitor_state.blackchpok_label(uk));

                    });
                },
                SupervisorView::Settings=>{
            egui::CollapsingHeader::new(tr("Personal API keys","Власні API-ключі")).default_open(true).show(ui,|ui|{
                self.draw_gemini_settings(ui,uk,root);
            });
            egui::CollapsingHeader::new(tr("Configuration","Конфігурація")).default_open(true).show(ui,|ui|{
                ui.add_enabled_ui(!running&&self.route_rx.is_none(),|ui|{
                    let mut changed=false;
                    egui::Grid::new("migration-config").num_columns(2).show(ui,|ui|{
                        for (label,value) in [
                            (tr("Trusted supervisor","Довірений Supervisor"),&mut self.config.exe),
                            (tr("Existing private profile","Наявний приватний профіль"),&mut self.config.profile),
                            (tr("Pinned commit SHA","Зафіксований SHA"),&mut self.config.revision),
                            (tr("Loopback port","Локальний порт"),&mut self.config.port),
                            (tr("Exact model ID (HTTP compatibility)","Точний ID моделі (HTTP-сумісність)"),&mut self.config.model),
                            (tr("Direct native GGUF (absolute path)","Прямий нативний GGUF (абсолютний шлях)"),&mut self.config.native_model),
                            (tr("Output tokens","Токени відповіді"),&mut self.config.tokens),
                            (tr("Repair attempt","Спроба ремонту"),&mut self.config.attempt),
                            (tr("Trusted curl","Довірений curl"),&mut self.config.curl),
                            (tr("Approved routes TSV","Дозволені API (TSV)"),&mut self.config.routes),
                            (tr("Approved refresh seconds","Дозволений інтервал, с"),&mut self.config.refresh)]{
                            ui.label(label);changed|=edit_context(ui.add(egui::TextEdit::singleline(value).desired_width(450.)),uk,false,!running).changed();ui.end_row();
                        }
                    });
                    changed|=ui.checkbox(&mut self.config.online_knowledge,tr("Refresh public Rust knowledge online","Оновлювати публічні знання Rust з інтернету")).changed();
                    changed|=ui.checkbox(&mut self.config.cloud_with_continuous,tr("Start approved public cloud lane with 24/7 migration","Запускати дозволені публічні хмарні ШІ разом із 24/7")).changed();
                    if changed{self.config.approved=false;self.route_reviewed=false;}
                    ui.checkbox(&mut self.config.approved,tr("Trust this binary and settings","Довіряю збірці та налаштуванням"));
                });
                if self.config.session.is_some(){
                    ui.small(tr("Shared IDE model connected automatically. Chat is paused during migration.","Спільна модель IDE підключена автоматично. Чат призупинено під час міграції."));
                }else{
                    ui.small(tr("Direct native mode loads the configured GGUF itself. No HTTP server is needed.","Нативний режим сам завантажує вибраний GGUF. HTTP-сервер не потрібен."));
                }
            });
            egui::CollapsingHeader::new(tr("Additional operations","Додаткові операції")).show(ui,|ui|{ui.horizontal_wrapped(|ui|{
                for mode in [Mode::Inventory,Mode::ModulePlan,Mode::Pipeline,Mode::EmbeddedContinuous,Mode::Continuous,Mode::Local,Mode::Compile,Mode::Repair,Mode::Probe,Mode::Watch,Mode::Knowledge,Mode::Public,Mode::PublicWatch,Mode::PublicCompile,Mode::PublicRepair,Mode::LiveTest]{
                    if ui.add_enabled(allow_start&&self.config.approved&&self.can_start(mode)&&(mode!=Mode::EmbeddedContinuous||!model_loaded),egui::Button::new(mode.title(uk))).clicked(){start=Some(mode);}
                }
            });});
            ui.small(tr("Direct native mode is experimental and needs the matching approved ABI adapter. No server or automatic fallback.","Прямий нативний режим експериментальний і потребує відповідного схваленого ABI-адаптера. Без сервера й автоматичного відкату на HTTP."));
                },
                SupervisorView::Discovery=>{
            ui.horizontal(|ui|{ui.label(tr("Model / API search","Пошук моделі / API"));edit_context(ui.text_edit_singleline(&mut self.model_filter),uk,false,true);});
            ui.checkbox(&mut self.follow_log,tr("Follow activity log","Стежити за журналом"));
            egui::CollapsingHeader::new(tr("Add / approve APIs","Додавання та дозволи API")).default_open(false).show(ui,|ui|{
                ui.small(tr("Reference candidates only. Verify current provider terms, anonymous access and quotas before approving. No automatic calls or keys.","Лише кандидати з довідника. Перед дозволом перевірте чинні умови, анонімний доступ та квоти. Без автоматичних запитів або ключів."));
                let editable=self.config.approved&&!self.lane_running(Mode::PublicWatch)&&self.route_rx.is_none()&&self.provider_rx.is_none();
                if let Ok(candidates)=blackchpok_point_edit::blackchpok_discovery::blackchpok_reference_candidates(){
                    for candidate in candidates{
                        ui.horizontal_wrapped(|ui|{
                            ui.label(&candidate.endpoint);ui.hyperlink_to(tr("Provider documentation","Документація провайдера"),&candidate.docs);
                            if ui.add_enabled(editable,egui::Button::new(tr("Select","Вибрати"))).clicked(){self.route_endpoint=candidate.endpoint.clone();self.route_rule=candidate.rule.clone();self.route_parallel.clear();self.route_spacing.clear();self.route_reviewed=false;}
                        });
                    }
                }
                ui.separator();
                ui.add_enabled(self.config.approved,egui::Checkbox::new(&mut self.directory_auto,tr("Automatically search public web and directories","Автоматично шукати у відкритому вебі та каталогах")));
                if ui.add_enabled(self.config.approved&&self.directory_rx.is_none(),egui::Button::new(tr("Search public web and directories","Пошук у відкритому вебі та каталогах"))).clicked(){self.scan_directories(root,ctx,true);}
                if self.directory_rx.is_some(){ui.spinner();}
                if !self.directory_status.is_empty(){ui.small(&self.directory_status);}
                ui.small(tr("Saved hints are unreviewed, not live availability or permission. Scans continue while this panel is open, even with setup collapsed.","Збережені підказки не є дозволом або доказом доступності. Пошук триває, поки панель відкрита, навіть зі згорнутими налаштуваннями."));
                egui::ScrollArea::vertical().id_salt("directory-hints").max_height(160.).show(ui,|ui|{
                    for endpoint in &self.directory_hints{
                        if self.directory_identity.as_deref()!=Some(self.config.profile.as_str())||(!self.model_filter.is_empty()&&!endpoint.to_lowercase().contains(&self.model_filter.to_lowercase())){continue;}
                        ui.horizontal_wrapped(|ui|{
                            ui.label(endpoint);
                            if ui.add_enabled(editable,egui::Button::new(tr("Select","Вибрати"))).clicked(){self.route_endpoint=endpoint.clone();self.route_rule.clear();self.route_parallel.clear();self.route_spacing.clear();self.route_reviewed=false;}
                        });
                    }
                });
                ui.add_enabled_ui(editable,|ui|{
                    let mut changed=false;
                    ui.label(tr("Provider address","Адреса провайдера"));
                    changed|=edit_context(ui.text_edit_singleline(&mut self.route_endpoint),uk,false,editable).changed();
                    ui.horizontal_wrapped(|ui|{
                        for (rule,label) in [("suffix",tr("Free model suffix","Позначка безкоштовної моделі")),("billing",tr("Zero-price catalog","Нульова ціна в каталозі")),("anonymous",tr("Reviewed anonymous access","Перевірений анонімний доступ"))]{
                            changed|=ui.selectable_value(&mut self.route_rule,rule.to_owned(),label).changed();
                        }
                    });
                    ui.horizontal_wrapped(|ui|{
                        ui.label(tr("Documented parallel requests","Дозволена паралельність"));
                        changed|=edit_context(ui.add(egui::TextEdit::singleline(&mut self.route_parallel).desired_width(70.)),uk,false,editable).changed();
                        ui.label(tr("Minimum interval, ms","Мін. інтервал, мс"));
                        changed|=edit_context(ui.add(egui::TextEdit::singleline(&mut self.route_spacing).desired_width(90.)),uk,false,editable).changed();
                    });
                    if changed{self.route_reviewed=false;}
                    if ui.button(tr("Add reviewed route to list","Додати перевірений API до списку")).clicked(){
                        match reviewed_route_line(&self.route_endpoint,&self.route_rule,&self.route_parallel,&self.route_spacing){
                            Ok(line)=>{
                                let mut next=self.route_draft.clone();
                                if !next.is_empty()&&!next.ends_with('\n'){next.push('\n');}
                                next.push_str(&line);
                                if blackchpok_point_edit::blackchpok_discovery::blackchpok_parse_manifest(next.as_bytes()).is_ok(){
                                    self.route_draft=next;self.route_reviewed=false;self.route_error.clear();
                                }else{self.route_error="Duplicate or invalid route list".into();}
                            },
                            Err(e)=>self.route_error=e.to_string(),
                        }
                    }
                    ui.small(format!("{}: {}",tr("Reviewed draft routes","API у чернетці"),self.route_draft.lines().filter(|l|!l.trim().is_empty()&&!l.starts_with('#')).count()));
                });
                egui::CollapsingHeader::new(tr("Advanced import / TSV","Розширений імпорт / TSV")).show(ui,|ui|{
                    ui.small(tr("HTTPS base, catalog rule, parallel requests, minimum interval in ms.","HTTPS-адреса, правило каталогу, паралельність, інтервал у мс."));
                    if edit_context(ui.add_enabled(editable,egui::TextEdit::multiline(&mut self.route_draft).desired_rows(4).code_editor()),uk,false,editable).changed(){self.route_reviewed=false;}
                    if ui.add_enabled(editable&&!self.config.routes.is_empty(),egui::Button::new(tr("Load current reviewed list","Завантажити чинний список API"))).clicked(){
                        match executable(&self.config.routes).and_then(|p|{let mut raw=Vec::new();fs::File::open(p)?.take(1024*1024+1).read_to_end(&mut raw)?;blackchpok_point_edit::blackchpok_discovery::blackchpok_parse_manifest(&raw).map_err(|_|invalid("Invalid existing route list"))?;String::from_utf8(raw).map_err(|_|invalid("Invalid route encoding"))}){
                            Ok(raw)=>{self.route_draft=raw;self.route_reviewed=false;},
                            Err(e)=>self.route_error=e.to_string(),
                        }
                    }
                });
                ui.add_enabled(editable,egui::Checkbox::new(&mut self.route_reviewed,tr("I reviewed these routes and their actual request limits","Я перевірив ці API та їхні фактичні ліміти запитів")));
                if ui.add_enabled(editable&&self.route_reviewed,egui::Button::new(tr("Approve route list","Дозволити список API"))).clicked(){self.save_routes(root,ctx);}
                if self.route_rx.is_some(){ui.spinner();}
                if !self.route_error.is_empty(){ui.colored_label(ui.visuals().error_fg_color,&self.route_error);}
            });
            let mut refresh=false;let mut change=None;let mut selected=None;
            if self.provider_identity.as_ref()!=Some(&(self.config.profile.clone(),self.config.routes.clone())){self.providers.clear();}
            egui::CollapsingHeader::new(tr("Discovery · approved APIs and history","Discovery · дозволені API та історія")).default_open(true).show(ui,|ui|{
                let ready=self.config.approved&&self.provider_rx.is_none();
                if ui.add_enabled(ready,egui::Button::new(tr("Read / refresh approved routes","Прочитати / оновити дозволені API"))).clicked(){refresh=true;}
                if self.provider_rx.is_some(){ui.spinner();}
                if self.config.routes.is_empty(){ui.small(tr("No approved APIs yet. Discovery candidates remain available for review; local migration is independent.","Дозволених API ще немає. Знайдені адреси доступні для перевірки; локальна міграція працює незалежно."));}
                if !self.provider_error.is_empty(){ui.colored_label(ui.visuals().error_fg_color,&self.provider_error);}
                ui.small(tr("Toggle only the existing public-work permission. Re-enable does not clear quota fences or approve new APIs. In-flight requests may finish.","Перемикач змінює лише наявний дозвіл публічної роботи. Увімкнення не скасовує квоти й не схвалює нові API. Поточні запити можуть завершитися."));
                let query=self.model_filter.to_lowercase();
                egui::ScrollArea::vertical().id_salt("approved-api-history").max_height(240.).show(ui,|ui|{
                    for row in &self.providers{
                        if !query.is_empty()&&!row.endpoint.to_lowercase().contains(&query){continue;}
                        ui.group(|ui|{
                            ui.horizontal_wrapped(|ui|{
                                ui.strong(&row.endpoint);
                                if let Some(enabled)=row.enabled{
                                    let mut next=enabled;
                                    if ui.add_enabled(ready,egui::Checkbox::new(&mut next,tr("Public work enabled","Публічна робота дозволена"))).changed(){change=Some((row.endpoint.clone(),next));}
                                }else{ui.small(tr("Permission evidence unavailable","Доказ дозволу недоступний"));}
                                if ui.add_enabled(ready,egui::Button::new(tr("Model history","Історія моделей"))).clicked(){selected=Some(row.endpoint.clone());}
                            });
                            if let Some(h)=&row.history{
                                ui.label(format!("{}: {} / {} / {} / {}",tr("Historical cycles / probes / verified / rejected","Історія: цикли / запити / перевірені / відхилені"),h.cycles,h.attempted,h.verified,h.rejected));
                                if h.in_flight{ui.small(tr("Last committed cycle in flight (not live proof)","Останній запис циклу незавершений (не доказ онлайн)"));}
                                if let Some(hold)=h.hold{ui.small(format!("{}: {hold:?}",tr("Persisted hold","Збережене блокування")));}
                                if h.next_due_ms>0{
                                    let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|v|v.as_millis().min(u64::MAX as u128) as u64).unwrap_or(0);
                                    if now>0{ui.small(format!("{}: {} s",tr("Earliest next check (snapshot)","Найраніша наступна перевірка (знімок)"),h.next_due_ms.saturating_sub(now)/1000));}
                                }
                            }else if row.history_error{ui.small(tr("History invalid or temporarily unreadable","Історія пошкоджена або тимчасово недоступна"));}
                            else{ui.small(tr("No recorded cycle","Немає записаних циклів"));}
                        });
                    }
                });
            });
            if let Some(endpoint)=selected{self.history_endpoint=Some(endpoint);refresh=true;}
            if let Some(endpoint)=&self.history_endpoint{
                if let Some(row)=self.providers.iter().find(|r|&r.endpoint==endpoint){
                    egui::CollapsingHeader::new(tr("Saved model activity (historical)","Збережена активність моделей (історична)")).default_open(true).show(ui,|ui|{
                        ui.small(endpoint);
                        ui.small(tr("Last 512 completed-cycle events per API. Not evidence of a live connection.","Останні 512 подій завершених циклів API. Не доказ підключення зараз."));
                        ui.horizontal(|ui|{ui.label(tr("Filter model/events","Фільтр моделей/подій"));edit_context(ui.text_edit_singleline(&mut self.activity_filter),uk,false,true);});
                        if let Some(rows)=&row.activity{
                            let query=self.activity_filter.to_lowercase();
                            let lines=rows.iter().filter(|r|query.is_empty()||r.model.to_lowercase().contains(&query)||r.kind.contains(&query)||r.detail.to_lowercase().contains(&query))
                                .map(|r|format!("{}\t{}\t{}\t{}",r.at_ms,r.model,r.kind,r.detail)).collect::<Vec<_>>();
                            egui::ScrollArea::vertical().id_salt("persisted-model-history").max_height(220.).stick_to_bottom(self.follow_log).show(ui,|ui|{
                                for line in lines{ui.add(egui::Label::new(egui::RichText::new(line).monospace()).wrap());}
                            });
                        }else if row.activity_error{ui.small(tr("Activity history invalid or unavailable","Історія активності пошкоджена або недоступна"));}
                        else{ui.small(tr("Read / refresh to load the selected history","Оновіть для читання вибраної історії"));}
                    });
                }
            }
            if refresh||change.is_some(){self.refresh_providers(root,ctx,change);}
                },
                SupervisorView::Activity=>{
                    ui.checkbox(&mut self.follow_log,tr("Follow activity log","Стежити за журналом"));
                    if self.local.is_none()&&self.discovery.is_none(){ui.label(tr("No worker activity yet","Ще немає активності процесів"));}
            for job in [&self.local,&self.discovery].into_iter().flatten(){
                ui.separator();let s=lock(&job.state);let running=job.running();
                ui.horizontal_wrapped(|ui|{
                    ui.strong(job.mode.title(uk));if running{ui.spinner();}
                    ui.label(format!("{}: {} s",tr("Elapsed","Час"),s.elapsed.unwrap_or_else(||job.started.elapsed()).as_secs()));

                });
                ui.horizontal_wrapped(|ui|{
                    if let Some(n)=s.inventory{ui.label(format!("{}: {n}",tr("Files","Файли")));}
                    if let Some((exact,stale,unknown,fallback))=s.schedule{
                        if fallback{
                            ui.label(tr("Plan unavailable: inventory order","Карта недоступна: порядок інвентарю"));
                        }else{
                            ui.label(tr("Module dependency order (advisory)","Порядок залежностей модулів (рекомендаційний)"));
                            ui.label(format!("{}: {exact} / {stale} / {unknown}",tr("Exact / stale / unknown routes","Точні / застарілі / невідомі маршрути")));
                        }
                    }
                    if let Some([scanned,unavailable,edges])=s.import_priority{
                        ui.label(format!("{}: {scanned} / {unavailable} · {edges}",tr("Import scan / unavailable · advisory edges","Аналіз імпортів / недоступно · рекомендаційні зв'язки")));
                    }
                    if s.interface_failures>0{
                        ui.label(format!("{}: {}",tr("Failed interface checks","Невдалі перевірки зв’язків модулів"),s.interface_failures))
                            .on_hover_text(tr("The draft still fails to compile with the reviewed module. Repair remains available.",
                                "Чернетка не компілюється навіть із перевіреним модулем. Виправлення залишається доступним."));
                    }
                    if s.interface_reviews>0{ui.label(format!("{}: {}",tr("Interface review events","Події перевірки зв’язків модулів"),s.interface_reviews));}
                    if s.dependency_reviews>0{ui.label(format!("{}: {}",tr("Dependency review events","Події перевірки залежностей"),s.dependency_reviews));}
                    if s.machine_repairs>0{ui.label(format!("{}: {}",tr("Machine repair drafts","Чернетки машинного ремонту"),s.machine_repairs));}
                    if let Some(n)=s.round{ui.label(format!("{}: {n}",tr("Repair round","Прохід виправлення")));}
                    if let Some(v)=&s.strategy{ui.label(format!("{}: {v}",tr("Last strategy","Остання стратегія")));}
                    if let Some(v)=&s.last_model_issue{ui.label(format!("{}: {v}",tr("Last model issue","Остання помилка моделі")));}
                    if s.duplicates>0{ui.label(format!("{}: {}",tr("Duplicate repairs skipped","Повторні компіляції пропущено"),s.duplicates));}
                    if running{if let Some(n)=s.retry_wait{ui.label(format!("{}: {n} s",tr("Last retry backoff","Остання пауза повтору")));}}
                    ui.label(format!("{}: {}",tr("New drafts","Нові чернетки"),s.drafts));
                    if let Some(n)=s.stage_queued{ui.label(format!("{}: {n}",tr("Staged originals","Збережені оригінальні чернетки")));}
                    if let Some(state)=s.memory_pressure.as_deref(){
                        ui.label(match state{
                            "Normal"=>tr("RAM: normal","RAM: норма"),
                            "Hold"=>tr("RAM pressure: new work paused","RAM: нові завдання призупинено"),
                            _=>tr("RAM: unavailable measurement","RAM: вимірювання недоступне"),
                        });
                    }
                    if let Some(n)=s.cpu_busy{ui.label(format!("CPU: {n}%"));}
                    if s.cpu_paced{ui.label(tr("CPU busy: compiler paced","CPU завантажено: темп компіляції знижено"));}
                    if let Some(t)=s.gpu_temp{ui.label(format!("GPU: {t} °C"));}
                    else if s.gpu_sample_seen{ui.label(tr("GPU temperature unavailable","Температура GPU недоступна"));}
                    if let Some(n)=s.gpu_free{ui.label(format!("{}: {n} MiB",tr("VRAM free","Вільна VRAM")));}
                    if let Some(n)=s.gpu_busy{ui.label(format!("GPU: {n}%"));}
                    if s.gpu_hot{ui.label(tr("GPU cooling: new inference paused","Охолодження GPU: нову генерацію призупинено"));}
                    if s.storage_wait{ui.label(tr("Storage reserve: new work paused","Резерв диска: нові завдання призупинено"));}
                    if s.compiler_deferred{ui.label(tr("Compiler deferred / reconnecting; drafts retained","Компілятор відкладено / відновлюється; чернетки збережено"));}
                    if s.compiler_reconnects>0{ui.label(format!("{}: {}",tr("Compiler reconnect attempts","Спроби відновлення компілятора"),s.compiler_reconnects));}
                    if s.parts_saved>0{ui.label(format!("{}: {}",tr("New saved parts","Нові збережені частини"),s.parts_saved));}
                    if s.evidence_held>0{ui.label(format!("{}: {}",tr("Invalid evidence events","Події пошкоджених доказів"),s.evidence_held));}
                    if let Some(n)=s.knowledge_available{
                        ui.label(format!("{}: {n} / {} {}",tr("Public references available","Доступні публічні джерела"),s.knowledge_fresh.unwrap_or(0),tr("refreshed","оновлено")));
                    }
                    ui.label(format!("{}: {}",tr("Synthetic replies","Тестові відповіді"),s.replies));
                    if s.point_drafts>0{ui.label(format!("{}: {}",tr("Cloud point proposals (partial)","Хмарні точкові пропозиції (часткові)"),s.point_drafts));}
                    if s.calibrations>0{ui.label(format!("{}: {}",tr("Cloud calibration results","Результати калібрування ШІ"),s.calibrations));}
                    ui.label(format!("{}: {}",tr("Compiler events","Події компілятора"),s.compiler));
                    ui.label(format!("{}: {}",tr("Failure events","Події помилок"),s.failures));
                });
                if let Some(v)=s.review{
                    ui.label(format!("{}: {} · {}: {}",tr("Sources inspected","Джерела в огляді"),v[0],tr("Declaration candidates","Кандидати оголошень"),v[1]));
                    ui.label(format!("{}: {} · {}: {}",tr("Reviewed references, not parity","Перевірені маршрути, не еквівалентність"),v[2],tr("Need route review","Потребують маршруту"),v[3]));
                    ui.label(format!("{}: {} / {} / {} / {}",tr("Ambiguous / unmapped / non-product / partial","Неоднозначні / без карти / непродуктові / часткові"),v[4],v[5],v[6],v[7]));
                    ui.label(format!("{}: {} / {} · {}: {} / {}",tr("Incomplete / unavailable sources","Неповні / недоступні джерела"),v[8],v[9],tr("Unconfirmed / stale references","Непідтверджені / застарілі маршрути"),v[10],v[11]));
                }
                if let (Some(n),Some(total))=(s.metadata_ready,s.inventory){
                    if total>0&&n<=total{
                        ui.add(egui::ProgressBar::new(n as f32/total as f32).text(format!("{}: {n}/{total}",tr("Metadata compiled, not accepted","Метадані скомпільовано, не прийнято"))));
                    }
                }
                if let Some(v)=s.imports{
                    ui.label(format!("{}: {} / {} / {} / {} / {}",tr("Import candidates: tracked / ambiguous / unresolved / self / partial","Імпорти: знайдені / неоднозначні / невідомі / самопосилання / часткові"),v[0],v[1],v[2],v[3],v[4]));
                }
                if s.handoff_deferred{ui.label(tr("Handoff deferred: disk reserve","Пакет відкладено: резерв диска"));}
                if s.idle_watch{ui.label(tr("Local metadata complete; continuing watch (not acceptance)","Локальна компіляція завершена; спостереження триває (не приймання)"));}
                if let Some(v)=s.whole{
                    ui.label(format!("{}: {} / {} / {} / {}",tr("Whole cloud candidates: compiled / failed / held / repaired","Цілі хмарні кандидати: компіляція / помилка / відкладено / виправлено"),v[0],v[1],v[2],v[3]));
                }
                if let Some(v)=s.assembly_repair{
                    ui.label(format!("{}: {} / {} / {}",tr("Cloud assembly repair: compiled / failed / held","Виправлення хмарних збірок: компіляція / помилка / відкладено"),v[0],v[1],v[2]));
                }
                if let Some(v)=s.assembly{
                    ui.label(format!("{}: {} / {} / {} / {} / {}",tr("Cloud assembly sweep: compiled / failed / held / incomplete / reused (not acceptance)","Складання хмарних фрагментів: компіляція / помилка / відкладено / неповні / повторно використані (не приймання)"),v[0],v[1],v[2],v[3],v[4]));
                }
                if let Some(v)=s.contract{
                    ui.label(format!("{}: {} / {} / {} / {}",tr("Bounded contract screens: passed / failed / pending / held (not acceptance)","Обмежені перевірки контракту: успіх / помилка / очікує / відкладено (не приймання)"),v[0],v[1],v[2],v[3]));
                }
                if let Some(n)=s.handoff_count{ui.label(format!("{}: {n}",tr("Candidates in latest handoff, not accepted","Кандидати в останньому пакеті, не прийнято")));}
                if let Some(n)=s.handoff_invalid{ui.label(format!("{}: {n}",tr("Invalid evidence excluded from handoff","Пошкоджені докази виключено з пакета")));}
                if let Some(path)=&s.handoff{
                    ui.label(tr("Local candidate handoff (review before sharing)","Локальний пакет кандидатів (перевірте перед передаванням)"));
                    ui.label(path);
                }
                if let Some(outcome)=&s.outcome{ui.label(outcome);}
                ui.small(format!("{}: {}/{}",tr("Log tail","Хвіст журналу"),s.rows.len(),s.lines));
                egui::ScrollArea::vertical().id_salt(job.mode.flag()).max_height(240.).stick_to_bottom(self.follow_log).show(ui,|ui|{
                    for row in &s.rows{ui.add(egui::Label::new(egui::RichText::new(row).monospace()).wrap());}
                });
            }
                },
            }
            ui.small(tr("Stop waits for both workers. The next Start resumes from saved checkpoints.",
                "Зупинка очікує завершення обох процесів. Наступний старт продовжить роботу зі збереженої точки."));
        });
        });
        if stop_requested{self.request_stop();return;}
        if self.setup.is_some(){self.finish_setup(ctx,root,allow_start&&!model_loaded,uk);return;}
        if let Some(mode)=start{self.start(root,mode,ctx);}else{self.advance_cloud(root,ctx,allow_start);}
        if allow_start{self.maintain_directory(root,ctx);}
    }
}
#[cfg(test)]
mod tests{
    use super::*;

    #[test]
    fn prepared_native_descriptor_is_bounded_and_stop_wins_over_delivery(){
        let tmp=tempfile::tempdir().unwrap();
        let root=tmp.path().join("repo");
        let private=tmp.path().join("private");
        fs::create_dir_all(root.join("target/release")).unwrap();
        fs::create_dir(&private).unwrap();
        let exe=root.join("target/release").join(binary_name());
        let bridge=private.join("blackchpok_native_bridge.dll");
        let model=private.join("local model.gguf");
        for f in [&exe,&bridge,&model]{fs::write(f,b"synthetic").unwrap();}
        let hash=blackchpok_point_edit::blackchpok_verification_compiler::sha256(b"synthetic");
        let line=format!("BC_NATIVE_READY_1\t{}\t{}\t{}\t{}\t{}\tauto\t1\t{}\tsha256:{}\t\t\t60\tEND",
            private.display(),"a".repeat(40),model.display(),bridge.display(),hash,exe.display(),"b".repeat(64));
        let config=decode_prepared(&root,&line).unwrap();
        let plan=config.plan(&root,Mode::EmbeddedContinuous).unwrap();
        assert_eq!(plan.args[0],"--pipeline-native-watch");
        assert_eq!(plan.args[4],"native://blackchpok");
        assert!(plan.local_key.is_none());
        assert!(!plan.prepared.contains_key("PATH"));
        assert_eq!(plan.prepared.get("BLACKCHPOK_GUARDIAN_CARGO_PROFILE").map(String::as_str),Some(""));
        let v2=line.replacen("BC_NATIVE_READY_1","BC_NATIVE_READY_2",1).replace("\tEND",&format!("\t{}\tEND","c".repeat(64)));
        let configured=decode_prepared(&root,&v2).unwrap();
        assert_eq!(configured.prepared.get("BLACKCHPOK_GUARDIAN_CARGO_PROFILE").map(String::as_str),Some("c".repeat(64).as_str()));
        assert!(decode_prepared(&root,&v2.replace(&"c".repeat(64),"invalid")).is_err());
        for bad in [line.replace("END",""),format!("{line}\tEXTRA"),line.replace("auto","-x"),line.replace("sha256:","other:")]{
            assert!(decode_prepared(&root,&bad).is_err());
        }
        fs::write(&bridge,b"changed").unwrap();
        assert!(decode_prepared(&root,&line).is_err());
        assert!(bootstrap_files(&root,&exe).is_err());
        // Invalid executable keeps the fixture from launching any worker.
        let mut choice=Panel::new(&root);
        choice.config.online_knowledge=false;
        choice.config.cloud_with_continuous=false;
        let mut prepared=config.clone();
        prepared.exe.clear();
        prepared.online_knowledge=true;
        prepared.cloud_with_continuous=true;
        let (tx,rx)=mpsc::channel();
        choice.setup=Some(Setup{stop:Arc::new(AtomicBool::new(false)),rx,started:Instant::now()});
        assert!(tx.send(Ok(prepared)).is_ok());
        choice.finish_setup(&egui::Context::default(),&root,true,false);
        assert!(!choice.config.cloud_with_continuous&&!choice.config.online_knowledge&&!choice.running());
        let mut p=Panel::new(&root);
        let (tx,rx)=mpsc::channel();
        p.setup=Some(Setup{stop:Arc::new(AtomicBool::new(false)),rx,started:Instant::now()});
        assert!(p.running()&&p.reserves_model());
        assert!(tx.send(Ok(config)).is_ok());
        p.request_stop();
        p.finish_setup(&egui::Context::default(),&root,true,false);
        assert!(!p.running()&&!p.config.approved&&p.local.is_none()&&p.discovery.is_none());
    }
    #[cfg(windows)]
    #[test]
    fn actual_release_layout_matches_pinned_installer(){
        let root=Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
        for name in ["blackchpok.exe","blackchpok_dx12.exe","blackchpok-menu.exe"]{
            let exe=root.join("rust/native_menu/target/release").join(name);
            if exe.is_file()&&root.join("target/release").join(binary_name()).is_file(){
                bootstrap_files(&root,&exe).unwrap();
            }
        }
    }
    #[test]
    fn normal_installation_can_offer_embedded_start_without_launcher_env(){
        let tmp=tempfile::tempdir().unwrap();
        let repo=tmp.path();
        let mut c=Config::new(repo);
        c.approved=false;c.session=None;
        assert!(matches!(Preparation::inspect(&c,repo),Preparation::Launcher|Preparation::Revision|Preparation::Supervisor));
        let panel=Panel::new(repo);
        assert!(panel.start_status(true,false,Preparation::Launcher,false).is_err());
        assert!(panel.start_status(true,false,Preparation::Bootstrap,false).is_ok());
        assert!(panel.start_status(true,true,Preparation::Bootstrap,false).is_err());
    }
    #[test]
    fn native_stop_is_consumed_only_after_both_workers_exit(){
        let tmp=tempfile::tempdir().unwrap();let path=tmp.path().join("STOP-MIGRATION");
        let mut panel=Panel::new(tmp.path());
        let (done,wait)=mpsc::channel::<()>();
        let local=Job{mode:Mode::EmbeddedContinuous,started:Instant::now(),
            state:Arc::new(Mutex::new(Snapshot::default())),stop:Arc::new(AtomicBool::new(true)),
            can_stop:true,worker:thread::spawn(||{}),review_source:None,final_review_submitted:false,final_review_pending:false};
        lock(&local.state).outcome=Some("stopped".into());
        lock(&local.state).own_stop=Some(stop_marker(&path).unwrap());
        panel.local=Some(local);
        panel.discovery=Some(Job{mode:Mode::PublicWatch,started:Instant::now(),
            state:Arc::new(Mutex::new(Snapshot::default())),stop:Arc::new(AtomicBool::new(true)),
            can_stop:true,worker:thread::spawn(move||{let _=wait.recv();}),review_source:None,final_review_submitted:false,final_review_pending:false});
        let ctx=egui::Context::default();panel.poll(&ctx);assert!(path.exists());
        done.send(()).unwrap();
        while panel.running(){thread::yield_now();}
        panel.poll(&ctx);
        assert!(!path.exists(),"own stop marker blocks next Start");
        lock(&panel.local.as_ref().unwrap().state).own_stop=Some(stop_marker(&path).unwrap());
        fs::write(&path,b"foreign").unwrap();
        panel.poll(&ctx);assert_eq!(fs::read(&path).unwrap(),b"foreign");
        assert!(!panel.message.is_empty());
    }

    #[test]
    fn monitor_unprepared_is_disabled_and_hide_is_not_stop(){
        for (width,uk) in [(980.,true),(360.,false)]{
            let root=Path::new(".");
            let mut p=Panel::new(root);p.open=true;p.config.approved=false;p.config.revision.clear();
            let ctx=egui::Context::default();
            let frame=|p:&mut Panel,events|{
                let _=ctx.run(egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(width,1276.))),events,..Default::default()},|ctx|{
                    egui::CentralPanel::default().show(ctx,|ui|p.draw_body(ui,ctx,uk,root,true,false));
                });
            };
            for _ in 0..4{frame(&mut p,vec![]);}
            for start in [false,true]{
                let (rect,enabled)=ctx.data(|d|d.get_temp::<(egui::Rect,bool)>(egui::Id::new(("monitor-action",start))).unwrap());
                assert!(!enabled&&rect.right()<=width);
            }
            let pos=ctx.data(|d|d.get_temp::<egui::Rect>(egui::Id::new("monitor-hide")).unwrap()).center();
            for pressed in [true,false]{
                frame(&mut p,vec![egui::Event::PointerMoved(pos),egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:Default::default()}]);
            }
            assert!(!p.open&&!p.config.approved&&!p.running()&&p.route_rx.is_none());
        }
    }

    #[test]
    fn preflight_cannot_approve_or_ignore_stop_marker(){
        let temp=tempfile::tempdir().unwrap();
        let root=temp.path().join("repo");let private=temp.path().join("private");
        fs::create_dir(&root).unwrap();fs::create_dir(&private).unwrap();
        let mut p=Panel::new(&root);
        let c=&mut p.config;c.approved=true;c.revision.clear();
        assert_eq!(Preparation::inspect(c,&root),Preparation::Revision);
        c.revision="a".repeat(40);c.exe=root.join(binary_name()).display().to_string();
        assert_eq!(Preparation::inspect(c,&root),Preparation::Supervisor);
        fs::write(&c.exe,b"fixture only").unwrap();
        c.profile=root.display().to_string();
        assert_eq!(Preparation::inspect(c,&root),Preparation::Profile);
        c.profile=private.display().to_string();c.native_model=private.join("fake.gguf").display().to_string();
        assert_eq!(Preparation::inspect(c,&root),Preparation::Model);
        fs::write(&c.native_model,b"fixture only").unwrap();
        let marker=private.join(Mode::EmbeddedContinuous.marker().unwrap());
        stop_marker(&marker).unwrap();
        assert_eq!(Preparation::inspect(c,&root),Preparation::Stopped);
        assert!(marker.exists());
        c.approved=false;
        assert_ne!(Preparation::inspect(c,&root),Preparation::Ready);
        assert!(!c.approved);
        assert!(p.start_status(true,false,Preparation::Checking,false).is_err());
        assert!(p.start_status(true,true,Preparation::Ready,true).is_err());
        assert!(p.start_status(true,false,Preparation::Ready,true).is_ok());
    }

    #[test]
    fn hidden_monitor_dispatches_completed_route_once_and_respects_stop(){
        let root=Path::new(".");
        let ctx=egui::Context::default();
        let mut p=Panel::new(root);
        p.open=false;
        p.config.approved=true;p.config.cloud_with_continuous=true;p.directory_auto=true;
        p.config.exe=String::new(); // force preflight refusal, no executable/network
        p.config.profile.clear();p.config.routes.clear();
        let (done,wait)=mpsc::channel::<()>();
        p.local=Some(Job{mode:Mode::EmbeddedContinuous,started:Instant::now(),
            state:Arc::new(Mutex::new(Snapshot::default())),stop:Arc::new(AtomicBool::new(false)),
            can_stop:true,worker:thread::spawn(move||{let _=wait.recv();}),review_source:None,final_review_submitted:false,final_review_pending:false});
        let route=|p:&mut Panel|{
            let (tx,rx)=mpsc::channel();p.route_rx=Some(rx);
            p.route_identity=Some((p.config.profile.clone(),p.config.routes.clone()));
            tx.send(Ok(PathBuf::from("fixture-route"))).unwrap();
            p.poll(&ctx);
        };
        route(&mut p);assert!(p.cloud_pending);
        p.draw(&ctx,false,root,false,false);
        assert!(p.cloud_pending&&p.message.is_empty());
        p.draw(&ctx,false,root,true,false);
        assert!(!p.cloud_pending&&!p.message.is_empty());
        assert!(p.lane_running(Mode::Local)&&p.discovery.is_none());
        p.message.clear();p.draw(&ctx,false,root,true,false);
        assert!(p.message.is_empty());
        route(&mut p);p.request_stop();route(&mut p);
        p.draw(&ctx,false,root,true,false);
        assert!(!p.cloud_pending&&p.message.is_empty());
        done.send(()).unwrap();p.local.take().unwrap().worker.join().unwrap();
    }

    #[test]
    fn monitor_projects_typed_request_failure_without_double_count_or_raw_text(){
        let mut s=Snapshot::default();
        let valid=b"LOCAL_REQUEST\tstage=Backend\toutcome=Some(Truncated)\tprompt_tokens=Some(100)\tprompt_ready=Some(100)\tgenerated=Some(16)\tbudget=Some(16)\telapsed_ms=25";
        s.line(valid,true,false);s.line(valid,false,true);
        assert_eq!(s.local.request_failures,0);
        s.line(valid,false,false);
        s.line(b"UI_LOCAL_STATE\tfailed\tTruncated",false,false);
        assert_eq!((s.local.request_failures,s.local.errors,s.local.output),(1,1,0));
        assert_eq!(s.local.last_request_failure.as_ref().unwrap().generated,Some(16));
        s.line(b"LOCAL_REQUEST\tstage=Backend\toutcome=Some(Cancelled)\tprompt_tokens=Some(100)\tprompt_ready=None\tgenerated=None\tbudget=Some(16)\telapsed_ms=9",false,false);
        assert_eq!((s.local.request_failures,s.local.request_cancelled),(1,1));
        assert_eq!(s.local.last_request_failure.as_ref().unwrap().generated,None);
        for bad in [
            "LOCAL_REQUEST\tstage=Backend\toutcome=Some(PRIVATE_TEST_SECRET)\tprompt_tokens=None\tprompt_ready=None\tgenerated=None\tbudget=None\telapsed_ms=9",
            "LOCAL_REQUEST\tstage=Backend\toutcome=Some(Truncated)\tprompt_tokens=Some(10)\tprompt_ready=Some(11)\tgenerated=Some(17)\tbudget=Some(16)\telapsed_ms=9",
            "LOCAL_REQUEST\tstage=Backend\toutcome=Some(Truncated)\tprompt_tokens=None\tprompt_ready=None\tgenerated=None\tbudget=None\telapsed_ms=9\textra=PRIVATE_TEST_SECRET"]{
            s.line(bad.as_bytes(),false,false);
        }
        assert_eq!((s.local.request_failures,s.local.request_cancelled),(1,1));
        assert!(!critical_report(&s).contains("PRIVATE_TEST_SECRET"));
        assert!(critical_report(&s).contains("generated=None"));
        s.line(b"MIGRATION_IMPORT_PRIORITY\tscanned=5\tunavailable=2\tedges=4\taccepted=0",false,false);
        s.line(b"MIGRATION_IMPORT_PRIORITY\tscanned=9\tunavailable=0\tedges=4\taccepted=1",false,false);
        assert_eq!(s.import_priority,Some([5,2,4]));
        s.line(b"Eligible Python source files: 7",false,false);
        s.line(b"PIPELINE\tDependencyReview\t1/7\ta.py",false,false);
        s.line(b"PIPELINE\tMachineRepairDrafted\t2/7\tb.py",false,false);
        s.line(b"PIPELINE\tDependencyReview\t1/8\ta.py",false,false);
        s.line(b"PIPELINE\tInterfaceReview\t1/7\ta.py",false,false);
        s.line(b"PIPELINE\tInterfaceReview\t1/8\ta.py",false,false);
        assert_eq!((s.dependency_reviews,s.machine_repairs,s.interface_reviews),(1,1,1));
        s.line(b"PIPELINE\tInterfaceFailed\t1/7\tprivate_path.py",false,false);
        s.line(b"PIPELINE\tInterfaceFailed\t1/8\tprivate_path.py",false,false);
        s.line(b"PIPELINE\tInterfaceFailed\t1/7\tprivate_path.py",true,false);
        s.line(b"PIPELINE\tInterfaceFailed\t1/7\tprivate_path.py",false,true);
        let report=critical_report(&s);
        assert!(report.contains("interface_review_events=1 interface_failure_events=1"));
        assert!(!report.contains("private_path"));
        assert_eq!(s.accepted,None);
    }
    #[test]
    fn copy_feedback_is_exact_bilingual_bounded_and_failure_aware(){
        let payload="fixture log\nУкраїнська\n".to_owned();
        assert_eq!(copy_payload(payload.clone(),|value|{
            assert_eq!(value,payload);CopyFeedback::Copied
        }),CopyFeedback::Copied);
        assert_eq!(copy_payload(payload.clone(),|_|CopyFeedback::Failed),CopyFeedback::Failed);
        assert_eq!(copy_payload(payload,|_|CopyFeedback::Requested),CopyFeedback::Requested);
        assert_eq!(copy_payload(String::new(),|_|panic!("empty payload must not clear clipboard")),CopyFeedback::Empty);
        assert_eq!(CopyFeedback::Copied.label(true),"✓ Скопійовано");
        assert_eq!(CopyFeedback::Copied.label(false),"✓ Copied");
        assert_ne!(CopyFeedback::Failed.label(true),CopyFeedback::Copied.label(true));
        assert_ne!(CopyFeedback::Requested.label(false),CopyFeedback::Copied.label(false));
        let at=Instant::now();
        assert_eq!(copy_feedback_remaining(at,at),Some(COPY_FEEDBACK_TIME));
        assert_eq!(copy_feedback_remaining(at,at+Duration::from_millis(2499)),Some(Duration::from_millis(1)));
        assert_eq!(copy_feedback_remaining(at,at+COPY_FEEDBACK_TIME),None);
        assert_eq!(copy_feedback_remaining(at,at+Duration::from_secs(3)),None);
    }
    #[test]
    fn blackchpok_cloud_exhaustion_does_not_fabricate_quota_or_requests(){
        let mut s=Snapshot::default();
        let key=("https://fixture-a.example/v1".to_owned(),"fixture".to_owned());
        s.line(b"UI_CLOUD_MODEL\thttps://fixture-a.example/v1\tfixture\theld\tno_eligible_work",false,false);
        let row=&s.models[&key];
        assert_eq!(row.state,ModelState::Held);
        assert_eq!(row.detail,"no_eligible_work");
        assert_eq!((row.requests,row.errors,row.replies,row.drafts),(0,0,0,0));
        assert!(row.last_failure.is_none()&&row.cooldown.is_none());
        let mut out=String::new();diagnostic_snapshot(&mut out,&s,Duration::ZERO,true);
        assert!(out.contains("no_eligible_work=true"));
        s.line(b"UI_CLOUD_MODEL\thttps://fixture-a.example/v1\tfixture\theld\t",false,false);
        assert_ne!(s.models[&key].detail,"no_eligible_work");
        s.line(b"UI_CLOUD_MODEL\thttps://fixture-a.example/v1\tfixture\theld\tno_eligible_work",false,false);
        s.line(b"UI_CLOUD_MODEL\thttps://fixture-a.example/v1\tfixture\tprobe\t",false,false);
        assert_eq!(s.models[&key].state,ModelState::Generating);
        assert!(s.models[&key].detail.is_empty());
    }
    #[test]
    fn cloud_failure_reasons_survive_catalog_and_cooldown_without_exporting_secrets(){
        let mut s=Snapshot::default();
        let key=("https://fixture-a.example/v1".to_owned(),"fixture-model".to_owned());
        for detail in ["Timeout","QuotaRetry(120000)","HttpRejected(400)","PRIVATE_TEST_SECRET","Timeout"]{
            s.line(format!("UI_CLOUD_MODEL\t{}\t{}\tfailed\t{detail}",key.0,key.1).as_bytes(),false,false);
        }
        s.line(b"UI_CLOUD_MODEL\thttps://fixture-a.example/v1\tfixture-model\tcooldown\t60000 1",false,false);
        s.line(b"UI_CLOUD_MODEL\thttps://fixture-a.example/v1\tfixture-model\tcatalog\t",false,false);
        let row=&s.models[&key];
        assert_eq!(row.errors,5);assert_eq!(row.last_failure,Some(("Timeout",None)));
        assert_eq!(row.failures_by_reason["Timeout"],2);assert_eq!(row.failures_by_reason["Unknown"],1);
        assert_eq!(cloud_failure_reason("HttpRejected(400)"),("HttpRejected",Some(400)));
        assert_eq!(cloud_failure_reason("HttpRejected(700)"),("Unknown",None));
        let out=critical_report(&s);
        assert!(out.contains("last_reason=Timeout"));assert!(out.contains("HttpRejected:1"));
        assert!(out.contains("QuotaRetry:1"));assert!(out.contains("Timeout:2"));
        assert!(!out.contains("PRIVATE_TEST_SECRET")&&!out.contains("fixture-model")&&!out.contains("fixture-a.example"));
    }
    #[test]
    fn unified_diagnostics_contains_measurements_without_raw_secrets(){
        let mut s=Snapshot::default();
        s.inventory=Some(367);s.metadata_ready=Some(0);s.accepted=Some(0);
        s.local.rate=Some(26.03);s.local.context=Some(8192);s.local.address="PRIVATE_TEST_SECRET".into();
        s.local.detail="PRIVATE_TEST_SECRET".into();s.gpu_busy=Some(98);s.gpu_free=Some(777);
        s.rows.push_back("Authorization: Bearer PRIVATE_TEST_SECRET".into());
        s.handoff=Some("C:/PRIVATE_TEST_SECRET".into());
        s.active_file=Some(("Generating".into(),3,367,"private.py".into()));
        let endpoint="https://ai-gateway.kilo.ai/v1";
        let model="PRIVATE_TEST_SECRET";
        s.line(format!("UI_CLOUD_MODEL\t{endpoint}\t{model}\tfailed\tHttpRejected(400)").as_bytes(),false,false);
        let mut out=String::new();diagnostic_snapshot(&mut out,&s,Duration::from_secs(1111),true);
        for expected in ["elapsed_s=1111","inventory=Some(367)","accepted=Some(0)","last_measured_tok_s=Some(26.03)","gpu_busy_pct=Some(98)","provider=Kilo","HttpRejected","index=3 total=367"]{
            assert!(out.contains(expected),"missing {expected}");
        }
        for private in ["PRIVATE_TEST_SECRET","private.py",endpoint]{assert!(!out.contains(private));}
        let mut panel=Panel::new(Path::new("."));panel.gemini_input="PRIVATE_TEST_SECRET".into();
        panel.config.model="PRIVATE_TEST_SECRET".into();panel.message="PRIVATE_TEST_SECRET".into();
        let out=panel.diagnostics_report();
        assert!(out.contains("lane=local not_started")&&out.contains("lane=cloud not_started"));
        assert!(!out.contains("PRIVATE_TEST_SECRET"));
    }
    #[test]
    fn critical_report_never_exports_raw_stderr_or_secrets(){
        let mut s=Snapshot::default();
        s.line(b"Authorization: Bearer PRIVATE_TEST_SECRET",true,false);
        s.line(b"PIPELINE\tModelTruncated\t1/10\tfixture.py",false,false);
        let out=critical_report(&s);
        assert!(out.contains("ModelTruncated"));
        assert!(!out.contains("PRIVATE_TEST_SECRET"));assert!(!out.contains("fixture.py"));
        let mut panel=Panel::new(Path::new("."));
        panel.directory_auto=true;panel.cloud_pending=true;panel.request_stop();
        assert!(!panel.directory_auto&&!panel.cloud_pending);
    }
    #[test]
    fn empty_approved_route_list_is_normal_but_never_admits(){
        let base=std::env::temp_dir().join(format!("bc-empty-routes-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let root=base.join("repo");let private=base.join("private");
        fs::create_dir_all(&root).unwrap();fs::create_dir_all(&private).unwrap();
        struct Clean(PathBuf);impl Drop for Clean{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let _clean=Clean(base);
        let p=private.to_str().unwrap();
        assert!(provider_snapshot(&root,p,"",None,None).unwrap().is_empty());
        assert!(provider_snapshot(&root,p,"",Some(("https://example.org/v1".into(),true)),None).is_err());
        assert!(provider_snapshot(&root,p,"",None,Some("https://example.org/v1".into())).is_err());
        assert!(provider_snapshot(&root,p,"missing.tsv",None,None).is_err());
        assert_eq!(fs::read_dir(&private).unwrap().count(),0);
    }
    #[test]
    fn route_form_role_rehearsal_never_guesses_quota(){
        assert!(reviewed_route_line("https://example.org/v1","anonymous","","").is_err());
        assert!(reviewed_route_line("https://example.org/v1","","1","1000").is_err());
        assert!(reviewed_route_line("http://example.org/v1","anonymous","1","1000").is_err());
        assert!(reviewed_route_line("https://example.org/v1","anonymous","0","1000").is_err());
        assert_eq!(reviewed_route_line("https://EXAMPLE.org/v1/models","anonymous","2","1000").unwrap(),"https://example.org/v1\tanonymous\t2\t1000\n");
        let p=Panel::new(Path::new("."));
        assert!(!p.config.approved);assert!(!p.directory_auto);assert!(!p.cloud_pending);
        assert!(p.can_start(Mode::EmbeddedContinuous));
        assert!(p.can_start(Mode::PublicWatch));
    }

    #[test]
    fn autonomous_dock_has_no_outer_frame_or_transparent_gutter(){
        for background in [egui::Color32::from_rgb(29,34,44),egui::Color32::from_rgb(240,239,233),egui::Color32::from_rgb(9,9,9)]{
            let frame=monitor_dock_frame(background);
            assert_eq!(frame.fill,background);
            assert_eq!(frame.stroke,egui::Stroke::NONE);
            assert_eq!(frame.inner_margin,egui::Margin::same(0));
            assert_eq!(frame.outer_margin,egui::Margin::same(0));
        }
    }
    #[test]
    fn blackchpok_startup_inventory_line_restores_metrics_before_first_focus(){
        use blackchpok_point_edit::native_migration_pipeline::Report;
        let mut s=Snapshot::default();
        s.line(b"Eligible Python source files: 367",false,false);
        assert_eq!(s.metadata_ready,None);
        let report=Report{total:367,visited:148,metadata_ready:1,failed:142,held:5,pending:219,..Default::default()};
        s.line(report.blackchpok_inventory_round_line(734).as_bytes(),false,false);
        assert_eq!(coverage(&s),Some((1,367)));
        assert_eq!(s.round,Some(734));
        assert_eq!(s.round_counts,Some((5,142)));
        assert_eq!(s.pending_drafts,Some(219));
        assert_eq!(s.accepted,Some(0));
        assert!(s.active_file.is_none());
        assert!(s.processed.is_empty()); // summary does not forge per-file events
        s.line(b"MIGRATION_CONTRACT_SUMMARY\tpassed=0\tfailed=0\tpending=1\theld=0\taccepted=0",false,false);
        assert_eq!(s.contract,Some([0,0,1,0]));
        s.line(b"PIPELINE\tChunking\t213/367\tfixture.py",false,false);
        assert_eq!(s.metadata_ready,Some(1));
        assert_eq!(s.round_counts,Some((5,142)));
    }
    #[test]
    fn monitor_role_rehearsal_progress_unknown_and_verified_counts(){
        let mut s=Snapshot::default();
        assert_eq!(coverage(&s),None);
        s.line(b"Eligible Python source files: 10",false,false);
        s.line(b"PIPELINE_ROUND\tattempt=1\tmetadata_ready=3\theld=1\tfailed=2\taccepted=0",false,false);
        assert_eq!(coverage(&s),Some((3,10)));
        assert_eq!(clock(Duration::from_secs(3661)),"01:01:01");
        s.metadata_ready=Some(11);assert_eq!(coverage(&s),None);
        s.metadata_ready=Some(3);
        s.line(b"PIPELINE\tDrafted\t8/10\tb.py",false,false);
        s.line(b"PIPELINE\tMetadataReady\t8/10\tb.py",false,false);
        s.line(b"PIPELINE\tMetadataReady\t8/10\tb.py",false,false);
        s.line(b"PIPELINE\tHeld\t2/10\ta.py",false,false);
        assert_eq!(processed_coverage(&s),Some((2,10)));assert_eq!(s.draft_slots.len(),1);
        for i in 1..=10{s.line(format!("PIPELINE\tAwaitingDraft\t{i}/10\tfixture.py").as_bytes(),false,false);}
        assert_eq!(processed_coverage(&s),Some((2,10)));
        s.line(b"PIPELINE_ROUND\tattempt=2\tmetadata_ready=1\theld=1\tfailed=0\tpending=8\taccepted=0",false,false);
        assert_eq!(s.pending_drafts,Some(8));
        let ctx=egui::Context::default();
        let mut panel=Panel::new(Path::new("."));
        panel.open=true;panel.config.approved=false;
        assert_eq!(panel.view,SupervisorView::Monitor);
        for (w,h) in [(980.,1276.),(1366.,768.),(1920.,1080.),(3440.,1440.)]{
            let out=ctx.run(egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(w,h))),..Default::default()},|ctx|{
                egui::CentralPanel::default().show(ctx,|ui|{
                    progress_panel(ui,None,None,true,"BlackChpokIDE","Ready",|_|{});
                    progress_panel(ui,Some(&s),Some(Duration::from_secs(3661)),false,"BlackChpokIDE","Running",|_|{});
                });
                panel.draw(ctx,true,Path::new("."),false,false);
            });
            assert!(!out.shapes.is_empty());
        }
        assert_eq!(metric_columns(940.),6);assert_eq!(metric_columns(350.),2);assert_eq!(metric_columns(180.),1);
        assert!(panel.local.is_none()&&panel.discovery.is_none());
    }

    #[test]
    fn gemini_configuration_is_not_generation(){
        let mut s=Snapshot::default();
        let ok=b"CONFIGURED_GEMINI\tfree-tier-attestation-present; live catalog required";
        s.line(ok,true,false);s.line(ok,false,true);
        assert_eq!(s.gemini_attested,None);
        s.line(ok,false,false);
        assert_eq!(s.gemini_attested,Some(true));
        assert_eq!((s.drafts,s.point_drafts),(0,0));
        s.line(b"PUBLIC_MIGRATION\tProbe(PublicPointSaved { endpoint: fixture })",false,false);
        assert_eq!((s.drafts,s.point_drafts),(0,1));
        s.line(b"CONFIGURED_GEMINI\tunavailable-or-free-tier-not-confirmed",false,false);
        assert_eq!(s.gemini_attested,Some(false));
        let blocked=b"CONFIGURED_GEMINI\tblocked-account-key-policy";
        s.line(blocked,true,false);s.line(blocked,false,true);
        assert!(!s.gemini_policy_blocked);
        s.line(blocked,false,false);
        assert!(s.gemini_policy_blocked);
        assert_eq!(s.gemini_attested,Some(false));
        assert_eq!((s.drafts,s.point_drafts),(0,1));
        s.line(ok,false,false);
        assert!(!s.gemini_policy_blocked);
    }
    #[test]
    fn compact_monitor_shows_first_cloud_attempt_without_opening_logs(){
        let root=Path::new(".");
        let mut panel=Panel::new(root);
        panel.seed_visual_smoke();
        let (send,recv)=mpsc::channel::<()>();
        let job=panel.discovery.as_mut().unwrap();
        job.worker=thread::spawn(move||{let _=recv.recv_timeout(Duration::from_secs(10));});
        lock(&job.state).line(b"UI_CLOUD_MODEL\thttps://fixture-a.example/v1\tactive-test\tprobe\t",false,false);
        lock(&job.state).line(b"UI_CLOUD_MODEL\thttps://fixture-a.example/v1\tactive-peer\tprobe\t",false,false);
        lock(&job.state).line(b"UI_CLOUD_MODEL\thttps://fixture-a.example/v1\tpaused-test\tcooldown\t60000 1",false,false);
        lock(&job.state).line(b"UI_CLOUD_MODEL\thttps://fixture-a.example/v1\tfailed-test\tfailed\tTimeout",false,false);
        for (width,uk) in [(960.,true),(520.,false)]{
            let ctx=egui::Context::default();
            let raw=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(width,850.))),..Default::default()};
            let out=ctx.run(raw,|ctx|{
                egui::CentralPanel::default().show(ctx,|ui|panel.draw_body(ui,ctx,uk,root,false,false));
            });
            let labels=out.shapes.iter().filter_map(|shape|match &shape.shape{
                egui::Shape::Text(t)=>Some(t.galley.text()),_=>None,
            }).collect::<Vec<_>>().join(" ");
            assert!(labels.contains("active-test")&&labels.contains(if uk{"Активні запити: 2"}else{"Requests in flight: 2"}),"{labels}");
            assert!(labels.contains("fixture-a.example ×2")&&labels.contains("active-peer"));
            assert!(!labels.contains("paused-test")&&!labels.contains("failed-test"));
            assert!(labels.contains(if uk{"Налаштування"}else{"Settings"})&&labels.contains("Discovery / API"));
            assert!(!labels.contains("UI_CLOUD_MODEL")&&labels.contains("40.00 tok/s"));
            assert_eq!(labels.matches("tok/s").count(),1,"only the local fixture has measured usage");
        }
        drop(send);
    }
    #[test]
    fn draw_timing_reports_measured_workspace_updates_only(){
        let mut t=DrawTiming::default();assert_eq!(t.last_us,None);
        t.record(Duration::from_millis(12));t.record(Duration::from_millis(48));
        assert_eq!(t.samples,2);assert_eq!(t.last_us,Some(48_000));assert_eq!(t.max_us,48_000);assert_eq!(t.slow,1);
    }
    #[test]
    fn blackchpok_focus_exit_copy_preserves_only_valid_typed_observation(){
        let mut s=Snapshot::default();
        let good="MIGRATION_FOCUS_EXIT\tattempt=733\treason=compiler_uncertain\tmodel_trial=1\tsaved=1\trepair_compile=1\taccepted=0";
        s.line(good.as_bytes(),false,false);
        assert_eq!(s.focus_exit.unwrap().attempt,733);
        s.line(good.replace("compiler_uncertain","PRIVATE_PATH_OR_TOKEN").as_bytes(),false,false);
        s.line(good.replace("733","734").as_bytes(),true,false);
        s.line(good.replace("733","735").as_bytes(),false,true);
        s.line(good.replace("733","732").as_bytes(),false,false);
        assert_eq!(s.focus_exit.unwrap().attempt,733);
        let mut out=String::new();
        diagnostic_snapshot(&mut out,&s,Duration::ZERO,false);
        assert!(out.contains(good));
        assert!(!out.contains("PRIVATE_PATH_OR_TOKEN"));
    }
    #[test]
    fn blackchpok_final_review_is_bound_to_confirmed_exit_and_launch_identity(){
        use super::super::github_progress::BlackchpokReviewSource;
        let source=BlackchpokReviewSource{root:PathBuf::from("fixture-root"),exe:PathBuf::from("fixture-exe"),
            profile:PathBuf::from("fixture-profile"),revision:"a".repeat(40),image:format!("sha256:{}","b".repeat(64))};
        let (done,wait)=mpsc::channel::<()>();
        let mut job=Job{mode:Mode::EmbeddedContinuous,started:Instant::now(),state:Arc::new(Mutex::new(Snapshot::default())),
            stop:Arc::new(AtomicBool::new(false)),can_stop:true,worker:thread::spawn(move||{let _=wait.recv();}),
            review_source:Some(source.clone()),final_review_submitted:false,final_review_pending:false};
        assert!(job.blackchpok_review_due(&source));
        let mut changed=source.clone();changed.revision="c".repeat(40);
        assert!(!job.blackchpok_review_due(&changed));
        changed=source.clone();changed.profile=PathBuf::from("other");
        assert!(!job.blackchpok_review_due(&changed));
        done.send(()).unwrap();
        while job.running(){thread::yield_now();}
        assert!(!job.blackchpok_review_due(&source));
        lock(&job.state).process_exited=true;
        assert!(job.blackchpok_review_due(&source));
        assert!(!job.blackchpok_review_due(&changed));
        use super::super::github_progress::Status;
        for failed in [Status::Failed,Status::Unavailable,Status::Disabled,Status::PrivateDestinationRequired,Status::SnapshotTooLarge]{
            job.final_review_pending=true;
            assert!(!job.blackchpok_review_due(&source));
            job.blackchpok_finish_review(true,Status::Sending);
            assert!(job.final_review_pending);
            job.blackchpok_finish_review(false,failed);
            assert!(!job.final_review_pending);
            assert!(job.blackchpok_review_due(&source));
        }
        job.final_review_pending=true;
        job.blackchpok_finish_review(false,Status::Published);
        assert!(job.final_review_submitted&&!job.final_review_pending);
        assert!(!job.blackchpok_review_due(&source));
        job.worker.join().unwrap();
    }
    #[test]
    fn blackchpok_confirmed_exit_holds_only_unfinished_file_activity(){
        use FileDot::*;
        let mut local=Snapshot::default();
        let mut file=FileProgress{stages:[Passed,Active,Waiting,Waiting],..Default::default()};
        file.chunks.extend([(1,Saved),(2,Active),(3,Failed)]);
        local.file_progress.insert("a.py".into(),file);
        local.active_file=Some(("Compiling".into(),1,1,"a.py".into()));
        local.accepted=Some(0);
        let mut cloud=Snapshot::default();
        let key=("a.py".into(),"a".repeat(40),"fixture".into());
        cloud.cloud_points.insert(key.clone(),Active);
        local.blackchpok_finish_file_activity();
        assert_eq!(local.file_progress["a.py"].stages[1],Active);
        local.process_exited=true;
        local.blackchpok_finish_file_activity();
        let file=&local.file_progress["a.py"];
        assert_eq!(file.stages,[Passed,Held,Waiting,Waiting]);
        assert_eq!(file.chunks[&1],Saved);
        assert_eq!(file.chunks[&2],Held);
        assert_eq!(file.chunks[&3],Failed);
        assert_eq!(local.accepted,Some(0));
        assert_eq!(local.active_file.as_ref().unwrap().0,"Compiling");
        assert_eq!(cloud.cloud_points[&key],Active);
        cloud.process_exited=true;
        cloud.blackchpok_finish_file_activity();
        assert_eq!(cloud.cloud_points[&key],Held);
        // Idempotent finalization; no durable storage or new work.
        local.blackchpok_finish_file_activity();
        assert_eq!(local.file_progress["a.py"].stages,[Passed,Held,Waiting,Waiting]);
    }
    #[test]
    fn blackchpok_monitor_distinguishes_local_exit_from_cloud_activity(){
        use BlackchpokMonitorState::*;
        for (preparing,cancelling,stopping,local,cloud,expected) in [
            (false,false,false,true,true,Local),
            (false,false,false,true,false,Local),
            (false,false,false,false,true,CloudOnly),
            (false,false,false,false,false,Stopped),
            (true,false,false,false,false,Preparing),
            (true,true,false,false,true,Cancelling),
            (false,false,true,false,true,Stopping),
        ]{
            let state=blackchpok_monitor_state(preparing,cancelling,stopping,local,cloud);
            assert_eq!(state,expected);
            assert!(!state.blackchpok_label(true).is_empty());
            assert_ne!(state.blackchpok_label(true),state.blackchpok_label(false));
        }
        assert!(CloudOnly.blackchpok_label(true).contains("зупинено"));
        assert!(CloudOnly.blackchpok_label(false).contains("cloud worker active"));
        let mut report=String::new();
        let snapshot=Snapshot{process_exited:true,exit_code:Some(1),..Default::default()};
        diagnostic_snapshot(&mut report,&snapshot,Duration::from_secs(10),false);
        assert!(report.contains("process_exited=true exit_code=Some(1) operator_stopped=false process_success=false"));
        let mut report=String::new();
        diagnostic_snapshot(&mut report,&Snapshot::default(),Duration::ZERO,false);
        assert!(report.contains("process_exited=false exit_code=None"));
    }
    #[test]
    fn blackchpok_live_map_legend_covers_every_color_in_both_languages(){
        let ua=blackchpok_heat_legend(true);
        let en=blackchpok_heat_legend(false);
        let expected=[FileDot::Passed,FileDot::Active,FileDot::Saved,FileDot::Failed,FileDot::Held,FileDot::Waiting];
        assert_eq!(ua.map(|(dot,_)|dot),expected);
        assert_eq!(en.map(|(dot,_)|dot),expected);
        for (a,b) in ua.iter().zip(en.iter()){
            assert_eq!(heat_color(a.0),heat_color(b.0));
            assert_ne!(a.1,b.1);
        }
        assert!(ua[2].1.contains("не перевірено"));
        assert!(ua[4].1.contains("відкладено"));
        assert!(ua[5].1.contains("порожня"));
        assert!(en[5].1.contains("unused"));
        assert!(heat_tooltip(&[],0..0,true).contains("Порожня"));
    }
    #[test]
    fn file_map_order_remains_stable_during_live_status_changes(){
        let mut s=Snapshot::default();
        s.inventory=Some(2);
        let blob="a".repeat(40);
        s.file_event(&format!("UI_FILE_INVENTORY\t1\tz.py\t{blob}"));
        s.file_event(&format!("UI_FILE_INVENTORY\t2\ta.py\t{blob}"));
        assert!(file_map_rows(&s,None).is_empty());
        s.file_progress.get_mut("z.py").unwrap().phase("Generating");
        for phase in ["Generating","ModelTruncated","Drafted","MetadataReady"]{
            s.file_progress.get_mut("a.py").unwrap().phase(phase);
            let order=file_map_rows(&s,None).iter().map(|(_,f)|f.index).collect::<Vec<_>>();
            assert_eq!(order,vec![1,2]);
        }
        assert_eq!(TELEMETRY_REPAINT,Duration::from_millis(200));
    }
    #[test]
    fn heatmap_hides_untouched_inventory_and_keeps_cloud_only_evidence(){
        let mut local=Snapshot::default();local.inventory=Some(3);
        let blob="a".repeat(40);let key="b".repeat(64);
        for (i,path) in ["a.py","b.py","c.py"].into_iter().enumerate(){
            local.file_event(&format!("UI_FILE_INVENTORY\t{}\t{path}\t{blob}",i+1));
        }
        assert!(file_map_rows(&local,None).is_empty());
        let mut cloud=Snapshot::default();
        cloud.file_event(&format!("UI_FILE_CLOUD\tb.py\t{blob}\t{key}\tpoint\tfailed"));
        local.file_event("UI_FILE_CHUNK\ta.py\t1\t14\tsaved");
        local.file_event("UI_FILE_CHUNK\ta.py\t2\t14\tsaved");
        let rows=file_map_rows(&local,Some(&cloud));
        assert_eq!(rows.iter().map(|(_,f)|f.index).collect::<Vec<_>>(),vec![1,2]);
        assert_eq!(file_card_percent(&local.file_progress["a.py"]),3);
        assert_eq!(file_card_percent(&local.file_progress["b.py"]),0);
        assert_eq!(heat_color(FileDot::Waiting).to_array(),[22,27,35,255]);
        let grouped=vec![(FileDot::Passed,String::new()),(FileDot::Failed,String::new())];
        assert_eq!(heat_group(&grouped),FileDot::Failed);
        assert_eq!(heat_group(&[]),FileDot::Waiting);
        let ranges=(0..70).flat_map(|i|heat_range(i,4096,70)).collect::<Vec<_>>();
        assert_eq!(ranges,(0..4096).collect::<Vec<_>>());
        assert!(heat_range(4,4,70).is_empty());
        assert_eq!(HEAT_ROWS,7);
        assert_eq!(HEAT_HEIGHT,54.);
        assert_eq!(heat_card_layout(300.),(1,300.));
        assert_eq!(heat_card_layout(650.),(2,312.));
        assert_eq!(heat_card_layout(950.),(3,312.));
        assert_eq!(heat_card_layout(1300.),(4,312.));
    }
    #[test]
    fn blackchpok_live_map_restores_verified_stages_without_fake_active_work(){
        let mut s=Snapshot::default();
        let blob="a".repeat(40);
        s.line(b"Eligible Python source files: 2",false,false);
        s.line(format!("UI_FILE_INVENTORY\t1\ta.py\t{blob}").as_bytes(),false,false);
        s.line(b"PIPELINE\tDraftRecovered\t1/2\ta.py",false,false);
        assert!(s.active_file.is_none());
        s.line(format!("UI_FILE_RESTORED\t2\ta.py\t{blob}\tcompiled\tpassed").as_bytes(),false,false);
        s.line(format!("UI_FILE_RESTORED\t1\ta.py\t{}\tcompiled\tpassed","b".repeat(40)).as_bytes(),false,false);
        assert_eq!(s.file_progress["a.py"].percent(),25);
        s.line(format!("UI_FILE_RESTORED\t1\ta.py\t{blob}\tfailed\tpassed").as_bytes(),false,false);
        assert_eq!(s.file_progress["a.py"].percent(),25);
        s.line(format!("UI_FILE_RESTORED\t1\ta.py\t{blob}\tfailed\twaiting").as_bytes(),false,false);
        assert_eq!(s.file_progress["a.py"].stages[1],FileDot::Failed);
        s.line(b"PIPELINE\tRepairing\t1/2\ta.py",false,false);
        assert_eq!(s.file_progress["a.py"].stages[1],FileDot::Active);
        s.line(b"PIPELINE\tRepairDrafted\t1/2\ta.py",false,false);
        assert_eq!(s.file_progress["a.py"].stages[1],FileDot::Saved);
        s.line(b"PIPELINE\tCompiling\t1/2\ta.py",false,false);
        s.line(b"PIPELINE\tHeld\t1/2\ta.py",false,false);
        assert_eq!(s.file_progress["a.py"].stages[1],FileDot::Held);
        s.line(format!("UI_FILE_RESTORED\t1\ta.py\t{blob}\tcompiled\tpassed").as_bytes(),false,false);
        assert_eq!(s.file_progress["a.py"].percent(),75);
        assert_eq!(s.file_progress["a.py"].stages[3],FileDot::Waiting);
        assert_eq!(s.processed.len(),1);
    }
    #[test]
    fn file_map_tracks_exact_slots_and_never_promotes_drafts_or_cloud_to_acceptance(){
        let mut s=Snapshot::default();
        let blob="a".repeat(40);let key="b".repeat(64);
        s.line(b"Eligible Python source files: 2",false,false);
        s.line(format!("UI_FILE_INVENTORY\t1\ta.py\t{blob}").as_bytes(),false,false);
        s.line(format!("UI_FILE_INVENTORY\t2\tb.py\t{blob}").as_bytes(),true,false);
        assert_eq!(s.file_progress.len(),1);
        s.line(b"UI_FILE_CHUNK\ta.py\t1\t2\tfailed",false,false);
        assert_eq!(s.file_progress["a.py"].chunks[&1],FileDot::Failed);
        s.line(b"UI_FILE_CHUNK\ta.py\t1\t2\tactive",false,false);
        assert_eq!(s.file_progress["a.py"].chunks[&1],FileDot::Active);
        s.line(b"UI_FILE_CHUNK\ta.py\t1\t2\tsaved",false,false);
        assert_eq!(s.file_progress["a.py"].chunks[&1],FileDot::Saved);
        assert_eq!(s.file_progress["a.py"].percent(),0);
        s.line(b"PIPELINE\tDraftRecovered\t1/2\ta.py",false,false);
        assert_eq!(s.file_progress["a.py"].percent(),25);
        s.line(b"PIPELINE\tMetadataReady\t2/2\ta.py",false,false);
        assert_eq!(s.file_progress["a.py"].percent(),25);
        s.line(b"PIPELINE\tMetadataReady\t1/2\ta.py",false,false);
        s.line(b"MIGRATION_CONTRACT\ta.py\tPassed\tcases=12\taccepted=0",false,false);
        assert_eq!(s.file_progress["a.py"].percent(),75);
        s.line(format!("UI_FILE_CLOUD\ta.py\t{blob}\t{key}\tpoint\tsaved").as_bytes(),false,false);
        assert_eq!(s.cloud_points.len(),1);
        assert_eq!(s.file_progress["a.py"].percent(),75);
        assert_eq!(s.file_progress["a.py"].stages[3],FileDot::Waiting);
        s.line(b"PUBLIC_WHOLE\ta.py\tCompiled\taccepted=0",false,false);
        assert_eq!(s.cloud_checks["a.py"],FileDot::Passed);
        assert_eq!(s.file_progress["a.py"].percent(),75);
    }
    #[test]
    fn queued_admission_is_not_live_and_peer_requests_overlap(){
        let mut s=Snapshot::default();
        let endpoint="https://fixture-a.example/v1";
        for (model,event) in [("a","queued"),("b","probe"),("c","probe")]{
            s.line(format!("UI_CLOUD_MODEL\t{endpoint}\t{model}\t{event}\t").as_bytes(),false,false);
        }
        assert_eq!(s.models.values().filter(|r|r.state==ModelState::Generating).count(),2);
        assert_eq!(s.models.values().filter(|r|r.state==ModelState::Loading).count(),1);
        s.line(format!("UI_CLOUD_REQUEST\t{endpoint}\tb\t1000\t10\t20").as_bytes(),false,false);
        assert_eq!(s.models.values().filter(|r|r.state==ModelState::Generating).count(),1);
        assert!(heat_tooltip(&[],0..0,true).contains("Порожня"));
        assert!(heat_tooltip(&[(FileDot::Failed,"Guardian".into())],0..1,false).contains("Guardian"));
    }
    #[test]
    fn active_cloud_model_keeps_last_measured_rate_without_inventing_live_tokens(){
        let mut s=Snapshot::default();
        let key=("https://fixture-a.example/v1".to_owned(),"fixture".to_owned());
        s.line(b"UI_CLOUD_MODEL\thttps://fixture-a.example/v1\tfixture\tprobe\t",false,false);
        assert_eq!(s.models[&key].last_measured_rate,None);
        s.line(b"UI_CLOUD_REQUEST\thttps://fixture-a.example/v1\tfixture\t500\t10\t20",false,false);
        s.line(b"UI_CLOUD_MODEL\thttps://fixture-a.example/v1\tfixture\tdraft\t",false,false);
        s.line(b"UI_CLOUD_MODEL\thttps://fixture-a.example/v1\tfixture\tprobe\t",false,false);
        let row=&s.models[&key];assert_eq!(row.state,ModelState::Generating);
        assert_eq!(row.last_request_rate,None);assert_eq!(row.last_measured_rate,Some(40.));
        assert_eq!(row.generation_rate,Some(40.));
    }
    #[test]
    fn cloud_schedule_is_structured_and_private(){
        let mut s=Snapshot::default();
        s.line(b"UI_CLOUD_SCHEDULE\thttps://a.example/v1\t1500\t-",false,false);
        s.line(b"UI_CLOUD_SCHEDULE\thttps://b.example/v1\t0\tquota",false,false);
        s.line(b"UI_CLOUD_SCHEDULE\thttps://bad.example/v1?key=secret\t1500\tquota",false,false);
        s.line(b"UI_CLOUD_SCHEDULE\thttps://c.example/v1\t1500\tunknown",false,false);
        assert_eq!(s.lines,0);
        assert_eq!(s.schedules.len(),2);
        assert_eq!(s.schedules["https://a.example/v1"],(1500,None));
        assert_eq!(s.schedules["https://b.example/v1"].1.unwrap().text(),"quota");
        s.line(b"UI_CLOUD_CYCLE\thttps://a.example/v1\ttrue\ttls",false,false);
        let event=b"UI_CLOUD_SCHEDULE\thttps://b.example/v1\t0\t-";
        s.line(event,true,false);
        s.line(event,false,true);
        assert!(s.schedules["https://b.example/v1"].1.is_some());
        s.line(b"UI_CLOUD_SCHEDULE\thttps://a.example/v1\t4102444800000\t-",false,false);
        s.line(b"UI_CLOUD_MODEL\thttps://d.example/v1\tfirst-attempt\tprobe\t",false,false);
        let ctx=egui::Context::default();
        for (uk,scheduled,held) in [(false,"Next check in","Review quota"),(true,"Наступна перевірка через","Перевірте квоту")]{
            let output=ctx.run(egui::RawInput::default(),|ctx|{
                egui::CentralPanel::default().show(ctx,|ui|compact_cloud_cards(ui,&s,true,uk,""));
            });
            let labels=output.shapes.iter().filter_map(|shape|match &shape.shape{
                egui::Shape::Text(t)=>Some(t.galley.text()),_=>None,
            }).collect::<Vec<_>>().join(" ");
            assert!(labels.contains(scheduled)&&labels.contains(held)&&labels.contains("TLS"));
            assert!(labels.contains("first-attempt"));
            assert!(!labels.contains("secret"));
        }
        s.line(event,false,false);
        assert_eq!(s.schedules["https://b.example/v1"],(0,None));
    }
    #[test]
    fn cloud_verification_freshness_expires_and_fences_win(){
        let endpoint="https://a.example/v1";
        let key=(endpoint.to_owned(),"m".to_owned());
        let mut s=Snapshot::default();
        s.line(b"UI_CLOUD_MODEL\thttps://a.example/v1\tm\tverified\t42",false,false);
        let stamp=s.models[&key].last_verified.unwrap();
        assert!(s.fresh_cloud_reply(endpoint,&s.models[&key],true,stamp+Duration::from_secs(300)));
        assert!(!s.fresh_cloud_reply(endpoint,&s.models[&key],true,stamp+Duration::from_secs(301)));
        assert!(!s.fresh_cloud_reply(endpoint,&s.models[&key],false,stamp));
        s.line(b"UI_CLOUD_SCHEDULE\thttps://a.example/v1\t0\tquota",false,false);
        assert!(!s.fresh_cloud_reply(endpoint,&s.models[&key],true,stamp));
        s.line(b"UI_CLOUD_SCHEDULE\thttps://a.example/v1\t0\t-",false,false);
        assert!(!s.fresh_cloud_reply(endpoint,&s.models[&key],true,stamp));
        s.line(b"UI_CLOUD_CYCLE\thttps://a.example/v1\ttrue\ttls",false,false);
        assert!(s.models[&key].last_verified.is_none());
        s.line(b"UI_CLOUD_MODEL\thttps://a.example/v1\tm\tverified\t43",true,false);
        assert!(s.models[&key].last_verified.is_none());
        s.line(b"UI_CLOUD_MODEL\thttps://a.example/v1\tm\tverified\t43",false,true);
        assert!(s.models[&key].last_verified.is_none());
        s.line(b"UI_CLOUD_CYCLE\thttps://a.example/v1\tfalse\t-",false,false);
        s.line(b"UI_CLOUD_MODEL\thttps://a.example/v1\tm\tverified\t43",false,false);
        assert!(s.fresh_cloud_reply(endpoint,&s.models[&key],true,Instant::now()));
        s.line(b"UI_CLOUD_MODEL\thttps://a.example/v1\tm\tfailed\tTimeout",false,false);
        assert!(!s.fresh_cloud_reply(endpoint,&s.models[&key],true,Instant::now()));
        assert_eq!(s.models[&key].replies,2);
    }
    #[test]
    fn cloud_monitor_rejects_invalid_identity_and_unbounded_usage(){
        let mut s=Snapshot::default();
        for event in [
            b"UI_CLOUD_MODEL\thttps://a.example/v1?key=fixture\tm\tverified\t42".as_slice(),
            b"UI_CLOUD_MODEL\thttps://a.example/v1\tbad model\tverified\t42".as_slice(),
            b"UI_CLOUD_MODEL\thttps://a.example/v1\tm\tverified\tNaN".as_slice(),
        ]{s.line(event,false,false);}
        assert!(s.models.is_empty());
        s.line(b"UI_CLOUD_MODEL\thttps://a.example/v1\tm\tverified\t42",false,false);
        s.line(b"UI_CLOUD_REQUEST\thttps://a.example/v1\tm\t100\t12\t10000001",false,false);
        let key=("https://a.example/v1".to_owned(),"m".to_owned());
        assert_eq!((s.models[&key].requests,s.models[&key].usage_samples,s.models[&key].output),(1,0,0));
        assert_eq!(s.models[&key].last_request_rate,None);
    }
    #[test]
    fn role_telemetry_replay_separates_local_cloud_and_provider_fences(){
        let mut local=Snapshot::default();
        let mut cloud=Snapshot::default();
        local.line(b"UI_LOCAL_STATE\tloading",false,false);
        local.line(b"UI_LOCAL_PROFILE\tgpu_layers=48",true,false);
        local.line(b"UI_LOCAL_KV\tgpu=true",true,false);
        assert_eq!(local.local.kv_gpu,None);
        local.line(b"UI_LOCAL_KV\tgpu=true",false,false);
        assert_eq!(local.local.kv_gpu,Some(true));
        assert!(local.local.gpu_layers.is_none());
        local.line(b"UI_LOCAL_PROFILE\tgpu_layers=48",false,false);
        assert_eq!(local.local.gpu_layers,Some(48));
        local.line(b"UI_LOCAL_PROFILE\tgpu_layers=-1",false,false);
        assert_eq!(local.local.gpu_layers,Some(-1));
        local.line(b"UI_LOCAL_PROFILE\tgpu_layers=-2",false,false);
        assert!(local.local.gpu_layers.is_none());
        local.line(b"LOCAL_RUNTIME\taddress=native://blackchpok\tcontext=16384",false,false);
        local.line(b"UI_LOCAL_STATE\tgenerating",false,false);
        local.line(b"UI_LOCAL_PROGRESS\tprompt_ready=100\tprompt_total=100\tgenerated=12\tbudget=256\telapsed_ms=2000",false,false);
        assert_eq!(local.local.progress,Some((100,100,12,256,2000)));
        assert_eq!(local.local.last,local.local.progress_at);
        local.line(b"UI_LOCAL_PROGRESS\tprompt_ready=100\tprompt_total=100\tgenerated=11\tbudget=256\telapsed_ms=3000",false,false);
        assert_eq!(local.local.progress,Some((100,100,12,256,2000)));
        let lines=local.lines;
        local.line(b"set_abort_callback: call",true,false);
        assert_eq!(local.lines,lines);
        local.line(b"set_abort_callback: call failed",true,false);
        assert_eq!(local.lines,lines+1);
        cloud.line(b"UI_CLOUD_MODEL\thttps://a.example/v1\tm\tprobe\t",false,false);
        cloud.line(b"UI_CLOUD_MODEL\thttps://b.example/v1\tm\tverified\t42",false,false);
        cloud.line(b"UI_CLOUD_MODEL\thttps://a.example/v1\tm\tfailed\tQuota",false,false);
        cloud.line(b"UI_CLOUD_CYCLE\thttps://a.example/v1\ttrue",false,false);
        assert_eq!(local.local.state,ModelState::Generating);
        assert_eq!(local.local.context,Some(16384));
        local.line(b"UI_LOCAL_STATE\tresponse",false,false);
        assert!(local.local.progress.is_none());
        local.line(b"LOCAL_INFERENCE prompt_tokens=100 output_tokens=20 completion_request_ms=500 output_tokens_per_second=Some(40.0)",false,false);
        assert_eq!((local.local.replies,local.local.prompt,local.local.output),(1,100,20));
        assert_eq!(local.local.rate,Some(40.));
        let key=("https://a.example/v1".to_owned(),"m".to_owned());
        assert_eq!(cloud.models[&key].state,ModelState::Held);assert_eq!(cloud.models[&key].errors,1);
        let key=("https://b.example/v1".to_owned(),"m".to_owned());
        assert_eq!(cloud.models[&key].state,ModelState::Verified);assert_eq!(cloud.models[&key].latency_ms,Some(42));
        cloud.line(b"UI_CLOUD_MODEL\thttps://b.example/v1\tm\tdraft\t",false,false);
        assert_eq!(cloud.models[&key].drafts,1);
        cloud.line(b"UI_CLOUD_REQUEST\thttps://b.example/v1\tm\t101\t12\t4",false,false);
        cloud.line(b"UI_CLOUD_REQUEST\thttps://b.example/v1\tm\t99\t-\t-",false,false);
        let meter=&cloud.models[&key];
        assert_eq!((meter.requests,meter.usage_samples,meter.prompt,meter.output),(2,1,12,4));
        assert_eq!(meter.request_ms,Some(99));
        assert_eq!(meter.generation_rate,None);
        cloud.line(b"UI_CLOUD_MODEL\thttps://b.example/v1\tm\tprobe\t",false,false);
        cloud.line(b"UI_CLOUD_REQUEST\thttps://b.example/v1\tm\t500\t12\t20",false,false);
        cloud.line(b"UI_CLOUD_MODEL\thttps://b.example/v1\tm\tpoint\t",false,false);
        assert_eq!(cloud.models[&key].generation_rate,Some(40.));
        cloud.line(b"UI_CLOUD_MODEL\thttps://b.example/v1\tm\tcooldown\t60000 1",false,false);
        assert_eq!(cloud.models[&key].cooldown.map(|(_,n)|n),Some(1));
        cloud.line(b"UI_CLOUD_MODEL\thttps://b.example/v1\tm\tprobe\t",false,false);
        assert!(cloud.models[&key].cooldown.is_none());
        cloud.line(b"UI_CLOUD_MODEL\thttps://b.example/v1\tm\tfailed\tbad",true,false);
        cloud.line(b"UI_CLOUD_MODEL\thttps://b.example/v1\tm\tfailed\tbad",false,true);
        assert_eq!(cloud.models[&key].errors,0);
        local.line(b"PIPELINE\tRepairing\t2/7\tb.py",false,false);
        assert_eq!(local.active_file.as_ref().unwrap().3,"b.py");
        local.line(b"PIPELINE_ROUND\tattempt=1\tmetadata_ready=2\theld=1\tfailed=4\taccepted=0",false,false);
        assert_eq!(local.round_counts,Some((1,4)));
        local.line(b"MIGRATION_PREFLIGHT\tguardian=verified",false,false);
        assert!(local.guardian_verified);
        local.line(b"MIGRATION_COMPILER_DEFERRED\tPreflight",false,false);
        assert!(!local.guardian_verified);
        assert!(finite_rate("NaN").is_none());
        assert!(local.models.is_empty());assert_eq!(cloud.local.replies,0);
        let ctx=egui::Context::default();
        let _=ctx.run(egui::RawInput::default(),|ctx|{
            egui::CentralPanel::default().show(ctx,|ui|{
                draw_telemetry(ui,&local,Mode::EmbeddedContinuous,true,true,"");
                draw_telemetry(ui,&cloud,Mode::PublicWatch,false,false,"b.example");
                compact_cloud_cards(ui,&cloud,true,true,"");
                compact_cloud_cards(ui,&cloud,false,false,"b.example");
                monitor_activity(ui,Some(&local),true);
            });
        });
    }

    #[test]
    fn fixed_modes_bounded_log(){
        assert!(revision(&"a".repeat(40)));assert!(!revision("HEAD"));
        assert!(positive::<u16>("65536").is_err());
        assert_eq!(Mode::Repair.flag(),"--repair-pass");assert_eq!(Mode::Pipeline.flag(),"--pipeline-pass");assert_eq!(Mode::Continuous.flag(),"--pipeline-watch");assert_eq!(Mode::Watch.marker(),Some("STOP-DISCOVERY"));assert_eq!(Mode::Public.flag(),"--public-pass");assert_eq!(Mode::PublicWatch.flag(),"--public-watch");assert!(Mode::PublicWatch.discovery());assert_eq!(Mode::PublicWatch.marker(),Some("STOP-DISCOVERY"));assert_eq!(Mode::PublicCompile.flag(),"--public-compile");assert_eq!(Mode::PublicRepair.flag(),"--public-local-repair");assert!(!Mode::PublicRepair.discovery());assert_eq!(Mode::LiveTest.flag(),"--migration-live-test");assert_eq!(Mode::LiveTest.marker(),Some("STOP-MIGRATION"));
        let ctx=egui::Context::default();let s=Mutex::new(Snapshot::default());
        let raw=format!("Eligible Python source files: 369\nLOCAL_DRAFT\t1\ta.py\t10\t20\nDISCOVERY\tVerified {{ model: \"m\" }}\n{}\n","x".repeat(10000));
        drain(raw.as_bytes(),&s,false,&ctx);
        let mut s=lock(&s);assert_eq!(s.inventory,Some(369));assert_eq!((s.drafts,s.replies),(1,1));
        assert!(s.rows.back().unwrap().ends_with("[truncated]"));
        s.line(b"KNOWLEDGE_REFRESH\tfresh=2\tavailable=5\tpublic_reference_only",false,false);
        assert_eq!((s.knowledge_fresh,s.knowledge_available),(Some(2),Some(5)));
        s.line(b"KNOWLEDGE_OFFLINE\ttrusted curl unavailable; static knowledge retained",false,false);
        assert_eq!((s.knowledge_fresh,s.knowledge_available),(None,None));
        s.line(b"KNOWLEDGE_REFRESH\tfresh=3\tavailable=2\tpublic_reference_only",false,false);
        assert_eq!((s.knowledge_fresh,s.knowledge_available),(None,None));
        s.line(b"KNOWLEDGE_REFRESH\tfresh=0\tavailable=2\tpublic_reference_only",false,false);
        assert_eq!((s.knowledge_fresh,s.knowledge_available),(Some(0),Some(2)));
        s.line(b"PIPELINE_ROUND\tattempt=1\tmetadata_ready=5\theld=1\tfailed=0\taccepted=0",false,false);
        assert_eq!(s.metadata_ready,Some(5));
        assert_eq!(Mode::ModulePlan.flag(),"--migration-module-plan");
        assert_eq!(Mode::ModulePlan.marker(),None);
        s.line(b"MODULE_REVIEW_SUMMARY\tsources=3\tdeclarations=10\treferenced=2\tneeds_route=3\tambiguous=1\tunmapped=1\tnon_product=2\tpartial=1\tincomplete=1\tunavailable=1\tunconfirmed_routes=0\tstale_routes=0\taccepted=0",false,false);
        assert_eq!(s.review,Some([3,10,2,3,1,1,2,1,1,1,0,0]));
        s.line(b"MODULE_REVIEW_SUMMARY\tsources=3\tdeclarations=11\treferenced=2\tneeds_route=3\tambiguous=1\tunmapped=1\tnon_product=2\tpartial=1\tincomplete=1\tunavailable=1\tunconfirmed_routes=0\tstale_routes=0\taccepted=0",false,false);
        assert_eq!(s.review,Some([3,10,2,3,1,1,2,1,1,1,0,0]));
        s.line(b"MIGRATION_SCHEDULE\texact=367\tstale=0\tunknown=0\tfallback=false\tindex=inventory_slot\taccepted=0",false,false);
        assert_eq!(s.schedule,Some((367,0,0,false)));
        s.line(b"MIGRATION_SCHEDULE\texact=1\tstale=0\tunknown=0\tfallback=true\tindex=inventory_slot\taccepted=0",false,false);
        s.line(b"MIGRATION_SCHEDULE\texact=0\tstale=0\tunknown=0\tfallback=true\tindex=inventory_slot\taccepted=1",false,false);
        s.line(b"MIGRATION_SCHEDULE\texact=0\tstale=0\tunknown=0\tfallback=true\tindex=inventory_slot\taccepted=0",true,false);
        assert_eq!(s.schedule,Some((367,0,0,false)));
        s.line(b"MIGRATION_SCHEDULE\texact=0\tstale=0\tunknown=0\tfallback=true\tindex=inventory_slot\taccepted=0",false,false);
        assert_eq!(s.schedule,Some((0,0,0,true)));
        assert_eq!(s.metadata_ready,Some(5));
        s.line(b"MIGRATION_COMPILER_DEFERRED\tPreflight",false,false);
        s.line(b"MIGRATION_STAGE\tgenerated=3\tqueued=7\theld=1\tcompiler_error=None",false,false);
        s.line(b"MIGRATION_COMPILER_RECONNECT\tbackoff_seconds=2",false,false);
        assert_eq!((s.stage_queued,s.compiler_reconnects,s.compiler_deferred),(Some(7),1,true));
        s.line(b"PIPELINE\tCompiling\t1/7\ta.py",false,false);
        assert!(!s.compiler_deferred);
        s.line(b"MIGRATION_GPU_SAMPLE\theld=true\ttemperature_c=Some(82)\tfree_mib=Some(512)\tbusy_percent=Some(99)",false,false);
        assert_eq!((s.gpu_hot,s.gpu_temp,s.gpu_free,s.gpu_busy),(true,Some(82),Some(512),Some(99)));
        s.line(b"MIGRATION_GPU_SAMPLE\theld=true\ttemperature_c=None\tfree_mib=None\tbusy_percent=None",false,false);
        assert!(s.gpu_sample_seen&&s.gpu_hot);assert_eq!(s.gpu_temp,None);
        s.line(b"MIGRATION_MEMORY_PRESSURE\tHold",false,false);
        s.line(b"MIGRATION_STORAGE_WAIT\tavailable_bytes=10\treserve_bytes=100",false,false);
        assert_eq!(s.memory_pressure.as_deref(),Some("Hold"));assert!(s.storage_wait);
        s.line(b"MIGRATION_MEMORY_PRESSURE\tNormal",false,false);
        s.line(b"MIGRATION_STORAGE_RESUMED\tknown=true",false,false);
        assert_eq!(s.memory_pressure.as_deref(),Some("Normal"));assert!(!s.storage_wait);
        s.line(b"MIGRATION_CPU_SAMPLE\tbusy_percent=Some(97)",false,false);
        s.line(b"MIGRATION_CPU_PACING\tactive=true\tbusy_percent=Some(97)",false,false);
        assert_eq!(s.cpu_busy,Some(97));assert!(s.cpu_paced);
        s.line(b"MIGRATION_CPU_SAMPLE\tbusy_percent=None",false,false);
        s.line(b"MIGRATION_CPU_PACING\tactive=false\tbusy_percent=Some(75)",false,false);
        assert_eq!(s.cpu_busy,None);assert!(!s.cpu_paced);
        s.line(b"PIPELINE\tChunkSaved\t1/7\ta.py",false,false);
        s.line(b"PIPELINE\tEvidenceHeld\t2/7\tb.py",false,false);
        s.line(b"MIGRATION_HANDOFF_HELD\tinvalid_evidence=1",false,false);
        assert_eq!((s.parts_saved,s.evidence_held,s.handoff_invalid),(1,1,Some(1)));
        s.line(b"MIGRATION_HANDOFF\tmetadata_compiled=5\taccepted=0\tprivate/path",false,false);
        assert_eq!(s.handoff.as_deref(),Some("private/path"));
        assert_eq!(s.handoff_count,Some(5));
        s.line(b"PUBLIC_WHOLE_SUMMARY\tcompiled=2\tfailed=3\theld=4\trepaired=1\taccepted=0",false,false);
        assert_eq!(s.whole,Some([2,3,4,1]));
        s.line(b"PUBLIC_ASSEMBLY_REPAIR\tcompiled=1\tfailed=2\theld=3\taccepted=0",false,false);
        assert_eq!(s.assembly_repair,Some([1,2,3]));
        s.line(b"PUBLIC_ASSEMBLY_REPAIR\tcompiled=9\tfailed=0\theld=0\taccepted=1",false,false);
        assert_eq!(s.assembly_repair,Some([1,2,3]));
        s.line(b"MIGRATION_IDLE_WATCH\tlocal_metadata_complete=1\taccepted=0",false,false);
        assert!(s.idle_watch);
        s.line(b"PUBLIC_ASSEMBLY_SUMMARY\tcompiled=2\tfailed=3\theld=4\tincomplete=5\treused=6\taccepted=0",false,false);
        assert_eq!(s.assembly,Some([2,3,4,5,6]));
        s.line(b"PUBLIC_ASSEMBLY_SUMMARY\tcompiled=9\tfailed=0\theld=0\tincomplete=0\treused=0\taccepted=1",false,false);
        assert_eq!(s.assembly,Some([2,3,4,5,6]));
        s.line(b"PUBLIC_ASSEMBLY_SUMMARY\tcompiled=9\tfailed=0\theld=0\tincomplete=0\treused=0\taccepted=0",true,false);
        assert_eq!(s.assembly,Some([2,3,4,5,6]));
        s.line(b"MIGRATION_CONTRACT_SUMMARY\tpassed=1\tfailed=0\tpending=0\theld=0\taccepted=0",false,false);
        assert_eq!(s.contract,Some([1,0,0,0]));
        s.line(b"MIGRATION_CONTRACT_SUMMARY\tpassed=2\tfailed=0\tpending=0\theld=0\taccepted=1",false,false);
        assert_eq!(s.contract,Some([1,0,0,0]));
        s.line(b"PIPELINE\tRepairFreshBase\t1/7\ta.py",false,false);
        assert_eq!(s.strategy.as_deref(),Some("RepairFreshBase"));
        s.line(b"PIPELINE\tModelInvalidResponse\t1/7\ta.py",false,false);
        assert_eq!(s.last_model_issue.as_deref(),Some("ModelInvalidResponse"));
        s.line(b"PIPELINE\tDuplicateRepair\t1/7\ta.py",false,false);assert_eq!(s.duplicates,1);
        s.line(b"MIGRATION_HANDOFF_DEFERRED\tstorage_reserve",false,false);assert!(s.handoff_deferred);
        s.line(b"MIGRATION_ROUND_RESUME\tattempt=8",false,false);assert_eq!(s.round,Some(8));
        s.line(b"MIGRATION_RETRY_WAIT\tseconds=30",false,false);assert_eq!(s.retry_wait,Some(30));
        s.line(b"PIPELINE\tRepairing\t2/7\tb.py",false,false);assert_eq!(s.retry_wait,None);
        s.line(b"MODULE_IMPORT_SUMMARY\ttracked=2\tambiguous=3\tunresolved=4\tself_reference=1\tpartial=5\taccepted=0",false,false);
        assert_eq!(s.imports,Some([2,3,4,1,5]));
        s.line(b"MODULE_IMPORT_SUMMARY\ttracked=9\tambiguous=0\tunresolved=0\tself_reference=0\tpartial=0\taccepted=1",false,false);
        assert_eq!(s.imports,Some([2,3,4,1,5]));
        for _ in 0..500{s.line(b"event",false,false);}assert_eq!(s.rows.len(),ROWS);
    }
    #[test]
    fn runtime_session_sync_revokes_stale_approval_and_does_not_mix_identities(){
        let mut c=Config::new(Path::new("."));
        let session=super::super::local_chat::RuntimeSession{port:55561,model:"blackchpok-55561".into(),key:"synthetic-test".into()};
        c.approved=true;c.sync_session(Some(&session));
        assert!(!c.approved);assert_eq!(c.port,"55561");assert_eq!(c.model,session.model);
        c.approved=true;c.sync_session(Some(&session));assert!(c.approved);
        c.sync_session(None);assert!(!c.approved);assert!(c.model.is_empty());assert!(c.session.is_none());
    }
    #[test]
    fn real_inventory_process(){
        let Some(exe)=std::env::var_os("BLACKCHPOK_UI_SMOKE_SUPERVISOR")else{return;};
        let root=Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
        let git=Command::new("git").arg("-C").arg(&root).args(["rev-parse","HEAD"]).output().unwrap();
        assert!(git.status.success());
        let mut c=Config::new(&root);c.exe=PathBuf::from(exe).to_string_lossy().into_owned();
        c.revision=String::from_utf8(git.stdout).unwrap().trim().to_owned();c.approved=true;
        let job=launch(c.plan(&root,Mode::Inventory).unwrap(),&egui::Context::default()).unwrap();
        job.worker.join().unwrap();let s=lock(&job.state);assert!(s.success,"{:?}",s.outcome);assert!(s.inventory.unwrap()>0);
    }
}
