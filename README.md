# \# BlackChpok IDE 3.0.0

# 

# \*\*English\*\* | \[Українська](README\_UK.md)

# 

# \*\*Autonomous Cross-Platform AI Development Environment\*\* powered by \*\*BlackChpok Chain ($CHPOK)\*\*, \*\*Ed25519\*\* cryptography, \*\*Parallel P2P Subagents\*\*, and \*\*Global NeuroMesh\*\*.

# 

# \---

# 

# \## Key Features

# 

# \### 1. BlackChpok Chain ($CHPOK) \& Ed25519 Cryptography

# \- \*\*Asymmetric Ed25519 Wallet \& Signatures\*\*: Every node generates a deterministic Ed25519 keypair (`chpok1...` address) to cryptographically sign all transactions and blocks.

# \- \*\*Proof-of-Inference (PoI) Mining\*\*: Nodes with discrete GPUs (`>= 6 GB VRAM`, CUDA / ROCm / Metal) earn `$CHPOK` for verified AI inference with built-in anti-cheat rate limiting (`250,000 tokens/hour`).

# \- \*\*Tokenomics \& Governance\*\*: Configurable reward distribution (`90%` worker, `7%` treasury, `3%` burn) managed via the Owner Governance Cabinet (`2FA TOTP`, Passkey, or hardware signature).

# \- \*\*Mempool \& Ledger Explorer\*\*: Real-time transaction queue, block explorer, and balance tracking directly inside the IDE.

# 

# \### 2. Parallel P2P Subagents (Fan-out / Map-Reduce)

# \- \*\*Automatic Task Delegation\*\*: Complex multi-step tasks in chat are automatically split and dispatched across online `BlackChpok Chain ($CHPOK)` peers ranked by VRAM, loaded model, and latency.

# \- \*\*Chat Slash Command\*\*: Use `/swarm\_plan <goal>` to explicitly run parallel P2P subagents and aggregate results into chat.

# \- \*\*Atomic Micro-Payments\*\*: Worker nodes automatically receive `$CHPOK` transfers upon completing remote inference subtasks.

# 

# \### 3. Global NeuroMesh \& Dynamic IP Traversal

# \- \*\*NAT \& Firewall Traversal\*\*: Built-in `STUN` (RFC 5389), `UPnP IGD`, `UDP Hole Punching`, and automatic cross-platform firewall configuration (Windows `netsh`, Linux `ufw`/`firewalld`, macOS `socketfilterfw`).

# \- \*\*24/7 Dynamic Peer Registry\*\*: Nodes automatically announce dynamic IP changes via `POST /swarm/announce` gossip and a GitHub Actions registry workflow (`swarm\_seed\_peers.json`).

# 

# \### 4. Hybrid Local + Cloud AI \& IDE Workspace

# \- \*\*Local GGUF + Gemini\*\*: Run local `llama.cpp` models on GPU/CPU seamlessly alongside cloud Gemini models.

# \- \*\*NEUROMESH Long-Term Memory \& RAG\*\*: Persistent project knowledge graph, codebase indexing, and semantic retrieval.

# \- \*\*Built-in Live Preview \& Voice\*\*: Integrated web/UI preview, file explorer, terminal execution, and voice input/output.

# \- \*\*Non-Blocking Background Self-Diagnostics\*\*: Automatic startup health checks (`self\_diagnostics.py`) logging only errors to `diagnostic\_report.log`.

# 

# \---

# 

# \## Installation \& Quick Start

# 

# \### Windows

# ```bat

# git clone https://github.com

# cd BlackChpokIDE

# install.bat

# run\_ide.bat

# ```

# 

# \### Linux / macOS

# ```bash

# git clone https://github.com

# cd BlackChpokIDE

# python3 -m venv .venv

# source .venv/bin/activate

# pip install -r requirements.txt

# python3 main.py

# ```

# 

# \---

# 

# \## Running Tests

# ```bash

# python -m unittest discover -s tests

# ```



