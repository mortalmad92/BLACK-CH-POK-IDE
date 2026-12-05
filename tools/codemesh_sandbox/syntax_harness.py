#!/usr/local/bin/python3 -I
"""Minimal testnet syntax oracle; never imports or executes candidate code.

This is deliberately NOT a functional/security verification harness.
Only complete UTF-8 Python source and gate "syntax" are supported.
"""
import base64
import hashlib
import json
import sys

MAX_INPUT=8*1024*1024
MAX_SOURCE=262144


def main():
    raw=sys.stdin.buffer.read(MAX_INPUT+1)
    if len(raw)>MAX_INPUT:
        return 2
    try:
        data=json.loads(raw.decode("ascii"))
        if type(data) is not dict or data.get("gate")!="syntax":
            return 2
        body=base64.b64decode(data["candidate"],validate=True)
        if not 1<=len(body)<=MAX_SOURCE or hashlib.sha256(body).hexdigest()!=data["artifact"]:
            return 2
        status="UNKNOWN"
        try:
            compile(body.decode("utf-8"),"<candidate>","exec",dont_inherit=True)
            status="PASS"
        except (SyntaxError,UnicodeError,ValueError):
            status="FAIL"
        except (MemoryError,RecursionError):
            pass
        reply={"request":hashlib.sha256(raw).hexdigest(),"gate":"syntax","status":status}
        sys.stdout.write(json.dumps(reply,sort_keys=True,separators=(",",":")))
        return 0
    except Exception:
        return 2


if __name__=="__main__":
    raise SystemExit(main())
