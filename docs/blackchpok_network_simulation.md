# BlackChpok Chain — post-quantum network scale research

2026-12-24. Status: EXECUTED_NUMERICAL_MODEL, not a running chain, consensus proof, PQ cryptographic benchmark, or production acceptance.

Owner-approved maximum native issuance: **777,000,000 CHPOK**. No initial supply, emission schedule, fee schedule, decimals, validator rewards, distribution, genesis activation, or burn/remint rules approved here.

## Reference basis

Historical source reading is recorded in [blackchpok_reference.md](blackchpok_reference.md) at STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8: deterministic replay, conservation, conflicting nonce tests, fail-closed authority, scoped RAM relay admission and durability. These are lessons, not migrated legacy economics or protocols. No new production implementation in this research slice.

Official standards/reference:
- https://csrc.nist.gov/pubs/fips/204/final (ML-DSA)
- https://csrc.nist.gov/pubs/fips/203/final (ML-KEM)
- https://www.intel.com/content/www/us/en/security/security-practices/blogs/real-world-challenge-of-post-quantum-cryptography.html (standard parameter size table)
- https://github.com/cometbft/cometbft/blob/main/docs/introduction/README.md (BFT quorum, two voting phases, locking and determinism as design reference, not a dependency)

Candidate ML-DSA-65 signature 3309 bytes, public key 1952 bytes; ML-KEM-768 key establishment. Evaluate audited/system providers, authenticated transport, versioned crypto suite, no silent downgrade. Signature aggregation is not assumed.

## Executed model

35 scenario invocations (including repeated baseline comparisons), each 20 independent successive PRNG-stream trials of 1800 two-second slots; 1,260,000 slots total. Executed in an isolated JavaScript numerical tool, not in the Rust product. No external calls, live accounts or real keys. A reproducible Rust counterpart can be implemented as a separate offline research harness and independently compared before acceptance.

Inputs: equal validator weights, n=1/4/7/16/31, quorum floor(2n/3)+1, 2 MiB cap inclusive of 512-byte header and quorum certificate, tx=3509 bytes (3309 signature + assumed 200 other bytes, known public key), vote=3405 bytes (3309 signature + assumed 96 bytes), 100 Mbps shared egress per validator, 2 s slot, 2% independent per-slot per-node unavailability baseline; each slot draws an assumed one-way latency 40–100 ms. Verification cost assumed 0.2 ms per signature, four parallel transaction verification workers; no measured cryptographic timing. Random arrivals are rounded rate*2*(0.8+0.4*u); constant-rate jitter, not a measured workload. Fixed proposer index 0 per slot is statistically equivalent to a rotated proposer only under independent identically distributed outages; no persistent leader fault or view change modeled.

Exact algorithm: reset unsigned 32-bit seed 0x4348504b per scenario; u=next/2^32, next=(1664525*seed+1013904223) mod 2^32. Keep seed across 20 trials, reset queue per trial. Draw u for arrivals, then n availability draws, then latency draw per slot (including failed slots). If proposer is offline or fewer than quorum online, keep queued arrivals and skip slot. Direct topology: depth=1, copies=n-1; tree topology: depth=ceil(log_3((2*n+1)/3)), copies=min(3,n-1); both zero at n=1. Fixed time in seconds = .03 + depth*delay + (n==1 ? 0 : 2*(delay+(n-1)*3405/12500000+(n-1)*.0002)). Per-transaction time = depth*copies*3509/12500000 + .0002/4. Batch capacity = max(0,min(floor((2097152-512-quorum*3405)/3509), floor((2-fixed)/perTx))). Commit min(queue,capacity) in model, remove from queue. P95 is nearest lower index floor(.95*(successful_samples-1)) of modeled successful slot service times fixed+batch*perTx. It excludes queueing, missed rounds, actual finality and cryptographic execution. TPS=total committed / 72000 seconds; backlog=mean end-of-trial queue; missed%=missed slots/36000.

Limitations: assumes alternate dissemination paths and successful delivery to all available validators; no correlated network failures, actual peer graph, adversarial equivocation, packet loss, retries, state execution, disk latency, full public-key registration, handshake load, separate light-client traffic, or real signatures. Unbounded model queue illustrates overload; production needs bounded admission/backpressure. Two voting phases alone do not prove safety.

## Results: tree dissemination

| Validators | Quorum | Input TPS | Modeled TPS | Mean final backlog | Successful-slot service p95 ms | Missed slots % |
|---:|---:|---:|---:|---:|---:|---:|
|1|1|250|249.9|91|60|1.95|
|4|3|250|250.0|71|824|2.16|
|7|5|250|249.8|94|1405|2.08|
|16|11|250|249.8|53|1990|1.99|
|31|21|250|249.9|62|1993|2.16|
|7|5|10|10.0|0|459|2.08|
|7|5|100|99.9|0|806|2.08|
|7|5|500|289.8|755122|1450|2.08|
|7|5|1000|289.8|2553681|1450|2.08|
|31|21|500|281.6|785303|1999|2.16|
|31|21|1000|281.6|2584358|1999|2.16|

All 25 baseline combinations n=1/4/7/16/31, offered rates=10/100/250/500/1000 were executed. At 500 and 1000 TPS every baseline saturates; modeled capacity cannot justify a 1000 TPS claim.

| Validators | Input TPS | Direct TPS | Tree TPS |
|---:|---:|---:|---:|
|7|250|249.8|249.8|
|16|250|200.5|249.8|
|31|250|99.8|249.9|

Tree dissemination helps root egress at larger n but requires redundant paths and authenticated bounded peer admission. At 31 validators, 250 TPS leaves very little modeled service-time margin; start with lower load and measure.

## Availability sensitivity: 7 validators, 100 offered TPS

| Per-slot independent offline probability | Missed slots % | Modeled TPS | Successful-slot service p95 ms |
|---:|---:|---:|---:|
|2%|2.08|99.9|806|
|10%|11.63|99.9|1050|
|20%|28.40|99.9|1321|
|35%|57.90|99.8|1440|

Queue can catch up when nodes recover, so average throughput masks outages. Persistent loss of 3 of 7 leaves 4 votes < 5: no quorum, halt finalization; a 4/3 partition must not finalize on either side. These are analytical quorum checks, not executed Byzantine consensus tests. Never reduce quorum to preserve uptime. Four independent equal-weight validators tolerate one Byzantine or unavailable participant under the appropriate protocol assumptions; seven tolerate two. A one-validator bootstrap is centralized.

## BlackChpok Light Node and storage capacity

At 7 validators, 5 signatures at 3405 bytes plus 512-byte header = 17,537 bytes per finalized block in the model. At one block per 2 s, each continuously subscribed client receives 70.148 kbps / 0.758 GB/day before proofs and transport overhead. Direct fanout:

| Subscribed clients | Aggregate egress Mbps |
|---:|---:|
|1|0.070148|
|100|7.0148|
|1000|70.148|
|10000|701.48|
|100000|7014.8|

Use verified checkpoints, bounded on-demand proofs, shared cache/relay fanout and independently validated header/validator-set transitions; do not make BlackChpok Web Node or website a consensus authority. Checkpoint compression or skipping requires a defined security model and must not trust a cached unverified root. Do not distribute full blocks to every BlackChpok Light Node.

Raw transaction archive at sustained rates (decimal GB/TB; excludes headers, certificates, new public keys, indexes, replication and storage overhead):
| TPS | GB/day | TB/year |
|---:|---:|---:|
|10|3.031776|1.10659824|
|100|30.31776|11.0659824|
|250|75.7944|27.664956|
|500|151.5888|55.329912|
|1000|303.1776|110.659824|

Prioritize authenticated compact state, separate archive and pruning node roles, durable WAL/group commit with consensus-safe persistence, validated snapshots, transaction deduplication and bounded mempool. Pruning must retain required evidence/data availability; do not delete old ledger data. Empty slots and heartbeats should not write unnecessary state, but consensus votes/locks and committed transactions must satisfy durability rules.

## Proposed next gates

1. Canonical integer-denominated multi-asset ledger and hard cap tests: cap-1, cap, cap+1, overflow, genesis plus issuance/rewards, independent child tokens, replay, crash recovery; no actual issuance.
2. Vetted ML-DSA/ML-KEM provider interoperability and known-answer tests, tamper rejection, key registration and rotation, measured signature verification and end-to-end bytes on actual hardware.
3. BFT state machine with round changes, locks, signed network/epoch/height/round binding, authenticated validator transitions and durable anti-double-sign evidence. Independent safety analysis; 4/7-node isolated testnet first.
4. Simulate persistent failures, correlated partitions, byzantine equivocation, malicious traffic and light-client eclipse; measure queue-inclusive transaction finality p50/p95/p99, throughput, WAN egress and disk writes. Validate 1/4/7/16/31 node scaling and 100–100000 simulated light clients with bounded resource use. No production performance promise.

## Subsequent research

See [comparative architecture research v2](blackchpok_architecture_research.md) for 77 additional numerical scenarios, rerun baseline and conditional larger-block/parallel-stage results. This historical v1 document is preserved; neither is a real network benchmark.
