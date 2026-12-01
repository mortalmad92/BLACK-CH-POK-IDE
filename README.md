# BlackChpok IDE 3.1.0

**English** | [??????????](README_UK.md)

**Autonomous AI-First Development Environment & Decentralized Compute Node** combining an embedded C/CUDA `llama.cpp` LLM/Vision engine, 76+ autonomous developer tools, local RAG, MCP, voice interface, Live Browser CDP automation, and the **BlackChpok Chain (`$CHPOK`)** P2P network.

## Complete Feature Inventory (All 183 Modules)
- **Native Local LLM & Vision Runtime (`blackchpok_ide/native/`, `vision.py`, `model_caps.py`)**: Direct in-process `.gguf` inference on NVIDIA CUDA / RPC / CPU, automatic `mmproj` vision loading, VRAM cleanup on exit, KV-cache management, and quiet console logs.
- **Instant Header Model Switcher & Multi-Provider Hub (`header_bar.py`, `model_hub.py`, `providers.py`)**: 1-click switching between added local GGUF models and configured cloud APIs (OpenAI, Anthropic, Gemini, DeepSeek, OpenRouter, Groq, xAI, Ollama, LM Studio).
- **Autonomous AI Agent & 76+ Tools (`agent.py`, `agent_tools.py`, `ast_index.py`, `live_edit.py`, `hmr.py`)**: Surgical diff editing, AST indexing, Python syntax checks, hot-reload edits, and smart parameter alias normalization.
- **Task Queue, Autonomous Planner & Subagents (`queue_engine.py`, `autonomous.py`, `planner.py`, `cloud_agents.py`)**: Multi-step plans, background queue with live disk hot-sync (`queue.json`), and parallel subagent execution.
- **Built-in Live Browser & CDP (`browser_panel.py`, `live_preview.py`, `cdp.py`, `dom_bridge.py`, `web_ai.py`)**: Embedded browser preview, DOM tree/CSS inspection, console reading, responsive viewport checks, and automated clicks/typing.
- **Desktop Vision & OS Control (`screenshot.py`, `imaging.py`, `app_control.py`)**: Full-screen & region capture, automatic latest-screenshot resolution, cropping, grid inspection, visual diff analysis, and window/mouse/keyboard control.
- **Guarded Terminal & Git (`terminal.py`, `shell_session.py`, `command_guard.py`, `git_repo.py`, `changes_panel.py`)**: Safety-filtered shell sessions, visual diff stats, branch switching, and commits.
- **Local RAG, MCP, Voice & Self-Learning (`rag.py`, `mcp_client.py`, `voice.py`, `selflearning.py`, `self_diagnostics.py`, `in_app_audit.py`)**: Offline vector search over code/PDF/DOCX, MCP tool servers, voice commands, persistent self-learning memory, and automated tool auditing.
- **Full Code Editor & Bilingual UI (`editor.py`, `syntax.py`, `outline_panel.py`, `palette.py`, `hidpi.py`, `i18n.py`)**: Syntax highlighting, symbol outline, command palette (`Ctrl+P`), HiDPI scaling, and Ukrainian/English UI.
- **BlackChpok Chain (`$CHPOK`) & Zero-IP P2P (`swarm_mesh.py`, `swarm_p2p.py`, `dht_discovery.py`, `wallet_dialog.py`)**: Ed25519 cryptography (`chpok1...`), TOTP 2FA, Windows Hello/Passkey, AES-GCM vault, Proof-of-Inference GPU mining (`>= 6 GB VRAM`), `21,000,000 $CHPOK` hard cap with halving, `ChronoHashClock`, `BlockhashReplayGuard`, `ForkLockoutConsensus`, `ShredRelayTree`, `ParallelAccountScheduler`, and Mainline DHT peer discovery.

## Quick Start
- Clone: `git clone https://github.com`
- Setup: `python -m venv .venv && .venv\Scripts\activate && pip install -r requirements.txt`
- Run: `python main.py`
