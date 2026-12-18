# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-01 GPU-18 refuse open of writable-by-others databases and untrusted SQLite sidecar files.
"""Explicit local provisioning of encrypted CodeMesh testnet stores.

The caller supplies a private application-owned root (not a workspace or
shared folder). Never create a key when reopening an existing job. Failure
during provisioning leaves the directory intact for operator reconciliation.
No private network authorization or wallet operations.
"""
from __future__ import annotations

import os
import stat
from pathlib import Path

from .codemesh_keys import JobKeys
from .codemesh_protocol import Manifest, digest_value, commitment
from .codemesh_journal import PieceJournal
from .codemesh_transfer import TransferStore
from .codemesh_coordinator import MeshCoordinator
from .codemesh_privacy import RevocationStore


def _directory(path):
    info = path.lstat()
    if not stat.S_ISDIR(info.st_mode) or path.is_symlink():
        raise ValueError("Expected private real directory")
    if getattr(info,"st_file_attributes",0) & 0x400:
        raise ValueError("Reparse-point directory refused")
    if os.name=="posix" and (info.st_uid!=os.getuid() or info.st_mode & 0o077):
        raise PermissionError("Job directory must be private to the local user")
    return path


def _regular(path):
    info = path.lstat()
    if (not stat.S_ISREG(info.st_mode) or path.is_symlink() or info.st_nlink!=1
            or getattr(info,"st_file_attributes",0) & 0x400):
        raise ValueError("Unsafe database path")
    if os.name=="posix" and (info.st_uid!=os.getuid() or info.st_mode & 0o022):
        raise PermissionError("Database ownership or write permissions mismatch")


class EncryptedJobStores:
    """Trusted host factory; Windows ACLs and parent paths are host obligations.

    Store creation is explicit and serialized by atomic directory creation.
    Opening is separate and never creates missing databases. The host must
    ensure exclusive process ownership and protect the directory against
    replacement; path checks alone are not a hostile-filesystem sandbox.
    """
    def __init__(self, root, manifest, recipient, keys, *, create=False):
        if type(manifest) is not Manifest or manifest.network!="testnet":
            raise ValueError("Only a controlled testnet manifest is supported")
        if type(keys) is not JobKeys or type(create) is not bool:
            raise ValueError("Explicit key manager and lifecycle required")
        self.manifest = manifest
        self.recipient = digest_value(recipient)
        self._keys = keys
        root = _directory(Path(root))
        self.path = root/(manifest.digest+"-"+self.recipient)
        if create:
            # mkdir fences accidental reinitialization, even after a crash.
            self.path.mkdir(mode=0o700,exist_ok=False)
            _directory(self.path)
            self._key = keys.create(manifest.digest,self.recipient)
        else:
            _directory(self.path)
            self._key = keys.open(manifest.digest,self.recipient)
        self._creating = create
        self._opened = set()

    def _path(self,name):
        if name in self._opened:
            raise RuntimeError("Store already opened by this factory")
        _directory(self.path)
        path = self.path/name
        for suffix in ("-journal","-wal","-shm"):
            sidecar=path.with_name(path.name+suffix)
            if sidecar.exists() or sidecar.is_symlink():
                if self._creating:
                    raise FileExistsError("Unexpected database sidecar")
                _regular(sidecar)
        if self._creating:
            # A new factory may provision each named store once.
            if path.exists() or path.is_symlink():
                raise FileExistsError("Database already exists")
        else:
            _regular(path)
        self._opened.add(name)
        return path

    def journal(self, *, trusted_keys, allowed_environments, clock=None):
        options = {} if clock is None else {"clock":clock}
        return PieceJournal(self._path("pieces.sqlite"),self.manifest,
                            trusted_keys=trusted_keys,
                            allowed_environments=allowed_environments,
                            storage_key=self._key,**options)

    def transfer(self):
        return TransferStore(self._path("transfer.sqlite"),
                             manifest=self.manifest.digest,recipient=self.recipient,
                             storage_key=self._key)

    def coordinator(self,journal,*,inputs,peers,client_for,allowed_keys,environment,clock=None,reputation=None):
        if (not isinstance(journal,PieceJournal) or journal.manifest.digest!=self.manifest.digest
                or Path(journal.path)!=self.path/"pieces.sqlite"):
            raise ValueError("Journal belongs to a different job factory")
        options = {} if clock is None else {"clock":clock}
        return MeshCoordinator(self._path("coordinator.sqlite"),journal,
            inputs=inputs,peers=peers,client_for=client_for,allowed_keys=allowed_keys,
            environment=environment,storage_key=self._key,reputation=reputation,**options)

    def revocations(self):
        return RevocationStore(self._path("revocations.sqlite"),manifest=self.manifest.digest)

    def close(self):
        """Drop this factory's reference; already opened stores retain keys.

        Host must stop all workers and discard store instances before
        retiring credentials. No claim of Python memory zeroization.
        """
        self._key = None
        self._opened.update(("pieces.sqlite","transfer.sqlite","coordinator.sqlite","revocations.sqlite"))


class EncryptedDeliveryStores:
    """Stable local-only provisioning for one workspace/delivery pair.

    The caller supplies an application-owned private profile root outside
    every workspace and an independently verified workspace identity.
    Atomic directory creation fences accidental duplicate provisioning.
    Missing keys or files never trigger regeneration on reopen. A partially
    provisioned directory requires manual reconciliation. The OS keyring and
    host ACLs remain trust prerequisites; no remote key release is supported.
    """

    def __init__(self, root, *, workspace, delivery, keys, create=False):
        from .codemesh_delivery import DeliveryManifest
        from .codemesh_delivery_recovery import DeliveryRecoveryStore
        from .codemesh_delivery_controller import recovery_journal_scope
        from .operation_journal import OperationJournal
        if (type(delivery) is not DeliveryManifest or type(keys) is not JobKeys
                or type(create) is not bool):
            raise ValueError("Expected exact local delivery and key manager")
        workspace=digest_value(workspace)
        root=_directory(Path(root).absolute()).resolve(strict=True)
        _directory(root)
        # Separate credential namespace from distributed job payload keys.
        scope=commitment("delivery-recovery-credential-v1",[workspace,delivery.digest])
        recipient=commitment("delivery-recovery-local-recipient-v1",workspace)
        self.path=root/("delivery-"+scope)
        if create:
            self.path.mkdir(mode=0o700,exist_ok=False)
        _directory(self.path)
        recovery=self.path/"recovery.sqlite"
        operations=self.path/"operations.sqlite"
        # Validate the entire existing pair before accessing the keyring.
        for path in (recovery,operations):
            if create:
                if path.exists() or path.is_symlink():
                    raise FileExistsError("Unexpected recovery database")
            else:
                _regular(path)
            for suffix in ("-journal","-wal","-shm"):
                sidecar=path.with_name(path.name+suffix)
                if sidecar.exists() or sidecar.is_symlink():
                    if create:
                        raise FileExistsError("Unexpected recovery sidecar")
                    _regular(sidecar)
        key=keys.create(scope,recipient) if create else keys.open(scope,recipient)
        self.recovery=DeliveryRecoveryStore(recovery,workspace=workspace,delivery=delivery,
                                             storage_key=key,create=create)
        self.operations=OperationJournal(operations,recovery_journal_scope(workspace),
                                         create=create)
