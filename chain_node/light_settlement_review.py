"""Durable, isolated allocation rehearsal, never a wallet or mint operation.

Trusted operator supplies a complete approved public-delivery batch, pinned
issuer and recipient roster. Certificates are synthetic verifier assertions,
not hardware attestation. Database rollback and global consensus remain open.
"""
import os
import stat
import hashlib
from pathlib import Path
from reward_registry import RewardRegistry
from device_admission_review import DeviceAdmissionReview
from blackchpok_light import reward_binding as rb, economics, service_review, device_review

NAME="light-settlement-review.sqlite"

class SettlementReview(RewardRegistry):
    def __init__(self,directory,*,scope,issuer,historical_minted,create=False):
        if not rb._hex(scope,64) or not rb._hex(issuer,64) or type(create) is not bool:
            raise ValueError("Invalid review authority")
        economics.pools(historical_minted)
        self.scope,self.issuer,self.historical=scope,issuer,historical_minted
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
                db.execute("CREATE TABLE metadata(scope TEXT,issuer TEXT,historical INTEGER,last INTEGER,total INTEGER)")
                db.execute("INSERT INTO metadata VALUES (?,?,?,-1,0)",(scope,issuer,historical_minted))
                db.execute("CREATE TABLE batches(minute INTEGER PRIMARY KEY, commitment TEXT NOT NULL, allocation INTEGER NOT NULL)")
                db.execute("CREATE TABLE claims(minute INTEGER, device TEXT, service TEXT, wallet TEXT, amount INTEGER, PRIMARY KEY(minute,device), UNIQUE(minute,service))")
                db.execute("CREATE TABLE receipts(digest TEXT PRIMARY KEY)")
            self._check(db)

    def _check(self,db):
        tables={row[0] for row in db.execute("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")}
        if tables!={"metadata","batches","claims","receipts"}:
            raise ValueError("Invalid settlement review database")
        rows=db.execute("SELECT scope,issuer,historical,last,total FROM metadata LIMIT 2").fetchall()
        if len(rows)!=1 or rows[0][:3]!=(self.scope,self.issuer,self.historical):
            raise PermissionError("Review authority mismatch")
        last,total=rows[0][3:]
        economics._integer(last,-1,economics.TERM_MINUTES-1)
        economics._integer(total,0,economics.pools(self.historical)["light"])
        return last,total

    def settle(self,*,minute,items,certificates,registry,admission,approved_recipients):
        if (registry.scope!=self.scope or not isinstance(admission,DeviceAdmissionReview)
                or admission.scope!=self.scope or admission.issuer!=self.issuer
                or admission.directory!=self.directory or registry.directory!=self.directory
                or type(certificates) not in (list,tuple) or len(certificates)>256):
            raise ValueError("Invalid review batch")
        economics._integer(minute,0,economics.TERM_MINUTES-1)
        with admission.hold(certificates,minute=minute) as rows:
            return self._settle_admitted(minute=minute,items=items,rows=rows,registry=registry,
                                         approved_recipients=approved_recipients)

    def _settle_admitted(self,*,minute,items,rows,registry,approved_recipients):
        delivery=service_review.review_batch(items,scope=self.scope,review_minute=minute,
                                              approved_recipients=approved_recipients)
        providers=set(delivery["bytes_by_provider"])
        leases={}
        devices=set()
        for row in rows:
            service=row["service"]
            if service in leases or row["device"] in devices or service not in providers:
                raise PermissionError("Duplicate device/service or missing delivery")
            registration=registry.lookup(service)
            if (registration is None or registration["wallet_address"]!=row["wallet"]
                    or registration["registered_minute"]>minute):
                raise PermissionError("Reward binding does not match admission")
            leases[service]=row
            devices.add(row["device"])
        if providers!=set(leases):
            raise PermissionError("Missing admission")
        share=economics.equal_light_reward(self.historical,minute,len(leases))
        total=share*len(leases)
        budget=economics.minute_budget(self.historical,minute)["light"]
        claims=[{"device":row["device"],"service":key,"wallet":row["wallet"],"amount_micro":share}
                for key,row in sorted(leases.items())]
        requests=delivery["request_digests"]
        commitment=hashlib.sha256(rb.canonical(dict(scope=self.scope,minute=minute,
                         claims=claims,receipts=requests))).hexdigest()
        with self._transaction() as db:
            last,previous=self._check(db)
            old=db.execute("SELECT commitment,allocation FROM batches WHERE minute=?",(minute,)).fetchone()
            if old is not None:
                if old!=(commitment,total):
                    raise PermissionError("Minute already closed with different batch")
                replay=True
            else:
                if minute<=last or total>budget or previous+total>economics.pools(self.historical)["light"]:
                    raise PermissionError("Stale minute or budget exceeded")
                for digest in requests:
                    if db.execute("SELECT 1 FROM receipts WHERE digest=?",(digest,)).fetchone():
                        raise PermissionError("Receipt already consumed")
                    db.execute("INSERT INTO receipts VALUES (?)",(digest,))
                for claim in claims:
                    db.execute("INSERT INTO claims VALUES (?,?,?,?,?)",
                               (minute,claim["device"],claim["service"],claim["wallet"],share))
                db.execute("INSERT INTO batches VALUES (?,?,?)",(minute,commitment,total))
                db.execute("UPDATE metadata SET last=?,total=?",(minute,previous+total))
                replay=False
        return dict(status="SETTLEMENT_REVIEW_ONLY",minute=minute,commitment=commitment,
                    simulated_micro=total,budget_micro=budget,already_recorded=replay,
                    activation_authorized=False,reward_eligible=False,wallet_operations_authorized=False)
