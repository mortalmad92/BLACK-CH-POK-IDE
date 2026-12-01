"""In-App E2E Tool Audit Runner integrated with MainWindow & Agent."""
from __future__ import annotations
import json, shutil, subprocess, time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
import tempfile as _tf; SANDBOX = Path(_tf.gettempdir()) / "blackchpok_audit_sandbox"
REPORT_MD = ROOT / "tool_audit_report.md"
REPORT_JSON = ROOT / "tool_audit_report.json"

PROMPTS_BY_TOOL: dict[str, str] = {
    "list_dir": 'Check what directory we are currently working in and list all files and folders here.',
    "project_tree": '\u041f\u043e\u0431\u0443\u0434\u0443\u0439 \u043f\u043e\u0432\u043d\u0435 \u0434\u0435\u0440\u0435\u0432\u043e \u0441\u0442\u0440\u0443\u043a\u0442\u0443\u0440\u0438 \u0444\u0430\u0439\u043b\u0456\u0432 \u043f\u043e\u0442\u043e\u0447\u043d\u043e\u0433\u043e \u043f\u0440\u043e\u0454\u043a\u0442\u0443.',
    "find_files": 'Find all Python (.py) files in the current workspace.',
    "read_file": '\u041f\u0440\u043e\u0447\u0438\u0442\u0430\u0439 \u0444\u0430\u0439\u043b sample.py \u0456 \u043d\u0430\u043f\u0438\u0448\u0438, \u044f\u043a\u0435 \u0447\u0438\u0441\u043b\u043e \u043f\u043e\u0432\u0435\u0440\u0442\u0430\u0454 \u0444\u0443\u043d\u043a\u0446\u0456\u044f answer.',
    "search_text": 'Search across all project files for the string MAGIC_TOKEN.',
    "write_file": '\u0421\u0442\u0432\u043e\u0440\u0438 \u043d\u043e\u0432\u0438\u0439 \u0444\u0430\u0439\u043b \u043f\u0440\u043e\u0433\u0440\u0430\u043c\u0438 calc_app.py \u0456\u0437 \u0444\u0443\u043d\u043a\u0446\u0456\u0454\u044e add(a, b), \u044f\u043a\u0430 \u043f\u043e\u0432\u0435\u0440\u0442\u0430\u0454 a + b \u0456 \u0434\u0440\u0443\u043a\u0443\u0454 add(2, 3).',
    "append_file": 'Append a new function multiply(a, b) returning a * b to the end of calc_app.py.',
    "edit_file": '\u0412\u0456\u0434\u0440\u0435\u0434\u0430\u0433\u0443\u0439 \u0444\u0430\u0439\u043b calc_app.py, \u0449\u043e\u0431 \u043d\u0430\u043f\u0440\u0438\u043a\u0456\u043d\u0446\u0456 \u0442\u0430\u043a\u043e\u0436 \u0434\u0440\u0443\u043a\u0443\u0432\u0430\u0432\u0441\u044f \u0440\u0435\u0437\u0443\u043b\u044c\u0442\u0430\u0442 multiply(4, 5).',
    "python_check": 'Check calc_app.py for any Python syntax errors.',
    "run_command": '\u0417\u0430\u043f\u0443\u0441\u0442\u0438 \u0432 \u0442\u0435\u0440\u043c\u0456\u043d\u0430\u043b\u0456 \u043a\u043e\u043c\u0430\u043d\u0434\u0443 python calc_app.py \u0456 \u043d\u0430\u043f\u0438\u0448\u0438 \u0440\u0435\u0437\u0443\u043b\u044c\u0442\u0430\u0442 \u0432\u0438\u0432\u043e\u0434\u0443.',
    "git_status": 'Check the current git status of the repository after creating calc_app.py.',
    "git_diff": '\u041f\u043e\u043a\u0430\u0436\u0438 git diff \u0434\u043b\u044f \u0437\u043c\u0456\u043d\u0435\u043d\u0438\u0445 \u0432\u0456\u0434\u0441\u0442\u0435\u0436\u0443\u0432\u0430\u043d\u0438\u0445 \u0444\u0430\u0439\u043b\u0456\u0432 \u0443 \u0440\u0435\u043f\u043e\u0437\u0438\u0442\u043e\u0440\u0456\u0457.',
    "git_remote_info": 'Show configured git remotes and the current branch name.',
    "git_publish": '\u041f\u0456\u0434\u0433\u043e\u0442\u0443\u0439 \u043f\u0443\u0431\u043b\u0456\u043a\u0430\u0446\u0456\u044e \u0437\u043c\u0456\u043d \u0443 git \u0456 \u043f\u0435\u0440\u0435\u0432\u0456\u0440 \u043d\u0435\u0437\u0431\u0435\u0440\u0435\u0436\u0435\u043d\u0456 \u0444\u0430\u0439\u043b\u0438.',
    "request_context": 'Request additional editor context about the active file.',
    "self_diagnose": '\u041f\u0440\u043e\u0432\u0435\u0434\u0438 \u0441\u0430\u043c\u043e\u0434\u0456\u0430\u0433\u043d\u043e\u0441\u0442\u0438\u043a\u0443 \u0441\u0442\u0430\u043d\u0443 BlackChpok IDE \u0442\u0430 \u043f\u0456\u0434\u043a\u043b\u044e\u0447\u0435\u043d\u043d\u044f \u0434\u043e \u043b\u043e\u043a\u0430\u043b\u044c\u043d\u043e\u0457 \u043c\u043e\u0434\u0435\u043b\u0456.',
    "self_repair": 'Check if any environment auto-repair is needed.',
    "delegate_to_swarm_subagents": '\u0420\u043e\u0437\u0431\u0438\u0439 \u0430\u0443\u0434\u0438\u0442 \u0431\u0435\u0437\u043f\u0435\u043a\u0438 \u0442\u0430 \u044f\u043a\u043e\u0441\u0442\u0456 \u043a\u043e\u0434\u0443 calc_app.py \u043d\u0430 3 \u043f\u0430\u0440\u0430\u043b\u0435\u043b\u044c\u043d\u0456 \u043f\u0456\u0434\u0437\u0430\u0434\u0430\u0447\u0456 \u0434\u043b\u044f GPU-\u0441\u0443\u0431\u0430\u0433\u0435\u043d\u0442\u0456\u0432 Swarm P2P.',
    "internet_status": 'Check if the internet connection is currently online.',
    "search_web": '\u041f\u043e\u0448\u0443\u043a\u0430\u0439 \u0432 \u0456\u043d\u0442\u0435\u0440\u043d\u0435\u0442\u0456 \u0430\u043a\u0442\u0443\u0430\u043b\u044c\u043d\u0443 \u0446\u0456\u043d\u0443 \u043a\u0440\u0438\u043f\u0442\u043e\u0432\u0430\u043b\u044e\u0442\u0438 Solana (SOL) \u0443 \u0434\u043e\u043b\u0430\u0440\u0430\u0445 \u0421\u0428\u0410.',
}

PROMPTS_BY_TOOL.update({
    "fetch_url": 'Fetch and read the text content of https://example.com.',
    "web_api": '\u0417\u0440\u043e\u0431\u0438 GET HTTP-\u0437\u0430\u043f\u0438\u0442 \u0434\u043e API https://coingecko.com.',
    "web_open": 'Open https://example.com in the built-in browser.',
    "web_url": '\u041f\u043e\u043a\u0430\u0436\u0438 \u043f\u043e\u0442\u043e\u0447\u043d\u0443 URL-\u0430\u0434\u0440\u0435\u0441\u0443, \u0432\u0456\u0434\u043a\u0440\u0438\u0442\u0443 \u0443 \u0432\u0431\u0443\u0434\u043e\u0432\u0430\u043d\u043e\u043c\u0443 \u0431\u0440\u0430\u0443\u0437\u0435\u0440\u0456.',
    "web_inspect": 'Inspect the DOM structure of the currently open web page.',
    "dom_tree": '\u041f\u043e\u0431\u0443\u0434\u0443\u0439 \u0434\u0435\u0440\u0435\u0432\u043e DOM-\u0435\u043b\u0435\u043c\u0435\u043d\u0442\u0456\u0432 \u043f\u043e\u0442\u043e\u0447\u043d\u043e\u0457 \u0441\u0442\u043e\u0440\u0456\u043d\u043a\u0438.',
    "dom_find_text": "Find the DOM element containing the text 'Example Domain'.",
    "dom_styles": '\u041f\u043e\u043a\u0430\u0436\u0438 \u043e\u0431\u0447\u0438\u0441\u043b\u0435\u043d\u0456 CSS-\u0441\u0442\u0438\u043b\u0456 \u0433\u043e\u043b\u043e\u0432\u043d\u043e\u0433\u043e \u0437\u0430\u0433\u043e\u043b\u043e\u0432\u043a\u0430 h1 \u043d\u0430 \u0441\u0442\u043e\u0440\u0456\u043d\u0446\u0456.',
    "dom_console": 'Show JavaScript console logs for the DOM page.',
    "web_console": '\u041f\u0435\u0440\u0435\u0432\u0456\u0440 \u043f\u043e\u0432\u0456\u0434\u043e\u043c\u043b\u0435\u043d\u043d\u044f \u0442\u0430 \u043f\u043e\u043c\u0438\u043b\u043a\u0438 \u0443 \u043a\u043e\u043d\u0441\u043e\u043b\u0456 \u0431\u0440\u0430\u0443\u0437\u0435\u0440\u0430.',
    "web_audit": 'Run an accessibility and performance audit on the open web page.',
    "web_responsive": '\u041f\u0435\u0440\u0435\u0432\u0456\u0440 \u0430\u0434\u0430\u043f\u0442\u0438\u0432\u043d\u0456\u0441\u0442\u044c \u0432\u0456\u0434\u043a\u0440\u0438\u0442\u043e\u0457 \u0432\u0435\u0431\u0441\u0442\u043e\u0440\u0456\u043d\u043a\u0438 \u043d\u0430 \u043c\u043e\u0431\u0456\u043b\u044c\u043d\u043e\u043c\u0443 \u0435\u043a\u0440\u0430\u043d\u0456.',
    "web_screenshot": 'Take a screenshot of the open web page.',
    "web_type": '\u0412\u0432\u0435\u0434\u0438 \u0442\u0435\u043a\u0441\u0442 test \u0443 \u043f\u043e\u043b\u0435 \u043f\u043e\u0448\u0443\u043a\u0443 \u043d\u0430 \u0432\u0435\u0431\u0441\u0442\u043e\u0440\u0456\u043d\u0446\u0456.',
    "web_click": "Click the 'More information' link on the open web page.",
    "app_start": '\u0417\u0430\u043f\u0443\u0441\u0442\u0438 \u0442\u0435\u0441\u0442\u043e\u0432\u0438\u0439 \u0437\u0430\u0441\u0442\u043e\u0441\u0443\u043d\u043e\u043a \u043f\u0440\u043e\u0454\u043a\u0442\u0443 \u043a\u043e\u043c\u0430\u043d\u0434\u043e\u044e python app_demo.py.',
    "app_status": 'Check whether the project application is running and its status.',
    "app_windows": '\u041f\u043e\u043a\u0430\u0436\u0438 \u0441\u043f\u0438\u0441\u043e\u043a \u0432\u0456\u0434\u043a\u0440\u0438\u0442\u0438\u0445 \u0432\u0456\u043a\u043e\u043d \u0437\u0430\u0441\u0442\u043e\u0441\u0443\u043d\u043a\u0443.',
})

PROMPTS_BY_TOOL.update({
    "app_logs": 'Show recent logs from the running application.',
    "app_screenshot": '\u0417\u0440\u043e\u0431\u0438 \u0441\u043a\u0440\u0456\u043d\u0448\u043e\u0442 \u0432\u0456\u043a\u043d\u0430 \u0437\u0430\u043f\u0443\u0449\u0435\u043d\u043e\u0433\u043e \u0437\u0430\u0441\u0442\u043e\u0441\u0443\u043d\u043a\u0443.',
    "project_screenshot": 'Take a screenshot of the project preview.',
    "window_screenshot": '\u0417\u0440\u043e\u0431\u0438 \u0441\u043a\u0440\u0456\u043d\u0448\u043e\u0442 \u0430\u043a\u0442\u0438\u0432\u043d\u043e\u0433\u043e \u0432\u0456\u043a\u043d\u0430 IDE.',
    "app_type": "Type 'hello' into the active application window.",
    "app_key": '\u041d\u0430\u0442\u0438\u0441\u043d\u0438 \u043a\u043b\u0430\u0432\u0456\u0448\u0443 Enter \u0443 \u0432\u0456\u043a\u043d\u0456 \u0437\u0430\u0441\u0442\u043e\u0441\u0443\u043d\u043a\u0443.',
    "app_click": 'Click at coordinates x=100, y=100 in the application window.',
    "app_restart": '\u041f\u0435\u0440\u0435\u0437\u0430\u043f\u0443\u0441\u0442\u0438 \u0437\u0430\u043f\u0443\u0449\u0435\u043d\u0438\u0439 \u0437\u0430\u0441\u0442\u043e\u0441\u0443\u043d\u043e\u043a \u043f\u0440\u043e\u0454\u043a\u0442\u0443.',
    "app_stop": 'Stop the running project demo application.',
    "capture_screen": '\u0417\u0440\u043e\u0431\u0438 \u043f\u043e\u0432\u043d\u0438\u0439 \u0441\u043a\u0440\u0456\u043d\u0448\u043e\u0442 \u0443\u0441\u044c\u043e\u0433\u043e \u0435\u043a\u0440\u0430\u043d\u0430 \u043c\u043e\u043d\u0456\u0442\u043e\u0440\u0430.',
    "capture_region": 'Capture a screenshot of screen region (0, 0, 400, 300).',
    "list_screenshots": '\u041f\u043e\u043a\u0430\u0436\u0438 \u0441\u043f\u0438\u0441\u043e\u043a \u0443\u0441\u0456\u0445 \u0437\u0440\u043e\u0431\u043b\u0435\u043d\u0438\u0445 \u0441\u043a\u0440\u0456\u043d\u0448\u043e\u0442\u0456\u0432.',
    "get_image_dimensions": 'Get width and height in pixels of the latest screenshot.',
    "get_screenshot_metadata": '\u041f\u043e\u043a\u0430\u0436\u0438 \u043c\u0435\u0442\u0430\u0434\u0430\u043d\u0456 \u043e\u0441\u0442\u0430\u043d\u043d\u044c\u043e\u0433\u043e \u0441\u043a\u0440\u0456\u043d\u0448\u043e\u0442\u0430.',
    "crop_screenshot": 'Crop region (10, 10, 200, 200) from the latest screenshot.',
    "inspect_screenshot_regions": '\u041f\u0440\u043e\u0430\u043d\u0430\u043b\u0456\u0437\u0443\u0439 \u0432\u0456\u0437\u0443\u0430\u043b\u044c\u043d\u0456 \u0437\u043e\u043d\u0438 \u043d\u0430 \u043e\u0441\u0442\u0430\u043d\u043d\u044c\u043e\u043c\u0443 \u0441\u043a\u0440\u0456\u043d\u0448\u043e\u0442\u0456.',
    "compare_screenshots": 'Compare the two most recent screenshots.',
    "analyze_visual_difference": '\u0417\u043d\u0430\u0439\u0434\u0438 \u0442\u0430 \u043e\u043f\u0438\u0448\u0438 \u0432\u0456\u0437\u0443\u0430\u043b\u044c\u043d\u0456 \u0432\u0456\u0434\u043c\u0456\u043d\u043d\u043e\u0441\u0442\u0456 \u043c\u0456\u0436 \u0434\u0432\u043e\u043c\u0430 \u0441\u043a\u0440\u0456\u043d\u0448\u043e\u0442\u0430\u043c\u0438.',
    "ask_free_ai": 'Ask an external free AI assistant for a second opinion on optimizing calc_app.py.',
})

PROMPTS_BY_TOOL.update({
    "app_logs": 'Show recent logs from the running application.',
    "app_screenshot": '\u0417\u0440\u043e\u0431\u0438 \u0441\u043a\u0440\u0456\u043d\u0448\u043e\u0442 \u0432\u0456\u043a\u043d\u0430 \u0437\u0430\u043f\u0443\u0449\u0435\u043d\u043e\u0433\u043e \u0437\u0430\u0441\u0442\u043e\u0441\u0443\u043d\u043a\u0443.',
    "project_screenshot": 'Take a screenshot of the project preview.',
    "window_screenshot": '\u0417\u0440\u043e\u0431\u0438 \u0441\u043a\u0440\u0456\u043d\u0448\u043e\u0442 \u0430\u043a\u0442\u0438\u0432\u043d\u043e\u0433\u043e \u0432\u0456\u043a\u043d\u0430 IDE.',
    "app_type": "Type 'hello' into the active application window.",
    "app_key": '\u041d\u0430\u0442\u0438\u0441\u043d\u0438 \u043a\u043b\u0430\u0432\u0456\u0448\u0443 Enter \u0443 \u0432\u0456\u043a\u043d\u0456 \u0437\u0430\u0441\u0442\u043e\u0441\u0443\u043d\u043a\u0443.',
    "app_click": 'Click at coordinates x=100, y=100 in the application window.',
    "app_restart": '\u041f\u0435\u0440\u0435\u0437\u0430\u043f\u0443\u0441\u0442\u0438 \u0437\u0430\u043f\u0443\u0449\u0435\u043d\u0438\u0439 \u0437\u0430\u0441\u0442\u043e\u0441\u0443\u043d\u043e\u043a \u043f\u0440\u043e\u0454\u043a\u0442\u0443.',
    "app_stop": 'Stop the running project demo application.',
    "capture_screen": '\u0417\u0440\u043e\u0431\u0438 \u043f\u043e\u0432\u043d\u0438\u0439 \u0441\u043a\u0440\u0456\u043d\u0448\u043e\u0442 \u0443\u0441\u044c\u043e\u0433\u043e \u0435\u043a\u0440\u0430\u043d\u0430 \u043c\u043e\u043d\u0456\u0442\u043e\u0440\u0430.',
    "capture_region": 'Capture a screenshot of screen region (0, 0, 400, 300).',
    "list_screenshots": '\u041f\u043e\u043a\u0430\u0436\u0438 \u0441\u043f\u0438\u0441\u043e\u043a \u0443\u0441\u0456\u0445 \u0437\u0440\u043e\u0431\u043b\u0435\u043d\u0438\u0445 \u0441\u043a\u0440\u0456\u043d\u0448\u043e\u0442\u0456\u0432.',
    "get_image_dimensions": 'Get width and height in pixels of the latest screenshot.',
    "get_screenshot_metadata": '\u041f\u043e\u043a\u0430\u0436\u0438 \u043c\u0435\u0442\u0430\u0434\u0430\u043d\u0456 \u043e\u0441\u0442\u0430\u043d\u043d\u044c\u043e\u0433\u043e \u0441\u043a\u0440\u0456\u043d\u0448\u043e\u0442\u0430.',
    "crop_screenshot": 'Crop region (10, 10, 200, 200) from the latest screenshot.',
    "inspect_screenshot_regions": '\u041f\u0440\u043e\u0430\u043d\u0430\u043b\u0456\u0437\u0443\u0439 \u0432\u0456\u0437\u0443\u0430\u043b\u044c\u043d\u0456 \u0437\u043e\u043d\u0438 \u043d\u0430 \u043e\u0441\u0442\u0430\u043d\u043d\u044c\u043e\u043c\u0443 \u0441\u043a\u0440\u0456\u043d\u0448\u043e\u0442\u0456.',
    "compare_screenshots": 'Compare the two most recent screenshots.',
    "analyze_visual_difference": '\u0417\u043d\u0430\u0439\u0434\u0438 \u0442\u0430 \u043e\u043f\u0438\u0448\u0438 \u0432\u0456\u0437\u0443\u0430\u043b\u044c\u043d\u0456 \u0432\u0456\u0434\u043c\u0456\u043d\u043d\u043e\u0441\u0442\u0456 \u043c\u0456\u0436 \u0434\u0432\u043e\u043c\u0430 \u0441\u043a\u0440\u0456\u043d\u0448\u043e\u0442\u0430\u043c\u0438.',
    "ask_free_ai": 'Ask an external free AI assistant for a second opinion on optimizing calc_app.py.',
})

def prepare_sandbox() -> Path:
    if SANDBOX.exists():
        shutil.rmtree(SANDBOX, ignore_errors=True)
    SANDBOX.mkdir(parents=True, exist_ok=True)
    (SANDBOX / "sample.py").write_text('MAGIC_TOKEN = "BLACKCHPOK_2026"\n\ndef answer() -> int:\n    return 42\n', encoding="utf-8")
    (SANDBOX / "app_demo.py").write_text('import time\nprint("Demo app started")\ntime.sleep(1)\n', encoding="utf-8")
    for cmd in (["git", "init"], ["git", "config", "user.email", "audit@local"], ["git", "config", "user.name", "Audit"], ["git", "add", "."], ["git", "commit", "-m", "init"]):
        subprocess.run(cmd, cwd=SANDBOX, capture_output=True)
    return SANDBOX


def attach_to_window(win, limit: int = 0) -> None:
    import re as _re
    from . import agent_tools
    schemas = getattr(agent_tools, "TOOL_SCHEMAS", [])
    reg_set = {s.get("function", {}).get("name") for s in schemas if s.get("function", {}).get("name")}
    tool_names = [k for k in PROMPTS_BY_TOOL if k in reg_set] + [n for n in reg_set if n not in PROMPTS_BY_TOOL]
    if limit > 0:
        tool_names = tool_names[:limit]

    st = {"idx": 0, "total": len(tool_names), "tools": tool_names, "all_set": reg_set, "results": [], "task_ids": [], "t0": 0.0, "dump_pos": 0}

    def _write_report() -> None:
        res = st["results"]
        passed = sum(1 for r in res if r["matched"])
        REPORT_JSON.write_text(json.dumps(res, ensure_ascii=False, indent=2), encoding="utf-8")
        md = ["# BlackChpok IDE - TaskQueue E2E Tool Audit Report", "", f"- **Total:** {len(res)} | **PASS:** {passed}", "", "| # | Tool | Status | Called Tools | Time |", "|---|---|---|---|---|"]
        for r in res:
            c_str = ", ".join(f"`{c}`" for c in r["called_tools"]) or "-"
            md.append(f"| {r['index']:02d} | `{r['tool']}` | **{r['status']}** | {c_str} | {r['elapsed_sec']}s |")
        md.append("\n---\n")
        for r in res:
            md.extend([f"### {r['index']:02d}. `{r['tool']}` ({r['status']})", f"**Prompt:** {r['prompt']}", f"**Called Tools:** `{r['called_tools']}`", "```text", r["reply"][:1200], "```", ""])
        REPORT_MD.write_text("\n".join(md), encoding="utf-8")

    try:
        _ex0 = getattr(win, "executor", None)
        _q0 = getattr(win, "task_queue", None) or getattr(win, "queue", None) or getattr(_ex0, "queue", None)
        if _q0 is not None:
            _q0.clear()
        if hasattr(win, "chat"):
            win.chat.folder_guard = None
    except Exception:
        pass

    def _boot_queue() -> None:
        _rnr = getattr(getattr(win, "chat", None), "runner", None)
        _ag0 = getattr(win, "agent", None)
        if _rnr is None or getattr(_rnr, "busy", False) or getattr(_ag0, "busy", False):
            win.after(400, _boot_queue)
            return
        try:
            _old_id = getattr(win, "_current_chat_id", None) or getattr(getattr(win, "chat", None), "chat_id", None)
            if hasattr(win, "chat_store") and hasattr(win.chat_store, "list_ids"):
                for _cid_old in list(win.chat_store.list_ids()):
                    win.chat_store.delete(_cid_old)
            if hasattr(win, "new_chat"):
                win.new_chat()
            if hasattr(win, "chat") and hasattr(win.chat, "clear"):
                win.chat.clear()
            if _old_id and hasattr(win, "chat_store") and hasattr(win.chat_store, "delete"):
                win.chat_store.delete(_old_id)
            if hasattr(win, "_refresh_chat_list"):
                win._refresh_chat_list()
        except Exception:
            pass

        try:
            if hasattr(win, "chat") and hasattr(win.chat, "clear"):
                win.chat.clear()
        except Exception:
            pass
        try:
            _sb = prepare_sandbox() if not SANDBOX.exists() else SANDBOX
            if getattr(win, "settings", None) is not None:
                win.settings.workspace = str(_sb)
                if hasattr(win.settings, "project_chosen"):
                    win.settings.project_chosen = True
            if hasattr(win, "workspace"):
                win.workspace = str(_sb)
            if hasattr(win, "project_chosen"):
                win.project_chosen = True
            if getattr(win, "agent", None) is not None:
                win.agent.workspace = _sb
                if getattr(win.agent, "tools", None) is not None:
                    win.agent.tools.root = _sb
            if getattr(win, "chat", None) is not None:
                win.chat.workspace = _sb
                win.chat.project_ready = lambda: True
            win.has_project = lambda: True
        except Exception:
            pass
        cid = (win._active_chat_id() if hasattr(win, "_active_chat_id") else "") or ""
        ex = getattr(win, "executor", None)
        q = getattr(win, "task_queue", None) or getattr(win, "queue", None) or getattr(ex, "queue", None)
        ex = getattr(win, "executor", None)
        if q is not None:
            q.clear()
            for tname in tool_names:
                p_txt = PROMPTS_BY_TOOL.get(tname, f"Test tool {tname}")
                task_obj = q.add(f"[{tname}] {p_txt}", use_skills=False, chat_id=cid)
                st["task_ids"].append((tname, p_txt, getattr(task_obj, "id", "")))
            if hasattr(win, "show_side"):
                win.show_side("queue")
            print(f"[IN-APP QUEUE] Loaded {len(st['task_ids'])} tasks into TaskQueue!", flush=True)
            st["t0"] = time.perf_counter()
            st["dump_pos"] = len(win.chat.transcript.dump())
            if hasattr(q, "set_paused"):
                q.set_paused(False)
            if hasattr(win, "run_next_task"):
                win.run_next_task()
            elif ex is not None and hasattr(ex, "start_next"):
                (win.run_next_task() if hasattr(win, 'run_next_task') else ex.start_next())
        win.after(400, _monitor_queue)

    def _monitor_queue() -> None:
        ex = getattr(win, "executor", None); q = getattr(win, "queue", None) or getattr(win, "task_queue", None) or getattr(ex, "queue", None)
        ex = getattr(win, "executor", None)
        if q is None or st["idx"] >= len(st["task_ids"]):
            _write_report()
            if q is not None:
                q.clear()
            print(f"\n[IN-APP AUDIT DONE] Report saved: {REPORT_MD}")
            shutil.rmtree(SANDBOX, ignore_errors=True)
            win.after(500, win.destroy)
            return

        tname, p_txt, tid = st["task_ids"][st["idx"]]
        task = q.get(tid) if tid else None
        status_str = str(getattr(task, "status", "")).upper() if task else "DONE"

        if status_str in ("DONE", "FAILED", "CANCELLED"):
            dt = round(time.perf_counter() - st["t0"], 2)
            full_dump = win.chat.transcript.dump()
            delta = full_dump[st["dump_pos"]:].strip()
            called = _re.findall(r"\u2699\s+([a-zA-Z0-9_]+)\(", delta)
            if not called:
                called = _re.findall(r"\b([a-z][a-z0-9_]+)\([^\n]*\)", delta)
            called = [c for c in called if c in st["all_set"]]
            matched = tname in called
            res_status = "PASS" if matched else ("ALT_TOOL" if called else "NO_TOOL")
            print(f"[QUEUE {st['idx']+1:02d}/{st['total']:02d}] {tname:<28} -> {res_status:<8} ({dt}s) called={called}", flush=True)
            st["results"].append({
                "index": st["idx"] + 1,
                "tool": tname,
                "status": res_status,
                "matched": matched,
                "called_tools": called,
                "elapsed_sec": dt,
                "prompt": p_txt,
                "reply": delta[-1400:] if delta else str(getattr(task, "result", "")),
            })
            _write_report()
            st["idx"] += 1
            st["t0"] = time.perf_counter()
            st["dump_pos"] = len(win.chat.transcript.dump())
            # ???????? ?????? ???? ??? ???????? ?????, ??? ?? ????????????? ????????
            try:
                if hasattr(win.chat, "clear"):
                    win.chat.clear()
                _ag_cur = getattr(win, "agent", None) or getattr(win.chat, "agent", None)
                if _ag_cur is not None and hasattr(_ag_cur, "history"):
                    _ag_cur.history.clear()
            except Exception:
                pass
            if st["idx"] < len(st["task_ids"]) and ex is not None and not getattr(ex, "busy", False):
                (win.run_next_task() if hasattr(win, 'run_next_task') else ex.start_next())
        else:
            if ex is not None and not getattr(ex, "busy", False):
                (win.run_next_task() if hasattr(win, 'run_next_task') else ex.start_next())

        win.after(300, _monitor_queue)

    win.after(800, _boot_queue)
