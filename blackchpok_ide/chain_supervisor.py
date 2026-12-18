"""IDE-owned independent chain process, with bounded restart and safe attach.

The child alone owns the chain directory. Existing listeners are never
killed or replaced. Health is diagnostic only; wallet operations require
a separate authenticated transaction protocol.
"""
from pathlib import Path
import os
import json
import re
import subprocess
import sys
import threading
import time
from .chain_client import read_chain_health,DEFAULT_PORT

def command(mode,port):
    if mode not in ("serve","review") or type(port) is not int or not 1<=port<=65535:
        raise ValueError("Invalid chain launch configuration")
    tail=["--chain-service",mode,"--port",str(port),"--authenticated"]
    if getattr(sys,"frozen",False):
        return [sys.executable,*tail]
    entry=Path(__file__).resolve().parent.parent/"main.py"
    return [sys.executable,"-I",str(entry),*tail]

def wait_parent_pipe():
    """Read only the inherited anonymous parent pipe, including windowed EXEs.

    A missing/non-pipe handle is a closed lease, not permission to run a
    detached process. No child credentials are read from this pipe.
    """
    if os.name=="nt":
        import ctypes
        from ctypes import wintypes
        api=ctypes.WinDLL("kernel32.dll",use_last_error=True,winmode=0x800)
        api.GetStdHandle.argtypes=[wintypes.DWORD]
        api.GetStdHandle.restype=wintypes.HANDLE
        api.GetFileType.argtypes=[wintypes.HANDLE]
        api.GetFileType.restype=wintypes.DWORD
        handle=api.GetStdHandle(-10 & 0xffffffff)
        if not handle or handle==ctypes.c_void_p(-1).value or api.GetFileType(handle)!=3:
            return
        api.ReadFile.argtypes=[wintypes.HANDLE,ctypes.c_void_p,wintypes.DWORD,
                              ctypes.POINTER(wintypes.DWORD),ctypes.c_void_p]
        api.ReadFile.restype=wintypes.BOOL
        byte=ctypes.create_string_buffer(1)
        count=wintypes.DWORD()
        api.ReadFile(handle,byte,1,ctypes.byref(count),None)
    else:
        import stat
        if stat.S_ISFIFO(os.fstat(0).st_mode):
            os.read(0,1)


def status_presentation(report):
    """One truthful projection for both badge and monitor; no invented peers."""
    state = report.get("status", "UNAVAILABLE")
    mode = report.get("mode")
    audit = report.get("audit") or {}
    if state == "RUNNING":
        if report.get("authenticated") is not True:
            return "listening", "Локально · не підтверджено / Local · unverified"
        if mode == "HISTORICAL_REVIEW_ONLY":
            return "listening", "Перегляд історії / Historical review"
        if mode == "LOCAL_RELAY" and audit.get("status") == "PASS":
            return "connected", f"Локальний вузол / Local relay · #{max(0, audit.get('block_count', 0)-1)}"
        return "listening", "Аудит заблоковано / Audit blocked"
    if state in ("STARTING", "STARTING_OR_UNAVAILABLE"):
        return "listening", "Запуск / Starting"
    return "offline", "Недоступно / Unavailable"


class ChainSupervisor:
    def __init__(self,*,port=DEFAULT_PORT):
        command("serve",port)
        self.port=port
        self._stop=threading.Event()
        self._lock=threading.Lock()
        self._thread=None
        self._child=None
        self._status={"status":"STARTING","authenticated":False}
        self._attempts=0
        self._updated_at=time.monotonic()
        self._startup_code = ""
        self._child_started = 0.0
        self._diag_thread = None

    def snapshot(self):
        with self._lock:
            result=dict(self._status)
            financial=result.pop("financial",None)
            if self._startup_code:
                result["startup_code"] = self._startup_code
            if isinstance(result.get("audit"), dict):
                result["audit"] = dict(result["audit"])
            if result.get("status") == "RUNNING" and (
                    self._stop.is_set() or time.monotonic() - self._updated_at > 20
                    or (result.get("owned") is True and
                        (self._child is None or self._child.poll() is not None))):
                result.update(status="HEALTH_STALE", authenticated=False)
                result.pop("audit", None)
            if (result.get("authenticated") is True and result.get("owned") is True
                    and result.get("status")=="RUNNING" and not self._stop.is_set()
                    and self._child is not None and self._child.poll() is None
                    and time.monotonic()-self._updated_at<=20
                    and type(financial) is dict):
                result["financial"]=dict(financial)
            return result

    def _set(self,value):
        with self._lock:
            self._status=dict(value)
            self._updated_at=time.monotonic()

    def start(self):
        with self._lock:
            if self._thread is not None or self._stop.is_set():
                return
            self._thread=threading.Thread(target=self._run,name="chain-supervisor",daemon=True)
            self._thread.start()

    def _read_startup_codes(self, child):
        # Drain stdout, retaining only fixed-format failure codes. Never log
        # arbitrary output, filenames, wallet addresses or credentials.
        stream = child.stdout
        if stream is None:
            return
        try:
            while True:
                line = stream.readline(2048)
                if not line:
                    break
                if len(line) >= 2048 or not line.endswith(b"\n"):
                    continue
                try:
                    item = json.loads(line)
                    code = item.get("code") if type(item) is dict else None
                    if (item.get("status") in ("START_BLOCKED", "STOPPED", "ACCOUNT_UI_UNAVAILABLE")
                            and type(code) is str and re.fullmatch(r"[A-Z][A-Z0-9_]{0,79}", code)):
                        with self._lock:
                            if self._child is child:
                                self._startup_code = code
                except (ValueError, AttributeError, TypeError, RecursionError):
                    continue
        except (OSError, ValueError):
            pass
        finally:
            stream.close()

    def _spawn(self,mode):
        flags=getattr(subprocess,"CREATE_NO_WINDOW",0) if os.name=="nt" else 0
        child=subprocess.Popen(command(mode,self.port),stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,close_fds=True,
            cwd=str(Path(sys.executable).resolve().parent),creationflags=flags)
        with self._lock:
            self._child=child
            self._child_started=time.monotonic()
        self._diag_thread = threading.Thread(target=self._read_startup_codes,args=(child,),
                                             daemon=True,name="chain-startup-diagnostics")
        self._diag_thread.start()
        return child

    def _run(self):
        mode="serve"
        owned_ready=False
        try:
            while not self._stop.is_set():
                health=read_chain_health(self.port,timeout=2.0)
                child=self._child
                if health.get("status")=="RUNNING":
                    # Verify native control separately; do not treat a foreign
                    # health response as authorization to use its wallet.
                    from .chain_control import secure_status
                    verified=secure_status(self.port)
                    status=verified if verified.get("authenticated") is True else health
                    owned=child is not None and child.poll() is None
                    if owned and verified.get("authenticated") is True:
                        owned_ready=True
                    self._set(dict(status,owned=owned))
                    if self._stop.wait(10):
                        break
                    continue
                if child is not None and child.poll() is None:
                    status = ("HEALTH_UNAVAILABLE" if time.monotonic() - self._child_started >= 30
                              else "STARTING_OR_UNAVAILABLE")
                    self._set({"status":status,"authenticated":False,"owned":True,
                               "code":"HEALTH_UNAVAILABLE_OR_INVALID"})
                    self._stop.wait(2)
                    continue
                if child is not None:
                    if self._diag_thread is not None:
                        self._diag_thread.join(timeout=0.2)
                    if child.stdin is not None:
                        child.stdin.close()
                    with self._lock:
                        self._child=None
                    # A failed audited live start may only fall back to read-only
                    # historical review. Do not retry financial actions.
                    if child.returncode==2 or (child.returncode!=0 and not owned_ready):
                        mode="review"
                    # An unexpected exit after a healthy owned session may
                    # restart the audited service within the same bounded budget.
                    owned_ready=False
                if self._attempts>=3:
                    self._set({"status":"START_BLOCKED","authenticated":False})
                    self._stop.wait(15)
                    continue
                if self._attempts and self._stop.wait(min(30,5*self._attempts)):
                    break
                self._attempts+=1
                try:
                    self._spawn(mode)
                except OSError:
                    self._set({"status":"START_BLOCKED","authenticated":False,
                               "code":"CHILD_LAUNCH_FAILED"})
                self._stop.wait(1)
        finally:
            self._shutdown_owned()

    def _shutdown_owned(self):
        with self._lock:
            child=self._child
            self._child=None
        if child is None:
            return
        if child.stdin is not None:
            try:
                child.stdin.close()  # EOF requests graceful drain, also on parent crash.
            except OSError:
                pass
        try:
            child.wait(timeout=8)
        except subprocess.TimeoutExpired:
            # Do not force-kill a potentially committing ledger. Parent pipe
            # stays closed; child will finish draining when possible.
            self._set({"status":"DRAINING","authenticated":False})

    def close(self):
        self._stop.set()
        # Worker owns process creation/cleanup. Close the pipe immediately
        # if already published, so a slow health probe cannot delay shutdown.
        with self._lock:
            child=self._child
        if child is not None and child.stdin is not None:
            try:
                child.stdin.close()
            except OSError:
                pass
        thread=self._thread
        if thread is not None:
            thread.join(timeout=1)
