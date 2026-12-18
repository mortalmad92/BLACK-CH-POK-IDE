"""Bounded signed private-mesh directory, a Kademlia-style routing primitive.

Records are authenticated advertisements, NOT verified endpoint ownership,
independent operator identity, consensus membership or rewarded service.
No automatic dialing, public DHT writes, arbitrary forwarding or blockchain
mutation. Operator-supplied scope isolates each rehearsal network.
"""
from __future__ import annotations

import hashlib
import ipaddress
import re
import secrets
import struct
import time

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

from . import reward_binding as rb, transport

DOMAIN="BLACKCHPOK:PRIVATE-MESH:CONTACT:REVIEW:v1"
QUERY_DOMAIN=b"BLACKCHPOK:PRIVATE-MESH:REPLY:REVIEW:v1\0"
FIND=b"BCF1"
PUBLISH=b"BCP1"
GET=b"BCG1"
MAX_CHECKPOINT_BYTES=64*1024
MAX_TTL=600
MAX_RECORDS=256
MAX_RESULTS=8
MAX_RECORD_BYTES=2048
MAX_REPLY_BYTES=8192
MAX_LOOKUP_QUERIES=16
MAX_LOOKUP_SECONDS=15
ROLES=frozenset(("directory","chain-review","compute-review"))
FIELDS={"domain","scope","public","host","port","roles","issued","expires","signature"}


def _clock(value):
    if type(value) is not int or not 0<=value<2**63-MAX_TTL:
        raise ValueError("Invalid directory clock")
    return value


def _endpoint(host,port):
    if type(host) is not str or "%" in host:
        raise ValueError("Expected canonical private IP")
    ip=ipaddress.ip_address(host)
    # Do not accept public or multicast endpoints in this rehearsal.
    if str(ip)!=host or ip.is_unspecified or ip.is_multicast:
        raise ValueError("Invalid directory address")
    transport._validate_endpoint(host,port,bind=True)
    if type(port) is not int or not 1<=port<=65535:
        raise ValueError("Invalid advertised port")
    return host,port


def _body(value,*,scope,now):
    if type(value) is not dict or set(value)!=FIELDS:
        raise ValueError("Invalid contact fields")
    if (value["domain"]!=DOMAIN or not rb._hex(scope,64) or value["scope"]!=scope
            or not rb._hex(value["public"],64) or not rb._hex(value["signature"],128)):
        raise ValueError("Invalid contact scope or identity")
    _endpoint(value["host"],value["port"])
    roles=value["roles"]
    if (type(roles) is not list or not 1<=len(roles)<=len(ROLES)
            or any(type(role) is not str or role not in ROLES for role in roles)
            or roles!=sorted(set(roles))):
        raise ValueError("Invalid roles")
    issued,expires=_clock(value["issued"]),_clock(value["expires"])
    if not issued<=_clock(now)<expires or not 1<=expires-issued<=MAX_TTL:
        raise ValueError("Expired or future contact")
    return {k:v for k,v in value.items() if k!="signature"}


def sign_contact(key,*,scope,host,port,roles,now,ttl=300):
    if type(ttl) is not int or not 1<=ttl<=MAX_TTL:
        raise ValueError("Invalid contact lifetime")
    body={"domain":DOMAIN,"scope":scope,"public":rb.public_hex(key),"host":host,
          "port":port,"roles":sorted(set(roles)),"issued":_clock(now),"expires":now+ttl}
    value=dict(body,signature=key.sign(rb.canonical(body)).hex())
    _body(value,scope=scope,now=now)
    return value


def verify_contact(value,*,scope,now):
    body=_body(value,scope=scope,now=now)
    Ed25519PublicKey.from_public_bytes(bytes.fromhex(body["public"])).verify(
        bytes.fromhex(value["signature"]),rb.canonical(body))
    return dict(body,roles=list(body["roles"]),signature=value["signature"])


class Directory:
    """Fixed-capacity in-memory XOR-distance table, synchronized per operation."""
    def __init__(self,scope,*,clock=lambda:int(time.time())):
        if not rb._hex(scope,64) or not callable(clock):
            raise ValueError("Explicit private mesh scope required")
        self.scope=scope
        self.clock=clock
        self._records={}
        self._checkpoint=None
        import threading
        self._lock=threading.RLock()

    def load_public_checkpoint(self,body,*,expected_sha256):
        """Only explicit local public data. Never accept remote cache writes.

        The expected digest must originate from a trusted Chain verification
        layer. Hash equality alone is NOT consensus or finality validation.
        """
        if (type(body) is not bytes or not 1<=len(body)<=MAX_CHECKPOINT_BYTES
                or not rb._hex(expected_sha256,64)
                or hashlib.sha256(body).hexdigest()!=expected_sha256):
            raise ValueError("Invalid public checkpoint commitment")
        with self._lock:
            self._checkpoint=(expected_sha256,body)

    def checkpoint(self,digest):
        with self._lock:
            if not rb._hex(digest,64) or self._checkpoint is None or self._checkpoint[0]!=digest:
                raise PermissionError("Checkpoint unavailable")
            return self._checkpoint[1]

    def _prune(self,now):
        self._records={key:value for key,value in self._records.items()
                       if value["issued"]<=now<value["expires"]}

    def publish(self,value):
        with self._lock:
            now=_clock(self.clock())
            record=verify_contact(value,scope=self.scope,now=now)
            self._prune(now)
            public=record["public"]
            old=self._records.get(public)
            if old is not None and record["issued"]<=old["issued"]:
                if record==old:
                    return False
                raise PermissionError("Stale or conflicting contact")
            if old is None and len(self._records)>=MAX_RECORDS:
                raise PermissionError("Directory full")
            self._records[public]=record
            return True

    def nearest(self,target):
        if not rb._hex(target,64):
            raise ValueError("Invalid target")
        import heapq
        with self._lock:
            self._prune(_clock(self.clock()))
            target=int(target,16)
            ordered=heapq.nsmallest(MAX_RESULTS,self._records.values(),
                       key=lambda record:(int(record["public"],16)^target,record["public"]))
            return [dict(value,roles=list(value["roles"])) for value in ordered]


def _read_frame(sock,limit,deadline):
    size=struct.unpack("!I",transport._read_exact(sock,4,deadline=deadline))[0]
    if not 1<=size<=limit:
        raise ValueError("Invalid directory frame length")
    return transport._read_exact(sock,size,deadline=deadline)


def _reply_message(op,nonce,body):
    return QUERY_DOMAIN+op+nonce+hashlib.sha256(body).digest()


def handle(sock,header,key,directory,deadline):
    op,nonce=header[:4],header[4:]
    if op==GET:
        context=transport._read_exact(sock,64,deadline=deadline)
        scope,digest=context[:32].hex(),context[32:].hex()
        if scope!=directory.scope:
            raise PermissionError("Checkpoint scope mismatch")
        body=directory.checkpoint(digest)
        sock.settimeout(transport._remaining(deadline))
        sock.sendall(struct.pack("!I",len(body))+body+
                     key.sign(_reply_message(op,nonce,context+body)))
        return
    if op==FIND:
        target=transport._read_exact(sock,32,deadline=deadline).hex()
        report={"scope":directory.scope,"records":directory.nearest(target),
                "activation_authorized":False}
    elif op==PUBLISH:
        raw=_read_frame(sock,MAX_RECORD_BYTES,deadline)
        value=rb.decode(raw)
        inserted=directory.publish(value)
        report={"scope":directory.scope,"accepted":True,"inserted":inserted,
                "contact_sha256":hashlib.sha256(rb.canonical(value)).hexdigest(),
                "activation_authorized":False}
    else:
        raise ValueError("Unsupported directory operation")
    body=rb.canonical(report)
    if len(body)>MAX_REPLY_BYTES:
        raise ValueError("Directory response too large")
    sock.settimeout(transport._remaining(deadline))
    sock.sendall(struct.pack("!I",len(body))+body+key.sign(_reply_message(op,nonce,body)))


def _exchange(host,port,public,*,scope,op,payload,deadline=None):
    if not rb._hex(public,64) or not rb._hex(scope,64):
        raise ValueError("Pinned directory identity and scope required")
    host,port=_endpoint(host,port)
    nonce=secrets.token_bytes(32)
    local_deadline=time.monotonic()+transport.TIMEOUT
    deadline=local_deadline if deadline is None else min(local_deadline,deadline)
    with transport._connect_deadline(host,port,deadline) as sock:
        sock.settimeout(transport._remaining(deadline))
        sock.sendall(op+nonce+payload)
        body=_read_frame(sock,MAX_REPLY_BYTES,deadline)
        signature=transport._read_exact(sock,64,deadline=deadline)
        Ed25519PublicKey.from_public_bytes(bytes.fromhex(public)).verify(
            signature,_reply_message(op,nonce,body))
        transport._remaining(deadline)
    # rb.decode limits documents to 8 KiB; eight bounded contacts fit below it.
    value=rb.decode(body)
    if value.get("scope")!=scope or value.get("activation_authorized") is not False:
        raise PermissionError("Directory scope mismatch")
    return value


def find(host,port,public,*,scope,target,now=None,deadline=None):
    if not rb._hex(target,64):
        raise ValueError("Invalid target")
    result=_exchange(host,port,public,scope=scope,op=FIND,payload=bytes.fromhex(target),deadline=deadline)
    records=result.get("records")
    if (set(result)!={"scope","records","activation_authorized"} or type(records) is not list
            or len(records)>MAX_RESULTS):
        raise ValueError("Invalid directory response")
    now=int(time.time()) if now is None else now
    verified=[verify_contact(value,scope=scope,now=now) for value in records]
    if len({value["public"] for value in verified})!=len(verified):
        raise ValueError("Duplicate directory record")
    return verified


def publish(host,port,public,*,scope,contact,now=None):
    now=int(time.time()) if now is None else now
    value=verify_contact(contact,scope=scope,now=now)
    body=rb.canonical(value)
    if len(body)>MAX_RECORD_BYTES:
        raise ValueError("Contact too large")
    result=_exchange(host,port,public,scope=scope,op=PUBLISH,
                     payload=struct.pack("!I",len(body))+body)
    if (set(result)!={"scope","accepted","inserted","contact_sha256","activation_authorized"}
            or result["accepted"] is not True or type(result["inserted"]) is not bool
            or result["contact_sha256"]!=hashlib.sha256(body).hexdigest()):
        raise PermissionError("Publication not acknowledged")
    return result


def checkpoint_transcript(host,port,public,*,scope,expected_sha256,nonce,deadline=None):
    """Return exact response bytes and signature for a scoped challenge."""
    if (not all(rb._hex(v,64) for v in (public,scope,expected_sha256))
            or type(nonce) is not bytes or len(nonce)!=32):
        raise ValueError("Pinned peer, scope, digest and nonce required")
    host,port=_endpoint(host,port)
    context=bytes.fromhex(scope+expected_sha256)
    local_deadline=time.monotonic()+transport.TIMEOUT
    deadline=local_deadline if deadline is None else min(local_deadline,deadline)
    with transport._connect_deadline(host,port,deadline) as sock:
        sock.settimeout(transport._remaining(deadline))
        sock.sendall(GET+nonce+context)
        body=_read_frame(sock,MAX_CHECKPOINT_BYTES,deadline)
        signature=transport._read_exact(sock,64,deadline=deadline)
        Ed25519PublicKey.from_public_bytes(bytes.fromhex(public)).verify(
            signature,_reply_message(GET,nonce,context+body))
        transport._remaining(deadline)
    if hashlib.sha256(body).hexdigest()!=expected_sha256:
        raise PermissionError("Checkpoint bytes differ from trusted digest")
    return body,signature


def fetch_checkpoint(host,port,public,*,scope,expected_sha256):
    """Read immutable public data from a pinned peer, verify both commitments."""
    body,_=checkpoint_transcript(host,port,public,scope=scope,
                        expected_sha256=expected_sha256,nonce=secrets.token_bytes(32))
    return body


def validate_recovery_roster(value):
    """Operator-approved endpoints only; a remote hint cannot add a dial target."""
    if type(value) is not dict or set(value)!={"peers"} or type(value["peers"]) is not list or not 1<=len(value["peers"])<=4:
        raise ValueError("Expected one to four explicitly admitted recovery peers")
    result=[]
    identities=set()
    endpoints=set()
    for row in value["peers"]:
        if type(row) is not dict or set(row)!={"public","host","port"} or not rb._hex(row["public"],64):
            raise ValueError("Invalid recovery peer")
        endpoint=_endpoint(row["host"],row["port"])
        if row["public"] in identities or endpoint in endpoints:
            raise PermissionError("Recovery peers must have distinct identities and endpoints")
        identities.add(row["public"])
        endpoints.add(endpoint)
        result.append(dict(public=row["public"],host=endpoint[0],port=endpoint[1]))
    return tuple(result)


def recover_checkpoint(roster,*,scope,expected_sha256,stop=lambda:False):
    """Try independent pinned paths within a finite budget. No untrusted state adoption."""
    if not all(rb._hex(v,64) for v in (scope,expected_sha256)) or not callable(stop):
        raise ValueError("Independent checkpoint commitment required")
    peers=validate_recovery_roster(roster)
    deadline=time.monotonic()+12
    attempts=0
    for peer in peers:
        if stop() or time.monotonic()>=deadline:
            break
        attempts+=1
        try:
            body,_=checkpoint_transcript(peer["host"],peer["port"],peer["public"],
                scope=scope,expected_sha256=expected_sha256,nonce=secrets.token_bytes(32),deadline=deadline)
            return body,{"attempted":attempts,"failed":attempts-1,"status":"PINNED_CHECKPOINT_RECOVERED",
                         "finality_verified":False}
        except (OSError,ValueError,TypeError,InvalidSignature,RecursionError):
            continue
    raise PermissionError("No approved recovery path returned the pinned checkpoint")


def checkpoint_cli(argv):
    """Shared offline-approved public checkpoint download for Chain/Light Node."""
    import argparse
    import json
    from pathlib import Path
    from .file_io import publish_new
    parser=argparse.ArgumentParser(prog="checkpoint-fetch")
    parser.add_argument("--host",required=True)
    parser.add_argument("--port",type=int,required=True)
    parser.add_argument("--public",required=True)
    parser.add_argument("--scope",required=True)
    parser.add_argument("--sha256",required=True)
    parser.add_argument("--output",type=Path,required=True)
    args=parser.parse_args(argv)
    try:
        body=fetch_checkpoint(args.host,args.port,args.public,scope=args.scope,
                              expected_sha256=args.sha256)
        publish_new(args.output,body)
        status="PUBLIC_CHECKPOINT_HASH_VERIFIED"
        code=0
    except (OSError,ValueError,TypeError,InvalidSignature):
        status="CHECKPOINT_FETCH_REFUSED"
        code=2
    print(json.dumps({"status":status,"finality_verified":False,
                      "reward_eligible":False,"activation_authorized":False}))
    return code


def iterative_find(*,scope,target,seeds,admitted,query_limit=8,stop=lambda:False):
    """Bounded multi-hop lookup using an operator-approved exact endpoint roster.

    Signed advertisements alone never authorize dialing a private endpoint.
    Only explicit admitted (public key, IP, port) tuples may be contacted.
    Returns verified hints, not proof of node admission, routing completeness,
    useful service, or finality. No background requests survive this call.
    """
    if (not rb._hex(scope,64) or not rb._hex(target,64)
            or type(query_limit) is not int or not 1<=query_limit<=MAX_LOOKUP_QUERIES
            or type(seeds) not in (list,tuple) or not 1<=len(seeds)<=MAX_LOOKUP_QUERIES
            or type(admitted) not in (list,tuple) or not 1<=len(admitted)<=MAX_LOOKUP_QUERIES
            or not callable(stop)):
        raise ValueError("Invalid bounded lookup configuration")
    roster={}
    for entry in admitted:
        if type(entry) is not dict or set(entry)!={"public","host","port"}:
            raise ValueError("Expected exact endpoint roster")
        public=entry["public"]
        if not rb._hex(public,64) or public in roster:
            raise ValueError("Invalid or duplicate roster identity")
        roster[public]=_endpoint(entry["host"],entry["port"])
    if len(set(roster.values()))!=len(roster):
        raise ValueError("Duplicate roster endpoint")
    pending=set()
    for public in seeds:
        if not rb._hex(public,64) or public not in roster or public in pending:
            raise ValueError("Seed not uniquely admitted")
        pending.add(public)
    target_int=int(target,16)
    distance=lambda public:(int(public,16)^target_int,public)
    visited=set()
    hints={}
    failed=0
    deadline=time.monotonic()+MAX_LOOKUP_SECONDS
    while pending and len(visited)<query_limit and not stop() and time.monotonic()<deadline:
        public=min(pending,key=distance)
        pending.remove(public)
        visited.add(public)
        host,port=roster[public]
        try:
            records=find(host,port,public,scope=scope,target=target,deadline=deadline)
        except (OSError,ValueError,TypeError,InvalidSignature,RecursionError):
            failed+=1
            continue
        for record in records:
            key=record["public"]
            previous=hints.get(key)
            if previous is None or record["issued"]>previous["issued"]:
                hints[key]=record
            # A signed but unadmitted endpoint is a hint only.
            if ("directory" in record["roles"] and key not in visited
                    and roster.get(key)==(record["host"],record["port"])):
                pending.add(key)
    now=int(time.time())
    records=[record for record in hints.values() if record["issued"]<=now<record["expires"]]
    records.sort(key=lambda record:distance(record["public"]))
    return {"status":"ITERATIVE_DIRECTORY_HINTS","scope":scope,"target":target,
            "records":records[:MAX_RESULTS],"attempted":len(visited),"failed":failed,
            "budget_exhausted":bool(pending and (len(visited)>=query_limit or time.monotonic()>=deadline)),
            "canceled":bool(stop()),"activation_authorized":False,"reward_eligible":False}


def lookup_cli(argv):
    import argparse
    import json
    from pathlib import Path
    from .file_io import read_bytes
    parser=argparse.ArgumentParser(prog="mesh-lookup")
    parser.add_argument("--scope",required=True)
    parser.add_argument("--target",required=True)
    parser.add_argument("--roster",type=Path,required=True)
    parser.add_argument("--seed",action="append",required=True)
    parser.add_argument("--queries",type=int,default=8)
    args=parser.parse_args(argv)
    try:
        roster=rb.decode(read_bytes(args.roster,limit=8192))
        if set(roster)!={"admitted"}:
            raise ValueError("Invalid roster document")
        report=iterative_find(scope=args.scope,target=args.target,seeds=args.seed,
                              admitted=roster["admitted"],query_limit=args.queries)
    except (OSError,ValueError,TypeError,InvalidSignature,RecursionError):
        print(json.dumps({"status":"LOOKUP_REFUSED","activation_authorized":False}))
        return 2
    # Diagnostics do not print peer endpoints. Internal lookup still needs
    # explicit private test addresses, and is not an anonymity protocol.
    report["record_count"]=len(report.pop("records"))
    print(json.dumps(report,sort_keys=True))
    return 0
