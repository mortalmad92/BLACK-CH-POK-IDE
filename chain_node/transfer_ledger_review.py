"""Private SQLite synthetic wallet ledger; no live balances, RPC or minting.

The operator provides one bounded fixture genesis allocation on creation.
Fees are removed from the synthetic balance, not paid or reissued.
No network, legacy ledger, consensus or actual chain finality is involved.
"""
import os
import stat
import hashlib
import funded_service as fs
from pathlib import Path
from reward_registry import RewardRegistry
from blackchpok_light import reward_binding as rb, economics, transfer_review as tr

NAME="synthetic-transfer-review.sqlite"
MAX_ACCOUNTS=4096
MAX_TRANSFERS=10000
MAX_ESCROWS=8192

class TransferLedgerReview(RewardRegistry):
    def __init__(self,directory,*,scope,genesis=None):
        if not rb._hex(scope,64):
            raise ValueError("Explicit synthetic scope required")
        self.scope=scope
        root=Path(directory).absolute()
        info=root.lstat()
        if (not stat.S_ISDIR(info.st_mode) or getattr(info,"st_file_attributes",0)&0x400
                or (os.name=="posix" and (info.st_uid!=os.getuid() or info.st_mode&0o077))):
            raise PermissionError("Private review directory required")
        self.directory=root.resolve(strict=True)
        self.path=self.directory/NAME
        initial=None
        if genesis is not None:
            if type(genesis) is not dict or not 1<=len(genesis)<=MAX_ACCOUNTS:
                raise ValueError("Bounded synthetic genesis required")
            initial={tr.address(k):economics._integer(v,1,economics.CAP) for k,v in genesis.items()}
            supply=economics._integer(sum(initial.values()),1,economics.CAP)
            os.close(os.open(self.path,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600))
        self.identity=self._identity(self.path)
        with self._transaction() as db:
            if initial is not None:
                db.execute("CREATE TABLE meta(scope TEXT, supply INTEGER, burned INTEGER, minute INTEGER)")
                db.execute("INSERT INTO meta VALUES (?,?,0,0)",(scope,supply))
                db.execute("CREATE TABLE accounts(address TEXT PRIMARY KEY, balance INTEGER NOT NULL CHECK(balance>=0), nonce INTEGER NOT NULL CHECK(nonce>=0))")
                db.execute("CREATE TABLE transfers(id TEXT PRIMARY KEY, sender TEXT, nonce INTEGER, minute INTEGER, body BLOB, UNIQUE(sender,nonce))")
                db.execute("""CREATE TABLE service_escrows(escrow TEXT PRIMARY KEY, request TEXT NOT NULL UNIQUE,
                    terms TEXT NOT NULL, buyer TEXT NOT NULL, wallet TEXT NOT NULL, amount INTEGER NOT NULL CHECK(amount>0),
                    expires INTEGER NOT NULL, state TEXT NOT NULL CHECK(state IN ('reserved','settled','released')),
                    evidence TEXT, CHECK((state='settled')=(evidence IS NOT NULL)))""")
                db.execute("""CREATE TABLE ai_escrows(escrow TEXT PRIMARY KEY, quote TEXT NOT NULL UNIQUE,
                    terms TEXT NOT NULL, buyer TEXT NOT NULL, cap INTEGER NOT NULL CHECK(cap>0), expires INTEGER NOT NULL,
                    state TEXT NOT NULL CHECK(state IN ('reserved','settled','released')),
                    paid INTEGER NOT NULL DEFAULT 0 CHECK(paid>=0 AND paid<=cap),
                    acceptance TEXT UNIQUE, receipt TEXT, CHECK((state='settled')=(receipt IS NOT NULL)),
                    CHECK((state='settled')=(acceptance IS NOT NULL)), CHECK(state='settled' OR paid=0))""")
                db.executemany("INSERT INTO accounts VALUES (?,?,0)",sorted(initial.items()))
            self._check(db)

    def _check(self,db):
        tables={r[0] for r in db.execute("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")}
        if tables!={"meta","accounts","transfers","service_escrows","ai_escrows"}:
            raise ValueError("Invalid synthetic ledger schema")
        rows=db.execute("SELECT scope,supply,burned,minute FROM meta LIMIT 2").fetchall()
        if len(rows)!=1 or rows[0][0]!=self.scope:
            raise PermissionError("Synthetic scope mismatch")
        _,supply,burned,minute=rows[0]
        economics._integer(supply,1,economics.CAP)
        economics._integer(burned,0,supply)
        economics._integer(minute,0,tr.MAX_NONCE)
        count,total=db.execute("SELECT COUNT(*),COALESCE(SUM(balance),0) FROM accounts").fetchone()
        escrow_count,held=db.execute("SELECT COUNT(*),COALESCE(SUM(CASE WHEN state='reserved' THEN amount ELSE 0 END),0) FROM service_escrows").fetchone()
        ai_count,ai_held=db.execute("SELECT COUNT(*),COALESCE(SUM(CASE WHEN state='reserved' THEN cap ELSE 0 END),0) FROM ai_escrows").fetchone()
        if count>MAX_ACCOUNTS or escrow_count+ai_count>MAX_ESCROWS or total+burned+held+ai_held!=supply:
            raise PermissionError("Synthetic supply invariant failed")
        return supply,burned,minute

    def balance(self,address):
        address=tr.address(address)
        with self._transaction() as db:
            self._check(db)
            row=db.execute("SELECT balance,nonce FROM accounts WHERE address=?",(address,)).fetchone()
            held=db.execute("SELECT COALESCE(SUM(amount),0) FROM service_escrows WHERE buyer=? AND state='reserved'",
                            (address,)).fetchone()[0]
            held+=db.execute("SELECT COALESCE(SUM(cap),0) FROM ai_escrows WHERE buyer=? AND state='reserved'",
                             (address,)).fetchone()[0]
        balance,nonce=row or (0,0)
        return dict(status="SYNTHETIC_BALANCE_ONLY",address=address,scope=self.scope,
                    balance_micro=balance,held_micro=held,total_micro=balance+held,
                    next_nonce=nonce,activation_authorized=False)

    def _service_row(self,db,terms):
        row=db.execute("SELECT request,terms,buyer,wallet,amount,expires,state,evidence FROM service_escrows WHERE escrow=?",
                       (terms["escrow"],)).fetchone()
        if row is not None and row[:6]!=(terms["request"],fs.commitment(terms),rb.address(terms["buyer"]),
                                       terms["wallet"],terms["amount_micro"],terms["expires"]):
            raise PermissionError("Escrow already bound to different signed terms")
        return row

    def _service_report(self,terms,row,*,replay):
        state,evidence=row[6:]
        return dict(status="SYNTHETIC_SERVICE_ESCROW_ONLY",escrow=terms["escrow"],
                    request=terms["request"],state=state,already_recorded=replay,
                    held_micro=terms["amount_micro"] if state=="reserved" else 0,
                    paid_micro=terms["amount_micro"] if state=="settled" else 0,
                    released_micro=terms["amount_micro"] if state=="released" else 0,
                    evidence_digest=evidence,activation_authorized=False,
                    payment_authorized=False,finality_verified=False)

    def reserve_service(self,grant,*,minute):
        """Hold existing fixture funds in the same transaction as transfers."""
        terms=fs.verify_grant(grant,scope=self.scope)
        economics._integer(minute,0,economics.TERM_MINUTES-1)
        buyer=rb.address(terms["buyer"])
        with self._transaction() as db:
            _,_,last=self._check(db)
            row=self._service_row(db,terms)
            if row is not None:
                return self._service_report(terms,row,replay=True)
            if minute<last or not terms["issued"]<=minute<terms["expires"]:
                raise PermissionError("Stale or expired escrow grant")
            if (db.execute("SELECT 1 FROM service_escrows WHERE request=?",(terms["request"],)).fetchone()
                    or db.execute("SELECT 1 FROM ai_escrows WHERE escrow=?",(terms["escrow"],)).fetchone()
                    or db.execute("SELECT (SELECT COUNT(*) FROM service_escrows)+(SELECT COUNT(*) FROM ai_escrows)").fetchone()[0]>=MAX_ESCROWS):
                raise PermissionError("Delivery already reserved or capacity reached")
            updated=db.execute("UPDATE accounts SET balance=balance-? WHERE address=? AND balance>=?",
                               (terms["amount_micro"],buyer,terms["amount_micro"]))
            if updated.rowcount!=1:
                raise PermissionError("Insufficient synthetic available balance")
            db.execute("INSERT INTO service_escrows VALUES (?,?,?,?,?,?,?,'reserved',NULL)",
                       (terms["escrow"],terms["request"],fs.commitment(terms),buyer,terms["wallet"],
                        terms["amount_micro"],terms["expires"]))
            db.execute("UPDATE meta SET minute=?",(minute,))
            self._check(db)
            return self._service_report(terms,self._service_row(db,terms),replay=False)

    def settle_service(self,grant,*,minute,registry,expected_challenge,public_bytes,proof,approved_recipients):
        """Recheck independently retained delivery; never accept a naked claim."""
        terms=fs.verify_grant(grant,scope=self.scope)
        economics._integer(minute,0,economics.TERM_MINUTES-1)
        if registry.directory!=self.directory:
            raise PermissionError("Service registry outside fixture directory")
        # Verify registration and receipt before acquiring the ledger lock.
        # Registration has no rotation/revocation in this isolated rehearsal.
        claim=fs.prepare_claim(grant,scope=self.scope,minute=minute,registry=registry,
            expected_challenge=expected_challenge,public_bytes=public_bytes,proof=proof,
            approved_recipients=approved_recipients)
        with self._transaction() as db:
            _,_,last=self._check(db)
            row=self._service_row(db,terms)
            if row is None or claim.terms_digest!=row[1]:
                raise PermissionError("No matching reserved delivery")
            if row[6]=="settled":
                if row[7]!=claim.evidence_digest:
                    raise PermissionError("Different delivery after settlement")
                return self._service_report(terms,row,replay=True)
            if row[6]!="reserved" or minute<last or minute>=row[5]:
                raise PermissionError("Escrow unavailable")
            if (db.execute("SELECT 1 FROM accounts WHERE address=?",(terms["wallet"],)).fetchone() is None
                    and db.execute("SELECT COUNT(*) FROM accounts").fetchone()[0]>=MAX_ACCOUNTS):
                raise PermissionError("Synthetic account capacity reached")
            db.execute("INSERT INTO accounts VALUES (?,?,0) ON CONFLICT(address) DO UPDATE SET balance=balance+excluded.balance",
                       (terms["wallet"],terms["amount_micro"]))
            db.execute("UPDATE service_escrows SET state='settled',evidence=? WHERE escrow=?",
                       (claim.evidence_digest,terms["escrow"]))
            db.execute("UPDATE meta SET minute=?",(minute,))
            self._check(db)
            return self._service_report(terms,self._service_row(db,terms),replay=False)

    def expire_service(self,grant,*,minute):
        """Return unused fixture funds once; settled escrows cannot be refunded."""
        terms=fs.verify_grant(grant,scope=self.scope)
        economics._integer(minute,0,tr.MAX_NONCE)
        with self._transaction() as db:
            _,_,last=self._check(db)
            row=self._service_row(db,terms)
            if row is None:
                raise PermissionError("Unknown escrow")
            if row[6]!="reserved":
                return self._service_report(terms,row,replay=True)
            if minute<last or minute<row[5]:
                raise PermissionError("Escrow not expired")
            db.execute("UPDATE accounts SET balance=balance+? WHERE address=?",(row[4],row[2]))
            db.execute("UPDATE service_escrows SET state='released' WHERE escrow=?",(terms["escrow"],))
            db.execute("UPDATE meta SET minute=?",(minute,))
            self._check(db)
            return self._service_report(terms,self._service_row(db,terms),replay=False)

    def _ai_row(self,db,terms):
        row=db.execute("SELECT quote,terms,buyer,cap,expires,state,paid,acceptance,receipt FROM ai_escrows WHERE escrow=?",
                       (terms["escrow"],)).fetchone()
        if row is not None and row[:5]!=(terms["quote"],fs.commitment(terms),rb.address(terms["buyer"]),
                                        sum(terms["caps"].values()),terms["expires"]):
            raise PermissionError("AI escrow terms changed")
        return row

    def _ai_report(self,terms,row,*,replay):
        state,paid,acceptance,receipt=row[5:]
        cap=row[3]
        held=cap if state=="reserved" else 0
        return dict(status="SYNTHETIC_AI_ESCROW_ONLY",escrow=terms["escrow"],quote=terms["quote"],
                    state=state,already_recorded=replay,held_micro=held,paid_micro=paid,
                    released_micro=cap-held-paid,acceptance_digest=acceptance,receipt_digest=receipt,
                    payment_authorized=False,activation_authorized=False,finality_verified=False)

    def reserve_ai(self,grant,*,minute,approved_auditor):
        terms=fs.verify_ai_grant(grant,scope=self.scope,approved_auditor=approved_auditor)
        economics._integer(minute,0,economics.TERM_MINUTES-1)
        cap=sum(terms["caps"].values())
        buyer=rb.address(terms["buyer"])
        with self._transaction() as db:
            _,_,last=self._check(db)
            row=self._ai_row(db,terms)
            if row is not None:
                return self._ai_report(terms,row,replay=True)
            if minute<last or not terms["issued"]<=minute<terms["expires"]:
                raise PermissionError("Stale or expired AI escrow")
            if (db.execute("SELECT 1 FROM ai_escrows WHERE quote=?",(terms["quote"],)).fetchone()
                    or db.execute("SELECT 1 FROM service_escrows WHERE escrow=?",(terms["escrow"],)).fetchone()
                    or db.execute("SELECT (SELECT COUNT(*) FROM service_escrows)+(SELECT COUNT(*) FROM ai_escrows)").fetchone()[0]>=MAX_ESCROWS):
                raise PermissionError("Duplicate AI quote or escrow capacity reached")
            if db.execute("UPDATE accounts SET balance=balance-? WHERE address=? AND balance>=?",
                          (cap,buyer,cap)).rowcount!=1:
                raise PermissionError("Insufficient synthetic available funds")
            db.execute("INSERT INTO ai_escrows(escrow,quote,terms,buyer,cap,expires,state) VALUES (?,?,?,?,?,?,'reserved')",
                       (terms["escrow"],terms["quote"],fs.commitment(terms),buyer,cap,terms["expires"]))
            db.execute("UPDATE meta SET minute=?",(minute,))
            self._check(db)
            return self._ai_report(terms,self._ai_row(db,terms),replay=False)

    def settle_ai(self,grant,receipt,*,minute,approved_auditor):
        """Only synthetic accounting of independently signed acceptance claims."""
        terms=fs.verify_ai_grant(grant,scope=self.scope,approved_auditor=approved_auditor)
        economics._integer(minute,0,economics.TERM_MINUTES-1)
        # Retained signed receipt minute is verified even on later replay.
        if type(receipt) is not dict or type(receipt.get("body")) is not dict:
            raise ValueError("Invalid AI receipt")
        receipt_minute=receipt["body"].get("minute")
        body=fs.verify_ai_receipt(receipt,terms=terms,minute=receipt_minute)
        digest=fs.commitment(body)
        with self._transaction() as db:
            _,_,last=self._check(db)
            row=self._ai_row(db,terms)
            if row is None:
                raise PermissionError("No AI reserve")
            if row[5]=="settled":
                if row[7:]!=(body["acceptance"],digest):
                    raise PermissionError("Different AI receipt after settlement")
                return self._ai_report(terms,row,replay=True)
            if row[5]!="reserved" or minute<last or minute>=row[4] or receipt_minute!=minute:
                raise PermissionError("AI reserve unavailable")
            if db.execute("SELECT 1 FROM ai_escrows WHERE acceptance=?",(body["acceptance"],)).fetchone():
                raise PermissionError("AI acceptance already consumed")
            payouts=body["payouts"]
            paid=sum(payouts.values())
            for key,amount in payouts.items():
                destination=rb.address(key)
                if (db.execute("SELECT 1 FROM accounts WHERE address=?",(destination,)).fetchone() is None
                        and db.execute("SELECT COUNT(*) FROM accounts").fetchone()[0]>=MAX_ACCOUNTS):
                    raise PermissionError("Synthetic account capacity reached")
                db.execute("INSERT INTO accounts VALUES (?,?,0) ON CONFLICT(address) DO UPDATE SET balance=balance+excluded.balance",
                           (destination,amount))
            db.execute("UPDATE accounts SET balance=balance+? WHERE address=?",(row[3]-paid,row[2]))
            db.execute("UPDATE ai_escrows SET state='settled',paid=?,acceptance=?,receipt=? WHERE escrow=?",
                       (paid,body["acceptance"],digest,terms["escrow"]))
            db.execute("UPDATE meta SET minute=?",(minute,))
            self._check(db)
            return self._ai_report(terms,self._ai_row(db,terms),replay=False)

    def expire_ai(self,grant,*,minute,approved_auditor):
        terms=fs.verify_ai_grant(grant,scope=self.scope,approved_auditor=approved_auditor)
        economics._integer(minute,0,tr.MAX_NONCE)
        with self._transaction() as db:
            _,_,last=self._check(db)
            row=self._ai_row(db,terms)
            if row is None:
                raise PermissionError("Unknown AI reserve")
            if row[5]!="reserved":
                return self._ai_report(terms,row,replay=True)
            if minute<last or minute<row[4]:
                raise PermissionError("AI reserve not expired")
            db.execute("UPDATE accounts SET balance=balance+? WHERE address=?",(row[3],row[2]))
            db.execute("UPDATE ai_escrows SET state='released' WHERE escrow=?",(terms["escrow"],))
            db.execute("UPDATE meta SET minute=?",(minute,))
            self._check(db)
            return self._ai_report(terms,self._ai_row(db,terms),replay=False)

    def submit(self,envelope,*,minute):
        value,txid,raw=tr.verify(envelope,scope=self.scope)
        economics._integer(minute,0,tr.MAX_NONCE)
        with self._transaction() as db:
            supply,burned,last=self._check(db)
            old=db.execute("SELECT body,minute FROM transfers WHERE id=?",(txid,)).fetchone()
            if old is not None:
                if old[0]!=raw:
                    raise PermissionError("Stored transaction mismatch")
                applied_minute=old[1]
                replay=True
            else:
                if minute<last or not value["issued"]<=minute<value["expires"]:
                    raise PermissionError("Stale or expired synthetic transfer")
                sender,recipient=value["sender"],value["recipient"]
                cost=value["amount"]+value["fee"]
                row=db.execute("SELECT balance,nonce FROM accounts WHERE address=?",(sender,)).fetchone()
                if row is None or row[0]<cost or row[1]!=value["nonce"]:
                    raise PermissionError("Insufficient synthetic balance or wrong nonce")
                if db.execute("SELECT COUNT(*) FROM transfers").fetchone()[0]>=MAX_TRANSFERS:
                    raise PermissionError("Synthetic review capacity reached")
                destination=db.execute("SELECT balance FROM accounts WHERE address=?",(recipient,)).fetchone()
                if destination is None and db.execute("SELECT COUNT(*) FROM accounts").fetchone()[0]>=MAX_ACCOUNTS:
                    raise PermissionError("Synthetic account capacity reached")
                db.execute("UPDATE accounts SET balance=balance-?,nonce=nonce+1 WHERE address=?",(cost,sender))
                db.execute("INSERT INTO accounts VALUES (?,?,0) ON CONFLICT(address) DO UPDATE SET balance=balance+excluded.balance",
                           (recipient,value["amount"]))
                db.execute("INSERT INTO transfers VALUES (?,?,?,?,?)",(txid,sender,value["nonce"],minute,raw))
                db.execute("UPDATE meta SET burned=?,minute=?",(burned+value["fee"],minute))
                self._check(db)
                applied_minute=minute
                replay=False
        return dict(status="SYNTHETIC_TRANSFER_RECORDED",transaction_id=txid,
                    applied_minute=applied_minute,already_recorded=replay,
                    activation_authorized=False,broadcast_allowed=False,finality_verified=False)


def main(argv):
    """Explicit private fixture file interface; no legacy ledger is opened."""
    import argparse
    import json
    import sqlite3
    from blackchpok_light.file_io import read_bytes
    parser=argparse.ArgumentParser(description=__doc__)
    modes=parser.add_subparsers(dest="mode",required=True)
    for name in ("transfer-review-init","transfer-review-balance","transfer-review-submit"):
        cmd=modes.add_parser(name)
        cmd.add_argument("--directory",type=Path,required=True)
        cmd.add_argument("--scope",required=True)
        if name=="transfer-review-init":
            cmd.add_argument("--genesis",type=Path,required=True)
            cmd.add_argument("--confirm-synthetic",action="store_true",required=True)
        elif name=="transfer-review-balance":
            cmd.add_argument("--address",required=True)
        else:
            cmd.add_argument("--file",type=Path,required=True)
            cmd.add_argument("--minute",type=int,required=True)
    args=parser.parse_args(argv)
    try:
        genesis=rb.decode(read_bytes(args.genesis,limit=8192)) if args.mode=="transfer-review-init" else None
        ledger=TransferLedgerReview(args.directory,scope=args.scope,genesis=genesis)
        if args.mode=="transfer-review-init":
            result={"status":"SYNTHETIC_LEDGER_CREATED"}
        elif args.mode=="transfer-review-balance":
            result=ledger.balance(args.address)
        else:
            result=ledger.submit(rb.decode(read_bytes(args.file,limit=8192)),minute=args.minute)
        result.update(activation_authorized=False,broadcast_allowed=False,finality_verified=False)
        print(json.dumps(result,sort_keys=True))
        return 0
    except (OSError,ValueError,TypeError,sqlite3.Error,RecursionError):
        print(json.dumps(dict(status="SYNTHETIC_OPERATION_REFUSED",activation_authorized=False,
                              broadcast_allowed=False,finality_verified=False)))
        return 2
