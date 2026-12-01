# BlackChpok IDE 3.1.0  Deep Debug & Verification Plan

Status is marked `[x] 100% VERIFIED` only after live code inspection, bug fixing, and verification.

- [x] **1. [100% VERIFIED] Built-in Live Browser & CDP (`browser_panel.py`, `live_preview.py`, `cdp.py`, `dom_bridge.py`)**  auto-start debugging port on `dom_*`/`web_*` calls when browser is idle.
- [x] **2. [100% VERIFIED] Multimodal Vision (`vision.py`, `model_caps.py`, `header_bar.py`)**  verified `mmproj` projector discovery and fixed `caps.images` vision flag in header model menu.
- [x] **3. [100% VERIFIED] Local Vector RAG & Document Indexing (`rag.py`, `embeddings.py`, `retrieval.py`, `knowledge_pack.py`)**  verify code/PDF/DOCX indexing and semantic search without UI freeze.
- [x] **4. [100% VERIFIED] Voice Interface (`voice.py`, `voice_panel.py`)**  verify microphone/STT/TTS lifecycle and graceful fallback when audio hardware is absent.
- [x] **5. [100% VERIFIED] Cloud API Providers & Background Subagents (`providers.py`, `provider_adapters.py`, `cloud_agents.py`)**  verify cloud provider switching and subagent execution.
- [x] **6. [100% VERIFIED] Wallet UI, GDrive Vault & Live P2P Sync (`wallet_dialog.py`, `gdrive_vault.py`, `swarm_p2p.py`, `dht_discovery.py`)**  verify wallet UI, TOTP 2FA, AES-GCM vault, and P2P messaging.
- [x] **7. [100% VERIFIED] Final Release Build (`build_exe.bat` -> `BlackChpokIDE.exe`)**  build final `.exe` only after items 16 are 100% verified.
