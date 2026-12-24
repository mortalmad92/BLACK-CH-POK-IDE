# BlackChpok AI Agent — owner-PC numerical and scenario simulation

2026-12-24. Research only. No local PC access, actual inference, Rust compilation, physical crash test or new runtime implementation. Hardware reported by owner: Ryzen 5 3600 (6c/12t), RTX 3060 12 GiB, 64 GiB system RAM, Windows 11. Prior reported existing-runtime decode rates: Qwen2.5-Coder-14B-Instruct Q4_K_M 27.33 tokens/s and Qwen2.5-14B-Instruct Q4_K_M 25.98 tokens/s. These are historical inputs, not new measurements or first-party engine guarantees.

## Capacity calculation

Official Coder model sources: https://huggingface.co/Qwen/Qwen2.5-Coder-14B-Instruct-GGUF (8.99 decimal GB Q4_K_M) and https://huggingface.co/Qwen/Qwen2.5-Coder-14B-Instruct/blob/main/config.json (48 layers, hidden 5120, 40 attention heads, 8 KV heads, head dimension 128, 32768 configured positions). Instruct source: https://huggingface.co/Qwen/Qwen2.5-14B-Instruct-GGUF. Exact local file/tensor and backend allocation data not inspected. Use 8.99e9/2^30=8.37259 GiB as weight proxy, assumed 0.75 GiB overhead, 1 GiB additional safety reserve, single sequence, full GPU KV. Cache bytes=48*8*128*2*context*bytes_per_element, F16=2, illustrative block Q8_0=34/32 and Q4_0=18/32 including block scales. Actual layout/padding, workspace, staging, supported K/V formats and quality are not established.

| Window | F16 footprint GiB | Q8_0 | Q4_0 |
|---:|---:|---:|---:|
|4096|9.873|9.521|9.334|
|8192|10.623|9.919|9.544|
|16384|12.123|10.716|9.966|
|32768|15.123|12.310|10.810|

Footprint excludes the extra 1 GiB reserve. Tested 36 arithmetic fit cases: three formats, four windows, free VRAM 11.4/10.5/9.5 GiB. With 11.4 free: 4K all, 8K Q8/Q4, 16K Q4 fit. With 10.5 free: only 4K Q4 fits. With 9.5 free: none fit. This sensitivity is not a hardware admission guarantee. Initial candidate 8K Q8 when supported, measured and safe; 16K Q4 only after quality validation. Under pressure avoid unapproved quality changes: wait, compact, safely resize or use verified CPU/RAM offload within resource budget. Two 8.99GB-class weight sets alone require ~16.745 GiB, before buffers. Prefer one resident primary model, optional RAM cache for another, no automatic dual full-GPU allocation; reuse primary across roles and avoid frequent switching. Do not assume system RAM availability from installed capacity.

## Executed synthetic coding workload

24 sequential artificial inference calls, repeating inspect, plan, implement, verify, repair, review. For i=0..23, common input=1800+(79*i mod 601), raw tools/history=6000+(137*i mod 5001), filtered tools/retrieval=400+(67*i mod 501), output=[350,500,1400,250,800,400][i mod 6]. Window=8192, guard=512. Input totals 231791 raw vs 65045 filtered (71.938% reduction); output 14800 in both. 24/24 raw calls do not fit; 0/24 filtered calls exceed budget. Invented token counts, not measured real tokenizer or evidence of equal model quality. Raw timing is hypothetical unbounded-context counterfactual, not achievable on 8K as-is. Assuming serial prefill at 80/250/500 tokens/s and historical Coder decode 27.33 tokens/s, filtered inference-only times 1354.59/801.71/671.62 s (22.58/13.36/11.19 min); raw hypothetical 3438.92/1468.69/1005.11 s. Excludes loading, tool execution, compile/test, retrieval, cancellation, contention, cache reuse and quality. Prior Coder/Instruct decode-only 1024 tokens ~37.47/39.41 s; 4096 ~149.87/157.66 s. Do not assert real speedup, delivery time, or token count savings before benchmarks.

## Executed revision/receipt arithmetic

1000 sequential artificial revision changes, each with one stale result, one current result with invalid preimage, one valid current commit and one repeated operation ID. Isolated JavaScript Set and equality checks: 1000 stale rejected, 2000 invalid or repeated rejected, 1000 valid accepted; 100 membership checks after every tenth iteration succeeded. This is a synthetic sequential predicate exercise, not concurrent atomic commit, physical recovery, durable receipts or security proof. Prior 100000-turn arithmetic model is in blackchpok_agent_architecture.md.

## Imagined role rehearsal (not actual model output)

Request: implement the native CHPOK cap and deterministic transfer checks. Agent inspects pinned workspace, retrieves original owner requirement and policy, proposes bounded dependent tasks. Coder gets only necessary contracts and file excerpts; Guardian validates preimage, permissions, tests and operation revision. Owner changes priority to power-loss recovery mid-generation: new revision fences old writes; verified unrelated work preserved, unfinished outputs discarded or reconciled. Long chat compaction retrieves original 777000000 limit by source, not model recollection; no irreversible actions. Under VRAM pressure, admission pauses new work and avoids killing active task or starting second 14B on GPU. Sudden shutdown: on next startup read durable checkpoint, inspect actual workspace and receipts before resuming; cannot promise recovery of uncommitted data. No claim these behaviors are implemented. Test actual user intent, tool output adequacy, retention settings, stale commit races, OS restart and CPU/GPU pressure with real models before release.

## Decisions

Prefer one primary resident Coder model across planning, implementation and review; optional second model in RAM only if safe and useful, user choice remains authoritative. Keep tools and verified state outside inference context. Give OS/UI and independent Chain/Light Node adequate resources; avoid fixed universal VRAM/CPU thresholds until measured. Physical gates: exact model size and allocated memory, tokenizer, reference logits/quality, prefill/decode rates, long context recall, actual compiler/test CPU contention, pressure recovery and 180 Hz UI responsiveness. No new dependencies, automatic downloads, model launch, ledger activation, or site change. Blockchain-first development order remains unchanged.
