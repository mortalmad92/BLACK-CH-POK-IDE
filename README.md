# BLACK CH·POK IDE

**Local-first autonomous AI development environment & distributed intelligence platform**

*Think. Plan. Build. Test. Evolve.*

[English](README.md) · [Українська](README_UA.md) · [Official website](https://blackchpok.pages.dev/) · [Explorer](https://blackchpok.pages.dev/en/explorer/)

[![Active development](https://img.shields.io/badge/Status-Active%20development-E59E36)](#roadmap-and-release-status) [![License BCCL-1.0](https://img.shields.io/badge/License-BCCL--1.0-blue)](LICENSE) [![Python 3.11+](https://img.shields.io/badge/Python-3.11%2B-3776AB)](#system-requirements)

BLACK CH·POK IDE brings local AI models, coding agents, project tools and persistent knowledge into one workspace. Its long-term goal is to make autonomous software development accessible on personal computers, with optional peer-to-peer assistance and independently verified results.

**Development source, not a production release.** `main` contains published source; `STABLE` contains ongoing candidates. Distributed inference, live monetary settlement, public network activation and full native parity are not accepted production capabilities. [Current evidence](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/docs/PROJECT_STATUS.md) · [Master roadmap](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/docs/MASTER_ROADMAP.md).

## One ecosystem, three products

| Product | Purpose |
| --- | --- |
| **BLACK CH·POK IDE** | Autonomous developer workspace, editor, AI models, tools and optional network assistance. |
| **BlackChpok Chain** | Independent headless ledger, authenticated wallet RPC, consensus and settlement — target architecture. |
| **BlackChpok Light Node** | Lightweight independent network service, diagnostics and optional wallet cabinet; no GPU required — target architecture. |

Independent installation and interoperable shared protocols across Windows, Linux and macOS are engineering targets. See [Chain](chain_node/README.md) and [Light Node](light_node/README.md).

## Current capabilities

The published IDE source includes a workspace editor, chat and task workflows, permission-aware tools, terminal, Git and MCP integrations, local model management, RAG, persistent context, browser/live preview and compatible Vision workflows. Actual results depend on the selected revision, hardware and model; experimental paths are not full acceptance.

## The development experience

### Autonomous agent workflow

Target: describe a goal once; the agent plans, navigates real files, writes code, runs tests, repairs failures and continues toward evidence-based completion. Accept live corrections, preserve manual edits, resume after interruptions and retain explicit Stop/Cancel and permission boundaries.

### BlackChpok Workbench Live

Target: real-time code changes, dependency graphs, agent/model activity, previews, diffs, test results and review inside the main IDE. No simulated typing or invented progress. Responsive accessible UA/EN UI, minimal settings and automatic safe defaults.

### Multimodal creation

Target: software, image assets, vision-based inspection and visual QA in one workflow, with revision-bound artifacts, consent, provenance and independent verification.

## Execution modes

| Mode | Intended behavior |
| --- | --- |
| Local Only | Local model and approved local tools; no network inference charges. |
| Hybrid | Local coordinator with optional authorized network assistance. |
| Network Only | Selected network model and lightweight local tool controller; no local GPU required. |

The distributed design distinguishes independent agent tasks from one distributed model; no silent model or privacy downgrade. Anonymous free routes and owner-configured free tiers are preferred for autonomous migration; optional paid routes require explicit budget and consent. Network work must remain scoped and independently checked.

### Owner-first resource sharing

Opt-in only, off by default. Owner work preempts external jobs; resource limits, isolated sessions, safe drain/resume and verified useful service are mandatory. [Full contract](docs/PRODUCT_FEATURES_EN.md#owner-first-resource-sharing).

## Target architecture

| Component | Role |
| --- | --- |
| BlackChpok Memory (NEUROMESH) | Persistent knowledge, local RAG, verified experience and selective retrieval. |
| BlackChpok PieceGrid (CodeMesh) | Bounded parallel tasks, independent agents and verified artifact assembly. |
| BlackChpok GPU Grid (NeuralMesh) | One large model across compatible machines, verified partial weights and elastic serving. |
| BlackChpok Verification (Guardian) | Independent security, correctness and quality checks. |
| BlackChpok Workbench Live (Live Studio) | Embedded development and review experience. |
| BlackChpok Models (Model Hub) | Model discovery, compatible runtime and model management. |

These are preliminary presentation labels, not registered marks. Existing protocol/data/code identifiers remain valid. [Name register](docs/NAME_REGISTER.md).

### Context Hub

Bounded demand-driven context, lazy tools, revision-aware retrieval and durable encrypted history are the design direction; no claim of unlimited model context. [Adaptive AI engine](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/docs/ADAPTIVE_AI_ENGINE.md).

## Distributed intelligence and quality

PieceGrid targets scoped dependency-aware delegation, measured routing, resumable transfers and independently accepted results. Proof of Quality is an acceptance concept, not a consensus algorithm. [Detailed design](docs/PRODUCT_FEATURES_EN.md#distributed-intelligence-and-quality).

<a id="neuralmesh-collective-ai-models"></a>

## BlackChpok GPU Grid: collective AI models

Target: partial-weight provisioning, measured resource scheduling and resilient multi-host inference — not physically unified VRAM. Real distributed inference remains unaccepted. [Full design](docs/PRODUCT_FEATURES_EN.md#blackchpok-gpu-grid-collective-ai-models).

## Security & Privacy

Local-first is not a promise of offline operation: approved external tools, providers and downloads can use the network. Remote workers must never receive unrestricted local access. Private cross-host execution is blocked until independent confidential-execution and key-release gates pass; TLS or ordinary containers alone are insufficient. Current review paths use public/synthetic fixtures where required.

Mandatory design: per-wallet isolation, encrypted data and backups, authenticated OWNER/MEMBER recovery, QR/TOTP/PIN access, independent transaction-bound approval for spending, post-quantum transition, no private data on the public chain and no silent downgrade. [Security architecture](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/docs/SECURITY_ARCHITECTURE.md) · [Recovery](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/docs/RESILIENT_RECOVERY_POLICY.md).

## BlackChpok Chain and CHPOK

CHPOK is intended as a utility unit for authorized computing services, not an investment promise. Proposed settlement: signed quote → reserve existing funds → verify useful work → accept delivery → pay eligible providers or release unused funds. No rewards merely for uptime, configured capacity, duplicate or failed work.

The proposed 21 million lifetime cap (including historical issuance) and historical 20-protocol-year allocation remain proposals, not live monetary policy. Existing history, identity and balances must be audited and preserved. No mainnet, live rewards, public relay, real payments or exchange listing is authorized.

The [public explorer](https://blackchpok.pages.dev/en/explorer/) is read-only by design; verified live data, full history and global counts remain pending. It is not a wallet or exchange; the site is not a consensus dependency.

## Light Node

The [current prototype](light_node/README.md) includes a separate CLI and experimental signed reachability, diagnostics, discovery and wallet drafts. Target: bounded low-resource operation, verified network service and optional authenticated cabinet. It is not an accepted live consensus or reward-earning client.

## System requirements

| Component | Requirement or guidance |
| --- | --- |
| Python | Python 3.11 or newer |
| GUI support | A Python installation with Tcl/Tk support |
| Operating system | Windows and Linux/Unix-like launch scripts are included; compatibility depends on the system's Python and GUI environment |
| CPU | A 64-bit processor; inference speed depends on the selected model and backend |
| GPU | Optional. Compatible llama.cpp builds can use supported acceleration backends such as CUDA or Vulkan |
| RAM and VRAM | Model-dependent. Requirements vary with model size, quantization, context length, and GPU offloading |
| Storage | Allow space for the application, Python dependencies, model runtime, downloaded models, and project indexes |
| Network | Needed for dependency installation, model/runtime downloads, and any external provider or online service |

There is no single RAM or VRAM requirement that fits every model. Check the size and runtime requirements of the model you intend to use before downloading it.

## Installation & Quick Start

**Installer status:** the source installer is a development candidate. Windows, Linux and macOS are target platforms; clean-install CI for Python 3.11/3.12 is pending. A successful source setup is not a native model, GUI, hardware or BlackChpok Verification acceptance. The PR candidate includes verified managed llama.cpp first-install paths for Windows ZIP, Linux glibc x64/ARM64 (CPU), and macOS Intel/Apple Silicon TAR.GZ. Assets require official URLs, exact size and SHA-256; fresh POSIX publication requires a loader probe and does not overwrite existing runtimes. Physical compatibility and actual model execution remain unverified; a separately configured compatible local server is still supported. No native macOS/Linux application package is released.

### Windows

1. Install Python 3.11 or newer from [python.org](https://www.python.org/downloads/). During setup, enable **Add Python to PATH** and the **tcl/tk** component.
2. Clone the repository and enter the project directory:

   ~~~bash
   git clone https://github.com/mortalmad92/BLACK-CH-POK-IDE.git
   cd BLACK-CH-POK-IDE
   ~~~

3. Run the installer:

   ~~~bat
   tools/install.cmd
   ~~~

   The script creates a virtual environment, installs the dependencies listed in requirements.txt, and runs the built-in self-test.

4. Start the IDE:

   ~~~bat
   run_ide.bat
   ~~~

### First launch and local data

The repository deliberately excludes `userdata/`, model weights, browser profiles and private keys. Do not copy another user's data directory. On Windows the default writable data location is `%APPDATA%\BlackChpokIDE`; an existing portable `userdata/` beside the source can also supply models and the runtime. Set `BLACKCHPOK_HOME` before launching to select another writable data location.

The first-run wizard detects hardware. On supported Windows, Linux and macOS configurations it offers verified llama.cpp and local GGUF model setup, subject to compatibility checks; unsupported configurations can use a separately configured runtime. Internet access and sufficient disk space are required for downloads. You can skip the model setup and use the model hub later. Vision models may additionally require a matching mmproj file from the model hub. Settings, memory, chats and browser data are created locally; no personal data from the developer is required.

### Linux and macOS

Install 64-bit Python 3.11+ with Tcl/Tk and venv/ensurepip. Debian/Ubuntu and Linux Mint may require the corresponding python3-tk and python3-venv packages; on macOS a python.org installer with Tk support is recommended. Git or a local repository copy is required.

~~~bash
git clone https://github.com/mortalmad92/BLACK-CH-POK-IDE.git
cd BLACK-CH-POK-IDE
bash install.sh
bash run_ide.sh
~~~

Both platform wrappers use one Python installer, validate Python and Tcl/Tk, preserve existing .venv, install compatible binary dependencies, run pip check and perform a self-test with a temporary profile. No sudo, model downloads or wallet migration. Inspect and manually rename a broken .venv if necessary; do not delete userdata.

Check without installing dependencies: `tools/install.cmd --check-only` or `bash install.sh --check-only`. Updating dependencies is explicit with `--upgrade`. From PowerShell use `.\tools/install.cmd` and `.\run_ide.bat`.

For the consolidated development candidate, use `git switch STABLE` after cloning (or `git clone --branch STABLE`); `main` retains the earlier manual installation path. If the wrapper is unavailable, install dependencies in an isolated venv and run the self-test before launching. No automatic runtime installation on an unsupported configuration.

~~~bash
python3 -m venv .venv
source .venv/bin/activate
python -m pip install --upgrade pip
python -m pip install -r requirements.txt
python main.py --selftest
bash run_ide.sh
~~~

### Self-test

The application includes a startup/self-diagnostic command:

~~~bash
python main.py --selftest
~~~

Use it to check core components and receive a diagnostic result before launching the graphical interface.

### Build a Windows executable

The repository includes a Windows build script:

~~~bat
tools/build_exe.cmd
~~~

The script runs the self-test and uses PyInstaller. The packaged application is expected at:

~~~text
dist/BlackChpok/BlackChpok.exe
~~~

## AI models and providers

BLACKCHPOK IDE separates the agent workflow from the inference provider, so the model backend can be changed without changing the overall development workflow.

| Provider or backend | Usage |
| --- | --- |
| Managed llama.cpp | IDE-managed local runtime and GGUF model execution |
| Ollama | Local model server |
| LM Studio | Local OpenAI-compatible server |
| vLLM | Local OpenAI-compatible inference server |
| Custom local endpoint | Other compatible local inference servers |
| External AI providers | Optional cloud-based model access, depending on configuration |

The integrated model hub includes discovery and download workflows for supported model sources such as Hugging Face, GitHub, Civitai, and TensorArt.

Actual capabilities depend on the selected model and backend. Tool calling, context limits, structured output, and image understanding are not universal model features. Vision workflows may also require a compatible multimodal model and its supporting projector file.

## Roadmap and release status

1. Preserve original data, history, Python reference and accepted work.
2. Restore existing OWNER/MEMBER cabinets and authenticated recovery.
3. Complete independent Chain/Light Node, safe payments and verified read-only public data.
4. Complete shared first-party Rust migration, local agent and model runtime; safe independent fixes continue in parallel.
5. Extend resilient encrypted knowledge, distributed intelligence and the remaining ecosystem (mobile, messaging, plugins, multimodal and cross-platform releases).

Python is the functional and visual reference until accepted replacement. Replace avoidable dependencies progressively, preserve tested compatibility and document justified exceptions. [Native migration](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/docs/NATIVE_MIGRATION_OVERNIGHT.md) · [First-party transition](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/docs/IP_DEPENDENCY_TRANSITION.md) · [Transaction-first delivery](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/docs/TRANSACTION_FIRST_DELIVERY.md).

For developers: [STABLE agent rules](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/AGENTS.md), [current status](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/docs/PROJECT_STATUS.md), [canonical roadmap](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/docs/MASTER_ROADMAP.md). Read only applicable requirements; verify actual refs and CI. Full release needs all applicable acceptance gates and separate authorization; CI alone is insufficient. No release date promised.

### Licensing and pre-releases

[**BCCL-1.0**](LICENSE) is a custom source-available license, not OSI-approved open source. Free personal, educational and noncommercial use and private modification are permitted under its terms. Commercial use, resale and commercial hosting require separate written permission; redistribution is restricted. Third-party licenses remain in force. [Commercial terms](COMMERCIAL_LICENSE.md) · [UA translation](LICENSE_UA.md) · [Copyright](COPYRIGHT.md) · [Name/logo policy](TRADEMARK_POLICY.md) · [Third-party notices](docs/THIRD_PARTY_NOTICES.md).

### Optional analyzer components

Optional Ruff (MIT) and Biome (MIT OR Apache-2.0) integrations are development candidates; no automatic activation is claimed. See [third-party notices](docs/THIRD_PARTY_NOTICES.md).

## Contributing

Ideas, reproducible bug reports and test reports are welcome. [Participation rules](CONTRIBUTING.md) · [COMMUNITY](https://github.com/mortalmad92/BLACK-CH-POK-IDE/tree/COMMUNITY) · [Security reporting](SECURITY.md). External code merges remain subject to rights and security review. Never submit credentials, private keys, personal data or model weights.

## Voluntary support for development

If you would like to support the ongoing development of BLACK CH·POK IDE and its author, you can make a completely voluntary contribution via PayPal.

**PayPal recipient: `mortalmad92@gmail.com`**

Contributions are optional, in any amount. By contributing, you acknowledge that the author and developer may use the funds at their discretion for project development, equipment, infrastructure, time spent developing, or personal needs. Contributions do not purchase software, services, priority, ownership, intellectual property, tokens, investment returns or any other entitlement. No payment is required to participate in the community. This is personal voluntary support, not a charitable fundraising claim or a promise of delivery. Thank you for supporting the project!

## Meaning behind the name

**CH·POK — Context Hub & Peer-to-Peer Orchestration Kernel.** Architectural identity, not a consensus algorithm or OS kernel.

[Website license](https://blackchpok.pages.dev/en/license/) · [Roadmap](https://blackchpok.pages.dev/en/roadmap/) · [Security](https://blackchpok.pages.dev/en/security/) · [Updates](https://blackchpok.pages.dev/en/updates/) · [Install](https://blackchpok.pages.dev/en/install/) · [Support](https://blackchpok.pages.dev/en/support/) · [Website maintenance](docs/PUBLIC_WEBSITE_MAINTENANCE.md).

[Detailed product vision](docs/PRODUCT_FEATURES_EN.md) · [Previous full description (historical)](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/a6c3592e94228019a191c6d6b77cd784efc952c1/README.md). Canonical roadmap and current evidence take precedence over historical descriptions.
