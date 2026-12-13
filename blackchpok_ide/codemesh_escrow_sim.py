# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: ECON-02/04 synthetic-only accounting invariant and exact reservation identity.
"""Isolated synthetic escrow simulator; NEVER connects to CHPOK wallets.

SQLite transactions model reserve/settle/release with integer fixture units.
No consensus/finality, no external transfers, no issuance, no production
activation. Trusted local journal and service auditor are review assumptions.
The journal and this database are separate: no distributed atomicity claim.
"""
from __future__ import annotations

from contextlib import contextmanager
from dataclasses import asdict
import sqlite3
from time import time

from .codemesh_protocol import canonical, commitment, digest_value, integer
from .compute_market import CAP_MICRO
from .codemesh_payment_contract import (
    SuccessTerms, AcceptanceClaims, valid_signature, control_message,
)
from .codemesh_journal import PieceJournal

MAX_ACCOUNTS=4096
MAX_RESERVATIONS=8192


class SyntheticEscrow:
    def __init__(self,path,*,scope,initial_balances,auditors,clock=time):
        self.path=str(path)
        self.scope=digest_value(scope)
        if not callable(clock):
            raise ValueError("Expected local simulation clock")
        self.clock=clock
        if type(initial_balances) is not dict or not 1<=len(initial_balances)<=MAX_ACCOUNTS:
            raise ValueError("Explicit synthetic account fixtures required")
        balances={digest_value(k):integer(v,0,CAP_MICRO) for k,v in initial_balances.items()}
        if sum(balances.values())>CAP_MICRO:
            raise ValueError("Synthetic supply limit exceeded")
        self.accounts=frozenset(balances)
        if type(auditors) not in (tuple,list,set,frozenset) or not 1<=len(auditors)<=MAX_ACCOUNTS:
            raise ValueError("Invalid synthetic auditor registry")
        self.auditors=frozenset(digest_value(k) for k in auditors)
        if not self.auditors or len(self.auditors)>MAX_ACCOUNTS:
            raise ValueError("Explicit synthetic service auditor registry required")
        self.supply=sum(balances.values())
        config=commitment("synthetic-escrow-config-v1",
                          [self.scope,sorted(balances.items()),sorted(self.auditors)])
        self.config=config
        with self._db() as db:
            tables={r[0] for r in db.execute("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")}
            if tables and "simulation_meta" not in tables:
                raise ValueError("Refusing non-simulator database")
            db.execute("""CREATE TABLE IF NOT EXISTS simulation_meta (
                id INTEGER PRIMARY KEY CHECK(id=1), config TEXT NOT NULL,
                supply INTEGER NOT NULL, highwater INTEGER NOT NULL)""")
            db.execute("""CREATE TABLE IF NOT EXISTS simulation_accounts (
                key TEXT PRIMARY KEY, available INTEGER NOT NULL CHECK(available>=0))""")
            db.execute("""CREATE TABLE IF NOT EXISTS simulation_reservations (
                id TEXT PRIMARY KEY, manifest TEXT NOT NULL UNIQUE, buyer TEXT NOT NULL,
                terms BLOB NOT NULL, cap INTEGER NOT NULL, deadline INTEGER NOT NULL,
                state TEXT NOT NULL, paid INTEGER NOT NULL DEFAULT 0,
                binding TEXT, receipt TEXT, consents BLOB NOT NULL, claims BLOB)""")
            row=db.execute("SELECT config,supply FROM simulation_meta WHERE id=1").fetchone()
            if row is None:
                db.execute("INSERT INTO simulation_meta VALUES (1,?,?,0)",(config,sum(balances.values())))
                db.executemany("INSERT INTO simulation_accounts VALUES (?,?)",balances.items())
            elif row!=(config,sum(balances.values())):
                raise ValueError("Synthetic ledger configuration changed")
            self._invariant(db)

    @contextmanager
    def _db(self):
        db=sqlite3.connect(self.path,timeout=2,isolation_level=None)
        try:
            db.execute("PRAGMA trusted_schema=OFF")
            db.execute("PRAGMA synchronous=FULL")
            db.execute("BEGIN IMMEDIATE")
            yield db
            db.commit()
        except BaseException:
            db.rollback()
            raise
        finally:
            db.close()

    def _now(self,db):
        now=integer(int(self.clock()),0,2**63-1)
        last=db.execute("SELECT highwater FROM simulation_meta WHERE id=1").fetchone()[0]
        if now<last:
            raise ValueError("Synthetic clock rollback")
        db.execute("UPDATE simulation_meta SET highwater=? WHERE id=1",(now,))
        return now

    def _invariant(self,db):
        rows=db.execute("SELECT id,config,supply FROM simulation_meta LIMIT 2").fetchall()
        if rows!=[(1,self.config,self.supply)]:
            raise ValueError("Synthetic ledger metadata changed")
        supply=self.supply
        accounts=db.execute("SELECT key,available FROM simulation_accounts LIMIT ?",(MAX_ACCOUNTS+1,)).fetchall()
        if len(accounts)!=len(self.accounts) or {key for key,_ in accounts}!=self.accounts:
            raise ValueError("Synthetic account registry changed")
        for _,amount in accounts:
            integer(amount,0,supply)
        if db.execute("SELECT COUNT(*) FROM simulation_reservations").fetchone()[0]>MAX_RESERVATIONS:
            raise ValueError("Synthetic reservation capacity exceeded")
        if db.execute("SELECT 1 FROM simulation_reservations WHERE state NOT IN ('reserved','disputed','settled','released') OR paid<0 OR paid>cap OR cap<0 OR (state!='settled' AND paid!=0) LIMIT 1").fetchone():
            raise ValueError("Invalid synthetic reservation state")
        available=db.execute("SELECT COALESCE(SUM(available),0) FROM simulation_accounts").fetchone()[0]
        held=db.execute("SELECT COALESCE(SUM(cap),0) FROM simulation_reservations WHERE state IN ('reserved','disputed')").fetchone()[0]
        if available+held!=supply:
            raise ValueError("Synthetic supply conservation failed")

    def _terms(self,terms):
        if (type(terms) is not SuccessTerms or terms.scope!=self.scope
                or terms.buyer not in self.accounts or terms.service_auditor not in self.auditors
                or any(s.key not in self.accounts for s in terms.shares)):
            raise PermissionError("Terms outside local synthetic registry")
        return terms

    def _row(self,db,terms):
        row=db.execute("SELECT terms,state,paid,binding,receipt,claims FROM simulation_reservations WHERE id=?",
                       (terms.digest,)).fetchone()
        self._invariant(db)
        if row is not None and row[0]!=canonical(asdict(terms)):
            raise ValueError("Stored terms mismatch")
        if row is not None:
            identity=db.execute("SELECT manifest,buyer,cap,deadline FROM simulation_reservations WHERE id=?",(terms.digest,)).fetchone()
            if identity!=(terms.manifest,terms.buyer,terms.cap_micro,terms.deadline):
                raise ValueError("Stored reservation identity changed")
        return row

    def _report(self,terms,row):
        if row is None:
            return None
        _,state,paid,binding,receipt,_=row
        if state=="settled":
            if paid!=terms.amount or receipt!=commitment("synthetic-settlement-receipt-v1",[self.scope,terms.digest,digest_value(binding),paid]):
                raise ValueError("Invalid synthetic settlement receipt")
        elif paid!=0 or binding is not None or receipt is not None:
            raise ValueError("Unexpected synthetic settlement fields")
        held=terms.cap_micro if state in ("reserved","disputed") else 0
        return {"reservation":terms.digest,"state":state,"synthetic_paid_micro":paid,
                "synthetic_held_micro":held,
                "synthetic_released_micro":terms.cap_micro-held-paid,
                "binding":binding,"receipt":receipt,"simulation":True,
                "spend_authorized":False,"activation_authorized":False,"chain_finality":False}

    def reserve(self,terms,manifest,signatures):
        self._terms(terms)
        if not terms.matches(manifest) or not terms.consents(signatures):
            raise PermissionError("Frozen terms or consent invalid")
        with self._db() as db:
            now=self._now(db)
            row=self._row(db,terms)
            if row is not None:
                return self._report(terms,row)
            if now>=terms.deadline:
                raise ValueError("Expired terms")
            if db.execute("SELECT 1 FROM simulation_reservations WHERE manifest=?",(terms.manifest,)).fetchone():
                raise ValueError("Manifest already reserved")
            if db.execute("SELECT COUNT(*) FROM simulation_reservations").fetchone()[0]>=MAX_RESERVATIONS:
                raise ValueError("Simulation capacity exhausted")
            result=db.execute("""UPDATE simulation_accounts SET available=available-?
                WHERE key=? AND available>=?""",(terms.cap_micro,terms.buyer,terms.cap_micro))
            if result.rowcount!=1:
                raise ValueError("Insufficient synthetic available balance")
            db.execute("""INSERT INTO simulation_reservations
                (id,manifest,buyer,terms,cap,deadline,state,consents) VALUES (?,?,?,?,?,?,'reserved',?)""",
                (terms.digest,terms.manifest,terms.buyer,canonical(asdict(terms)),terms.cap_micro,terms.deadline,canonical(signatures)))
            self._invariant(db)
            return self._report(terms,self._row(db,terms))

    def settle(self,terms,journal,delivery,final_tree,evidence,claims):
        """Model payment only if current journal + signed claims agree.

        Cross-database race/failure reconciliation remains a production gate.
        A repeated identical claim returns the previous simulated receipt,
        without a second debit/credit, even after expiration.
        """
        self._terms(terms)
        if (type(journal) is not PieceJournal or not terms.matches(journal.manifest)
                or type(claims) is not AcceptanceClaims or claims.terms!=terms.digest):
            raise PermissionError("Invalid synthetic settlement scope")
        with self._db() as db:
            now=self._now(db)
            row=self._row(db,terms)
            if row is None:
                raise ValueError("No reservation")
            if row[1]=="settled":
                if row[3]!=claims.binding or row[5]!=canonical(asdict(claims)):
                    raise ValueError("Different binding after settlement")
                # This is a read-only idempotent result, not another authorization.
                return self._report(terms,row)
            if row[1]!="reserved" or now>=terms.deadline:
                raise ValueError("Reservation not available for settlement")
            binding=journal.synthetic_group_binding(delivery,final_tree,evidence)
            if binding is None or not claims.verify(terms,binding,now):
                raise PermissionError("Current quality/service/delivery evidence required")
            # Recheck expiration after journal validation. No live clock or
            # filesystem atomicity guarantee is implied by this simulator.
            now=self._now(db)
            if now>=min(terms.deadline,binding.expires_at):
                raise ValueError("Evidence expired")
            for share in terms.shares:
                db.execute("UPDATE simulation_accounts SET available=available+? WHERE key=?",
                           (share.micro,share.key))
            db.execute("UPDATE simulation_accounts SET available=available+? WHERE key=?",
                       (terms.cap_micro-terms.amount,terms.buyer))
            receipt=commitment("synthetic-settlement-receipt-v1",
                               [self.scope,terms.digest,binding.digest,terms.amount])
            db.execute("""UPDATE simulation_reservations SET state='settled',paid=?,binding=?,receipt=?,claims=?
                WHERE id=? AND state='reserved'""",(terms.amount,binding.digest,receipt,canonical(asdict(claims)),terms.digest))
            self._invariant(db)
            return self._report(terms,self._row(db,terms))

    def _release(self,db,terms):
        db.execute("UPDATE simulation_accounts SET available=available+? WHERE key=?",
                   (terms.cap_micro,terms.buyer))
        db.execute("UPDATE simulation_reservations SET state='released' WHERE id=?",(terms.digest,))
        self._invariant(db)
        return self._report(terms,self._row(db,terms))

    def cancel(self,terms,signature):
        self._terms(terms)
        if not valid_signature(terms.buyer,control_message(terms,"cancel"),signature):
            raise PermissionError("Buyer cancellation signature required")
        with self._db() as db:
            self._now(db)
            row=self._row(db,terms)
            if row is None:
                raise ValueError("No reservation")
            if row[1]=="released":
                return self._report(terms,row)
            if row[1]!="reserved":
                raise ValueError("Cannot cancel settled or disputed work")
            return self._release(db,terms)

    def dispute(self,terms,actor,signature):
        """Freeze until expiry; no production arbitration implementation."""
        self._terms(terms)
        if (actor not in {terms.buyer}|{s.key for s in terms.shares}
                or not valid_signature(actor,control_message(terms,"dispute"),signature)):
            raise PermissionError("Authorized participant signature required")
        with self._db() as db:
            now=self._now(db)
            row=self._row(db,terms)
            if row is None or row[1] not in ("reserved","disputed") or now>=terms.deadline:
                raise ValueError("No active reservation to dispute")
            db.execute("UPDATE simulation_reservations SET state='disputed' WHERE id=?",(terms.digest,))
            return self._report(terms,self._row(db,terms))

    def expire(self,terms):
        self._terms(terms)
        with self._db() as db:
            now=self._now(db)
            row=self._row(db,terms)
            if row is None:
                raise ValueError("No reservation")
            if row[1] in ("reserved","disputed") and now>=terms.deadline:
                return self._release(db,terms)
            return self._report(terms,row)

    def status(self,terms):
        self._terms(terms)
        with self._db() as db:
            now=self._now(db)
            row=self._row(db,terms)
            report=self._report(terms,row)
            if report is not None:
                report["synthetic_dispatch_eligible"]=(row[1]=="reserved" and now<terms.deadline)
            return report

    def balances(self):
        """Read synthetic fixture balances, not a wallet API."""
        with self._db() as db:
            self._invariant(db)
            return dict(db.execute("SELECT key,available FROM simulation_accounts"))
