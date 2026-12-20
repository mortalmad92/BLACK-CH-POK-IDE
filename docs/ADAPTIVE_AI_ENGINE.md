# Adaptive AI Engine — modern inference and storage technology requirements

Owner decision: 2026-12-20. Status: approved requirements / pending implementation and acceptance. STABLE first; not a release or evidence of functionality. The master roadmap remains the requirements authority.

## Mandatory development direction

Use the maximum beneficial modern, freely usable technologies across supported hardware, not only the owner's PC. Reuse existing verified components before adding dependencies. Implement first-party functionality in native Rust; Python remains the frozen migration/parity and rollback reference. Proven native C/C++/CUDA kernels may run behind typed, local, isolated adapters; Python-dependent engines are optional external experiments, never mandatory core dependencies. Preserve Codex/Astra UI, local-agent priority, current migration/acceptance sequence, Guardian, privacy, authorization and release gates. Expose shared services to Model Hub, ordinary agent, migration supervisor, authorized subagents, NEUROMESH/RAG and eventually Distributed GPU Fabric. No forced activation or replacement of working profiles.

## Required technology coverage

| ID | Technology | Required evaluation / integration |
|---|---|---|
| AAI-01 | llama.cpp, ik_llama.cpp, KTransformers | Stable llama.cpp baseline; optional compatible alternatives, feature probing, pinned releases, measured backend selection and rollback. KTransformers requires platform/CPU/model dependency validation. |
| AAI-02 | KV cache quantization, Flash Attention | Evaluate F16/Q8/Q4 supported K/V combinations, memory, correctness and context quality; validate attention compatibility. |
| AAI-03 | IQ2/IQ3 and other supported quantization | Model-aware quality/speed/memory comparison, exact architecture and tokenizer compatibility; never silently requantize original model. |
| AAI-04 | MoE expert offloading and dynamic expert cache | CPU RAM + GPU expert placement, measured hot expert residency, eviction and reuse; only for compatible MoE models. |
| AAI-05 | Automatic tensor offloading | Determine actual free RAM/VRAM, buffers, model metadata and reserved resources; choose supported placement without repeated OOM. |
| AAI-06 | Speculative decoding, N-gram speculative decoding | Evaluate ngram-simple/map/cache/mod and compatible draft-model methods; main model verifies draft; retain only profiles that improve workload and preserve semantics. |
| AAI-07 | Prompt caching | Exact compatible token-prefix reuse, RAM and optional disk persistence; measure hit rate and time to first token. |
| AAI-08 | Continuous batching | Scheduling and fair cancellation, per-session isolation, actual memory and demand, priority for foreground/local agent; benchmark throughput and individual latency. |
| AAI-09 | CUDA Graphs | Detect backend support; measure performance and memory overhead; safe fallback. |
| AAI-10 | AVX2 optimization | Detect CPU ISA at runtime; select compatible binaries/SIMD, thread and NUMA tuning where applicable; no unsupported instructions. |
| AAI-11 | FIM completion | Model-specific fill-in-middle templates, cursor-local context, low latency, explicit acceptance of edits through existing Point Edit/Guardian. |
| AAI-12 | Adaptive context | Model/runtime-specific context and token budgeting, output reserve, relevant NEUROMESH/RAG retrieval; preserve history outside KV, avoid silently truncating required inputs. |
| AAI-13 | Memory mapping, lazy loading, prefetch | Read-only mapped GGUF/model blocks, selective asynchronous prefetch, bounded buffers and measured page faults; avoid unnecessary full copies. |
| AAI-14 | NVMe offloading and SSD expert streaming | Experimental cold weights/expert paging, RAM-first promotion, measured I/O overlap and locality. Never treat OS swap as a performance feature; distinguish mmap from explicit expert streaming. Dense models and random I/O may be very slow. |
| AAI-15 | Persistent KV/prompt cache | Compatible llama.cpp disk prompt cache or slot persistence where supported; evaluate LMCache-like tiers or optional external LMCache only when compatible. Persist only useful exact compatible prefixes, not indiscriminate per-token writes. |
| AAI-16 | Asynchronous I/O and platform prefetch | Windows overlapped I/O / PrefetchVirtualMemory, Linux readahead/io_uring where supported, portable fallback; optional DirectStorage research on Windows. |
| AAI-17 | GPU direct storage | NVIDIA GDS only on officially supported Linux hardware/drivers; not supported on current Windows RTX 3060 configuration. DirectStorage is a separate Windows API and experimental integration, not a proven LLM speedup. |
| AAI-18 | SSD-backed vector indexing | Evaluate DiskANN/Slate-ANN or compatible Rust disk-backed ANN versus existing vector_rank/native_rag; measure recall, p95 latency, rebuild cost, RAM and storage. Incremental indexing and content-addressed deduplication within authorized scope. |
| AAI-19 | Continuous technology evaluation | User-configurable discovery of public upstream releases, official documentation and reproducible research; deduplicate candidates, assess license/security/platform/benefit, stage and benchmark independently before activation. No arbitrary execution of discovered code or automatic trust expansion. |

## Shared adaptive memory and storage engine

GPU compute + VRAM hot tier; CPU/RAM warm tier; SSD/NVMe cold tier. Detect actual interface (M.2 is a form factor, not proof of NVMe), available capacity, observed read/write bandwidth/latency, thermal and health counters where available. On the owner's reference configuration (RTX 3060 12 GiB, Ryzen 5 3600 AVX2, 64 GiB RAM, 1 TB M.2, Windows), prioritize current dense 14B model performance and responsiveness first. MoE-specific optimizations only apply to compatible new models. A larger SSD is not extra VRAM or equivalent RAM, and no guaranteed tokens/s or model size is claimed.

Separate immutable model store, disposable caches and durable user data. Cache identity includes exact weight/tokenizer revision, runtime/cache format, adapters, template, RoPE/context settings, token prefix and wallet/workspace/session authorization. No cross-tenant private cache reuse, no private cache uploads. Protect at rest using existing reviewed encryption and key management; if runtime cannot safely persist private cache, disable disk persistence for it. Integrity checks, atomic manifests, crash recovery, cache invalidation, safe deletion and user-visible clear/disable controls. Do not promise physical erasure on SSD.

Use adaptive read-ahead, cache admission based on measured saved work vs I/O, promotion/eviction based on reuse, and read-only cold weight access wherever practical. User-configurable disk location, budget, minimum free space, RAM/VRAM reserve and SSD write budget; monitor actual capacity, reads/writes, health, temperature and latency. Batch writes, deduplicate, throttle background activity under foreground contention, stop optional cache writes under low space or health warnings. Preserve chat/history and project data when evicting caches. No arbitrary capacity allocation or forced use of 1 TB. Do not change OS paging, BIOS or filesystem configuration without explicit approval.

## Native integration and acceptance

Reuse existing runtime.py/hardware.py/model_hub.py as behavior references, rust/native_local_model.rs for native local requests, rust/context_policy.rs, rust/native_rag.rs, rust/vector_rank.rs, gpu_fabric.py/gpu_chunk_cache.py/gpu_measurement.py contracts for future Rust ports. Keep one shared adaptive runtime service, not one engine per panel. Current native local client is a client for an operator-owned server, not yet an owned process manager: preserve its trust boundary and add explicitly owned native runtime lifecycle only through existing acceptance/security gates.

Profiles: AUTO, MAX SPEED, MAX QUALITY, MAX CONTEXT, MAX MODEL, LOW MEMORY, EXPERIMENTAL. English default / Ukrainian complete localization. Show backend/version, enabled/unsupported/disabled status and reason per feature, model and quantization, actual VRAM/RAM/SSD use, cache hit rate, page faults, read/write traffic, estimated vs actual metrics, prompt tokens/s, generation tokens/s, TTFT, p95, temperatures when available, baseline delta and fallback status. No simulated telemetry.

Priority phases: (1) migrate and accept native runtime baseline with capability probes, existing Q8/Flash/CPU+GPU behavior; (2) benchmark ngram, prompt cache, adaptive context, FIM, KV quantization and placement; (3) batching, CUDA/AVX2 and alternative engines, MoE offload/cache; (4) SSD persistent cache and prefetch, disk-backed RAG; (5) experimental SSD weight/expert streaming and direct I/O, then eligible network integration following existing roadmap gates. Do not displace the current migration acceptance priority. Each phase independently testable.

Benchmark fixed model/revision, input/output tokens, context, seed and comparable decoding settings; cold/warm runs, coding tasks and actual tests, FIM correctness, context retrieval, multi-agent throughput and foreground latency, OOM/cancel/restart, disk full/corruption, mismatched cache, cross-wallet isolation, power-loss recovery, unsupported capability and rollback. Measure memory, disk traffic, wall-clock and quality versus last-known-good; activate only verified beneficial profiles for the actual workload. CI/fixtures do not prove physical GPU/SSD performance. No changes counted as migration completion just because documented or compiled. Verify Windows/Linux/macOS capability differences; unsupported options remain visible with explanations.

## Upstream reference starting points (verify exact pinned versions and licenses before adoption)

- https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md
- https://github.com/ggml-org/llama.cpp/blob/master/docs/speculative.md
- https://github.com/ggml-org/llama.cpp/blob/master/docs/moe-cache.md
- https://github.com/ikawrakow/ik_llama.cpp/blob/main/docs/parameters.md
- https://github.com/kvcache-ai/ktransformers
- https://docs.lmcache.ai/kv_cache/storage_backends/local_storage.html
- https://github.com/microsoft/DiskANN
- https://github.com/microsoft/Slate-ANN
- https://github.com/microsoft/DirectStorage
- https://learn.microsoft.com/en-us/windows/win32/api/memoryapi/nf-memoryapi-prefetchvirtualmemory
- https://developer.nvidia.com/gpudirect-storage
- https://docs.nvidia.com/gpudirect-storage/design-guide/application-suitability.html
- https://github.com/ggml-org/llama.cpp/discussions/27149 (research proposal; not evidence of shipped feature)

Guardian must verify source/release provenance, license and redistribution obligations, hashes/signatures, dependency advisories, sandboxed builds and last-known-good rollback. Public reference knowledge may be added to the curated pack only after review. No paid dependency required for the baseline; optional technologies must not create hidden costs or mandatory online services.
