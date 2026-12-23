# Security — ledger, chain and historical migration contracts

Canonical ledger audit, transition, independent node, historical backup and cabinet detail from [SECURITY_ARCHITECTURE.md](SECURITY_ARCHITECTURE.md). These contracts and limitations remain binding; an old receipt is not authorization. Read all applicable sections before chain or recovery work.

Source: [exact pre-compaction version](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/c23b29ef4faf944ed5574b646378d04240ac5de7/docs/SECURITY_ARCHITECTURE.md). The section bodies below are retained verbatim; only navigation anchors were inserted. Read the applicable section, not the entire archive.

<a id="blackchpok-section-001"></a>

### Read-only historical compatibility audit

Run python -m blackchpok_ide.ledger_audit --ledger <path-to-chpok_ledger.json> or use the cabinet's historical compatibility button. The diagnostic reads only the existing canonical ledger file (maximum 64 MiB), does not instantiate the wallet or access credential providers, and reports a fixed status, first rejected block when identifiable, and aggregate legacy-format counts. It never outputs block contents, addresses, signatures, commitments or raw exceptions. It uses the current live-network validator; PASS is not an endorsement of legacy V1 commitments, distributed consensus, or readiness of every migration component. A BLOCKED report is not proof of an attack; it may identify legitimate older formats that are incompatible with current strict rules. The report does not weaken validation, grant owner permissions, repair the ledger, or modify any file. Historical compatibility cannot be determined for the user's actual ledger without this locally generated diagnostic. No exception is created for old owner signatures; malformed owner signatures now return a controlled rejection. A later compatibility proposal must be based on observed public history and reviewed trust policy, not arbitrary signature exemptions. CI runs the new audit tests on all three supported operating systems using synthetic data.


<a id="blackchpok-section-002"></a>

### Offline archive attestation preparation / Підготовка історичного архіву

Run `python -m blackchpok_ide.ledger_migration --ledger <path-to-chpok_ledger.json>` for a read-only structural review. The manifest binds the exact original file bytes, genesis and tip hashes, block count, canonical owner public key, version and archive-only purpose. The verifier checks a domain-separated Ed25519 attestation against the built-in owner key and reconstructs the manifest from the exact supplied archive; it cannot select a caller-provided trust key. The CLI emits redacted status only, does not create a manifest file or sign anything, and never reads credentials. `REVIEW_REQUIRED` is not an activation approval, even when the CLI returns zero. This stage does not import historical state or change consensus, wallet identity, balances, governance, 2FA, or native startup policy. Legacy operations must not be described as retrospectively authenticated by an archive attestation. A separate reviewed state-transition policy and authenticated local approval are required before activating any migration, and old peers must not accept the new state accidentally. Tests use synthetic data only.

Інструмент перевіряє структуру історії та готує в пам'яті опис точних байтів архіву. Він не підписує, не записує й не активує блокчейн. Підпис архіву не є доказом дійсності старих транзакцій або дозволом на прийняття їхнього стану. Окремий аудит балансів, токеноміки, прив'язки гаманця та 2FA і явне підтвердження власника залишаються обов'язковими.


<a id="blackchpok-section-003"></a>

### Read-only historical state reconstruction

The archive review CLI accepts `--state-review`. It reconstructs untrusted monetary balances in exact integer micro-CHPOK (six decimal places), refuses unsupported precision, negative balances and excess gross issuance, and checks monetary conservation. It reports aggregate issuance, burns, circulating balances and treasury balance without account identifiers. Control-event payloads are examined without applying historical governance or authenticator changes. The diagnostic explicitly flags unsigned v1 commitments, mismatched member identity and unauthenticated governance. `RECONSTRUCTED_UNTRUSTED` is arithmetic evidence only; it is not validation of historic PoI reward entitlement, mint authority, transaction signatures or migration eligibility. Values can differ from the legacy display's floating-point supply calculation. The report cannot authorize state, and no live ledger, keys, wallet, parameter cache or native credentials are written. A subsequent protocol design must bind an explicitly approved state to a new canonical checkpoint and prevent old-history replay. No production signing is enabled.

Режим `--state-review` відтворює непідтверджені баланси в цілих мікро-CHPOK без округлення історичних значень. Успішна арифметична перевірка не є доказом правомірності емісії, винагород GPU чи старих підписів і не дозволяє активацію.


<a id="blackchpok-section-004"></a>

### Signed historical state review (not activation)

The OWNER cabinet now offers an explicit review-only signature. The review captures a digest of the exact disk archive and reconstructed account snapshot; signing rechecks that digest and in-memory ledger under the chain lock. It requires the configured wallet credentials, independent encrypted OWNER revision/phrase and all existing authenticator commitments, including historical bindings under an old address. If those commitments cannot be verified against the current authenticator, the operation refuses rather than rebinds. The receipt contains a proposal digest and canonical Ed25519 signature, not account data or private credentials; the GUI allows copying it for local review, but does not automatically persist it. Offline verification reconstructs the same proposal and rejects modifications or activation flags. Authentication lockout bookkeeping can be updated. This is not a state transition, rollback anchor, network checkpoint or proof that legacy transactions were valid. No historical blocks, balances, keys, startup selection, governance or 2FA bindings are altered. Receipt verification depends on the versioned proposal format and historical review policy; network activation rules and a separately authenticated state import remain unimplemented.


<a id="blackchpok-section-005"></a>

### Native historical review pin and migration readiness

The OWNER review dialog offers separate consent to pin a verified receipt in the OS credential store. The receipt is stored in a dedicated historical-review namespace, under the native process lock, with read-back verification. Existing different receipts cannot be overwritten. Pinning rechecks the live disk archive and wallet identity and does not create a startup selection or advance the live ledger anchor. Missing, stale or corrupted receipts are not activation evidence. This local pin is not a distributed finality guarantee, a portable backup, or protection from an attacker controlling the OS account. A deliberate replacement/recovery policy remains to be designed. The read-only OWNER readiness dialog reports receipt matching, current/canonical wallet address matching, counts of other funded accounts, and historical bindings outside the canonical member address; these are identity comparisons, not proofs of ownership. No account identifiers or credentials appear in that report. The future transition must independently authorize all balance/account mappings, governance and 2FA and isolate the new consensus from legacy peers. Neither receipt signing nor pinning authorizes that transition. Tests exercise mocked native providers and synthetic histories; production native-store and real GUI testing remain necessary.


<a id="blackchpok-section-006"></a>

### Portable signed historical review bundle

The OWNER cabinet can export the exact current ledger with a matching pinned historical review receipt into `blackchpok-history.chpok-review.json` in an explicitly selected private folder. The bundle contains base64-encoded original ledger bytes, not encrypted data; it can contain historical messages and transaction identifiers. It contains no separate wallet or owner credential files. Export is no-overwrite, using a flushed temporary file and same-filesystem hard-link publication with read-back verification. Filesystems without hard-link support are refused; power-loss durability of directory metadata is not guaranteed. A stale receipt cannot be paired with a later ledger. Offline verification via `python -m blackchpok_ide.ledger_review_bundle --verify <bundle>` checks the exact original bytes and canonical signature, rejects duplicate JSON keys, malformed encodings, changes and activation flags, and emits only aggregate review status. The GUI also supports offline inspection. This is an archival recovery check, not restoration of a live ledger, a state import, a rollback anchor or a replacement for encrypted key backups.

The local readiness report now compares the actual Ed25519 public key derived from the active wallet seed with the loaded public key, checks the documented legacy address derivation (SHA-256 of the original seed text) and canonical public-key-based derivation, and recognizes legacy binding signatures using the current member public key. It reports counts and booleans only. The current in-memory authenticator commitment comparison distinguishes matching, mismatched, locked/unavailable and invalid data, but never constitutes fresh TOTP proof. These are local identity observations, not authorization to remap funds or replace a binding. No legacy state or existing credentials are modified. A new consensus protocol and authenticated address/2FA migration are still required.


<a id="blackchpok-section-007"></a>

### Offline dual-signed prelaunch transition certificate

`ledger_transition.py` defines an isolated, versioned draft for a single-owner prelaunch migration. It requires a canonical OWNER-signed review receipt for the exact original archive, restricts funded addresses to treasury and the two documented member derivations, and refuses any unattributed account or independent treasury authenticator binding. The proposed opening balances conserve exact integer micro-CHPOK, moving only the explicitly attributed legacy member balance into the canonical member address. No live balance or wallet address changes. Historical binding envelopes must verify with the destination MEMBER public key; their commitments must agree, and the current local authenticator is checked before signing. A legacy V1 envelope does not authenticate its commitment retrospectively; an offline signature verifier cannot prove possession of a TOTP secret or verify the old secret-based address derivation without secret disclosure. The local signing backend verifies that derivation and both wallet and authenticator credentials, then uses separate domain-separated MEMBER and encrypted OWNER signatures. Public verification treats the legacy attribution as an explicit canonical OWNER trust decision and verifies exact state reconstruction and both signatures. Old governance is not imported; fresh authorization is required. The GUI exposes only a redacted read-only draft preview; the dual-signing backend is exercised on synthetic fixtures and is not yet a production signing button. No receipt or certificate is a live consensus checkpoint, no activation rule accepts it, and no historical signature is reauthenticated. A separate activation protocol, authenticated governance selection, anti-rollback and crash recovery are still required, as is an explicit security review before enabling actual address migration.


<a id="blackchpok-section-008"></a>

### Unattributed balances and historical member-key security

Readiness now reports bounded, redacted provenance of funded addresses outside the documented current member derivations and treasury. It distinguishes a valid signature by the current member, the canonical OWNER, a known synthetic test key, another key, or an unverified signature. An incoming credit is not proof of control of the recipient. No automatic reassignment is permitted. The historic legacy address derives from the first 38 hex characters of SHA-256 of the wallet seed text; the same digest is the Ed25519 private seed in the historic implementation. This exposes a 152-bit prefix of that seed if the legacy address is disclosed. It does not prove compromise, but warrants a separately authenticated, independently generated member-key rotation before public deployment; no rotation is performed here. OWNER role and MEMBER signing identity are independent even when controlled by the same person.


<a id="blackchpok-section-009"></a>

### Reserved simulation identities and local PoI validation

The deterministic P2P test client previously assigned the (private, public) return values in reverse order. The corrected client and separate deterministic loopback worker use matching Ed25519 pairs. Live validation rejects their canonical addresses, historical private-seed-derived aliases and known test public keys. The owner simulation uses the reserved worker identity and default isolated-genesis economics, rather than unauthenticated live governance parameters. This does not prove isolation of arbitrary third-party test identities or retrospectively identify all historical random workers. Historical accounting preserves its original exclusion rule for the old mislabeled client address; the expanded provenance report identifies the other known test identities and transition preparation rejects them even when their balances are zero. No historical transaction is deleted or reassigned.

Local PoI now validates the complete candidate ledger before calling the persistence layer and only replaces the in-memory block list after that call returns. It refuses minting atop unaudited historical state. A successful file replacement followed by a later persistence-layer exception may still require explicit restart/reconciliation; this change is not a complete transactional crash-recovery mechanism. Tests use only synthetic isolated chains and keys. Production GPU/P2P execution still needs an integration check; other legacy write paths and consensus migration remain separate work.


<a id="blackchpok-section-010"></a>

### Local transaction audit and committed-state reconciliation

Local MEMBER and legacy OWNER transfers and on-chain chat now validate the full candidate ledger before persistence, just as encrypted OWNER transfers and local PoI already do. They no longer append to the in-memory chain before a successful file publication. Live longer-chain adoption refuses to replace a locally unaudited history; this deliberately preserves the pre-migration archive even if a remote candidate independently passes strict validation. It does not change ordinary fork choice for valid local history and does not constitute distributed finality. After atomic file replacement, the persistence layer publishes the committed blocks in memory before refreshing secondary replay/fork/parameter state. If that refresh throws, further writes are refused for the process lifetime and the caller receives an explicit restart/reconciliation error; the transaction might already be committed and must not be blindly retried. This does not guarantee durability across sudden power loss, multi-process exclusion, or atomicity across the ledger and separate wallet/key storage. The historical ledger with invalid signatures remains read-only for these operations pending explicit migration. Existing chat precision and public commitment-derived proof limitations are not resolved by this change.


<a id="blackchpok-section-011"></a>

### Independent MEMBER rotation staging

`member_rotation.py` defines a review-only key rotation: a fresh cryptographically random MEMBER secret and canonical address, with independent domain-separated signatures from the old MEMBER, new MEMBER and canonical encrypted OWNER. It retains the old authenticated historical archive, preserves existing wallet protection and user identity metadata, preserves the existing authenticator commitment, and leaves any unattributed balance at its original address. Unresolved accounts block activation; neither the old seed derivation nor the owner's declaration alone proves control of a third address. Reserved test identities and unresolved authenticator bindings are refused. The old live wallet, ledger and startup selection are never replaced. The fresh wallet and signed recovery metadata are staged as immutable encrypted revisions under a separate `member_rotation_staging` directory in both local and cloud vaults, with a separate recovery phrase. The new member signs the exact backup revision/checkpoint. Recovery can repair missing ciphertext and metadata copies after authentication; conflicting or missing-both copies are refused. If staging stops before the signed recovery metadata is published, the orphan encrypted revision is not automatically activated or selected. This backend remains unavailable as a production signing GUI action; a native independently trusted rotation checkpoint, secure selection and new-consensus state transition remain future work.

<a id="blackchpok-section-012"></a>

### Independent chain process

Run `python -m blackchpok_ide.chain_server audit` to inspect the actual ledger without launching Tk, opening the wallet or writing history. `python -m blackchpok_ide.chain_server review --port 39930` starts a loopback-only HTTP service for redacted historical audit status (`/health`); it never serves raw history or accepts writes. `python -m blackchpok_ide.chain_server serve --port 39930` claims the default live chain directory and starts a local relay only if strict ledger validation succeeds before wallet initialization and again afterwards. The relay does not require an eligible GPU, does not serve remote inference, register peers or discover WAN peers, does not alter firewall rules, and binds only to 127.0.0.1. It exposes existing status, chain and validated transaction intake endpoints to local callers. Status does not include TOTP secrets, enrollment URIs or Google email. The separate process ends on Ctrl+C. The updated IDE and standalone write-capable entry points share a process-lifetime OS lock; the IDE refuses to create another chain session if the lock is held. Older binaries and noncooperating writers do not honor this lock. The read-only review mode does not need exclusive ownership. Current unaudited historical ledgers remain blocked from relay activation. Neither local HTTP access nor the process lock is an authorization boundary against hostile same-user software. The IDE remains embedded-node based for now; simultaneous use of its wallet GUI and a standalone write-capable relay requires a future authenticated IPC client and centralized write ownership. Public WAN networking, independent GPU inference runtime, process supervision, and durable multi-process crash reconciliation remain unimplemented.


<a id="blackchpok-section-013"></a>

### Standalone health client and IDE status fallback

Both server modes expose the versioned, redacted `/health` protocol. The independent client `python -m blackchpok_ide.chain_server status --port 39930` uses a literal loopback HTTP connection without proxy or redirect handling, a bounded response and a strict diagnostic field contract. It never opens wallet storage. Health reports explicitly have `authenticated: false`; an arbitrary same-user process could impersonate a local endpoint. The IDE wallet entry displays this read-only status when it cannot acquire the chain process lease; it does not open another wallet or authorize actions through the status result. The IDE fallback uses the default port 39930. The relay exposes an explicit recovery-required audit status after a secondary state update failure and applies a socket timeout to stalled requests. Health is not an authenticated RPC channel, a distributed finality proof or authorization for migration. Full authenticated wallet RPC and process supervision remain separate work.


<a id="blackchpok-section-014"></a>

### Authenticated read-only review control

Run `python -m blackchpok_ide.chain_server review --authenticated --port 39930` to enable the authenticated local control endpoint; query it with `python -m blackchpok_ide.chain_server secure-status --port 39930`. The review listener binds exclusively before enrolling a fresh random 256-bit session secret under a separate per-port native credential-store account. The secret is not printed, written to a plaintext file, sent over HTTP or derived from MEMBER/OWNER keys. Graceful shutdown removes its own credential; a crash can leave a stale entry which is replaced on the next authenticated listener startup. Requests and responses use distinct HMAC-SHA256 domains and the same fresh request nonce, with an authenticated timestamp, a 30-second acceptance window, bounded non-evicting replay retention and clock-discontinuity refusal. Requests outside the status allowlist cannot execute wallet operations. The review HTTP server has a bounded concurrent request pool, socket timeout and body-size checks. The secure client refuses unavailable or invalid credentials and responses rather than falling back to public health.

This is mutual message authentication for local read-only diagnostics, not encryption of HTTP payloads or protection from malicious processes running under the same OS account. The public redacted health endpoint remains available. Native credential backends are exercised with mocks in tests; actual Windows/macOS/Linux enrollment requires platform verification. The authenticated endpoint is currently available only in historical review mode, including blocked historical ledgers. No private wallet API, signing, activation, remote administration or durable transaction idempotency is enabled. Existing live relay and IDE embedded-node behavior remain separate.


<a id="blackchpok-section-015"></a>

### Authenticated diagnostics on the independent relay

The audited standalone relay now also accepts `serve --authenticated --port 39930`. Both standalone modes share the exclusive IPv4 loopback listener, eight concurrent handler slots, socket idle timeouts, and strict length-delimited control framing (duplicate Content-Length or Content-Type, Transfer-Encoding, oversized or incomplete bodies are refused). Native session publication occurs after binding; a conflicting port never rotates a running server's credential. Failure to enroll the session closes the listener. The serving thread's liveness is checked and local request handlers are drained during shutdown; the server retires its own native credential before closing the bound listener. The standalone process stops on listener failure or required ledger reconciliation. This does not automatically restart a process or implement a durable recovery journal; socket idle timeouts are not absolute request deadlines.

Authenticated control still permits only status diagnostics, not signing or wallet mutations. Existing loopback P2P endpoints and public redacted health retain their existing semantics; the authenticated diagnostics do not turn the entire HTTP server into an authenticated or encrypted wallet RPC channel. Native-store tests use mocked credentials, and live migration and authenticated wallet operations remain blocked pending separate protocol implementation and authorization.


<a id="blackchpok-section-016"></a>

### Exact-byte ledger publication and recovery refusal

The live loader and disk publisher now share bounded JSON decoding with duplicate-field rejection, finite numeric fields and the audit block-shape contract. The offline audit also rejects duplicate fields and nonstandard numeric constants. The live process retains the SHA-256 digest of the exact bytes it loaded or successfully published. Each subsequent save verifies the previous file before creating a temporary file and again after flushing that file, then atomically replaces it. Initial genesis publication uses an exclusive hard link, so an unexpected existing destination is never overwritten. Unsupported hard-link filesystems fail closed. The digest changes only after successful publication; equivalent JSON reformatting by an external writer is treated as a conflict. An existing wallet without its original ledger requires recovery instead of silently creating a new genesis, including after a restart. This deliberately also refuses wallet-only imports until the original ledger is supplied. The source wallet is not reset.

These checks supplement the cooperating process lease. They are not an atomic filesystem compare-and-swap against noncooperating writers, nor protection against rollback of an entire directory between process restarts. Durable independently anchored checkpoints, explicit backup restoration, power-loss durability and migration activation remain separate work. No automatic restore or recovery from a guessed historical balance is performed.


<a id="blackchpok-section-017"></a>

### Encrypted historical recovery and native selection

`history_backup.py` encrypts the exact OWNER-signed historical review bundle with AES-256-GCM, a fresh salt/nonce and the existing fixed Argon2id KDF. Its binary header is authenticated as associated data. It contains no wallet keys. Two immutable ciphertext copies are stored under `encrypted_history_backups` in the selected local and cloud vaults; the SHA-256 ciphertext identifier is not itself a freshness proof. Existing, conflicting, symlink or aliased copies are not overwritten. A missing copy can be restored only from a verified ciphertext matching an explicit identifier and independently selected signed review. A partial file is a conflict requiring explicit handling, not an invitation to delete it. This proves local file publication, not successful upload to Google's remote servers.

`migration_checkpoint.py` pins the exact signed archive digest, receipt digest and encrypted backup identifier in a separate native credential-store namespace. A selected backup can be enriched once with the exact independently verified staged MEMBER revision, checkpoint and signed metadata digest. Selection requires both verified copies; different prior selections cannot be overwritten. Rotation verification is read-only unless repair is explicitly requested. Recovery can recreate a missing staging root after authentication, while preserving the original active wallet and ledger. Recovery selection is not a startup marker or authority to activate consensus.

The CLI `python -m blackchpok_ide.migration_recovery readiness` reads the existing disk wallet and ledger without initializing a node, synchronizing keys, or starting the IDE. It returns redacted derivation and unattributed-balance evidence, not a fresh authenticator proof. `status` reports selection metadata. With a pinned historical review receipt, `backup --consent` creates and selects a two-copy encrypted backup. `verify` checks the selected backup; `repair --consent` repairs only missing copies. Interrupted unselected backups can be repaired using `repair-unselected --backup-id ID --consent` and explicitly selected using `select-backup --backup-id ID --consent`. The rotation equivalents are `select-rotation --revision ID --consent`, `verify-rotation`, and `repair-rotation --consent`. Phrases are entered locally with hidden input and are never command-line arguments. `extract --destination PRIVATE_DIRECTORY --consent` creates only a separate plaintext review file; never an active ledger. No command changes live balances, replaces existing wallet credentials, or authorizes migration. Full recovery after loss of both ciphertext copies or the independently trusted native checkpoint requires separately established trust and is not automatic.


<a id="blackchpok-section-018"></a>

### Generated backup recovery phrases

The wallet cabinet now generates independent 24-word English recovery passphrases for MEMBER and OWNER backup snapshots. The generator uses 256 bits from Python's OS-backed `secrets.token_bytes` and the BIP-39 English word list plus its SHA-256 checksum encoding. These words are passed to the existing Argon2id backup encryption KDF; they do not derive or replace wallet identities and are not importable as BlackChpok private keys into other wallets. Existing manually chosen recovery phrases remain valid for their original ciphertexts. The new dialog requires the user to acknowledge safe storage and confirm all words before snapshot creation; the short-lived Authenticator code is requested after this step. Cancellation creates no new encrypted key revision (any explicitly exported TXT or clipboard content remains the user's responsibility). Copying and exclusive TXT export require explicit confirmation; the plaintext file is never overwritten, never automatically uploaded, and must be protected separately from the encrypted vault. Clipboard history, screenshots, malicious same-user software, filesystem ACLs and cloud-synchronized folders remain outside this protection boundary. No runtime dependency or network access is needed to generate phrases.


The recovery TXT export now contains the role and 24 individually numbered words, without modifying the actual encryption passphrase. The confirmation dialog presents the same words in shuffled order, with independent buttons for duplicate occurrences, numbered slots, undo/reset and a final confirmation enabled only when all 24 words match. This is a usability check, not authentication or proof that an offline copy was safely retained; the user must still protect the plaintext export. Existing recovery files and ciphertext remain compatible.

<a id="blackchpok-section-019"></a>

### OWNER checkpoint cards

The wallet cabinet offers an independent, non-secret TXT export of the verified OWNER revision and manifest SHA-256 after successful backup creation. The new unified OWNER form can import that card and a separate numbered OWNER recovery TXT, or accept explicitly entered credentials. A newly created checkpoint may be prefilled in the same cabinet instance; it is not an automatic cloud latest pointer and does not persist a new trusted selection across restarts. Configured startup and authenticated session checkpoints remain fixed. Imported checkpoint cards are user-supplied expected digests, not independently authenticated proof; the existing encrypted signer must still verify the exact copies, authenticated manifest, canonical OWNER identity and required authorization. Importing a recovery file checks the OWNER role, numbered word order and BIP-39 checksum, without deriving new wallet keys or storing the phrase. Exported checkpoint cards do not include the recovery phrase. Existing key, activation and history signing rules are unchanged.

<a id="blackchpok-section-020"></a>

### Cabinet migration recovery

The OWNER cabinet supports creating, selecting, and verifying a signed encrypted HISTORY archive and repairing a missing copy without replacing conflicts. The separate NEW_MEMBER workflow requires the native HISTORY selection, both archive copies, the independent HISTORY and NEW_MEMBER recovery phrases, encrypted OWNER authorization and current wallet authentication where configured. It stages the existing three-signature rotation certificate and fresh member key in independent encrypted recovery directories, then explicitly selects and verifies both copies. A failed native selection reports the staged revision for deliberate recovery. The active wallet, ledger, startup selection, and consensus are not replaced; unresolved accounts remain preserved and block activation. A numbered recovery TXT is plaintext and must be kept offline. Cloud mount verification does not prove remote upload completion.

<a id="blackchpok-section-021"></a>

### Opening-state rehearsal

The new read-only opening-state rehearsal derives a deterministic candidate from the independently selected HISTORY archive and staged NEW_MEMBER certificate. It requires the current exact live archive, both history copies, both staged key copies, canonical OWNER and old/new MEMBER signatures, the selected recovery metadata digest, and unchanged native selection. It independently reconstructs integer micro-CHPOK balances, attributes only the two documented old member addresses to the proposed new address, retains the treasury, and records all unresolved funded addresses under their original identities in a separate quarantine map. The resulting accounting summary includes supply conservation and whether the historical authenticator commitment is retained. The candidate digest can be reproduced without writing a new ledger. The quarantine is review metadata, not live consensus enforcement; unknown funds still block activation. Historical governance is not imported and legacy signatures are not retroactively authenticated. The owner cabinet can import the two existing role-specific TXT files for this rehearsal. No new recovery phrase, ledger write, key replacement or activation is performed.

<a id="blackchpok-section-022"></a>

### Isolated v2 transfer-rule rehearsal

The deterministic replay engine reconstructs its opening state from the authenticated historical receipt and staged rotation, not from caller-supplied balances. Transfer messages bind the opening digest, sequence, previous event digest, identities and integer amount to a domain-separated Ed25519 signature. Treasury spending requires the canonical OWNER key, other senders must match their canonical public key, and retired, quarantined and reserved simulation addresses cannot send or receive. The engine rejects overspending, replay and mismatched openings and conserves the combined available and quarantined supply. The entire replay is in memory and is not a live transaction or block format. It does not implement network agreement, finality, production authentication, mining, issuance, governance or migration activation. No historical signature is upgraded by this rehearsal.


<a id="blackchpok-section-023"></a>

### Initial native CHPOK cabinet and status connection (2026-12-20)

The standalone Rust shell exposes CHPOK menu, clickable status badge and native account entry. It polls fixed literal loopback port 39930 /health every 15 seconds on one background worker; unverified responses, historical review, blocked audit, unavailable and stale states are distinct from authenticated local online. No public-network or finality proof. Explicit Windows opt-in (only while panel open) uses the existing control-v1 HMAC protocol via Windows Credential Manager exact session account and CNG HMAC-SHA256/RNG. No new dependencies, Python IPC, wallet or OWNER secret access, keyring writes, ledger writer, or chain startup. Authenticate the nonce-bound response and refuse wallet operations authority; discard any financial response rather than displaying without user login. Existing IDE-owned chain service must already support account display; a queued request opens its protected read-only legacy wallet view, which independently performs MEMBER login and optional OWNER key verification. It does not open full native OWNER administration. Externally launched services may lack account UI callback. Keep OWNER controls hidden until native canonical key/2FA proof, preserve all existing identities and ledger; no address/UI flag/control MAC substitute. Linux/macOS diagnostic-only pending native credential/crypto adapters. FFI uses documented CredReadW/CredFree and BCryptHash/BCryptGenRandom, fixed account match before blob access; actual Windows keyring compatibility, process integration and physical cabinet login remain unverified. CI fixtures use no real credentials, GUI smoke skips live probe. No new main publication, Supervisor readiness credit or release acceptance.


