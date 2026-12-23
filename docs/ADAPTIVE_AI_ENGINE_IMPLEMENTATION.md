# Adaptive AI Engine — implementation evidence

All previous implementation slices, tests, measured limitations and pending acceptance are preserved here. The requirements, technology catalog and latest owner contracts remain in [ADAPTIVE_AI_ENGINE.md](ADAPTIVE_AI_ENGINE.md); this evidence is still binding where relevant, not current readiness.

Source: [exact pre-compaction version](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/c23b29ef4faf944ed5574b646378d04240ac5de7/docs/ADAPTIVE_AI_ENGINE.md). The section bodies below are retained verbatim; only navigation anchors were inserted. Read the applicable section, not the entire archive.

<a id="blackchpok-section-001"></a>

## First Rust implementation slice — 2026-12-20

AAI-02/10/12/20/21: extend existing shared `context_policy` and `native_local_model`, not a parallel engine. Native CPU ISA/available-thread probe on connection (AVX2, AVX512F, ARM64 NEON; unsupported/unknown accelerator and memory information remains unprobed). KV payload sizing for uniform attention geometry and F16/Q8_0/Q4_0 K/V, slots and remaining byte budget after all reserves, checked arithmetic and invalid shape rejection. This is not actual allocation or proof of backend support; alignment/overhead, MLA, heterogeneous layers, recurrent caches require separate measurements. A local operator can inspect these with `--adaptive-hardware` and `--adaptive-kv-plan` in the native migration executable. The native migration pipeline automatically reports detected CPU/context and measured successful completion request time and token counts; output tokens/second includes prefill and transport, not decode-only or TTFT. No prompt contents, keys, network discovery, dependency installation, model reload, cache persistence or automatic quantization. Existing local loopback trust and exact-token generation remain unchanged. Tests added; exact-revision CI and physical acceptance pending. Next: trusted native backend/GPU/RAM/storage probes, metadata/actual allocation measurements, supported settings validation and measured profile activation. Do not count this as migration credit.

<a id="blackchpok-section-002"></a>

## Second Rust implementation slice — 2026-12-20

AAI-05/13/20/21: new shared `native_resources.rs` is a narrowly scoped OS ABI boundary (needed because existing native client and context policy forbid unsafe; no equivalent shared Rust platform reader was found). Windows uses documented GlobalMemoryStatusEx and fixed-drive GetDiskFreeSpaceExW; Linux uses bounded /proc/meminfo with MemAvailable; macOS reports physical/unified total via read-only sysctl, available RAM unknown. No new dependency, process execution, network query or arbitrary path. Host RAM is not a process quota; no swap included. Storage capacity is not SSD identification or speed. Shared/discrete weight budget arithmetic accepts verified remaining bytes after KV/scratch/reserves, counts unified memory once and returns unknown when evidence is insufficient; byte feasibility is not actual tensor placement. Native CLI: `--adaptive-hardware`, `--adaptive-storage C` (Windows fixed drive only), `--adaptive-placement <weight bytes> discrete <cpu remaining bytes|unknown> <gpu remaining bytes|unknown>` or `unified <shared remaining bytes|unknown>`. Supervisor reports host RAM on local model connection. Tests cover malformed observations, overflow, unknown and unified budgets. Source: [Microsoft MEMORYSTATUSEX](https://learn.microsoft.com/en-us/windows/win32/api/sysinfoapi/ns-sysinfoapi-memorystatusex). Exact CI and physical acceptance pending; no measured speedup or migration credit. GPU capability and actual tensor placement, full cross-platform disk availability, hardware quotas, GGUF geometry and backend validation remain pending.

<a id="blackchpok-section-003"></a>

### Native inference phase telemetry

AAI-07/21: optional llama-server timings are read from the same successful local completion, independently of total request elapsed time. Validated prefill and decode milliseconds, processed/cached prompt tokens and derived decode tokens/second are reported to the migration log when available. Inconsistent counters, zero decode duration, non-finite values and missing timing fields are ignored without failing an otherwise valid completion; no fake zeros or caching activation. This is backend-reported data, not a physical benchmark or independent measurement of speedup. Source: [llama.cpp server API](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md). Added fixture tests; CI pending.

<a id="blackchpok-section-004"></a>

### Concurrent queue regression repair

Exact CI for `1303af1`: Windows/macOS Rust Point Edit passed; Linux failed one of 102 native tests in queue reopening with WouldBlock ([run 50630412004](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/50630412004)). The suspected cause is an inherited open-file-description descriptor during concurrent subprocess creation. Native writer leases now explicitly unlock Unix flock before close; Windows share-mode semantics and permanent marker remain unchanged. Added a duplicated-descriptor regression test verifying exclusivity during ownership and immediate reopen after release. No security gate bypass. Exact candidate CI pending; the original failure is not marked resolved until verification.

<a id="blackchpok-section-005"></a>

### Native GPU inventory (third slice)

AAI-05/20: read-only Windows DXGI 1.1 hardware adapter enumeration (dedicated video capacity, not free/process budget; remote/software adapters excluded); Linux PCI display devices from sysfs, with AMD amdgpu optional total and used VRAM counters, validated subtraction. macOS GPU inventory remains unknown. Report these observations in the existing hardware diagnostic and local supervisor startup; no driver changes, GPU allocation, execution of external utilities or new dependencies. Enumeration does not establish CUDA/ROCm/Vulkan/Metal support or available NVIDIA VRAM. No device IDs published externally. Sources: [Microsoft DXGI EnumAdapters1](https://learn.microsoft.com/en-us/windows/win32/api/dxgi/nf-dxgi-idxgifactory1-enumadapters1), [Linux amdgpu VRAM sysfs](https://www.kernel.org/doc/html/latest/gpu/amdgpu/driver-misc.html). CI and physical GPU validation pending.

<a id="blackchpok-section-006"></a>

### Native GGUF inspection and model-aware KV estimate

AAI-02/03/04/12/13: shared bounded Rust metadata reader for little-endian GGUF v2/v3. Inspect explicitly selected trusted local regular files without loading weights, retaining tokenizer arrays, using mmap, making network requests or executing models. Extract architecture, file type, layers, context, attention geometry, expert counts and split count. Reject malformed/truncated metadata, duplicate keys and oversized counts; full tensor directory/extents validation, content authenticity, hostile path replacement defense and full legacy Python reader parity remain pending. For dense uniform llama/qwen2 with explicit KV heads and sufficient scalar geometry, produce F16/Q8/Q4 payload estimates via existing context_policy. Complex geometry is not automatically admitted. CLI: `--adaptive-model <trusted local GGUF> [slots context remaining-KV-bytes key-format value-format]`. Tests use synthetic metadata with GQA, tokenizer array, truncation, duplicate keys and nonuniform markers. No actual quantization, placement or runtime activation; file size is not measured tensor residency. Source: [GGUF specification](https://github.com/ggml-org/ggml/blob/master/docs/gguf.md). CI and real model acceptance pending.

<a id="blackchpok-section-007"></a>

### Actual local prompt-cache experiment and advertised runtime capabilities

AAI-06/07/08/21: the previous GGUF slice `7b92cb6` passed all three CI workflows. The existing native llama-server client now reads advertised slot count, context, speculative flag and idle state from /props, retaining unknown values. `--adaptive-runtime <loopback port> <exact model id>` reads these without generating. `--adaptive-cache-probe <loopback port> <exact model id> --dedicated-synthetic-server` performs three real /completion requests using identical fixed public synthetic token IDs, cache_prompt=false then twice true, pinned to slot 0, greedy sampling, and compares returned token IDs, processed/cached counters, prefill/decode and wall times. Only on an operator-confirmed exclusive, synthetic-only, non-persisting local server; single-slot/idle advertised checks before/after each sample do not prove exclusive ownership. No private prompts, disk-cache operations, profile activation, model downloads, new dependencies or Python changes. Ordinary agent/migration still explicitly disable cache_prompt. Reuse evidence requires zero baseline cached tokens, consistent counts and identical output token IDs; faster prefill must occur in both warm samples, not a general quality or speed guarantee. Missing timings or unsupported server fields do not establish success. Synthetic fixture tests validate protocol and decision logic; live hardware experiment still pending. Upstream [llama-server API](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md) notes potential non-bit-identical logits when caching changes processing batches. Existing Guardian, privacy, benchmark and rollback requirements remain.

<a id="blackchpok-section-008"></a>

### GGUF tensor directory extent verification

AAI-03/05/13: extend the existing native metadata reader with optional `--adaptive-layout <trusted local GGUF>` and `inspect_layout`. Validate unique names, 1–4 positive dimensions, signed element-count range, supported GGML block/row geometry, declared power-of-two alignment, bounded directory sizes, checked offsets, nonoverlapping extents and file bounds. Report summed tensor payload bytes, span including gaps and actual storage-type histogram (includes IQ2/IQ3, K-quants and F16/Q8/Q4 where supported). This enables more accurate weight budget inputs, not actual loading, dequantization, authentication, multi-shard admission, residency or complete Python parity. Unknown/new tensor types fail closed. No tensor payload reads, no mmap or writes. Existing trusted-local-file precondition and best-effort length/mtime fence remain. Uses the existing Python reader's conservative type table subset and [upstream GGUF](https://github.com/ggml-org/ggml/blob/master/docs/gguf.md), [GGML block layouts](https://github.com/ggml-org/llama.cpp/blob/master/ggml/src/ggml-common.h). Tests cover quantized extents, overlap, invalid block width, unsupported types, truncation, alignment and duplicates. CI/physical model acceptance pending.

<a id="blackchpok-section-009"></a>

### Version-sensitive native backend profile candidates

AAI-01/02/05/06/08/13/16/20: shared Rust profile builder consumes validated GGUF tensor extents, uniform dense attention geometry, explicitly reserved KV bytes and captured local llama-server help. It emits only fixed typed argument tokens, never executes help text or starts a server. Explicit F16/Q8/Q4 K/V, single local slot, context bounds, Flash Attention, modern load-mode mmap or older mmap flag, optional lazy mmap, CPU-only or device-fit margin, and ngram-simple candidates require advertised flags/values; missing or unsupported capabilities fail closed. Quantized V requires explicit FA candidate; model-specific GPU kernel compatibility is still unverified. MoE, split files and nonuniform attention excluded pending geometry/placement evidence. `--adaptive-profile` CLI prints review-only arguments, KV payload estimate and weight payload bytes; no private data, downloads, driver changes, model load, persistent cache or automatic activation. Source: [llama-server flags](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md). Help declarations are hints, not Guardian provenance or runtime support; real startup, model compatibility, memory reserve, quality, timing and rollback tests must precede activation. Added modern/legacy/unsupported/overflow-budget tests. CI pending.

<a id="blackchpok-section-010"></a>

### Reduce native model-inspection I/O

AAI-13/16: the trusted regular-file GGUF inspection path now uses bounded buffered seeking for large unused metadata payloads (tokenizer arrays and other skipped values) instead of reading/copying those bytes through userspace. Actual opened file size, metadata limits and existing length/mtime fence still apply. Generic stream readers retain read_exact validation. A counted synthetic 1 MiB array fixture checks identical metadata and under 4 KiB explicit reads, plus truncation rejection. This reduces logical bytes read by the parser, not a measured SSD throughput or inference speedup; no tensor mapping or weight residency change. Also refine backend help parsing for bullet-list choices and explicitly emit off/none in supported Flash Attention/speculation baseline profiles. CI pending.

<a id="blackchpok-section-011"></a>

### Measured comparison of dedicated backend profiles

AAI-21: the native local client can now run a fixed public synthetic workload against two explicitly authorized, already running, dedicated loopback servers with the same advertised model ID. One unmeasured warmup and three cache-disabled measurements per endpoint, sequentially. Compare exact prompt token IDs, returned greedy token sequences, generated counts, context and zero-cache backend counters; reject incomparable measurements. Recommend the candidate only if median request latency improves by at least 5% and the slowest candidate sample beats the fastest baseline sample. Otherwise preserve baseline or return inconclusive. This conservative threshold is a decision criterion, not a claimed measured speedup. CLI `--adaptive-compare <baseline port> <candidate port> <exact model id> --dedicated-synthetic-servers`. Same advertised model ID is not a cryptographic proof of identical weights; both servers require independent owner-confirmed exclusivity, exact model provenance and resource budgets. This comparison does not start servers, switch production profiles, persist private cache, prove general quality, measure GPU residency or authorize automatic activation. Added unit tests for noise, mismatched tokens/context, invalid timing and cache contamination. Exact CI and physical benchmarking pending.

<a id="blackchpok-section-012"></a>

### Automatic candidate enumeration within explicit profile policy

AAI-02/05/06/13/21: `--adaptive-profile-catalog` accepts the same model/help/context/KV budget/feature arguments as `--adaptive-profile`. Enumerate the permitted F16/Q8/Q4, default/mmap/lazy-mmap, Flash Attention and N-gram options via the existing typed candidate validator. Keep the exact requested context, budget and placement (CPU-only and fit reserve cannot be silently bypassed). Disabled optional features are not enabled; no unsupported quantized-V or MoE candidate admitted. Report each candidate or explicit refusal and counts, allowing an automated consumer to schedule only eligible comparisons. This is a finite set of available option combinations, not an artificial limit on cloud models or migration tasks. No process launch, startup order, actual memory admission, production activation or performance claim. Tests cover explicit opt-ins, budget refusals and preserving CPU-only/reserve policy. CI pending.

<a id="blackchpok-section-013"></a>

### Native IDE sequential synthetic benchmark launcher

Reuse the existing installed-runtime loopback child launcher and worker in the Rust local model panel. Explicit Compare local profiles action when its local worker and migration panel are idle and the user supplies a remaining KV budget. Capture bounded installed llama-server --help, construct typed F16/Flash-off and Q8/Flash-on candidates at the same 4096-token context via shared profile validator, retain existing GPU-layer policy and no host prompt cache persistence. Run public synthetic measurements sequentially, stop and reap each owned child before launching another, compare exact work and show measured median latency and recommendation. Cancellation stops owned child; no automatic production activation, download, driver modification or external network request. Requires compatible installed runtime and trusted model, other model workloads stopped and sufficient reserves. Existing launcher provenance, process isolation, model identity (best-effort length/mtime and layout, not cryptographic), resource admission, full automatic rollback and actual-device testing remain limitations; benchmark is not a general quality proof. Native CI pending.

<a id="blackchpok-section-014"></a>

### Incremental native UI: hardware snapshot and test progress

AAI-20/21/22: the existing local-model panel obtains CPU ISA/thread, host RAM and GPU observations on its existing workspace worker when refreshed. A collapsed bilingual hardware section displays known versus unknown values without treating the snapshot as an allocation budget. The existing benchmark accepts the selected context and KV budget for one slot, displays inspection/baseline/candidate phase and elapsed time, preserves draft/history state, and refuses simultaneous starts from the existing migration panel while benchmarking. Ordinary local chat keeps its existing launch settings and streaming/multi-turn behavior; display the advertised context and end-to-end generated-token rate using existing controls. The benchmark still compares only F16 versus Q8 + Flash; no automatic activation or claim of actual GPU memory admission. Added event-state and unknown-value tests; physical device tests and exact CI pending. No panel rearrangement, new dependency or Python changes.

<a id="blackchpok-section-015"></a>

### Extended native profile comparison — owner-approved additive UI

The existing model panel retains its ordinary F16 versus Q8+Flash test and adds an opt-in extended experimental checkbox. Reuse the shared catalog to enumerate supported budget-compatible F16/Q8/Q4, mmap/lazy and N-gram combinations; deduplicate identical argv, report rejected counts, retain context/placement and one-slot policy. Run sequentially on owned local children, show candidate index/total and retest F16 after the candidates. Only candidates beating both baselines under the existing equal-work rule are eligible for recommendation; choose the lowest median among eligible results. On any runtime/lifecycle/identity failure abort rather than blindly relaunch. Display results and baseline repeat in the existing EN/UA panel; no redesign, persistent profile, automatic production activation or quality guarantee. Tests cover double-baseline decision and winner selection; CI and physical benchmark pending. Owner supplied a successful Windows release build log for preceding revision 01c738c (6.81 s; four existing warnings); this does not establish the new revision's acceptance.

<a id="blackchpok-section-016"></a>

### Restart confirmation and small Rust correctness checks

AAI-21: reuse the native loopback client and owned sequential benchmark workers. In addition to repeatable equal-work timings, each baseline and candidate must answer three fixed public Rust reasoning prompts exactly (sum, remainder operator and arithmetic state). Requests use cache disabled, greedy sampling and verified single-slot idle checks; no private source or execution of model-generated code. Display baseline and candidate smoke scores in the existing bilingual model panel. A timing winner must also pass the small correctness checks and reproduce its win after a fresh model-server startup; otherwise downgrade its decision and check the next eligible candidate. This is a small synthetic regression screen, not full coding quality, actual GPU memory admission, Guardian provenance, production activation or automatic rollback of live chat. On any lifecycle/protocol/identity failure abort the benchmark and retain existing launch configuration. No persistent settings or visual redesign. Exact CI and physical benchmarks pending.

