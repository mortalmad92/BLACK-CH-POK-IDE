# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: SEC-01 IDE-06 replace automatic execution with syntax-only notification and native per-revision approval; capability URL, origin checks, argv launch and bounded output.
# Pass 39: generation-bound browser commands and capability revocation on context changes.
# Pass 40: fence in-flight source notifications and repeat launch-input audits after approval.
# Pass 41: mandatory live permission callback, irreversible shutdown, fail-closed process cleanup.
# Remaining: Full native UI and compiler/GUI acceptance, child-process containment, dependency and workspace transition audit. Batch and unavailable native interpreters require managed terminal.
from __future__ import annotations
import hashlib
import json
import os
import secrets
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Optional
from urllib.parse import urlsplit

from . import guardian_launch, skill_security
from .skills import is_skill_path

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
<button onclick="triggerRun(true)"> GUI-вікно</button><button id="autoBtn" onclick="toggleAuto()">Автоперевірка: ON</button><button onclick="stopRun()">Стоп / Stop</button></div></div>
<div class="grid"><div class="panel"><div class="phead"><span>ВИВІД ПРОГРАМИ (STDOUT / STDERR)</span><span id="rc"></span></div>
<pre id="out" class="out-ok">Готово до запуску...</pre></div>
<div class="panel"><div class="phead"><span>ЖИВИЙ КОД У РЕАЛЬНОМУ ЧАСІ</span><span id="lines">0 рядків</span></div>
<pre id="code"></pre></div></div><script>
let lastRev=-1,lastGeneration=-1;function esc(s){return String(s||'').replace(/[&<>]/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;'}[c]))}
async function poll(){try{const r=await fetch('api/state');const d=await r.json();if(d.rev!==lastRev){lastRev=d.rev;lastGeneration=d.generation;
document.getElementById('lang').textContent=d.lang||'Code';document.getElementById('file').textContent=d.rel_path||'Немає файлу';
document.getElementById('meta').textContent=d.status||'';document.getElementById('rc').textContent=d.rc_text||'';
const outEl=document.getElementById('out');outEl.className=d.ok?'out-ok':'out-err';outEl.textContent=d.output||'(порожній вивід)';
const arr=(d.code||'').split('\\n');document.getElementById('lines').textContent=arr.length+' рядків';
document.getElementById('code').innerHTML=arr.map((ln,i)=>'<span class="ln">'+String(i+1).padStart(3,' ')+'</span>'+esc(ln)).join('\\n');
document.getElementById('autoBtn').textContent='Автоперевірка: '+(d.auto_run?'ON':'OFF')}}catch(e){}}
async function triggerRun(g){await fetch('api/run?gui='+(g?'1':'0')+'&generation='+lastGeneration,{method:'POST'});setTimeout(poll,150)}
async function toggleAuto(){await fetch('api/toggle_auto?generation='+lastGeneration,{method:'POST'});setTimeout(poll,100)}
async function stopRun(){await fetch('api/stop?generation='+lastGeneration,{method:'POST'});setTimeout(poll,100)}
setInterval(poll,450);poll();</script></body></html>"""
MAX_SOURCE_BYTES=skill_security.MAX_SKILL_BYTES
MAX_OUTPUT_BYTES=64*1024
RUN_TIMEOUT=15.0


class PolyglotLiveServer:
    """Read-only live source preview; a run needs a native one-use decision.

    Source scans are not an OS sandbox. Explicitly approved programs still
    run as the local user. Process cleanup is best effort, not containment.
    """

    def __init__(self) -> None:
        self._lock=threading.RLock()
        self._run_lock=threading.Lock()
        self._cancel=threading.Event()
        self._httpd: Optional[ThreadingHTTPServer]=None
        self._port=0
        self._token=""
        self._workspace=None
        self._current_file=None
        self._raw=b""
        self._code=""
        self._authorize=None
        self._validate=None
        self._closed=False
        self._generation=0
        self._rev=1
        self._auto_run=True  # compatibility: automatic syntax check ONLY
        self._status="Перегляд коду / Read-only preview"
        self._output="Виконання потребує окремої згоди / Execution requires approval."
        self._rc_text=""
        self._ok=True
        self._process=None
        self._uncertain=False

    @property
    def url(self) -> str:
        return f"http://127.0.0.1:{self._port}/{self._token}/" if self._port else ""

    @property
    def running(self) -> bool:
        return self._httpd is not None and self._port>0

    def ensure_started(self) -> str:
        with self._lock:
            if self._closed:
                return ""
            if self.running:
                return self.url
            owner=self
            token=secrets.token_urlsafe(32)

            class Handler(BaseHTTPRequestHandler):
                def setup(self):
                    self.request.settimeout(3)
                    super().setup()

                def log_message(self,fmt,*args):
                    pass  # never log the capability URL

                def _valid_host(self):
                    return self.headers.get_all("Host",[])==[f"127.0.0.1:{owner._port}"]

                def _send(self,status,body=b"",kind="text/plain"):
                    self.send_response(status)
                    self.send_header("Content-Type",kind)
                    self.send_header("Cache-Control","no-store")
                    self.send_header("Referrer-Policy","no-referrer")
                    self.send_header("X-Content-Type-Options","nosniff")
                    self.send_header("Content-Security-Policy",
                        "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; base-uri 'none'; form-action 'none'")
                    self.send_header("Content-Length",str(len(body)))
                    self.end_headers()
                    if body:
                        self.wfile.write(body)

                def do_GET(self):
                    with owner._lock:
                        prefix="/"+owner._token+"/"
                        if not self._valid_host() or not owner._token or not self.path.startswith(prefix):
                            response=(403,)
                        elif self.path==prefix+"api/state":
                            payload=json.dumps(owner.snapshot(),ensure_ascii=False).encode("utf-8")
                            response=(200,payload,"application/json; charset=utf-8")
                        elif self.path==prefix:
                            response=(200,_HTML_PAGE.encode("utf-8"),"text/html; charset=utf-8")
                        else:
                            response=(404,)
                    self._send(*response)

                def do_POST(self):
                    with owner._lock:
                        origin=f"http://127.0.0.1:{owner._port}"
                        prefix="/"+owner._token+"/"
                        lengths=self.headers.get_all("Content-Length",[])
                        if (not self._valid_host() or not owner._token
                                or not self.path.startswith(prefix)
                                or self.headers.get_all("Origin",[])!=[origin]
                                or self.headers.get_all("Transfer-Encoding",[])
                                or lengths not in ([],["0"])):
                            status=403
                        else:
                            try:
                                path=urlsplit(self.path)
                            except ValueError:
                                status=400
                            else:
                                generation=f"generation={owner._generation}"
                                if path.path==prefix+"api/run":
                                    if path.query not in ("gui=0&"+generation,"gui=1&"+generation):
                                        status=409
                                    else:
                                        accepted=owner.execute_current(allow_gui=path.query.startswith("gui=1&"))
                                        status=204 if accepted else 409
                                elif path.path in (prefix+"api/toggle_auto",prefix+"api/stop"):
                                    if path.query!=generation:
                                        status=409
                                    else:
                                        if path.path.endswith("toggle_auto"):
                                            owner._auto_run=not owner._auto_run
                                            owner._rev+=1
                                        else:
                                            owner._cancel.set()
                                        status=204
                                else:
                                    status=404
                    self._send(status)

            server=ThreadingHTTPServer(("127.0.0.1",0),Handler)
            self._httpd=server
            self._port=server.server_address[1]
            self._token=token
            try:
                threading.Thread(target=server.serve_forever,daemon=True).start()
            except BaseException:
                self._httpd=None
                self._port=0
                self._token=""
                server.server_close()
                raise
            return self.url

    @staticmethod
    def _source(workspace,file_path):
        lexical_root=Path(os.path.abspath(workspace))
        root=lexical_root.resolve(strict=True)
        target=Path(file_path)
        if not target.is_absolute():
            target=lexical_root/target
        # Keep the trusted root's original spelling until containment is
        # checked (Windows short names and POSIX trusted root aliases).
        target=skill_security.checked_skill_path(target,lexical_root)
        if target.suffix.lower() not in CODE_EXTS or is_skill_path(root,target):
            raise PermissionError("Preview source refused")
        raw=skill_security.read_bounded_bytes(target,root,limit=MAX_SOURCE_BYTES)
        code=raw.decode("utf-8-sig")
        if "\x00" in code:
            raise ValueError("Binary source")
        return root,target,raw,code

    def snapshot(self) -> dict:
        with self._lock:
            f,ws=self._current_file,self._workspace
            return {"rev":self._rev,"generation":self._generation,"lang":CODE_EXTS.get(f.suffix.lower(),"Code") if f else "Live Runner",
                    "rel_path":str(f.relative_to(ws)) if f and ws else "",
                    "status":self._status,"output":self._output,"rc_text":self._rc_text,
                    "ok":self._ok,"auto_run":self._auto_run,"code":self._code[:40000]}

    def notify_file_changed(self,workspace:Path,file_path:Path,*,authorize=None,validate=None) -> str:
        with self._lock:
            if self._closed:
                return ""
            initial_generation=self._generation
        try:
            root,target,raw,code=self._source(workspace,file_path)
        except (OSError,ValueError,RuntimeError):
            with self._lock:
                if initial_generation==self._generation:
                    self.clear_selection()
            return ""
        with self._lock:
            if self._closed or initial_generation!=self._generation:
                return ""
            url=self.ensure_started()
            if not url:
                return ""
            self._cancel.set()
            self._generation+=1
            self._workspace,self._current_file=root,target
            self._raw,self._code=raw,code
            self._authorize=authorize
            self._validate=validate
            self._status="Перегляд коду / Read-only preview"
            self._output="Натисніть «Запустити» для одноразового дозволу / Run requires approval."
            self._rc_text=""
            self._ok=True
            # This is parsing only. Never execute project code on notification.
            if self._auto_run:
                try:
                    if target.suffix.lower()==".py":
                        compile(raw,str(target),"exec",dont_inherit=True)
                        self._status="Синтаксис Python перевірено / Syntax checked"
                    elif target.suffix.lower()==".json":
                        json.loads(code)
                        self._status="Синтаксис JSON перевірено / Syntax checked"
                except (SyntaxError,ValueError,RecursionError,OverflowError):
                    self._ok=False
                    self._status="Помилка синтаксису / Syntax error"
            self._rev+=1
        return url

    def clear_selection(self):
        with self._lock:
            self._cancel.set()
            self._generation+=1
            if self._token:
                self._token=secrets.token_urlsafe(32)
            self._workspace=self._current_file=self._authorize=self._validate=None
            self._raw=b""
            self._code=""
            self._status="Перегляд недоступний / Preview unavailable"
            self._output=""
            self._rc_text=""
            self._ok=False
            self._rev+=1

    def _report(self,generation,ok,status,output="",rc=""):
        with self._lock:
            if generation==self._generation:
                self._ok,self._status,self._output,self._rc_text=ok,status,output,rc
                self._rev+=1

    def execute_current(self,*,allow_gui=False) -> bool:
        """Request approval from the host; no browser-only authority."""
        if type(allow_gui) is not bool or not self._run_lock.acquire(blocking=False):
            return False
        try:
            with self._lock:
                if (not self._current_file or not callable(self._authorize)
                        or not callable(self._validate) or self._closed
                        or self._uncertain or not self.running):
                    self._run_lock.release()
                    return False
                args=(self._generation,self._workspace,self._current_file,
                      self._raw,self._authorize,allow_gui,self._validate)
                self._cancel.clear()
            threading.Thread(target=self._execute,args=args,daemon=True).start()
            return True
        except BaseException:
            self._run_lock.release()
            raise

    def _current(self,generation,root,target,raw):
        with self._lock:
            if (self._cancel.is_set() or generation!=self._generation
                    or root!=self._workspace or target!=self._current_file):
                raise PermissionError("Run selection expired")
        if self._source(root,target)[2]!=raw:
            raise PermissionError("Source changed; request new approval")
        with self._lock:
            if self._cancel.is_set() or generation!=self._generation:
                raise PermissionError("Run selection expired during source verification")

    @staticmethod
    def _executable(name,root):
        found=name if Path(name).is_absolute() else shutil.which(name)
        if not found:
            raise OSError("Required interpreter unavailable")
        executable=Path(found).resolve(strict=True)
        if (not executable.is_file() or executable.is_relative_to(root)
                or (os.name=="nt" and executable.suffix.lower()!=".exe")):
            raise PermissionError("Interpreter outside trusted installation required")
        return str(executable)

    @staticmethod
    def _interpreter_revision(tool):
        info=Path(tool).stat()
        return (info.st_dev,info.st_ino,info.st_size,info.st_mtime_ns,info.st_ctime_ns)

    @staticmethod
    def _audit_dependencies(root,target,ext):
        if ext not in (".js",".mjs",".ts"):
            return
        # The audit is repeated after native approval; a mutable dependency
        # tree is not covered by the displayed source digest.
        for folder in (target.parent,*target.parent.parents):
            if not folder.is_relative_to(root):
                break
            if any(os.path.lexists(folder/name) for name in
                   ("package.json","package-lock.json","node_modules",".npmrc","npm-shrinkwrap.json")):
                findings=guardian_launch.npm_execution_findings(folder)
                if findings:
                    guardian_launch.record_block("polyglot-npm",findings)
                    raise PermissionError("Guardian refused dependencies")

    @staticmethod
    def _permission_current(validate,root):
        try:
            return callable(validate) and validate(root) is True
        except Exception:
            return False

    def _run_process(self,argv,cwd,env,*,gui=False,permitted):
        from .agent_tools import _kill_process_tree
        options={"creationflags":getattr(subprocess,"CREATE_NEW_PROCESS_GROUP",0)} if os.name=="nt" else {"start_new_session":True}
        with self._lock:
            if self._closed or self._cancel.is_set() or not permitted():
                raise PermissionError("Run canceled or permission revoked")
            process=subprocess.Popen(argv,cwd=str(cwd),env=env,shell=False,
                stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL if gui else subprocess.PIPE,
                stderr=subprocess.STDOUT,**options)
            self._process=process
        chunks=bytearray()
        overflow=threading.Event()
        failed=threading.Event()

        def drain():
            try:
                while True:
                    data=process.stdout.read1(4096)
                    if not data:
                        return
                    if len(chunks)+len(data)>MAX_OUTPUT_BYTES:
                        overflow.set()
                        return
                    chunks.extend(data)
            except OSError:
                failed.set()

        reader=None
        try:
            if not gui:
                reader=threading.Thread(target=drain,daemon=True)
                reader.start()
            deadline=time.monotonic()+RUN_TIMEOUT
            reason=""
            while process.poll() is None:
                if self._cancel.is_set() or not permitted() or overflow.is_set() or failed.is_set() or (not gui and time.monotonic()>=deadline):
                    reason="Stopped: cancellation, output or time limit"
                    _kill_process_tree(process.pid)
                    try:
                        process.wait(timeout=2)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait(timeout=2)
                    break
                time.sleep(0.05)
            if reader is not None:
                reader.join(timeout=0.5)
                if reader.is_alive():
                    with self._lock:
                        self._uncertain=True
                    raise RuntimeError("Output teardown uncertain; restart required")
            output=chunks.decode("utf-8",errors="replace")
            if overflow.is_set() or failed.is_set():
                reason="Stopped: output limit or read failure"
            if reason or self._cancel.is_set() or not permitted():
                return False,output,reason or "Canceled"
            return process.returncode==0,output,f"exit={process.returncode}"
        finally:
            try:
                if process.poll() is None:
                    _kill_process_tree(process.pid)
                    try:
                        process.wait(timeout=2)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait(timeout=2)
            except (OSError,subprocess.SubprocessError):
                with self._lock:
                    self._uncertain=True
            finally:
                with self._lock:
                    if process.poll() is None or (reader is not None and reader.is_alive()):
                        self._uncertain=True
                    elif self._process is process:
                        self._process=None
                if process.stdout is not None and (reader is None or not reader.is_alive()):
                    process.stdout.close()

    def _execute(self,generation,root,target,raw,authorize,allow_gui,validate):
        def permitted():
            return self._permission_current(validate,root)

        try:
            self._current(generation,root,target,raw)
            if not permitted():
                raise PermissionError("Run permission revoked")
            source=raw.decode("utf-8-sig")
            findings=guardian_launch.text_findings(source)
            if findings:
                guardian_launch.record_block("polyglot-source",findings)
                # Only fixed Guardian rule identifiers, not source text.
                raise PermissionError("Guardian refused source: "+",".join(findings))
            ext=target.suffix.lower()
            if ext in (".bat",".json"):
                raise ValueError("This format has no guarded direct runner; use managed terminal")
            # No npx downloads, shell interpolation or execution-policy bypass.
            names={".py":sys.executable,".js":"node",".mjs":"node",".ts":"ts-node",
                   ".cpp":"g++",".cc":"g++",".c":"gcc",".rs":"rustc",
                   ".go":"go",".php":"php",".ps1":"powershell" if os.name=="nt" else "pwsh",
                   ".sh":"sh"}
            tool=self._executable(names[ext],root)
            tool_revision=self._interpreter_revision(tool)
            env=os.environ.copy()
            from .guardian_npm import environment_findings
            if environment_findings(env):
                raise PermissionError("Inherited execution overrides refused")
            env.update(PYTHONUTF8="1",GOPROXY="off",GOSUMDB="off",GOTOOLCHAIN="local")
            self._audit_dependencies(root,target,ext)
            digest=hashlib.sha256(raw).hexdigest()
            if not permitted():
                raise PermissionError("Run permission revoked")
            self._report(generation,True,"Потрібна згода / Approval required")
            if authorize(root,target,digest,source,allow_gui) is not True:
                raise PermissionError("Run not approved")
            self._current(generation,root,target,raw)
            self._audit_dependencies(root,target,ext)
            if (self._executable(names[ext],root)!=tool
                    or self._interpreter_revision(tool)!=tool_revision):
                raise PermissionError("Interpreter changed; request new approval")
            self._current(generation,root,target,raw)
            if not permitted():
                raise PermissionError("Run permission revoked")
            self._report(generation,True,"Виконується / Running")
            with tempfile.TemporaryDirectory(prefix="chpok-preview-") as folder:
                artifact=str(Path(folder)/("preview.exe" if os.name=="nt" else "preview"))
                if ext in (".cpp",".cc",".c",".rs"):
                    argv=[tool,str(target),"-o",artifact]
                    if ext in (".cpp",".cc"):
                        argv.insert(1,"-std=c++17")
                    ok,output,rc=self._run_process(argv,target.parent,env,permitted=permitted)
                    if not ok:
                        self._report(generation,False,"Компіляцію не підтверджено / Compile failed",output,rc)
                        return
                    self._current(generation,root,target,raw)
                    argv=[artifact]
                elif ext==".py":
                    argv=[tool,"-E",str(target)]
                elif ext==".go":
                    argv=[tool,"run",str(target)]
                elif ext==".ps1":
                    argv=[tool,"-NoProfile","-NonInteractive","-File",str(target)]
                else:
                    argv=[tool,str(target)]
                ok,output,rc=self._run_process(argv,target.parent,env,gui=allow_gui,permitted=permitted)
            self._report(generation,ok,"Готово / Finished" if ok else "Зупинено / Not confirmed",
                         output or "(empty output)",rc)
        except (OSError,ValueError,RuntimeError,KeyError,TypeError,subprocess.SubprocessError) as exc:
            self._report(generation,False,"Відхилено / Refused",str(exc)[:500])
        finally:
            self._run_lock.release()

    def close(self):
        with self._lock:
            self._closed=True
            self.clear_selection()
            server=self._httpd
            self._httpd=None
            self._token=""
            self._port=0
        if server is not None:
            server.shutdown()
            server.server_close()


_POLYGLOT_SINGLETON: Optional[PolyglotLiveServer]=None
_SINGLETON_LOCK=threading.Lock()


def get_polyglot_live() -> PolyglotLiveServer:
    global _POLYGLOT_SINGLETON
    with _SINGLETON_LOCK:
        if _POLYGLOT_SINGLETON is None:
            _POLYGLOT_SINGLETON=PolyglotLiveServer()
        return _POLYGLOT_SINGLETON


def clear_polyglot_selection():
    """Revoke preview capability without starting a server on UI transitions."""
    with _SINGLETON_LOCK:
        if _POLYGLOT_SINGLETON is not None:
            _POLYGLOT_SINGLETON.clear_selection()


def close_polyglot_live():
    with _SINGLETON_LOCK:
        if _POLYGLOT_SINGLETON is not None:
            _POLYGLOT_SINGLETON.close()
