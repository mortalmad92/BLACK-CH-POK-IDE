# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-18/19 stop before remote status and validate exact media chunk length.
"""Thin consumer for one preprovisioned signed multimodal testnet job.

Only transfer, bounded hashes and cheap PNG inspection on the consumer.
Run from a background thread. No local model, full decoder, cloud fallback,
or payment authority. No automatic permission grants or model discovery.
"""
from __future__ import annotations

import base64
from hashlib import sha256

from .codemesh_protocol import canonical, digest_value, integer
from .codemesh_media_protocol import IMAGE_OUTPUT
from .codemesh_media_privacy import MediaDisclosure
from .codemesh_media_backends import MediaOutput
from .codemesh_media_artifacts import inspect_png
from .codemesh_transfer import MAX_CHUNK
from .codemesh_transport import TestnetClient
from .codemesh_wire import _strict_json


class MediaClient:
    def __init__(self,transport,policy):
        if (not isinstance(transport,TestnetClient) or type(policy) is not MediaDisclosure
                or transport.manifest!=policy.request.task.manifest
                or transport.peer_key!=policy.request.capability.peer):
            raise PermissionError("Media transport outside approved scope")
        self.transport,self.policy=transport,policy
        self.request=policy.request

    def _control(self,kind,payload):
        if kind!="cancel":
            self.policy.authorize(recipient=self.transport.peer_key)
        raw=self.transport.exchange(kind,canonical(dict(payload,request=self.request.digest)),
                                    request=self.request,privacy=self.policy)
        data=_strict_json(raw)
        if type(data) is not dict or canonical(data)!=raw:
            raise ValueError("Invalid signed media response")
        if kind!="cancel":
            self.policy.authorize(recipient=self.transport.peer_key)
        return data

    def _status(self,kind):
        report=self._control(kind,{})
        if (report.get("request")!=self.request.digest
                or report.get("spend_authorized") is not False
                or report.get("state") not in ("waiting","queued","running",
                    "completed","canceled","failed","deferred")):
            raise ValueError("Invalid media state")
        return report

    def upload(self,stream,digest,*,stop=lambda:False):
        """Resume one previously approved immutable stream in bounded chunks."""
        grant=self.policy.authorize(recipient=self.transport.peer_key)
        blob=next((b for b in grant.blobs if b.digest==digest),None)
        if blob is None:
            raise PermissionError("Unapproved media input")
        if stop():
            return False
        reply=self._control("blob",{"op":"begin","digest":digest,"size":blob.size})
        offset=integer(reply.get("received"),0,blob.size)
        if offset!=blob.size and offset%MAX_CHUNK:
            raise ValueError("Invalid resume offset")
        if stop():
            return False
        stream.seek(offset)
        while offset<blob.size:
            if stop():
                return False
            expected = min(MAX_CHUNK,blob.size-offset)
            chunk=stream.read(expected)
            if type(chunk) is not bytes or len(chunk)!=expected:
                raise ValueError("Local media snapshot changed or incomplete")
            self.policy.authorize_chunk(recipient=self.transport.peer_key,
                digest=digest,offset=offset,body=chunk)
            reply=self._control("blob",{"op":"put","digest":digest,"offset":offset,
                "data":base64.b64encode(chunk).decode("ascii"),
                "chunk_digest":sha256(chunk).hexdigest()})
            offset+=len(chunk)
            if (integer(reply.get("received"),0,blob.size)!=offset
                    or reply.get("complete") is not (offset==blob.size)):
                raise ValueError("Invalid media transfer acknowledgement")
        if stop():
            return False
        self.policy.authorize(recipient=self.transport.peer_key)
        return not stop()

    def submit(self):
        return self._status("job")

    def status(self):
        return self._status("status")

    def cancel(self):
        return self._status("cancel")

    def result(self,*,stop=lambda:False):
        """Retrieve an unaccepted result; never fully decode pixels here."""
        if stop():
            return None
        report=self.status()
        if report["state"]!="completed":
            return None
        task=self.request.task
        is_text=task.modality not in IMAGE_OUTPUT
        descriptors=report.get("blobs")
        if (report.get("text") is not is_text or type(descriptors) is not list
                or len(descriptors)!=(1 if is_text else task.output_count)):
            raise ValueError("Unexpected media result structure")
        digest_value(report.get("result"))
        total=0
        for item in descriptors:
            if type(item) is not dict or set(item)!={"digest","size"}:
                raise ValueError("Invalid output descriptor")
            digest_value(item["digest"])
            total+=integer(item["size"],1,task.max_output_bytes)
        if total>task.max_output_bytes:
            raise ValueError("Aggregate output budget exceeded")
        outputs=[]
        for index,item in enumerate(descriptors):
            chunks=[]
            for offset in range(0,item["size"],MAX_CHUNK):
                if stop():
                    return None
                self.policy.authorize(recipient=self.transport.peer_key)
                raw=self.transport.exchange("result",canonical({
                    "request":self.request.digest,"index":index,"offset":offset}),
                    request=self.request,privacy=self.policy)
                if type(raw) is not bytes or len(raw)!=min(MAX_CHUNK,item["size"]-offset):
                    raise ValueError("Unexpected output chunk")
                chunks.append(raw)
            if stop():
                return None
            self.policy.authorize(recipient=self.transport.peer_key)
            body=b"".join(chunks)
            if sha256(body).hexdigest()!=item["digest"]:
                raise ValueError("Output hash mismatch")
            if is_text:
                body.decode("utf-8",errors="strict")
            else:
                ref=inspect_png(body)
                if (ref.width,ref.height)!=(task.output_width,task.output_height):
                    raise ValueError("Output geometry mismatch")
            outputs.append(body)
        output=MediaOutput(self.request.digest,text=outputs[0] if is_text else b"",
                           images=() if is_text else tuple(outputs))
        if output.digest!=report["result"]:
            raise ValueError("Result commitment mismatch")
        self.policy.authorize(recipient=self.transport.peer_key)
        return None if stop() else output
