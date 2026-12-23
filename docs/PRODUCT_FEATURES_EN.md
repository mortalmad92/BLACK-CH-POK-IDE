# BLACK CH·POK IDE — detailed product vision

Full target contracts from the public README, retained verbatim. Not evidence of implementation.

[Back to README](../README.md) · [Master Roadmap](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/STABLE/docs/MASTER_ROADMAP.md)

### Owner-first resource sharing

*Target — sharing is optional and independent of the chosen chat mode.*

- Offer an already installed compatible model as a BlackChpok PieceGrid worker, reusing immutable weights when safe and isolating other users' inference sessions from personal files, prompts and memory.
- Contribute only approved model parts or a separately authorized seed role to BlackChpok GPU Grid. A persistent storage limit, starting at zero, controls the aggregate contribution; no fixed 1 GB allocation.
- Automatically use spare GPU capacity **between the owner's requests** when sufficient memory, thermal and workload headroom exists. One provider compute mode at a time by default. No external GPU admission while the owner has an active task.
- On a new owner request, stop accepting remote work, safely drain or hand it over, and release the required resources before local inference. Resume sharing when safe; never force the user to wait for an entire remote task or repeatedly reload models without benefit.
- Compact settings and truthful status indicators show real use, available resources and verified rewards. Sharing is off by default; local work always comes first.

## Distributed intelligence and quality

*Target — reliable coordination and verified results rather than a collection of independent AI responses.*

**BlackChpok PieceGrid (BCMP)** will decompose complex goals into a dependency graph of bounded, versioned work units, route approved context to suitable agents, transfer content-addressed artifacts with integrity checks, resume interrupted transfers and assemble the accepted result transactionally. Heavy builds, tests and integration may run remotely on authorized workers to keep a thin client responsive.

The proposed Compute Marketplace uses discovery hints from DHT, signed capabilities, measured network latency, inference throughput, queue availability, task quality and quoted cost to select compatible providers. DHT proximity alone is not a reliable performance measure. User-selected effort (Local Only, Low, Medium, High, Maximum) controls the allowed degree of parallel assistance together with the actual dependency graph and budget; no fixed number of agents is guaranteed.

**Proof of Quality (PoQ)** is a proposed acceptance and payment gate, not an implemented consensus algorithm. Acceptance criteria are defined before execution. Independent verification should establish functional, integrity, security and, when relevant, visual requirements. The Incremental Quality Engine (IQE) prioritizes affected tests and dependencies, escalates when evidence is incomplete, and reuses trustworthy evidence only for matching inputs and revisions. A matching hash or a successful tool call alone is not proof of correctness.

Candidate generation, verification, accepted delivery and settlement are distinct states. Failed or rejected work must not be charged as accepted work; unused reservations are released under the agreed rules. A bounded repair loop can retry without exceeding the approved aggregate budget. Independent verification and explicit acceptance are required before production settlement.

## BlackChpok GPU Grid: collective AI models

*Target — distributed inference, not a claim of physically unified VRAM.*

BlackChpok GPU Grid is intended to let compatible computers cooperate on one model too large for an individual participant. It is different from BlackChpok PieceGrid independent agents and from BlackChpok Memory persistent memory.

- **Integrated model catalog:** choose approved model revisions directly in chat, view verified online contributors, executable coverage, active groups, reserves, availability, measured speed and request load. Green readiness requires an actually usable complete route; downloaded bytes alone are not enough.
- **Partial-only provisioning:** ordinary workers and coordinators fetch only needed verified ranges or approved prepartitioned artifacts from Hugging Face or authorized peers. No automatic full-model download or reassembly. Full Seed is a separate voluntary, license-compliant role; Partial Seed distributes permitted cached pieces.
- **Adaptive MicroShard:** automatic allocation inside the user's host-wide storage grant, accounting for cached, reserved and staged bytes. Transport chunks are distinct from executable layers, tensors or expert partitions; supported runtime partitioning is required.
- **Measured scheduling:** prioritize real GPU/RAM capacity, disk performance, peer throughput, RTT, reliability and compatibility rather than geographic proximity alone. Prefer suitable SSD/NVMe storage for hot work and independent failure domains for reserves.
- **Elastic groups:** form additional complete serving groups when demand and capacity justify them, isolate concurrent user sessions, apply fair queues, and consolidate or recover groups when participants leave. Recovery may use compatible hot, warm or cold reserves and locally journaled accepted output; if no safe route remains, pause rather than silently downgrade.

The current development candidate has review-only placement, measurement, weight verification and resource-accounting foundations. Real distributed model execution, partial-download integration, private cross-host inference, live catalog and physical acceptance remain open.

