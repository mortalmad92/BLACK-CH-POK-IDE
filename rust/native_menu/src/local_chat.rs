//! One explicitly started, loopback-only llama.cpp child for standalone chat.
use super::{ChatBlock, ChatCard};
use blackchpok_point_edit::{
    native_local_model::{Client, Error, ProfileBenchmark, ProfileDecision, QualityProbe, ReplyLanguage, compare_profiles},
    native_runtime_profile::{self as profile, Candidate, CacheChoice, Loading, Placement, Request},
    native_gguf::inspect_layout,
};
use eframe::egui;
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    time::{Duration, Instant},
};

/// Process-local connection capability. Never serialize, display or log the
/// key; only an explicitly approved local worker receives it.
#[derive(Clone,PartialEq,Eq)]
pub(super) struct RuntimeSession{pub(super) port:u16,pub(super) model:String,pub(super) key:String}
// Windows owns the actual process handle, not a PID or executable-name
// search. A non-inheritable kill-on-close job releases the launched child
// even if the UI process terminates without running Rust destructors.
#[cfg(windows)]
mod process_job{
    use std::{ffi::c_void,io,mem::{size_of,zeroed},os::windows::io::AsRawHandle,process::Child,ptr};
    type Handle=*mut c_void;
    #[repr(C)]
    struct BasicLimits{
        process_time:i64,job_time:i64,flags:u32,min_working:usize,max_working:usize,
        active_processes:u32,affinity:usize,priority:u32,scheduling:u32,
    }
    #[repr(C)]
    struct ExtendedLimits{
        basic:BasicLimits,io:[u64;6],process_memory:usize,job_memory:usize,peak_process:usize,peak_job:usize,
    }
    #[link(name="kernel32")]
    extern "system"{
        fn CreateJobObjectW(attributes:*const c_void,name:*const u16)->Handle;
        fn SetInformationJobObject(job:Handle,class:i32,info:*const c_void,size:u32)->i32;
        fn AssignProcessToJobObject(job:Handle,process:Handle)->i32;
        fn CloseHandle(handle:Handle)->i32;
    }
    pub(super) struct Job(Handle);
    impl Job{
        pub(super) fn new()->io::Result<Self>{
            let h=unsafe{CreateJobObjectW(ptr::null(),ptr::null())};
            if h.is_null(){return Err(io::Error::last_os_error());}
            let job=Self(h);
            let mut limits:ExtendedLimits=unsafe{zeroed()};
            limits.basic.flags=0x2000; // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            if unsafe{SetInformationJobObject(job.0,9,(&limits as *const ExtendedLimits).cast(),size_of::<ExtendedLimits>() as u32)}==0{
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }
        pub(super) fn attach(&self,child:&Child)->io::Result<()>{
            if unsafe{AssignProcessToJobObject(self.0,child.as_raw_handle().cast())}==0{
                Err(io::Error::last_os_error())
            }else{Ok(())}
        }
    }
    impl Drop for Job{fn drop(&mut self){unsafe{CloseHandle(self.0);}}}
}
struct Server(Child,#[cfg(windows)] process_job::Job);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Server {
    fn spawn(cmd:&mut Command)->Result<Self,Error>{
        #[cfg(windows)]
        let job=process_job::Job::new().map_err(|_|Error::Unavailable)?;
        let child=cmd.spawn().map_err(|_|Error::Unavailable)?;
        #[cfg(windows)]
        {
            let mut server=Self(child,job);
            if server.1.attach(&server.0).is_err(){
                let _=server.finish();
                return Err(Error::Unavailable);
            }
            Ok(server)
        }
        #[cfg(not(windows))]
        {Ok(Self(child))}
    }
    fn finish(&mut self) -> Result<(), Error> {
        if self.0.try_wait().map_err(|_| Error::Unavailable)?.is_none() {
            self.0.kill().map_err(|_| Error::Unavailable)?;
            self.0.wait().map_err(|_| Error::Unavailable)?;
        }
        Ok(())
    }
}
fn installed_runtime() -> Result<(PathBuf, PathBuf), Error> {
    let fail = |_| Error::Unavailable;
    // Resolve only beside the installed source build, never inside the opened project.
    let exe = std::env::current_exe().map_err(fail)?;
    let root = exe
        .ancestors()
        .find(|path| exe.starts_with(path.join("rust/native_menu/target")))
        .ok_or(Error::InvalidConfig)?;
    let runtime = root.join("userdata/runtime");
    let program = runtime.join(format!("llama-server{}", std::env::consts::EXE_SUFFIX));
    if !program.is_file()
        || program.is_symlink()
        || runtime.is_symlink()
        || !program
            .canonicalize()
            .map_err(fail)?
            .starts_with(root.canonicalize().map_err(fail)?.join("userdata/runtime"))
    {
        return Err(Error::Unavailable);
    }
    Ok((runtime, program))
}
fn launch(model: &Path, stop: &AtomicBool, migration:bool) -> Result<(Server, Client, RuntimeSession), Error> {
    let (runtime, program) = installed_runtime()?;
    launch_profile(model, stop, &runtime, &program, None,migration,None)
}
fn launch_profile(model: &Path, stop: &AtomicBool, runtime: &Path, program: &Path,
                  candidate: Option<&Candidate>,migration:bool,resume:Option<&RuntimeSession>) -> Result<(Server, Client, RuntimeSession), Error> {
    let fail = |_| Error::Unavailable;
    if stop.load(Ordering::Acquire) { return Err(Error::Cancelled); }
    // Same preferred loopback address as the reference runtime. A busy
    // port is never seized; initial launch may select a free port.
    // Recovery must retain the exact authorized port and credentials.
    let listener=match resume{
        Some(s)=>std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST,s.port)).map_err(fail)?,
        None=>std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST,8080))
            .or_else(|_|std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST,0))).map_err(fail)?,
    };
    let port=listener.local_addr().map_err(fail)?.port();
    let (alias,key)=if let Some(s)=resume{(s.model.clone(),s.key.clone())}else{
        let mut random=[0u8;32];
        getrandom::fill(&mut random).map_err(|_|Error::Unavailable)?;
        (format!("blackchpok-{port}"),random.iter().map(|v|format!("{v:02x}")).collect::<String>())
    };
    let mut file = tempfile::NamedTempFile::new().map_err(fail)?;
    writeln!(file, "{key}").map_err(fail)?;
    let mut cmd = Command::new(program);
    cmd.current_dir(runtime)
        .args([
            "--offline",
            "--host",
            "127.0.0.1",
            "--port",
            &port.to_string(),
            "--no-webui",
            "--api-key-file",
        ])
        .arg(file.path())
        .arg("-m")
        .arg(model)
        .args(["-a", &alias, "-ngl", "99", "--cache-ram", "0"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(candidate) = candidate {
        cmd.args(&candidate.args);
    } else if migration{
        // Explicit long-context profile; keep KV on host RAM as in the
        // legacy runtime. One slot and the same trusted local executable.
        cmd.args(["-c","16384","-np","1","--no-kv-offload"]);
    } else {
        cmd.args(["-c", "4096", "-np", "1"]);
    }
    scrub_runtime_env(&mut cmd);
    drop(listener);
    let mut server = Server::spawn(&mut cmd)?;
    let start = Instant::now();
    while !stop.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(120) {
        if server.0.try_wait().map_err(fail)?.is_some() {return Err(Error::Unavailable);}
        if let Ok(client) = Client::connect(port,key.clone(),alias.clone(),Duration::from_secs(120),stop) {
            if server.0.try_wait().map_err(fail)?.is_none() {return Ok((server,client,RuntimeSession{port,model:alias,key}));}
            return Err(Error::Unavailable);
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    Err(Error::Unavailable)
}
fn scrub_runtime_env(cmd:&mut Command) {
    for (k, _) in std::env::vars_os() {
        let name = k.to_string_lossy().to_ascii_uppercase();
        if name.starts_with("LLAMA_") || name.starts_with("HF_") || name.starts_with("CHPOK_") {
            cmd.env_remove(k);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
}

// Fixed installed executable only; captured help is capability evidence, not code.
fn backend_help(runtime:&Path,program:&Path,stop:&AtomicBool)->Result<profile::HelpCaps,Error>{
    let mut cmd=Command::new(program);
    cmd.current_dir(runtime).arg("--help").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    scrub_runtime_env(&mut cmd);
    if stop.load(Ordering::Acquire){return Err(Error::Cancelled);}
    let mut child=Server::spawn(&mut cmd)?;
    let stdout=child.0.stdout.take().ok_or(Error::Unavailable)?;
    let reader=std::thread::spawn(move||{
        let mut raw=Vec::new();
        stdout.take(1024*1024+1).read_to_end(&mut raw).map(|_|raw)
    });
    let start=Instant::now();
    let status=loop{
        if stop.load(Ordering::Acquire)||start.elapsed()>Duration::from_secs(10){
            child.finish()?;
            return Err(if stop.load(Ordering::Acquire){Error::Cancelled}else{Error::Unavailable});
        }
        if let Some(status)=child.0.try_wait().map_err(|_|Error::Unavailable)?{break status;}
        std::thread::sleep(Duration::from_millis(25));
    };
    if !status.success(){return Err(Error::Unavailable);}
    while !reader.is_finished(){
        if stop.load(Ordering::Acquire)||start.elapsed()>Duration::from_secs(10){return Err(Error::Unavailable);}
        std::thread::sleep(Duration::from_millis(10));
    }
    let raw=reader.join().map_err(|_|Error::Unavailable)?.map_err(|_|Error::Unavailable)?;
    profile::HelpCaps::parse(std::str::from_utf8(&raw).map_err(|_|Error::InvalidResponse)?)
        .map_err(|_|Error::InvalidConfig)
}
#[derive(Clone,Debug)]
pub(super) struct ProfileRow {
    pub request:Request,
    pub median_ms:Option<f64>,
    pub decision:ProfileDecision,
    pub quality:QualityProbe,
    pub confirmation_ms:Option<f64>,
}
#[derive(Clone,Debug)]
pub(super) struct BenchmarkResult {
    pub context:u32,pub baseline_ms:Option<f64>,pub repeat_ms:Option<f64>,
    pub rows:Vec<ProfileRow>,pub rejected:usize,pub winner:Option<usize>,
    pub baseline_quality:QualityProbe,pub repeat_quality:QualityProbe,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum BenchmarkPhase { Inspecting, Baseline, Candidate{index:usize,total:usize}, Recheck, Confirming }
fn benchmark_candidates(layout:&blackchpok_point_edit::native_gguf::TensorLayout,
                        help:&profile::HelpCaps,budget:u64,context:u32,extended:bool)
    ->Result<(Candidate,Vec<(Request,Candidate)>,usize),Error>{
    let baseline=Request{context,kv_budget_bytes:budget,cache:CacheChoice::F16,
        loading:Loading::Default,placement:Placement::Default,flash_attention:false,ngram:false,cpu_moe:false};
    let base=profile::candidate(layout,baseline,help).map_err(|_|Error::InvalidConfig)?;
    let allowed=Request{cache:if extended{CacheChoice::Q4}else{CacheChoice::Q8},
        loading:if extended{Loading::LazyMmap}else{Loading::Default},
        flash_attention:true,ngram:extended,..baseline};
    let mut entries=Vec::new();let mut rejected=0;
    let mut seen=std::collections::BTreeSet::new();seen.insert(base.args.clone());
    let catalog=if extended{profile::catalog(layout,allowed,help)}else{
        vec![profile::CatalogEntry{request:allowed,result:profile::candidate(layout,allowed,help)}]
    };
    for entry in catalog {
        match entry.result {
            Ok(c) if seen.insert(c.args.clone())=>entries.push((entry.request,c)),
            Ok(_)=>{},
            Err(_)=>rejected+=1,
        }
    }
    if entries.is_empty(){return Err(Error::InvalidConfig);}
    Ok((base,entries,rejected))
}
fn compare_both(first:ProfileDecision,second:ProfileDecision)->ProfileDecision{
    use ProfileDecision::*;
    match (first,second){
        (RecommendCandidate,RecommendCandidate)=>RecommendCandidate,
        (Incomparable,_)|(_,Incomparable)=>Incomparable,
        _=>KeepBaseline,
    }
}
fn choose_winner(rows:&[ProfileRow])->Option<usize>{
    rows.iter().enumerate().filter_map(|(i,r)|{
        if r.decision!=ProfileDecision::RecommendCandidate||!r.quality.all_passed(){return None;}
        let ms=r.median_ms.filter(|v|v.is_finite()&&*v>0.)?;
        Some((i,ms))
    }).min_by(|a,b|a.1.total_cmp(&b.1)).map(|(i,_)|i)
}
fn run_benchmark(model:&Path,budget:u64,context:u32,extended:bool,stop:&AtomicBool,phase:impl Fn(BenchmarkPhase))->Result<BenchmarkResult,Error>{
    phase(BenchmarkPhase::Inspecting);
    let (runtime,program)=installed_runtime()?;
    let layout=inspect_layout(model).map_err(|_|Error::InvalidConfig)?;
    let help=backend_help(&runtime,&program,stop)?;
    let (baseline,candidates,rejected)=benchmark_candidates(&layout,&help,budget,context,extended)?;
    let stamp=|path:&Path|->Result<_,Error>{
        let m=std::fs::metadata(path).map_err(|_|Error::InvalidConfig)?;
        Ok((m.len(),m.modified().map_err(|_|Error::InvalidConfig)?))
    };
    let initial=stamp(model)?;let binary=stamp(&program)?;
    let sample=|p:&Candidate|->Result<(ProfileBenchmark,QualityProbe),Error>{
        if stop.load(Ordering::Acquire){return Err(Error::Cancelled);}
        if stamp(model)?!=initial||stamp(&program)?!=binary||inspect_layout(model).map_err(|_|Error::InvalidConfig)?!=layout{
            return Err(Error::InvalidConfig);
        }
        let (mut server,mut client,_session)=launch_profile(model,stop,&runtime,&program,Some(p),false,None)?;
        let result=if client.context_window()==context{
            client.benchmark_profile(stop).and_then(|speed|client.probe_profile_quality(stop).map(|quality|(speed,quality)))
        }else{Err(Error::WrongModel)};
        server.finish()?;
        if stamp(model)?!=initial||stamp(&program)?!=binary{return Err(Error::InvalidConfig);}
        result
    };
    phase(BenchmarkPhase::Baseline);
    let (b,baseline_quality)=sample(&baseline)?;
    let mut samples=Vec::new();
    let total=candidates.len();
    for (i,(request,candidate)) in candidates.into_iter().enumerate(){
        phase(BenchmarkPhase::Candidate{index:i+1,total});
        // Abort rather than retry another load after a lifecycle or identity failure.
        let (speed,quality)=sample(&candidate)?;
        samples.push((request,candidate,speed,quality));
    }
    phase(BenchmarkPhase::Recheck);
    let (repeat,repeat_quality)=sample(&baseline)?;
    if stop.load(Ordering::Acquire){return Err(Error::Cancelled);}
    let baseline_ok=baseline_quality.all_passed()&&repeat_quality.all_passed();
    let mut rows:Vec<_>=samples.iter().map(|(request,_,c,quality)|ProfileRow{
        request:*request,median_ms:c.median_request_ms(),quality:*quality,confirmation_ms:None,
        decision:if baseline_ok&&quality.all_passed(){
            compare_both(compare_profiles(&b,c),compare_profiles(&repeat,c))
        }else{ProfileDecision::Incomparable},
    }).collect();
    // Reopen the strongest candidate in a fresh owned child. If its smoke
    // answers or speed regress, try the next eligible one instead.
    let winner=loop{
        let Some(index)=choose_winner(&rows)else{break None;};
        phase(BenchmarkPhase::Confirming);
        let (confirmation,quality)=sample(&samples[index].1)?;
        rows[index].confirmation_ms=confirmation.median_request_ms();
        let decision=if quality.all_passed(){
            compare_both(compare_profiles(&b,&confirmation),compare_profiles(&repeat,&confirmation))
        }else{ProfileDecision::Incomparable};
        rows[index].decision=decision;
        if decision==ProfileDecision::RecommendCandidate{break Some(index);}
    };
    if stop.load(Ordering::Acquire){return Err(Error::Cancelled);}
    Ok(BenchmarkResult{context,baseline_ms:b.median_request_ms(),repeat_ms:repeat.median_request_ms(),
        rows,rejected,winner,baseline_quality,repeat_quality})
}

use blackchpok_point_edit::native_chain::OwnerDevelopmentGrant;
const OWNER_JOB:usize=usize::MAX; // Never an index into the public draft list.
type GenerationRequest=(usize,String,Turns,ReplyLanguage,Option<OwnerDevelopmentGrant>);
type Turns = Vec<(String, String)>;
enum Event {
    Ready(u32,RuntimeSession),
    BenchmarkProgress(BenchmarkPhase),
    Benchmark(Result<BenchmarkResult, Error>),
    Delta(String),
    Reply(usize, String, u32, f64, usize),
    Failed(Error),
}
struct Worker {
    stop: Arc<AtomicBool>,
    send: Sender<GenerationRequest>,
    events: Receiver<Event>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
#[derive(Default)]
pub(super) struct Chat {
    worker: Option<Worker>,
    pub name: String,
    pub ready: bool,
    pub waiting: Option<usize>,
    pub history: BTreeMap<usize, Turns>,
    pub isolated: std::collections::BTreeSet<usize>,
    pub last_context: BTreeMap<usize, usize>,
    owner_reply: Option<String>,
    submitted: String,
    partial: String,

    pub error: Option<Error>,
    pub metrics: BTreeMap<usize,(u32, f64)>,
    pub cards: BTreeMap<usize, Vec<ChatCard>>,
    pub since: Option<Instant>,
    pub benchmarking: bool,
    pub benchmark_phase: Option<BenchmarkPhase>,
    pub benchmark_result: Option<BenchmarkResult>,
    pub runtime_context: Option<u32>,
    session:Option<RuntimeSession>,
    migration_reserved:bool,
    migration_lease:Arc<AtomicBool>,
}
impl Chat {
    pub(super) fn migration_session(&self)->Option<&RuntimeSession>{
        if self.ready&&!self.stopping()&&!self.benchmarking{self.session.as_ref()}else{None}
    }
    pub(super) fn reserve_migration(&mut self,reserved:bool){self.migration_reserved=reserved;self.migration_lease.store(reserved,Ordering::Release);}
    pub fn active(&self) -> bool {
        self.worker.is_some()
    }
    pub fn stopping(&self) -> bool {
        self.worker
            .as_ref()
            .is_some_and(|w| w.stop.load(Ordering::Acquire))
    }
    fn mark_reply(&mut self,id:usize,role:u8){
        if let Some(card)=self.cards.get_mut(&id).and_then(|v|v.last_mut()){
            if card.role==6{card.role=role;}
        }
    }
    pub fn stop(&mut self) {
        if self.migration_reserved{return;}
        self.session=None;
        if let Some(w) = &self.worker {
            w.stop.store(true, Ordering::Release);
        }
        if let Some(id) = self.waiting {
            if !self.partial.is_empty() {
                self.mark_reply(id,5);
            }
        }
        self.partial.clear();
        self.submitted.clear();
        self.ready = false;
        self.runtime_context = None;
        self.benchmark_phase = None;
        self.waiting = None;
        self.since = None;
        self.error = None;

    }
    pub fn benchmark(&mut self,path:PathBuf,budget:u64,context:u32,extended:bool,ctx:egui::Context){
        if self.active()||self.migration_reserved||budget==0||context<256{return;}
        self.name=path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.error=None;self.ready=false;self.benchmark_result=None;
        self.benchmarking=true;self.benchmark_phase=Some(BenchmarkPhase::Inspecting);self.runtime_context=None;self.since=Some(Instant::now());
        let (send,_rx)=mpsc::channel();
        let (tx,events)=mpsc::channel();
        let stop=Arc::new(AtomicBool::new(false));let halt=stop.clone();
        let thread=std::thread::spawn(move||{
            let result=run_benchmark(&path,budget,context,extended,&halt,|phase|{
                let _=tx.send(Event::BenchmarkProgress(phase));ctx.request_repaint();
            });
            let _=tx.send(Event::Benchmark(result));ctx.request_repaint();
        });
        self.worker=Some(Worker{stop,send,events,thread:Some(thread)});
    }
    pub fn load(&mut self,path:PathBuf,ctx:egui::Context){self.load_mode(path,ctx,false);}
    pub(super) fn load_for_migration(&mut self,path:PathBuf,ctx:egui::Context){self.load_mode(path,ctx,true);}
    fn load_mode(&mut self, path: PathBuf, ctx: egui::Context,migration:bool) {
        if self.active()||self.migration_reserved {
            return;
        }
        self.benchmark_result=None;
        self.name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.error = None;
        self.since = Some(Instant::now());
        let (send, rx) = mpsc::channel::<GenerationRequest>();
        let (tx, events) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let halt = stop.clone();
        let lease=self.migration_lease.clone();
        let thread = std::thread::spawn(move || {
            let notify = |event| {
                let _ = tx.send(event);
                ctx.request_repaint();
            };
            let (mut server, mut client, session) = match launch(&path, &halt,migration) {
                Ok(v) => v,
                Err(e) => {
                    notify(Event::Failed(e));
                    return;
                }
            };
            notify(Event::Ready(client.context_window(),session.clone()));
            while !halt.load(Ordering::Acquire) {
                match server.0.try_wait(){
                    Ok(None)=>(),
                    Ok(Some(_)) if lease.load(Ordering::Acquire)=>{
                        drop(server);
                        // A migration child can reconnect only to this exact
                        // identity. Never change port or load an extra model.
                        let mut delay=1u64;
                        let recovered=loop{
                            if halt.load(Ordering::Acquire)||!lease.load(Ordering::Acquire){notify(Event::Failed(Error::Unavailable));return;}
                            let until=Instant::now()+Duration::from_secs(delay);
                            while Instant::now()<until{
                                if halt.load(Ordering::Acquire)||!lease.load(Ordering::Acquire){notify(Event::Failed(Error::Cancelled));return;}
                                std::thread::sleep(Duration::from_millis(100));
                            }
                            let result=installed_runtime().and_then(|(runtime,program)|
                                launch_profile(&path,&halt,&runtime,&program,None,migration,Some(&session)));
                            match result{
                                Ok(v)=>break v,
                                Err(Error::Unavailable)=>delay=(delay*2).min(30),
                                Err(e)=>{notify(Event::Failed(e));return;},
                            }
                        };
                        (server,client,_)=recovered;
                        notify(Event::Ready(client.context_window(),session.clone()));
                    },
                    _=>{notify(Event::Failed(Error::Unavailable));return;}
                }
                match rx.recv_timeout(Duration::from_millis(150)) {
                    Ok((id, text, history, language, grant)) => {
                        if (id==OWNER_JOB)!=grant.is_some() || grant.as_ref().is_some_and(|g|!g.current()){
                            notify(Event::Failed(Error::Cancelled));
                            continue;
                        }
                        let started = Instant::now();
                        match client.stream_conversation_language(&history, &text, language, &halt, |part| {
                            if grant.as_ref().is_some_and(|g|!g.current()){
                                halt.store(true,Ordering::Release);
                            }else{notify(Event::Delta(part.to_owned()))}
                        }) {
                            Ok((n, used)) => notify(Event::Reply(
                                id,
                                text,
                                n,
                                started.elapsed().as_secs_f64(),
                                used,
                            )),
                            Err(e) => notify(Event::Failed(e)),
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(_) => break,
                }
            }
        });
        self.worker = Some(Worker {
            stop,
            send,
            events,
            thread: Some(thread),
        });
    }
    pub fn send(&mut self, id: usize, text: &str, ukrainian:bool) {
        if id!=OWNER_JOB {self.enqueue(id,text,ukrainian,None);}
    }
    pub fn clear_owner(&mut self){
        if self.owner_busy(){self.stop();}
        self.owner_reply=None;
    }
    pub fn owner_busy(&self)->bool{self.waiting==Some(OWNER_JOB)}
    pub fn take_owner_reply(&mut self,grant:&OwnerDevelopmentGrant)->Option<String>{
        self.owner_reply.take().filter(|_|grant.current())
    }
    pub fn ask_owner(&mut self,grant:&OwnerDevelopmentGrant,text:&str,uk:bool)->bool{
        if !grant.current()||self.waiting.is_some(){return false;}
        self.owner_reply=None;
        self.enqueue(OWNER_JOB,text,uk,Some(grant.clone()));
        self.owner_busy()
    }
    fn enqueue(&mut self,id:usize,text:&str,ukrainian:bool,grant:Option<OwnerDevelopmentGrant>){
        if self.migration_reserved || !self.ready || self.waiting.is_some() || text.trim().is_empty() {
            return;
        }
        if let Some(worker) = &self.worker {
            let history = if id==OWNER_JOB||self.isolated.contains(&id) {
                Vec::new()
            } else {
                self.history.get(&id).cloned().unwrap_or_default()
            };
            let language=if ukrainian{ReplyLanguage::Ukrainian}else{ReplyLanguage::English};
            if worker.send.send((id, text.to_owned(), history, language,grant)).is_ok() {
                if id!=OWNER_JOB{self.submitted = text.to_owned();}
                self.partial.clear();
                self.waiting = Some(id);
                self.metrics.remove(&id);
                self.since = Some(Instant::now());
                self.error = None;

            }
        }
    }
    pub fn poll(&mut self, ctx: &egui::Context, drafts: &mut [String]) {
        if self.stopping() {
            if self
                .worker
                .as_ref()
                .and_then(|w| w.thread.as_ref())
                .is_some_and(|t| t.is_finished())
            {
                self.worker = None;
                self.benchmarking = false;
                self.benchmark_phase = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
            return;
        }
        if self.since.is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        let Some(w) = &self.worker else { return };
        let mut delta = String::new();
        let event = loop {
            match w.events.try_recv() {
                Ok(Event::Delta(part)) => delta.push_str(&part),
                Ok(v) => break Some(v),
                Err(mpsc::TryRecvError::Empty) => break None,
                Err(_) => break Some(Event::Failed(Error::Unavailable)),
            }
        };
        if self.owner_busy(){
            self.partial.push_str(&delta);
        }else if let Some(id) = self.waiting.filter(|_| !delta.is_empty()) {
            let cards = self.cards.entry(id).or_default();
            if self.partial.is_empty() {
                if cards.len() >= 128 {
                    cards.drain(..2);
                }
                cards.push(ChatCard {
                    role: 1,
                    blocks: vec![ChatBlock {
                        code: false,
                        language: String::new(),
                        body: std::mem::take(&mut self.submitted),
                    }],
                });
                cards.push(ChatCard {
                    role: 6,
                    blocks: Vec::new(),
                });

            }
            self.partial.push_str(&delta);
            if let Some(last) = cards.last_mut() {
                last.blocks = blocks(&self.partial);
            }
        }
        let Some(event) = event else { return };
        if let Event::BenchmarkProgress(phase)=&event {
            self.benchmark_phase=Some(*phase);ctx.request_repaint();return;
        }
        self.since = None;
        match event {
            Event::Delta(_) => unreachable!(),
            Event::Ready(context,session) => {self.ready = true;self.runtime_context=Some(context);self.session=Some(session);}
            Event::BenchmarkProgress(_) => unreachable!(),
            Event::Benchmark(result) => {
                self.worker = None;self.benchmarking=false;self.benchmark_phase=None;self.ready=false;
                match result {Ok(r)=>self.benchmark_result=Some(r),Err(e)=>self.error=Some(e)}
            }
            Event::Failed(e) => {
                if self.migration_reserved{
                    // The actual server worker has failed. Do not retain a
                    // stale ready capability or silently launch another model.
                    self.ready=false;self.session=None;self.error=Some(e);return;
                }
                if self.benchmarking || !self.ready {
                    self.stop();self.error=Some(e);return;
                }
                if let Some(id) = self.waiting {
                    if !self.partial.is_empty() {
                        self.mark_reply(id,5);
                    }
                }
                if !matches!(
                    e,
                    Error::ContextFull | Error::Truncated | Error::InvalidConfig
                ) {
                    self.stop();
                }
                self.error = Some(e);
            }
            Event::Reply(OWNER_JOB,_,_,_,_) if self.owner_busy()=>{
                self.owner_reply=Some(std::mem::take(&mut self.partial));
            }
            Event::Reply(id, ..) if self.waiting!=Some(id)=>{self.stop();return;}
            Event::Reply(id, text, n, seconds, used) => {
                if let Some(draft) = drafts.get_mut(id) {
                    if draft == &text {
                        draft.clear();
                    }
                }
                self.mark_reply(id,2);
                self.last_context.insert(id, used);
                if !self.isolated.contains(&id) {
                    let history = self.history.entry(id).or_default();
                    history.push((text, std::mem::take(&mut self.partial)));
                    let remove = history.len()
                        - blackchpok_point_edit::native_local_model::recent_turns(history).len();
                    history.drain(..remove);
                }
                self.metrics.insert(id,(n,seconds));
            }
        }
        self.waiting = None;
        self.partial.clear();
        self.submitted.clear();
    }
}
fn blocks(text: &str) -> Vec<ChatBlock> {
    let mut out = Vec::new();
    let mut code = false;
    let mut language = String::new();
    let mut body = String::new();
    for line in text.split_inclusive('\n') {
        if let Some(tag) = line.trim().strip_prefix("\x60\x60\x60") {
            if !body.is_empty() {
                out.push(ChatBlock {
                    code,
                    language: std::mem::take(&mut language),
                    body: std::mem::take(&mut body),
                });
            }
            language = if code {
                String::new()
            } else {
                tag.trim().chars().take(48).collect()
            };
            code = !code;
        } else {
            body.push_str(line);
        }
    }
    if !body.is_empty() {
        out.push(ChatBlock {
            code,
            language,
            body,
        });
    }
    out
}
#[cfg(windows)]
#[test]
fn owned_runtime_job_closes_child_without_pid_search(){
    let mut cmd=Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact","local_chat::owned_runtime_job_child","--ignored"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child=cmd.spawn().unwrap();
    let job=process_job::Job::new().unwrap();
    if let Err(e)=job.attach(&child){let _=child.kill();let _=child.wait();panic!("job assignment: {e}");}
    assert!(child.try_wait().unwrap().is_none());
    drop(job);
    let until=Instant::now()+Duration::from_secs(5);
    while Instant::now()<until{
        if child.try_wait().unwrap().is_some(){return;}
        std::thread::sleep(Duration::from_millis(25));
    }
    let _=child.kill();let _=child.wait();panic!("owned child survived job close");
}
#[cfg(windows)]
#[test]
#[ignore="subprocess fixture for owned runtime job"]
fn owned_runtime_job_child(){std::thread::sleep(Duration::from_secs(30));}
#[test]
fn benchmark_progress_does_not_clear_elapsed_clock_or_chat_drafts(){
    let ctx=egui::Context::default();
    let (send,_rx)=mpsc::channel();
    let (tx,events)=mpsc::channel();
    let mut chat=Chat::default();
    chat.benchmarking=true;chat.since=Some(Instant::now());
    chat.worker=Some(Worker{stop:Arc::new(AtomicBool::new(false)),send,events,thread:None});
    let mut drafts=vec!["keep".to_owned()];
    tx.send(Event::BenchmarkProgress(BenchmarkPhase::Candidate{index:2,total:3})).unwrap();
    chat.poll(&ctx,&mut drafts);
    assert_eq!(chat.benchmark_phase,Some(BenchmarkPhase::Candidate{index:2,total:3}));
    assert!(chat.since.is_some()&&chat.benchmarking);
    assert_eq!(drafts,["keep"]);
    tx.send(Event::Benchmark(Err(Error::InvalidConfig))).unwrap();
    chat.poll(&ctx,&mut drafts);
    assert!(!chat.active()&&!chat.benchmarking);
    assert_eq!(chat.error,Some(Error::InvalidConfig));
    assert!(chat.benchmark_phase.is_none()&&chat.since.is_none());
}
#[test]
fn profile_winner_requires_two_baseline_wins_and_finite_latency(){
    use ProfileDecision::*;
    assert_eq!(compare_both(RecommendCandidate,KeepBaseline),KeepBaseline);
    assert_eq!(compare_both(RecommendCandidate,Incomparable),Incomparable);
    assert_eq!(compare_both(RecommendCandidate,RecommendCandidate),RecommendCandidate);
    let request=Request{context:4096,kv_budget_bytes:1,cache:CacheChoice::Q8,
        loading:Loading::Default,placement:Placement::Default,flash_attention:true,ngram:false,cpu_moe:false};
    let row=|decision,median_ms|ProfileRow{request,median_ms,decision,quality:QualityProbe{passed:3,total:3},confirmation_ms:None};
    let rows=[row(KeepBaseline,Some(1.)),row(RecommendCandidate,Some(20.)),
        row(RecommendCandidate,Some(f64::NAN)),row(RecommendCandidate,Some(10.)),
        row(Incomparable,Some(0.5))];
    assert_eq!(choose_winner(&rows),Some(3));
    assert_eq!(choose_winner(&rows[..1]),None);
    let mut rows=rows;rows[3].quality.passed=2;
    assert_eq!(choose_winner(&rows),Some(1));
}
#[test]
fn live_chat_preserves_code() {
    let parts = blocks("Hi\n\x60\x60\x60rs\n  let n=42;\n\x60\x60\x60\nEnd");
    assert_eq!(parts.len(), 3);
    assert!(parts[1].code);
    assert_eq!(parts[1].language, "rs");
    assert_eq!(parts[1].body, "  let n=42;\n");
}

#[test]
fn owner_stream_never_becomes_public_chat_or_model_context(){
    let mut chat=Chat::default();
    let (send,rx)=mpsc::channel();
    let (tx,events)=mpsc::channel();
    chat.worker=Some(Worker{stop:Arc::new(AtomicBool::new(false)),send,events,thread:None});
    chat.ready=true;
    chat.send(OWNER_JOB,"must not enter",false);
    assert!(rx.try_recv().is_err());
    let ctx=egui::Context::default();
    let mut drafts=vec!["user draft".to_owned()];
    chat.waiting=Some(OWNER_JOB);
    tx.send(Event::Delta("private fragment".into())).unwrap();
    chat.poll(&ctx,&mut drafts);
    assert!(chat.cards.is_empty());
    tx.send(Event::Reply(OWNER_JOB,"private question".into(),1,0.1,32)).unwrap();
    chat.poll(&ctx,&mut drafts);
    assert_eq!(chat.owner_reply.as_deref(),Some("private fragment"));
    assert!(chat.history.is_empty()&&chat.cards.is_empty()&&chat.metrics.is_empty()&&chat.last_context.is_empty());
    assert_eq!(drafts,["user draft"]);
    chat.clear_owner();
    assert!(chat.owner_reply.is_none());
    chat.send(0,"normal",false);
    let (id,_,history,_,grant)=rx.try_recv().unwrap();
    assert_eq!(id,0);
    assert!(grant.is_none()&&history.is_empty());
}
