//! One explicitly started, loopback-only llama.cpp child for standalone chat.
use super::{ChatBlock, ChatCard};
use blackchpok_point_edit::native_local_model::{Client, Error};
use eframe::egui;
use std::{
    collections::BTreeMap,
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    time::{Duration, Instant},
};

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn launch(model: &Path, stop: &AtomicBool) -> Result<(Server, Client), Error> {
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
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).map_err(fail)?;
    let port = listener.local_addr().map_err(fail)?.port();
    let mut random = [0u8; 32];
    getrandom::fill(&mut random).map_err(|_| Error::Unavailable)?;
    let key = random
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect::<String>();
    let alias = format!("blackchpok-{port}");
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
        .args([
            "-a",
            &alias,
            "-c",
            "4096",
            "-np",
            "1",
            "-ngl",
            "99",
            "--cache-ram",
            "0",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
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
    drop(listener);
    let mut server = Server(cmd.spawn().map_err(fail)?);
    let start = Instant::now();
    while !stop.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(120) {
        if server.0.try_wait().map_err(fail)?.is_some() {
            return Err(Error::Unavailable);
        }
        if let Ok(client) = Client::connect(
            port,
            key.clone(),
            alias.clone(),
            Duration::from_secs(120),
            stop,
        ) {
            if server.0.try_wait().map_err(fail)?.is_none() {
                return Ok((server, client));
            }
            return Err(Error::Unavailable);
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    Err(Error::Unavailable)
}

enum Event {
    Ready,
    Delta(String),
    Reply(usize, String, u32, f64),
    Failed(Error),
}
struct Worker {
    stop: Arc<AtomicBool>,
    send: Sender<(usize, String)>,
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
    submitted: String,
    partial: String,
    pub incomplete: std::collections::BTreeSet<usize>,
    pub error: Option<Error>,
    pub metrics: Option<(u32, f64)>,
    pub cards: BTreeMap<usize, Vec<ChatCard>>,
    pub since: Option<Instant>,
}
impl Chat {
    pub fn active(&self) -> bool {
        self.worker.is_some()
    }
    pub fn stopping(&self) -> bool {
        self.worker
            .as_ref()
            .is_some_and(|w| w.stop.load(Ordering::Acquire))
    }
    pub fn stop(&mut self) {
        if let Some(w) = &self.worker {
            w.stop.store(true, Ordering::Release);
        }
        if let Some(id) = self.waiting {
            if !self.partial.is_empty() {
                self.incomplete.insert(id);
            }
        }
        self.partial.clear();
        self.submitted.clear();
        self.ready = false;
        self.waiting = None;
        self.since = None;
        self.error = None;
        self.metrics = None;
    }
    pub fn load(&mut self, path: PathBuf, ctx: egui::Context) {
        if self.active() {
            return;
        }
        self.name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.error = None;
        self.since = Some(Instant::now());
        let (send, rx) = mpsc::channel::<(usize, String)>();
        let (tx, events) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let halt = stop.clone();
        let thread = std::thread::spawn(move || {
            let notify = |event| {
                let _ = tx.send(event);
                ctx.request_repaint();
            };
            let (mut server, client) = match launch(&path, &halt) {
                Ok(v) => v,
                Err(e) => {
                    notify(Event::Failed(e));
                    return;
                }
            };
            notify(Event::Ready);
            while !halt.load(Ordering::Acquire) {
                if !matches!(server.0.try_wait(), Ok(None)) {
                    notify(Event::Failed(Error::Unavailable));
                    return;
                }
                match rx.recv_timeout(Duration::from_millis(150)) {
                    Ok((id, text)) => {
                        let started = Instant::now();
                        match client.stream_chat_turn(&text, &halt, |part| {
                            notify(Event::Delta(part.to_owned()))
                        }) {
                            Ok(n) => {
                                notify(Event::Reply(id, text, n, started.elapsed().as_secs_f64()))
                            }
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
    pub fn send(&mut self, id: usize, text: &str) {
        if !self.ready || self.waiting.is_some() || text.trim().is_empty() {
            return;
        }
        if let Some(worker) = &self.worker {
            if worker.send.send((id, text.to_owned())).is_ok() {
                self.submitted = text.to_owned();
                self.partial.clear();
                self.waiting = Some(id);
                self.since = Some(Instant::now());
                self.error = None;
                self.metrics = None;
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
        if let Some(id) = self.waiting.filter(|_| !delta.is_empty()) {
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
                    role: 2,
                    blocks: Vec::new(),
                });
                self.incomplete.remove(&id);
            }
            self.partial.push_str(&delta);
            if let Some(last) = cards.last_mut() {
                last.blocks = blocks(&self.partial);
            }
        }
        let Some(event) = event else { return };
        self.since = None;
        match event {
            Event::Delta(_) => unreachable!(),
            Event::Ready => self.ready = true,
            Event::Failed(e) => {
                if let Some(id) = self.waiting {
                    if !self.partial.is_empty() {
                        self.incomplete.insert(id);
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
            Event::Reply(id, text, n, seconds) => {
                if let Some(draft) = drafts.get_mut(id) {
                    if draft == &text {
                        draft.clear();
                    }
                }
                self.metrics = Some((n, seconds));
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
#[test]
fn live_chat_preserves_code() {
    let parts = blocks("Hi\n\x60\x60\x60rs\n  let n=42;\n\x60\x60\x60\nEnd");
    assert_eq!(parts.len(), 3);
    assert!(parts[1].code);
    assert_eq!(parts[1].language, "rs");
    assert_eq!(parts[1].body, "  let n=42;\n");
}
