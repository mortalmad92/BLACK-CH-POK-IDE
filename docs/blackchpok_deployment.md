# BlackChpok deployment and process architecture

Owner decisions, 2026-12-24. Binding product requirements; implementation and physical acceptance are pending. New RUST product, no migration of legacy balances or genesis.

## Bootstrap and growth

- Begin on the owner's single PC with BlackChpok Chain and BlackChpok IDE. One authorized validator, explicitly centralized, zero validator-failure tolerance. Initial testnet only; the 777,000,000 CHPOK issuance cap remains a ceiling, not an allocation or activation approval.
- Add BlackChpok Light Node on the owner's older second PC. It verifies authenticated finalized headers and selected proofs, caches bounded public data and optionally relays verified fragments. It can be an additional data copy, not a guaranteed complete archive. It does not automatically gain voting, spending or OWNER authority. The two machines under one operator/site are not independent failure domains.
- When the founding validator is offline, no new blocks can finalize. Available verified history remains readable with last-update metadata. When it returns, recover durable signing/ledger state before resuming and publish the latest verified public projection automatically. No fabricated blocks, emergency quorum changes or automatic genesis.
- Admit more light nodes without requiring validator hardware. Add full validators only through separately approved authenticated validator-set transitions and resource tests; later independent operators enable the resilience objectives. Independent backup and restoration of the original chain data are essential even at single-PC stage. Wallet and signer backups remain private, with explicit recovery authorization.

## Exactly three independently installable native application roles

| Official product | Windows binary target | Responsibility |
|---|---|---|
| BlackChpok IDE | blackchpok.exe | Main desktop interface, user cabinet, owner cabinet, client of BlackChpok Secure API |
| BlackChpok Chain | blackchpok_chain.exe | Authoritative validation, consensus, durable ledger, scoped account/owner authorization and public exporter |
| BlackChpok Light Node | blackchpok_light_node.exe | Independent headless proof verification, bounded public cache, active peer discovery and authorized P2P transfer |

One application binary per role per target OS/architecture. Windows release layout places the three executable files directly in the application root with the shared languages directory. Users start each executable directly, with no .bat/.cmd or mandatory script launcher; autostart targets the native executable itself. The main binary is named blackchpok.exe by explicit owner decision, while the product name remains BlackChpok IDE. Cargo's existing IDE bin target is renamed blackchpok; Chain and Light Node targets are pending implementation. Native OS packaging, language data and local data files may accompany executables; no claim of a dependency-free static binary. Linux/macOS launch and packaging details are deferred for separate platform design; independent roles remain mandatory. Separate Cargo binary/package targets and dependency closures; no graphical backend, AI runtime, Python interpreter, Rust compiler or GPU needed on a deployed light node. BlackChpok Chain does not link the IDE renderer. BlackChpok IDE does not link the authoritative consensus/ledger engine or open its live database. Share only first-party protocol, bounded codecs, verification and other appropriate common libraries, not duplicated authority. Separate profiles, least privilege, OS-managed exclusive ownership and safe lifecycle. Closing/crashing/updating IDE cannot stop or corrupt either service. Light Node runs without IDE or a local Chain process. Chain can run without either. No fourth required user-PC executable for the website; public Web Node functionality in prior designs is superseded by a read-only Explorer exporter/cache interface and optional isolated discovery rendezvous. A separate online validator or relay is not silently introduced.

## BlackChpok Secure API

Working name for versioned first-party control/data interface, not an invented cryptographic protocol. BlackChpok Chain is the authority and enforces every operation; BlackChpok IDE is a presentation/client boundary. Prefer local OS-authenticated IPC (Windows named pipes with restricted ACLs and local-only policy, Unix-domain sockets with restricted permissions and peer credentials where available); no exposed administrative listener by default. Separate remote authenticated peer/data interface from administrative IPC. Any future remote owner API requires explicit opt-in, vetted authenticated encrypted transport, role and transaction binding, rate limits and independent review. Use audited/system crypto providers for post-quantum identity/transport where applicable; fail closed when required provider is unavailable. Do not implement custom primitives or unaudited handshake.

- Public: bounded status, finalized headers, proofs and public explorer projection; no private user metadata.
- MEMBER: verified wallet/account proof, scoped revocable short-lived session, own account views and explicitly authorized signed operations. No trust in local UI role flag, machine identity, health response or publisher token.
- OWNER: independent chain-side proof of designated owner authority, scoped live session and step-up/operation-bound approval for sensitive changes. No hidden bypass, static password, hardcoded legacy key, arbitrary command execution or authority to bypass consensus/cap. Cabinet hidden or locked until authorized; hiding UI is not the security boundary.
- Bound message lengths, concurrency, request deadlines, version/network IDs, replay protection, validated inputs, cancellation and typed responses. Separate keys for peer service, wallet/account, validator signer, and website publisher; never export private keys to IDE logs, web cache or API responses. Authentication is not blanket spending permission. No administrative action through the public website.
- When Chain is unavailable, IDE remains usable as an IDE; cabinet may show explicitly labeled last verified read-only state where available, privileged operations fail closed. No phantom success or automatic authorization from a cache.

## Website: BlackChpok Explorer and optional Discovery

Existing public origin https://blackchpok.pages.dev/. Preserve existing site, styles, informational pages and accepted deployment; do not make it a consensus node, wallet, peer discovery requirement or owner control endpoint. Its chain role remains read-only Explorer plus retained public block cache; the owner also approved a separate optional encrypted rendezvous channel for peer discovery, without consensus or administrative authority. See [Discovery](blackchpok_discovery.md). No fourth installed binary, no website-hosted validator. Old signed Ed25519 feed is historical reference only, not a new PQ protocol.

BlackChpok Chain publishes a bounded allowlisted projection of finalized public blocks/headers, selected public transactions or aggregates, network ID, finalized height/hash, monotonically advancing sequence and observation time; independently authenticated manifest/proof and scoped publisher credential. Exact schema, retention and hosting budget must be verified before deployment. No raw private ledger, IPs, keys, account credentials, private cabinet data or signing authority. Website verifies network binding, authorization, signatures/proofs and nonregression before atomically accepting an update; a successful upload never establishes consensus.

When owner PC is online and Chain has a new verified finalized state, automatically publish changes/catch up. On reconnect retry changed/pending publication with bounded backoff, no continuous rewriting identical cached block data. Optional bounded freshness/availability signals are separate from block-data writes and cannot claim finality. When offline, retain last verified public cache, show last verified height/time and clearly label historical/stale/unknown connectivity rather than claiming current balances or online status. No stale-as-live fallback, fake transactions, deletion of historical data solely due to freshness expiry, or requirement that Chain reach website before finalizing. Future independent validators/publishers require approved nonconflicting authority and antirollback rules. Cache is not full disaster backup. No changes to site repository, hosting, credentials or deployment in this documentation slice.

## BlackChpok Light Node: old hardware and autonomous operation

Every consenting Light Node participates actively in BlackChpok Discovery: discover peers, maintain bounded routing hints and exchange authenticated contacts, with automatic resource-aware role selection. Reachable capable nodes assist DHT routing/bootstrap; constrained nodes can query and reconnect through outbound sessions. Optional relay requires separate consent. No public participant IP directory, no added voting or wallet authority. See [Discovery](blackchpok_discovery.md).

First-party CPU-only/headless design, no mandatory GPU, AVX/AVX2, heavy GUI, full-chain archive, model downloads, or arbitrary file sharing. Automatically choose safe peer, queue, verification, cache and bandwidth budgets from measured resources; prioritize proof checks and consensus-critical data above optional transfer work. Preserve verified state and backpressure under slow disks/links, suspend optional work on low memory, battery/metered links or user pause. RAM-first transient metrics, bounded write-on-change preferences, durable data commits only as required; no idle disk churn. No weaker crypto/security or fake proof checking for old CPUs. Admit reduced-capability nodes only for roles they can safely perform. No promise of support for obsolete OS without maintained security/toolchain/PQ provider; evaluate supported x86_64, aarch64 and 32-bit/older CPU targets where toolchain, provider and physical tests permit. Portable architecture, platform-specific narrow service/IPC adapters.

Carry forward historical *research targets*, not measured minimums:
| Profile | Host goal | Node RSS goal |
|---|---|---|
| Ultra Light | 1 core, 512 MiB–1 GiB total RAM, headless Linux first | 10–30 MiB |
| Standard | 2 cores, 2 GiB total RAM | 30–80 MiB |
| Advanced | 4+ cores, 4+ GiB total RAM | 80–200 MiB |
Idle CPU target below 1% of one logical core, no periodic preference writes; actual PQ/provider/OS overhead must be measured before advertising. No fixed hardware minimum approved yet. Adaptive quotas are local policy, not validator power or reward eligibility.

Startup: offer clear one-time user consent for automatic launch during installation/setup of BlackChpok Light Node, enabled according to the accepted choice; thereafter run headless at PC startup where OS and consent permit, independently of IDE, with normal OS service mechanism (Windows Service Control Manager for boot, systemd service on supported Linux, launchd daemon/agent appropriate to macOS scope). If no privilege for system service, use explicitly consented user-login startup and label that distinction. Use least privilege, exclusive singleton/identity, bounded failure restart/backoff, network reconnection, clean shutdown, safe recovery and visible stop/disable/uninstall controls. No silent persistence, elevation, firewall modification or remote installation. Do not auto-create replacement keys after corruption. Autostart does not consent to arbitrary file seeding, paid usage or rewards. No startup entry installed in this session.

## Historical evidence and acceptance

STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8: inspected excerpts of blackchpok_ide/chain_process.py (exclusive process-lifetime directory lease), blackchpok_ide/chain_http.py (bounded local input, concurrency and deadlines), rust/blackchpok_chain_client.rs (health/control does not grant OWNER), rust/native_chain_windows.rs (narrow OS credential/crypto adapter), light_node/blackchpok_light/service.py (separate identity/profile, no silent regeneration), singleton.py (cooperative lease, not hardware attestation), light_node/README.md (CPU-only and old hardware targets), docs/MASTER_ROADMAP.md and docs/PUBLIC_WEBSITE_MAINTENANCE.md (standalone packaging and public-only verified feed). Prior DHT/transport/durability lessons in blackchpok_reference.md. No full audit or legacy protocol migration.

Acceptance: three native independently runnable builds; inspect actual dependency graphs and artifacts; start/stop/crash each process in isolation; test duplicate launch, privilege boundaries, OWNER/MEMBER denial, replay, malformed messages, stale/unavailable chain, restart with locked keys, service startup before login and user-login fallback, network reconnect, slow CPU/low RAM/no AVX, disk-full/power-loss recovery on disposable test data; verify website offline history and reconnect update without stale-as-live or rollback. Test original owner's single PC then actual older second PC; record OS/CPU/RAM/PQ capability, RSS/CPU/disk/network metrics. Verify new public cache contract against actual site source and free hosting limits before any deployment. No real issuance, site publication, paid service, installation or activation authorized by this specification.

## Windows release layout

Intended distribution (not built in this change):

```
BlackChpok/
  blackchpok.exe
  blackchpok_chain.exe
  blackchpok_light_node.exe
  languages/
    en/blackchpok_language.txt
    uk/blackchpok_language.txt
```

Independent installation remains possible: the old PC needs only BlackChpok Light Node and its required resources. Development builds remain under Cargo target directories until packaged. No binary is checked into the source tree. Verify direct double-click launch and direct native service startup before accepting a release. No .bat or .cmd launchers in Windows distribution.

## Independent launch preferences (owner clarification)

BlackChpok IDE exposes one small localized Startup section. The direct manual launch of blackchpok.exe uses a saved launch profile, default ALL: start BlackChpok Chain and BlackChpok Light Node if installed and eligible, in addition to BlackChpok IDE. The other profiles are CHAIN_ONLY (IDE + Chain) and IDE_ONLY (IDE alone, proposed convenience mode). Starting an already-running component means authenticated attachment/status, not a duplicate instance or restart. The selection applies on the next manual IDE launch; changing it must not terminate existing services. Each executable still starts independently when launched directly.

Windows autostart is separate, with three independently consented controls:
- BlackChpok IDE (desktop startup at user login).
- BlackChpok Chain (native service at boot where authorized and compatible with signer policy; otherwise explicit user-login startup).
- BlackChpok Light Node (native service at boot where authorized; otherwise explicit user-login startup).

Proposed clean-install default: Windows autostart off for each role until the user enables it during setup or in settings. The default ALL profile governs manual IDE launch only; it does not register Windows startup entries. When Windows starts IDE through its registered startup entry, use an explicit startup invocation mode that suppresses the manual companion-launch profile. The native registration for each other role alone determines its Windows autostart. Thus disabling Chain or Light Node Windows autostart is not defeated by IDE Windows autostart. Startup invocation mode is lifecycle metadata, not authentication or authorization. Existing independently running services remain available. No duplicate process when manual launch and Windows launch race; each service owns its exclusive lease before opening data or keys. Do not kill unknown processes or infer authorization from a port.

Use direct installed executable paths, fixed typed arguments and platform startup APIs, no BAT/CMD, shell launcher, PATH search or user-supplied command execution. Verify target path and expected installed artifact identity; missing, incompatible or unapproved executables report clear localized status without blocking IDE or silently installing/downloading anything. No repeated spawn loop. Service startup observes explicit configuration, locked-key and testnet/production gates; it cannot silently unlock a wallet, activate a genesis, emit unauthorized votes or mint tokens. Closing IDE does not stop Chain or Light Node. Stop/disable/uninstall controls remain explicit; disabling Windows startup affects future boots, not the current running process.

BlackChpok Preferences automatically saves the manual launch profile only when changed. The Windows startup settings must reflect actual OS registration, not merely persisted UI checkboxes. Update registration only on explicit user action, verify the result, show any permission/conflict/error and preserve the last confirmed effective state. No timer-based preference writes, background re-registration, or silent elevation. Standalone installation of Chain or Light Node offers its own equivalent startup control without requiring IDE. Linux/macOS native lifecycle design remains open.

Acceptance before exposing functional controls: test all 3 manual profiles and all 8 combinations of Windows startup flags, manual vs OS launch, existing/missing/untrusted binaries, simultaneous startups, singleton collisions, permission denial, external startup changes, persistence and no idle writes, locked signer, and IDE shutdown/crash independence. Verify native service/desktop startup on Windows. No startup registration, executable launch or production action is authorized by this documentation change.

Historical source review: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, first 85 lines of blackchpok_ide/chain_supervisor.py (bounded restart, safe attachment, health is diagnostic), chain_process.py (process-lifetime lease), and light_node/blackchpok_light/singleton.py (cooperative host lease). Reuse the useful lifecycle and exclusivity lessons; reject the old inherited parent-pipe termination coupling and IDE-hosted child entrypoint for these independent native binaries. Full relevant implementation/test review remains required when coding the adapters.

## Strict per-host role exclusivity (owner decision)

A PC may run at most one BlackChpok IDE, one BlackChpok Chain and one BlackChpok Light Node concurrently. All three may coexist, each with independent direct launch and independently consented OS autostart. No extra instance per user, profile, wallet, network, installation path, session or release version. Duplicate starts must not open another live profile, initialize another identity, claim another reward or take over a signer. Exit or attach to authenticated status; future IDE foregrounding requires safe IPC. Distinguish an existing lease from access denial or conflicting objects. Fail closed on lease failure.

Windows: stable role-specific named mutexes in the Global kernel namespace. Atomically create and reject an existing object, retain the non-inheritable handle for the process lifetime. Default OS DACL; access denied is refusal, not permission to create a session-local fallback. No polling, disk writes, PID files, port fallback, killing processes or new dependencies. Acquire before mutable profiles, keys, network or companion launch. Kernel closes process handles on crash; ledger and signer recovery are still required. Named-object precreation can deny startup. Modified clients, local administrators, VMs/containers and distinct OS boots are outside the cooperative singleton guarantee. This is not hardware attestation or Sybil resistance. No invasive fingerprinting. Preserve independent ledger and signer locks.

Implemented-unverified Windows adapter src/blackchpok_host_lease.rs and IDE entrypoint guard. Chain and Light Node fixed role names are defined but their binaries and integrations remain pending. The only unsafe-code exception in the IDE crate is the narrow OS adapter; other modules retain deny(unsafe_code). Duplicate IDE exits with a diagnostic; foregrounding is pending. Linux/macOS host-wide locking remains to be designed and tested. No universal enforcement claim.

Acceptance: native build, concurrent starts from different directories/users/sessions, service vs desktop, access denied and conflicting object, crash/reboot, zero lease disk writes, three roles concurrently, autostart/manual race and release upgrade. Three Windows tests authored, not run. Official references: https://learn.microsoft.com/windows/win32/termserv/kernel-object-namespaces and https://learn.microsoft.com/windows/win32/api/synchapi/nf-synchapi-createmutexw. Historical complete singleton.py, chain_process.py and wallet_process_lock.py at STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8 establish useful lifetime/data lease patterns; no inherited port or per-directory-only singleton.

## Simultaneous three-platform delivery — owner decision

Windows, Linux and macOS are mandatory concurrent targets for all three native roles. Shared Rust protocol and business rules, OS-specific narrow adapters. Windows x86_64, Linux x86_64 and macOS Intel/Apple Silicon CI first; optional other CPU architectures require separate evidence. Linux/macOS native executable names follow the corresponding Windows stems without .exe; packaging/service/host-lease design and physical acceptance pending. No paid signing/notarization account or public release authorized. See [crypto/platform gate](blackchpok_crypto.md).

## Discovery participation across the ecosystem — owner decision

All three independent desktop roles support peer discovery even when installed or running alone. The Chain networking layer participates without storing discovery data in finalized blocks. IDE has its own authorized discovery capability, with optional reuse of a local shared service where available; no dependency on local Chain or Light Node. Future Android/iOS apps use the same shared protocol and resource-aware client role, not additional mandatory desktop binaries. See [Discovery](blackchpok_discovery.md). Mobile and desktop discovery implementations and platform acceptance remain pending.

Discovery transport scope is Internet-only on all three desktop platforms, with no local radio/LAN discovery adapters. Future mobile Internet clients remain separate future scope. See [approved channel matrix](blackchpok_discovery.md). No mandatory third-party hosting/relay account, no paid fallback.

Windows ARM64 is included in the mandatory native desktop targets for all three products, not an emulated x64 release. Use the same protocol, crypto, Discovery and security contracts with architecture-specific runtime acceleration only when verified. Linux ARM64 is now mandatory; no production ARM builds or GPU/NPU performance claims. See [platform verification](blackchpok_crypto.md).

Broader OS/CPU coverage is owner-approved. Native matrix includes Linux ARM64; alternative Linux architectures, musl and BSD/Unix have separate source-only portability gates. Native role binaries and physical/service/crypto acceptance remain separate. See [platform policy](blackchpok_platforms.md).

## Integrated review testnet milestone (2026-12-26)

The isolated TLS review test `blackchpok_tls_integrated_testnet_two_blocks_durable_signers_and_readonly_replay` is the first combined vertical-slice gate for native TLS, durable signer scheduling, two consecutive nonempty synthetic blocks, exact replay and an independent non-signing archive consumer. Run from the repository root with `cargo +1.88.0 test --manifest-path review/blackchpok_tls_probe/Cargo.toml --locked blackchpok_tls_integrated_testnet_two_blocks_durable_signers_and_readonly_replay -- --nocapture`; the existing six-target TLS matrix runs it in both profiles. Pending CI; not a user-facing executable or deployed testnet. Proposal/certificate transfer is fixture-controlled, and independent freshness, separate process launch and production acceptance remain open. The observer is a read-only consumer model, not yet BlackChpok Light Node or BlackChpok Explorer. No change to economic decisions or release authority.

### Verified public proof exchange

BlackChpok Public Archive is the shared isolated verification boundary for future BlackChpok Explorer and BlackChpok Light Node. It receives a versioned bounded proposal/prevote/precommit bundle, independently verifies both quorums and re-executes operations through the existing archive. Local balance queries include the accepted archive identity; they do not prove network freshness or a standalone Merkle proof. The expanded integrated review scenario sends proof bundles over a dedicated mutual TLS loopback connection, rejects tampered/replayed bundles and recovers the observer from an exact independent floor. No deployed endpoint or standalone process yet; native CI and independent security/legal acceptance remain required.

### Authenticated proposal exchange

BlackChpok Proposal Exchange encodes a bounded signed proposal and optional earlier prevote certificate. The integrated review mesh sends these frames over separate mutual TLS channels; each validator verifies against its current local parent/round and then reserves through the existing durable scheduler. Fixed-header validation is not consensus authorization. Current test harness owns ephemeral connection setup and process orchestration; no live endpoints or independent executable release yet.

### Independent native archive review process

The feature-gated `blackchpok_archive_review` executable is an offline development verifier, not an installed fourth role or public service. It accepts only explicit commands:

- `initialize CONFIG CONFIG_SHA384 ARCHIVE ANCHOR` — explicitly provision an empty review archive using trusted public genesis.
- `ingest CONFIG CONFIG_SHA384 ARCHIVE ANCHOR HEIGHT RECORD_SHA384 BUNDLE` — exact-floor reopen, verify both phase certificates and operations, retain one successor.
- `balance CONFIG CONFIG_SHA384 ARCHIVE ANCHOR HEIGHT RECORD_SHA384 ASSET ACCOUNT` — exact-floor reopen and read verified local balance. Asset is `native` or lowercase 32-byte creator hex followed by colon and decimal nonce; account is lowercase 32-byte hex. Digests are lowercase 48-byte hex.

Build: `cargo +1.88.0 build --manifest-path crypto/Cargo.toml --locked --features chain-admission --bin blackchpok_archive_review`. Config binary v1: NUL-terminated ASCII domain BLACKCHPOK:ARCHIVE-REVIEW:GENESIS:v1, network 32 bytes, epoch BE u64, genesis parent 48 bytes, decimals u8, assets/balances/actors BE u32 each, validator and actor-pin counts BE u16 each, then separate ID-sorted entries (32-byte ID, 1952-byte raw public ML-DSA-65 key). Exact independently supplied config hash is mandatory; no private keys. Existing trusted directories and independent externally retained floor required, not extracted from local latest filenames. Successful response HEAD has height, block hash, state hash, record hash; balance response has amount, symbol, decimals, max issuance, lifetime issued, burned, mintable 0/1 or unknown. Error code 2 arguments, 3 input/genesis, 4 archive/verification, 5 output. Nonzero result does not establish whether a storage mutation occurred; reconcile independent freshness. Test harness uses synthetic keys and independent child invocations. Pending native CI; no release, live network or automatic installation.

### Exact recovery and bounded pipe ingestion

Use `ingest-stdin CONFIG CONFIG_SHA384 ARCHIVE ANCHOR HEIGHT RECORD_SHA384` with exactly one encoded public proof bundle followed by EOF. A supervising host must bound child lifetime and close stdin; it must not retry uncertain commits. Public observer now rejects any retained height or digest differing from the independently selected exact receipt; the underlying general recovery authority still supports a minimum floor for other callers. On Unix provision each archive and anchor directory with mode 0700. Native TLS CI builds the independent review child with the separate crypto lock and forwards real TLS-received proof frames to it through a supervised local pipe; rejects tampering and replay and checks the reopened balances. TLS sockets remain owned by the isolated test harness, not the child. No direct interprocess TLS, installed role, or production release. New CI pending.

### Independent synthetic validator processes

`blackchpok_validator_review` is a feature-gated two-block development tool, not BlackChpok Chain or a production signer. The existing platform integration test launches three native children with isolated archive, archive anchor, signer anchor and three phase roots. Each child creates its own ephemeral ML-DSA-65 key; only public keys, signed proposals, votes and exact retained floor receipts leave the process. Local supervised pipes carry bounded length-prefixed messages, with exact floor acknowledgments before signing. No key persistence, Internet listener, production genesis, or direct TLS socket ownership. Test command: `cargo +1.88.0 test --manifest-path crypto/Cargo.toml --locked --features chain-admission --test blackchpok_archive_process blackchpok_independent_validator_processes_finalize_two_blocks_without_key_export -- --nocapture`. Native CI pending. Never use these review keys or the fixture supervisor for live network trust.

### Independent validator TLS sockets

The isolated TLS matrix additionally runs `blackchpok_tls_independent_validator_processes_finalize_two_blocks`. Three native child invocations of the same test executable own separate TLS sockets, ephemeral transport/signing identities and private phase/archive roots; the parent supplies exact public pins through private fixture paths and orchestrates the same bounded two-block scenario as the independent pipe test. Only loopback and trusted supervisor commands are supported; the ignored child entry is not a standalone product or public listener. No autonomous peer mesh, persistent signer key or production acceptance. New CI pending.

### Direct validator peer data plane

The isolated test `blackchpok_tls_direct_validator_mesh_without_vote_relay` starts three independent native TLS child processes with a direct two-peer connection per process. A trusted fixture supplies exact public pins, public genesis, signed transactions and floor acknowledgments; proposals and votes travel directly between validators, which independently construct both quorum certificates and retain blocks. The fixture compares their final evidence through a non-signing observer. Fixed synthetic round-zero scheduling, loopback only, temporary keys; no autonomous Internet discovery, persistent key or production role. Native CI pending.

### Direct mesh connection ordering and quorum-loss review

The isolated peer mesh now uses a distinct loopback listener for each incoming edge rather than inferring peer identity from accept order. The regression forces reversed arrival order, retains exact public pins and tests a controlled participant stop after block 1. With only two of four configured validators the review must stop without a second committed block, then recover all exact prior archive receipts. No change to quorum or production listener design. Pending native CI.

### Reconnect and independent consumer convergence

The review test `blackchpok_tls_direct_mesh_reconnects_and_exports_to_independent_archive` closes the entire peer data plane after the first committed block, performs new full mutually pinned handshakes against unchanged provisioned endpoints, preserves exact signer floors and completes a second block. Mandatory TLS CI supplies the independent archive executable; it ingests mesh-produced proof bundles and checks the independently verified head and balances, rejecting corruption and replay. The supervisor deliberately coordinates the barrier and retains the external floor in memory. This does not implement autonomous reconnection during consensus, actual BlackChpok Light Node/BlackChpok Chain installation, public discovery or a production freshness authority. Native CI pending.
