\# BlackChpok IDE 3.1.0



\*\*English\*\* | \[Українська](#part-2--українська)



\---



\# Part 1 — English



\## Table of Contents



\- \[Overview](#overview)

\- \[Core Positioning](#core-positioning)

\- \[Architecture \& Feature Breakdown](#architecture--feature-breakdown)

&#x20; - \[1. Embedded Native C/CUDA llama.cpp Engine \& Multimodal Vision](#1-embedded-native-ccuda-llamacpp-engine--multimodal-vision)

&#x20; - \[2. 65.5K Infinite Context Engine — NEUROMESH + Local RAG + Chat Digest](#2-655k-infinite-context-engine--neuromesh--local-rag--chat-digest)

&#x20; - \[3. Autonomous AI Agent, AST Indexing \& 63+ Developer Tools](#3-autonomous-ai-agent-ast-indexing--63-developer-tools)

&#x20; - \[4. Multi-Provider Hub — Local GGUF \& Cloud APIs](#4-multi-provider-hub--local-gguf--cloud-apis)

&#x20; - \[5. Task Queue, Autonomous Planner \& P2P Map-Reduce Subagents](#5-task-queue-autonomous-planner--p2p-map-reduce-subagents)

&#x20; - \[6. Live Browser \& CDP Automation](#6-live-browser--cdp-automation)

&#x20; - \[7. Desktop Vision \& OS Control](#7-desktop-vision--os-control)

&#x20; - \[8. Cross-Platform Terminal, Launchers \& Command Guard](#8-cross-platform-terminal-launchers--command-guard)

&#x20; - \[9. Cross-Platform First-Run Auto-Setup Wizard](#9-cross-platform-first-run-auto-setup-wizard)

&#x20; - \[10. Local RAG, Voice Commands \& Self-Learning](#10-local-rag-voice-commands--self-learning)

&#x20; - \[11. BlackChpok Chain ($CHPOK) \& Zero-IP P2P Network](#11-blackchpok-chain-chpok--zero-ip-p2p-network)

\- \[Complete Feature Inventory](#complete-feature-inventory)

\- \[System Requirements](#system-requirements)

\- \[Installation](#installation)

\- \[Quick Start](#quick-start)

\- \[Self-Test](#self-test)

\- \[Repository Structure](#repository-structure)

\- \[Contributing](#contributing)

\- \[License](#license)



\---



\## Overview



\*\*BlackChpok IDE 3.1.0\*\* is an autonomous, AI-first integrated development environment and a decentralized compute node, built as a desktop application on top of a Python runtime with a native C/CUDA inference core. It is not a chat wrapper around a cloud API — it is a full development environment where an autonomous agent plans, edits, executes, verifies, and iterates on real software projects, while simultaneously participating in a peer-to-peer compute and value network.



The project is organized as \*\*185 Python modules\*\* spanning a complete IDE surface: a native local LLM and vision runtime, an infinite-context memory architecture, an autonomous agent with 63+ registered tools, a multi-provider model hub, task queueing and planning, browser and desktop automation, a guarded terminal, a self-learning subsystem, and the BlackChpok Chain (`$CHPOK`) P2P network.



BlackChpok IDE is designed around three principles:



1\. \*\*Autonomy\*\* — the agent executes multi-step work continuously until an explicit `\[DONE]` signal, without requiring the user to re-prompt at every step.

2\. \*\*Locality\*\* — inference, memory, RAG indexes, and the chain all run on the user's machine. Cloud providers are optional, not mandatory.

3\. \*\*Decentralization\*\* — the same binary that acts as an IDE also acts as a compute node on the BlackChpok Chain, contributing inference capacity through Proof-of-Inference and discovering peers through a Mainline DHT.



\---



\## Core Positioning



| Dimension | Description |

|---|---|

| \*\*Category\*\* | Autonomous AI-First Development Environment \& Decentralized Compute Node |

| \*\*Runtime\*\* | Python 3.11+ application with an embedded native C/CUDA `llama.cpp` engine |

| \*\*Module count\*\* | 185 Python modules |

| \*\*Agent tools\*\* | 63+ registered autonomous developer tools |

| \*\*Context window\*\* | 65,536 tokens working context, extended indefinitely via NEUROMESH + Local RAG + Chat Digest |

| \*\*Inference\*\* | In-process `.gguf` inference on NVIDIA CUDA / RPC / CPU, plus cloud providers |

| \*\*Automation\*\* | Live Browser via CDP, Desktop Vision, OS-level window/mouse/keyboard control |

| \*\*Network\*\* | BlackChpok Chain (`$CHPOK`) with Zero-IP P2P, Ed25519 identities, Mainline DHT discovery |

| \*\*Interface\*\* | Bilingual UI (English / Ukrainian), HiDPI-aware, command palette driven |



\---



\## Architecture \& Feature Breakdown



\### 1. Embedded Native C/CUDA llama.cpp Engine \& Multimodal Vision



BlackChpok IDE embeds `llama.cpp` as a native in-process engine rather than shelling out to an external server. Model weights in `.gguf` format are loaded directly into the IDE process and executed on NVIDIA CUDA, over RPC, or on CPU depending on available hardware.



Key implementation points (modules: `blackchpok\_ide/native/`, `vision.py`, `model\_caps.py`):



\- \*\*Direct in-process `.gguf` inference\*\* — no separate inference server process, no HTTP hop between the UI and the model.

\- \*\*Automatic `mmproj` vision loading\*\* — when a multimodal projector file is present alongside the model, it is detected and loaded automatically, enabling image understanding without manual configuration.

\- \*\*VRAM cleanup on exit\*\* — GPU memory is explicitly released when models are unloaded or the IDE shuts down, preventing leaks across sessions.

\- \*\*KV-cache management\*\* — the key/value cache is managed by the runtime to keep long conversations efficient and to support context offloading.

\- \*\*Quiet console logs\*\* — native engine logging is suppressed to a quiet level so the IDE console remains readable.

\- \*\*`model\_caps.py`\*\* — a capability registry that describes what each loaded model supports (vision, context size, tool-calling behavior), allowing the agent and UI to adapt automatically.



\### 2. 65.5K Infinite Context Engine — NEUROMESH + Local RAG + Chat Digest



The Infinite Context Engine (modules: `agent.py`, `longchat.py`, `memory\_bridge.py`, `rag\_engine.py`) provides a \*\*65,536-token working context window\*\* that behaves as if it were unbounded.



How it works:



\- \*\*62% threshold offloading\*\* — when the working context reaches approximately 62% of its capacity, older conversation turns and verbose tool outputs are automatically offloaded out of the active window.

\- \*\*NEUROMESH long-term memory\*\* — offloaded material is written into NEUROMESH, the IDE's structured long-term memory store, where it remains retrievable by the agent.

\- \*\*Local RAG\*\* — a local retrieval-augmented generation index built on \*\*FTS5 full-text search plus a vector index\*\*, covering both conversation history and workspace source code, PDFs, and DOCX documents.

\- \*\*Chat Digest\*\* — a compressed running summary of the conversation that preserves intent and decisions without consuming the full token budget.

\- \*\*Uninterrupted multi-step execution\*\* — the agent continues working across context boundaries until it emits the explicit `\[DONE]` marker, meaning context compaction never silently terminates a task.



\### 3. Autonomous AI Agent, AST Indexing \& 63+ Developer Tools



The agent core (modules: `agent.py`, `agent\_tools.py`, `skills.py`, `extensions.py`, `ast\_index.py`, `live\_edit.py`, `hmr.py`) is the operational heart of the IDE.



\- \*\*Surgical diff editing\*\* — the agent modifies files through precise diffs rather than wholesale rewrites, minimizing collateral changes.

\- \*\*AST indexing\*\* — Python source is parsed into an abstract syntax tree index, giving the agent structural knowledge of symbols, definitions, and references instead of raw text matching.

\- \*\*Python syntax checks\*\* — edits are validated for syntax before and after application.

\- \*\*Hot-reload edits (`hmr.py`)\*\* — changes can be applied and reloaded live without restarting the IDE.

\- \*\*Workspace `SKILL.md` discovery\*\* — the agent automatically discovers `SKILL.md` files in the workspace, allowing projects to teach the agent project-specific procedures.

\- \*\*Runtime custom Python tool creation (`extensions.py`)\*\* — new tools can be defined in Python at runtime and become immediately available to the agent.

\- \*\*63+ registered tools\*\* — the full tool surface covers file operations, code search, execution, browser control, desktop control, Git, RAG queries, memory operations, and more.



\### 4. Multi-Provider Hub — Local GGUF \& Cloud APIs



The Multi-Provider Hub (modules: `header\_bar.py`, `model\_hub.py`, `providers.py`) unifies local and cloud inference behind a single model-selection surface.



\- \*\*Instant header model switcher\*\* — a 1-click switcher in the IDE header bar moves between any added local GGUF model and any configured cloud API.

\- \*\*Local GGUF models\*\* — any `.gguf` model placed in the models directory can be added and selected, with vision support when an `mmproj` file is present.

\- \*\*Cloud providers\*\* — first-class configuration for \*\*OpenAI, Anthropic, Gemini, DeepSeek, OpenRouter, Groq, xAI, Ollama, and LM Studio\*\*. Ollama and LM Studio are treated as local-server providers, while the rest are remote APIs.

\- \*\*Unified capability model\*\* — `model\_caps.py` normalizes capabilities across providers so the agent behaves consistently regardless of which backend is active.



\### 5. Task Queue, Autonomous Planner \& P2P Map-Reduce Subagents



Long-horizon work is managed by the queue and planning subsystem (modules: `queue\_engine.py`, `autonomous.py`, `planner.py`, `cloud\_agents.py`).



\- \*\*Multi-step plans\*\* — the planner decomposes a goal into an ordered sequence of steps with dependencies.

\- \*\*Background queue with live disk hot-sync\*\* — the queue is persisted to `queue.json` on disk and hot-synced, so queued work survives restarts and can be inspected or edited externally.

\- \*\*Parallel P2P subagent Map-Reduce\*\* — independent sub-tasks are dispatched as parallel subagents across the P2P network in a map-reduce pattern: work is mapped out to peers, results are reduced back into the main plan.



\### 6. Live Browser \& CDP Automation



The browser subsystem (modules: `browser\_panel.py`, `live\_preview.py`, `cdp.py`, `dom\_bridge.py`, `web\_ai.py`) gives the agent a real, inspectable browser.



\- \*\*Embedded browser preview\*\* — a live preview panel inside the IDE.

\- \*\*Chrome DevTools Protocol (CDP) integration\*\* — full programmatic control of the browser via CDP.

\- \*\*DOM tree and CSS inspection\*\* — the agent can read the live DOM tree and computed CSS.

\- \*\*Console reading\*\* — browser console output is captured and made available to the agent.

\- \*\*Responsive viewport checks\*\* — the agent can resize viewports to verify responsive behavior.

\- \*\*Automated clicks and typing\*\* — real user-level interaction with pages, enabling end-to-end verification of web UI work.



\### 7. Desktop Vision \& OS Control



Desktop automation (modules: `screenshot.py`, `imaging.py`, `app\_control.py`) lets the agent see and operate the operating system.



\- \*\*Full-screen and region capture\*\* — screenshots of the whole display or a selected region.

\- \*\*Automatic latest-screenshot resolution\*\* — when the agent refers to "the screenshot," the most recent capture is resolved automatically.

\- \*\*Cropping and grid inspection\*\* — images can be cropped and inspected on a coordinate grid for precise targeting.

\- \*\*Visual diff analysis\*\* — before/after image comparison to verify that a UI change actually occurred.

\- \*\*Window, mouse, and keyboard control\*\* — focusing windows, moving and clicking the mouse, and sending keyboard input at the OS level.



\### 8. Cross-Platform Terminal, Launchers \& Command Guard



The terminal subsystem (modules: `terminal.py`, `shell\_session.py`, `command\_guard.py`, `git\_repo.py`, `changes\_panel.py`) is powerful but guarded.



\- \*\*Safety-filtered shell sessions\*\* — every command passes through `command\_guard.py`, which filters dangerous operations before execution.

\- \*\*Cross-platform terminal\*\* — works on Windows, Linux, and macOS.

\- \*\*PowerShell 7.7.0 integration\*\* — on Windows, the terminal and launcher use PowerShell 7.7.0.

\- \*\*Launchers\*\* — `run\_ide.bat` and `run\_ide.ps1` for Windows, `run\_ide.sh` for Linux/macOS.

\- \*\*Visual diff stats\*\* — the changes panel shows per-file diff statistics.

\- \*\*Git integration\*\* — branch switching and commits are supported directly from the IDE.



\### 9. Cross-Platform First-Run Auto-Setup Wizard



The setup subsystem (module: `env\_setup`) makes first launch painless on every platform.



\- \*\*Cross-platform\*\* — Windows, macOS, and Linux are all supported by the same wizard.

\- \*\*Automatic dependency installation\*\* — Python dependencies from `requirements.txt` are installed automatically into the environment.

\- \*\*Automatic system tool installation\*\* — required system-level tools are detected and installed where the platform permits.

\- \*\*First-run detection\*\* — the wizard runs only when needed and records its state so subsequent launches are fast.



\### 10. Local RAG, Voice Commands \& Self-Learning



The intelligence-support subsystem (modules: `rag.py`, `voice.py`, `selflearning.py`, `self\_diagnostics.py`, `in\_app\_audit.py`) keeps the IDE improving over time.



\- \*\*Offline vector search\*\* — Local RAG indexes workspace code, PDFs, and DOCX files for offline semantic retrieval.

\- \*\*MCP tool servers\*\* — Model Context Protocol tool servers can be attached to extend the tool surface.

\- \*\*Voice commands\*\* — the IDE accepts spoken commands through the voice interface.

\- \*\*Continuous self-learning\*\* — dialog and coding interactions are recorded as `TurnFacts` via `record\_turn`, building a persistent record the agent can learn from.

\- \*\*Startup diagnostics\*\* — `self\_diagnostics.py` runs automated health checks at startup.

\- \*\*In-app audit\*\* — `in\_app\_audit.py` provides an audit trail of agent actions inside the application.



\### 11. BlackChpok Chain ($CHPOK) \& Zero-IP P2P Network



The chain subsystem (modules: `swarm\_mesh.py`, `swarm\_p2p.py`, `dht\_discovery.py`, `wallet\_dialog.py`) turns the IDE into a node on the BlackChpok network.



\*\*Identity \& security:\*\*



\- \*\*Ed25519 cryptography\*\* — node and wallet identities are Ed25519 keypairs with `chpok1...` addresses.

\- \*\*TOTP 2FA\*\* — time-based one-time passwords for account protection.

\- \*\*Windows Hello / Passkey\*\* — platform biometric and passkey authentication.

\- \*\*AES-GCM vault\*\* — encrypted local storage for secrets.



\*\*Consensus \& mining:\*\*



\- \*\*Proof-of-Inference GPU mining\*\* — mining work is tied to real inference computation, requiring \*\*at least 6 GB of VRAM\*\*.

\- \*\*`21,000,000 $CHPOK` hard cap\*\* — the total supply is fixed at 21 million tokens.

\- \*\*Halving schedule\*\* — block rewards halve on a fixed schedule.

\- \*\*`ChronoHashClock`\*\* — a time-ordered hashing clock for block sequencing.

\- \*\*`BlockhashReplayGuard`\*\* — prevents replay of previously seen block hashes.

\- \*\*`ForkLockoutConsensus`\*\* — consensus rule that locks out competing forks.

\- \*\*`ShredRelayTree`\*\* — a tree-structured relay for propagating shards efficiently.

\- \*\*`ParallelAccountScheduler`\*\* — schedules account operations in parallel for throughput.



\*\*Networking:\*\*



\- \*\*Zero-IP P2P\*\* — peers interact without exposing IP addresses directly.

\- \*\*Mainline DHT peer discovery\*\* — peer discovery uses the Mainline BitTorrent DHT, so the network bootstraps from existing DHT infrastructure.



\---



\## Complete Feature Inventory



The full inventory below maps each capability area to its implementing modules, as shipped in version 3.1.0.



| # | Capability | Modules | Summary |

|---|---|---|---|

| 1 | Infinite Context \& Continuous Autonomous Execution | `agent.py`, `longchat.py`, `memory\_bridge.py`, `rag\_engine.py` | 65,536-token working window; 62% threshold offloading into NEUROMESH, Local RAG (FTS5 + vector), and Chat Digest; execution continues to `\[DONE]` |

| 2 | Native Local LLM \& Vision Runtime | `blackchpok\_ide/native/`, `vision.py`, `model\_caps.py` | In-process `.gguf` inference on CUDA / RPC / CPU; automatic `mmproj` vision loading; VRAM cleanup; KV-cache management; quiet logs |

| 3 | Instant Header Model Switcher \& Multi-Provider Hub | `header\_bar.py`, `model\_hub.py`, `providers.py` | 1-click switching between local GGUF and cloud APIs (OpenAI, Anthropic, Gemini, DeepSeek, OpenRouter, Groq, xAI, Ollama, LM Studio) |

| 4 | Autonomous AI Agent, Skills \& Custom Extensions | `agent.py`, `agent\_tools.py`, `skills.py`, `extensions.py`, `ast\_index.py`, `live\_edit.py`, `hmr.py` | Surgical diffs, AST indexing, syntax checks, hot-reload, `SKILL.md` discovery, runtime custom Python tools |

| 5 | Task Queue, Autonomous Planner \& Subagents | `queue\_engine.py`, `autonomous.py`, `planner.py`, `cloud\_agents.py` | Multi-step plans, background queue with `queue.json` hot-sync, parallel P2P Map-Reduce subagents |

| 6 | Built-in Live Browser \& CDP | `browser\_panel.py`, `live\_preview.py`, `cdp.py`, `dom\_bridge.py`, `web\_ai.py` | Embedded preview, DOM/CSS inspection, console reading, responsive viewport checks, automated clicks/typing |

| 7 | Desktop Vision \& OS Control | `screenshot.py`, `imaging.py`, `app\_control.py` | Full-screen/region capture, latest-screenshot resolution, cropping, grid inspection, visual diff, window/mouse/keyboard control |

| 8 | Guarded Terminal \& Git | `terminal.py`, `shell\_session.py`, `command\_guard.py`, `git\_repo.py`, `changes\_panel.py` | Safety-filtered shell sessions, diff stats, branch switching, commits |

| 9 | Local RAG, Voice \& Self-Learning | `rag.py`, `voice.py`, `selflearning.py`, `self\_diagnostics.py`, `in\_app\_audit.py` | Offline vector search over code/PDF/DOCX, MCP tool servers, voice commands, `TurnFacts` + `record\_turn`, startup diagnostics |

| 10 | Full Code Editor \& Bilingual UI | `editor.py`, `syntax.py`, `outline\_panel.py`, `palette.py`, `hidpi.py`, `i18n.py` | Syntax highlighting, symbol outline, command palette (`Ctrl+P`), HiDPI scaling, Ukrainian/English UI |

| 11 | BlackChpok Chain (`$CHPOK`) \& Zero-IP P2P | `swarm\_mesh.py`, `swarm\_p2p.py`, `dht\_discovery.py`, `wallet\_dialog.py` | Ed25519 (`chpok1...`), TOTP 2FA, Windows Hello/Passkey, AES-GCM vault, Proof-of-Inference GPU mining (≥ 6 GB VRAM), 21,000,000 `$CHPOK` hard cap with halving, `ChronoHashClock`, `BlockhashReplayGuard`, `ForkLockoutConsensus`, `ShredRelayTree`, `ParallelAccountScheduler`, Mainline DHT discovery |



\---



\## System Requirements



| Component | Minimum | Recommended |

|---|---|---|

| \*\*Operating System\*\* | Windows 10 (64-bit), Ubuntu 22.04, macOS 13 | Windows 11, Ubuntu 24.04, macOS 14+ |

| \*\*Python\*\* | 3.11 | 3.11 or 3.12 |

| \*\*PowerShell (Windows)\*\* | 7.7.0 | 7.7.0 |

| \*\*GPU VRAM (local inference)\*\* | 6 GB (required for Proof-of-Inference mining) | 12 GB+ for larger GGUF models |

| \*\*GPU (optional)\*\* | NVIDIA GPU with CUDA support | CUDA-capable NVIDIA GPU for accelerated inference |

| \*\*RAM\*\* | 8 GB | 16 GB+ |

| \*\*Disk\*\* | \~2 GB for the IDE + space for `.gguf` models | SSD with room for multiple models |

| \*\*Network\*\* | Required for cloud providers and P2P | Broadband |



> \*\*Note:\*\* Local inference can run on CPU with no GPU at all. A GPU is only required if you intend to participate in Proof-of-Inference mining, which enforces a `>= 6 GB VRAM` rule.



\---



\## Installation



\### Prerequisites



1\. Install \*\*Python 3.11+\*\* and ensure `python` is on your `PATH`.

2\. On Windows, install \*\*PowerShell 7.7.0\*\*.

3\. (Optional) Install an NVIDIA CUDA driver if you want GPU-accelerated inference.



\### Windows



```bat

git clone https://github.com/mortalmad92/BlackChpokIDE.git

cd BlackChpokIDE

python -m venv .venv

.venv\\Scripts\\activate

pip install -r requirements.txt

run\_ide.bat

```



Alternatively, launch through PowerShell:



```powershell

.\\run\_ide.ps1

```



\### Linux / macOS



```bash

git clone https://github.com/mortalmad92/BlackChpokIDE.git

cd BlackChpokIDE

python3 -m venv .venv

source .venv/bin/activate

pip install -r requirements.txt

./run\_ide.sh

```



\### First Run



On first launch, the \*\*Cross-Platform First-Run Auto-Setup Wizard\*\* runs automatically. It will:



\- detect missing Python dependencies and install them,

\- detect missing system tools and install them where the platform permits,

\- record its state so subsequent launches skip the wizard.



\### Adding Models



Place `.gguf` model files in the models directory and add them through the header model switcher. If a multimodal projector (`mmproj`) file is present alongside the model, vision support is loaded automatically.



\---



\## Quick Start



```bash

\# 1. Clone the repository

git clone https://github.com/mortalmad92/BlackChpokIDE.git

cd BlackChpokIDE



\# 2. Create and activate a virtual environment

python -m venv .venv

\# Windows:

.venv\\Scripts\\activate

\# Linux / macOS:

source .venv/bin/activate



\# 3. Install dependencies

pip install -r requirements.txt



\# 4. Run the IDE

python main.py

```



On Windows you may instead use the bundled launchers:



```bat

run\_ide.bat

```



or



```powershell

.\\run\_ide.ps1

```



\---



\## Self-Test



BlackChpok IDE ships with a built-in self-test that validates the installation:



```bash

python main.py --selftest

```



The self-test exercises the core subsystems — native engine loading, memory and RAG initialization, tool registration, and configuration integrity — and reports pass/fail per subsystem so you can confirm the environment is healthy before starting real work.



\---



\## Repository Structure



```

BlackChpokIDE/

├── .github/                  # CI workflows and GitHub configuration

├── assets/                   # Icons, screenshots, and static assets

├── blackchpok\_ide/           # Core application package (185 modules)

│   ├── native/               # Embedded C/CUDA llama.cpp engine bindings

│   ├── agent.py              # Autonomous agent core

│   ├── longchat.py           # Infinite context management

│   ├── memory\_bridge.py      # NEUROMESH memory bridge

│   ├── rag\_engine.py         # Local RAG (FTS5 + vector index)

│   ├── vision.py             # Multimodal vision runtime

│   ├── model\_caps.py         # Model capability registry

│   ├── header\_bar.py         # Header model switcher

│   ├── model\_hub.py          # Multi-provider model hub

│   ├── providers.py          # Cloud and local provider adapters

│   ├── agent\_tools.py        # 63+ registered developer tools

│   ├── skills.py             # SKILL.md discovery and loading

│   ├── extensions.py         # Runtime custom Python tool creation

│   ├── ast\_index.py          # AST indexing

│   ├── live\_edit.py          # Live edit application

│   ├── hmr.py                # Hot module reload

│   ├── queue\_engine.py       # Task queue with queue.json hot-sync

│   ├── autonomous.py         # Continuous autonomous execution

│   ├── planner.py            # Multi-step planner

│   ├── cloud\_agents.py       # P2P Map-Reduce subagents

│   ├── browser\_panel.py      # Embedded browser panel

│   ├── live\_preview.py       # Live preview

│   ├── cdp.py                # Chrome DevTools Protocol integration

│   ├── dom\_bridge.py         # DOM tree bridge

│   ├── web\_ai.py             # Web AI integration

│   ├── screenshot.py         # Screen capture

│   ├── imaging.py            # Image cropping and diffing

│   ├── app\_control.py        # Window/mouse/keyboard control

│   ├── terminal.py           # Terminal widget

│   ├── shell\_session.py      # Shell session management

│   ├── command\_guard.py      # Safety filter for commands

│   ├── git\_repo.py           # Git integration

│   ├── changes\_panel.py      # Diff statistics panel

│   ├── rag.py                # RAG interface

│   ├── voice.py              # Voice commands

│   ├── selflearning.py       # TurnFacts self-learning

│   ├── self\_diagnostics.py   # Startup diagnostics

│   ├── in\_app\_audit.py       # In-app audit trail

│   ├── editor.py             # Code editor

│   ├── syntax.py             # Syntax highlighting

│   ├── outline\_panel.py      # Symbol outline

│   ├── palette.py            # Command palette (Ctrl+P)

│   ├── hidpi.py              # HiDPI scaling

│   ├── i18n.py               # English/Ukrainian UI

│   ├── swarm\_mesh.py         # P2P mesh networking

│   ├── swarm\_p2p.py          # P2P protocol

│   ├── dht\_discovery.py      # Mainline DHT discovery

│   ├── wallet\_dialog.py      # Wallet and identity UI

│   └── env\_setup.py          # Cross-platform auto-setup wizard

├── agent\_tools.py            # Top-level tool registration

├── rag\_engine.py             # Top-level RAG engine

├── main.py                   # Application entry point (+ --selftest)

├── pyproject.toml            # Project metadata (version 3.1.0)

├── requirements.txt          # Python dependencies

├── run\_ide.bat               # Windows launcher

├── run\_ide.ps1               # PowerShell 7.7.0 launcher

├── run\_ide.sh                # Linux/macOS launcher

├── install.bat               # Windows installer helper

├── build\_exe.bat             # PyInstaller build script

├── BlackChpokIDE.spec        # PyInstaller onedir bundle spec

├── CONTRIBUTING.md           # Contribution guidelines

├── README.md                 # This document (English)

├── README\_UK.md              # Ukrainian README

└── .gitignore                # Ignores .audit\_sandbox, .agents, .cursor

```



\---



\## Contributing



Contributions are welcome. Please read `CONTRIBUTING.md` before opening a pull request. In general:



1\. Fork the repository and create a feature branch.

2\. Keep changes focused and include a clear description of the problem solved.

3\. Run `python main.py --selftest` before submitting to confirm your environment is healthy.

4\. Follow the existing module structure — new capabilities should live in `blackchpok\_ide/` with a matching top-level registration where applicable.

5\. Update documentation when behavior changes.



For security-sensitive areas (the chain, wallet, command guard, and native engine), please open an issue to discuss the change before submitting a pull request.



\---



\## License



See the repository's license file for the terms governing use, modification, and distribution of BlackChpok IDE. If no license file is present in your checkout, contact the maintainer at `mortalmad92` before redistributing.



\---



\# Part 2 — Українська



\## Зміст



\- \[Огляд](#огляд)

\- \[Ключове позиціонування](#ключове-позиціонування)

\- \[Архітектура та детальний опис функцій](#архітектура-та-детальний-опис-функцій)

&#x20; - \[1. Вбудований нативний рушій C/CUDA llama.cpp та мультимодальний зір](#1-вбудований-нативний-рушій-ccuda-llamacpp-та-мультимодальний-зір)

&#x20; - \[2. Рушій нескінченного контексту 65.5K — NEUROMESH + Local RAG + Chat Digest](#2-рушій-нескінченного-контексту-655k--neuromesh--local-rag--chat-digest)

&#x20; - \[3. Автономний AI-агент, AST-індексація та 63+ інструментів розробника](#3-автономний-ai-агент-ast-індексація-та-63-інструментів-розробника)

&#x20; - \[4. Хаб мульти-провайдерів — локальні GGUF та хмарні API](#4-хаб-мульти-провайдерів--локальні-gguf-та-хмарні-api)

&#x20; - \[5. Черга завдань, автономний планувальник та P2P Map-Reduce субагенти](#5-черга-завдань-автономний-планувальник-та-p2p-map-reduce-субагенти)

&#x20; - \[6. Живий браузер та автоматизація через CDP](#6-живий-браузер-та-автоматизація-через-cdp)

&#x20; - \[7. Зір робочого столу та керування ОС](#7-зір-робочого-столу-та-керування-ос)

&#x20; - \[8. Кросплатформний термінал, лаунчери та захист команд](#8-кросплатформний-термінал-лаунчери-та-захист-команд)

&#x20; - \[9. Кросплатформний майстер автоматичного налаштування при першому запуску](#9-кросплатформний-майстер-автоматичного-налаштування-при-першому-запуску)

&#x20; - \[10. Local RAG, голосові команди та самонавчання](#10-local-rag-голосові-команди-та-самонавчання)

&#x20; - \[11. BlackChpok Chain ($CHPOK) та Zero-IP P2P мережа](#11-blackchpok-chain-chpok-та-zero-ip-p2p-мережа)

\- \[Повний перелік функцій](#повний-перелік-функцій)

\- \[Системні вимоги](#системні-вимоги)

\- \[Встановлення](#встановлення)

\- \[Швидкий старт](#швидкий-старт)

\- \[Самотестування](#самотестування)

\- \[Структура репозиторію](#структура-репозиторію)

\- \[Участь у розробці](#участь-у-розробці)

\- \[Ліцензія](#ліцензія)



\---



\## Огляд



\*\*BlackChpok IDE 3.1.0\*\* — це автономне середовище розробки, орієнтоване на штучний інтелект, та децентралізований обчислювальний вузол, побудований як настільний застосунок на основі Python-рантайму з нативним C/CUDA ядром інференсу. Це не чат-обгортка навколо хмарного API — це повноцінне середовище розробки, у якому автономний агент планує, редагує, виконує, перевіряє та ітерує реальні програмні проєкти, одночасно беручи участь у одноранговій обчислювальній та ціннісній мережі.



Проєкт організований як \*\*185 Python-модулів\*\*, що охоплюють повну поверхню IDE: нативний локальний рантайм LLM та зору, архітектуру нескінченного контексту, автономного агента з 63+ зареєстрованими інструментами, хаб мульти-провайдерів моделей, чергу завдань та планування, автоматизацію браузера й робочого столу, захищений термінал, підсистему самонавчання та P2P-мережу BlackChpok Chain (`$CHPOK`).



BlackChpok IDE побудований навколо трьох принципів:



1\. \*\*Автономність\*\* — агент виконує багатокрокову роботу безперервно до явного сигналу `\[DONE]`, не вимагаючи від користувача повторних підказок на кожному кроці.

2\. \*\*Локальність\*\* — інференс, пам'ять, RAG-індекси та ланцюжок працюють на машині користувача. Хмарні провайдери є опціональними, а не обов'язковими.

3\. \*\*Децентралізація\*\* — той самий застосунок, що виступає IDE, також є обчислювальним вузлом BlackChpok Chain, надаючи потужність інференсу через Proof-of-Inference та знаходячи пірів через Mainline DHT.



\---



\## Ключове позиціонування



| Вимір | Опис |

|---|---|

| \*\*Категорія\*\* | Автономне AI-First середовище розробки та децентралізований обчислювальний вузол |

| \*\*Рантайм\*\* | Python 3.11+ застосунок із вбудованим нативним C/CUDA рушієм `llama.cpp` |

| \*\*Кількість модулів\*\* | 185 Python-модулів |

| \*\*Інструменти агента\*\* | 63+ зареєстрованих автономних інструментів розробника |

| \*\*Вікно контексту\*\* | 65 536 токенів робочого контексту, розширюване безмежно через NEUROMESH + Local RAG + Chat Digest |

| \*\*Інференс\*\* | Внутрішньопроцесний інференс `.gguf` на NVIDIA CUDA / RPC / CPU, плюс хмарні провайдери |

| \*\*Автоматизація\*\* | Живий браузер через CDP, зір робочого столу, керування вікнами/мишею/клавіатурою на рівні ОС |

| \*\*Мережа\*\* | BlackChpok Chain (`$CHPOK`) із Zero-IP P2P, ідентичностями Ed25519, виявленням через Mainline DHT |

| \*\*Інтерфейс\*\* | Двомовний UI (англійська / українська), підтримка HiDPI, керування через палітру команд |



\---



\## Архітектура та детальний опис функцій



\### 1. Вбудований нативний рушій C/CUDA llama.cpp та мультимодальний зір



BlackChpok IDE вбудовує `llama.cpp` як нативний внутрішньопроцесний рушій, а не як зовнішній сервер. Ваги моделей у форматі `.gguf` завантажуються безпосередньо в процес IDE та виконуються на NVIDIA CUDA, через RPC або на CPU залежно від доступного обладнання.



Ключові моменти реалізації (модулі: `blackchpok\_ide/native/`, `vision.py`, `model\_caps.py`):



\- \*\*Прямий внутрішньопроцесний інференс `.gguf`\*\* — без окремого процесу сервера інференсу та без HTTP-переходу між UI та моделлю.

\- \*\*Автоматичне завантаження зору `mmproj`\*\* — якщо поруч із моделлю присутній файл мультимодального проєктора, він виявляється та завантажується автоматично, вмикаючи розуміння зображень без ручного налаштування.

\- \*\*Очищення VRAM при виході\*\* — пам'ять GPU явно звільняється при вивантаженні моделей або завершенні IDE, що запобігає витокам між сесіями.

\- \*\*Керування KV-кешем\*\* — кеш ключів/значень керується рантаймом для ефективності довгих розмов та підтримки вивантаження контексту.

\- \*\*Тихі логи консолі\*\* — нативне логування рушія пригнічене до тихого рівня, щоб консоль IDE залишалася читабельною.

\- \*\*`model\_caps.py`\*\* — реєстр можливостей, що описує підтримку кожною завантаженою моделлю (зір, розмір контексту, поведінка виклику інструментів), дозволяючи агенту та UI адаптуватися автоматично.



\### 2. Рушій нескінченного контексту 65.5K — NEUROMESH + Local RAG + Chat Digest



Рушій нескінченного контексту (модулі: `agent.py`, `longchat.py`, `memory\_bridge.py`, `rag\_engine.py`) забезпечує \*\*робоче вікно контексту на 65 536 токенів\*\*, що поводиться так, ніби воно необмежене.



Як це працює:



\- \*\*Вивантаження за порогом 62%\*\* — коли робочий контекст сягає приблизно 62% ємності, старіші ходи розмови та об'ємні виводи інструментів автоматично вивантажуються з активного вікна.

\- \*\*Довготривала пам'ять NEUROMESH\*\* — вивантажений матеріал записується в NEUROMESH, структуроване сховище довготривалої пам'яті IDE, звідки він залишається доступним агенту.

\- \*\*Local RAG\*\* — локальний індекс доповненої генерації, побудований на \*\*повнотекстовому пошуку FTS5 плюс векторному індексі\*\*, що охоплює як історію розмови, так і вихідний код робочого простору, PDF та DOCX документи.

\- \*\*Chat Digest\*\* — стислий поточний підсумок розмови, що зберігає наміри та рішення без витрати повного бюджету токенів.

\- \*\*Безперервне багатокрокове виконання\*\* — агент продовжує роботу через межі контексту до явного маркера `\[DONE]`, тобто ущільнення контексту ніколи не завершує завдання мовчки.



\### 3. Автономний AI-агент, AST-індексація та 63+ інструментів розробника



Ядро агента (модулі: `agent.py`, `agent\_tools.py`, `skills.py`, `extensions.py`, `ast\_index.py`, `live\_edit.py`, `hmr.py`) є операційним серцем IDE.



\- \*\*Хірургічне редагування через діфи\*\* — агент змінює файли через точні діфи, а не повним переписуванням, мінімізуючи побічні зміни.

\- \*\*AST-індексація\*\* — вихідний код Python розбирається в індекс абстрактного синтаксичного дерева, даючи агенту структурне знання символів, визначень і посилань замість простого текстового зіставлення.

\- \*\*Перевірка синтаксису Python\*\* — редагування валідуються на синтаксис до та після застосування.

\- \*\*Гаряче перезавантаження змін (`hmr.py`)\*\* — зміни можна застосовувати та перезавантажувати наживо без перезапуску IDE.

\- \*\*Виявлення `SKILL.md` у робочому просторі\*\* — агент автоматично знаходить файли `SKILL.md` у робочому просторі, дозволяючи проєктам навчати агента проєктно-специфічних процедур.

\- \*\*Створення кастомних Python-інструментів у рантаймі (`extensions.py`)\*\* — нові інструменти можна визначати на Python у рантаймі, і вони одразу стають доступними агенту.

\- \*\*63+ зареєстрованих інструментів\*\* — повна поверхня інструментів охоплює файлові операції, пошук коду, виконання, керування браузером, керування робочим столом, Git, RAG-запити, операції з пам'яттю та багато іншого.



\### 4. Хаб мульти-провайдерів — локальні GGUF та хмарні API



Хаб мульти-провайдерів (модулі: `header\_bar.py`, `model\_hub.py`, `providers.py`) об'єднує локальний і хмарний інференс за єдиною поверхнею вибору моделі.



\- \*\*Миттєвий перемикач моделей у заголовку\*\* — перемикач в один клік у заголовній панелі IDE переміщує між будь-якою доданою локальною GGUF-моделлю та будь-яким налаштованим хмарним API.

\- \*\*Локальні GGUF-моделі\*\* — будь-яку `.gguf` модель, розміщену в каталозі моделей, можна додати й вибрати, з підтримкою зору за наявності файлу `mmproj`.

\- \*\*Хмарні провайдери\*\* — першокласне налаштування для \*\*OpenAI, Anthropic, Gemini, DeepSeek, OpenRouter, Groq, xAI, Ollama та LM Studio\*\*. Ollama та LM Studio трактуються як локальні серверні провайдери, решта — віддалені API.

\- \*\*Уніфікована модель можливостей\*\* — `model\_caps.py` нормалізує можливості між провайдерами, щоб агент поводився послідовно незалежно від активного бекенду.



\### 5. Черга завдань, автономний планувальник та P2P Map-Reduce субагенти



Довготривала робота керується підсистемою черги та планування (модулі: `queue\_engine.py`, `autonomous.py`, `planner.py`, `cloud\_agents.py`).



\- \*\*Багатокрокові плани\*\* — планувальник декомпозує ціль у впорядковану послідовність кроків із залежностями.

\- \*\*Фонова черга з живим гарячим синхронізуванням на диск\*\* — черга зберігається в `queue.json` на диску та гаряче синхронізується, тож поставлена в чергу робота переживає перезапуски й може бути оглянута або відредагована ззовні.

\- \*\*Паралельні P2P субагенти Map-Reduce\*\* — незалежні підзавдання розподіляються як паралельні субагенти по P2P-мережі за схемою map-reduce: робота розподіляється на пірів (map), результати зводяться назад у головний план (reduce).



\### 6. Живий браузер та автоматизація через CDP



Підсистема браузера (модулі: `browser\_panel.py`, `live\_preview.py`, `cdp.py`, `dom\_bridge.py`, `web\_ai.py`) дає агенту реальний, інспектований браузер.



\- \*\*Вбудована панель попереднього перегляду\*\* — жива панель перегляду всередині IDE.

\- \*\*Інтеграція Chrome DevTools Protocol (CDP)\*\* — повний програмний контроль над браузером через CDP.

\- \*\*Інспекція DOM-дерева та CSS\*\* — агент може читати живе DOM-дерево та обчислений CSS.

\- \*\*Читання консолі\*\* — вивід консолі браузера захоплюється й стає доступним агенту.

\- \*\*Перевірки адаптивних viewport\*\* — агент може змінювати розміри viewport для перевірки адаптивної поведінки.

\- \*\*Автоматичні кліки та введення\*\* — реальна взаємодія зі сторінками на рівні користувача, що дозволяє наскрізну перевірку роботи веб-UI.



\### 7. Зір робочого столу та керування ОС



Автоматизація робочого столу (модулі: `screenshot.py`, `imaging.py`, `app\_control.py`) дозволяє агенту бачити та керувати операційною системою.



\- \*\*Захоплення всього екрана та області\*\* — скриншоти всього дисплея або вибраної області.

\- \*\*Автоматичне визначення останнього скриншота\*\* — коли агент посилається на «скриншот», останній знімок визначається автоматично.

\- \*\*Обрізання та інспекція по сітці\*\* — зображення можна обрізати й інспектувати за координатною сіткою для точного наведення.

\- \*\*Аналіз візуальних різниць\*\* — порівняння зображень до/після для перевірки, що зміна UI справді відбулася.

\- \*\*Керування вікнами, мишею та клавіатурою\*\* — фокусування вікон, рух і клік мишею, надсилання введення з клавіатури на рівні ОС.



\### 8. Кросплатформний термінал, лаунчери та захист команд



Підсистема термінала (модулі: `terminal.py`, `shell\_session.py`, `command\_guard.py`, `git\_repo.py`, `changes\_panel.py`) є потужною, але захищеною.



\- \*\*Фільтровані сесії оболонки\*\* — кожна команда проходить через `command\_guard.py`, який фільтрує небезпечні операції перед виконанням.

\- \*\*Кросплатформний термінал\*\* — працює на Windows, Linux та macOS.

\- \*\*Інтеграція PowerShell 7.7.0\*\* — на Windows термінал і лаунчер використовують PowerShell 7.7.0.

\- \*\*Лаунчери\*\* — `run\_ide.bat` та `run\_ide.ps1` для Windows, `run\_ide.sh` для Linux/macOS.

\- \*\*Візуальна статистика діфів\*\* — панель змін показує статистику діфів по файлах.

\- \*\*Інтеграція Git\*\* — перемикання гілок та коміти підтримуються безпосередньо з IDE.



\### 9. Кросплатформний майстер автоматичного налаштування при першому запуску



Підсистема налаштування (модуль: `env\_setup`) робить перший запуск безболісним на кожній платформі.



\- \*\*Кросплатформність\*\* — Windows, macOS та Linux підтримуються одним і тим самим майстром.

\- \*\*Автоматичне встановлення залежностей\*\* — Python-залежності з `requirements.txt` встановлюються автоматично в середовище.

\- \*\*Автоматичне встановлення системних інструментів\*\* — потрібні системні інструменти виявляються та встановлюються там, де платформа це дозволяє.

\- \*\*Виявлення першого запуску\*\* — майстер запускається лише за потреби та фіксує свій стан, тож наступні запуски швидкі.



\### 10. Local RAG, голосові команди та самонавчання



Підсистема підтримки інтелекту (модулі: `rag.py`, `voice.py`, `selflearning.py`, `self\_diagnostics.py`, `in\_app\_audit.py`) дозволяє IDE вдосконалюватися з часом.



\- \*\*Офлайн-векторний пошук\*\* — Local RAG індексує код робочого простору, PDF та DOCX для офлайн-семантичного пошуку.

\- \*\*Сервери інструментів MCP\*\* — сервери інструментів Model Context Protocol можна підключати для розширення поверхні інструментів.

\- \*\*Голосові команди\*\* — IDE приймає голосові команди через голосовий інтерфейс.

\- \*\*Безперервне самонавчання\*\* — взаємодії діалогу та кодування записуються як `TurnFacts` через `record\_turn`, формуючи постійний запис, з якого агент може вчитися.

\- \*\*Діагностика при старті\*\* — `self\_diagnostics.py` запускає автоматичні перевірки здоров'я при старті.

\- \*\*Внутрішній аудит\*\* — `in\_app\_audit.py` забезпечує аудиторський слід дій агента всередині застосунку.



\### 11. BlackChpok Chain ($CHPOK) та Zero-IP P2P мережа



Підсистема ланцюжка (модулі: `swarm\_mesh.py`, `swarm\_p2p.py`, `dht\_discovery.py`, `wallet\_dialog.py`) перетворює IDE на вузол мережі BlackChpok.



\*\*Ідентичність та безпека:\*\*



\- \*\*Криптографія Ed25519\*\* — ідентичності вузлів і гаманців є парами ключів Ed25519 з адресами `chpok1...`.

\- \*\*TOTP 2FA\*\* — одноразові паролі на основі часу для захисту акаунта.

\- \*\*Windows Hello / Passkey\*\* — біометрична та passkey-автентифікація платформи.

\- \*\*AES-GCM сховище\*\* — зашифроване локальне зберігання секретів.



\*\*Консенсус та майнінг:\*\*



\- \*\*Proof-of-Inference GPU-майнінг\*\* — майнінгова робота прив'язана до реальних обчислень інференсу та вимагає \*\*щонайменше 6 ГБ VRAM\*\*.

\- \*\*Жорсткий ліміт `21 000 000 $CHPOK`\*\* — загальна пропозиція фіксована на 21 мільйоні токенів.

\- \*\*Графік халвінгу\*\* — винагороди за блок зменшуються вдвічі за фіксованим графіком.

\- \*\*`ChronoHashClock`\*\* — впорядкований за часом хешувальний годинник для секвенування блоків.

\- \*\*`BlockhashReplayGuard`\*\* — запобігає повторному відтворенню раніше побачених хешів блоків.

\- \*\*`ForkLockoutConsensus`\*\* — правило консенсусу, що блокує конкуруючі форки.

\- \*\*`ShredRelayTree`\*\* — дереволодібний релей для ефективного розповсюдження шардів.

\- \*\*`ParallelAccountScheduler`\*\* — планує операції акаунтів паралельно для пропускної здатності.



\*\*Мережа:\*\*



\- \*\*Zero-IP P2P\*\* — піри взаємодіють без прямого розкриття IP-адрес.

\- \*\*Виявлення пірів через Mainline DHT\*\* — виявлення пірів використовує Mainline BitTorrent DHT, тож мережа завантажується з існуючої інфраструктури DHT.



\---



\## Повний перелік функцій



Повний перелік нижче зіставляє кожну область можливостей із її реалізуючими модулями, як це постачається у версії 3.1.0.



| # | Можливість | Модулі | Стислий опис |

|---|---|---|---|

| 1 | Нескінченний контекст та безперервне автономне виконання | `agent.py`, `longchat.py`, `memory\_bridge.py`, `rag\_engine.py` | Робоче вікно 65 536 токенів; вивантаження за порогом 62% у NEUROMESH, Local RAG (FTS5 + вектор) та Chat Digest; виконання продовжується до `\[DONE]` |

| 2 | Нативний локальний рантайм LLM та зору | `blackchpok\_ide/native/`, `vision.py`, `model\_caps.py` | Внутрішньопроцесний інференс `.gguf` на CUDA / RPC / CPU; автоматичне завантаження зору `mmproj`; очищення VRAM; керування KV-кешем; тихі логи |

| 3 | Миттєвий перемикач моделей та хаб мульти-провайдерів | `header\_bar.py`, `model\_hub.py`, `providers.py` | Перемикання в 1 клік між локальним GGUF та хмарними API (OpenAI, Anthropic, Gemini, DeepSeek, OpenRouter, Groq, xAI, Ollama, LM Studio) |

| 4 | Автономний AI-агент, скіли та кастомні розширення | `agent.py`, `agent\_tools.py`, `skills.py`, `extensions.py`, `ast\_index.py`, `live\_edit.py`, `hmr.py` | Хірургічні діфи, AST-індексація, перевірки синтаксису, гаряче перезавантаження, виявлення `SKILL.md`, кастомні Python-інструменти в рантаймі |

| 5 | Черга завдань, автономний планувальник та субагенти | `queue\_engine.py`, `autonomous.py`, `planner.py`, `cloud\_agents.py` | Багатокрокові плани, фонова черга з гарячою синхронізацією `queue.json`, паралельні P2P Map-Reduce субагенти |

| 6 | Вбудований живий браузер та CDP | `browser\_panel.py`, `live\_preview.py`, `cdp.py`, `dom\_bridge.py`, `web\_ai.py` | Вбудований перегляд, інспекція DOM/CSS, читання консолі, перевірки адаптивних viewport, автоматичні кліки/введення |

| 7 | Зір робочого столу та керування ОС | `screenshot.py`, `imaging.py`, `app\_control.py` | Захоплення всього екрана/області, визначення останнього скриншота, обрізання, інспекція по сітці, візуальний діф, керування вікнами/мишею/клавіатурою |

| 8 | Захищений термінал та Git | `terminal.py`, `shell\_session.py`, `command\_guard.py`, `git\_repo.py`, `changes\_panel.py` | Фільтровані сесії оболонки, статистика діфів, перемикання гілок, коміти |

| 9 | Local RAG, голос та самонавчання | `rag.py`, `voice.py`, `selflearning.py`, `self\_diagnostics.py`, `in\_app\_audit.py` | Офлайн-векторний пошук по коду/PDF/DOCX, сервери інструментів MCP, голосові команди, `TurnFacts` + `record\_turn`, діагностика при старті |

| 10 | Повний редактор коду та двомовний UI | `editor.py`, `syntax.py`, `outline\_panel.py`, `palette.py`, `hidpi.py`, `i18n.py` | Підсвічування синтаксису, контур символів, палітра команд (`Ctrl+P`), масштабування HiDPI, український/англійський UI |

| 11 | BlackChpok Chain (`$CHPOK`) та Zero-IP P2P | `swarm\_mesh.py`, `swarm\_p2p.py`, `dht\_discovery.py`, `wallet\_dialog.py` | Ed25519 (`chpok1...`), TOTP 2FA, Windows Hello/Passkey, AES-GCM сховище, Proof-of-Inference GPU-майнінг (≥ 6 ГБ VRAM), жорсткий ліміт 21 000 000 `$CHPOK` з халвінгом, `ChronoHashClock`, `BlockhashReplayGuard`, `ForkLockoutConsensus`, `ShredRelayTree`, `ParallelAccountScheduler`, виявлення через Mainline DHT |



\---



\## Системні вимоги



| Компонент | Мінімум | Рекомендовано |

|---|---|---|

| \*\*Операційна система\*\* | Windows 10 (64-bit), Ubuntu 22.04, macOS 13 | Windows 11, Ubuntu 24.04, macOS 14+ |

| \*\*Python\*\* | 3.11 | 3.11 або 3.12 |

| \*\*PowerShell (Windows)\*\* | 7.7.0 | 7.7.0 |

| \*\*VRAM GPU (локальний інференс)\*\* | 6 ГБ (обов'язково для Proof-of-Inference майнінгу) | 12 ГБ+ для більших GGUF-моделей |

| \*\*GPU (опціонально)\*\* | NVIDIA GPU з підтримкою CUDA | CUDA-сумісний NVIDIA GPU для прискореного інференсу |

| \*\*RAM\*\* | 8 ГБ | 16 ГБ+ |

| \*\*Диск\*\* | \~2 ГБ для IDE + місце для `.gguf` моделей | SSD із місцем для кількох моделей |

| \*\*Мережа\*\* | Потрібна для хмарних провайдерів та P2P | Широкосмуговий доступ |



> \*\*Примітка:\*\* Локальний інференс може працювати на CPU без GPU взагалі. GPU потрібен лише якщо ви маєте намір брати участь у Proof-of-Inference майнінгу, який застосовує правило `>= 6 ГБ VRAM`.



\---



\## Встановлення



\### Попередні вимоги



1\. Встановіть \*\*Python 3.11+\*\* і переконайтеся, що `python` є у вашому `PATH`.

2\. На Windows встановіть \*\*PowerShell 7.7.0\*\*.

3\. (Опціонально) Встановіть драйвер NVIDIA CUDA, якщо хочете прискорений інференс на GPU.



\### Windows



```bat

git clone https://github.com/mortalmad92/BlackChpokIDE.git

cd BlackChpokIDE

python -m venv .venv

.venv\\Scripts\\activate

pip install -r requirements.txt

run\_ide.bat

```



Або запустіть через PowerShell:



```powershell

.\\run\_ide.ps1

```



\### Linux / macOS



```bash

git clone https://github.com/mortalmad92/BlackChpokIDE.git

cd BlackChpokIDE

python3 -m venv .venv

source .venv/bin/activate

pip install -r requirements.txt

./run\_ide.sh

```



\### Перший запуск



При першому запуску автоматично спрацьовує \*\*кросплатформний майстер автоматичного налаштування при першому запуску\*\*. Він:



\- виявить відсутні Python-залежності та встановить їх,

\- виявить відсутні системні інструменти та встановить їх там, де платформа це дозволяє,

\- зафіксує свій стан, щоб наступні запуски пропускали майстер.



\### Додавання моделей



Розмістіть файли моделей `.gguf` у каталозі моделей і додайте їх через перемикач моделей у заголовку. Якщо поруч із моделлю присутній файл мультимодального проєктора (`mmproj`), підтримка зору завантажується автоматично.



\---



\## Швидкий старт



```bash

\# 1. Клонувати репозиторій

git clone https://github.com/mortalmad92/BlackChpokIDE.git

cd BlackChpokIDE



\# 2. Створити та активувати віртуальне середовище

python -m venv .venv

\# Windows:

.venv\\Scripts\\activate

\# Linux / macOS:

source .venv/bin/activate



\# 3. Встановити залежності

pip install -r requirements.txt



\# 4. Запустити IDE

python main.py

```



На Windows ви можете натомість скористатися вбудованими лаунчерами:



```bat

run\_ide.bat

```



або



```powershell

.\\run\_ide.ps1

```



\---



\## Самотестування



BlackChpok IDE постачається з вбудованим самотестом, що валідує встановлення:



```bash

python main.py --selftest

```



Самотест задіює ключові підсистеми — завантаження нативного рушія, ініціалізацію пам'яті та RAG, реєстрацію інструментів та цілісність конфігурації — і звітує про успіх/невдачу для кожної підсистеми, щоб ви могли підтвердити здоров'я середовища перед початком реальної роботи.



\---



\## Структура репозиторію



```

BlackChpokIDE/

├── .github/                  # CI-воркфлоу та конфігурація GitHub

├── assets/                   # Іконки, скриншоти та статичні ресурси

├── blackchpok\_ide/           # Основний пакет застосунку (185 модулів)

│   ├── native/               # Вбудовані C/CUDA біндинги llama.cpp

│   ├── agent.py              # Ядро автономного агента

│   ├── longchat.py           # Керування нескінченним контекстом

│   ├── memory\_bridge.py      # Міст пам'яті NEUROMESH

│   ├── rag\_engine.py         # Local RAG (FTS5 + векторний індекс)

│   ├── vision.py             # Рантайм мультимодального зору

│   ├── model\_caps.py         # Реєстр можливостей моделей

│   ├── header\_bar.py         # Перемикач моделей у заголовку

│   ├── model\_hub.py          # Хаб мульти-провайдерів моделей

│   ├── providers.py          # Адаптери хмарних і локальних провайдерів

│   ├── agent\_tools.py        # 63+ зареєстрованих інструментів розробника

│   ├── skills.py             # Виявлення та завантаження SKILL.md

│   ├── extensions.py         # Створення кастомних Python-інструментів у рантаймі

│   ├── ast\_index.py          # AST-індексація

│   ├── live\_edit.py          # Застосування живих редагувань

│   ├── hmr.py                # Гаряче перезавантаження модулів

│   ├── queue\_engine.py       # Черга завдань із гарячою синхронізацією queue.json

│   ├── autonomous.py         # Безперервне автономне виконання

│   ├── planner.py            # Багатокроковий планувальник

│   ├── cloud\_agents.py       # P2P Map-Reduce субагенти

│   ├── browser\_panel.py      # Вбудована панель браузера

│   ├── live\_preview.py       # Живий попередній перегляд

│   ├── cdp.py                # Інтеграція Chrome DevTools Protocol

│   ├── dom\_bridge.py         # Міст DOM-дерева

│   ├── web\_ai.py             # Інтеграція веб-AI

│   ├── screenshot.py         # Захоплення екрана

│   ├── imaging.py            # Обрізання та діф зображень

│   ├── app\_control.py        # Керування вікнами/мишею/клавіатурою

│   ├── terminal.py           # Віджет термінала

│   ├── shell\_session.py      # Керування сесіями оболонки

│   ├── command\_guard.py      # Фільтр безпеки для команд

│   ├── git\_repo.py           # Інтеграція Git

│   ├── changes\_panel.py      # Панель статистики діфів

│   ├── rag.py                # Інтерфейс RAG

│   ├── voice.py              # Голосові команди

│   ├── selflearning.py       # Самонавчання TurnFacts

│   ├── self\_diagnostics.py   # Діагностика при старті

│   ├── in\_app\_audit.py       # Внутрішній аудиторський слід

│   ├── editor.py             # Редактор коду

│   ├── syntax.py             # Підсвічування синтаксису

│   ├── outline\_panel.py      # Контур символів

│   ├── palette.py            # Палітра команд (Ctrl+P)

│   ├── hidpi.py              # Масштабування HiDPI

│   ├── i18n.py               # Англійський/український UI

│   ├── swarm\_mesh.py         # P2P mesh-мережа

│   ├── swarm\_p2p.py          # P2P-протокол

│   ├── dht\_discovery.py      # Виявлення через Mainline DHT

│   ├── wallet\_dialog.py      # UI гаманця та ідентичності

│   └── env\_setup.py          # Кросплатформний майстер автоналаштування

├── agent\_tools.py            # Реєстрація інструментів верхнього рівня

├── rag\_engine.py             # RAG-рушій верхнього рівня

├── main.py                   # Точка входу застосунку (+ --selftest)

├── pyproject.toml            # Метадані проєкту (версія 3.1.0)

├── requirements.txt          # Python-залежності

├── run\_ide.bat               # Лаунчер для Windows

├── run\_ide.ps1               # Лаунчер PowerShell 7.7.0

├── run\_ide.sh                # Лаунчер для Linux/macOS

├── install.bat               # Хелпер встановлення для Windows

├── build\_exe.bat             # Скрипт збірки PyInstaller

├── BlackChpokIDE.spec        # Специфікація onedir-бандлу PyInstaller

├── CONTRIBUTING.md           # Настанови щодо участі

├── README.md                 # Цей документ (англійська)

├── README\_UK.md              # Український README

└── .gitignore                # Ігнорує .audit\_sandbox, .agents, .cursor

```



\---



\## Участь у розробці



Внески вітаються. Будь ласка, прочитайте `CONTRIBUTING.md` перед відкриттям pull request. Загалом:



1\. Форкніть репозиторій і створіть гілку функції.

2\. Тримайте зміни сфокусованими та додавайте чіткий опис вирішеної проблеми.

3\. Запустіть `python main.py --selftest` перед поданням, щоб підтвердити здоров'я середовища.

4\. Дотримуйтеся наявної структури модулів — нові можливості мають розміщуватися в `blackchpok\_ide/` з відповідною реєстрацією верхнього рівня, де це застосовно.

5\. Оновлюйте документацію при зміні поведінки.



Для чутливих до безпеки областей (ланцюжок, гаманець, захист команд і нативний рушій) будь ласка, відкрийте issue для обговорення зміни перед поданням pull request.



\---



\## Ліцензія



Дивіться файл ліцензії репозиторію щодо умов використання, модифікації та розповсюдження BlackChpok IDE. Якщо у вашій копії файл ліцензії відсутній, зв'яжіться з мейнтейнером `mortalmad92` перед розповсюдженням.

