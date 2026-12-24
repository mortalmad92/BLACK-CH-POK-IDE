# BlackChpok Resilience — failure survival and recovery

2026-12-24. Owner requirement: design BlackChpok Chain to survive offline participants, software failures, sudden power loss, storage corruption and physical destruction of individual machines or regions. BlackChpok Resilience is a proposed working name, not an implemented module, trademark clearance or novelty claim.

## Non-negotiable safety boundaries

Safety before liveness. No autonomous quorum reduction, alternate genesis, arbitrary rollback of finalized history, emergency minting, or recovery override of wallet ownership. Maximum native issuance remains 777,000,000 CHPOK. A single-validator bootstrap cannot tolerate its loss. Normal finalization must not depend on one owner, website, GitHub, DNS seed, data center or relay. This is a future topology and governance requirement, not an assertion that independent operators exist today. Validator admission, retirement, key recovery and disaster governance must be specified and approved separately. No unauthorized installation, upload, payments or deployment. Recovery is impossible if all necessary authenticated data or required secrets are irretrievably lost.

## Reference and provenance

Prior STABLE source excerpts (40d155931fb66121775cc0b65c0cdcb255c8cdd8) are recorded in blackchpok_reference.md and blackchpok_swarm_research.md: consensus rehearsal, nonce replay tests, bounded storage, verified reads, scoped relay and authority. Preserve lessons, not old code/keys/ledger. External engineering references:
- https://github.com/cometbft/cometbft/blob/main/docs/introduction/README.md — BFT quorum and lock/round behavior.
- https://github.com/cometbft/cometbft/blob/main/spec/README.md — state-machine replication, consensus WAL, block sync.
- https://arxiv.org/abs/1803.05069 — partial synchrony and BFT responsiveness.
- https://www.postgresql.org/docs/current/wal-reliability.html and https://sqlite.org/atomiccommit.html — write ordering, volatile storage caches and crash recovery.
- https://docs.ceph.com/en/squid/rados/operations/erasure-code/ — erasure coding and independent failure-domain placement.
These are architectural references, not imported dependencies. Review complete applicable old code and current official specs at implementation time.

## Proposed protection layers

1. BlackChpok Chain consensus: deterministic state machine, durable anti-double-sign and lock records before emitting votes, round changes, verified finalized validator-set transitions, explicit network/epoch/height/round binding. Admission and failure handling cannot silently change voting power. When quorum is lost, retain authenticated finalized state, allow read-only proofs and bounded pending transaction intake; mark unfinalized work as pending, never settled. Resume normal consensus only with legitimate quorum and safe recovered lock state.
2. BlackChpok Adaptive Swarm: diverse authenticated peers, bounded alternate routes and repair, progressive verified fragments, RAM-only transient telemetry. Bootstrap from multiple seeds plus cached authenticated peer hints where consent permits; no IP address history on-chain or plaintext IP logs. Live peer endpoints are necessarily visible to direct peers. Do not treat peer count or geographical hints as verified independent operators. No indefinite forwarding or resource exhaustion. Reserve bandwidth for consensus and recovery.
3. Durable storage: append-only bounded WAL records with checksums, sequence and authenticated commitments, commit markers, correct OS flush/write ordering, same-directory publication and directory durability where supported, validated snapshots and restart replay. Never announce finality or durable storage based solely on volatile RAM. Actual BFT finality and durable archival availability are separate conditions; define and test data-availability/retention guarantees before production. Power-loss protection hardware/UPS helps but is not required for correctness within the fault model; a dishonest flush or failed disk remains a risk. Group commit where safe, no idle preference writes. Never roll back consensus locks or restore an old signing state.
4. Archive survival: hot finalized blocks on independent full nodes; immutable authenticated snapshots and historical archives with geographically separated replicas; evaluate systematic 6+4 and 6+6 erasure codes only for cold/large segments after correctness and repair tests. Verify manifest and each fragment against authenticated commitment before repair. Each stripe requires distinct independent failure domains for its stated guarantee; retain adequate copies before pruning. A snapshot is not proof that all historical data is retrievable. Prefer simple three full copies at bootstrap, and independent offline backups with restoration drills; erasure coding does not replace backups. Rebuild under bounded bandwidth, storage and verified placement policies; audit availability and repair before redundancy drops below target. No private keys or personal files in public archive.
5. Recovery: isolate a damaged node, verify trusted finalized checkpoints and validator transitions against established trust anchors (including long-range attack policy), restore into separate staging, replay committed history, check state root and supply, then switch to serving. A recovered validator cannot vote until current signing/lock state and exclusive signer authority are established; do not duplicate consensus keys between active/standby nodes. If signing state is irretrievable, quarantine and use approved validator rotation rather than guess. Network restart after catastrophic loss requires surviving authentic data and lawful governance; no automatic new chain.
6. BlackChpok Wallet: separate recovery from public ledger recovery. User-controlled encrypted backups and explicit recovery authorization; never distribute wallet secrets through P2P or archive. If no backup/recovery factor survives, private key recovery cannot be promised. Owner absence must not grant anyone access to funds.
7. Common-mode software faults: deterministic replay tests, property/invariant checks, malformed-input fuzzing, crash injection at every durable write boundary, mixed-version compatibility tests, authenticated release manifests, staged updates with explicit protocol activation, no incompatible rollback. Do not install updates or restart nodes simultaneously. Test recoverability using offline release/source copies, not a single hosted repository.

## Executed analytical availability model

Exact probability convolution in an isolated JavaScript calculation, not Monte Carlo, actual network, fault-injected Rust or uptime measurement. For each region of g validators or storage units, region outage probability r disables every member; otherwise members independently fail with probability p. Different regions independent in this limited model. Distribution of unavailable units for one region: P(K=k)=(1-r)*C(g,k)*p^k*(1-p)^(g-k)+r*I(k=g). Convolve regions starting from [1]. Probability of availability is sum of entries for total unavailable <= total-required. Nine validator scenarios and nine archive scenarios calculated, distribution sums checked within floating point rounding. Equal validator voting weights; q=floor(2n/3)+1. No recovery timing, latency, actual consensus, malicious faults, persistent failure duration, shared ISP/operator correlation across regions or physical deletion probabilities modeled.

| n | layout | quorum | max missing | available % p=.05,r=0 | p=.05,r=.02 | p=.15,r=.05 |
|---:|---|---:|---:|---:|---:|---:|
|7|2+2+2+1|5|2|99.624296|98.080628|84.477425|
|13|3+3+3+2+2|9|4|99.971343|99.080667|87.777656|
|31|5+5+5+4+4+4+4|21|10|99.999984|99.738262|92.491287|

Worst single-region loss leaves 5/10/26 available respectively. Worst two-region loss leaves 3/7/21 respectively. The 31-node design can retain quorum after two region losses alone, but another missing validator could stop progress. Availability is a necessary, not sufficient, condition for finalization.

Archive model compares one retrievable full copy out of three (one per region), six distinct valid fragments out of ten (two per region in five regions), or six out of twelve (two per region in six regions). Ideal MDS erasure-code assumption; no encoding or actual file restoration executed.

| layout | raw overhead | p=.05,r=0 availability % | p=.05,r=.02 | p=.15,r=.05 |
|---|---:|---:|---:|---:|
|3 full replicas|3x|99.987500|99.967149|99.286667|
|6+4 fragments|1.666667x|99.993631|99.833361|95.642697|
|6+6 fragments|2x|99.999951|99.991840|99.257875|

A 6+4 stripe tolerates four unavailable fragments, or two complete regions under the stated placement; 6+6 tolerates six fragments or three complete regions. Replica vs fragment availability depends on fault distribution. In severe modeled conditions three replicas slightly outperform 6+6. These numbers are momentary retrievability, not annual durability, permanent loss risk or whole-network reliability. No assumption that archive copies on ordinary user PCs are reliable without consent and measurement.

## Release gates and measurable goals

- Exhaustive small-state quorum/locking tests and adversarial partition/equivocation tests; no conflicting finalization within the defined Byzantine bound. Simulate persistent loss, region outage, churn, relays, disk corruption, resource exhaustion and long-range attacks.
- Power interruption at every WAL/commit/snapshot/publish/signing boundary; prove either prior valid state or complete new committed state, no double-sign or cap violation. Real OS/filesystem tests, physical abrupt power tests only on isolated disposable test hardware with permission.
- Remove/rebuild nodes from authenticated checkpoints and independent archive; corrupt/delete test fragments, verify repair and restoration of exact hashes/state roots. Measure time-to-repair, recovery time (RTO), data loss window (RPO), replication traffic, SSD writes and recovery resource ceilings. Target zero loss of finalized transactions within explicitly tested durability assumptions; no universal zero-loss guarantee.
- Test startup and recovery without site, GitHub, owner and a bootstrap seed. Network roles and user consent remain explicit. Test offline queue display and honest pending status. Test new keys and rotation without copying active signer secrets.
- Propose 4/7-node testnet first, then 13/31 across verified independent operators/failure domains. All layouts, erasure profiles, governance and operational limits in this report are research candidates, not deployed or approved consensus parameters. No actual issuance, economic change, production activation or new dependency.

## Bootstrap constraint (owner decision)

See [deployment architecture](blackchpok_deployment.md): start with one owner validator and then one older PC running BlackChpok Light Node. These are not independent validator quorum/failure domains; resilience targets are phased. The website cache remains readable while the founding PC is offline, but no new blocks finalize. Independent backups remain essential.

## First disk storage implementation

[BlackChpok checkpoint store](blackchpok_checkpoint_store.md) implements create-only bounded review-history candidates with independent digest and signed replay checks. Distinguish OS sync levels, preserve uncertain files, no latest-selection or fallback. WAL and physical crash/recovery acceptance remain pending.

## Review WAL first implementation

[BlackChpok Review WAL](blackchpok_review_wal.md) validates accounting before durable file append and commits in RAM only after sync. Independently authenticated exact head required; poison on uncertain I/O, no automatic truncation or rollback. Segment/checkpoint authority, directory durability, crash injection and consensus remain pending.

## Independent WAL head confirmation

[BlackChpok WAL Anchor](blackchpok_wal_anchor.md) authenticates exact expected review sequence, journal scope, configured keys and WAL digest before replay. Authority is separately pinned; external durable freshness, segment rotation, quorum and crash acceptance remain open.

[WAL segments](blackchpok_wal_segments.md) now support bounded rotation and exact-head reconstruction across files. No automatic deletion or rollback. Durable inventory, external freshness and physical crash acceptance pending.

[Wallet protection](blackchpok_wallet_protection.md) separates encrypted wallet recovery, independent authentication factors and verified public archive backups. No sync of active WAL/validator keys or authority from cloud timestamps; independent recovery and finality remain required.

[Hardware recovery](blackchpok_hardware_recovery.md) adds capacity-qualified offline replicas of verified finalized history/checkpoints and independent hardware-protected recovery factors. No live WAL/validator state sync, automatic rollback, deletion or assumption that a signer is bulk storage. Physical device acceptance remains pending.
