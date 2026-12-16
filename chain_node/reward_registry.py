"""Persistent local rehearsal registry, not production admission or minting.

One trusted private directory and one explicit review scope per database.
The operator supplies the review minute; this is not a finalized clock.
Only public proofs are retained. Local filesystem/ACL trust is required;
database rollback, Sybil resistance and distributed consensus are unsolved.
"""
from __future__ import annotations

import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import sqlite3
import stat

from blackchpok_light import reward_binding as rb
from blackchpok_light.file_io import read_bytes,publish_new

MAX_RECORDS=4096
NAME="light-review.sqlite"


class RewardRegistry:
    def __init__(self,directory,*,scope,create=False):
        if not rb._hex(scope,64) or type(create) is not bool:
            raise ValueError("Explicit review scope required")
        self.scope=scope
        self.directory=Path(directory).absolute()
        info=self.directory.lstat()
        if (not stat.S_ISDIR(info.st_mode) or getattr(info,"st_file_attributes",0)&0x400
                or (os.name=="posix" and (info.st_uid!=os.getuid() or info.st_mode&0o077))):
            raise PermissionError("Private review directory required")
        self.directory=self.directory.resolve(strict=True)
        self.path=self.directory/NAME
        if create:
            fd=os.open(self.path,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600)
            os.close(fd)
        self.identity=self._identity(self.path)
        with self._transaction() as db:
            if create:
                db.execute("CREATE TABLE review_meta (scope TEXT PRIMARY KEY, minute INTEGER NOT NULL)")
                db.execute("INSERT INTO review_meta VALUES (?,?)",(scope,0))
                db.execute("""CREATE TABLE challenges (
                    nonce TEXT PRIMARY KEY, body BLOB NOT NULL, consumed INTEGER NOT NULL
                    CHECK(consumed IN (0,1)))""")
                db.execute("""CREATE TABLE registrations (
                    service TEXT PRIMARY KEY, nonce TEXT NOT NULL UNIQUE,
                    wallet TEXT NOT NULL, minute INTEGER NOT NULL, proof BLOB NOT NULL)""")
            self._check(db)

    @staticmethod
    def _identity(path):
        info=path.lstat()
        if (not stat.S_ISREG(info.st_mode) or info.st_nlink!=1 or not info.st_ino
                or getattr(info,"st_file_attributes",0)&0x400
                or (os.name=="posix" and (info.st_uid!=os.getuid() or info.st_mode&0o077))):
            raise PermissionError("Untrusted review file")
        return info.st_dev,info.st_ino

    def _files(self):
        if self._identity(self.path)!=self.identity:
            raise PermissionError("Review database replaced")
        for suffix in ("-journal","-wal","-shm"):
            try:
                self._identity(self.path.with_name(self.path.name+suffix))
            except FileNotFoundError:
                pass

    @contextmanager
    def _transaction(self):
        self._files()
        db=sqlite3.connect(self.path.as_uri()+"?mode=rw",uri=True,timeout=2,isolation_level=None)
        try:
            db.execute("PRAGMA trusted_schema=OFF")
            db.execute("PRAGMA synchronous=FULL")
            db.execute("BEGIN IMMEDIATE")
            self._files()
            yield db
            self._files()
            db.commit()
        except BaseException:
            if db.in_transaction:
                db.rollback()
            raise
        finally:
            db.close()

    def _check(self,db):
        tables={row[0] for row in db.execute(
            "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")}
        if tables!={"review_meta","challenges","registrations"}:
            raise ValueError("Invalid review database")
        rows=db.execute("SELECT scope,minute FROM review_meta LIMIT 2").fetchall()
        if len(rows)!=1 or rows[0][0]!=self.scope:
            raise PermissionError("Review scope mismatch")
        return rb._minute(rows[0][1])

    def _clock(self,db,minute):
        minute=rb._minute(minute)
        if minute<self._check(db):
            raise PermissionError("Review minute moved backwards")
        db.execute("UPDATE review_meta SET minute=? WHERE scope=?",(minute,self.scope))
        return minute

    def issue(self,service_public,wallet_address,*,minute):
        expected=rb.challenge(service_public,wallet_address,minute=minute)
        with self._transaction() as db:
            self._clock(db,minute)
            if db.execute("SELECT 1 FROM registrations WHERE service=?",(service_public,)).fetchone():
                raise PermissionError("Service already registered; rotation not implemented")
            if db.execute("SELECT COUNT(*) FROM challenges").fetchone()[0]>=MAX_RECORDS:
                raise PermissionError("Review challenge capacity reached")
            db.execute("INSERT INTO challenges VALUES (?,?,0)",
                       (expected["nonce"],rb.canonical(expected)))
        return expected

    def register(self,proof,*,minute):
        if type(proof) is not dict or set(proof)!={"challenge","wallet_public","service_signature","wallet_signature"}:
            raise ValueError("Invalid proof")
        expected=rb.validate_challenge(proof["challenge"])
        # Snapshot only validated scalar fields before the transaction.
        frozen={"challenge":expected}
        for field,length in (("wallet_public",64),("service_signature",128),("wallet_signature",128)):
            value=proof[field]
            if not rb._hex(value,length):
                raise ValueError("Invalid proof field")
            frozen[field]=value
        with self._transaction() as db:
            self._clock(db,minute)
            row=db.execute("SELECT body,consumed FROM challenges WHERE nonce=?",
                           (expected["nonce"],)).fetchone()
            if (row is None or row[1]!=0 or row[0]!=rb.canonical(expected)
                    or not rb.verify_binding(frozen,expected_challenge=expected,finalized_minute=minute)):
                raise PermissionError("Challenge unknown, expired, consumed or invalid")
            if db.execute("SELECT 1 FROM registrations WHERE service=?",
                          (expected["service_public"],)).fetchone():
                raise PermissionError("Service already registered")
            db.execute("INSERT INTO registrations VALUES (?,?,?,?,?)",
                       (expected["service_public"],expected["nonce"],expected["wallet_address"],
                        minute,rb.canonical(frozen)))
            db.execute("UPDATE challenges SET consumed=1 WHERE nonce=?",(expected["nonce"],))
        return self.lookup(expected["service_public"])

    def lookup(self,service_public):
        if not rb._hex(service_public,64):
            raise ValueError("Invalid service identity")
        with self._transaction() as db:
            latest=self._check(db)
            row=db.execute("""SELECT r.nonce,r.wallet,r.minute,r.proof,c.body,c.consumed
                FROM registrations r JOIN challenges c ON c.nonce=r.nonce WHERE r.service=?""",
                (service_public,)).fetchone()
            if row is None:
                if db.execute("SELECT 1 FROM registrations WHERE service=?",(service_public,)).fetchone():
                    raise PermissionError("Missing registration challenge")
                return None
            nonce,wallet,minute,raw,challenge,consumed=row
            proof=rb.decode(raw)
            expected=rb.validate_challenge(rb.decode(challenge))
            if (consumed!=1 or expected["nonce"]!=nonce or expected["service_public"]!=service_public
                    or expected["wallet_address"]!=wallet or type(minute) is not int or minute>latest
                    or not rb.verify_binding(proof,expected_challenge=expected,finalized_minute=minute)):
                raise PermissionError("Registration proof no longer verifies")
            return {"status":"REVIEW_REGISTERED","scope":self.scope,"service_public":service_public,
                    "wallet_address":wallet,"registered_minute":minute,
                    "reward_eligible":False,"activation_authorized":False}


def main(argv):
    parser=argparse.ArgumentParser(description=__doc__)
    modes=parser.add_subparsers(dest="mode",required=True)
    for name in ("registry-init","registry-issue","registry-register","registry-status"):
        cmd=modes.add_parser(name)
        cmd.add_argument("--directory",type=Path,required=True)
        cmd.add_argument("--scope",required=True)
        if name in ("registry-issue","registry-status"):
            cmd.add_argument("--service-public",required=True)
        if name=="registry-issue":
            cmd.add_argument("--wallet-address",required=True)
            cmd.add_argument("--output",type=Path,required=True)
        if name=="registry-register":
            cmd.add_argument("--proof",type=Path,required=True)
        if name in ("registry-issue","registry-register"):
            cmd.add_argument("--minute",type=int,required=True)
    args=parser.parse_args(argv)
    try:
        registry=RewardRegistry(args.directory,scope=args.scope,create=args.mode=="registry-init")
        if args.mode=="registry-init":
            report={"status":"REVIEW_REGISTRY_CREATED"}
        elif args.mode=="registry-issue":
            expected=registry.issue(args.service_public,args.wallet_address,minute=args.minute)
            publish_new(args.output,rb.canonical(expected))
            report={"status":"REVIEW_CHALLENGE_CREATED"}
        elif args.mode=="registry-register":
            report=registry.register(rb.decode(read_bytes(args.proof,limit=8192)),minute=args.minute)
        else:
            report=registry.lookup(args.service_public) or {"status":"REVIEW_NOT_REGISTERED"}
        code=0
    except (OSError,ValueError,TypeError,sqlite3.Error,RecursionError):
        report={"status":"REVIEW_OPERATION_REFUSED"}
        code=2
    print(json.dumps(dict(report,reward_eligible=False,activation_authorized=False,
                          wallet_operations_authorized=False),sort_keys=True))
    return code
