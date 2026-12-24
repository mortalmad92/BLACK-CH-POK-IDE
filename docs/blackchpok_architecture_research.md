# BlackChpok Chain — comparative architecture and scale research v2

Date: 2026-12-24. Status: EXECUTED_NUMERICAL_MODEL / PROPOSED_ARCHITECTURE. No actual consensus, network, cryptographic or Rust benchmark; no production approval. The owner-approved maximum issuance remains 777,000,000 CHPOK. No other economic decision is made here.

## References and decisions

Historical reference gate: [blackchpok_reference.md](blackchpok_reference.md), pinned STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8. Preserve deterministic replay, per-asset conservation, bounded inputs, nonce conflict rejection, scoped authority, RAM-first relay admission and durable commit. Do not migrate historical state.

Public technical references consulted on this date (architectural ideas only; no third-party code copied):

| Project | Source | Decision |
|---|---|---|
| Solana | https://solana.com/uk/news/turbine---solana-s-block-propagation-protocol-solves-the-scalability-trilemma ; https://solana.com/developers/docs/core/transactions/transaction-structure ; https://solana.com/uk/news/02-25-23-solana-mainnet-beta-outage-report | Chunked redundant propagation and explicit account access sets; bounded repair and deduplication mandatory. Do not import Ed25519 or assume legacy packet sizes fit PQ signatures. |
| Sui | https://docs.sui.io/develop/sui-architecture/consensus | Independent object/state dependencies and DAG ideas; do not combine incompatible consensus protocols. |
| Aptos | https://aptos.dev/network/blockchain/execution ; https://github.com/aptos-labs/aptos-core/blob/main/consensus/src/pipeline/README.md | Parallel execution with deterministic serial-equivalent results; pipelined stages. Prefer declared native asset/account dependencies first, speculative execution only if justified. |
| Cosmos / CometBFT | https://github.com/cometbft/cometbft/blob/main/docs/introduction/README.md | BFT lock/round/quorum model as specification reference, no imported implementation. |
| Algorand | https://dev.algorand.co/concepts/accounts/post-quantum/ ; https://specs.algorand.co/crypto/crypto-state-proofs | Crypto agility, authenticated checkpoints; Falcon account support does not imply whole consensus is PQ. Do not assume aggregated PQ signatures. |
| Avalanche | https://docs.avax.network/docs/primary-network/avalanche-consensus | Sampling for discovery/research only, not replacing BFT safety. |
| Ethereum | https://ethereum.org/roadmap/scaling/ | Separate execution, data availability, historical data retention; no unapproved bridges or non-PQ proof assumptions. |
| NEAR | https://near.org/blockchain ; https://blog.nearone.org/announcement/2025/12/11/scaling-near-to-1m-tps.html | State witnesses and future shard architecture; no transfer of benchmark claims to BlackChpok Chain. |
| TON | https://docs.ton.org/foundations/shards | Future dynamic partitioning; cross-shard atomicity and availability must be specified before implementation. |
| QRL | https://docs.theqrl.org/what-is-qrl/ | PQ operational experience; avoid stateful one-time-signature key reuse hazards by using vetted ML-DSA for initial candidate. |
| Bitcoin | https://developer.bitcoin.org/devguide/block_chain.html | Merkle inclusion proofs; proof alone is not consensus finality or state proof. |
| Celestia | https://docs.celestia.org/learn/celestia-101/data-availability-faq/ | Data availability vs historical retrievability, sampled verification as later research, not a substitute for validator validation. |

NIST https://csrc.nist.gov/pubs/fips/204/final and https://csrc.nist.gov/pubs/fips/203/final remain the basis for vetted ML-DSA-65 and ML-KEM-768 candidates. No invented cryptographic primitives, no silent downgrade, no BLS aggregation or classical-signature shortcuts.

## Proposed first-party architecture

One independently specified BFT consensus protocol with durable locks, authenticated validator transitions and >2/3 voting power; never mix sampling or unrelated finality rules into the quorum. Bootstrap single validator is centralized; begin multi-validator tests at 4, then 7. Separate bounded ingress, duplicate admission, signature verification, chunk distribution/repair, deterministic execution, consensus, durable commit, and authenticated state/checkpoint serving. Parallelize only disjoint read/write sets; fee collection and native issuance must not race or introduce a global unnecessary hot account. Preserve serial equivalence and atomic fee/state effects; all validators verify canonical order. No speculative state is reported as finalized.

Proposed internal components: blackchpok_chain_consensus, blackchpok_chain_propagation, blackchpok_chain_execution, blackchpok_chain_checkpoint. These are names for future design, not implemented code or trademark claims. BlackChpok Web Node and BlackChpok Explorer serve read-only authenticated finalized data; BlackChpok Light Node validates network/epoch transitions and proofs independently. Bounded caches and relays do not confer consensus authority. Sharding, DAG consensus, general VM, compressed PQ certificates, and sampled data availability remain separate research after core safety.

## Executed comparison model

71 main scenarios + 6 follow-up sensitivity scenarios, 77 total; each 20 trials x 1800 slots x 2 seconds (2,772,000 slots). Python 3 / NumPy 2.3.5 used only in an isolated analysis runtime, not a product dependency or committed Python source. Seed 20261224, NumPy default_rng (PCG64) reset per scenario. Same random inputs per n and offered rate across architectures. Model parameters from first research retained where practical; not identical random generator to v1, so baseline rerun for fair comparison.

TX=3509 bytes (one 3309-byte ML-DSA-65 signature, assumed 200-byte body, known public key), VOTE=3405 bytes, 512-byte header, 2s slot, 100 Mbps per validator default, 2% independent per-slot offline probability, 40–100ms one-way delay, equal vote weights, quorum=floor(2*n/3)+1, 0.2 ms assumed verification cost (not measured), four workers. Per scenario draw arrays in this order: arrivals=round(rate*2*(0.8+0.4*rng.random((20,1800)))); availability=rng.random((20,1800,n))>=offline; delay=.04+.06*rng.random((20,1800)). Fixed proposer index 0 is an availability proxy, not view-change logic. Partition sensitivity forces all indices from quorum-1 onward offline. Available slot iff proposer available and at least quorum nodes available. No packets, actual crypto, filesystem or network I/O in the modeled path.

For each slot, depth=0 at n=1, otherwise ceil(log_3((2*n+1)/3)); bw=Mbps*1e6/8 bytes/s; fixed=.03+depth*delay+(n==1 ? 0 : 2*(delay+(n-1)*3405/bw+(n-1)*verify)); block capacity=floor((MiB*2^20-512-quorum*3405)/3509). Baseline per_tx=depth*min(3,n-1)*3509/bw+verify/4, original 2 MiB. Candidate per_tx=max(network,CPU,disk), idealized overlap: network=(n==1?0:copies*1.25*3509/bw), copies=1.5 assumed effective per-node payload duplication with 25% extra traffic; CPU=verify/4+.00008*(conflict+(1-conflict)/4), conflict=.1; disk=3509/100000000. Candidate block limits 2/4/8 MiB; this capacity formula assumes successful pre-distribution and balanced overlap, not an implemented pipeline or actual protocol proof. For each slot capacity=min(block capacity,max(0,floor((2-fixed)/per_tx))) if available else 0. FIFO arrival cohorts appended at start; remove up to capacity. Reset queue between trials. TPS=removed/72000s. Mean backlog is end-of-trial unscheduled count. Latency proxy for removed transactions = 2*(removal slot-arrival slot+1) baseline; candidate adds one 2s slot for pipeline handoff. Weighted nearest-rank p95 excludes unprocessed transactions and does not actually simulate pipeline/finality; the count is scheduled capacity, not cryptographically finalized throughput. Queue is intentionally unbounded to illustrate overload; production must enforce backpressure. The extra slot is a modeling assumption, not a measured finality claim.

Main grid: n=7,16,31; rates=100,250,500,1000,2000; four modes each (baseline 2, candidate 2/4/8); 60 cases. Eight n=7 candidate 8 MiB, 500 TPS sensitivity cases: 20/50 Mbps, copies=3, verify=1 ms, conflict=.9, offline=.2/.35, forced partition. Three additional n=1/4/100 candidate 8 MiB 500 TPS cases. Follow-up six n=7 candidate 8 MiB 1000 TPS cases: 20/50 Mbps, copies=3, verify=1ms, offline=.2/.35.

### Key results

| n | Offered TPS | Baseline 2 MiB | Candidate 2 MiB | Candidate 4 MiB | Candidate 8 MiB |
|---:|---:|---:|---:|---:|---:|
|7|250|249.9|249.9|249.9|249.9|
|7|500|289.9|289.9|499.8|499.9|
|7|1000|289.9|289.9|582.7|999.7|
|16|1000|286.3|287.3|580.5|999.7|
|31|1000|282.0|282.7|575.2|999.7|
|31|500|282.0|282.7|499.9|499.9|

At offered 2000 TPS, candidate 8 MiB n=7/16/31 schedules 1167.9/1166.4/1161.2 TPS; mean backlog about 3.0 million per hour. At 7 validators, 1000 offered TPS baseline mean backlog 2,555,525, p95 latency proxy 2430s; candidate 8 MiB mean backlog 238, p95 proxy 6s. Improvement 3.45x under assumptions, primarily block budget. Candidate 2 MiB does not improve capacity at n=7. At 7/31 validators, 250 offered TPS, baseline proxy p95 4s, candidate 8 MiB proxy p95 4s. No evidence of faster consensus latency itself.

| Stress, 7 validators, candidate 8 MiB | Offered TPS | Scheduled TPS | Mean backlog | p95 proxy s |
|---|---:|---:|---:|---:|
|100 Mbps baseline assumptions|1000|999.7|238|6|
|50 Mbps|1000|781.5|785564|750|
|20 Mbps|1000|310.6|2480782|2360|
|3 effective payload copies|1000|783.1|780087|744|
|1 ms verification assumption|1000|999.7|238|6|
|20% independent offline|1000|853.6|526225|504|
|35% independent offline|1000|501.9|1792100|1708|
|20 Mbps|500|310.6|681230|1298|
|50 Mbps|500|499.9|54|4|
|3 effective payload copies|500|499.9|54|4|
|90% conflict (simplified CPU term)|500|499.9|0|4|
|20% independent offline|500|499.7|698|8|
|35% independent offline|500|489.3|38031|138|
|Forced 4-of-7 availability|500|0|1799550|n/a|

Forced partition models quorum refusal only, not actual BFT adversarial safety. 1000 TPS can be unstable under less favorable network conditions. The model excludes correlated faults except forced quorum loss, packet repair costs beyond overhead assumption, actual balanced relay routing, key registration, multi-signature transactions, cryptographic execution, full state access/validation, attack traffic, actual pipeline failure semantics, physical disk durability and light client competition for bandwidth. The 90% conflict case is merely an averaged CPU cost, not a hot-account contention benchmark. 1000 TPS raw archive remains about 110.66 TB/year even with pipeline improvements; no signature compression assumed.

## Recommended acceptance sequence

First implement and test deterministic native multi-asset state and the 777m cap. Verify the audited PQ provider with known-answer tests. Implement bounded network framing (PQC signatures exceed ordinary MTU), admission, dedup and deterministic serial state machine before parallel execution. Specify independently reviewed BFT round/lock behavior and safe staged data availability. Benchmark 4 and 7 isolated validators at 100 TPS, then 250/500; test 8 MiB only with explicit resource measurements and no consensus-limit change by individual nodes. Treat 1000 TPS as a stretch research target, not an approved network parameter. Validate queue-inclusive true finality percentiles, bounded RAM, repair storms, hot accounts, new public keys, crash recovery, disk bytes, validator admission, partition/equivocation and actual BlackChpok Light Node proof verification. No new dependency, live genesis, issuance, deployment or legacy migration in this research commit.
