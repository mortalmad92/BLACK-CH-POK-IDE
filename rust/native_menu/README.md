# Native desktop and menu

Build the isolated candidate with `cargo build --release --locked --manifest-path rust/native_menu/Cargo.toml`. Check the provenance and SHA-256 of the local release executable. Run `python main.py --rust-ui SHA256` with that trusted digest. Omit the flag for the ordinary IDE. Closing the Rust window returns to the existing host. A binary mismatch refuses the explicit launch.

The desktop uses dedicated stdin/stdout pipes. Frames have a one-byte type and little-endian u32 payload size capped at 256 KiB. Menus carry a revision and the existing BCMENU2 snapshot. Only the host maps selections to callbacks. Background threads transfer bytes and the UI loops own their widgets. This is a trusted local renderer with access to bounded private editor, terminal and chat data. Do not log or upload these frames. This developer mode still requires Tk.

## Target architecture — Rust full-stack migration

Owner decision (2026-12-18): the existing BCUI1 desktop is a compatibility renderer, not the final architecture. Future work migrates complete functional slices directly to Rust, including their UI, service logic, state/persistence and tests. Do not extend Python IPC solely to port a panel's appearance. Reuse shared native services rather than duplicating functionality. Each replacement must verify parity, authorization, recovery and standalone execution without Python/Tk. The complete existing Python host, launchers and tests remain available even after individual replacements pass acceptance, until full application migration and integrated cross-platform acceptance are complete and the owner explicitly approves retirement. No unimplemented control or mock snapshot counts as migrated. English is primary/default; Ukrainian is secondary. Cross-platform and release acceptance remain mandatory.

## Rust-first roadmap features

Approved new roadmap functionality is implemented directly in the native Rust architecture, with real services and state, persistence where applicable, and end-to-end tests. It may be added alongside migration when prerequisites are satisfied; do not introduce new Python UI/service implementations merely as intermediate ports. Prefer extending the existing shell and shared native services. Keep all existing host functionality available throughout the full migration, including already ported functionality. Do not duplicate new Rust-only features in Python solely for legacy parity. Track new feature completion separately from legacy migration parity. The same Guardian, bilingual, multiplatform and release requirements apply.

## Local chat in the standalone desktop

The source build reserves loopback UDP 47831 while the native desktop is open. A second native desktop exits before creating a window. A port conflict also prevents startup. The guard is scoped to one OS network namespace. Old builds and Python have separate behavior.

Open **Model → Local models · GGUF**. Select a trusted GGUF in the workspace's `models/` directory. Expand the tensor summary to see payload and storage types. KV estimates are independent of runtime settings. A header-only result does not enable loading.

Choose **Load for local chat** to start the existing trusted `userdata/runtime/llama-server` (with .exe on Windows) relative to the source installation. The worker runs offline on authenticated loopback with one slot, 4096 context and GPU offload requested. No downloads. Enter sends and Shift+Enter inserts a newline. Context includes up to eight completed pairs from this chat in memory, capped at 32 KiB and trimmed to fit the measured prompt and up to 1024 output tokens. Switching Context off clears those pairs without erasing visible messages. Replies stream into the transcript as the local server generates text. Stopping leaves the partial reply marked as interrupted. No tools, implicit project context, or persistent conversation history. **Stop and unload** cancels generation and retains the draft. Use the model window to unload an idle model. Closing normally also releases the owned child.

The opt-in test `real_chat_buttons` requires BLACKCHPOK_MODEL_TEST_ROOT and BLACKCHPOK_MODEL_TEST_FILE (workspace-relative models/name.gguf). It runs headless egui against real hardware. Use a trusted source checkout and a free model runtime.

## Standalone native workspace (IDE-06 candidate)

Build once per platform from the repository root and rebuild after source updates with the default Cargo target directory.

    cargo build --release --locked --manifest-path rust/native_menu/Cargo.toml

| Platform | Root launcher |
| --- | --- |
| Windows | `run_native_ide.bat` |
| Linux X11 / Wayland | `./run_native_ide.sh` |
| macOS | `run_native_ide.command` in Finder or `./run_native_ide.sh` |

The default workspace is the repository. Pass one quoted folder path to open another trusted project. For an archive without executable bits use `sh ./run_native_ide.sh`. These launchers never install dependencies or fall back to Python.

Click a six-dot grip to swap sides or drag it to the desired half of the window. The explorer/chats, agent, project search and code cards move independently. Drag editor tabs to reorder. Use File to save or restore the layout including visibility, widths and composer height. Older sessions remain readable. Older builds cannot read custom BCSESSION3 layouts.


After building the existing locked native crate, run the executable directly:
`blackchpok-menu --native-workspace /absolute/path/to/trusted/workspace`.
Startup requires no Python, Tk or model server. This is a real manual editor
slice, not the complete IDE. It reuses the emblem, palette, syntax highlighter
and bilingual controls. It supports bounded directory browsing, UTF-8
(including BOM) file editing, literal in-buffer search, Ctrl+S, discard
confirmation and exact preimage/re-read checks. Filesystem work is on a
background worker. Saves retain a uniquely named .chpok-native-backup-* file
in the same directory and stage the replacement there. Existing .bak files
are not touched. Unsupported encodings, large files (>512 KiB), excluded
directories and links/reparse entries are refused. Unix hardlinks are
refused; Windows hardlink identity and hostile concurrent path replacement
require additional platform-specific acceptance. This is a cooperative
manual trusted-workspace editor, not a filesystem security sandbox or
agent write interface. Keep the original IDE for full functionality,
automatic recovery, multi-tab editing, agent/model features and legacy
encoding/backup handling. Theme/language toggles are session-local in this
candidate. Default is English. No legacy data format migration is claimed.

CI adds a real Linux display smoke for this standalone mode, plus Rust
filesystem tests on all three OS targets. No new dependencies or lock changes.

### Standalone editor: tabs and explicit session restore

Up to 32 tabs retain separate drafts, search terms, editor identities and
save receipts. Switching tabs does not discard unsaved text. Closing a dirty
tab or exiting with any dirty tab requires explicit discard confirmation.
Save and Restore session are explicit, only available when all tabs are
clean. The workspace-local .chpok-native-session stores relative paths,
active tab, language and theme, never draft contents. It refuses corrupted
or foreign files rather than overwriting them. Restoring reopens current
disk revisions and reports missing/unreadable files. No automatic crash
recovery of unsaved drafts is claimed. Do not publish session or backup
files; exclude .chpok-native-* in any workspace's version control.
The Changes toggle shows a bounded red/green changed range against the
last opened/saved revision. It is not a minimal diff or agent operation
history. Full IDE-08 live edit parity remains outstanding.

### Native file creation and project search

The file panel creates an empty file or directory in the currently selected
folder using exclusive creation; names that escape the folder, platform
device names, existing entries and reserved native state are refused.
Project Search scans saved UTF-8 source/text files on a background worker,
with literal matching and optional Unicode lowercase comparison. Results
show file, line and preview; clicking opens the file (no cursor jump yet).
Search excludes common private/build paths, skips links and unsupported
files, and is bounded to 8192 directory entries, 64 MiB of reads, 64 directory
levels and 400 matches. Limits and unreadable files are reported; search
is not a comprehensive secret scanner. No data leaves the machine.
No agent authority, rename/delete or Python bridge is introduced.

## Voluntary support (native Rust candidate)

Help → Support Development, Help → About → Donate, and Settings → Voluntary Support share one offline English/Ukrainian view of the owner-approved PayPal address and voluntary terms. Only explicit clipboard copy is supported; there is no payment API, network request, tracking, donation prompt or feature gating. No Python implementation, new dependency or migration credit. Headless egui tests cover the terms and explicit exact clipboard command in both languages; physical clipboard/UI acceptance on Windows/Linux/macOS remains separate from CI.

## Python to Rust coverage

The initial order follows the Python activity rail, file pane, conversation and editor. Drag a heading onto another panel to swap them or right-click its grip to choose a destination. Drag splitters and the composer handle to resize. Toolbar icons restore hidden panels. Layout restores the default arrangement. Panel order, visibility and dimensions are stored in the existing profile. Tab order lasts for the session. The UA and EN flags use the host language preference.

The status strip distinguishes local CHPOK relay health, read-only chat availability and AI model state. Historical review never counts as a connected relay. No public peer reachability or message delivery is inferred. The desktop does not receive ledger or wallet contents via these indicators.

| Existing UI | Rust desktop | Remaining host work |
| --- | --- | --- |
| main_window, commands, command_registry | Main window, grouped menu, toolbar, Ctrl+P palette, resizable panels, Light, Dark and Black, animation, status | Startup, lifecycle, full keyboard and accessibility parity, translation audit |
| file_tree | Open and expand checked entries, copy name, up to 256 visible entries | Mutations, paging, file dialogs |
| tabs, editor | 128 tabs, active buffer, basic keyword and numeric colors, Ctrl+N/S, dirty and conflict guards | Large files over about 60k characters or 10k lines, full syntax, search, undo parity, external change reconciliation, Save As and recovery |
| chat_panel | Recent transcript, filtered preview, model selector, send and stop, elapsed stream time | Long history, cards, attachments, voice, tool confirmations and live generation acceptance |
| terminal, Git | Output tail, single-line draft for host review, branch and change count, registry commands | Shell submission, interactive terminal, diffs, staging and publish dialogs |
| queue_panel, autonomous, Rust Migration | Up to 60 task summaries, active migration counts and session clock | Detailed controls, recovery, progress and model telemetry |
| Model Hub, NEUROMESH Dream, RAG, settings, Live Studio | Existing host commands and Tk fallback | Dedicated native views |
| Cabinet, Light Node, Blockchain, subagents, free APIs, Guardian | Tk fallback, existing permissions and approvals | Dedicated native views and security acceptance |
| dialogs and notifications | Discard confirmation, file context actions, status line | Host modals and notification center |

The FPS button measures egui update frequency for two seconds. Startup milliseconds cover Rust process initialization through the initial state, excluding Python startup and model loading. The developer build is not accepted for distribution. Keep the reviewed dependency and font license gates, cross-platform smoke, real-workload tests and rollback checks before activation.

## Standalone popup mode

Rust/egui (eframe 0.33.3, OpenGL) renders the header's standard dropdown
menus in a separate native window. Windows, Linux (X11/Wayland) and macOS
share one source. Python still owns all existing callbacks, permissions,
state, editor, dialogs, specialized model/workspace selectors and the main
Tk window. No command is reconstructed from a label or executed in Rust.

The host sends a bounded UTF-8 snapshot over stdin and receives a single
numeric selection or CANCEL on stdout. No network listener, shell command,
model data or credentials are required. A new menu or owner click cancels
the old session; selection is checked against that same snapshot. The
candidate is opt-in and hash-pinned; failure falls back to the existing
menu. Search, keyboard navigation, scroll, dark/light and Cyrillic labels
are supported. Window placement is OS-managed during this candidate phase.

This independent workspace does not change root Cargo.lock or the offline
Point Edit build. eframe is pinned (MIT OR Apache-2.0); review its exact
transitive lock, bundled font notices, dependency metadata and licenses
before distributing. CI generates a candidate lock only when absent and
builds offline after fetching it. The committed candidate lock still needs distribution review.
The initial CI compiles and tests all three OSes; Linux also opens a real
window under Xvfb. Physical Windows/macOS/Wayland testing remains required.

To try a locally reviewed, built binary, set both environment variables:

    BLACKCHPOK_RUST_MENU=/absolute/path/to/blackchpok-menu
    BLACKCHPOK_RUST_MENU_SHA256=<trusted SHA-256>

On Windows the native IDE launcher installs and runs blackchpok.exe. The internal Cargo target blackchpok-menu.exe remains for the unchanged SHA-256-pinned Python popup reference. The isolated DX12 trial produces blackchpok_dx12.exe; it is not the normal installed launcher yet. Start the existing IDE
normally with these variables. Unset both to restore the default Tk menu.
Do not run a candidate that has not passed dependency/security review.

English is the primary/default UI language; Ukrainian is a full secondary locale. BCMENU2 carries the selected locale explicitly. Older candidate binaries reject this version and the host falls back to the existing menu. Linux X11 smoke includes libxkbcommon-x11-dev.

## Standalone native Rust Migration panel

### Windows local queue

On Windows use run_native_ide.bat for Rust or run_ide.bat for Python. In the native Autonomous panel choose cloud subagents and online references before Start. Clear both for local-only preparation. Stop requests cooperative shutdown. Discovery alone does not confirm generation.

**Start** runs the model preflight and processes the pinned inventory. Large files can switch to chunks. A saved chunk is partial work. **Stop** requests cooperative cancellation. Wait for the workers to finish before closing the IDE. A subsequent Start can reuse verified checkpoints for the same revision and profile. An unexpected stop marker or uncertain compiler state requires review. Keep original Python files and private drafts intact.

**Українською.** Ярлик відкриває панель локального перенесення без хмарних виконавців та онлайн-пошуку знань. «Старт» перевіряє модель і запускає чергу. «Зупинити» зберігає завершені частини. Дочекайтеся зупинки перед закриттям IDE. Повторний старт для тієї самої ревізії та профілю використовує перевірені результати.

Build the matching root binary with `cargo build --locked --release --bin blackchpok-migration`. Build and run the native workspace as above, then open Tools → Rust Migration. The separate `migration_panel.rs` adapter invokes only the explicitly approved existing native CLI. It preserves the editor, themes, layout and compatibility renderer; no new dependencies or Python IPC. Enter a full pinned Git revision, an existing private profile outside the workspace, exact running loopback model ID, and for Discovery an approved routes TSV, trusted curl and provider-authorized refresh interval. Compiler approval remains the existing Guardian environment. Two independent process lanes permit local work and synthetic Discovery concurrently. The Migration pipeline action runs generation, isolated metadata compilation and one repair alternative per failed original in a single pinned sweep. Individual stage buttons remain available. Continuous repair (`--pipeline-watch`) repeats actual failed repairs using the latest verified failed alternative; exact duplicate failures reuse existing evidence and are held when no further retryable work remains. The local model receives compact versioned migration guidance and targeted compiler-code advice. Knowledge exercise (`--knowledge-once`) sends only fixed public guidance and a synthetic numeric question to eligible models through the existing quota-fenced watch; the normal health probe is unchanged. This is not weights training, proof of translation competence or semantic acceptance. Exact intact drafts and successful repair receipts are reused across runs; select a different attempt number to request another alternative for failed repairs. The attempt is not a semantic acceptance decision. A stop marker also cancels client-side I/O in the combined mode; server-side termination is not guaranteed. Live bounded log tails, counters, elapsed time and cooperative stop are displayed; close the panel without stopping work, but normal IDE close waits for running workers. Review and remove stop markers manually before restart. No automatic source sharing, model startup, production acceptance or unified 24/7 translation claim. The matching root inventory subprocess is tested in UI CI.

### Public-source migration lane

Translate public code (`--public-pass`) requires the same explicit approved routes and private profile as Discovery, plus the pinned repository revision. Only complete small modules matching the embedded reviewed public Git manifest and conservative local filters can be sent; the fresh health check and work share the same provider quota state and stop markers. Distinct model/source draft identities are preserved in the private profile, never executed or installed. Compile cloud drafts (`--public-compile`) rechecks exact saved identities against that revision and uses the existing approved Guardian metadata compiler. This is separate metadata evidence, not semantic acceptance or integration. Do not run an unreviewed candidate or disclose private files. No real endpoint or physical acceptance is implied by CI.


### Initial native CHPOK cabinet and status connection (2026-12-20)

The standalone Rust shell exposes CHPOK menu, clickable status badge and native account entry. It polls fixed literal loopback port 39930 /health every 15 seconds on one background worker; unverified responses, historical review, blocked audit, unavailable and stale states are distinct from authenticated local online. No public-network or finality proof. Explicit Windows opt-in (only while panel open) uses the existing control-v1 HMAC protocol via Windows Credential Manager exact session account and CNG HMAC-SHA256/RNG. No new dependencies, Python IPC, wallet or OWNER secret access, keyring writes, or ledger writer. Authenticate the nonce-bound response and refuse wallet operations authority; discard any financial response rather than displaying without user login. The IDE-owned chain service must support account display; a queued request opens its protected read-only legacy wallet view, which independently performs MEMBER login and optional OWNER key verification. It does not open full native OWNER administration. Externally launched services may lack account UI callback. Keep OWNER controls hidden until native canonical key/2FA proof, preserve all existing identities and ledger; no address/UI flag/control MAC substitute. Linux/macOS diagnostic-only pending native credential/crypto adapters. FFI uses documented CredReadW/CredFree and BCryptHash/BCryptGenRandom, fixed account match before blob access; actual Windows keyring compatibility, process integration and physical cabinet login remain unverified. CI fixtures use no real credentials, GUI smoke skips live probe. No new main publication, Supervisor readiness credit or release acceptance.

When the local endpoint is offline, Start local node requests the existing installed Python service through its private parent-pipe entry point, only from the pinned release location with the original nonempty history and wallet files. File presence grants no trust. The service retains its own audit, storage, session and protected UI checks. The control is unavailable when the canonical files are missing. Refresh after authorized recovery. Closing the IDE releases the owned child through EOF.

Check DHT explicitly performs a read-only public Mainline lookup against the reference bootstrap hosts. The badge counts correlated replies over sent queries. No peer announcement, candidate contact, address display or public chain liveness claim. Results expire after five minutes.


## Live appearance (M28 development candidate)

Open Settings → Live appearance. Preview editor keyword accents, chat and code card colors, size or spacing. Apply live writes one validated workspace profile in the background. Roll back restores the previous profile as a newer generation. Reload reconciles the last committed record and discards the uncommitted preview. A rejected or incompatible file is left untouched.

The existing workspace worker stages, syncs and rereads the local record. Startup and reload reconcile committed snapshots. The UI thread changes only the affected stable view entries. Unchanged syntax layouts share the egui frame cache. Wrapping and final drawing remain with egui. The displayed time covers the workspace operation through polling, not screen latency. This data-only path does not load code, authorize builds, swap services or guarantee partial GPU redraw.

## IDE modules and owner development (M29)

The Modules toolbar button or Tools > IDE modules opens the public read-only plan in the main workspace.
Search IDs, capabilities and source names. Follow dependency links and inspect
Python mappings. Use Back to editor or Code to return. Ordinary project editing
and local chat remain available without wallet login.

Agent-assisted modification of the IDE itself is reserved for a verified
blockchain OWNER. Native OWNER verification is not implemented, so this build
denies the workbench to everyone. Node health, authenticated service control
and opening the cabinet do not establish identity. There is no Python fallback.
This is an application feature gate, not an OS restriction on manual file access.

Keep detached editing, model proposals, save and Guardian checks inaccessible
until a native session issuer, expiration, revocation and per-operation checks
are verified. Metadata checks do not grant executable activation rights.

The M29 request path checks the originating native session on dispatch and
delivery, and rechecks the detached revision and grant before file replacement.
Studio output bypasses ordinary conversation drafts, cards and history. Only a
single complete Rust code fence can become a proposal. This does not guarantee
isolation of model-internal caches. Tests exercise synthetic events and refusal.
The native client still issues no grants.
