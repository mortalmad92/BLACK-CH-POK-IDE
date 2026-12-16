"""Single-direction dedicated encrypted chat/signal bridge rehearsal.

The operator supplies two already authenticated channels and a pinned
admission policy. This is NOT a general proxy, listener, route dialer or
arbitrary address forwarder. No content execution or disk queue.
"""
import threading
from . import relay_policy as rp, relay_envelope as env
from .review_channel import _Channel

class DedicatedBridge:
    """One approved inbound ticket, one explicitly pinned next peer.

    A dedicated channel is not multiplexed. The caller must not reuse it
    for another circuit. The policy serializes shared quota and replay state.
    """
    def __init__(self,policy,inbound,outbound,ticket,*,expected_next,kind):
        if (not isinstance(policy,rp.RelayPolicy) or not isinstance(inbound,_Channel)
                or not isinstance(outbound,_Channel) or inbound is outbound
                or inbound.scope!=policy.scope or outbound.scope!=policy.scope
                or inbound.local!=policy.relay or outbound.local!=policy.relay
                or inbound.peer==outbound.peer or outbound.peer!=expected_next
                or kind not in env.KINDS):
            raise PermissionError("Explicit independent authenticated route required")
        body=rp._body(ticket["body"]) if type(ticket) is dict and "body" in ticket else None
        if body is None or body["kind"]!=kind:
            raise PermissionError("Ticket class does not match dedicated channel")
        self.policy,self.inbound,self.outbound,self.kind=policy,inbound,outbound,kind
        self.circuit=policy.admit(ticket,authenticated_peer=inbound.peer)
        self._sequence=0
        self._closed=False
        self._lock=threading.RLock()

    def forward_once(self,*,deadline):
        with self._lock:
            if self._closed:
                raise PermissionError("Bridge closed")
            try:
                # Hop decryption exposes an E2E envelope, not endpoint plaintext.
                inner=self.inbound.receive(self.kind,deadline=deadline)
                if not env.OVERHEAD<len(inner)<=env.MAX_PAYLOAD:
                    raise ValueError("Invalid bounded inner envelope")
                result=self.policy.accept_frame(authenticated_peer=self.inbound.peer,
                    circuit=self.circuit,kind=self.kind,sequence=self._sequence,payload=inner)
                self._sequence+=1
                self.outbound.send(self.kind,inner,deadline=deadline)
                return result
            except BaseException:
                self.close()
                raise

    def close(self):
        with self._lock:
            if not self._closed:
                self._closed=True
                try:
                    self.policy.revoke(self.circuit)
                except (ValueError,PermissionError):
                    pass
                finally:
                    self.inbound.close()
                    self.outbound.close()
