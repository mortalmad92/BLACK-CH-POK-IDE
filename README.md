# BLACK·CH·POK IDE

### Autonomous AI Development Environment & Distributed Intelligence Platform

**CH·POK — Context Hub & Peer-to-Peer Orchestration Kernel**

**Think. Plan. Build. Test. Evolve.**

[![Python 3.11 or newer](https://img.shields.io/badge/Python-3.11%2B-3776AB?logo=python&logoColor=white)](#system-requirements) [![Target platforms](https://img.shields.io/badge/Target-Windows%20%7C%20Linux%20%7C%20macOS-5865F2)](#system-requirements) [![Active development](https://img.shields.io/badge/Status-Active%20development-E59E36)](#roadmap-and-release-status) ![License not published](https://img.shields.io/badge/License-Not%20published-6B7280)

[English](README.md) · [Українська](README_UA.md)

[Master roadmap and release gates (UA)](https://github.com/mortalmad92/BlackChpokIDE/blob/integration/design-and-blockchain/docs/MASTER_ROADMAP.md) · [Light Node prototype](light_node/README.md) · [Security architecture](docs/SECURITY_ARCHITECTURE.md)

**Resume development:** read [AGENTS.md](AGENTS.md), the [current project status](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/integration/design-and-blockchain/docs/PROJECT_STATUS.md), then the relevant roadmap sections. Verify the recorded branch, commit and CI before continuing. [Coordination issue #17](https://github.com/mortalmad92/BLACK-CH-POK-IDE/issues/17) is the fallback pointer if this checkout is stale; no previous chat memory is required.

BLACKCHPOK IDE is an autonomous, local-first AI development environment designed to evolve into a unified platform for building software with collaborating AI agents and distributed computing. Its goal is to take a developer from an idea to a working, tested and reviewed product inside a single workspace — with control over code, context, permissions, computing resources and cost.

**Development status:** this README describes the target product vision as well as existing capabilities. The local IDE and several experimental components exist; full remote agent workflows, confidential distributed computing, public network deployment, finalized settlement and production CHPOK functionality are not yet released. Features below labeled *Target* are requirements, not promises of current availability. The linked integration-branch roadmap is the authoritative development register; the default branch can lag behind it.

## Contents

- [Meaning behind the name](#meaning-behind-the-name)
- [One ecosystem, three products](#one-ecosystem-three-products)
- [Execution modes](#execution-modes)
- [The development experience](#the-development-experience)
- [Target architecture](#target-architecture)
- [Distributed intelligence and quality](#distributed-intelligence-and-quality)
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
| H — Hub | Unified context management, local RAG and NEUROMESH memory |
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

*Target — the user selects the execution mode independently of whether they provide compute to others.*

| Mode | How AI work is performed |
| --- | --- |
| Local Only | AI inference runs on the user's configured local models; no network compute purchases |
| Hybrid | Local inference with explicitly authorized network assistance for suitable tasks |
| Network Only | Main agent and specialized subagents run through the BlackChpok network; no mandatory local model, GPU, CUDA or local inference runtime |

Network Only is intended to make AI-assisted software development accessible on supported CPU-only computers. Users may obtain CHPOK through a future supported transfer or external deposit, agree to a bounded quote and request AI work without having to share hardware or earn tokens themselves. Exchange integration, deposits and real payments require separate release approval and are not currently offered.

A separate opt-in **Compute Provider** mode will let owners offer spare compatible resources. Local work always has priority: sharing stops or yields when the owner needs the hardware, and a slot is not treated as released until the backend actually stops. Network Only never silently falls back to local inference; unavailable peers or insufficient budget must produce an honest waiting or blocked state while the editor remains available.

## The development experience

*Target — a complete, intuitive, futuristic workspace, not a separate dashboard.*

### Autonomous agent workflow

Describe a goal in chat. The agent inspects the workspace, retrieves relevant context, plans numbered tasks, selects tools and compatible models, edits permitted files, runs checks, evaluates failures, repairs candidates and presents evidence for review. Long-running work should support pause, resume, cancellation and recovery without losing the user's changes.

### BlackChpok Live Studio

The creation process is visualized directly inside the main IDE and chat. An embedded, collapsible Studio will show:

- A living dependency graph of the planner, coding, reasoning, vision, image-generation, builder and verification agents.
- A real event timeline, live file changes, scoped diffs, previews, visual defects and authorized image assets.
- Actual states for waiting, execution, review, verification, delivery, failure and cancellation, with no fabricated thinking or progress.
- Transparent model selection, privacy and consent, effort, budgets and resource measurements when available.
- Integrated review, approval and recovery controls with real actions behind every enabled control.

The left-hand chat list and main editor remain accessible. Model Hub, Terminal, Tasks and Search retain independently manageable panels or windows; Live Studio itself never becomes a separate floating window. Layout, geometry and preferences persist. The target is responsive, accessible rendering, optional reduced motion, and full Ukrainian/English localization with extensible language catalogs.

### Multimodal creation

The intended agent team can combine software engineering, image generation and editing, vision-based inspection and visual QA. A web project can be built with generated assets, previewed at different viewport sizes, independently inspected and repaired where necessary. Outputs are bound to the exact candidate revision and approved before integration. Model capabilities, provenance, privacy and quality checks matter more than catalog labels.

## Target architecture

The following conceptual diagram includes components that are not yet fully integrated or production-ready.

~~~mermaid
flowchart TD
    U[Developer] --> W[IDE workspace and embedded Live Studio]
    W --> A[Agent and task orchestration]
    A <--> C[Context Hub: NEUROMESH and Local RAG]
    A --> T[Permission-aware tools and MCP]
    A --> M{Execution mode}
    M --> L[Local models]
    M --> N[Authorized network execution]
    N --> D[CodeMesh: scoped task and artifact transfer]
    D --> P[Compatible compute providers]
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

NEUROMESH persistent memory, local RAG, workspace indexing, code navigation, contextual retrieval and lazy tool-schema routing form the foundation for handling large projects. The goal is bounded, relevant context and crash-safe continuity rather than a claim of an unlimited model context window. Model context capacity and actual retrieval quality depend on the configured backend and validation.

## Distributed intelligence and quality

*Target — reliable coordination and verified results rather than a collection of independent AI responses.*

**CodeMesh (BCMP)** will decompose complex goals into a dependency graph of bounded, versioned work units, route approved context to suitable agents, transfer content-addressed artifacts with integrity checks, resume interrupted transfers and assemble the accepted result transactionally. Heavy builds, tests and integration may run remotely on authorized workers to keep a thin client responsive.

The proposed Compute Marketplace uses discovery hints from DHT, signed capabilities, measured network latency, inference throughput, queue availability, task quality and quoted cost to select compatible providers. DHT proximity alone is not a reliable performance measure. User-selected effort (Local Only, Low, Medium, High, Maximum) controls the allowed degree of parallel assistance together with the actual dependency graph and budget; no fixed number of agents is guaranteed.

**Proof of Quality (PoQ)** is a proposed acceptance and payment gate, not an implemented consensus algorithm. Acceptance criteria are defined before execution. Independent verification should establish functional, integrity, security and, when relevant, visual requirements. The Incremental Quality Engine (IQE) prioritizes affected tests and dependencies, escalates when evidence is incomplete, and reuses trustworthy evidence only for matching inputs and revisions. A matching hash or a successful tool call alone is not proof of correctness.

Candidate generation, verification, accepted delivery and settlement are distinct states. Failed or rejected work must not be charged as accepted work; unused reservations are released under the agreed rules. A bounded repair loop can retry without exceeding the approved aggregate budget. Independent verification and explicit acceptance are required before production settlement.

## Security & Privacy

*Existing foundations and mandatory target safeguards.*

Local-first processing does not mean that every operation is offline. Users choose models and integrations; external providers, downloads, browsing and network tools may communicate outside the machine. Configurable tool permissions and confirmation boundaries remain essential.

The distributed design requires explicit disclosure of exact job scope, authorized recipients, data classification, deadlines and revocable consent. Remote workers must not gain unrestricted access to the user's workspace, shell, credentials or wallet. Transport uses authenticated signed messages and encrypted channels; storage, keys, logs and artifacts require bounded access and lifecycle controls.

TLS and ordinary containers do not protect plaintext against a privileged remote host. Private distributed execution must remain blocked until a separately audited confidential execution layer, compatible hardware-backed attestation, verified key release and provider isolation satisfy the roadmap. No silent privacy downgrade. Current CodeMesh review/testnet work is limited to public or synthetic fixtures.

The chain and wallet design requires standard cryptography, protected keys, authenticated recovery, explicit owner/member authorization and preservation of existing balances, history and 2FA. No automatic migration or mainnet activation is authorized. See [Security architecture](docs/SECURITY_ARCHITECTURE.md) and [development rules](AGENTS.md).

## BlackChpok Chain and CHPOK

*Target — utility-based economic coordination; no live market or production settlement is claimed.*

The independent BlackChpok Chain is intended to support shared wallet identity, finalized state, authenticated RPC and verifiable service settlement across the ecosystem. **CHPOK** is designed as a utility unit for obtaining authorized computing services, not a promise of investment returns.

The user will see available and reserved balance, signed cost estimates, aggregate spending limits, accepted usage, released reservations and transaction receipts. Compute providers may receive payment for independently verified, accepted work. User-funded payments transfer existing units rather than creating new issuance. Separately proposed protocol incentives require independent service evidence and a bounded issuance policy.

The roadmap proposes a lifetime cap of 21 million CHPOK, inclusive of historical issuance, and a 20-protocol-year allocation framework for compute and light-network incentives. The proposed economics, fee structure, consensus rules and activation remain subject to simulation, audit and explicit governance approval. No guaranteed rewards, price, exchange listing or deposit availability.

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

### Windows

1. Install Python 3.11 or newer from [python.org](https://www.python.org/downloads/). During setup, enable **Add Python to PATH** and the **tcl/tk** component.
2. Clone the repository and enter the project directory:

   ~~~bash
   git clone https://github.com/mortalmad92/BlackChpokIDE.git
   cd BlackChpokIDE
   ~~~

3. Run the installer:

   ~~~bat
   install.bat
   ~~~

   The script creates a virtual environment, installs the dependencies listed in requirements.txt, and runs the built-in self-test.

4. Start the IDE:

   ~~~bat
   run_ide.bat
   ~~~

### First launch and local data

The repository deliberately excludes `userdata/`, model weights, browser profiles and private keys. Do not copy another user's data directory. On Windows the default writable data location is `%APPDATA%\BlackChpokIDE`; an existing portable `userdata/` beside the source can also supply models and the runtime. Set `BLACKCHPOK_HOME` before launching to select another writable data location.

On first launch, the setup wizard detects hardware and offers to install missing components, download a compatible llama.cpp runtime and a local GGUF model, and verify that the model server responds. Internet access and sufficient disk space are required for downloads. You can skip the model setup and use the model hub later. Vision models may additionally require a matching mmproj file from the model hub. Settings, memory, chats and browser data are created locally; no personal data from the developer is required.

### Linux / Unix-like systems

1. Install Python 3.11 or newer and make sure Tcl/Tk support is available in your Python installation.
2. Clone the repository:

   ~~~bash
   git clone https://github.com/mortalmad92/BlackChpokIDE.git
   cd BlackChpokIDE
   ~~~

3. Create and activate a virtual environment, then install dependencies:

   ~~~bash
   python3 -m venv .venv
   source .venv/bin/activate
   python -m pip install --upgrade pip
   python -m pip install -r requirements.txt
   ~~~

4. Run the self-test and launch the application:

   ~~~bash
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
build_exe.bat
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

The [Master Roadmap](https://github.com/mortalmad92/BlackChpokIDE/blob/integration/design-and-blockchain/docs/MASTER_ROADMAP.md) defines implementation evidence and release gates. The engineering sequence is S0 baseline and containment; S1 local agent and integrated UX; S2 complete remote code workflow; S3 multimodal execution; S4 distributed scale; S5 confidential execution; S6 chain, wallets and Light Node; S7 final integrated acceptance. Release requires real-model, platform, network, resource, recovery and security evidence — not simply more tests or a larger codebase.

**Mainnet, real rewards, public relay, live transfers and migration are not authorized.** The final product vision does not establish current production readiness or a release date.

### Licensing and pre-releases

Package metadata (`pyproject.toml`) declares `Proprietary`. A standalone LICENSE file and public licensing terms have not been published; source availability does not grant an open-source license. Usage and distribution terms require the owner's decision. The first public pre-release should identify its exact commit, verified capabilities, setup steps and known limitations. Publishing a pre-release does not authorize network activation or real settlement.

## Contributing

Bug reports, reproducible test cases, and improvement suggestions are welcome. Review [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md) before contributing. Use synthetic fixtures; never commit private keys, credentials, personal data or model weights.

---

**BLACKCHPOK IDE — Think. Plan. Build. Test. Evolve.**
