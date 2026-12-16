"""Independent foreground lifecycle. No IDE, GPU, DHT announcement or wallet."""
from __future__ import annotations

import os
import stat
import sys
from pathlib import Path

from . import __version__, metrics, transport
from .singleton import host_lease, LOCK_PORT


def default_profile():
    if os.name=="nt":
        base=os.environ.get("LOCALAPPDATA")
        if not base or not Path(base).is_absolute():
            raise PermissionError("Local Windows user profile unavailable")
        return Path(base)/"BlackChpokLightNode"
    if sys.platform=="darwin":
        return Path.home()/"Library"/"Application Support"/"BlackChpokLightNode"
    base=os.environ.get("XDG_DATA_HOME")
    return (Path(base) if base and Path(base).is_absolute()
            else Path.home()/".local"/"share")/"blackchpok-light-node"


def _private_profile(path):
    path=Path(path).absolute()
    try:
        path.mkdir(mode=0o700,parents=True,exist_ok=False)
        created=True
    except FileExistsError:
        created=False
    info=path.lstat()
    if (not stat.S_ISDIR(info.st_mode) or getattr(info,"st_file_attributes",0)&0x400
            or (os.name=="posix" and (info.st_uid!=os.getuid() or info.st_mode&0o077))):
        raise PermissionError("Expected private local node profile")
    return path,created


def profile_key(data_dir=None):
    """Create a new profile once. Never replace a missing/corrupt identity."""
    path,created=_private_profile(data_dir if data_dir is not None else default_profile())
    key=path/"service.key"
    if created:
        transport.init_key(key)
        from .file_io import sync_directory
        sync_directory(path.parent)
    return key


def default_wallet_key():
    """Separate wallet directory; never generate a spending key implicitly."""
    directory,_=_private_profile(default_profile().with_name("BlackChpokLightWallet"))
    return directory/"wallet.pem"


def run_service(*,host,port,key_path=None,data_dir=None,mesh_scope=None,
                public_checkpoint=None,checkpoint_sha256=None,emit,stop_event=None):
    # Validate before creating any new profile. Acquire the host lease before
    # identity initialization so concurrent starts cannot create extra keys.
    if port==LOCK_PORT:
        raise ValueError("Service port reserved for host lease")
    transport._validate_endpoint(host,port,bind=True)
    directory=None
    if ((public_checkpoint is None)!=(checkpoint_sha256 is None)
            or public_checkpoint is not None and mesh_scope is None):
        raise ValueError("Explicit mesh scope, public checkpoint and digest required together")
    if mesh_scope is not None:
        from .mesh_directory import Directory,MAX_CHECKPOINT_BYTES
        directory=Directory(mesh_scope)
        if public_checkpoint is not None:
            from .file_io import read_bytes
            body=read_bytes(public_checkpoint,limit=MAX_CHECKPOINT_BYTES)
            directory.load_public_checkpoint(body,expected_sha256=checkpoint_sha256)
    with host_lease():
        if stop_event is not None and stop_event.is_set():
            return 0
        selected_key=key_path if key_path is not None else profile_key(data_dir)
        key=transport.load_key(selected_key)
        recovery=None
        # Only the managed private profile owns recoverable contact data.
        if directory is not None and key_path is None:
            from .recovery import ContactRecovery
            recovery=ContactRecovery(directory, selected_key.parent)
            recovery.restore()
        options={"directory":directory} if directory is not None else {}
        with transport.make_server(host,port,key,**options) as server:
            def checkpoint(final=False):
                if recovery is not None:
                    try:
                        recovery.save(final=final)
                    except (OSError, ValueError, RuntimeError):
                        emit({"status":"CONTACT_CACHE_WRITE_FAILED",
                              "activation_authorized":False,"reward_eligible":False})
            emit({"status":"REACHABILITY_SERVICE_RUNNING","version":__version__,
                  "service_public":transport.public_hex(key),"host":host,
                  "port":server.server_address[1],"mesh_scope":mesh_scope,
                  "directory_enabled":directory is not None,
                  "restored_contacts":recovery.restored if recovery else 0,
                  "rejected_cache_slots":recovery.rejected if recovery else 0,
                  "public_checkpoint_sha256":checkpoint_sha256,
                  "finality_verified":False,"process":metrics.sample_process(),
                  "host_load":metrics.sample_host_load(),"reward_eligible":False,
                  "activation_authorized":False})
            try:
                if stop_event is None:
                    if recovery is not None:
                        server.service_actions = checkpoint
                    server.serve_forever(poll_interval=0.5)
                else:
                    server.timeout = 0.5
                    while not stop_event.is_set():
                        server.handle_request()
                        checkpoint()
            finally:
                checkpoint(final=True)
    return 0
