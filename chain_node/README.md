# BlackChpok Chain — незалежний клієнт / standalone client

**Licensing and identity / Ліцензія та ідентичність:** first-party code is covered by [BCCL-1.0](../LICENSE) ([UA](../LICENSE_UA.md)); third-party rights remain separate. Commercial use requires separate written permission. See [commercial licensing](../COMMERCIAL_LICENSE.md), [name register](../docs/NAME_REGISTER.md) and [IP transition audit](../docs/IP_DEPENDENCY_TRANSITION.md). This is not a trademark registration, independent distribution clearance or production authorization.

Окремий процес блокчейну, без BlackChpokIDE, Tk, моделей, CUDA та GPU.
Спільне ядро реєстру, криптографії та RPC береться з одного канонічного
джерела, а не з незалежного форка.

## Переносна папка

У репозиторії виконайте:

    python chain_node/package_standalone.py --output BlackChpok-Chain.zip

Розпакуйте ZIP. Саме отримана папка `chain_node` містить всі потрібні
модулі; шаблон у репозиторії сам по собі не є готовим дистрибутивом.
Її можна перенести на інший ПК без решти репозиторію. CI формує та тестує ZIP.

- Windows: двічі натисніть `start_chain.bat`.
- Linux/macOS: `sh start_chain.sh`.
- Потрібен підтримуваний Python 3.10+, venv, сумісні бінарні залежності
  cryptography, argon2-cffi, keyring. Перший setup потребує Інтернету.
- Не переносіть .venv між системами; не копіюйте приватні ключі в дистрибутив.

Default start: loopback-only historical review at 127.0.0.1:39930.
No ledger initialization, mining, GPU work, or production authorization.
Ctrl+C stops the process. Separate launchers support --setup, --check, --status.
Explicit local CLI via the environment Python (Windows example):

    .venv\Scripts\python.exe -I launch_chain.py audit
    .venv\Scripts\python.exe -I launch_chain.py review --authenticated
    .venv\Scripts\python.exe -I launch_chain.py secure-status
    .venv\Scripts\python.exe -I launch_chain.py serve --authenticated

On Linux/macOS substitute .venv/bin/python. The explicit serve command
retains the original strict ledger audit, native credential and process
ownership gates; it is not production activation. Native keyring availability
depends on the OS and session. An unavailable keyring is not bypassed.

## Data and compatibility

The executable is independent; the existing canonical chain profile on the
same OS account intentionally remains unchanged:
Windows ~/AppData/Roaming/BlackChpokIDE/chain, other platforms
~/.local/share/BlackChpokIDE/chain (legacy location).
The profile name is historical, not a requirement to install the IDE.
No automatic migration, key regeneration, ledger copy, or network join.
On a clean PC historical review reports missing ledger instead of creating
a new monetary history. Cooperating live entry points share the existing
exclusive directory lock; do not run two live writers.

IDE and Light Node will use a common chain RPC and independently verified
finalized state once that protocol is implemented. Existing local health
and authenticated read-only status are supported; reward issuance, wallet
balance proofs, transfer submission, network finality and production
authorization remain blocked. Do not expose the prototype publicly.

## Offline reward address review

    python -I launch_chain.py reward-challenge --service-public HEX --wallet-address ADDRESS --minute 10 --output CHALLENGE.json
    python -I launch_chain.py verify-reward-binding --challenge CHALLENGE.json --proof PROOF.json --minute 10

Use the local environment Python. Transfer only the public challenge/proof;
retain the original challenge independently. The minute is a review fixture,
not a trusted finalized clock. Verification of the dual-key proof is not
node admission, reward eligibility, a balance proof or payment.

## Persistent local review registry

In an explicitly selected existing private directory, initialize a separate
`light-review.sqlite` with `launch_chain.py registry-init --directory DIR --scope HEX64`.
Use `registry-issue` with the same directory/scope, service public key, wallet
address, review minute and output path. Sign via Light Node, then use
`registry-register --proof FILE --minute N` (same directory/scope).
`registry-status --service-public HEX` checks the retained public proof.
A consumed challenge cannot be replayed, nor can a service change destination
without a future separately authorized rotation protocol. Use only a trusted
local directory and independent review scope. This is a bounded single-store
rehearsal, not global registration or money issuance; no live ledger access.

## Witnessed minute allocation rehearsal

The shared `blackchpok_light.minute_review` module accepts explicit pinned
witness keys, local registry records and scope/minute. Its observation helper
uses a real signed reachability transcript and a second witness signature.
The pure allocation function refuses repeated witness/service pairs, unknown
registrations, wrong scope/minute and insufficient quorum. It uses the integer
20-year proposed budget and aggregates simulated credits by wallet address.
This is a developer/test API, not a live RPC. Point-in-time reachability is
not proof of a full minute of service; witness independence, global eligibility,
finality, durable settlement and payment are not implemented.

## Light Node service direction

Light Nodes are intended to help discover/connect peers through bounded DHT
routing and distribute independently verified block/checkpoint data, not act
as idle miners. They must not be treated as validators merely for responding.
The Chain retains consensus and finality; high throughput is a goal, not a
measured Solana-equivalent performance claim. The current private contact
service is a first routing primitive, not a full DHT or block relay. Rewards
require independently verifiable useful work and anti-abuse admission.

Chain can retrieve explicitly approved public checkpoint bytes from a pinned
Light Node via the shared `checkpoint-fetch` command. The independently
expected digest is mandatory; the result proves matching bytes and peer
signature only. Actual finalized checkpoint validation, chain catch-up and
transaction propagation remain release gates.

Both extracted clients include the same service_review verifier. A valid
review receipt requires the retained challenge and public content, provider
signature and separately approved recipient signature. Batch duplicate checks
are in memory only; durable settlement and consensus remain separate gates.

## Isolated device-bound settlement review
`light_settlement_review.SettlementReview` validates a pinned verifier's signed opaque device lease, registered wallet and independently retained public delivery proof, deduplicates devices/services/receipts and closes each synthetic minute atomically in a separate SQLite database. Exact replay returns the previous allocation without writing a new credit. No hardware verifier, real attestation, consensus, global anti-Sybil guarantee, rollback defense or wallet mutation is provided. The trusted operator must supply a complete batch and separate recipient roster. This is an offline test API, not live RPC.

## Synthetic wallet transfer review
`TransferLedgerReview` is a separate private fixture ledger (not a real network or production wallet). It checks the shared signed `transfer_review.py` scope, sender public key, exact integer amount, explicit fee, nonce and expiry; debits and credits atomically, rejects conflicts and insufficient balances, preserves exact replay idempotency across restart, and checks supply conservation including simulated fee burn. No production funds, RPC, finality or mint authority. Fixture genesis can only be provided on exclusive creation; it is not a token issuance mechanism.

The extracted Chain launcher exposes `transfer-review-init --directory DIR --scope HEX --genesis FILE --confirm-synthetic`, `transfer-review-balance --directory DIR --scope HEX --address ADDRESS`, and `transfer-review-submit --directory DIR --scope HEX --file SIGNED --minute N`. Use an existing private directory and a synthetic genesis JSON object mapping fixture addresses to integer micro-units. These commands only access the dedicated synthetic database and cannot mutate the legacy or live ledger. The supplied minute is an operator fixture, not consensus time.

DeviceAdmissionReview now gates settlement on a durable challenge-bound verifier lease: one overlapping interval per opaque device or service, atomic concurrent admission, explicit revocation and replay rejection. A revoked lease reserves its original interval; a new lease may be admitted after expiry. This still requires a trusted external verifier and is not TPM attestation, production admission, a distributed registry or real reward issuance.

The admission database retains the consumed challenge and verifier signature alongside the certificate, revalidates both for every allocation, and holds its local write lock until settlement returns to prevent concurrent revocation during the decision. Earlier unpublished rehearsal schemas are refused rather than migrated. Separate SQLite databases still require local trust and are not a distributed atomic commit.

### TPM quote verification candidate
`tpm_quote_review.py` accepts only a bounded TPM 2.0 raw quote message and plain RSA RSASSA/SHA-256 signature, as exported by the standard `tpm2_quote` tool (https://tpm2-tools.readthedocs.io/en/latest/man/tpm2_quote.1/). The verifier must already have its own trusted enrollment record (opaque device ID, pinned AK public key and qualified signer, exact SHA-256 PCR selection and approved PCR digest). The quote must bind the fresh registry challenge and match the measurement and signature before the verifier signs a review lease. Synthetic RSA fixtures exercise the parser and verification; they are not real TPM evidence. EK trust-chain checks, credential activation, AK rotation, measurement policy, physical anti-Sybil assurance, real TPM interoperability tests and post-quantum migration remain open. No client-supplied enrollment record is trustworthy; do not expose this candidate as a production verifier.

### Devices without TPM
A software-key node may perform explicitly approved services without a TPM. A non-TPM identity is not physical uniqueness and cannot receive automatic issuance. `funded_service.py` binds the buyer's signed terms to a single reserved escrow identifier, independently registered service and wallet, exact useful public delivery, amount and expiry. A deterministic escrow idempotency key is independent of the payee or amount. The canonical ledger must independently check finalized, reserved, unspent funds and atomically consume the escrow and receipt before payment. The module prepares a claim only, never mints, modifies balances or asserts finality. This is the existing-funds route, not another wallet ledger. The existing isolated `TransferLedgerReview` now rehearses `reserve_service`, `settle_service` and `expire_service` against the same synthetic available balance as ordinary transfers. A unique request and escrow bind signed terms; independently verified public checkpoint delivery is required before credit, and expiration releases unspent funds once. Balance reports separate available, held and total. The new schema is for fresh private fixture databases only; older synthetic schemas are refused, not silently migrated. No live RPC or AI output settlement is enabled, and cross-ledger receipt deduplication and consensus remain open. An optional owner-funded service budget must use existing tokens, explicit allocation and the same checks; no reward per installation or online time. Alternative hardware-backed enrollment requires independently reviewed physical provenance, not a software fingerprint or a removable authenticator alone.

### AI cost acceptance and shared synthetic reserve

The existing private `TransferLedgerReview` also rehearses `reserve_ai`, `settle_ai` and `expire_ai` with the same fixture balance as transfers and public-delivery service reservations. The buyer signs the scope, exact measured quote digest, auditor, per-provider caps and expiry. The independently pinned auditor and buyer separately sign the receipt binding the grant, quote, reviewed acceptance, payout map and fixture minute. The ledger atomically credits only the capped accepted amounts and releases the remainder; zero accepted cost releases everything. Exact replay is read-only; duplicate quote, acceptance or conflicting escrow identity is refused. Provider keys map to fixture wallet addresses; no fee recipient is supported. IDE's `hybrid_payment_review.chain_grant_body` and `chain_receipt_body` prepare unsigned envelopes from a freshly recomputed measured quote and signed cost acceptance. `chain_signing_message` defines canonical signature bytes; signing is not performed by those helpers.

This is an offline accounting rehearsal, not a live Chain payment API. The verifier supplies the pinned auditor and independently retained quote inputs; the standalone Chain verifies claims and caps, not semantic quality, actual GPU work or collusion. Fixture minutes are not consensus time; no real key is required. Existing synthetic databases without the new table fail closed; use a fresh test directory. Real wallet registration, finality, consensus, second-factor spending approval, fee routing, live UI/dispatch and media payout integration remain separate acceptance gates.
