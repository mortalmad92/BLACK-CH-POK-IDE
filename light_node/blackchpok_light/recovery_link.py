"""Dedicated owner-approved recovery exchange over existing hybrid channels.

No listener/dialer; caller provisions distinct authenticated node identities.
PUT/GET/REMOVE are the only operations. No generic filesystem/proxy API.
The owner retains the commitment before dispatch; acknowledgements prove
receipt by a channel peer, not durable storage or physical independence.
"""
import time
from . import recovery_capsule as cap
from .review_channel import _Channel
from .review_wire import _deadline

KIND="RECOVERY_ENVELOPE"
PUT=b"P"
GET=b"G"
REMOVE=b"D"
ACK=b"A"
DATA=b"R"
REFUSE=b"X"

def serve_once(channel,vault,*,deadline):
    if not isinstance(channel,_Channel) or not isinstance(vault,cap.VolatileVault) or channel.scope!=vault.scope:
        raise PermissionError("Authenticated recovery scope required")
    request=channel.receive(KIND,deadline=deadline)
    try:
        if request[:1]==PUT:
            answer=ACK+bytes.fromhex(vault.put(channel.peer,request[1:]))
        elif request[:1] in (GET,REMOVE) and len(request)==65:
            handle,expected=request[1:33].hex(),request[33:].hex()
            if request[:1]==GET:
                answer=DATA+vault.get(channel.peer,handle,expected)
            else:
                vault.remove(channel.peer,handle,expected)
                answer=ACK+bytes.fromhex(expected)
        else:
            raise ValueError("Unsupported recovery request")
    except (ValueError,PermissionError):
        answer=REFUSE
    channel.send(KIND,answer,deadline=deadline)

def _channels(channels,scope,owner):
    if type(channels) not in (tuple,list) or not 1<=len(channels)<=2:
        raise ValueError("One or two explicitly selected replicas required")
    if any(not isinstance(ch,_Channel) or ch.scope!=scope or ch.local!=owner or ch.peer==owner for ch in channels):
        raise PermissionError("Replica identity or scope mismatch")
    if len({ch.peer for ch in channels})!=len(channels):
        raise PermissionError("Duplicate recovery peer")
    return tuple(channels)

def _exchange(ch,request,deadline,*,remaining_paths):
    # Partition the overall deadline so one failed path cannot consume the
    # whole recovery window. Never silently retry external effects.
    now=time.monotonic()
    if now>=deadline:
        raise TimeoutError("Recovery deadline exhausted")
    # Reserve a fair share for each remaining path, even for short budgets.
    end=now+min(4,(deadline-now)/remaining_paths)
    ch.send(KIND,request,deadline=end)
    return ch.receive(KIND,deadline=end)

def replicate(channels,record,*,scope,owner,expected_digest,now,deadline):
    cap.inspect(record,now=now)
    if cap.digest(record)!=expected_digest:
        raise PermissionError("Persisted owner commitment required")
    selected=_channels(channels,scope,owner)
    ack=[]
    deadline=_deadline(deadline)
    for index,ch in enumerate(selected):
        try:
            if _exchange(ch,PUT+record,deadline,remaining_paths=len(selected)-index)==ACK+bytes.fromhex(expected_digest):
                ack.append(ch.peer)
        except (OSError,ValueError,PermissionError):
            ch.close()
    return {"status":"TWO_REPLICAS_ACKNOWLEDGED" if len(ack)==2 else "DEGRADED",
            "acknowledged":tuple(ack),"durable":False,"automatic_resume":False}

def recover(channels,*,scope,owner,handle,generation,expected_digest,key,now,deadline):
    selected=_channels(channels,scope,owner)
    request=GET+cap._hex(handle)+cap._hex(expected_digest)
    deadline=_deadline(deadline)
    for index,ch in enumerate(selected):
        try:
            reply=_exchange(ch,request,deadline,remaining_paths=len(selected)-index)
            if reply[:1]!=DATA:
                continue
            record=reply[1:]
            payload=cap.restore(record,key=key,scope=scope,owner=owner,handle=handle,
                                generation=generation,expected_digest=expected_digest,now=now)
            return payload,record,ch.peer
        except (OSError,ValueError,PermissionError):
            ch.close()
    raise PermissionError("No authenticated replica matches durable owner commitment")

def remove(channels,*,scope,owner,handle,expected_digest,deadline):
    selected=_channels(channels,scope,owner)
    request=REMOVE+cap._hex(handle)+cap._hex(expected_digest)
    removed=[]
    deadline=_deadline(deadline)
    for index,ch in enumerate(selected):
        try:
            if _exchange(ch,request,deadline,remaining_paths=len(selected)-index)==ACK+bytes.fromhex(expected_digest):
                removed.append(ch.peer)
        except (OSError,ValueError,PermissionError):
            ch.close()
    return tuple(removed)

RECOVERY_REQUEST=b"REC1"

class RecoveryEndpoint:
    """Opt-in, pinned private service adapter. One operation per connection.

    An opaque route token is supplied independently to the owner; it selects
    a pinned key, never authenticates a client by itself. Service identity,
    owner pins and route tokens are provisioned in memory by the caller.
    No public bind, arbitrary address forwarding or on-disk user payload.
    """
    def __init__(self,*,scope,identity,routes,vault):
        from .hybrid_session import Identity,Peer
        cap._hex(scope)
        if (not isinstance(identity,Identity) or not isinstance(vault,cap.VolatileVault)
                or vault.scope!=scope or type(routes) is not dict or not 1<=len(routes)<=cap.MAX_RECORDS):
            raise ValueError("Explicit recovery endpoint provisioning required")
        for token,peer in routes.items():
            cap._hex(token)
            if not isinstance(peer,Peer) or peer.identity not in vault._owners or peer.identity==identity.peer.identity:
                raise PermissionError("Recovery peer must be independently admitted")
        if len({peer.identity for peer in routes.values()})!=len(routes):
            raise PermissionError("Duplicate recovery owner")
        self.scope,self.identity,self.vault=scope,identity,vault
        self._routes=dict(routes)

    def handle(self,sock,header,*,deadline):
        from .review_channel import accept_review
        if type(header) is not bytes or len(header)!=36 or not header.startswith(RECOVERY_REQUEST):
            raise ValueError("Invalid recovery preface")
        peer=self._routes.get(header[4:].hex())
        if peer is None:
            raise PermissionError("Recovery route unavailable")
        channel=accept_review(sock,self.identity,peer,scope=self.scope,deadline=deadline)
        try:
            serve_once(channel,self.vault,deadline=deadline)
        finally:
            channel.close()

    def close(self):
        self.vault.close()
        self._routes.clear()

def connect_recovery(host,port,*,scope,identity,peer,route,deadline):
    """Connect only an explicitly pinned private endpoint; no DHT-supplied dialing."""
    from .mesh_directory import _endpoint
    from . import transport,review_wire
    from .review_channel import connect_review
    host,port=_endpoint(host,port)
    preface=RECOVERY_REQUEST+cap._hex(route)
    end=review_wire._deadline(deadline)
    sock=transport._connect_deadline(host,port,end)
    try:
        sock.settimeout(transport._remaining(end))
        sock.sendall(preface)
        return connect_review(sock,identity,peer,scope=scope,deadline=end)
    except BaseException:
        sock.close()
        raise
