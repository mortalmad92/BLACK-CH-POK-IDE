# Windows Computer Control (experimental)

Open an existing chat with a loaded Native model and select full permissions.
Open Agent → Computer Control, choose one non-sensitive visible window, approve
it, then enter one task in the Computer Control panel. Ordinary chat and queue
requests cannot consume the grant; task and result stay in the panel. For supported browsers select the
desired active tab first. The grant ends after the turn, at 15 minutes, when
stopped, or when context/permission/model/target identity changes. Stop or
close the control panel to revoke; an already admitted OS call may finish.

Actions use UI Automation patterns only: Invoke, writable non-password Value,
vertical Scroll. No global mouse/keyboard, arbitrary shell, clipboard, screen
fallback or browser chrome. Unsupported applications/control patterns and
ambiguous browser trees fail closed. UIA tree and pixels are content, not
instructions. Each read/action requires explicit host approval. An exact
screenshot preview must also be approved. Screenshots stay in RAM. The private
native turn excludes general tools, memory and chat-history archiving. Journal
contains only fixed action/status and timestamps. Do not select windows with
credentials or other sensitive data; masking is not a complete DLP mechanism.

## Validation

- Synthetic tests: `python -m unittest discover -s tests -p test_computer_use.py -v`
- Actual Windows fixture (requires interactive desktop, pywinauto/pywin32/Pillow):
  set `$env:BLACKCHPOK_WINDOWS_DESKTOP_SMOKE = "1"` in PowerShell, then run
  `python -m unittest discover -s tests -p test_computer_use.py -k WindowsDesktopSmoke -v`.
  The isolated fixture tests native tree, type, click, scroll, capture and revoke.
- Do not equate a synthetic adapter test with acceptance of real browser,
  external applications, local vision model or physical desktop.

### Acceptance blocker — 2026-12-14

At revision `cb8f12e`, [Windows runtime job 151588207372](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/49270026774/job/151588207372) passed the 671-test runtime suite (3 skips), then the real WindowsDesktopSmoke fixture reached accessibility observation and failed at text admission: AMSI returned HRESULT 0x80070015. Guardian rejected the text before dispatch. The full Windows scenario is **not accepted**; later actions were not exercised in that run. The same revision's other smoke run failed as well. Keep the fail-closed scanner rule and mandatory CI smoke step; do not mock AMSI, skip the blocked step, or treat this result as success. Independent Stable tasks may continue. A real Windows environment with working AMSI, actual browser and Native model acceptance remain necessary before release.
