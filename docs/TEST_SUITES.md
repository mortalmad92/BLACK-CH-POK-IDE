# Test suites / Групи тестів

Run from the repository root, with the project's Python environment:

| Suite | Command | Scope |
| --- | --- | --- |
| Blockchain | `python run_tests.py blockchain` | Ledger, transition, OWNER authorization, vault, 2FA, device credentials |
| UI | `python run_tests.py ui` | Workspace layout, docking, icons, wallet/OWNER dialog contracts |
| Runtime | `python run_tests.py runtime` | Agent, tools, routing, task lifecycle, workspace binding, runner |
| All | `python run_tests.py all` | Original full unittest discovery |
| List | `python run_tests.py --list` | Validate classification and list modules without importing tests |

Use `-v` for individual test names. A test failure exits with status 1; manifest or empty-suite errors exit with status 2. New test modules must be assigned to exactly one group in `run_tests.py`. Security-related authorization tests that use mocked GUI objects remain in the blockchain suite. The UI suite tests presentation and dialog contracts, not pixel-perfect screenshot comparisons. No tests have been deleted or relocated. Existing `python -m unittest discover -s tests` remains supported. Windows CI runs the named groups and full discovery; the existing portable security CI remains unchanged.

## Windows PowerShell

```powershell
Set-Location "C:\AI\blackchpock_ai"
& ".\.venv\Scripts\python.exe" run_tests.py blockchain
& ".\.venv\Scripts\python.exe" run_tests.py ui
& ".\.venv\Scripts\python.exe" run_tests.py runtime
& ".\.venv\Scripts\python.exe" run_tests.py all
```

Під час змін блокчейну запускайте `blockchain`, під час редизайну — `ui`, під час змін агента — `runtime`. Якщо зміна торкається кількох підсистем, запускайте відповідні групи; перед злиттям або релізом — повний набір `all`. Тести використовують тестові дані, а не справжні ключі власника. Назва групи UI не означає повноцінного візуального тестування за скріншотами.
