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
| BlackChpok Light Node | blackchpok_light_node.exe | Independent headless proof verification, bounded public cache and authorized P2P transfer |

One application binary per role per target OS/architecture. Windows release layout places the three executable files directly in the application root with the shared languages directory. Users start each executable directly, with no .bat/.cmd or mandatory script launcher; autostart targets the native executable itself. The main binary is named blackchpok.exe by explicit owner decision, while the product name remains BlackChpok IDE. Cargo's existing IDE bin target is renamed blackchpok; Chain and Light Node targets are pending implementation. Native OS packaging, language data and local data files may accompany executables; no claim of a dependency-free static binary. Linux/macOS launch and packaging details are deferred for separate platform design; independent roles remain mandatory. Separate Cargo binary/package targets and dependency closures; no graphical backend, AI runtime, Python interpreter, Rust compiler or GPU needed on a deployed light node. BlackChpok Chain does not link the IDE renderer. BlackChpok IDE does not link the authoritative consensus/ledger engine or open its live database. Share only first-party protocol, bounded codecs, verification and other appropriate common libraries, not duplicated authority. Separate profiles, least privilege, OS-managed exclusive ownership and safe lifecycle. Closing/crashing/updating IDE cannot stop or corrupt either service. Light Node runs without IDE or a local Chain process. Chain can run without either. No fourth required user-PC executable for the website; public Web Node functionality in prior designs is superseded for initial scope by a read-only exporter/cache interface. A separate online validator or relay is not silently introduced.

## BlackChpok Secure API

Working name for versioned first-party control/data interface, not an invented cryptographic protocol. BlackChpok Chain is the authority and enforces every operation; BlackChpok IDE is a presentation/client boundary. Prefer local OS-authenticated IPC (Windows named pipes with restricted ACLs and local-only policy, Unix-domain sockets with restricted permissions and peer credentials where available); no exposed administrative listener by default. Separate remote authenticated peer/data interface from administrative IPC. Any future remote owner API requires explicit opt-in, vetted authenticated encrypted transport, role and transaction binding, rate limits and independent review. Use audited/system crypto providers for post-quantum identity/transport where applicable; fail closed when required provider is unavailable. Do not implement custom primitives or unaudited handshake.

- Public: bounded status, finalized headers, proofs and public explorer projection; no private user metadata.
- MEMBER: verified wallet/account proof, scoped revocable short-lived session, own account views and explicitly authorized signed operations. No trust in local UI role flag, machine identity, health response or publisher token.
- OWNER: independent chain-side proof of designated owner authority, scoped live session and step-up/operation-bound approval for sensitive changes. No hidden bypass, static password, hardcoded legacy key, arbitrary command execution or authority to bypass consensus/cap. Cabinet hidden or locked until authorized; hiding UI is not the security boundary.
- Bound message lengths, concurrency, request deadlines, version/network IDs, replay protection, validated inputs, cancellation and typed responses. Separate keys for peer service, wallet/account, validator signer, and website publisher; never export private keys to IDE logs, web cache or API responses. Authentication is not blanket spending permission. No administrative action through the public website.
- When Chain is unavailable, IDE remains usable as an IDE; cabinet may show explicitly labeled last verified read-only state where available, privileged operations fail closed. No phantom success or automatic authorization from a cache.

## Website: BlackChpok Explorer only

Existing public origin https://blackchpok.pages.dev/. Preserve existing site, styles, informational pages and accepted deployment; do not make it a consensus node, wallet, peer discovery requirement or owner control endpoint. Its chain role is read-only explorer plus retained public block cache. No fourth installed binary, no website-hosted validator. Old signed Ed25519 feed is historical reference only, not a new PQ protocol.

BlackChpok Chain publishes a bounded allowlisted projection of finalized public blocks/headers, selected public transactions or aggregates, network ID, finalized height/hash, monotonically advancing sequence and observation time; independently authenticated manifest/proof and scoped publisher credential. Exact schema, retention and hosting budget must be verified before deployment. No raw private ledger, IPs, keys, account credentials, private cabinet data or signing authority. Website verifies network binding, authorization, signatures/proofs and nonregression before atomically accepting an update; a successful upload never establishes consensus.

When owner PC is online and Chain has a new verified finalized state, automatically publish changes/catch up. On reconnect retry changed/pending publication with bounded backoff, no continuous rewriting identical cached block data. Optional bounded freshness/availability signals are separate from block-data writes and cannot claim finality. When offline, retain last verified public cache, show last verified height/time and clearly label historical/stale/unknown connectivity rather than claiming current balances or online status. No stale-as-live fallback, fake transactions, deletion of historical data solely due to freshness expiry, or requirement that Chain reach website before finalizing. Future independent validators/publishers require approved nonconflicting authority and antirollback rules. Cache is not full disaster backup. No changes to site repository, hosting, credentials or deployment in this documentation slice.

## BlackChpok Light Node: old hardware and autonomous operation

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
