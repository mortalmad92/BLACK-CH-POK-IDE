"""Durable verifier-issued lease admission rehearsal; not physical attestation.

The pinned external verifier must independently establish a stable opaque
device identity. No client hardware serial, IP or self-asserted fingerprint
is accepted as proof. Local operator and database trust are required.
"""
from contextlib import contextmanager
import hashlib
import os
from pathlib import Path
import secrets
import stat

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
from blackchpok_light import device_review as dr, economics, reward_binding as rb
from reward_registry import RewardRegistry

NAME="device-admission-review.sqlite"
DOMAIN="BLACKCHPOK:LIGHT:DEVICE-CHALLENGE:REVIEW:v1"
MAX_RECORDS=4096
TTL=5


def _hash(value):
    return hashlib.sha256(rb.canonical(value)).hexdigest()


def _challenge(value):
    if type(value) is not dict or set(value)!={"domain","scope","issuer","service","wallet","nonce","issued","expires"}:
        raise ValueError("Invalid admission challenge")
    if value["domain"]!=DOMAIN or not all(rb._hex(value[k],64) for k in ("scope","issuer","service","nonce")):
        raise ValueError("Invalid challenge domain or identity")
    # Reuse the strict wallet/address/role checks.
    dr._body(dict(domain=dr.DOMAIN,scope=value["scope"],device="0"*64,
                  service=value["service"],wallet=value["wallet"],issuer=value["issuer"],
                  first=value["issued"],last=value["expires"]))
    if value["expires"]-value["issued"]>TTL:
        raise ValueError("Challenge lifetime exceeded")
    return dict(value)


def sign_response(key,challenge,certificate):
    """External verifier response; synthetic keys only in bundled tests."""
    expected=_challenge(challenge)
    if rb.public_hex(key)!=expected["issuer"]:
        raise PermissionError("Wrong verifier")
    lease=dr.verify(certificate,scope=expected["scope"],minute=expected["issued"],issuer=expected["issuer"])
    if lease["service"]!=expected["service"] or lease["wallet"]!=expected["wallet"] or lease["first"]!=expected["issued"]:
        raise PermissionError("Lease does not match challenge")
    body=dict(domain=DOMAIN,challenge=_hash(expected),certificate=_hash(certificate))
    return key.sign(rb.canonical(body)).hex()


class DeviceAdmissionReview(RewardRegistry):
    def __init__(self,directory,*,scope,issuer,create=False):
        if not rb._hex(scope,64) or not rb._hex(issuer,64) or type(create) is not bool:
            raise ValueError("Explicit verifier and scope required")
        self.scope,self.issuer=scope,issuer
        root=Path(directory).absolute()
        info=root.lstat()
        if (not stat.S_ISDIR(info.st_mode) or getattr(info,"st_file_attributes",0)&0x400
                or (os.name=="posix" and (info.st_uid!=os.getuid() or info.st_mode&0o077))):
            raise PermissionError("Private review directory required")
        self.directory=root.resolve(strict=True)
        self.path=self.directory/NAME
        if create:
            os.close(os.open(self.path,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600))
        self.identity=self._identity(self.path)
        with self._transaction() as db:
            if create:
                db.execute("CREATE TABLE metadata(scope TEXT,issuer TEXT,minute INTEGER)")
                db.execute("INSERT INTO metadata VALUES (?,?,0)",(scope,issuer))
                db.execute("CREATE TABLE challenges(nonce TEXT PRIMARY KEY,body BLOB NOT NULL,consumed INTEGER NOT NULL CHECK(consumed IN (0,1)))")
                db.execute("CREATE TABLE leases(digest TEXT PRIMARY KEY,device TEXT NOT NULL,service TEXT NOT NULL,first INTEGER NOT NULL,last INTEGER NOT NULL,certificate BLOB NOT NULL,nonce TEXT NOT NULL UNIQUE,response TEXT NOT NULL,revoked INTEGER NOT NULL CHECK(revoked IN (0,1)))")
            self._check(db)

    def _check(self,db):
        tables={r[0] for r in db.execute("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")}
        rows=db.execute("SELECT scope,issuer,minute FROM metadata LIMIT 2").fetchall()
        if tables!={"metadata","challenges","leases"} or len(rows)!=1 or rows[0][:2]!=(self.scope,self.issuer):
            raise PermissionError("Admission database scope or schema mismatch")
        columns=[row[1] for row in db.execute("PRAGMA table_info(leases)")]
        if columns!=["digest","device","service","first","last","certificate","nonce","response","revoked"]:
            raise PermissionError("Incompatible admission review schema")
        return economics._integer(rows[0][2],0,economics.TERM_MINUTES-1)

    def _clock(self,db,minute):
        economics._integer(minute,0,economics.TERM_MINUTES-1)
        if minute<self._check(db):
            raise PermissionError("Admission review minute moved backwards")
        db.execute("UPDATE metadata SET minute=?",(minute,))

    def issue_challenge(self,service,wallet,*,minute):
        expected=_challenge(dict(domain=DOMAIN,scope=self.scope,issuer=self.issuer,service=service,
                                 wallet=wallet,nonce=secrets.token_hex(32),issued=minute,
                                 expires=min(minute+TTL,economics.TERM_MINUTES)))
        with self._transaction() as db:
            self._clock(db,minute)
            if db.execute("SELECT COUNT(*) FROM challenges").fetchone()[0]>=MAX_RECORDS:
                raise PermissionError("Challenge capacity reached")
            db.execute("INSERT INTO challenges VALUES (?,?,0)",(expected["nonce"],rb.canonical(expected)))
        return expected

    def admit(self,challenge,certificate,signature,*,minute):
        expected=_challenge(challenge)
        row=dr.verify(certificate,scope=self.scope,minute=minute,issuer=self.issuer)
        frozen=dict(body=row,signature=certificate["signature"])
        if (expected["scope"]!=self.scope or expected["issuer"]!=self.issuer
                or not expected["issued"]<=minute<expected["expires"]
                or row["first"]!=expected["issued"] or row["service"]!=expected["service"]
                or row["wallet"]!=expected["wallet"] or not rb._hex(signature,128)):
            raise PermissionError("Fresh matching verifier response required")
        digest=_hash(frozen)
        message=dict(domain=DOMAIN,challenge=_hash(expected),certificate=digest)
        try:
            Ed25519PublicKey.from_public_bytes(bytes.fromhex(self.issuer)).verify(bytes.fromhex(signature),rb.canonical(message))
        except InvalidSignature as exc:
            raise PermissionError("Invalid verifier challenge signature") from exc
        with self._transaction() as db:
            self._clock(db,minute)
            pending=db.execute("SELECT body,consumed FROM challenges WHERE nonce=?",(expected["nonce"],)).fetchone()
            if pending!=(rb.canonical(expected),0):
                raise PermissionError("Unknown or consumed challenge")
            # Revoked leases still reserve their original interval. Rotation
            # cannot create a second active reward identity during that window.
            overlap=db.execute("SELECT 1 FROM leases WHERE (device=? OR service=?) AND first<? AND last>? LIMIT 1",
                               (row["device"],row["service"],row["last"],row["first"])).fetchone()
            if overlap is not None or db.execute("SELECT COUNT(*) FROM leases").fetchone()[0]>=MAX_RECORDS:
                raise PermissionError("Overlapping device/service lease or registry full")
            db.execute("INSERT INTO leases VALUES (?,?,?,?,?,?,?,?,0)",
                       (digest,row["device"],row["service"],row["first"],row["last"],rb.canonical(frozen),
                        expected["nonce"],signature))
            db.execute("UPDATE challenges SET consumed=1 WHERE nonce=?",(expected["nonce"],))
        return digest

    def _require(self,db,certificate,minute):
        row=dr.verify(certificate,scope=self.scope,minute=minute,issuer=self.issuer)
        frozen=dict(body=row,signature=certificate["signature"])
        digest=_hash(frozen)
        stored=db.execute("SELECT device,service,first,last,certificate,revoked,nonce,response FROM leases WHERE digest=?",
                          (digest,)).fetchone()
        if stored is None or stored[:6]!=(row["device"],row["service"],row["first"],row["last"],rb.canonical(frozen),0):
            raise PermissionError("Device lease not admitted or revoked")
        nonce,response=stored[6:]
        pending=db.execute("SELECT body,consumed FROM challenges WHERE nonce=?",(nonce,)).fetchone()
        if pending is None or pending[1]!=1 or not rb._hex(response,128):
            raise PermissionError("Stored admission proof incomplete")
        expected=_challenge(rb.decode(pending[0]))
        if (expected["nonce"]!=nonce or expected["scope"]!=self.scope or expected["issuer"]!=self.issuer
                or expected["service"]!=row["service"] or expected["wallet"]!=row["wallet"]
                or expected["issued"]!=row["first"]):
            raise PermissionError("Stored challenge does not bind lease")
        try:
            message=dict(domain=DOMAIN,challenge=_hash(expected),certificate=digest)
            Ed25519PublicKey.from_public_bytes(bytes.fromhex(self.issuer)).verify(bytes.fromhex(response),rb.canonical(message))
        except InvalidSignature as exc:
            raise PermissionError("Stored verifier signature invalid") from exc
        return row

    @contextmanager
    def hold(self,certificates,*,minute):
        """Keep the local revocation/admission lock through a settlement.

        Lock order: admission first, then reward registry and settlement.
        Separate databases are not a distributed atomic commit or finality.
        """
        if type(certificates) not in (tuple,list) or len(certificates)>256:
            raise ValueError("Invalid bounded lease batch")
        with self._transaction() as db:
            self._clock(db,minute)
            rows=[self._require(db,cert,minute) for cert in certificates]
            yield rows

    def require(self,certificate,*,minute):
        with self.hold([certificate],minute=minute) as rows:
            return rows[0]

    def revoke(self,digest,*,minute):
        """Explicit trusted local operator action; spending keys unaffected."""
        if not rb._hex(digest,64):
            raise ValueError("Invalid lease digest")
        with self._transaction() as db:
            self._clock(db,minute)
            result=db.execute("UPDATE leases SET revoked=1 WHERE digest=? AND revoked=0",(digest,))
            if result.rowcount!=1:
                raise PermissionError("Unknown or already revoked lease")
