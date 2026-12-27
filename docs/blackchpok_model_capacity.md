# BlackChpok AI Agent — automatic model residency and concurrency

Owner decision, 2026-12-24. Binding requirement; runtime and allocator implementation are pending. Preserve the blockchain-first delivery order and three independent application roles. No new executable, dependency, model download or paid service is authorized by this document.

## Automatic admission

The number of simultaneously resident local models is determined automatically from actual available accelerator memory and model-specific memory requirements, not a fixed model-count limit or a required user setting. Resident models and simultaneously executing inference requests are distinct: schedule execution according to compute capacity, latency, context and memory budgets. Do not maximize model count at the expense of the selected primary model, task quality or system responsiveness.

For every candidate model/backend/context/device placement, estimate resident weight bytes, KV cache for all admitted sequences, peak compute/scratch buffers, temporary load allocations, backend/allocator overhead and any additional components (e.g. vision projector, adapters, draft models). Use checked integer bytes, actual tensor layout and supported runtime measurement; a GGUF file size or parameter count alone is not a safe allocation bound. Count shared allocations once only when sharing is verified. Quantization and context changes must be supported by the selected backend and preserve task requirements.

For each physical GPU independently, incremental peak allocation plus not-yet-reflected committed reservations must fit inside the fresh observed allocatable free VRAM minus adaptive safety headroom. Do not subtract already resident allocations twice; reconcile reservations with actual backend telemetry. Check host RAM and shared-memory limits separately, including mapped/resident weights, CPU offload, staging, other processes and OS/IDE/Chain/Light Node headroom. Do not sum independent GPU memories unless supported placement is proven; unified/shared RAM is not an extra independent memory pool. Unknown, stale or inconsistent availability or unsupported model geometry does not authorize new GPU allocations. Never assume an advertised total is available.

## Runtime behavior

- Discover trusted local model artifacts and metadata, actual device/backend capabilities and current pressure automatically. No mandatory downloads or model replacement. Do not load every stored model indiscriminately: admit task-relevant models with primary model priority.
- Serialize admission and reserve estimated peak bytes before launching another load or growing context. Recheck availability at allocation time. Verify actual memory footprint and readiness after load; release reservations on cancellation, failure or unload. External allocation races remain possible; handle allocation failure without unbounded retries, UI freezes or losing an active task.
- Prefer existing compatible resident models. Queue work when capacity is exhausted; unload idle, unpinned models using safe task boundaries and hysteresis. Do not evict an active model solely to increase resident count. Resume on demand; avoid repeated load/unload cycles.
- If needed, choose smaller valid context/batch settings within task requirements or a supported CPU/RAM offload profile within separately verified RAM budget. Never silently reduce requested task quality, replace the primary model, rely on system swap or enable cloud/paid fallback. Respect explicit user preference and local-only policy. If no safe fit exists, report and defer.
- Monitor RAM/VRAM and GPU/CPU pressure while relevant work is running; react to resource changes without a permanent high-frequency idle polling loop. Keep transient observations and reservations in RAM. Persist only actual user changes or useful bounded durable model-profile evidence with write-on-change policy; no periodic SSD telemetry writes.
- Display automatic resident count, current model states, measured/free VRAM, reservations, and reasons for queue/refusal via centralized EN/UK language maps. No fake loaded state or claim of verified capability from an estimate. Keep UI minimal.

## Illustrative admission cases

All values hypothetical, in GiB (not actual benchmark). Free memory is measured before any new allocation, and a 1 GiB headroom is used only for this illustration. With 11 GiB free and no pending reservations, the new-allocation budget is 10 GiB: two 4 GiB peak models fit; three do not. One 9.5 GiB peak model fits; two do not. A model whose weights alone are 9 GiB but whose total peak is 10.5 GiB does not fit this budget. Actual headroom and model estimates must be calibrated and measured, not fixed to these examples.

## Historical and public references

STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8: inspected initial excerpts of blackchpok_ide/hardware.py (separate RAM/VRAM budgets, reserve, context ladder and actual free memory), blackchpok_ide/runtime.py (runtime lifecycle and readiness), rust/blackchpok_resources.rs (unknown availability and pressure hysteresis), rust/blackchpok_runtime_profile.rs (geometry and KV budget admission), rust/blackchpok_local_model.rs (device capabilities, measured timings and single-model legacy assumption), rust/native_local_model.rs (compatibility adapter). The old single-model assumption is not a new-product restriction. Full relevant implementation and test review remains required before coding.

Public references consulted: https://docs.nvidia.com/cuda/archive/13.2.0/cuda-driver-api/group__CUDA__MEM.html (reported free memory may not all be allocatable and observations can race); https://github.com/ggml-org/llama.cpp/blob/master/tools/fit-params/README.md and https://github.com/ggml-org/llama.cpp/blob/master/common/fit.h (projected memory, context, weights, compute and device-level fitting). These are engineering references, not permission to introduce or copy external runtime code. First-party Rust design and approved provider/backend exceptions remain in force.

## Acceptance

Test exact fit, one-byte overflow, arithmetic overflow, missing/stale telemetry, GPU allocation failure, concurrent admission, pending reservation reconciliation, multi-GPU separation, shared memory, context growth, CPU offload, external VRAM pressure, active model protection, cancellation and restart. Verify no idle SSD writes and no orphan allocations. Physical tests on the owner's RTX 3060 12 GB with the existing Qwen2.5 14B Instruct and Coder Q4_K_M artifacts, plus representative smaller models if already available and approved. Record actual model/context/compute peak bytes, resident count, inference latency and responsiveness; do not claim that both 14B models fit on one GPU without evidence. No functional allocator or model concurrency benchmark in this documentation slice.

## Engine integration

See [autonomous agent architecture](blackchpok_agent_architecture.md) for first-party model execution, exact token admission, shared work state and hot task revision. Model residency and execution concurrency remain separate; no mandatory external inference server.

- See [owner-PC simulation](blackchpok_agent_simulation.md) for model-specific hypothetical 4K–32K KV estimates and free-VRAM sensitivity. These are not default hard limits or measured allocations.

- [BlackChpok Model Hub](blackchpok_model_hub.md) uses the same resource and admission authority for pre-download compatibility and speed estimates; no parallel conflicting calculator.

## Compact AI systems and unified memory

Apply the existing measured resource admission to NVIDIA RTX Spark (Windows ARM64), DGX Spark (Linux ARM64), Apple Silicon, Jetson and other shared-memory systems; count shared physical memory once, respect driver allocation limits, OS/Chain/Light Node headroom, thermal and power pressure. CUDA/ROCm/HIP/Vulkan/Metal/NPU paths are separate capability and verification gates, not assumed from a supported CPU target. No new backend, dependency or performance claim. See [platform coverage](blackchpok_platforms.md).

## Multi-host residency

Extend local capacity admission using the actual STABLE contiguous-layer planner and its regression cases in [distributed compute](blackchpok_distributed_compute.md). Separate preview from real reservations, include model/backend identity, per-layer weights/KV and measured scratch/link budgets, owner-first and expiry; do not equate aggregate VRAM with feasible or fast inference. No fixed historical device count as product policy or new runtime dependency.
