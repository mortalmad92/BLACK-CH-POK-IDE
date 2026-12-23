# BLACK·CH·POK IDE

**Website documentation:** [License](https://blackchpok.pages.dev/en/license/) · [Roadmap](https://blackchpok.pages.dev/en/roadmap/) · [Security](https://blackchpok.pages.dev/en/security/) · [Updates](https://blackchpok.pages.dev/en/updates/) (R4 candidate, deployment pending). [Binding maintenance rules](docs/PUBLIC_WEBSITE_MAINTENANCE.md).

**Official website:** [blackchpok.pages.dev](https://blackchpok.pages.dev/) · [Public block and monetary transaction explorer](https://blackchpok.pages.dev/en/explorer/) · [Installation](https://blackchpok.pages.dev/en/install/) · [Voluntary support](https://blackchpok.pages.dev/en/support/). The explorer is being deployed as a read-only public interface; verified live chain data, full-history search and global participant counts are not yet available. It is not a wallet or exchange and does not authorize payments. The website is an optional discovery mirror, not a consensus dependency.

**Component naming transition:** BlackChpok Memory (NEUROMESH), BlackChpok PieceGrid (CodeMesh), BlackChpok GPU Grid (NeuralMesh), BlackChpok Verification (Guardian), BlackChpok Workbench Live (Live Studio), BlackChpok Models (Model Hub). These are preliminarily screened working presentation labels in STABLE, not registered marks. Legacy code, protocol and data identifiers remain valid. [Name register](docs/NAME_REGISTER.md).

**License: [BCCL-1.0](LICENSE) — Source-Available.** Free personal, educational and noncommercial use, including local modification. Commercial use, resale and commercial hosting require a separate written license. [Commercial licensing](COMMERCIAL_LICENSE.md) · [Український переклад](LICENSE_UA.md) · [Copyright](COPYRIGHT.md). Third-party licenses remain in force.

**Community Development:** public ideas, bug reports and reproducible test reports are welcome. See [participation rules](CONTRIBUTING.md) and [COMMUNITY](https://github.com/mortalmad92/BLACK-CH-POK-IDE/tree/COMMUNITY). External code merges are on hold pending rights and security review.

## Voluntary support for development

If you would like to support the ongoing development of BLACK CH·POK IDE and its author, you can make a completely voluntary contribution via PayPal.

**PayPal recipient: `mortalmad92@gmail.com`**

Contributions are optional, in any amount. By contributing, you acknowledge that the author and developer may use the funds at their discretion for project development, equipment, infrastructure, time spent developing, or personal needs. Contributions do not purchase software, services, priority, ownership, intellectual property, tokens, investment returns or any other entitlement. No payment is required to participate in the community. This is personal voluntary support, not a charitable fundraising claim or a promise of delivery. Thank you for supporting the project!

### Autonomous AI Development Environment & Distributed Intelligence Platform

**CH·POK — Context Hub & Peer-to-Peer Orchestration Kernel**

**Think. Plan. Build. Test. Evolve.**

[![Python 3.11 or newer](https://img.shields.io/badge/Python-3.11%2B-3776AB?logo=python&logoColor=white)](#system-requirements) [![Target platforms](https://img.shields.io/badge/Target-Windows%20%7C%20Linux%20%7C%20macOS-5865F2)](#system-requirements) [![Active development](https://img.shields.io/badge/Status-Active%20development-E59E36)](#roadmap-and-release-status) [![License BCCL-1.0](https://img.shields.io/badge/License-BCCL--1.0-blue)](LICENSE)

[English](README.md) · [Українська](README_UA.md) · [Third-party software notices](docs/THIRD_PARTY_NOTICES.md)

[Master roadmap and release gates (UA)](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/docs/MASTER_ROADMAP.md) · [Light Node prototype](light_node/README.md) · [Security architecture](docs/SECURITY_ARCHITECTURE.md)

**Resume development:** read [AGENTS.md](AGENTS.md), the [current project status](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/docs/PROJECT_STATUS.md), then the relevant roadmap sections. Verify the recorded branch, commit and CI before continuing. [Coordination issue #17](https://github.com/mortalmad92/BLACK-CH-POK-IDE/issues/17) is the fallback pointer if this checkout is stale; no previous chat memory is required.

**BLACK CH·POK IDE** is a local-first AI development environment with an ambitious goal: unite autonomous coding agents, personal AI models and a voluntary peer-to-peer computing network in one intuitive workspace. Build, test, review and evolve software using your own hardware — or request help from a network when you need more intelligence.

The architecture combines three complementary AI capabilities:

| Capability | Purpose |
| --- | --- |
| **Local AI** | Run your own model and work with local files and tools. |
| **BlackChpok PieceGrid** | Delegate bounded tasks to independent agents running compatible models on other computers. |
| **BlackChpok GPU Grid** | Distribute the computation of one large model across many compatible computers. |

A unified chat, owner-first resource scheduling and a proposed CHPOK service economy connect these capabilities. The long-term goal is to make advanced AI accessible to both powerful workstations and modest CPU-only computers, without requiring users to share resources.

**Development status — active, not production-ready.** The local IDE and experimental components exist. BlackChpok GPU Grid distributed inference, autonomous public model sharing, complete remote agent workflows, confidential execution, finalized CHPOK payments and exchange integration remain targets, not released services. The latest consolidated [development roadmap](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/docs/MASTER_ROADMAP.md) is tracked in [PR #51](https://github.com/mortalmad92/BLACK-CH-POK-IDE/pull/51); the default branch may lag behind the candidate. No public network or financial activation is authorized.

## Contents

- [Meaning behind the name](#meaning-behind-the-name)
- [One ecosystem, three products](#one-ecosystem-three-products)
- [Execution modes](#execution-modes)
- [The development experience](#the-development-experience)
- [Target architecture](#target-architecture)
- [Distributed intelligence and quality](#distributed-intelligence-and-quality)
- [BlackChpok GPU Grid: collective AI models](#blackchpok-gpu-grid-collective-ai-models)
- [Security and privacy](#security--privacy)
- [BlackChpok Chain and CHPOK](#blackchpok-chain-and-chpok)
- [Light Node](#light-node)
- [Current capabilities](#current-capabilities)
- [System requirements](#system-requirements)
- [Installation and quick start](#installation--quick-start)
- [AI models and providers](#ai-models-and-providers)
- [Roadmap and release status](#roadmap-and-release-status)
- [Contributing](#contributing)

## Meaning behind the name

**BLACK CH·POK IDE** combines the BLACK brand identity with an architectural name for an Integrated Development Environment.

| Component | Meaning |
| --- | --- |
| BLACK | Brand identity |
| C — Context | Project-aware knowledge and relevant working context |
| H — Hub | Unified context management, local RAG and BlackChpok Memory memory |
| P — Peer-to-Peer | Optional distributed compute across authorized network participants |
| O — Orchestration | Coordination of models, agents, tools, tasks and resources |
| K — Kernel | The logical orchestration core, not an operating-system kernel |
| IDE | Integrated Development Environment |

CH·POK is the architectural identity shared by the IDE and the proposed $CHPOK utility-token ecosystem. It is not the name of an implemented consensus or cryptographic proof algorithm.

## One ecosystem, three products

*Target — independently installable products in one repository with shared, versioned protocols.*

| Product | Purpose |
| --- | --- |
| **BLACKCHPOK IDE** | Developer workspace, autonomous AI agents, local inference, optional network-based AI execution and opt-in compute provision |
| **BlackChpok Chain** | Independent headless network/ledger service, wallet RPC, consensus and settlement; no IDE or GPU required |
| **BlackChpok Light Node** | Lightweight CPU-only network service and optional wallet cabinet, independently installable without the IDE or model runtime |

The architecture targets Windows, Linux and macOS. Common protocol, wallet and cryptographic logic must remain interoperable across operating systems. Support for older hardware and architectures depends on practical validation.

## Execution modes

*Target — one workspace and chat history, three ways to work.*

| Mode | Main agent | Optional network assistance |
| --- | --- | --- |
| Local Only | Your local model | Off; no network inference charges |
| Hybrid | Your local model | BlackChpok PieceGrid **or** BlackChpok GPU Grid, one at a time |
| Network Only | A chosen network model | Direct network inference with a lightweight local tool controller; no local model or GPU required |

Choose a local model, open a project folder, create a chat and describe a task. In Hybrid, a compact selector beside the message field enables one type of network helper and its model list. The primary agent can delegate a scoped task through a tool, report which helper it uses and why, independently review the result and integrate accepted changes. No extra chat or mandatory configuration wizard.

Network Only is designed for users who want to purchase computing services without providing their own hardware. They may obtain CHPOK through a future supported transfer or exchange deposit and spend within a preapproved budget. A trusted local controller mediates tools and approvals; a remote model never receives unrestricted local file, terminal or desktop access. No silent fallback to a different model, privacy scope or local inference.

### Owner-first resource sharing

*Target — sharing is optional and independent of the chosen chat mode.*

- Offer an already installed compatible model as a BlackChpok PieceGrid worker, reusing immutable weights when safe and isolating other users' inference sessions from personal files, prompts and memory.
- Contribute only approved model parts or a separately authorized seed role to BlackChpok GPU Grid. A persistent storage limit, starting at zero, controls the aggregate contribution; no fixed 1 GB allocation.
- Automatically use spare GPU capacity **between the owner's requests** when sufficient memory, thermal and workload headroom exists. One provider compute mode at a time by default. No external GPU admission while the owner has an active task.
- On a new owner request, stop accepting remote work, safely drain or hand it over, and release the required resources before local inference. Resume sharing when safe; never force the user to wait for an entire remote task or repeatedly reload models without benefit.
- Compact settings and truthful status indicators show real use, available resources and verified rewards. Sharing is off by default; local work always comes first.

## The development experience

*Target — a complete, intuitive, futuristic workspace, not a separate dashboard.*

### Autonomous agent workflow

Describe a goal in chat. The agent inspects the workspace, retrieves relevant context, plans numbered tasks, selects tools and compatible models, edits permitted files, runs checks, evaluates failures, repairs candidates and presents evidence for review. Long-running work should support pause, resume, cancellation and recovery without losing the user's changes.

### BlackChpok Workbench Live

The creation process is visualized directly inside the main IDE and chat. An embedded, collapsible Studio will show:

- A living dependency graph of the planner, coding, reasoning, vision, image-generation, builder and verification agents.
- A real event timeline, live file changes, scoped diffs, previews, visual defects and authorized image assets.
- Actual states for waiting, execution, review, verification, delivery, failure and cancellation, with no fabricated thinking or progress.
- Transparent model selection, privacy and consent, effort, budgets and resource measurements when available.
- Integrated review, approval and recovery controls with real actions behind every enabled control.

The left-hand chat list and main editor remain accessible. BlackChpok Models, Terminal, Tasks and Search retain independently manageable panels or windows; BlackChpok Workbench Live itself never becomes a separate floating window. Layout, geometry and preferences persist. The target is responsive, accessible rendering, optional reduced motion, and full Ukrainian/English localization with extensible language catalogs.

### Multimodal creation

The intended agent team can combine software engineering, image generation and editing, vision-based inspection and visual QA. A web project can be built with generated assets, previewed at different viewport sizes, independently inspected and repaired where necessary. Outputs are bound to the exact candidate revision and approved before integration. Model capabilities, provenance, privacy and quality checks matter more than catalog labels.

## Target architecture

The following conceptual diagram includes components that are not yet fully integrated or production-ready.

~~~mermaid
flowchart TD
    U[Developer] --> W[IDE workspace and embedded BlackChpok Workbench Live]
    W --> A[Agent and task orchestration]
    A <--> C[Context Hub: BlackChpok Memory and Local RAG]
    A --> T[Permission-aware tools and MCP]
    A --> M{Execution mode}
    M --> L[Local models]
    M --> N[Authorized network execution]
    N --> X{Select one network mode}
    X --> D[BlackChpok PieceGrid: independent agents]
    X --> F[BlackChpok GPU Grid: one distributed model]
    D --> P[Compatible compute providers]
    F --> Q[Verified partial weights and elastic GPU groups]
    Q --> P
    P --> V[Independent code and visual verification]
    L --> V
    T --> V
    V --> I[Staged integration and user review]
    I --> W
    V --> S[Accepted-work settlement gate]
    S --> B[BlackChpok Chain and wallet RPC]
    H[Light Node service] --> B
~~~

### Context Hub

BlackChpok Memory persistent memory, local RAG, workspace indexing, code navigation, contextual retrieval and lazy tool-schema routing form the foundation for handling large projects. The goal is bounded, relevant context and crash-safe continuity rather than a claim of an unlimited model context window. Model context capacity and actual retrieval quality depend on the configured backend and validation.

## Distributed intelligence and quality

*Target — reliable coordination and verified results rather than a collection of independent AI responses.*

**BlackChpok PieceGrid (BCMP)** will decompose complex goals into a dependency graph of bounded, versioned work units, route approved context to suitable agents, transfer content-addressed artifacts with integrity checks, resume interrupted transfers and assemble the accepted result transactionally. Heavy builds, tests and integration may run remotely on authorized workers to keep a thin client responsive.

The proposed Compute Marketplace uses discovery hints from DHT, signed capabilities, measured network latency, inference throughput, queue availability, task quality and quoted cost to select compatible providers. DHT proximity alone is not a reliable performance measure. User-selected effort (Local Only, Low, Medium, High, Maximum) controls the allowed degree of parallel assistance together with the actual dependency graph and budget; no fixed number of agents is guaranteed.

**Proof of Quality (PoQ)** is a proposed acceptance and payment gate, not an implemented consensus algorithm. Acceptance criteria are defined before execution. Independent verification should establish functional, integrity, security and, when relevant, visual requirements. The Incremental Quality Engine (IQE) prioritizes affected tests and dependencies, escalates when evidence is incomplete, and reuses trustworthy evidence only for matching inputs and revisions. A matching hash or a successful tool call alone is not proof of correctness.

Candidate generation, verification, accepted delivery and settlement are distinct states. Failed or rejected work must not be charged as accepted work; unused reservations are released under the agreed rules. A bounded repair loop can retry without exceeding the approved aggregate budget. Independent verification and explicit acceptance are required before production settlement.

<a id="neuralmesh-collective-ai-models"></a>

## BlackChpok GPU Grid: collective AI models

*Target — distributed inference, not a claim of physically unified VRAM.*

BlackChpok GPU Grid is intended to let compatible computers cooperate on one model too large for an individual participant. It is different from BlackChpok PieceGrid independent agents and from BlackChpok Memory persistent memory.

- **Integrated model catalog:** choose approved model revisions directly in chat, view verified online contributors, executable coverage, active groups, reserves, availability, measured speed and request load. Green readiness requires an actually usable complete route; downloaded bytes alone are not enough.
- **Partial-only provisioning:** ordinary workers and coordinators fetch only needed verified ranges or approved prepartitioned artifacts from Hugging Face or authorized peers. No automatic full-model download or reassembly. Full Seed is a separate voluntary, license-compliant role; Partial Seed distributes permitted cached pieces.
- **Adaptive MicroShard:** automatic allocation inside the user's host-wide storage grant, accounting for cached, reserved and staged bytes. Transport chunks are distinct from executable layers, tensors or expert partitions; supported runtime partitioning is required.
- **Measured scheduling:** prioritize real GPU/RAM capacity, disk performance, peer throughput, RTT, reliability and compatibility rather than geographic proximity alone. Prefer suitable SSD/NVMe storage for hot work and independent failure domains for reserves.
- **Elastic groups:** form additional complete serving groups when demand and capacity justify them, isolate concurrent user sessions, apply fair queues, and consolidate or recover groups when participants leave. Recovery may use compatible hot, warm or cold reserves and locally journaled accepted output; if no safe route remains, pause rather than silently downgrade.

The current development candidate has review-only placement, measurement, weight verification and resource-accounting foundations. Real distributed model execution, partial-download integration, private cross-host inference, live catalog and physical acceptance remain open.

## Security & Privacy

*Existing foundations and mandatory target safeguards.*

Local-first processing does not mean that every operation is offline. Users choose models and integrations; external providers, downloads, browsing and network tools may communicate outside the machine. Configurable tool permissions and confirmation boundaries remain essential.

The distributed design requires explicit disclosure of exact job scope, authorized recipients, data classification, deadlines and revocable consent. Remote workers must not gain unrestricted access to the user's workspace, shell, credentials or wallet. Transport uses authenticated signed messages and encrypted channels; storage, keys, logs and artifacts require bounded access and lifecycle controls.

TLS and ordinary containers do not protect plaintext against a privileged remote host. Private distributed execution must remain blocked until a separately audited confidential execution layer, compatible hardware-backed attestation, verified key release and provider isolation satisfy the roadmap. No silent privacy downgrade. Current BlackChpok PieceGrid review/testnet work is limited to public or synthetic fixtures.

The chain and wallet design requires standard cryptography, protected keys, authenticated recovery, explicit owner/member authorization and preservation of existing balances, history and 2FA. No automatic migration or mainnet activation is authorized. See [Security architecture](docs/SECURITY_ARCHITECTURE.md) and [development rules](AGENTS.md).

## BlackChpok Chain and CHPOK

*Target — a utility economy for verified AI services; no live market or production settlement is claimed.*

BlackChpok Chain is intended to coordinate shared wallet identity, finalized ledger state, authenticated RPC and accepted-service settlement. CHPOK is designed as a unit of payment for authorized computing services, not a promise of investment returns.

**Circulation:** a consumer spends existing CHPOK → funds are reserved under an agreed quote → verified work is accepted → eligible providers receive payment → providers spend or transfer those same units. A future exchange integration may allow external acquisition and withdrawal, subject to legal, security and liquidity checks.

| Provider role | Proposed payable service |
| --- | --- |
| BlackChpok PieceGrid | Accepted independent inference or task results |
| BlackChpok GPU Grid | Verified useful computation in an accepted complete result |
| Full / Partial Seed | Unique verified useful delivery of permitted weights |
| Storage / reserve | Necessary verified retention or availability under a separately funded contract |
| Light Node / verifier | Independently verified network or review service |

Configured disk capacity, idle hardware, online time alone and failed or duplicate computation do not generate automatic rewards. Pricing must account for verified accepted work, with signed quotes, aggregate caps, atomic reservations, bounded fees, refund of unused funds, replay protection and conservation. A reserve or recovery service must have its own explicit funding, rather than creating tokens or secretly charging a buyer.

The roadmap retains a proposed lifetime cap of 21 million CHPOK, including historical issuance, and a historical 20-protocol-year allocation proposal; neither establishes live monetary policy. The unified service economy requires supply and ledger audit, economic simulation and separate governance approval of any tariffs, fees, issuance or incentives. No guaranteed income, price, exchange listing or liquidity.

## Light Node

*Target — network participation without a powerful GPU or installed IDE.*

A lightweight client is intended to support authenticated reachability, bounded synchronization, independently verified useful network service, reconnection and an optional wallet cabinet. The design aims to let supported low-resource computers contribute useful services without inference. Rewards, where approved, must depend on verified qualifying service and protocol-wide budgets, not merely uptime or a local timer.

The [current Light Node prototype](light_node/README.md) provides a separate CLI and experimental signed reachability, diagnostics, discovery and wallet-draft features. It is not a live consensus participant or reward-earning client.

## Current capabilities

The existing IDE provides a workspace editor, AI agent and task workflows, configurable tools and permissions, local-model management, RAG, persistent context, browser and live preview, compatible Vision workflows, terminal, Git and MCP integrations. Actual behavior depends on the checked-out revision, model and system. See the roadmap for evidence and integration progress; experimental code is not equivalent to a complete released workflow.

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

The [Master Roadmap](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/docs/MASTER_ROADMAP.md) defines implementation evidence and release gates. The engineering sequence is S0 baseline and containment; S1 local agent and integrated UX; S2 complete remote code workflow; S3 multimodal execution; S4 distributed scale; S5 confidential execution; S6 chain, wallets and Light Node; S7 final integrated acceptance. Release requires real-model, platform, network, resource, recovery and security evidence — not simply more tests or a larger codebase.

**Mainnet, real rewards, public relay, live transfers and migration are not authorized.** The final product vision does not establish current production readiness or a release date.

### Licensing and pre-releases

First-party material is available under the [BLACK CH·POK Community & Commercial License 1.0 (BCCL-1.0)](LICENSE), a custom source-available license, not an OSI-approved open-source license. Free noncommercial use and private modification are permitted; redistribution and commercial use are limited as specified in the license. See [commercial terms and inquiries](COMMERCIAL_LICENSE.md), [copyright](COPYRIGHT.md), [name and logo policy](TRADEMARK_POLICY.md), and [third-party notices](docs/THIRD_PARTY_NOTICES.md). The publication of this license is not a release or third-party dependency clearance. The first public pre-release should identify its exact commit, verified capabilities, setup steps and known limitations. Publishing a pre-release does not authorize network activation or real settlement.

### Optional analyzer components

The IDE uses its own BlackChpok Verification security policy and is preparing optional Ruff (MIT) and Biome (MIT OR Apache-2.0) integrations. Reviewed release assets may be staged in the background; this revision does not automatically execute or activate them. See [third-party software notices](docs/THIRD_PARTY_NOTICES.md) for upstream attribution and remaining distribution requirements.

## Contributing

Bug reports, reproducible test cases, and improvement suggestions are welcome. Review [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md) before contributing. Use synthetic fixtures; never commit private keys, credentials, personal data or model weights.

---

**BLACKCHPOK IDE — Think. Plan. Build. Test. Evolve.**
