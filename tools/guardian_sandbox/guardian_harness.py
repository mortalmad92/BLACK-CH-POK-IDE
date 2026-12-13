#!/usr/local/bin/python3 -I
"""Run a reviewed payload INSIDE the separately provisioned Guardian container."""
import json
import sys

MAX_INPUT = 128 * 1024


def main():
    raw = sys.stdin.buffer.read(MAX_INPUT + 1)
    if len(raw) > MAX_INPUT:
        return 2
    try:
        data = json.loads(raw.decode("utf-8"))
        if type(data) is not dict or set(data) != {"code", "arguments"}:
            return 2
        if type(data["code"]) is not str or type(data["arguments"]) is not dict:
            return 2
        namespace = {"__name__": "custom_tool"}
        exec(compile(data["code"], "<reviewed-tool>", "exec"), namespace)
        func = namespace.get("run")
        if not callable(func):
            return 2
        result = func(**data["arguments"])
        sys.stdout.write(result if isinstance(result, str) else json.dumps(result, ensure_ascii=False))
        return 0
    except Exception:
        return 3


if __name__ == "__main__":
    raise SystemExit(main())
