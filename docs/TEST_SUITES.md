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
