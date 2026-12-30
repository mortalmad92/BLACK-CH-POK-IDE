# BlackChpok — engineering reference index

Read only the domain relevant to the current functional batch. All specialized contracts below remain at their existing paths; their original text and any unique requirements are preserved. Historic statements inside them are not claims of current acceptance. See [HANDOFF](blackchpok_handoff.md) and [progress](blackchpok_progress.md) for current status.

## Historical implementation reuse

Pinned historical STABLE: [40d155931fb66121775cc0b65c0cdcb255c8cdd8](https://github.com/mortalmad92/BLACK-CH-POK-IDE/tree/40d155931fb66121775cc0b65c0cdcb255c8cdd8). Also inspect relevant main/earlier pinned Rust/Python revisions. Before a functional change, read the actual applicable code and negative tests, prefer exact compatible Rust, adapt useful Python behavior into Rust only. Do not restore migration, obsolete crypto, Python runtime or old ledger. Reuse previous audited sources when applicable; record new unique provenance once with the implementation batch.

| Area | Prior source entrypoints (STABLE) |
| --- | --- |
| IDE/editor | `rust/native_menu/src/blackchpok_workspace.rs`, `blackchpok_ide/editor.py`, `blackchpok_ide/workspace_binding.py` |
| Agent/Guardian | `rust/blackchpok_agent.rs`, `rust/blackchpok_queue.rs`, `blackchpok_ide/agent_runtime.py`, `blackchpok_ide/guardian_launch.py` |
| Engine and models | `rust/blackchpok_embedded_runtime.rs`, `blackchpok_ide/model_hub.py` |
| Process lifecycle and clients | `rust/blackchpok_process.rs`, `rust/blackchpok_chain_client.rs`, `chain_node/launch_chain.py`, `light_node/launch_light_node.py` |
| Durability and chain | `rust/blackchpok_durable.rs`, `blackchpok_ide/durable_io.py`, `chain_node/transfer_ledger_review.py`, `blackchpok_ide/consensus_rehearsal.py` |

The full prior source audit, line-level provenance, reuse/disposition decisions, historical limitations and test references: [docs/blackchpok_reference.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_reference.md). This compact index is not a replacement for inspecting actual sources.

## Domain contracts

### IDE, Engine, Agent and UX

- [agent architecture](blackchpok_agent_architecture.md)
- [agent simulation](blackchpok_agent_simulation.md)
- [ai continuity](blackchpok_ai_continuity.md)
- [exact edit](blackchpok_exact_edit.md)
- [model capacity](blackchpok_model_capacity.md)
- [model hub](blackchpok_model_hub.md)
- [preferences](blackchpok_preferences.md)
- [languages](blackchpok_languages.md)

### Chain, cryptography and consensus

- [protocol](blackchpok_protocol.md)
- [chain core](blackchpok_chain_core.md)
- [chain codec](blackchpok_chain_codec.md)
- [chain admission](blackchpok_chain_admission.md)
- [chain replay](blackchpok_chain_replay.md)
- [crypto](blackchpok_crypto.md)
- [mldsa oracle](blackchpok_mldsa_oracle.md)
- [consensus phases](blackchpok_consensus_phases.md)
- [consensus quorum](blackchpok_consensus_quorum.md)
- [consensus rounds](blackchpok_consensus_rounds.md)
- [consensus recovery](blackchpok_consensus_recovery.md)
- [phase lock](blackchpok_phase_lock.md)
- [vote lock](blackchpok_vote_lock.md)
- [round store](blackchpok_round_store.md)
- [review block](blackchpok_review_block.md)
- [phase block store](blackchpok_phase_block_store.md)
- [block store](blackchpok_block_store.md)

### Durability, recovery and devices

- [adaptive storage](blackchpok_adaptive_storage.md)
- [storage lease](blackchpok_storage_lease.md)
- [checkpoint store](blackchpok_checkpoint_store.md)
- [recovery journal](blackchpok_recovery_journal.md)
- [recovery freshness](blackchpok_recovery_freshness.md)
- [recovery anchor store](blackchpok_recovery_anchor_store.md)
- [revision store](blackchpok_revision_store.md)
- [revision continuity](blackchpok_revision_continuity.md)
- [review wal](blackchpok_review_wal.md)
- [wal anchor](blackchpok_wal_anchor.md)
- [wal inventory](blackchpok_wal_inventory.md)
- [wal segments](blackchpok_wal_segments.md)
- [resilience](blackchpok_resilience.md)
- [hardware recovery](blackchpok_hardware_recovery.md)

### Network, compute and deployment

- [deployment](blackchpok_deployment.md)
- [discovery](blackchpok_discovery.md)
- [distributed compute](blackchpok_distributed_compute.md)
- [adaptive shield](blackchpok_adaptive_shield.md)
- [phase transport](blackchpok_phase_transport.md)
- [tls dependencies](blackchpok_tls_dependencies.md)
- [tls redistribution](blackchpok_tls_redistribution.md)
- [swarm research](blackchpok_swarm_research.md)
- [network simulation](blackchpok_network_simulation.md)
- [platforms](blackchpok_platforms.md)
- [architecture research](blackchpok_architecture_research.md)

### Wallet, mobile and legal

- [wallet protection](blackchpok_wallet_protection.md)
- [mobile](blackchpok_mobile.md)
- [legal](blackchpok_legal.md)
- [name register](blackchpok_name_register.md)
- [acceptance candidate](blackchpok_acceptance_candidate.md)

## Immutable pre-consolidation archive

Exact commit: [9509432fc30f13de1d278b11c1bcd720cc69cef4](https://github.com/mortalmad92/BLACK-CH-POK-IDE/tree/9509432fc30f13de1d278b11c1bcd720cc69cef4). Exact original Markdown inventory: 63 files. Every original file is preserved in Git at this commit, including complete prior owner contract, obsolete README statements, historical progress and handoff evidence. No separate archive download is necessary. The current root AGENTS.md is the sole active repository-wide engineering instruction. Historical development-process approval requirements and scope freezes are superseded by its standing autonomy policy; retained product, security, legal and acceptance invariants remain applicable. Git history is authoritative for historical evidence; use these exact links rather than moving branch URLs.

| Original path | Git blob SHA |
| --- | --- |
| [AGENTS.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/AGENTS.md) | `85873fe856f8d2fb671049bcd97514b59d553cd5` |
| [CHANGELOG.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/CHANGELOG.md) | `eae47e398f0802d95d8078c5a67f6b15d906cb5f` |
| [COPYRIGHT.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/COPYRIGHT.md) | `e9338760f0218df1989fc27772311fd08d340bd2` |
| [README.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/README.md) | `3bd87331c84a62e1f8f281c633c0c6f200492052` |
| [TRADEMARK_POLICY.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/TRADEMARK_POLICY.md) | `a51bb401ab1f92b3a27c1d657315ba11001f59b9` |
| [docs/blackchpok_acceptance_candidate.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_acceptance_candidate.md) | `238ef1b9fadb61539494521f8740eedf428a9d37` |
| [docs/blackchpok_adaptive_shield.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_adaptive_shield.md) | `29df6d1a5a3faeb4bf01e0c1e4705f8e585b2969` |
| [docs/blackchpok_adaptive_storage.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_adaptive_storage.md) | `5eaf02ac70f83c9ea07a10f8e74847d759f16273` |
| [docs/blackchpok_agent_architecture.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_agent_architecture.md) | `32b75fa24d4cf29c5f8a890f87990b9c9eab9475` |
| [docs/blackchpok_agent_simulation.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_agent_simulation.md) | `c80770b1351f06132c4a8604a1d81cc2f9fa12d9` |
| [docs/blackchpok_ai_continuity.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_ai_continuity.md) | `620f00d1716ff2286c85869c66bd13ad29c09824` |
| [docs/blackchpok_architecture_research.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_architecture_research.md) | `12456e5344910fe903cf7dbda1af6ad04b573b36` |
| [docs/blackchpok_block_store.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_block_store.md) | `70bda28def79ea479f78694fd74812c6e453b658` |
| [docs/blackchpok_chain_admission.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_chain_admission.md) | `b04d85dd1155a8e7661f6a2cd3f0d0f3d8005e4f` |
| [docs/blackchpok_chain_codec.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_chain_codec.md) | `7ffac06f650a01b4c53f3fe87493aa0c8b73f8de` |
| [docs/blackchpok_chain_core.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_chain_core.md) | `c97d10adcc75e1733915e65e1e7ed36f258a75d6` |
| [docs/blackchpok_chain_replay.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_chain_replay.md) | `210ad488659b2edeaee8ec044ce91a744522d473` |
| [docs/blackchpok_checkpoint_store.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_checkpoint_store.md) | `0f58e5f1cfc9242576df1571ff620f2a87cecc27` |
| [docs/blackchpok_consensus_phases.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_consensus_phases.md) | `7cdaf5d16460d7c6f9866a4108d615d0d770b192` |
| [docs/blackchpok_consensus_quorum.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_consensus_quorum.md) | `f4b2ba6bb8fe454211dd9782e75c417953eceff0` |
| [docs/blackchpok_consensus_recovery.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_consensus_recovery.md) | `bafe6e47710bd85e255c143c1bfd934e6c66b6d3` |
| [docs/blackchpok_consensus_rounds.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_consensus_rounds.md) | `38c60a35d78173b79037f36994c83bf5af465711` |
| [docs/blackchpok_crypto.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_crypto.md) | `80673f2af0dd4e187c8cab44fd9bc635b08aba2f` |
| [docs/blackchpok_deployment.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_deployment.md) | `2b82afb7dd05c8490134ed6ef9ab5f981478a2ec` |
| [docs/blackchpok_discovery.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_discovery.md) | `29aa43e07d24e40c01dfb30af23ed0b2969baf2f` |
| [docs/blackchpok_distributed_compute.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_distributed_compute.md) | `2a220f01f9c00afa9a8e30dda3571f2fb1552655` |
| [docs/blackchpok_exact_edit.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_exact_edit.md) | `35c4126f7897b9687b52103df389a367e6232ac9` |
| [docs/blackchpok_handoff.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_handoff.md) | `759ff8a3d0da10ca234ccd7b03d2bfb11a62bff6` |
| [docs/blackchpok_hardware_recovery.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_hardware_recovery.md) | `d3c6a8968bac0680ba90d0c879eceb726d69c62b` |
| [docs/blackchpok_languages.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_languages.md) | `f67eebc24c8dc6558ab392d3ee6d1a753f353a5d` |
| [docs/blackchpok_legal.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_legal.md) | `a504885d4321d798bc6d689791dfaf9c20efafd3` |
| [docs/blackchpok_mldsa_oracle.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_mldsa_oracle.md) | `fac2238255fd147ca3c6f06229ba18fde7a74ec2` |
| [docs/blackchpok_mobile.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_mobile.md) | `2f61efca0faa5d975babea47156fcc3698410fba` |
| [docs/blackchpok_model_capacity.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_model_capacity.md) | `0d7bcb75e55b440267aee77940a89c6692153345` |
| [docs/blackchpok_model_hub.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_model_hub.md) | `2743f6b1db6d6d3daf4fcc235e8775bd6464606d` |
| [docs/blackchpok_name_register.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_name_register.md) | `07195429e53c2c75b90a69aa4cceff86ce9d8fad` |
| [docs/blackchpok_network_simulation.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_network_simulation.md) | `e53484a0e26f77a05989a488d838ae288569d8db` |
| [docs/blackchpok_phase_block_store.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_phase_block_store.md) | `e330a6fd0e7c6852886fb95fdbde28f557689263` |
| [docs/blackchpok_phase_lock.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_phase_lock.md) | `5e4386e17605a961b2567702eccc5c86b795d7be` |
| [docs/blackchpok_phase_transport.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_phase_transport.md) | `4606c933fa1ab8a92c0a73ff0daa083feb594c0a` |
| [docs/blackchpok_platforms.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_platforms.md) | `55bd84f9fa3ea308adfbd1e37ee1165e87512a95` |
| [docs/blackchpok_preferences.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_preferences.md) | `ddf95da9f69ba83fabba69bac53b51038fa1bdbc` |
| [docs/blackchpok_progress.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_progress.md) | `7fca8d685bc0122cfd57c06369be62ce914b3140` |
| [docs/blackchpok_protocol.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_protocol.md) | `6eeca8e535666866bb4aade70ea0f1a2363d2388` |
| [docs/blackchpok_recovery_anchor_store.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_recovery_anchor_store.md) | `559f86ef640c91184b9372085bc616e990b43221` |
| [docs/blackchpok_recovery_freshness.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_recovery_freshness.md) | `a985c9ea03ed5be4aa1f537a33f994bce2f03f32` |
| [docs/blackchpok_recovery_journal.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_recovery_journal.md) | `9cd581618e828217a7dbf2322bbe4ef90928cf27` |
| [docs/blackchpok_reference.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_reference.md) | `5e0166351100a9d93941a33bb7a16db95c6b77bb` |
| [docs/blackchpok_resilience.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_resilience.md) | `27f9c553047931b5c8066d5c74fd285d91f9db6c` |
| [docs/blackchpok_review_block.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_review_block.md) | `118e19d602d52ba5090b5db329aa369ffe16a89a` |
| [docs/blackchpok_review_wal.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_review_wal.md) | `26eef4abf1151329b6968fe89fe22bc70f2e16b7` |
| [docs/blackchpok_revision_continuity.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_revision_continuity.md) | `c582b375c55efeafed3fd1b800a839bd48be76fa` |
| [docs/blackchpok_revision_store.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_revision_store.md) | `4a595acb645c0d4d1b6cad614d2493034c9afcd4` |
| [docs/blackchpok_round_store.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_round_store.md) | `91e88c29e7fe12f8fb425d71f5def06b55198698` |
| [docs/blackchpok_storage_lease.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_storage_lease.md) | `2f28b7789025fa11541184ddbf4ee84c2452d436` |
| [docs/blackchpok_swarm_research.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_swarm_research.md) | `c02564f059d840f9cf20435e5119ec0f3e8498de` |
| [docs/blackchpok_tls_dependencies.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_tls_dependencies.md) | `b3f0af0aa6a5085aa93c6187b6d636dd8dd8c381` |
| [docs/blackchpok_tls_redistribution.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_tls_redistribution.md) | `8ed5b008a1edb8d7deeca99aa4bbe8d0c0b8fa72` |
| [docs/blackchpok_vote_lock.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_vote_lock.md) | `b9674291a7f09a938bc8a4a87e9c1d9cab7e4d64` |
| [docs/blackchpok_wal_anchor.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_wal_anchor.md) | `ffe2da97bbc37f71c9b0270241a4159c893bbc84` |
| [docs/blackchpok_wal_inventory.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_wal_inventory.md) | `ea1de69dcc300ad27a69d98e2bf4fc7275476cfa` |
| [docs/blackchpok_wal_segments.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_wal_segments.md) | `1546aa60d9b4b382c2eaf389a14a438b6e913f73` |
| [docs/blackchpok_wallet_protection.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/docs/blackchpok_wallet_protection.md) | `f7f2bf8453896b52eba45aa4fd33ded1ac948d5a` |
