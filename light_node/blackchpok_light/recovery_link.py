"""Dedicated owner-approved recovery exchange over existing hybrid channels.

No listener/dialer; caller provisions distinct authenticated node identities.
PUT/GET/REMOVE are the only operations. No generic filesystem/proxy API.
The owner retains the commitment before dispatch; acknowledgements prove
receipt by a channel peer, not durable storage or physical independence.
"""
import time
from . import recovery_capsule as cap
from .review_channel import _Channel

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

def _exchange(ch,request,deadline):
    # Partition the overall deadline so one failed path cannot consume the
    # whole recovery window. Never silently retry external effects.
    end=min(deadline,time.monotonic()+4)
    ch.send(KIND,request,deadline=end)
    return ch.receive(KIND,deadline=end)

def replicate(channels,record,*,scope,owner,expected_digest,now,deadline):
    cap.inspect(record,now=now)
    if cap.digest(record)!=expected_digest:
        raise PermissionError("Persisted owner commitment required")
    selected=_channels(channels,scope,owner)
    ack=[]
    for ch in selected:
        try:
            if _exchange(ch,PUT+record,deadline)==ACK+bytes.fromhex(expected_digest):
                ack.append(ch.peer)
        except (OSError,ValueError,PermissionError):
            ch.close()
    return {"status":"TWO_REPLICAS_ACKNOWLEDGED" if len(ack)==2 else "DEGRADED",
            "acknowledged":tuple(ack),"durable":False,"automatic_resume":False}

def recover(channels,*,scope,owner,handle,generation,expected_digest,key,now,deadline):
    selected=_channels(channels,scope,owner)
    request=GET+cap._hex(handle)+cap._hex(expected_digest)
    for ch in selected:
        try:
            reply=_exchange(ch,request,deadline)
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
    for ch in selected:
        try:
            if _exchange(ch,request,deadline)==ACK+bytes.fromhex(expected_digest):
                removed.append(ch.peer)
        except (OSError,ValueError,PermissionError):
            ch.close()
    return tuple(removed)
