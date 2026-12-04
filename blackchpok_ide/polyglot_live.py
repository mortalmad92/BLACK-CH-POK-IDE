from __future__ import annotations
import json, os, socket, subprocess, sys, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Optional

CODE_EXTS = {
    ".py": "Python", ".js": "JavaScript", ".mjs": "JavaScript",
    ".ts": "TypeScript", ".cpp": "C++", ".cc": "C++", ".c": "C",
    ".rs": "Rust", ".go": "Go", ".php": "PHP",
    ".ps1": "PowerShell", ".bat": "Batch", ".sh": "Shell", ".json": "JSON",
}
GUI_HINTS = ("pygame", "tkinter", "customtkinter", "pyqt", "pyside", "pyglet", "arcade", "turtle")

_HTML_PAGE = """<!doctype html><html lang="uk"><head><meta charset="utf-8">
<title>BlackChpok Polyglot Live Runner</title><style>
:root{--bg:#0d1117;--card:#161b22;--bd:#30363d;--fg:#e6edf3;--dim:#8b949e;--acc:#38bdf8;--ok:#22c55e;--err:#f85149}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--fg);font-family:Consolas,'Segoe UI',monospace;font-size:13px}
.top{display:flex;align-items:center;justify-content:space-between;gap:8px;padding:10px 14px;background:var(--card);border-bottom:1px solid var(--bd);position:sticky;top:0;z-index:10}
.badge{display:inline-flex;align-items:center;gap:6px;padding:3px 9px;border-radius:999px;font-size:12px;font-weight:600;background:#1f2937;color:var(--acc)}
.dot{width:8px;height:8px;border-radius:50%;background:var(--ok);box-shadow:0 0 8px var(--ok);animation:pulse 1.2s infinite}
@keyframes pulse{0%,100%{opacity:1}50%{opacity:.35}}.btns{display:flex;gap:6px}
button{background:#21262d;color:var(--fg);border:1px solid var(--bd);border-radius:6px;padding:5px 10px;cursor:pointer;font-size:12px}
button:hover{border-color:var(--acc);color:#fff}button.primary{background:#0284c7;border-color:#0284c7;color:#fff}
.grid{display:grid;grid-template-columns:1fr;gap:10px;padding:12px}.panel{background:var(--card);border:1px solid var(--bd);border-radius:8px;overflow:hidden}
.phead{display:flex;justify-content:space-between;align-items:center;padding:7px 12px;border-bottom:1px solid var(--bd);color:var(--dim);font-size:12px;background:#12171e}
pre{margin:0;padding:10px 12px;overflow:auto;max-height:46vh;line-height:1.45;white-space:pre-wrap;word-break:break-word}
.out-ok{color:#a7f3d0}.out-err{color:#fca5a5}.ln{color:#484f58;user-select:none;margin-right:10px}
</style></head><body><div class="top">
<div style="display:flex;align-items:center;gap:10px;flex-wrap:wrap">
<span class="badge"><span class="dot"></span><span id="lang">Live Runner</span></span>
<strong id="file">Очікування файлу...</strong><span id="meta" style="color:var(--dim);font-size:12px"></span></div>
<div class="btns"><button class="primary" onclick="triggerRun(false)"> Запустити</button>
<button onclick="triggerRun(true)"> GUI-вікно</button><button id="autoBtn" onclick="toggleAuto()">Авто: ON</button></div></div>
<div class="grid"><div class="panel"><div class="phead"><span>ВИВІД ПРОГРАМИ (STDOUT / STDERR)</span><span id="rc"></span></div>
<pre id="out" class="out-ok">Готово до запуску...</pre></div>
<div class="panel"><div class="phead"><span>ЖИВИЙ КОД У РЕАЛЬНОМУ ЧАСІ</span><span id="lines">0 рядків</span></div>
<pre id="code"></pre></div></div><script>
let lastRev=-1;function esc(s){return String(s||'').replace(/[&<>]/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;'}[c]))}
async function poll(){try{const r=await fetch('/api/state');const d=await r.json();if(d.rev!==lastRev){lastRev=d.rev;
document.getElementById('lang').textContent=d.lang||'Code';document.getElementById('file').textContent=d.rel_path||'Немає файлу';
document.getElementById('meta').textContent=d.status||'';document.getElementById('rc').textContent=d.rc_text||'';
const outEl=document.getElementById('out');outEl.className=d.ok?'out-ok':'out-err';outEl.textContent=d.output||'(порожній вивід)';
const arr=(d.code||'').split('\\n');document.getElementById('lines').textContent=arr.length+' рядків';
document.getElementById('code').innerHTML=arr.map((ln,i)=>'<span class="ln">'+String(i+1).padStart(3,' ')+'</span>'+esc(ln)).join('\\n');
document.getElementById('autoBtn').textContent='Авто: '+(d.auto_run?'ON':'OFF')}}catch(e){}}
async function triggerRun(g){await fetch('/api/run?gui='+(g?'1':'0'),{method:'POST'});setTimeout(poll,150)}
async function toggleAuto(){await fetch('/api/toggle_auto',{method:'POST'});setTimeout(poll,100)}
setInterval(poll,450);poll();</script></body></html>"""
class PolyglotLiveServer:
    def __init__(self) -> None:
        self._lock = threading.Lock()
        self._httpd: Optional[ThreadingHTTPServer] = None
        self._port: int = 0
        self._workspace: Optional[Path] = None
        self._current_file: Optional[Path] = None
        self._rev: int = 1
        self._auto_run: bool = True
        self._status: str = "Очікування коду від агента"
        self._output: str = "Коли агент створить або змінить файл (.py, .js, .cpp, .rs, .go, .php), тут з'явиться живий код і результат запуску."
        self._rc_text: str = ""
        self._ok: bool = True
        self._gui_proc: Optional[subprocess.Popen] = None

    @property
    def url(self) -> str:
        return f"http://127.0.0.1:{self._port}" if self._port else ""

    @property
    def running(self) -> bool:
        return self._httpd is not None and self._port > 0

    def ensure_started(self) -> str:
        with self._lock:
            if self._httpd is not None and self._port > 0:
                return self.url
            sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
            sock.bind(("127.0.0.1", 0))
            self._port = sock.getsockname()[1]
            sock.close()
            owner = self

            class Handler(BaseHTTPRequestHandler):
                def log_message(self, fmt, *args): return
                def do_GET(self):
                    if self.path.startswith("/api/state"):
                        payload = json.dumps(owner.snapshot(), ensure_ascii=False).encode("utf-8")
                        self.send_response(200)
                        self.send_header("Content-Type", "application/json; charset=utf-8")
                        self.send_header("Cache-Control", "no-store")
                        self.send_header("Content-Length", str(len(payload)))
                        self.end_headers()
                        self.wfile.write(payload)
                        return
                    body = _HTML_PAGE.encode("utf-8")
                    self.send_response(200)
                    self.send_header("Content-Type", "text/html; charset=utf-8")
                    self.send_header("Cache-Control", "no-store")
                    self.send_header("Content-Length", str(len(body)))
                    self.end_headers()
                    self.wfile.write(body)

                def do_POST(self):
                    if self.path.startswith("/api/run"):
                        gui = "gui=1" in self.path
                        threading.Thread(target=owner.execute_current, kwargs={"allow_gui": gui}, daemon=True).start()
                        self.send_response(204); self.end_headers(); return
                    if self.path.startswith("/api/toggle_auto"):
                        with owner._lock:
                            owner._auto_run = not owner._auto_run; owner._rev += 1
                        self.send_response(204); self.end_headers(); return
                    self.send_response(404); self.end_headers()

            self._httpd = ThreadingHTTPServer(("127.0.0.1", self._port), Handler)
            threading.Thread(target=self._httpd.serve_forever, daemon=True).start()
            return self.url

    def snapshot(self) -> dict:
        with self._lock:
            f, ws = self._current_file, self._workspace
            code, rel, lang = "", "", "Live Runner"
            if f and f.exists():
                try: code = f.read_text("utf-8", errors="replace")[:40000]
                except Exception as exc: code = f"# Помилка читання: {exc}"
                lang = CODE_EXTS.get(f.suffix.lower(), f.suffix.lower() or "Text")
                try: rel = str(f.relative_to(ws)) if ws else f.name
                except Exception: rel = f.name
            return {"rev": self._rev, "lang": lang, "rel_path": rel, "status": self._status,
                    "output": self._output, "rc_text": self._rc_text, "ok": self._ok,
                    "auto_run": self._auto_run, "code": code}

    def notify_file_changed(self, workspace: Path, file_path: Path) -> str:
        url = self.ensure_started()
        with self._lock:
            self._workspace = Path(workspace).resolve()
            self._current_file = Path(file_path).resolve()
            self._status = f"Оновлено агентом о {time.strftime('%H:%M:%S')}"
            self._rev += 1
            do_run = self._auto_run
        if do_run and self._current_file.suffix.lower() != ".json":
            threading.Thread(target=self.execute_current, kwargs={"allow_gui": False}, daemon=True).start()
        return url

    def execute_current(self, *, allow_gui: bool = False) -> None:
        with self._lock:
            f = self._current_file
        if not f or not f.exists(): return
        ext, cwd = f.suffix.lower(), f.parent
        try: code_txt = f.read_text("utf-8", errors="replace")
        except Exception as exc:
            with self._lock: self._ok, self._output, self._rev = False, str(exc), self._rev + 1
            return
        is_gui = ext == ".py" and any(h in code_txt.lower() for h in GUI_HINTS)
        env = os.environ.copy(); env["PYTHONUTF8"] = "1"
        if is_gui and not allow_gui:
            env["SDL_VIDEODRIVER"] = "dummy"; env["SDL_AUDIODRIVER"] = "dummy"
        cmd: Optional[str] = None
        if ext == ".py":
            if is_gui and allow_gui:
                if self._gui_proc and self._gui_proc.poll() is None:
                    try: self._gui_proc.terminate()
                    except Exception: pass
                self._gui_proc = subprocess.Popen([sys.executable, f.name], cwd=str(cwd), env=env)
                with self._lock:
                    self._ok, self._rc_text, self._rev = True, "GUI запущено", self._rev + 1
                    self._output = f"Відкрито окреме GUI-вікно для {f.name}."
                return
            cmd = f'"{sys.executable}" -m py_compile "{f.name}"' if (is_gui and not allow_gui) else f'"{sys.executable}" "{f.name}"'
        elif ext in (".js", ".mjs"): cmd = f'node "{f.name}"'
        elif ext == ".ts": cmd = f'npx ts-node "{f.name}"'
        elif ext in (".cpp", ".cc"): cmd = f'g++ -std=c++17 "{f.name}" -o "{f.stem}.exe" && "{cwd / (f.stem + ".exe")}"'
        elif ext == ".c": cmd = f'gcc "{f.name}" -o "{f.stem}.exe" && "{cwd / (f.stem + ".exe")}"'
        elif ext == ".rs": cmd = f'rustc "{f.name}" -o "{f.stem}.exe" && "{cwd / (f.stem + ".exe")}"'
        elif ext == ".go": cmd = f'go run "{f.name}"'
        elif ext == ".php": cmd = f'php "{f.name}"'
        elif ext == ".ps1": cmd = f'powershell -ExecutionPolicy Bypass -File "{f.name}"'
        elif ext == ".bat": cmd = f'cmd /c "{f.name}"'
        if not cmd: return
        with self._lock: self._status, self._rev = "Виконується...", self._rev + 1
        t0 = time.monotonic()
        try:
            proc = subprocess.run(cmd, shell=True, cwd=str(cwd), capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=15, env=env)
            dt = time.monotonic() - t0
            out = ((proc.stdout or "") + (("\n" + proc.stderr) if proc.stderr else "")).strip()
            if is_gui and proc.returncode == 0 and not out:
                out = f"Синтаксис і модулі {f.name} перевірено без помилок! Натисніть 'GUI-вікно', щоб відкрити гру/вікно."
            with self._lock:
                self._ok, self._rc_text = proc.returncode == 0, f"exit={proc.returncode}  {dt:.2f}с"
                self._status = f"Готово о {time.strftime('%H:%M:%S')}"
                self._output = out or f"(програма завершилась без виводу, exit={proc.returncode})"
                self._rev += 1
        except subprocess.TimeoutExpired:
            with self._lock:
                self._ok, self._rc_text, self._rev = True, "running (>15с)", self._rev + 1
                self._status = "Програма працює у фоні"
                self._output = "Програма не завершилась за 15с (ймовірно, сервер або ігровий цикл)."
        except Exception as exc:
            with self._lock: self._ok, self._rc_text, self._output, self._rev = False, "error", str(exc), self._rev + 1

_POLYGLOT_SINGLETON: Optional[PolyglotLiveServer] = None
def get_polyglot_live() -> PolyglotLiveServer:
    global _POLYGLOT_SINGLETON
    if _POLYGLOT_SINGLETON is None: _POLYGLOT_SINGLETON = PolyglotLiveServer()
    return _POLYGLOT_SINGLETON
