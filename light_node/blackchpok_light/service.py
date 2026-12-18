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


def default_wallet_path():
    return default_profile().with_name("BlackChpokLightWallet")/"wallet.pem"


def default_wallet_key():
    """Separate wallet directory; only confirmed setup generates a key."""
    path = default_wallet_path()
    _private_profile(path.parent)
    return path


def run_service(*,host,port,key_path=None,data_dir=None,mesh_scope=None,
                public_checkpoint=None,checkpoint_sha256=None,public_cache_key=None,recovery_roster=None,recovery_endpoint=None,emit,stop_event=None):
    # Validate before creating any new profile. Acquire the host lease before
    # identity initialization so concurrent starts cannot create extra keys.
    if recovery_endpoint is not None:
        from .recovery_link import RecoveryEndpoint
        if not isinstance(recovery_endpoint,RecoveryEndpoint) or recovery_endpoint.scope!=mesh_scope:
            raise PermissionError("Explicit matching authenticated recovery policy required")
    if port==LOCK_PORT:
        raise ValueError("Service port reserved for host lease")
    transport._validate_endpoint(host,port,bind=True)
    directory=None
    body=None
    source=None
    cache_fault=False
    roster=None
    checkpoint_requested=any(v is not None for v in (public_checkpoint,public_cache_key,recovery_roster))
    if (checkpoint_requested!=(checkpoint_sha256 is not None)
            or checkpoint_requested and mesh_scope is None
            or public_cache_key is not None and key_path is not None):
        raise ValueError("Explicit mesh scope, pinned checkpoint and recovery source required")
    if mesh_scope is not None:
        from .mesh_directory import Directory,MAX_CHECKPOINT_BYTES,validate_recovery_roster
        from . import reward_binding as rb
        from .file_io import read_bytes
        directory=Directory(mesh_scope)
        if checkpoint_requested and not rb._hex(checkpoint_sha256,64):
            raise ValueError("Pinned checkpoint digest required")
        if recovery_roster is not None:
            roster=rb.decode(read_bytes(recovery_roster,limit=8192))
            validate_recovery_roster(roster)
        if public_checkpoint is not None:
            try:
                candidate=read_bytes(public_checkpoint,limit=MAX_CHECKPOINT_BYTES)
                directory.load_public_checkpoint(candidate,expected_sha256=checkpoint_sha256)
                body,source=candidate,"LOCAL_PUBLIC_FILE"
            except (OSError,ValueError):
                if roster is None and public_cache_key is None:
                    raise
    with host_lease():
        if stop_event is not None and stop_event.is_set():
            return 0
        selected_key=key_path if key_path is not None else profile_key(data_dir)
        key=transport.load_key(selected_key)
        removed = 0
        # No endpoint snapshots, even on graceful shutdown. Routing contacts
        # expire and can be rediscovered; the service key is durable.
        if key_path is None:
            from .recovery import purge_legacy_contact_cache
            removed = purge_legacy_contact_cache(selected_key.parent)
        cache=None
        if public_cache_key is not None:
            from .public_cache import PublicCache
            from .file_io import read_bytes
            key_bytes=read_bytes(public_cache_key,limit=32,private=True)
            if len(key_bytes)!=32 or key_bytes==bytes(32):
                raise ValueError("Invalid independent public cache key")
            try:
                cache=PublicCache(selected_key.parent,scope=mesh_scope,key=key_bytes)
            except (OSError,ValueError):
                # Never replace unreadable encrypted slots or change the key.
                # A pinned peer may still recover public bytes into RAM.
                if roster is None and body is None:
                    raise
                cache_fault=True
            if cache is not None and body is None:
                try:
                    candidate=cache.recover(checkpoint_sha256)
                    directory.load_public_checkpoint(candidate,expected_sha256=checkpoint_sha256)
                    body,source=candidate,"ENCRYPTED_LOCAL_CACHE"
                except (OSError,ValueError):
                    if roster is None:
                        raise
        recovery_report=None
        if checkpoint_requested and body is None:
            if roster is None:
                raise PermissionError("Pinned checkpoint unavailable; recovery source required")
            from .mesh_directory import recover_checkpoint
            body,recovery_report=recover_checkpoint(roster,scope=mesh_scope,expected_sha256=checkpoint_sha256,
                stop=(stop_event.is_set if stop_event is not None else lambda:False))
            directory.load_public_checkpoint(body,expected_sha256=checkpoint_sha256)
            source="PINNED_PEER"
        if cache is not None and body is not None:
            cache.offer(body,expected_sha256=checkpoint_sha256)
            cache.flush_due()
        options={"directory":directory} if directory is not None else {}
        if recovery_endpoint is not None:
            options["recovery_endpoint"]=recovery_endpoint
        with transport.make_server(host,port,key,**options) as server:
            if cache is not None:
                server.service_actions=cache.flush_due
            emit({"status":"REACHABILITY_SERVICE_RUNNING","version":__version__,
                  "service_public":transport.public_hex(key),"host":host,
                  "port":server.server_address[1],"mesh_scope":mesh_scope,
                  "directory_enabled":directory is not None,
                  "peer_endpoint_storage":"RAM_ONLY","user_payload_storage":"RAM_ONLY",
                  "public_cache":"ENCRYPTED_TWO_SLOTS" if cache is not None else "RAM_ONLY",
                  "public_cache_recovery_required":cache_fault,
                  "checkpoint_source":source,
                  "owner_recovery_endpoint_enabled":recovery_endpoint is not None,
                  "owner_recovery_retention":"RAM_ONLY",
                  "checkpoint_recovery":recovery_report,
                  "public_cache_min_write_interval_seconds":60,
                  "legacy_cache_files_removed":removed,
                  "public_checkpoint_sha256":checkpoint_sha256,
                  "hardware_attestation_required_for_service":False,
                  "service_identity":"SOFTWARE_KEY",
                  "automatic_issuance_eligible":False,
                  "funded_service_settlement_available":False,
                  "max_service_workers":transport.DEFAULT_SERVICE_WORKERS,
                  "finality_verified":False,"process":metrics.sample_process(),
                  "host_load":metrics.sample_host_load(),"reward_eligible":False,
                  "activation_authorized":False})
            if stop_event is None:
                server.serve_forever(poll_interval=0.5)
            else:
                server.timeout = 0.5
                while not stop_event.is_set():
                    server.handle_request()
                    if cache is not None:
                        cache.flush_due()
    return 0
