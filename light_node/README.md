# BlackChpok Light Node 0.1.2 — independent prototype

**Licensing and identity / Ліцензія та ідентичність:** first-party code is covered by [BCCL-1.0](../LICENSE) ([UA](../LICENSE_UA.md)); third-party rights remain separate. Commercial use requires separate written permission. See [commercial licensing](../COMMERCIAL_LICENSE.md), [name register](../docs/NAME_REGISTER.md) and [IP transition audit](../docs/IP_DEPENDENCY_TRANSITION.md). This is not a trademark registration, independent distribution clearance or production authorization.

[Master roadmap and readiness register (UA)](../docs/MASTER_ROADMAP.md).

A separate command-line package for a CPU-only computer. No IDE, model
runtime, CUDA, GPU or wallet software is required. The first implementation
responds to fresh Ed25519 reachability challenges and measures observed
round-trip latency. It does **not** join live consensus, relay traffic,
validate headers or earn CHPOK yet. A bounded dual-stack (IPv4 + IPv6) DHT
discovery experiment is available, with a separate test info hash.

## Planned architecture — old hardware / старе обладнання

The existing Python prototype remains the active implementation until the
dependency-closed Rust replacement passes exact functional, security,
platform and performance acceptance. No Rust service or new supported
minimum specification is implemented by this note. The IDE, Chain and
Light Node stay independently packaged. The future headless Rust service
does not require an installed Python interpreter, GPU or Rust compiler;
an optional Python dashboard may remain, using a bounded local API.

| Profile | Host target | Node RSS target |
|---|---|---|
| Ultra Light (headless, Linux first) | 1 core, 512 MiB–1 GiB RAM | 10–30 MiB |
| Standard | 2 cores, 2 GiB RAM | 30–80 MiB |
| Advanced | 4+ cores, 4+ GiB RAM | 80–200 MiB |

These are engineering goals only. One core, adjustable peer/queue/cache
and storage budgets, same authenticated protocol, no automatic reward or
public announcement. Idle CPU target below 1% of one logical core; actual
RSS/CPU, disk, network, latency and crash/restart under load need physical
tests. No mandatory AVX/AVX2/AVX-512; baseline CPU/ABI and runtime SIMD
detection must match the tested target. Separate Windows/Linux/macOS builds;
evaluate Linux i686, ARMv7/arm64 and ARMv6 only with supported dependencies,
security-maintained OS and real hardware. Windows 7/8.1/XP/Vista are not
production targets; Windows 10 requires applicable security coverage.
No unsupported crypto pin for compatibility. Upstream cryptography 49.0.0
removed 32-bit Windows and Intel macOS support; the current Python requirement
does not guarantee either. See [upstream changelog](https://cryptography.io/en/51.0.1/changelog/),
[Rust targets](https://doc.rust-lang.org/stable/rustc/platform-support.html)
and the master roadmap. Preserve service identity and wallet data, recovery
and existing safe launchers. No change to live network/financial policy.

## Windows: окрема папка / standalone folder

Скопіюйте **лише папку `light_node`** на інший ПК. IDE, її userdata,
моделі та CUDA не потрібні. Не копіюйте `.venv` зі старого комп'ютера.
Потрібен підтримуваний Python 3.10+ і сумісний бінарний пакет cryptography.

1. Двічі натисніть `start_light_node.bat`.
2. Підтвердьте встановлення єдиної прямої залежності при першому запуску.
3. Нода працює у консольному вікні; Ctrl+C зупиняє її.

The launcher creates a separate `.venv` in this folder. Initial setup needs
Internet access to PyPI; later starts do not install anything if the dependency
check succeeds. No IDE environment or administrator rights are required.
No automatic public announcements, payouts or Windows autostart.

    start_light_node.bat --setup
    start_light_node.bat --check
    start_light_node.bat --status

The first service start creates a service-only identity at
`%LOCALAPPDATA%\BlackChpokLightNode\service.key`, outside both source folders.
Subsequent starts reuse it. If the profile exists but its key is missing or
invalid, startup refuses; restore the original key from a private backup,
never silently regenerate it. Protect the user profile with Windows ACLs.
Do not copy keys to other machines to create duplicate identities.

Default listening is local loopback (127.0.0.1:39931). For an explicitly
selected private LAN address, after setup use the local Python executable:

    .venv\Scripts\python.exe -I launch_light_node.py start --host YOUR_PRIVATE_LAN_IP

Do not configure public port forwarding. Old hardware is a target, not a
measured minimum specification: unsupported Windows versions, 32-bit CPUs
and unavailable binary wheels may prevent setup. No GPU is necessary.

## Linux / macOS

Copy only the same source folder. From inside it:

    sh start_light_node.sh

For explicit preparation or diagnostics:

    sh start_light_node.sh --setup
    sh start_light_node.sh --check
    sh start_light_node.sh --status

No sudo is used. If venv is missing, install it using the OS package manager
first. A fresh local environment is needed on each OS/architecture.

The profile is separate under the user's OS data directory. `--data-dir`
selects a different private profile explicitly (use a new nonexisting folder).
Keep the program and profile separate.

## Portable distribution / Переносний дистрибутив

Build one source archive (Python standard library only):

    python package_standalone.py --output BlackChpok-LightNode.zip

Extract it and copy the resulting `light_node` folder to another machine.
It contains both launchers and all node sources, but no Python runtime,
virtual environment or private keys. GitHub Actions builds the same archive
and tests the extracted folder on Windows, Linux and macOS. The archive is
platform-neutral source, not a universal executable. ARM/32-bit/legacy OS
support depends on compatible Python and cryptography wheels.

## Local trial

Use a supported Python 3.10+ installation and a compatible cryptography
build for the OS and CPU architecture. Windows, Linux and macOS are targets;
old operating systems and 32-bit builds require compatibility testing.
Create a dedicated virtual environment if desired. From this directory:

    python -m pip install .
    python -m blackchpok_light forecast --minted-micro 1000001000560 --nodes 1000
    python -m blackchpok_light status

For a LAN trial, create a private local directory outside the repository,
and replace PATH_TO_PRIVATE_KEY below with a new file in that directory:

    python -m blackchpok_light init --key PATH_TO_PRIVATE_KEY
    python -m blackchpok_light serve --key PATH_TO_PRIVATE_KEY

In another terminal use the public identity printed by init or serve:

    python -m blackchpok_light probe --public SERVICE_PUBLIC_HEX --watch

The service also holds a fixed exclusive loopback port 39932 for its lifetime, blocking cooperating duplicate instances across installation paths and OS users within one network namespace. This is not hardware attestation and cannot prevent modified clients or VMs.

The server binds to loopback unless an explicit private LAN interface is selected
with --host. Wildcard, multicast and public listener addresses are refused.
For a two-PC test use the actual private LAN address on serve and probe.
Private binding does not guarantee firewall, VPN or router isolation.
Each peer observation shares a deadline across DNS, address attempts and I/O.
If an OS DNS request hangs, the caller times out and no replacement resolver
thread is started until the first one retires. This is not OS DNS cancellation.
Do not publish the prototype on the Internet. It is sequential and bounded,
not a production denial-of-service-resistant service. The signed response
authenticates the pinned service key, not a secure encrypted channel or a
complete minute of service. The service-only signing key is stored as raw
bytes; on Windows protect the private directory with filesystem ACLs.
Never reuse MEMBER, OWNER or wallet recovery credentials for this identity.
The key cannot be used by this client to spend or mint CHPOK.

## Proposed economics, not live policy

The lifetime issuance cap remains 21,000,000 CHPOK, inclusive of historical
issuance (burns do not replenish capacity). Given cumulative minted
1,000,001.000560 CHPOK, the remaining 19,999,998.999440 is partitioned into:
70% compute, 20% light, 10% unissued long-term reserve. The proposed compute
and light pools use a flat 20 protocol-year schedule (7,300 days, 10,512,000
finalized minutes). Integer cumulative floor differences bound every minute
without drift. Only verified unique qualifying nodes would share each light
minute budget, capped at 1,000 micro-CHPOK per node per minute. Unused or
rounded-off allocations stay unissued; no automatic release of the reserve.
Actual payouts and eligibility are not implemented. A wall clock, local
counter, public key, or successful reachability response is not an emission
authorization. No automatic minting after the schedule.

## Required before network deployment

- Independent verified peer discovery and signed capabilities; NAT traversal
  and constrained relay with authentication, consent, quotas and abuse control.
- Header/finality proof validation and bounded persistent synchronization.
- Randomly assigned independent observers; verified minute intervals and
  useful relay receipts, anti-replay, Sybil resistance and collusion controls.
  Distinct keys or IP addresses alone do not prove independent operators.
- Consensus-defined time, canonical reward rules, integer compute accounting,
  batch settlement with uniqueness and lifetime-cap verification, plus
  explicit governance authorization of the monetary policy.
- Service installation, crash restart, resource measurements and 24/7
  cross-platform testing on actual old computers. A 32-bit or unsupported OS
  may need a different build or runtime; no minimum RAM claim is measured.
- Two physically independent machines and distinct networks must demonstrate
  peer discovery, reconnection, useful service, rejection of fake receipts
  and agreement on the resulting finalized balance before public payouts.

## Discovery, link diagnostics and wallet cabinet

    python -m blackchpok_light discover
    python -m blackchpok_light benchmark --host LAN_PEER_IP --public SERVICE_PUBLIC_HEX
    python -m blackchpok_light wallet --key PATH_TO_PRIVATE_WALLET_PEM
    python -m blackchpok_light status

The discovery command queries public Mainline DHT bootstrap routers using a
distinct experimental Light Node info hash. It runs independent bounded scans
over IPv4 and IPv6 (BEP-5 + BEP-32), correlates get_peers replies with source
endpoint and transaction ID, limits parser depth and packet count, and treats
discovered addresses only as untrusted candidate hints.
Publishing an endpoint requires explicit --announce. It may reveal a public
IP/port to third parties; this does not establish external TCP reachability.
No automatically discovered peer is trusted or dialed by the CLI.
The implementation is dual-stack, stateless, not a persistent Kademlia routing
node; discovery is not a guarantee of worldwide connectivity.
The prototype still must not be exposed to the public internet. Real global
deployment needs signed peer records, encrypted transport, authenticated
relays, NAT traversal, and controlled cross-network testing.

The bounded benchmark measures median round-trip latency, variation, success
rate and observed throughput for a signed 64 KiB download from a pinned
peer. It is not a full internet speed test, independent service attestation,
or proof of relay bandwidth. No reward is authorized.

The optional local Tk cabinet creates an encrypted PKCS#8 Ed25519 spending
key, opens it with a password, copies the canonical address, and signs a
review-only transfer intent. Keep the encrypted key file backed up separately
and protect the containing directory. Tk must be available on the host.
The separate service key is never used for spending. Neither an actual
balance nor a broadcast-capable transfer is available before production
consensus and verified wallet RPC exist. The draft domain is intentionally
incompatible with live transactions. A password or key file lost without a
backup cannot be recovered by this prototype.

## Encrypted wallet backup and restore (implementation, acceptance pending)

The wallet cabinet offers Backup and Restore. Headless usage:

    python -m blackchpok_light wallet-backup --source WALLET.pem --destination BACKUP.pem
    python -m blackchpok_light wallet-restore --source BACKUP.pem --destination RESTORED.pem --expected-address CHPOK_ADDRESS

Both require a local interactive password, validate the Ed25519 identity and copy
the exact encrypted bytes. Existing destination files are never replaced.
Choose private trusted directories; the filesystem must support exclusive hard-link
publication. No plaintext fallback, service-key conversion, live transfer,
reward or network activation is added. Cross-platform runtime tests are pending.

## Pinned peer monitoring and economic simulation (acceptance pending)

    python -m blackchpok_light probe --host LAN_PEER_IP --public SERVICE_PUBLIC_HEX --watch --interval 60 --retry-interval 5 --samples 10
    python -m blackchpok_light status --check-lease
    python -m blackchpok_light simulate --minted-micro 1000000000000 --start-minute 0 --minutes 1440 --nodes 100

Monitoring reconnects to the same pinned endpoint. Failed observations retry
with bounded exponential backoff up to the normal interval. Use zero samples
for continuous monitoring. Each successful observation is a fresh signature,
not an authenticated service-duration or reward receipt. The optional lease
check reports only whether the local guard port is available at that instant.
An offline signed review draft can be checked with

    python -m blackchpok_light verify-draft --file DRAFT.json

The verifier checks the exact review-only domain, sender address, integer
amount and Ed25519 signature; success grants no balance or broadcast authority.

The exact integer simulation models a hypothetical constant participant count;
it does not issue CHPOK or validate identities. Runtime and physical network
acceptance remain pending.

Host singleton enforcement is cooperative, not Sybil resistance.
No hardware fingerprint, IP address, or local process count can establish
unique physical machines on a permissionless network. A separate independently
audited identity-admission and minute-settlement policy is required.

## Changes in 0.1.1 (this branch)

- `status` command: local process/host diagnostics (stdlib only).
- `serve` now emits version, process sample and host load at startup.
- Stronger singleton error message; cooperative single-instance behaviour unchanged.
- Wallet cabinet: bilingual UA/EN labels, clearer password rules, explicit backup warning after create.
- Version flag and richer structured JSON status emission.
- **Dual-stack DHT (IPv4 + IPv6)**: BEP-32 `nodes6` / 18-byte peer values, separate family counters, `getaddrinfo` bootstrap resolution.
- All reward / activation flags remain false. No consensus or spending authority added.

## Reward destination review (offline prototype)

The service and spending key are separate. The Chain creates an exact
short-lived review challenge containing the service public key and wallet
address. On Light Node, explicitly inspect and sign it with both keys:

    python -I launch_light_node.py reward-bind --challenge CHALLENGE.json --service-key SERVICE.key --wallet-key WALLET.pem --output PROOF.json

Use the local environment Python. The spending password is requested
interactively, never sent to Chain. The Chain verifies both signatures and
the independently retained challenge against a supplied review minute.
No persistent enrollment, anti-Sybil proof, reward eligibility or minting.

## Open the independent wallet cabinet

Windows: double-click `start_wallet.bat` (or run `start_light_node.bat --wallet`).
Linux/macOS: `sh start_wallet.sh`. The optional Tk GUI requires a Python
installation with Tk and a graphical desktop; the headless node does not.
The default wallet lives in a separate private BlackChpokLightWallet user
profile. It is never generated automatically. The cabinet can copy the
service ID and import an offline reward-address challenge, ask for explicit
confirmation and export a signed proof. No live balance or reward is claimed.

## Private mesh directory (DHT routing foundation)

Light Node can now serve a bounded signed contact directory with XOR-distance
lookup (Kademlia-style). Start explicitly with `launch_light_node.py start
--mesh-scope HEX64 --host PRIVATE_LAN_IP`. Create a signed advertisement
using `mesh-contact --key SERVICE.key --scope HEX64 --host PRIVATE_LAN_IP
--port 39931 --role directory --output CONTACT.json`. Publish to a pinned
peer with `mesh-publish --host DIRECTORY_IP --port 39931 --public DIRECTORY_PUBLIC
--scope HEX64 --contact CONTACT.json`. Query nearest contacts via `mesh-find
--host DIRECTORY_IP --port 39931 --public DIRECTORY_PUBLIC --scope HEX64
--target TARGET_PUBLIC`. Use the local environment Python.

Only private/loopback endpoints, signed expiring hints, 256 records and at most
eight results per request. No automatic dialing, routing-table persistence,
iterative multi-hop lookup, open relay, or verified chain state exchange yet.
The reward design must measure independently verified useful routing and
verified blockchain-data delivery, not mere uptime or signed reachability.
Existing observation allocation is a simulation only and never pays coins.

## Public checkpoint distribution primitive

Optionally start the private mesh directory with `--public-checkpoint FILE
--checkpoint-sha256 EXPECTED_HEX`. Select only explicitly public Chain data
and obtain the expected digest independently from a trusted verifier. The
node caches at most 64 KiB in memory; no remote upload or arbitrary file read.
Both independent clients can use `checkpoint-fetch --host IP --port 39931
--public NODE_PUBLIC --scope HEX64 --sha256 EXPECTED_HEX --output FILE`.
The response is signed against the fresh request nonce, scope and digest;
receivers verify exact content and publish without overwriting existing files.
This supports testing data distribution, not finality, ledger synchronization,
transaction broadcast or reward eligibility. Keep wallet/private files out.

### Multi-hop private mesh lookup

Both Chain and Light Node support `mesh-lookup --scope HEX64 --target HEX64
--roster FILE --seed PUBLIC_KEY`. The operator's local JSON roster contains
`{"admitted":[{"public":"HEX64","host":"127.0.0.1","port":39931}]}`.
Only exact approved key/IP/port triples are dialed; signed advertisements of
other endpoints remain hints. Up to 16 queries and a shared 15-second budget,
sequential XOR-priority lookup, cancellation between requests and no background
threads. Private numeric endpoints only. This is not full global DHT admission.

### Proof of public-data delivery (review only)

The shared service_review API uses a unique independently retained challenge
(scope, minute, provider, recipient, approved hash and size), a signed
checkpoint response and a separate recipient acknowledgement. Its bounded
batch review rejects duplicate deliveries and reports verified bytes. It does
not prove finalized state, independent operators or actual payout eligibility.
Only public fixtures are permitted; no transaction/ledger writes.


## Portable candidate: installation, GUI and power-loss recovery / Переносима версія

- Windows: extract the ZIP, run `install_light_node.bat`, then `start_gui.bat` or `start_headless.bat`. Python 3.10+ is required; the installer can offer official Python 3.12 through winget if available. It never installs the IDE, GPU runtime or AI models.
- Linux/macOS: `sh install_light_node.sh`, then `sh start_gui.sh` or `sh start_headless.sh`. Python with venv is required; Tk/display is required only for GUI. No unattended sudo.
- Both modes use the same private profile and host singleton. To test on another LAN machine, explicitly configure an allowed private bind with `launch_light_node.py start --host <private-IP> --mesh-scope <64-hex-scope>` (or `gui` with the same flags) via the local venv Python. No automatic public exposure.
- Privacy policy supersedes persistent contact snapshots: peer IP/port hints are RAM-only, never written by the service; exact legacy disposable cache files are removed from the managed profile on start. No secure-erasure guarantee for old SSD blocks, backups or OS swap. The service key remains durable. Contacts must be rediscovered after restart. Public chain data and verified non-IP checkpoints may have separately bounded durable storage.
- Power failure loses volatile contacts; they expire and can be republished. Actual hardware/storage flush behavior cannot be guaranteed. Back up the separate private identity securely; never include keys, wallets or user profiles in a distribution ZIP. No automatic boot registration, public relay, production consensus, payouts or real transfers.
- Package: `python package_standalone.py --output BlackChpok-LightNode.zip` (source ZIP, not a bundled interpreter). GitHub Actions uploads the ZIP after standalone tests pass. Recreate the local venv on the destination instead of copying it.

For repeatable LAN starts in either mode, copy `node_config.example.json` to `node_config.json` and set an explicit private bind IP and shared 64-hex scope. The actual config is excluded from the distribution; a missing file defaults to local loopback. Invalid settings fail closed. GUI resource readings are RAM/CPU process samples, not reward proofs. The installer does not register OS boot startup; after power returns, start the chosen mode again (BIOS power recovery is separate).

The optional **Windows 64-bit offline ZIP** is built in the standalone workflow using PyInstaller one-folder packaging. It contains its own interpreter and dependencies; unzip the complete folder, run `install_light_node.bat` to check, then use either start script. No installation or internet is needed on a compatible Windows host. The archive is unsigned and intended for test acceptance, not a trusted production release; verify the accompanying SHA-256, never bypass OS security warnings, and retain the full `_internal` directory. Windows 7/32-bit compatibility is not claimed. The native archive is published only after its runtime check, actual GUI smoke and process-kill recovery suite pass.

### Wallet first setup and privacy boundary
The desktop dashboard offers the separate encrypted wallet cabinet on first run; headless interactive default startup offers password-confirmed `wallet-setup`. Unattended operation never creates an unprotected spending key. A previously existing profile is not silently replaced; use explicit recovery or cabinet setup. No live balance, transfers, issuance or settlement are enabled. Ordinary discovery and lookup CLI diagnostics report counts, not remote addresses. Private LAN signed records and the direct TCP/UDP networking stack still expose IPs in RAM/on the wire; a machine administrator can inspect those. Do not use the public Mainline DHT experiment for private user discovery; global private rendezvous and multi-hop encrypted relay are separate unimplemented gates.

The shared `device_review.py` verifies signed, scoped, short-lived synthetic admission certificates from a pinned verifier. It does not collect hardware serials, verify a TPM, grant rewards or bind spending keys to a PC. The separate Chain test settlement API rehearses capped minute allocation only after verified delivery, wallet binding and distinct device assertions.

`relay_policy.py` is a RAM-only synthetic admission core for the five roadmap service classes: pinned issuer/peer, per-instance scoped signed tickets, expiry, sequence replay fence, bounded circuits/bytes and revocation. It does not forward sockets or implement encryption, DHT routing, private multi-hop or a public listener. The future authenticated transport must supply the verified peer identity, serialize policy calls and enforce rate/time limits before network deployment.

`transfer_review.py` is a shared signed, scope-bound synthetic transfer contract (fee, nonce, expiry, integer amount), deliberately incompatible with live transactions. The independent Chain's fixture ledger exercises debit/credit and restart-safe replay; no live balance or transfer is enabled in the cabinet.

`relay_envelope.py` provides an endpoint-only encrypted review frame for chat envelopes and session signals using ChaCha20-Poly1305, separate direction keys derived from a fresh established shared secret, authenticated scope/session/peer identities/type/sequence, replay rejection and bounded session quotas. No plaintext or endpoint IP is persisted by this component. The actual authenticated key establishment, transport integration and multi-hop privacy/PQ acceptance remain open; an old session must never be restored. This is not a live chat or network listener.

`hybrid_session.py` is a strict offline hybrid handshake candidate: actual X25519 + ML-KEM-768, independently pinned Ed25519 AND ML-DSA-65 identities, fresh signed offer/reply, both key confirmations, bounded expiry and one-shot ephemeral state. Unsupported cryptographic backends refuse the handshake without classical fallback. This is not hybrid TLS or a live network; identity provisioning, rate limits, protocol review and platform acceptance remain open. Actual-backend tests explicitly skip on unavailable primitives.

`rendezvous_review.py` adds a capability-addressed opaque rendezvous primitive: rotating 120-second HMAC-derived handles, encrypted fixed-size relay/circuit descriptors signed by the known publisher, a bounded RAM-only directory with per-publisher quotas, expiry and rollback refusal. No IP addresses or stable publisher identities appear in the published record. The directory's authenticated transport still sees the publisher, timing and lookup handle; this does not guarantee anonymity, traffic-analysis resistance or global DHT operation. A high-entropy invitation secret and independently known peer key are required. No network listener or automatic routing is added.

The CLI now supports `transfer-review-sign` for the separate synthetic ledger. It requires explicit scope, expected sender, recipient, amount, fee, nonce, issuance/expiry minutes, encrypted wallet key and an unused output file. The exact fields are displayed before an interactive confirmation and hidden password prompt. It never broadcasts or contacts a chain.

`review_wire.py` adds bounded length-prefixed canonical handshake messages and ciphertext frames on an already connected stream with caller deadlines and strict parsing. A socketpair regression exercises the real hybrid handshake, relay policy and encrypted endpoint message together without any public listener, dialing or network activation. The regression supplies synthetic authenticated relay admission; actual transport identity binding remains required.

`review_channel.py` owns an already connected stream, runs the strict hybrid handshake, requires encrypted responder readiness and closes on failure/expiry. `relay_bridge_review.py` forwards only a dedicated opaque chat/signal envelope between two explicitly pinned authenticated channels after ticket admission; no addresses, listener, dialer, generic proxy or content execution. A real socketpair test joins three independently authenticated hops through two relay instances and verifies unchanged end-to-end ciphertext at the destination. Actual WAN routing, traffic privacy, provisioning and production integration are not asserted.

### Stable storage policy
User transit content and peer endpoints remain RAM-only. Optional `start --public-cache-key PATH --mesh-scope HEX --checkpoint-sha256 HEX` enables only the locally approved public checkpoint cache; use `--public-checkpoint PATH` for the original verified bytes, or omit it to recover an exact independently pinned digest. The key file must contain an independently generated private 32-byte key. Cache writes alternate two authenticated encrypted slots, only when dirty and at least 60 seconds since the last successful write. No third staging file or plaintext cache; an interrupted inactive slot cannot overwrite the other slot. This is not secure physical erasure or finality verification. No user payload is admitted to this cache.

TPM is not required to start the independent service or own a wallet. The dashboard reports the software-identity route and settlement availability separately. Devices without independently verified hardware provenance may serve authorized jobs and use the existing-funds service payment contract once the canonical escrow/finality integration is available; they cannot automatically mint tokens. The service handles at most four simultaneous requests by default (hard ceiling eight), rejects excess sockets, retains no endpoint logs on handler failures and uses a synchronized bounded RAM directory.

### Owner-controlled recovery replicas
The optional recovery channel transfers owner-encrypted fragments up to 48 KiB, with opaque handles, exact generation/commitment checks and at most 600 seconds of RAM retention. Two explicitly selected distinct authenticated peer identities can acknowledge the same capsule; if one disappears, the owner can retrieve the exact pinned revision from the second and re-replicate it to a newly approved peer. No IP, disk spool, plaintext, spending key, automatic execution or reward is retained. The owner must retain the key and commitment durably; two peer acknowledgements do not establish physical independence or power-loss durability. The adapter currently uses caller-provisioned hybrid connected streams; WAN discovery, durable owner coordinator integration, failure-domain selection and live activation remain required.

### Public chain checkpoint failover
The service accepts an explicit `--recovery-roster PATH` with a JSON object `{"peers":[{"public":"...","host":"...","port":39931}]}` and up to four distinct pre-approved identities/endpoints. With a trusted `--mesh-scope` and `--checkpoint-sha256`, it tries local approved bytes, authenticated encrypted cache, then bounded signed peer retrieval. A broken cache is preserved and reported while approved public data can be recovered in RAM. No remote hint may add a dial target; no peer address is written to a managed cache. Pinned hash recovery is not permission to adopt a chain or proof of finality. The existing listener/endpoint restrictions are unchanged.

The recovery adapter can also be attached explicitly to the existing private service listener with an in-memory provisioned hybrid identity, independently approved owner keys and opaque route tokens. It accepts one recovery operation per authenticated connection; reconnect for the next operation. It is disabled by default, cannot bind a public interface, and has no generic filesystem API. Closing the service clears the RAM vault; idle expiry also runs without incoming requests. Automatic production key provisioning, owner checkpoint persistence, WAN routing and all-subagent integration are still open.
