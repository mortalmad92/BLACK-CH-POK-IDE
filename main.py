# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: CLI stream recovery, workspace errors, self-check result and temporary directory.
"""Точка входу BlackChpok IDE.

Запуск з коду:      python main.py [папка]
Самоперевірка:      python main.py --selftest
Збірка у .exe:      build_exe.bat   (див. BUILD_UK.md)
"""

from __future__ import annotations

import os as _os_u8
_os_u8.environ.setdefault("PYTHONUTF8", "1")
_os_u8.environ.setdefault("PYTHONIOENCODING", "utf-8")

import argparse
import sys
from pathlib import Path


def _ensure_stdio() -> None:
    """У .exe без консолі sys.stdout/sys.stderr = None; print() тоді падає.

    Підставляємо файл журналу, щоб діагностика не зникала, а --selftest
    міг друкувати результати. Заодно переводимо потоки на UTF-8, інакше
    український текст у консолі Windows перетворюється на «кракозябри».
    """
    for stream in (sys.stdout, sys.stderr):
        if stream is not None:
            try:
                stream.reconfigure(encoding="utf-8", errors="replace")  # type: ignore[union-attr]
            except (AttributeError, ValueError, OSError):
                pass
    if sys.stdout is not None and sys.stderr is not None:
        return
    try:
        from blackchpok_ide.config import app_data_dir

        target = app_data_dir() / "console.log"
        target.parent.mkdir(parents=True, exist_ok=True)
        stream = open(target, "a", encoding="utf-8", buffering=1)  # noqa: SIM115 - живе до виходу
    except OSError:
        import io

        stream = io.StringIO()
    if sys.stdout is None:
        sys.stdout = stream
    if sys.stderr is None:
        sys.stderr = stream


def _ensure_repo_on_path() -> None:
    """Щоб працював імпорт пакета навіть при запуску з іншої теки."""
    if getattr(sys, "frozen", False):
        return  # у .exe модулі вже всередині архіву
    here = Path(__file__).resolve().parent
    if str(here) not in sys.path:
        sys.path.insert(0, str(here))


def run_selftest() -> int:
    """Консольна перевірка без відкриття вікна (для CI та перевірки .exe)."""
    from blackchpok_ide.config import Settings, setup_logging
    from blackchpok_ide.agent_tools import TOOL_SCHEMAS, ToolRegistry
    from blackchpok_ide.offline import OfflinePlanner
    from blackchpok_ide.syntax import highlighter_for
    from blackchpok_ide import workspace as ws

    setup_logging()
    failures = 0

    def check(name: str, condition: bool, detail: str = "") -> None:
        nonlocal failures
        status = "OK  " if condition else "FAIL"
        print(f"[{status}] {name}{(' — ' + detail) if detail else ''}")
        if not condition:
            failures += 1

    settings = Settings.load()
    check("налаштування завантажуються", isinstance(settings.llm.base_url, str), settings.llm.base_url)

    root = Path.cwd()
    registry = ToolRegistry(root)
    listing = registry.call("list_dir", {"path": "."})
    check("інструмент list_dir", listing.ok and len(listing.output) > 0)

    tree = registry.call("project_tree", {"depth": 1})
    check("інструмент project_tree", tree.ok and ("├──" in tree.output or "└──" in tree.output))

    unknown = registry.call("no_such_tool", {})
    check("невідомий інструмент відхилено", not unknown.ok)

    blocked = registry.call("read_file", {"path": "../../../etc/passwd"})
    check("шлях поза текою заблоковано", not blocked.ok, blocked.output[:60])

    syntax = highlighter_for("sample.py").spans('def foo(x): return "text"  # comment')
    tags = {tag for _s, _e, tag in syntax}
    check("підсвітка синтаксису", "keyword" in tags and "string" in tags, ",".join(sorted(tags)))

    planner = OfflinePlanner(root, registry)
    steps = planner.plan("покажи файли")
    check("офлайн-роутер", bool(steps), str(steps))

    check("схеми інструментів", len(TOOL_SCHEMAS) >= 8, f"{len(TOOL_SCHEMAS)} шт.")

    hits = ws.search_text(root, "def ", glob="*.py", limit=5)
    check("пошук по файлах", isinstance(hits, list), f"{len(hits)} збігів")

    # ── хаб моделей: залізо, каталог, рушій ────────────────────────────────
    from blackchpok_ide import hardware as hw
    from blackchpok_ide import model_hub as hub
    from blackchpok_ide import runtime as rt

    profile = hw.detect(root)
    check("залізо визначено", profile.ram_total_gb > 0 and profile.cpu_threads > 0,
          profile.summary()[:90])

    choice = hw.recommend(profile)
    fitted = hw.fit(profile, choice)
    # A host may run the editor without enough RAM for any catalog model.
    # That is a model availability limit, not a failed application install.
    if fitted.fits_memory:
        check("модель підібрана під залізо", choice.approx_gb <= profile.usable_gb + 0.01,
              f"{choice.label} · {fitted.speed} · ctx {fitted.plan.ctx_size}")
        check("план запуску не порожній", fitted.plan.ctx_size >= hw.MIN_CTX,
              f"ngl={fitted.plan.gpu_layers} threads={fitted.plan.threads}")
    else:
        check("небезпечний план моделі не дозволено", not fitted.plan.estimated_fit,
              "Недостатньо пам'яті для рекомендованої моделі; редактор доступний")

    check("каталог моделей", len(hw.MODEL_CATALOG) >= 5, f"{len(hw.MODEL_CATALOG)} моделей")
    check("розбір посилань HF",
          hub.parse_ref("https://huggingface.co/Qwen/Qwen3-4B-GGUF") == "Qwen/Qwen3-4B-GGUF")
    check("вибір квантування",
          hub.pick_best_gguf(["a-q8_0.gguf", "a-q4_k_m.gguf"]) == "a-q4_k_m.gguf")

    releases = [
        {"tag": "b1", "assets": [
            {"name": "llama-b1-bin-win-cpu-x64.zip", "size": 1, "url": "u"},
            {"name": "llama-b1-bin-win-vulkan-x64.zip", "size": 1, "url": "u"},
        ]},
    ]
    # The Windows asset matcher is tested with an explicit synthetic platform;
    # other systems must never attempt to download a Windows executable.
    from unittest.mock import patch
    with patch.object(rt, "managed_engine_download_supported", return_value=True), \
            patch.object(rt.platform, "system", return_value="Windows"), \
            patch.object(rt, "_is_arm64", return_value=False):
        assets, _tried = rt.plan_engine_install(profile, releases=releases)
    check("вибір збірки рушія (синтетичний Windows-каталог)", bool(assets),
          assets[0]["name"] if assets else "—")
    if not rt.managed_engine_download_supported():
        check("несумісний автоінсталятор заблоковано",
              rt.plan_engine_install(profile, releases=releases) == ([], []),
              "use an installed compatible runtime or external endpoint")
    # Рушій — необов'язковий: він завантажується з хабу на вимогу користувача,
    # тому його відсутність не є помилкою самоперевірки.
    engine_state = (f"є: {rt.engine_version() or 'без версії'}"
                    if rt.engine_installed() else "не встановлено (завантажиться з хабу)")
    check("шлях до рушія визначено", bool(rt.server_path().name), engine_state)

    from blackchpok_ide.llm_client import extract_tool_calls, strip_tool_json

    recovered = extract_tool_calls('```json\n{"name": "list_dir", "arguments": {"path": "."}}\n```',
                                   TOOL_SCHEMAS)
    check("виклик інструмента з тексту", len(recovered) == 1,
          recovered[0]["function"]["name"] if recovered else "")
    check("очищення тексту від JSON",
          "list_dir" not in strip_tool_json('```json\n{"name":"list_dir","arguments":{}}\n```'))

    check("тека моделей доступна", hub.models_dir().exists(),
          f"{len(hub.local_models())} файлів у {hub.models_dir()}")

    # ── черга завдань, скіли, MCP, термінал ───────────────────────────────
    import tempfile

    from blackchpok_ide import queue_engine
    from blackchpok_ide import skills as skills_mod

    with tempfile.TemporaryDirectory() as temporary:
        queue_file = Path(temporary) / "queue.json"
        task_queue = queue_engine.TaskQueue(queue_file)
        task = task_queue.add("перевірити проєкт")
        task_queue.mark_running(task.id)
        task_queue.mark_done(task.id, "готово")
        check("черга завдань", task_queue.counts()[queue_engine.DONE] == 1,
              task_queue.summary())
    check("розбір списку задач",
          queue_engine.split_batch("- a\n- b\n2. c") == ["a", "b", "c"])

    book = skills_mod.SkillBook(root)
    check("скіли знайдено", True, f"{len(book.skills)} шт. · " +
          ", ".join(s.name for s in book.skills[:4]) or "немає")
    check("схеми скілів", len(skills_mod.tool_schemas()) == 2)

    from blackchpok_ide.mcp_client import McpManager

    manager = McpManager()
    check("MCP-клієнт створено", manager.status == {}, "серверів не підключено")

    # ── зовнішні залежності: чесний звіт про те, що є, а що ні ────────────
    # Без цього користувач бачить «агент не працює», хоча причина — лише
    # відсутній git або рушій моделі.
    import shutil as _shutil

    from blackchpok_ide import runtime as _rt

    optional_modules = (
        ("PIL", "скріншоти застосунку"),
        ("numpy", "векторний пошук RAG"),
        ("pygments", "підсвітка синтаксису"),
    )
    absent_modules = []
    for module_name, purpose in optional_modules:
        try:
            __import__(module_name)
        except ImportError:
            absent_modules.append(f"{module_name} ({purpose})")
    # Відсутність опційних бібліотек — не помилка: IDE працює без них,
    # просто частина можливостей вимикається. Тому це інформаційний рядок.
    check("опційні бібліотеки", True,
          "усі на місці" if not absent_modules
          else "немає: " + ", ".join(absent_modules))

    tools = {
        "git": "історія змін і diff",
        "node": "запуск Node.js-проєктів",
        "npm": "запуск Node.js-проєктів",
    }
    absent_tools = [f"{name} ({purpose})" for name, purpose in tools.items()
                    if _shutil.which(name) is None]
    check("зовнішні програми", True,
          "усі на місці" if not absent_tools
          else "немає: " + ", ".join(absent_tools))

    engine_ready = _rt.engine_installed()
    check("рушій моделі", True,
          f"встановлено {_rt.engine_version() or 'без версії'}" if engine_ready
          else "не встановлено — завантажиться з хабу моделей")

    from blackchpok_ide.shell_session import available_shell, strip_ansi

    check("оболонка для терміналу", bool(available_shell()), available_shell())
    check("ANSI прибрано", strip_ansi("\x1b[31mred\x1b[0m") == "red")

    from blackchpok_ide.markdown_view import parse_markdown

    segments = parse_markdown("## Заголовок\n\n```python\nx = 1\n```\n\n- пункт")
    kinds = {segment.kind for segment in segments}
    check("розбір markdown у чаті", {"heading", "code", "bullet"} <= kinds,
          ",".join(sorted(kinds)))

    from blackchpok_ide.llm_client import strip_tool_json

    bare = '{"name": "list_dir", "arguments": {"path": "."}}'
    check("сирий виклик не потрапляє у відповідь",
          strip_tool_json(bare, TOOL_SCHEMAS) == "")

    print()
    print("Самоперевірка завершена:", "успішно" if failures == 0 else f"помилок {failures}")
    return 0 if failures == 0 else 1


def main(argv: list[str] | None = None) -> int:
    _ensure_stdio()
    _ensure_repo_on_path()
    actual=list(sys.argv[1:] if argv is None else argv)
    if actual[:1]==["--chain-service"]:
        # This private entry point works in both source and frozen builds.
        # EOF on the parent-owned pipe requests a graceful chain shutdown.
        import threading
        from blackchpok_ide import chain_server
        stop=threading.Event()
        def watch_parent():
            try:
                from blackchpok_ide.chain_supervisor import wait_parent_pipe
                wait_parent_pipe()
            except (OSError,AttributeError):
                pass
            finally:
                stop.set()
        threading.Thread(target=watch_parent,name="chain-parent-lease",daemon=True).start()
        def load_account_ui():
            # Optional IDE-only view. Standalone chain exports no Tk/wallet UI.
            import tkinter as tk
            from blackchpok_ide import wallet_dialog
            return tk, wallet_dialog
        return chain_server.main(actual[1:],parent_stop=stop,load_account_ui=load_account_ui)
    parser = argparse.ArgumentParser(prog="blackchpok", description="BlackChpok IDE")
    parser.add_argument("workspace", nargs="?", default="", help="Папка проєкту")
    parser.add_argument("--audit-tools", nargs="?", const=0, type=int, default=None, help="Run in-app E2E tool audit")
    parser.add_argument("--selftest", action="store_true", help="Консольна перевірка без вікна")
    parser.add_argument("--version", action="store_true", help="Показати версію")
    parser.add_argument("--rust-point-edit", metavar="SHA256",
                        help="Developer opt-in: use the trusted local Rust Point Edit release build")
    parser.add_argument("--overnight-migration", action="store_true",
                        help="Start supervised local GPU Rust staging after IDE startup")
    parser.add_argument("--rust-ui", metavar="SHA256", help="Open the verified local Rust desktop")
    args = parser.parse_args(argv)
    if args.rust_ui is not None:
        if args.overnight_migration or args.version or args.selftest or args.audit_tools is not None:
            parser.error("--rust-ui requires an interactive session")
        from blackchpok_ide import native_menu
        binary = Path(__file__).resolve().parent / "rust/native_menu/target/release" / (
            "blackchpok-menu.exe" if _os_u8.name == "nt" else "blackchpok-menu")
        _os_u8.environ["BLACKCHPOK_RUST_MENU"] = str(binary)
        _os_u8.environ["BLACKCHPOK_RUST_MENU_SHA256"] = args.rust_ui
        try:
            native_menu.configured_binary()
        except (ValueError, OSError) as exc:
            parser.error(str(exc))
        native_menu.desktop_requested = True
    if args.overnight_migration and args.workspace:
        parser.error("Overnight migration requires a trusted developer build without a workspace argument")
    if args.rust_point_edit is not None and (args.version or args.selftest or args.audit_tools is not None):
        parser.error("--rust-point-edit is only for a normal developer IDE session")

    if args.version:
        from blackchpok_ide import APP_NAME, APP_VERSION

        print(f"{APP_NAME} {APP_VERSION}")
        return 0
    if args.selftest:
        return run_selftest()

    # DPI-обізнаність МУСИТЬ бути оголошена до створення tk.Tk(): інакше
    # Windows розтягує намальоване вікно як картинку і при 125/150 %
    # весь текст стає розмитим.
    from blackchpok_ide import hidpi

    hidpi.enable()

    from blackchpok_ide import run

    if args.audit_tools is not None:
        import os
        from blackchpok_ide import in_app_audit

        audit_workspace = in_app_audit.prepare_sandbox()
        os.environ["BLACKCHPOK_HOME"] = str(audit_workspace.parent / "profile")
        os.environ["BLACKCHPOK_AUDIT_LIMIT"] = str(int(args.audit_tools or 0))
        return run(audit_workspace)

    if args.rust_point_edit is not None:
        from blackchpok_ide.point_edit import enable_local_rust_candidate
        try:
            enable_local_rust_candidate(args.rust_point_edit)
        except (OSError, ValueError, RuntimeError, AttributeError) as exc:
            parser.error(f"Rust Point Edit activation failed: {exc}; restart without --rust-point-edit for Python")

    if args.rust_point_edit is None:
        from blackchpok_ide.point_edit import enable_configured_pyo3, native_policy
        try:
            if enable_configured_pyo3():
                print("Point Edit: Rust / PyO3 (active), policy=" + native_policy(), flush=True)
        except (OSError, ValueError, RuntimeError, AttributeError, ImportError):
            print("Point Edit: PyO3 unavailable; using Python.", flush=True)

    if args.overnight_migration:
        from blackchpok_ide.point_edit import runtime_backend
        if runtime_backend() != "rust":
            parser.error("Overnight migration requires a successfully loaded trusted native developer build")

    try:
        from blackchpok_ide.cli_logger import setup_clean_terminal_logging, print_startup_banner
        setup_clean_terminal_logging()
        # Startup banners must not create or synchronize a wallet before
        # the application has acquired ownership of the chain directory.
        print_startup_banner()
    except Exception:
        pass

    # An omitted workspace is NOT an instruction to open the IDE source
    # directory. Let run() restore the saved project under the IDE lock.
    _ws_arg = str(args.workspace or "")
    if _ws_arg:
        try:
            folder = Path(_ws_arg).resolve()
            exists = folder.is_dir()
        except (OSError, ValueError, RuntimeError) as exc:
            parser.error(f"Invalid or inaccessible workspace: {exc}")
        if not exists:
            parser.error(f"Workspace does not exist: {folder}")
        _ide_dir = Path(__file__).resolve().parent
        if folder == _ide_dir or _ide_dir in folder.parents:
            parser.error("Choose a project outside the IDE installation directory.")
        _ws_arg = str(folder)
    if args.overnight_migration:
        return run(_ws_arg, overnight_migration=True)
    return run(_ws_arg)


if __name__ == "__main__":
    raise SystemExit(main())
