# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-05/18 serialize sandbox ownership and check cancellation before returning output.
"""Controlled Linux-container testnet runner for a trusted local provider.

No automatic Docker installation, daemon startup, arbitrary commands, mounts,
GPU access or network access. This is isolation for the provider, NOT TEE
confidentiality. A trusted local operator must approve the daemon, immutable
image and harness and test its actual isolation before enabling sharing.
"""
from __future__ import annotations

import json
import os
import re
import subprocess
from dataclasses import asdict, dataclass
from pathlib import Path
from threading import Event, Thread, Lock
from time import monotonic
from uuid import uuid4

from .codemesh_protocol import commitment, integer

MAX_INPUT = 8*1024*1024
MAX_OUTPUT = 262144
_IMAGE = re.compile(r"sha256:[0-9a-f]{64}\Z")
_ENTRY = re.compile(r"/[A-Za-z0-9_./-]{1,240}\Z")


class SandboxPreflightDenied(RuntimeError):
    """Fixed safe diagnostic, never raw CLI output or environment contents."""

    CODES = frozenset({"engine-query", "engine-response", "linux-required",
                       "memory-limit", "swap-limit", "cpu-quota", "pids-limit",
                       "seccomp-required", "image-query", "image-response",
                       "image-identity", "image-volumes"})

    def __init__(self, code):
        self.code = code if code in self.CODES else "engine-response"
        super().__init__(self.code)


class BackendReleaseUncertain(RuntimeError):
    """Do not release the owner-first slot until actual stop is confirmed."""


@dataclass(frozen=True)
class SandboxProfile:
    image: str
    entrypoint: str
    memory_mib: int = 256
    cpu_millicores: int = 500
    pids: int = 32
    scratch_mib: int = 16
    timeout_seconds: int = 20
    output_bytes: int = 65536

    def __post_init__(self):
        if type(self.image) is not str or not _IMAGE.fullmatch(self.image):
            raise ValueError("Explicit immutable local image ID required")
        if (type(self.entrypoint) is not str or not _ENTRY.fullmatch(self.entrypoint)
                or any(p in ("",".","..") for p in self.entrypoint[1:].split("/"))):
            raise ValueError("Expected fixed absolute harness entrypoint")
        integer(self.memory_mib,64,4096)
        integer(self.cpu_millicores,100,2000)
        integer(self.pids,8,128)
        integer(self.scratch_mib,4,128)
        integer(self.timeout_seconds,1,120)
        integer(self.output_bytes,1,MAX_OUTPUT)

    @property
    def digest(self):
        return commitment("container-profile-v1",asdict(self))


@dataclass(frozen=True)
class SandboxResult:
    status: str
    body: bytes = b""

    def __post_init__(self):
        if self.status not in ("completed","failed","canceled","timeout","output_limit"):
            raise ValueError("Unknown sandbox result")
        if type(self.body) is not bytes or len(self.body)>MAX_OUTPUT:
            raise ValueError("Invalid sandbox output")
        if self.status!="completed" and self.body:
            raise ValueError("Failed job cannot publish output")


class DockerSandbox:
    """Explicit local Docker CLI adapter. Linux containers only.

    Use only a locally trusted daemon and image. The daemon itself is a
    privileged trust boundary; never accept its endpoint from a peer.
    Successful return requires confirmed absence of the created container.
    """
    def __init__(self, executable, endpoint, profile, *, approved=False):
        if approved is not True or type(profile) is not SandboxProfile:
            raise PermissionError("Explicit local sandbox approval required")
        path=Path(executable)
        if not path.is_absolute() or not path.is_file():
            raise ValueError("Expected configured absolute Docker executable")
        if type(endpoint) is not str or not (
                endpoint.startswith("unix:///") and len(endpoint)<512
                or endpoint in ("npipe:////./pipe/docker_engine",
                                "npipe:////./pipe/dockerDesktopLinuxEngine")):
            raise ValueError("Only configured local daemon endpoints are supported")
        self.profile=profile
        self._prefix=[str(path),"--host",endpoint]
        # Do not inherit DOCKER_HOST, DOCKER_CONTEXT, proxy variables,
        # wallet secrets, API tokens or arbitrary environment settings.
        self._env={k:os.environ[k] for k in ("PATH","SYSTEMROOT","WINDIR","TEMP","TMP","HOME","USERPROFILE","APPDATA","LOCALAPPDATA") if k in os.environ}
        self._env["DOCKER_CONFIG"]=str(path.parent/"blackchpok-empty-docker-config")
        self._uncertain=None
        self._run_lock=Lock()

    def _control(self,*args,timeout=5):
        return subprocess.run(self._prefix+list(args),stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,env=self._env,
            shell=False,timeout=timeout,check=True)

    def preflight(self):
        """Local capability probe; does not pull images or start containers."""
        # Refuse engines that report missing controller support rather
        # than trusting CLI flags that the engine might silently ignore.
        # Use the Engine's JSON field names rather than Go struct field
        # selectors. Newer Moby types use CPUCfsQuota internally while the
        # documented JSON property remains CpuCfsQuota.
        def unique(pairs):
            data = {}
            for key, value in pairs:
                if key in data:
                    raise ValueError("duplicate field")
                data[key] = value
            return data

        def query(code, response_code, *args):
            try:
                raw = self._control(*args).stdout
            except (OSError, subprocess.SubprocessError):
                raise SandboxPreflightDenied(code) from None
            try:
                if type(raw) is not bytes or not 0 < len(raw) <= 1024 * 1024:
                    raise ValueError("response size")
                return json.loads(raw, object_pairs_hook=unique)
            except (ValueError, UnicodeError, TypeError):
                raise SandboxPreflightDenied(response_code) from None

        info = query("engine-query", "engine-response", "info", "--format", "{{json .}}")
        if type(info) is not dict:
            raise SandboxPreflightDenied("engine-response")
        if info.get("OSType") != "linux":
            raise SandboxPreflightDenied("linux-required")
        for field, code in (("MemoryLimit", "memory-limit"), ("SwapLimit", "swap-limit"),
                            ("CpuCfsQuota", "cpu-quota"), ("PidsLimit", "pids-limit")):
            if info.get(field) is not True:
                raise SandboxPreflightDenied(code)
        options = info.get("SecurityOptions")
        if (type(options) is not list or not all(type(item) is str for item in options)
                or not any(item.split(",")[0] == "name=seccomp" for item in options)):
            raise SandboxPreflightDenied("seccomp-required")

        # Raw image-inspect JSON also avoids Go struct spelling differences.
        # An absent/null Volumes field means no image-declared volumes;
        # any nonempty mapping or malformed value is refused.
        images = query("image-query", "image-response", "image", "inspect", self.profile.image)
        if type(images) is not list or len(images) != 1 or type(images[0]) is not dict:
            raise SandboxPreflightDenied("image-response")
        image = images[0]
        if image.get("Id") != self.profile.image:
            raise SandboxPreflightDenied("image-identity")
        config = image.get("Config")
        if type(config) is not dict:
            raise SandboxPreflightDenied("image-response")
        volumes = config.get("Volumes")
        if volumes is not None and (type(volumes) is not dict or volumes):
            raise SandboxPreflightDenied("image-volumes")

    def create_arguments(self,name):
        p=self.profile
        return ["create","--name",name,"--pull","never","--interactive",
            "--network","none","--ipc","none","--cgroupns","private",
            "--read-only","--cap-drop","ALL","--security-opt","no-new-privileges",
            "--user","65534:65534","--pids-limit",str(p.pids),
            "--memory",f"{p.memory_mib}m","--memory-swap",f"{p.memory_mib}m",
            "--cpus",f"{p.cpu_millicores/1000:.3f}",
            "--ulimit","core=0","--ulimit","nofile=256:256",
            "--tmpfs",f"/tmp:rw,noexec,nosuid,nodev,size={p.scratch_mib}m",
            "--workdir","/tmp","--restart","no","--log-driver","none",
            "--entrypoint",p.entrypoint,p.image]

    def _remove_confirmed(self,name):
        try:
            self._control("rm","-f","-v",name)
            raw=self._control("ps","-a","--filter",f"name=^/{name}$",
                              "--format","{{.Names}}").stdout.strip()
            if raw:
                raise RuntimeError("Container still present")
        except Exception:
            self._uncertain=name
            raise BackendReleaseUncertain("Cannot confirm container removal") from None

    def run(self,body,stop):
        if not self._run_lock.acquire(blocking=False):
            raise RuntimeError("Sandbox already owns a backend slot")
        try:
            return self._run(body,stop)
        finally:
            self._run_lock.release()

    def _run(self,body,stop):
        if type(body) is not bytes or not 1<=len(body)<=MAX_INPUT or not callable(stop):
            raise ValueError("Invalid bounded sandbox input")
        if self._uncertain is not None:
            raise BackendReleaseUncertain("Previous container stop unresolved")
        if stop():
            return SandboxResult("canceled")
        self.preflight()
        if stop():
            return SandboxResult("canceled")
        name="blackchpok-mesh-"+uuid4().hex
        try:
            result=self._control(*self.create_arguments(name),timeout=10)
            if not re.fullmatch(rb"[0-9a-f]{64}",result.stdout.strip()):
                raise RuntimeError("Unrecognized container identity")
        except Exception:
            # A create timeout can race daemon-side creation. Do not
            # release the resource fence based on a CLI failure alone.
            self._uncertain=name
            raise BackendReleaseUncertain("Container creation outcome uncertain") from None
        proc=None
        reader=None
        writer=None
        output=bytearray()
        overflow=Event()
        io_failed=Event()
        status="failed"
        try:
            if stop():
                return SandboxResult("canceled")
            proc=subprocess.Popen(self._prefix+["start","--attach","--interactive",name],
                stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,
                env=self._env,shell=False)

            def read_output():
                try:
                    while True:
                        chunk=proc.stdout.read(8192)
                        if not chunk:
                            return
                        if len(output)+len(chunk)>self.profile.output_bytes:
                            overflow.set()
                            return
                        output.extend(chunk)
                except Exception:
                    io_failed.set()

            def write_input():
                try:
                    proc.stdin.write(body)
                    proc.stdin.close()
                except Exception:
                    io_failed.set()

            reader=Thread(target=read_output,daemon=True)
            writer=Thread(target=write_input,daemon=True)
            reader.start()
            writer.start()
            deadline=monotonic()+self.profile.timeout_seconds
            while True:
                if stop():
                    status="canceled"
                    break
                if overflow.is_set():
                    status="output_limit"
                    break
                if monotonic()>=deadline:
                    status="timeout"
                    break
                if io_failed.is_set():
                    break
                if proc.poll() is not None:
                    reader.join(timeout=0.5)
                    writer.join(timeout=0.5)
                    if overflow.is_set():
                        status="output_limit"
                    elif (not reader.is_alive() and not writer.is_alive()
                          and not io_failed.is_set() and proc.returncode==0):
                        info=self._control("inspect","--format",
                            "{{.State.Status}} {{.State.ExitCode}} {{.State.OOMKilled}}",name)
                        if info.stdout.strip()==b"exited 0 false" and not stop():
                            status="completed"
                    break
                # Wait in short bounded intervals, not a busy polling loop.
                overflow.wait(0.05)
        finally:
            # Remove the container itself, not merely its attach process.
            # If removal cannot be confirmed, the exception preserves the
            # outer BackgroundExecutor admission fence.
            try:
                self._remove_confirmed(name)
            finally:
                if proc is not None:
                    try:
                        if proc.poll() is None:
                            proc.kill()
                        proc.wait(timeout=2)
                    except Exception:
                        self._uncertain=name
                        raise BackendReleaseUncertain("Attach process termination uncertain") from None
                    for thread in (reader,writer):
                        if thread is not None:
                            thread.join(timeout=1)
                            if thread.is_alive():
                                self._uncertain=name
                                raise BackendReleaseUncertain("Sandbox I/O termination uncertain")
                    for pipe in (proc.stdin,proc.stdout):
                        if pipe is not None:
                            pipe.close()
        if status=="completed" and stop():
            return SandboxResult("canceled")
        return SandboxResult(status,bytes(output) if status=="completed" else b"")
