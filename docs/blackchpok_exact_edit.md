# BlackChpok Exact Edit — default localized editing and incremental authoring

Owner requirement, 2026-12-24. Binding design and executed numerical/byte rehearsal. No new editor implementation, real model inference or release acceptance in this slice. Preserve Chain-first priority. BlackChpok Exact Edit continues the historical first-party concept, not a new invention or trademark claim.

## Default behavior

Automatically prefer the smallest semantically complete change to an existing file. Locate symbols and callers with host-side bounded search/indexing, read exact required excerpts plus relevant contracts, imports, callers, tests and invariants, then generate only affected replacements or additions. Do not require user tuning, force a one-line patch or blindly omit relevant context. Expand retrieval for cross-file dependencies, macros, configuration, security and broad refactors. Full replacement is an exception when justified by scope, correctness or lower cost; never remove accepted features/tests to fit a context window. A small file or an extensive refactor may be cheaper to read/write whole. Measure exact serialized tokens before generation and use the shared Context/Engine admission policy.

For new large files, plan coherent functional blocks and their interfaces before generation. Generate each block once where possible, stage it, validate symbol/dependency consistency and assemble deterministically. Do not regenerate the entire accepted prefix on every step. Include shared contracts, imports, relevant preceding definitions, exact insertion anchors and needed callers. Stage incomplete files privately; don't present temporary scaffolding, stubs or uncompilable intermediate content as completed product. Validate the complete new file and affected project; publish only a complete authorized candidate. A small new file may be written in one pass if it safely fits. Chunking is not compression of necessary new source and can cost more total tokens than one-shot generation.

## Safe execution contract

The model proposes typed edits; the host computes offsets and hashes from guarded actual source. Use exact unique preimages, or host-selected symbol/span IDs tied to the observed file revision. Explicitly distinguish insertion, replacement, deletion and new-file creation. Ambiguous or absent anchor, invalid UTF-8/CRLF boundaries, overlapping edits, unauthorized path, changed preimage, stale plan revision, conflicting resource claim and unknown state fail closed; refresh only necessary evidence and replan. No fuzzy patch silently applied to a different file location. Verify revision, authority, file identity/preimage and operation ID at the actual serialized commit boundary. Preserve unrelated bytes, BOM, newline style and existing user/uncommitted changes. No implicit replace-all, overwriting existing files during create, deletion or unrelated formatting. Keep tool output typed, bounded and source-backed; full artifacts available by scoped reference. Test candidate and affected dependency graph, recheck actual diff, preserve receipts and reconcile uncertain effects. Use safe staging/durable publication and recovery; no claim of filesystem-wide atomicity or hostile same-user confinement without separate tests. Token savings do not imply proportional SSD savings: crash-safe replacement may physically rewrite the full file. Skip unchanged writes, no periodic settings/telemetry writes. Never equate compiler success with complete semantic correctness.

## Historical reference

Pinned STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8. Inspected rust/point_edit.rs (canonical module adapter), first 155 lines rust/blackchpok_exact_edit.rs (bounded UTF-8, BOM, mixed newline/line spans, append suffix), first 110 lines blackchpok_ide/point_edit.py (host-computed offsets, exact matching), rust/blackchpok_verification.rs (scoped host policy, guarded previews), rust/blackchpok_verification_compiler.rs (typed diagnostic coordinates and bounded candidate suggestions), rust/blackchpok_agent.rs (typed model proposals and exact prompt measurement), tests/test_point_edit.py (preservation of 1999 unaffected lines, Unicode, mixed endings, ambiguity and invalid ranges). Reuse suitable verified first-party Rust after full relevant source/test audit; don't duplicate historical algorithms or inherit legacy runtime. No historical tests executed in this slice.

## Executed synthetic context comparison

Python isolated arithmetic simulation, not product code or actual tokenization. Fixed common prompt B=1800 tokens, extra guard=512; F=old file tokens, E=replacement tokens (same length as removed content in this model), R=all relevant excerpt tokens including dependencies. Full rewrite input=B+F, output=F+80. Local edit input=B+R+80, output=E+100 (illustrative metadata). Sum input+output excludes guard; fit checks sum+512 against 8192/16384. Identical base costs, no retries, no prefix caching, no quality equivalence claim. The naive whole-file method is a comparison baseline, not a claim about every other agent.

| Case | F | E | R | Full total | Point total | Reduction | Full fits 8K/16K | Point fits 8K/16K |
|---|---:|---:|---:|---:|---:|---:|---|---|
|tiny|200|20|120|2280|2120|7.02%|yes/yes|yes/yes|
|small|1200|40|240|4280|2260|47.20%|yes/yes|yes/yes|
|medium|4000|80|480|9880|2540|74.29%|no/yes|yes/yes|
|large|12000|120|700|25880|2800|89.18%|no/no|yes/yes|
|very large|24000|250|1200|49880|3430|93.12%|no/no|yes/yes|
|distributed edits|12000|180|2400|25880|4560|82.38%|no/no|yes/yes|
|broad rewrite|4000|3000|3800|9880|8780|11.13%|no/yes|no/yes|

Historical Coder decode 27.33 t/s from earlier owner-PC evidence, not new measured speed. For 12k case full output 12080 vs point output 220: decode-only 442.01 vs 8.05 seconds, 54.9x output ratio. Full variant cannot run as one call in 8K/16K and timing is a counterfactual, not real task speedup. Excludes prefill, model load, tools, search, retries, test/compile and quality. Repeated full reads with KV reuse may lower prefill time; actual token budget still must fit. Broad edit saves less; dynamically expand retrieval or select justified larger rewrite. No fixed percentage promised.

## Executed incremental creation comparison

Synthetic 6000 new source tokens in six 1000-token functional blocks. Each call common prompt/contracts=2300. Naive growing-prefix rewrite at i=0..5 reads 2300+1000*i and emits 1000*(i+1)+80. Incremental variant reads 2300 plus 250 relevant previous tokens after first and emits 1100 each. Actual dependencies may require more than 250. Reserve guard=512 each call.

| Metric | Repeated growing rewrite | Incremental blocks | One-shot new file |
|---|---:|---:|---:|
|Total input|28800|15050|2300|
|Total output|21480|6600|6080|
|Total tokens|50280|21650|8380|
|Peak per call incl guard|13892|4162|8892|
|Fits 8192 each call|no|yes|no|
|Fits 16384 each call|yes|yes|yes|
|Decode-only at 27.33 t/s|785.95 s|241.49 s|222.47 s|

56.94% total token reduction vs repeated rewriting, 69.27% output reduction, and peak-window reduction 70.04%. Compared with one-shot creation, incremental uses more total tokens (21650 vs 8380), but enables the constrained context. Do not claim 6000 new tokens can be produced with fewer than 6000 actual source tokens absent deterministic reuse/generation. No quality comparison or actual new source generation performed.

## Executed byte-preservation rehearsal

Python scratch predicate, 1000 iterations, random.Random(20261224). Generate 200 unique UTF-8 lines with indexed identifier, random four-digit value and Ukrainian text, independently choose LF/CRLF terminators, prepend UTF-8 BOM. Pick random line, replace exact ' = ' by ' := '. Compute SHA-256 preimage, require exact revision and exactly one occurrence of nonempty anchor, then return base[:offset]+replacement+base[offset+len(anchor):]. Compare against independently calculated offset from line lengths and assert unaffected prefix/suffix byte identity. Per iteration additionally append concurrent marker (old hash must fail), append duplicate anchor with fresh hash (ambiguity must fail), try absent anchor (must fail), and assemble six distinct synthetic function chunks in order, compare joined bytes. Results: 1000 valid replacements; 1000 unchanged-byte checks; 1000 stale, 1000 ambiguous, 1000 absent-anchor refusals; 1000 ordered creation checks. These are toy in-memory sequential assertions, not production Exact Edit tests, concurrent fencing, filesystem crash recovery, real compilation or proof of security. No local Rust compiler/cargo or model tokenizer present in analysis container; no runtime tests performed.

## Acceptance

Implement shared first-party Exact Edit and scoped retrieval after historical review and Chain-first priorities. Test actual Qwen tokenizer and model on representative local Rust files, compare full rewrite, exact patch, symbol/FIM where supported, and incremental creation with identical acceptance tests. Report prompt/output totals, peak context, retrieval expansion, retries, time including tools, diff correctness, regression rates, and actual memory. Require Unicode/BOM/CRLF preservation, unique anchors, protected paths, no overlapping writes, stale preimages/revision commit race, create-no-overwrite, crash recovery, cross-file invariants, and complete project validation. No dependency, actual model load, runtime change or production activation in this slice.

## S52 native editor implementation (CI pending)

Existing IDE uses explicit workspace/file reading and exact unique-fragment preview through the inherited Guardian observation and Exact Edit algorithms. File contents and preview are RAM-only, limited to 64 KiB in UI, with one background worker and no save, auto-apply, model invocation or network transfer. Guardian reopens the same scoped workspace and compares exact prior bytes; the historical 7489-case oracle is generated at the pinned STABLE SHA in the existing IDE CI. This is not full agent mutation, durable backup/rollback, compile/test verification or hostile filesystem confinement. Preserve those prior acceptance requirements.

## S54 host-reviewed mutation core (CI pending)

Existing Guardian gains immutable before/after backup, durable scoped claim, staged publication, exact read-back and separately authorized rollback from historical STABLE source. Default IDE preview remains read-only; no actual user file is edited by this development stage. Receipt is local bookkeeping, not cryptographic authentication; hostile filesystem confinement, SHA-256 receipt evidence, OS permission/ACL parity, actual compiler verification and physical acceptance remain open.

## S57 SHA-256 evidence (CI pending)

The full exact backup record (including scope, ticket, operation/binding, before and after bytes) is hashed by the existing OS SHA-256 provider. Durable queue intent records all 32 bytes before mutation; observation/rollback checks them independently of legacy record checksum. Old records without a digest remain readable as queue records but cannot authorize rollback. No real user data migrated; private profile tampering and physical OS acceptance remain separate gates.

## S58 compiled metadata evidence (CI pending)

Optional successful exact candidate metadata receipt is embedded in V2 edit evidence, covered by the existing durable SHA-256 operation claim. V1 evidence remains readable. Receipt is standalone metadata evidence, not a build or proof of compiler trust; compiler-required agent lane rejects unverified Rust publication. No production user mutation or data migration performed.

## S61 compiler evidence recheck (CI pending)

Revalidation invalidates the earlier in-memory compiler receipt before checking again; an unavailable or mismatched backend cannot retain stale approval. Case-insensitive Rust extensions are subject to the same gate. No change to durable evidence formats or existing rollback rules.
