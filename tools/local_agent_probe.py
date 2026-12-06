"""Opt-in S1 diagnostic: run the pinned local model on a synthetic repair.

Close the IDE and other inference processes before running. This is not
an OS sandbox, production developer harness, or GUI acceptance test.
No arbitrary tasks, network tools, program execution, or Git publishing.
"""
from __future__ import annotations

import argparse
import ast
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

MODEL = "Qwen3-Coder-Next-Q4_K_M.gguf"
TOOLS = frozenset({"read_file", "edit_file", "python_check"})
FIXTURE = "def add(a, b):\n    return a - b\n"
EXPECTED = "def add(a, b):\n    return a + b\n"
PREFIX = "blackchpok-agent-probe-"


def scoped_args(name, arguments):
    """Only permit the literal synthetic fixture; reject aliases/escapes."""
    if name not in TOOLS:
        return None
    try:
        if isinstance(arguments, str):
            if len(arguments) > 8192:
                return None
            arguments = json.loads(arguments)
        if not isinstance(arguments, dict):
            return None
        if len(json.dumps(arguments)) > 8192:
            return None
        if arguments.get("path") != "probe.py":
            return None
        return dict(arguments)
    except (TypeError, ValueError, RecursionError):
        return None


def verify(source, events, stats, model):
    """Require independently checked artifact and observed successful tools."""
    try:
        artifact = ast.dump(ast.parse(source)) == ast.dump(ast.parse(EXPECTED))
    except (SyntaxError, ValueError, TypeError):
        artifact = False
    completed = [e["data"].get("name") for e in events
                 if e["kind"] == "tool_result" and e["data"].get("ok") is True]
    done = [e["data"] for e in events if e["kind"] == "done"]
    order = []
    for name in completed:
        if len(order) < 3 and name == ("read_file", "edit_file", "python_check")[len(order)]:
            order.append(name)
    valid = (artifact and len(order) == 3 and len(done) == 1
             and done[0].get("ok") is True
             and done[0].get("degraded") is False
             and done[0].get("outcome", {}).get("unresolved_calls") == 0
             and done[0].get("outcome", {}).get("blocked_calls") == 0
             and stats.get("generations", 0) > 0
             and stats.get("tokens_generated", 0) > 0
             and Path(stats.get("model", "")).resolve() == model.resolve())
    return {"ok": bool(valid), "artifact_verified": artifact,
            "successful_tools": completed, "done": done}


def worker(model, library):
    home = Path(os.environ["BLACKCHPOK_HOME"]).resolve()
    if not home.name.startswith(PREFIX) or not home.is_dir() or any(home.iterdir()):
        raise RuntimeError("Expected a fresh diagnostic profile")
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
    from blackchpok_ide.config import AgentSettings, LLMSettings, app_data_dir
    from blackchpok_ide.native import bridge
    from blackchpok_ide.native._bindings import load_library
    from blackchpok_ide.native.api import NativeRuntime
    from blackchpok_ide.native.manager import ModelManager
    from blackchpok_ide.agent import AgentRunner
    from blackchpok_ide.agent_tools import ToolRegistry, ToolResult, TOOL_SCHEMAS

    if app_data_dir().resolve() != home:
        raise RuntimeError("Diagnostic profile unavailable")
    root = home / "workspace"
    root.mkdir()
    target = root / "probe.py"
    target.write_text(FIXTURE, encoding="utf-8")
    lib = load_library(library)
    rt = NativeRuntime(manager=ModelManager(folder=home / "models"))
    ram = rt.hardware(refresh=True).ram_available_gb
    vram = max((d.memory_free / (1024 ** 3) for d in lib.gpu_devices), default=0)
    print("Preflight RAM/VRAM GiB:", ram, vram, flush=True)
    if ram < 40 or vram < 10:
        raise RuntimeError("Insufficient known free memory for this diagnostic")
    bridge.set_runtime(rt)

    class ScopedRegistry(ToolRegistry):
        def resolve(self, relative):
            if relative != "probe.py":
                raise ValueError("Outside synthetic fixture")
            return super().resolve(relative)

        def call(self, name, arguments):
            args = scoped_args(name, arguments)
            if args is None:
                return ToolResult(False, "Diagnostic scope denied", "PERMISSION_DENIED")
            return super().call(name, args)

    class ScopedRunner(AgentRunner):
        def _available_schemas(self):
            return [s for s in TOOL_SCHEMAS if s["function"]["name"] in TOOLS]

        def call_tool(self, name, arguments):
            args = scoped_args(name, arguments)
            if args is None:
                return ToolResult(False, "Diagnostic scope denied", "PERMISSION_DENIED")
            return super().call_tool(name, args)

        def _recover_server_url(self, client):
            return False

    runner = None
    try:
        loaded = rt.load_model(str(model), ctx=4096, batch=64,
                               cache_type="q8_0", on_progress=print)
        if Path(rt.engine.model_path).resolve() != model or not rt.engine.loaded:
            raise RuntimeError("Pinned model not loaded")
        reg = ScopedRegistry(root, confirm_commands=True)
        reg._handlers = {k: v for k, v in reg._handlers.items() if k in TOOLS}
        runner = ScopedRunner(
            reg, LLMSettings(base_url="native://blackchpok", model=str(model),
                             max_tokens=512, timeout=180, auto_detect=False),
            AgentSettings(system_prompt="You are a coding agent. Repair only the test file using the provided tools. Never execute programs.",
                          max_steps=8, offline_fallback=False, model_decides=True,
                          permission_mode="workspace", memory_participates=False,
                          self_learning=False, use_skills=False, git_offer_publish=False,
                          web_every_turn=False, parallel_tools=False, save_traces=False,
                          auto_open_site=False), root)
        runner.permission_mode = "workspace"
        runner.extra_steps = 0
        actual_ctx = int(loaded["context_actual"])
        runner.set_requested_context(actual_ctx)
        runner.set_context_limit(actual_ctx)
        if not runner.start("Read probe.py, fix the addition function using edit_file, and check its syntax using python_check.", fresh=True):
            raise RuntimeError("Agent did not start")
        runner._thread.join(900)
        if runner.busy:
            runner.cancel()
            runner._thread.join(30)
        if runner.busy:
            raise RuntimeError("Agent timeout")
        events = [{"kind": e.kind, "text": e.text, "data": e.data}
                  for e in list(runner.events.queue)
                  if e.kind in {"status", "tool_call", "tool_result", "error", "done"}]
        stats = rt.engine.stats()
        report = verify(target.read_text(encoding="utf-8"), events, stats, model)
        report.update(events=events, runtime=stats, context_actual=actual_ctx)
        (home / "report.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
        print(json.dumps(report, ensure_ascii=False, indent=2), flush=True)
        return 0 if report["ok"] else 1
    finally:
        # Never unload a context still used by a live native generation.
        # The parent owns a hard process timeout if cancellation stalls.
        if runner is None or not runner.busy:
            rt.unload_model()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--model", type=Path, required=True)
    parser.add_argument("--runtime", type=Path, required=True)
    parser.add_argument("--worker", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    model, library = args.model.resolve(), args.runtime.resolve()
    if model.name != MODEL or not model.is_file() or not library.is_dir():
        parser.error("Expected the exact pinned GGUF and an existing runtime directory")
    if args.worker:
        return worker(model, library)
    home = Path(tempfile.mkdtemp(prefix=PREFIX))
    print("Diagnostic profile / retained report:", home, flush=True)
    env = dict(os.environ, BLACKCHPOK_HOME=str(home))
    command = [sys.executable, "-u", str(Path(__file__).resolve()),
               "--model", str(model), "--runtime", str(library), "--worker"]
    try:
        return subprocess.run(command, env=env, timeout=1200, check=False).returncode
    except subprocess.TimeoutExpired:
        print("Diagnostic exceeded hard process deadline", file=sys.stderr)
        return 124


if __name__ == "__main__":
    raise SystemExit(main())
