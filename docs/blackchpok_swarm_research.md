# BlackChpok Adaptive Swarm — network research

2026-12-24. PROPOSED_ARCHITECTURE / EXECUTED_NUMERICAL_MODEL. Working name, not trademark clearance or an invention claim. No production implementation, real PQ cryptography, sockets or consensus benchmark in this slice.

## Prior art and novelty boundary

- BitTorrent BEP 3, 5, 52: verified pieces, progressive exchange, DHT and Merkle addressing: https://www.bittorrent.org/beps/bep_0003.html ; https://bittorrent.org/beps/bep_0005.html ; https://bittorrent.org/beps/bep_0052.html
- IPFS Bitswap and Kademlia: https://docs.ipfs.tech/concepts/bitswap/ ; https://docs.ipfs.tech/concepts/dht/
- Solana Turbine (explicit BitTorrent inspiration) and shred specification: https://solana.com/uk/news/turbine---solana-s-block-propagation-protocol-solves-the-scalability-trilemma ; https://github.com/solana-foundation/specs/blob/main/p2p/shred.md ; loop/congestion failure evidence https://solana.com/uk/news/02-25-23-solana-mainnet-beta-outage-report
- Bitcoin compact blocks: https://bips.dev/152/
- Perigee learns topology from peer interactions: https://arxiv.org/abs/2006.14186
- Velocity and cut-through coded Bitcoin dissemination: https://blockchain.asu.edu/velocity-scalability-improvements-in-block-propagation-through-rateless-erasure-coding ; https://arxiv.org/abs/2101.00378
- Strokkur multi-source coded transaction dissemination: https://arxiv.org/abs/2205.01797
- Harmony coded broadcast can stop when sufficient recipients have reconstructed data: https://open.harmony.one/harmonys-networking
- Ethereum PANDAS adaptive deadline-aware fetching and redundancy: https://openaccess.city.ac.uk/id/eprint/36073/8/middleware2025r2-final18.pdf ; erasure-coded broadcast framework https://netspecs.ethp2p.dev/specs/ethp2p/specs/002-ec-broadcast/
- QUIC loss and congestion control https://www.rfc-editor.org/rfc/rfc9002.html ; multipath https://www.rfc-editor.org/rfc/rfc10069.html ; NAT traversal https://docs.libp2p.io/concepts/hole-punching
- Preliminary patent search surfaced US11102290B2 (rate-prioritized P2P chunks), US11614994B2 (erasure-coded blockchain dissemination), WO2023147345A9 (latency-efficient DHT), EP4686113A1 (selective coding based on bottlenecks), US9106668B2 (latency-aware peer location), US20100094974A1 (adaptive push/pull coded fragments). Each can be located at https://patents.google.com/patent/ followed by its publication identifier. No claim-by-claim legal analysis, status/territorial coverage verification, freedom-to-operate opinion or exhaustive novelty search. Do not assert novelty from combining known mechanisms or from a distinct name. Further novelty research and any patent-sensitive disclosure require owner/legal review.

## Historical reference

Pinned STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, inspected first 95 lines of each: light_node/blackchpok_light/dht.py (public DHT hints, legacy SHA-1 info hash, bounded packets, IPv4/v6); mesh_directory.py (scoped signed contacts, limits, claims do not establish authority); transport.py (absolute deadlines, bounded DNS/benchmarks, private reachability prototype); relay_policy.py (RAM-only consent/quota/replay policy, no actual forwarding). Earlier Rust durable/client excerpts are recorded in blackchpok_reference.md. Preserve boundaries; new independent PQ identity and scoped discovery, not legacy protocol/keys. Historical excerpts do not establish passing tests or complete implementation.

## Proposed architecture

Separate discovery, data exchange, transport, consensus and durable storage. BlackChpok Adaptive Swarm is a network optimization layer, never a source of consensus authority. Initial candidate uses signed manifests, authenticated chunk hashes, bounded progressive forwarding, missing-piece requests and persistent congestion-controlled sessions. DHT stores expiring provider hints, never private files, balances, or trusted validator membership. Bootstrap independent seeds, authenticated peer identities, diversified outbound contacts and bounded randomized exploration; NAT traversal with explicit consent, bounded encrypted relay fallback. Direct peers can see connection endpoints; do not persist IP logs or publish IPs on-chain. Endpoint discovery is not proof of operator independence. PQ authenticated sessions use vetted provider ML-DSA/ML-KEM candidates; no custom cryptography. Verify proposer/manifest and each fragment before forwarding, then reconstruct and validate the complete canonical block before voting. Reserve bandwidth for votes and repair, prioritize chain traffic over optional file transfers, enforce quotas, deduplicate, bound RAM and backpressure, avoid forwarding loops and amplification. Finality depends only on validated BFT votes, never transfer receipts or peer ratings.

Local network scheduling estimates actual goodput, RTT, loss, queue, availability and uncertainty from ordinary transfers; bounded probes only on need. Choose estimated completion time over fastest ping alone. Keep metrics in RAM; no periodic SSD persistence. Prefer stable diverse connections, limited exploration, hysteresis and fallback. Internet BGP routes are not controlled by the overlay. The model below assumes known link parameters; real local measurement and estimator design remain open.

Separate file transfer from ledger: opt-in public artifacts (authorized model weights, updates, snapshots) or recipient-encrypted private files with explicit sharing consent; never publish private content/keys on chain or expose private file identifiers in public discovery. No reward/issuance, mandatory seeding or background upload without policy and user consent. Candidate compact reconstruction from verified transaction caches and coded repair to be evaluated separately; no claim that compression or coding makes data availability free.

## Executed discrete-event research

Python 3.13.5 scratch analysis, no Python added to product. Four passes: 24 + 24 + 24 + 18 scenario invocations, each 12 seeds (20261224..20261235), total 1080 invocations of simulation function, 180 immediate insufficient-quorum exits, 900 complete modeled dissemination trials (including repeated baselines). Not an actual network or TPS test.

All trials: 8 MiB object, 32 x 256 KiB pieces, assumed 368 bytes extra per piece (5 x 48-byte hashes and 128-byte framing); root node starts with complete object, 100 Mbps up/down; remaining nodes randomly choose upload 10/20/50/100 Mbps and download 25/50/100/200 Mbps. Three random regions, symmetric intra-region RTT uniform 15–45ms, cross-region 60–160ms. Perfect full connectivity of online nodes, one active upload and one active download per node, independent full-attempt failure 3% or 15% and extra 250ms on failure, assumed 1ms verification per piece. No shared WAN bottleneck, churn during transfer, packet-level loss, malicious nodes, DHT overhead, crypto execution, real disk, CPU contention or concurrent blocks. Online subset fixed per run, root always online. Quorum floor(2*n/3)+1 includes root; quorum-ready = that number have all pieces, NOT consensus or finality.

Reproduction outline: Python random.Random(seed) for network, random.Random(seed+100000) for scheduling. Generate upload list then download list then region list then RTT pairs in ascending i,j order; offline sample from nonroot peers. Receiver list sorted by ID then shuffled for each scheduling event. Choose idle online source with missing pieces; origin variants restrict source to root. Random mode chooses random candidate and piece; ETA mode chooses minimum RTT + wire_bytes*8/min(up,down) + assumed verification. Failed first candidate variant prioritizes nearly completed receivers and rarest missing piece (global counts); this worsened results. Batch modes choose eligible source minimizing predicted burst duration per piece, up to 2/4/8 distinct missing pieces, sampled randomly. Fixed-progress mode makes each received piece available at its own completion event within a burst, releases connection on last event; batch mode releases all pieces at burst end. Adaptive-window research variants use RTT*rate/size, bounded 1..4 or 2..8, reduce window after failure EMA .8*old+.2*failed; neither consistently beats fixed progressive4. One RTT per burst; serialization/verification per piece; one failure draw per burst (all pieces in failed burst not received). Count attempted bytes including failed bursts. Advance to earliest event, process equal-time events before selecting new senders. Median over 12 seeds, p95 nearest rank (small sample). Global scheduler and perfect path knowledge are optimistic; compare policies only within this simplified model. The scratch model is not a committed product test; implement an independently checked Rust harness before relying on figures.

### 31 validators, 21 needed, 3% attempt failure

| Mode | Median quorum-ready seconds | Median all-online seconds | Median root attempted MiB | Median aggregate attempted MiB |
|---|---:|---:|---:|---:|
| Root only, progressive 4 | 56.531 | 62.459 | 246.345 | 246.345 |
| Root only, progressive 8 | 45.339 | 52.972 | 247.347 | 247.347 |
| Random swarm, single piece | 7.193 | 8.557 | 14.270 | 247.347 |
| ETA swarm, single piece | 6.886 | 7.260 | 14.020 | 247.847 |
| Completion-priority + rarest, single piece | 8.311 | 9.272 | 17.149 | 247.597 |
| ETA batch4, deliver at burst end | 5.131 | 5.783 | 22.657 | 247.096 |
| ETA progressive4 | 4.786 | 5.425 | 22.031 | 246.596 |
| ETA progressive8 | 5.092 | 5.615 | 22.657 | 247.222 |
| RTT/rate/loss adaptive progressive | 5.028 | 5.696 | 25.411 | 247.973 |

With equal 4-piece progressive burst policy, root-only vs swarm: ~11.81x median improvement and ~91.06% reduction in root attempted bytes, not aggregate network bytes. Against random swarm median improvement ~33.5%. Against fixed batch4 ~6.7%. Adaptive window did not beat fixed progressive4 at 31 nodes; do not lock in unproven adaptation.

| Nodes / conditions | ETA progressive4 median quorum-ready seconds | p95 seconds |
|---|---:|---:|
|7, all online, 3% fail|4.312|5.332|
|16, all online, 3% fail|5.121|6.301|
|31, all online, 3% fail|4.786|5.627|
|31, 8 offline, 3% fail|4.989|6.722|
|31, all online, 15% fail|6.129|7.244|
|31, 11 offline|NO QUORUM|n/a|

Cold 8 MiB dissemination to heterogeneous nodes alone exceeds the earlier 2-second round assumption even before state validation and voting. Do not approve 8 MiB blocks or 1000 TPS based on prior optimistic capacity estimates. Need pre-distribution, verified cache reconstruction, bounded adaptive proposal sizing under fixed consensus limits, and actual tests. A high throughput peer does not get extra voting power. User-approved native issuance cap 777,000,000 CHPOK unchanged.

## Next gates

Build isolated first-party Rust simulation with local discovery views, sparse and diverse topology, congestion/latency measurement, concurrent blocks, realistic per-link and shared capacity, dynamic churn, partitions, NAT/relay, corruption, withholding and repair. Compare same bytes/conditions against direct, random, compact and coded schemes. Measure tail latency, bandwidth, RAM, CPU and consensus-safe validation. Only then propose new mechanism and run a narrower prior-art claim comparison. No performance or legal novelty claims before evidence.

## Approved Discovery extension

The owner approved active resource-aware Light Node discovery and optional website rendezvous in addition to DHT and peer exchange. See [BlackChpok Discovery](blackchpok_discovery.md) for bootstrap/key-establishment constraints, privacy limits, and acceptance gates. The earlier website-independent P2P design remains mandatory; website is not a required routing or consensus service. No simulated or real-network results added in this slice.

Owner extended Discovery participation to Chain networking, standalone IDE and future mobile clients as well as Light Nodes. Reuse the same portable core, optional local service sharing and independent fallback. Discovery is off-chain, consented and resource-bounded. See the canonical [Discovery contract](blackchpok_discovery.md).

Internet-only discovery expansion approved by owner: bounded Internet channels and separate reachability/privacy transport candidates, no local radio/LAN discovery. See the canonical [Discovery matrix](blackchpok_discovery.md#internet-only-discovery-channels--owner-decision-2026-12-24). Do not treat free protocols as a guarantee of free hosted infrastructure. No new simulations or implementation claimed.

## Compute traffic and historical inheritance

See [distributed compute contract](blackchpok_distributed_compute.md) for the separately scoped agent/weight/activation plane and economic settlement boundary. Preserve independent traffic priority and consent; no model shards or private prompts in chain dissemination, no LAN discovery import, no untrusted provider confidentiality claim.
