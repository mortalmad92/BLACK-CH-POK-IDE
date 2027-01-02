# BlackChpok engineering handoff

RUST 0.1.0-dev.21 · tested product revision 2214d9ee8bcb283ae45d6b710720900fa1711e43 · development only.
Check newer runs before acting. Follow [AGENTS](../AGENTS.md) and the [delivery order](blackchpok_roadmap.md).

Use the [Python/Tk design references and porting instructions](blackchpok_design_restore_uk.md) for every IDE screen. The Rust workbench has archive preferences, highlighted read-only file tabs and Model Hub navigation. Chat search now reads bounded windows across the complete addressable queue history (including frozen pages), matching case-insensitive goals, chat IDs and accepted result text without matching unaccepted results or changing the queue. It preserves the ordinary task page and unsent draft, supports clear/Esc, debounced search, active/archive filtering and exact result opening. Provenance: main/STABLE chat_list_panel.py blob 5d08cf5 and chat_store.py search, STABLE docs/ui-redesign/10-chat-history.png. Global chat listing/search now uses bounded unique chat-ID cursor pages, including active/archive filtering before pagination, and independent exact-workspace transcript pages in durable queue order. Read-only workers preserve the task-center view and drafts, hydrate accepted results only for the selected transcript page and do not change the queue. The result list is ordered by chat ID, not last activity; visual and long-history latency acceptance remain open. The command palette restores the shared main/STABLE 0c9e3c4 palette.py token/shortcut filtering, first-result selection, bounded arrow navigation, double-click/Enter/Execute and Cancel, with EN/UK result counts and empty state. Historical Tk palette.png and STABLE native workspace picker were reviewed. Palette hosted CI 53302358927 on db57ed6 passed IDE/crypto Linux jobs; Windows release layout was skipped. Search-window revision 09e0654 passed Linux IDE/crypto CI 53303295296 (Windows layout skipped). New global cursor and scoped transcript regression coverage has not run on this revision. Editing parity and matched running-window visual acceptance across sizes remain open.

## Desktop workbench

STABLE 40d1559 rust/native_menu/src/blackchpok_workspace.rs and docs/tk-reference/main-explorer.png guide the native split layout, platform fonts, cards and command palette. Preserve the independent agent draft until explicit transfer or accepted live submission. The current editor remains a guarded preview. Local Windows IDE tests passed 259 with 9 ignored. Visual review covered the Ukrainian desktop at normal and maximized sizes. The earlier hosted results below apply only to the recorded revisions.

## Verified paths

- The Linux file-resume process test and IDE comparison against the independently ingested Light Node passed. Keep the isolated host provisioning and explicit --ignored test invocation in [Platform Verification](../.github/workflows/blackchpok_platform_verification.yml).
- The Windows hosted V5 model, Guardian compiler, exact approval and durable edit test passed. A 32-step loop was reported as context exhaustion. Keep separate step, edit and context errors and preserve literal goal examples. Do not increase the context window to address a tool loop.
- See the [ledger](blackchpok_progress.md) for exact runs and the [source index](blackchpok_reference.md) for history.

## Next runnable work

1. Exercise protected installation and ordinary IDE launch against the installed Chain and Light Node. On the local Windows development host all three binaries report the same version but neither service is registered. Use the existing paired preflight, explicit provisioning and service controls. Do not treat co-located executables as trusted. Confirm each role remains independent after IDE exit and restart.
2. Connect the authenticated transport to the installed role lifecycle and verify interrupted testnet catch-up, externally retained receipts and Explorer agreement. Keep live keys and funds out of fixtures.
3. Verify the installed model and compiler with independent host admission before ordinary agent Start. The hosted test does not admit a local model or DLL. Run the full platform, release layout and portability matrices for the integrated candidate. Physical second-PC recovery and remaining roadmap obligations are open.
