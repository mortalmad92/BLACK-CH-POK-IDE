# BlackChpok Model Hub — autonomous discovery, admission and download

Owner decision, 2026-12-24. Binding product requirements and proposed engineering design. Not implemented or physically accepted. Preserve Chain-first priority and the three independent applications. Hub is an IDE module, not a fourth required executable.

## User contract

Select a model and download/use it; no mandatory CPU/GPU layer, context, quantization, thread, backend, path or memory tuning. Automatically detect hardware, choose a supported artifact variant and safe runtime profile within the selected model; clearly identify exact variant, license and total bytes before download. Do not silently substitute models or reduce requested capabilities. Retain previously approved model selection, privacy, consent and independent application startup controls. Autonomy does not authorize spending, credential creation, gated-license acceptance, downloading every listed model, private-data sharing, model replacement or unsafe operations. Start the requested download and prepare the selected model automatically after user action; a user can pause/cancel/retry. No automatic deletion of other models.

## Local resource and compatibility evaluation

Use one shared first-party resource and admission authority for Hub and Engine, not competing estimates. Observe CPU ISA/cores/threads, all accelerator identities and supported driver/backend capabilities, per-device allocatable memory, available RAM and unified-memory topology, bus/PCIe, disk free space and filesystem limits, storage throughput, thermal/power/load constraints and other application reservations as relevant. Hardware data stays local; no fingerprint upload. Count weight tensor extents, per-layer placement, all KV sequences, model-specific compute and loading peaks, tokenizer/projector/adapters, staging and independent RAM reserve. Disk payload is not resident or peak allocation. Never double-count shared RAM or sum incompatible GPU pools. Recheck on resource/model/driver changes and before load; reserve serialized admission. Unknown/stale observations cannot authorize allocation. Respect existing OS, UI, Chain and Light Node resource needs.

Status with text and icons (not color alone), accessible in EN/UK, automatically refreshed for visible/selected candidates and relevant state changes:
- Green: safe predicted full-GPU profile; CPU-only supported fit can use green with explicit CPU-only label, never imply GPU acceleration.
- Blue: safe predicted hybrid GPU+RAM/CPU profile; show placement, resource needs and expected slowdown. Shared/unified-memory devices need explicit label and no double-counting.
- Red: no supported safe profile with current resources, or known unsupported architecture/format. Explain reason, no automatic unsafe load. Distinguish temporary resource pressure and permanent incompatibility. A model may still be downloadable explicitly for another machine, but not falsely marked runnable.
- Gray: unknown or insufficient evidence; not red solely because metadata is incomplete. Show checking/unverified state and reason.
Separate download eligibility (license, access, storage, integrity) from inference fit and distinguish predicted fit from actually verified load. Never claim a supported hybrid placement solely from fractional file size arithmetic. Initial Engine support scoped to explicitly verified architectures/quantizations; catalogue includes other architectures/modalities without promising execution. Do not introduce arbitrary runtime execution.

## Autonomous catalogue and capabilities

Extensible first-party provider adapters for authorized publicly accessible catalogues: prioritize Hugging Face, ModelScope, GitHub releases and local artifacts; retain Civitai and TensorArt discovery candidates from historical Hub and add other lawful documented sources after API, terms and permission checks. Search concurrently with per-source deadlines, pagination, backoff, deduplication, cancellation, lazy bounded metadata retrieval, cached results with freshness and offline support. Cover all discoverable models from supported services, not a false promise of exhaustive internet or gated access. No scraping restrictions bypass, paid API or mandatory account. Respect access/terms and license; mark gated sources and required user consent, do not auto-accept. Treat remote metadata/model cards as untrusted data; render safely, never execute instructions.

Normalize stable model family, publisher, source, immutable revision, exact variant/files and quantization, architecture, modalities, license, sizes, artifact digest and capability evidence. Deduplicate identical artifacts only by verified identity/digest, not title; preserve source provenance. Rank compatible results by task usefulness and estimated performance, not downloads alone. On-demand details: parameter count, context, architecture, format, verified placement, predicted speed, source/variant/license.

Icons (localized tooltips and text accessible): brain = reasoning capability; tools = native tool calls/structured outputs; eye = vision; microphone = audio; optional code icon = coding specialization; shield = publisher-declared moderated/aligned; open/modified alignment flag = publisher-declared uncensored/modified alignment. Distinguish declaration, metadata inference, measured local test, unsupported and unknown. Never infer capability from family name alone, assume all reasoning is specialized or all models are uncensored/censored by default. Native tool calling is distinct from host agent orchestration. Vision requires correct projector and tested runtime when applicable. Modified-alignment label is descriptive only, not permission bypass or guarantee of absence of restrictions. Automatically run small bounded capability/readiness checks after selected artifact loads when safe; cache results by artifact hash, Engine version and profile, invalidate on changes. No automatic generation for every remote model or hidden costly tests. Do not infer content moderation from a single refusal.

## Pre-download speed forecast

No user hardware settings. Estimate decode and prefill separately from exact model geometry, active parameters, supported kernels, placement, measured/estimated effective memory/compute/bus throughput, context and batch. Show range, confidence, assumptions, context and placement; explicitly distinguish theoretical estimate, historical comparable benchmark and current measured speed. If no defensible calibration, show unknown, not invented tokens/s. Optional bounded local resource measurement only when needed and safe, no large benchmark download or continuous stress. After actual authorized load, observe warm-up, peak memory, time to first token, prefill/decode and workload; refine local calibration on meaningful evidence only. MoE, multimodal, speculative decoding, long context, shared memory and unsupported architectures need separate evidence. Do not generalize Qwen speed to all models.

Executed arithmetic thought experiment (12 cases, no GPU test): free VRAM = 11.4,10.5,9.5 GiB, GPU reserve=1 GiB, allocatable host RAM after reserve=48 GiB, staging=2 GiB, all KV and compute buffers GPU. Synthetic variants (weight, KV, GPU buffers) in GiB: small (4.5,.5,.75); Coder proxy (8.99e9/2^30,.796875,.75) at 8K Q8; large (18,1.5,1); very large (65,2,1). Continuous GPU weight fraction = min(weights,max(0,free-1-KV-buffers)); rest CPU. Assume supported split and no other load; red if GPU fixed buffers do not fit or CPU weights+staging exceed 48. Decode estimate 1/(GPU_weight/effective_GPU_bandwidth + CPU_weight/effective_CPU_bandwidth + extra_seconds), pessimistic 180/15 GiB/s and .005s, optimistic 240/30 GiB/s and .002s. These are hypothetical coefficients, not calibrated physical metrics; real tensor placement discrete, KV reads, compute/PCIe, allocator peaks, other tasks and CPU-only alternatives excluded. Do not use this toy model as production admission or predictor.

| Free VRAM | Small | Coder proxy | Large | Very large |
|---|---|---|---|---|
|11.4 GiB|green 33.3–48.2 t/s|green 19.4–27.1|blue 1.4–2.7|red|
|10.5 GiB|green 33.3–48.2|blue 13.0–20.4|blue 1.3–2.5|red|
|9.5 GiB|green 33.3–48.2|blue 7.2–12.8|blue 1.2–2.3|red|

Historical reported Coder decode 27.33 t/s is not a new result. Model proxy is based on prior public Qwen file/config verification in blackchpok_agent_simulation.md. No actual machine observation.

## Download and integrity

Unified autonomous download manager shared by provider adapters. Select lawful reachable sources for the exact pinned artifact manifest and permitted files. Show verified completed bytes/total, percentage only when total known, instantaneous smoothed speed, ETA when supportable, active source, queued/downloading/paused/verifying/ready/error status and aggregate/per-file progress. Unknown length is indeterminate. Display 100% transfer separately from integrity and load readiness. Support interrupted downloads with validated HTTP Range/Content-Range/ETag or provider resume support, bounded retry/backoff and source failover. Never splice mismatched revisions or unverified mirror bytes; require strong digest identity and authenticated manifest for cross-source or P2P chunks. No unauthorized redistribution/seeding. Respect API quotas and access controls.

Reserve disk capacity including partial/temporary files and required companions; validate safe paths, sizes, bounded parsing, symlinks/reparse points, archive traversal/bombs, redirect destinations and source trust. Stage partials, checkpoint meaningful progress with bounded write amplification, verify exact bytes against trusted published digest where available, record provenance, distinguish local-only checksum from independent publisher authentication. No unsafe pickle/remote code execution, untrusted custom kernels or plugins. Publish completed artifacts atomically where supported; incomplete/corrupt artifacts never loaded; clean up own temporaries only with policy and preserve resumable data. Do not restart from zero when safe resume possible. No forced full-file copy, periodic SSD settings writes or hidden paid data transfer. UI updates in RAM, download writes only necessary payload/checkpoints. Shared Hub/Engine artifact identity and readiness state.

## Reference and acceptance

Historical excerpts inspected at STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8: blackchpok_ide/model_hub.py (multi-provider search, resume/progress, artifact metadata), model_hub_panel.py (async UI, stored capability verification), model_caps.py (icons, name/tag heuristics and modified-alignment distinction), hardware.py (independent RAM/VRAM budgets), rust/blackchpok_gguf.rs (bounded metadata/tensor validation, limited known geometry), rust/blackchpok_resources.rs (unknown memory and pressure handling). Improve heuristic evidence, unified admission, exact variants and safe downloads; do not inherit broad family capability assumptions or old external inference engine. Full relevant source/tests review before coding.

Public documentation consulted: https://huggingface.co/docs/huggingface_hub/package_reference/hf_api ; https://www.modelscope.ai/docs/sdk/cli ; https://github.com/civitai/cli ; https://docs.vulkan.org/refpages/latest/refpages/source/VK_EXT_memory_budget.html ; https://docs.nvidia.com/cuda/archive/13.2.0/cuda-driver-api/group__CUDA__MEM.html . References do not authorize importing third-party SDKs or claiming all providers anonymous/free.

Acceptance: actual source integration/pagination/rate-limit/gated/offline tests; cross-provider duplicate vs same-name differing digest; partial/corrupt/range/redirect/disk-full/restart tests; safe format parsing; unknown GPU/CPU-only/shared-memory/multi-GPU and external pressure; exact peak memory on physical hardware, unsupported architectures, progress accuracy, cancellation; capability provenance and small local checks; forecast error against measured prefill/decode on representative models, disclose uncertainty and disable unreliable forecasts. EN/UK accessibility, no required tuning, no idle writes or UI stalls. No Hub/runtime implementation, source integration, benchmark, downloads or dependency added in this slice.

## S51 implementation slice (development, CI pending)

Existing agent panel contains explicit user-selected local GGUF inspection, bounded background metadata/tensor-directory validation, actual on-disk tensor extent counts, declared context and conditional uniform F16 KV payload estimate at up to 2048 tokens. Unknown runtime compatibility and fit remain explicit; no model execution, downloads, licensing acceptance, automatic selection, file write or remote catalogue. Historical projector filtering retained. Native file opening is best-effort against observed final-component replacement, not arbitrary hostile filesystem containment. Physical hardware/UX and remote catalogue/download/verification remain open.

## S54 runtime profile review (CI pending)

The existing local GGUF Model Hub now exposes process-visible CPU threads/features and an explicit review-only CPU/F16 profile using historical capability declarations and KV payload estimates. User supplies trusted local help output and KV budget excluding weights/scratch. No command execution, external connection, automatic GPU choice, or hardware admission; candidate options remain inert. Other inherited profile choices and catalog are tested in core; native runtime binary identity and actual model performance remain open.

## S55 native profile candidate (CI pending)

Historical native model/context/KV placement policy is reused and Model Hub displays a conservative CPU/F16 geometry candidate with memory fit explicitly unverified. No actual backend loading, GPU capability claim, model download or native generation activation. Exact runtime bundle admission and physical performance remain required.

## S56 complete runtime integrity (CI pending)

Explicit local runtime folder + independently obtained manifest SHA-256. Complete exact flat inventory, one native bridge and notice/provenance files, no dynamic plugins. Verify in background, no writes, downloads or load. Result is integrity evidence, not execution authorization. Windows CNG, fixed system utilities on Linux/macOS; absent provider fails closed. Actual binary/headers, import/ACL review and hardware acceptance still required.

## S57 model pin inspection (CI pending)

Model Hub optionally checks an independently obtained GGUF SHA-256 on explicit inspection using its existing background worker. A match is a point-in-time integrity observation only. Exact manifest text is hashed before parsing and runtime folder rechecked for alias/link substitution. No native code is loaded; model and bundle are independently reverified by a separately admitted host before any future execution.

## S63 pinned inspection (CI pending)

Pinned GGUF inspection now parses layout through the retained digest-verified file handle with original revision validated before/after. No unnecessary second weight hash during inspection; native execution still requires independent full bundle/model admission and a fresh digest recheck. Added fixture regression for changed revision. Real V5 physical test is explicitly ignored until reviewed bundle, model and RAM budget exist.
