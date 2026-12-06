# BLACKCHPOK IDE

### Autonomous AI Development Environment

**Think. Plan. Build. Test. Evolve.**

**CH·POK — Context Hub & Peer-to-Peer Orchestration Kernel**

[English](README.md) · [Українська](README_UA.md)

**[Master roadmap, implementation estimates and release gates (UA)](docs/MASTER_ROADMAP.md)** · [Light Node prototype](light_node/README.md)

One repository, independently installable clients, shared chain protocol. The production consensus, global relay and reward settlement are not yet ready.

BLACKCHPOK IDE is an AI-powered development environment built around an autonomous coding agent, local-first model support, project-aware context, and a practical set of tools for software development.

It is designed to help an AI agent work with real codebases rather than only generate isolated snippets. The agent can inspect a workspace, retrieve relevant project context, plan multi-step work, use development tools, make code changes, and review the results. The developer remains in control of the workspace, model configuration, and permission level.

## Meaning behind the name

**BLACK CH·POK IDE** combines the BLACK brand identity with an architectural name for an Integrated Development Environment (IDE):

- **CH — Context Hub:** project intelligence, local RAG, persistent NEUROMESH memory and context selection for AI agents working with real codebases.
- **POK — Peer-to-Peer Orchestration Kernel:** the architectural direction for coordinating local AI execution, specialized agents, tools, and authorized distributed computing through CodeMesh and the BlackChpok Chain ecosystem.

The name expresses a local-first, developer-controlled vision: context-aware AI development with optional distributed execution, explicit disclosure permissions, independently verifiable results and owner-first resource scheduling. Distributed execution and settlement remain under development; see the [Master Roadmap](docs/MASTER_ROADMAP.md) for verified capabilities and release gates.

---

## Contents

- [Meaning behind the name](#meaning-behind-the-name)
- [Key Features](#key-features)
- [Architecture Overview](#architecture-overview)
- [System Requirements](#system-requirements)
- [Installation and Quick Start](#installation--quick-start)
- [AI Models and Providers](#ai-models-and-providers)
- [Security and Privacy](#security--privacy)
- [BlackChpok Chain](#blackchpok-chain)
- [Roadmap and Project Status](#roadmap--project-status)
- [Contributing](#contributing)

## Key Features

### Autonomous AI Agent

- Inspects project files and source code before making changes.
- Plans and executes multi-step development tasks.
- Uses tools to read, search, create, and edit project files.
- Can run development commands and inspect their output.
- Supports task queues and specialized agent workflows.
- Keeps the developer in control through configurable permissions.

### Local-First AI

- Includes a managed llama.cpp runtime that can download a compatible runtime build and launch llama-server.
- Supports CPU execution and compatible GPU backends, including CUDA and Vulkan builds where available.
- Works with local GGUF models.
- Provides integrations for Ollama, LM Studio, llama.cpp, vLLM, and custom OpenAI-compatible local endpoints.
- Allows optional connection to external AI providers.
- Includes a model hub for discovering and downloading models from supported sources.
- Supports vision workflows when the selected model and inference backend accept the required image inputs.

**Local inference is the default direction of the project, while cloud providers remain an optional choice.**

### Project Intelligence & Context

- Workspace-aware file and source-code inspection.
- Local RAG for retrieving relevant information from project files.
- Text retrieval based on SQLite FTS5/BM25, with optional vector-based retrieval.
- Project structure and code navigation support.
- Persistent chat and project context features.
- PDF and DOCX document processing.

### Browser, Preview & Vision

- Integrated browser and live web preview.
- Browser and page inspection, including DOM-related tooling.
- Screenshot capture and image-based context.
- Vision features for compatible multimodal models.
- Desktop interaction capabilities where supported by the current configuration.

### Developer Workspace

- Integrated code editor with syntax highlighting.
- Terminal and command execution tools.
- Git status and change inspection.
- File-change tracking and backup-oriented editing workflows.
- Live preview and hot-reload support for compatible projects.
- MCP integration and a configurable tool layer.
- Ukrainian and English interface localization.

## Architecture Overview

The diagram below illustrates the main logical workflow. It is a high-level guide, not a complete low-level dependency diagram.

~~~mermaid
flowchart TD
    DEV[Developer] --> UI[BLACKCHPOK IDE Workspace]
    UI --> AGENT[AI Agent and Task Orchestration]

    AGENT <--> CTX[Workspace Context and Local RAG]
    AGENT <--> PROVIDERS[Model Provider Layer]

    PROVIDERS --> LOCAL[Local Models and Managed llama.cpp Runtime]
    PROVIDERS --> CLOUD[Optional External AI Providers]

    AGENT --> ROUTER[Tool Routing and Permission Checks]
    ROUTER --> FILES[Files and Project Tools]
    ROUTER --> DEVTOOLS[Terminal, Git and Developer Tools]
    ROUTER --> WEB[Browser, DOM and Live Preview]
    ROUTER --> VISION[Vision and Screenshot Tools]
    ROUTER --> MCP[MCP Integrations]

    FILES --> RESULTS[Tool Results and Verification]
    DEVTOOLS --> RESULTS
    WEB --> RESULTS
    VISION --> RESULTS
    MCP --> RESULTS
    RESULTS --> AGENT
    AGENT --> UI
~~~

The actual execution path depends on the task, selected model, enabled integrations, and permission settings.

## System Requirements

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

## AI Models and Providers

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

## Security & Privacy

**Cross-platform requirement:** BLACKCHPOK IDE targets Windows, Linux and macOS. Shared cryptography and wallet recovery must remain OS-independent. See the [mandatory security architecture](docs/SECURITY_ARCHITECTURE.md#english) and [development rules](AGENTS.md) for implemented features, planned protections and migration requirements.

BLACKCHPOK IDE provides configurable agent permissions. The available modes are designed for different levels of access:

- **Read-only:** the agent can inspect files and run supported read operations, but cannot write changes.
- **Workspace:** file changes are restricted to the selected project workspace.
- **Full access:** grants broader access; potentially destructive operations should be reviewed carefully.

Certain actions, including publishing changes through Git, are designed to require explicit confirmation.

A local model can process prompts on the local machine, but this does not automatically make every IDE operation offline. External model providers, model downloads, browser access, and other network-enabled tools may communicate with third-party services.

For sensitive work:

- Prefer a local inference provider when appropriate.
- Review the active permission mode before starting an agent task.
- Check commands before allowing potentially destructive operations.
- Keep API keys, passwords, and access tokens out of source code and public repository files.
- Review the privacy terms of any external provider or service you connect.

## BlackChpok Chain

The project also explores a separate P2P and distributed-infrastructure direction under the name **BlackChpok Chain ($CHPOK)**. This work is associated with peer-to-peer communication, cryptographic security, and distributed computing concepts.

The **$CHPOK** ticker shares the CH·POK architectural identity of the IDE. It is not the name of an implemented consensus algorithm or proof-of-work mechanism.

This part of the project should be treated as experimental and evolving. Its inclusion here describes the project's direction and should not be interpreted as a claim that every planned network or token-related capability is already available as a production service.

## Roadmap & Project Status

BLACKCHPOK IDE is an evolving project. Areas for continued development include:

- Improving agent reliability on long-running and multi-step tasks.
- Strengthening context selection and retrieval for large codebases.
- Expanding real-application and browser-based verification workflows.
- Improving tool execution traces, diagnostics, and error reporting.
- Refining the user interface, accessibility, and onboarding experience.
- Maintaining clearer documentation for model compatibility, platform support, and security boundaries.

These are development directions, not guarantees about delivery dates. Check the repository's issues, commits, and release information for the latest implementation status.

The project metadata currently identifies the codebase as version **3.1.0**. Features and stability may vary by configuration, model backend, and operating environment.

## Contributing

Bug reports, reproducible test cases, and improvement suggestions are welcome. Please review [CONTRIBUTING.md](CONTRIBUTING.md) before submitting a contribution.

---

**BLACKCHPOK IDE — Think. Plan. Build. Test. Evolve.**
