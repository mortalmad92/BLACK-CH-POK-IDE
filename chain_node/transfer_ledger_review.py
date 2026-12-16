"""Private SQLite synthetic wallet ledger; no live balances, RPC or minting.

The operator provides one bounded fixture genesis allocation on creation.
Fees are removed from the synthetic balance, not paid or reissued.
No network, legacy ledger, consensus or actual chain finality is involved.
"""
import os
import stat
import hashlib
from pathlib import Path
from reward_registry import RewardRegistry
from blackchpok_light import reward_binding as rb, economics, transfer_review as tr

NAME="synthetic-transfer-review.sqlite"
MAX_ACCOUNTS=4096
MAX_TRANSFERS=10000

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
                db.executemany("INSERT INTO accounts VALUES (?,?,0)",sorted(initial.items()))
            self._check(db)

    def _check(self,db):
        tables={r[0] for r in db.execute("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")}
        if tables!={"meta","accounts","transfers"}:
            raise ValueError("Invalid synthetic ledger schema")
        rows=db.execute("SELECT scope,supply,burned,minute FROM meta LIMIT 2").fetchall()
        if len(rows)!=1 or rows[0][0]!=self.scope:
            raise PermissionError("Synthetic scope mismatch")
        _,supply,burned,minute=rows[0]
        economics._integer(supply,1,economics.CAP)
        economics._integer(burned,0,supply)
        economics._integer(minute,0,tr.MAX_NONCE)
        count,total=db.execute("SELECT COUNT(*),COALESCE(SUM(balance),0) FROM accounts").fetchone()
        if count>MAX_ACCOUNTS or total+burned!=supply:
            raise PermissionError("Synthetic supply invariant failed")
        return supply,burned,minute

    def balance(self,address):
        address=tr.address(address)
        with self._transaction() as db:
            self._check(db)
            row=db.execute("SELECT balance,nonce FROM accounts WHERE address=?",(address,)).fetchone()
        balance,nonce=row or (0,0)
        return dict(status="SYNTHETIC_BALANCE_ONLY",address=address,scope=self.scope,
                    balance_micro=balance,next_nonce=nonce,activation_authorized=False)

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
