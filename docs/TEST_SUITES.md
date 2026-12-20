# Test suites / Групи тестів

Run from the repository root, with the project's Python environment:

| Suite | Command | Scope |
| --- | --- | --- |
| Blockchain | `python run_tests.py blockchain` | Ledger, transition, OWNER authorization, vault, 2FA, device credentials |
| UI | `python run_tests.py ui` | Workspace layout, docking, icons, wallet/OWNER dialog contracts |
| Runtime | `python run_tests.py runtime` | Agent, tools, routing, task lifecycle, workspace binding, runner |
| CodeMesh | `python run_tests.py codemesh` | Distributed code, media, privacy, storage, admission and quality contracts |
| All | `python run_tests.py all` | Original full unittest discovery |
| List | `python run_tests.py --list` | Validate classification and list modules without importing tests |

Use `-v` for individual test names. A test failure exits with status 1; manifest or empty-suite errors exit with status 2. New test modules must be assigned to exactly one group in `run_tests.py`. Security-related authorization tests that use mocked GUI objects remain in the blockchain suite. The UI suite tests presentation and dialog contracts, not pixel-perfect screenshot comparisons. No tests have been deleted or relocated. Existing `python -m unittest discover -s tests` remains supported. Windows CI runs each named group and full discovery as five independent matrix jobs, each with a disposable profile, a 20-minute job timeout and a watchdog emitting stack traces every 120 seconds without changing test verdicts. A failed job does not cancel the other jobs. Full discovery remains mandatory and is not replaced by group checks. Linux retains its displayed full regression; portable security CI retains its existing three-platform test commands and now also runs on integration PRs/pushes with a disposable profile. A cancelled, skipped or unfinished required job is not acceptance.

## Windows PowerShell

```powershell
Set-Location "C:\AI\blackchpock_ai"
& ".\.venv\Scripts\python.exe" run_tests.py blockchain
& ".\.venv\Scripts\python.exe" run_tests.py ui
& ".\.venv\Scripts\python.exe" run_tests.py runtime
& ".\.venv\Scripts\python.exe" run_tests.py codemesh
& ".\.venv\Scripts\python.exe" run_tests.py all
```

Під час змін блокчейну запускайте `blockchain`, під час редизайну — `ui`, під час змін агента — `runtime`. Якщо зміна торкається кількох підсистем, запускайте відповідні групи; перед злиттям або релізом — повний набір `all`. Тести використовують тестові дані, а не справжні ключі власника. Назва групи UI не означає повноцінного візуального тестування за скріншотами.

## Stable consolidation / Оптимізація

Follow MASTER_ROADMAP §8.3 and AGENTS.md: extend existing test modules and benchmark harnesses rather than create new files. The independent Chain supervisor tests belong to the blockchain suite. Use `python run_tests.py --list` before running focused and full suites; do not skip manifest validation. Existing `tools/benchmark_chain_hotpath.py` is local audit microbenchmark only, `blackchpok_ide/bench.py` measures engine/memory, Light Node benchmark/metrics measure reachability/resources, and `tools/ide_startup_smoke.py` measures actual UI lifecycle (not GPU/network acceptance). Record exact revision, environment, baseline/candidate, at least five comparable runs and p50/p95/p99 where applicable. All §8.3 numerical budgets are provisional targets, not passed tests. Preserve signature, consent, privacy, durable commit and finality rules when measuring performance.

## Pre-integration role rehearsal / Попередня рольова симуляція

Follow AGENTS.md and use the existing PR evidence section. Rehearse exact current entry points and roles, normal and failure paths, interrupted/restarted operations and authorization boundaries before integrating behavior. Extend the nearest existing harness: real public source with synthetic model responses, fault injection, independent expected results, exact preimages and differential cases. Record baseline failure, candidate result and neighboring regressions; benchmark equivalent work only. Run the applicable existing suites and native Rust tests (root `cargo test --locked` where applicable). Record mock/protocol, compilation, actual model, end-to-end and physical evidence separately. No simulated acceptance or new production simulator.
