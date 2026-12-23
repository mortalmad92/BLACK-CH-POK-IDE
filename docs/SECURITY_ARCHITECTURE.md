# BLACKCHPOK IDE — Cross-platform security architecture

[Українська](#українська) | [English](#english)

## English

**Status:** mandatory architectural direction; planned items below are not claims of completed implementation. Baseline: `c7e8979`, 210 passing tests reported on Windows. Linux and macOS execution has not been verified by that result.

### Mandatory privacy-by-design and leak-prevention gate — owner decision 2026-12-23

Applies to every developer, AI, agent and Supervisor, the IDE, standalone modules, wallet, OWNER/member cabinets, public website, explorer, blockchain, P2P, Light Nodes, shared knowledge, cloud adapters, telemetry, diagnostics and all release paths on all supported platforms. This is a binding requirement, not evidence of existing implementation.

- Classify data before collection and at every trust boundary: private per-wallet/user data, scoped internal data, explicitly approved public data. Deny by default. Collect the minimum needed, use least privilege, per-wallet/tenant isolation, purpose-bound revocable authorization, bounded retention and deletion. No private code, prompts, conversations, personal memory, recovery phrases, keys, PIN/passwords, TOTP seeds, QR payloads, raw logs, hardware fingerprints, participant IPs or sensitive metadata in public Git, website, explorer or public blockchain. Approved private transfers remain narrowly scoped, consented, encrypted and verified; do not infer consent from network participation.
- Encrypt and authenticate private material at rest, in backups and in transit using audited, versioned cryptographic protocols and platform credential stores, with distinct keys/domains for each purpose and profile. Protect keys independently of backups, rotate/revoke safely, maintain independent recovery factors and preserve existing identity. Never store a sufficient recovery secret alongside ciphertext. Minimize plaintext lifetime in authorized processing, isolate workers, avoid secret-bearing command arguments, environment dumps, crash reports, clipboard, temporary files and debug logging; use zeroization where feasible without claiming protection against a fully compromised endpoint.
- Blockchain enforcement means verified authorization, integrity, replay protection, access-policy/identity transitions and privacy-safe commitments/proofs where necessary; never use a replicated immutable public ledger as a store of private records, even encrypted private records whose ciphertext persists forever. No raw personal data, reversible identifiers, low-entropy unsalted hashes, recovery secrets or payment authentication secrets on chain. Keep private payloads in protected off-chain stores. Design against linkage, traffic analysis, metadata leakage and future key compromise; do not claim blockchain consensus alone provides confidentiality or erasure. Maintain one wallet — one data profile and independent validator-enforced transaction approval. Preserve historical bytes; do not retroactively alter signed history.
- Public explorer and website: explicit allowlist of independently validated public financial fields and aggregate metrics only, not raw ledger/service payloads, secret commitments, chat, internal IDs or endpoint addresses. Do not associate public wallet addresses with real identities. Display scope, freshness and verification status; unknown is unknown. Separate public read authority from publishing and payment signing. Deny unexpected fields, malformed input and unauthorized writes; fail closed. Do not export sensitive diagnostics, user data or private review artifacts. Explain that intentionally public transaction fields may remain linkable.
- Agents and network sharing: private user context stays local/per-wallet by default. Before external API use, explicit scoped authorization and minimized/redacted inputs; no secrets in prompts, model outputs, training data, shared RAG/knowledge or external telemetry. Shared knowledge only vetted non-personal material under existing authorized-agent policy. Treat all external content as untrusted; enforce permissions independently of generated code and model claims.
- Mandatory per-slice and release checks: actual data-flow/threat model, field allowlists, authorization tests, cross-wallet isolation, redacted error/log paths, encrypted backup and transport, stolen archive/key scenarios, malicious payloads, compromised publisher/worker, replay, offline/recovery and fail-closed behavior. Use synthetic canary secrets to test that logs, public API, UI, website builds, Git artifacts and AI requests do not leak them. Inspect metadata and side channels; document residual risk and audited exceptions. Block release of any affected path with unmitigated leakage or missing required checks; record exact evidence and update UA/EN documentation under PUBLIC_WEBSITE_MAINTENANCE.md. Follow RESILIENT_RECOVERY_POLICY.md, Python-first evidence and existing Guardian/acceptance gates. No fake claims of absolute security.

### Supported-platform target

Windows, Linux and macOS must use a single portable security core. A user must be able to recover the same wallet and owner identity after reinstalling or moving to another supported OS, subject to valid recovery credentials.

| Layer | Required direction | Status |
|---|---|---|
| Encrypted vault | AES-256-GCM with Argon2id, versioned format | Implemented for encrypted vault payloads; existing physical key files still require migration |
| Transaction signatures | Ed25519 | Implemented |
| Ledger hashing | SHA-256 | Implemented |
| Additional authentication | Optional TOTP / Google Authenticator; preserve on-chain binding | Existing functionality; further security audit required |
| Platform key protection | Windows Credential Locker; Linux Secret Service/KWallet; macOS Keychain; optional hardware and biometric protection | Native credential-store adapter implemented; startup integration and real device tests pending |
| Physical private-key files | Authenticated encryption, portable recovery, safe migration | Portable staging codec implemented; active wallet integration and migration pending |
| Post-quantum signatures | Evaluate hybrid Ed25519 + ML-DSA (candidate ML-DSA-87) | Planned, protocol-versioned |
| Post-quantum session establishment | Evaluate ML-KEM (candidate ML-KEM-1024) in an authenticated hybrid protocol | Planned |
| CI | Windows, Linux and macOS test matrix | Portable key suite passed on all three platforms; full IDE matrix pending |

### Non-negotiable requirements

1. Keep the cryptographic core, key envelope, address derivation, ledger verification and network protocol OS-neutral. OS adapters are optional capabilities; lack of hardware or a provider cannot silently bypass authentication.
2. Store encrypted backups using a portable format. A device-bound unlock credential must not be the only recovery route. An automatic unlock on an enrolled device must be backed by protected OS storage; a new device requires deliberate recovery/enrollment using a strong credential. Do not rely on a short PIN as the sole protection for a portable backup.
3. Keep bidirectional vault synchronization: restore missing local copies from the configured cloud vault and back up missing remote copies from the local vault. Validate identity and integrity before copying; never overwrite conflicting identities or downgrade 2FA. Preserve identical canonical encrypted copies when encryption is deployed.
4. Google Drive is a backup provider, not proof of owner identity. Support the installed desktop client where available and a configured mounted/synchronized folder or vetted provider adapter on Linux. Do not assume Google Drive Desktop exists on every OS.
5. Member and owner use the same normal wallet access flow. Owner-only management is additionally gated by verified possession of the canonical owner credential; email, file presence, wallet address and UI flags alone do not grant privileges. Enforce authorization in the core, not only by hiding a tab. Keep owner diagnostics out of the ordinary member interface.
6. Preserve the original private credentials, wallet addresses, balances, owner role, ledger history and 2FA bindings. Do not regenerate or disclose real keys. Do not silently rewrite ledger history.
7. Migrate physical keys only after validating recovery and round-trip decryption with synthetic fixtures. Design crash recovery, conflict handling, authenticated versioning, atomic writes and protection against plaintext fallback. Do not delete legacy copies automatically before recovery is verified; document residual plaintext backups and their safe retirement.
8. Post-quantum changes require a reviewed implementation, versioned wire format, authenticated key enrollment, replay/downgrade resistance, deterministic validation, explicit network activation and compatibility testing. Do not simply accept either signature in a hybrid scheme. Algorithm sizes and performance must be measured before choosing final parameters.
9. Use synthetic credentials in all tests and logs. Never request or upload a real private key, TOTP seed, recovery password or raw key file to an AI agent, issue, commit or CI artifact.
10. Validate installation, startup, vault sync, recovery, role authorization, 2FA, signature verification and cross-platform interchange on all target OSes. Report exactly which environments and features have been tested.

### Release gates

- All existing regression tests pass; no dropped functions or weakened checks.
- New cryptographic and migration tests cover malformed input, wrong passwords, tampering, conflicting copies, interrupted writes, recovery and non-owner denial.
- CI covers Windows, Linux and macOS, with explicit results and justified skips.
- No production credentials or ledger data are used as test fixtures.
- Protocol changes include documented compatibility and activation rules.

## Українська

**Статус:** обов'язковий архітектурний напрям, а не твердження про завершення всіх функцій. Базова версія: `c7e8979`; користувач підтвердив 210 успішних тестів на Windows. Це не підтверджує запуск на Linux або macOS.

### Цільові платформи

BLACKCHPOK IDE — мультиплатформене середовище для Windows, Linux та macOS. Усі платформи повинні використовувати спільне криптографічне ядро, формат ключів та правила блокчейну. Відновлення того самого гаманця й ідентичності власника після перевстановлення ОС або переходу на інший ПК має залишатися можливим за наявності дійсних облікових даних відновлення.

| Компонент | Архітектурний напрям | Стан |
|---|---|---|
| Шифрування сейфа | AES-256-GCM + Argon2id, версійний формат | Реалізовано для зашифрованих сейфів; фізичні файли ключів ще потребують міграції |
| Підписи транзакцій | Ed25519 | Реалізовано |
| Хешування реєстру | SHA-256 | Реалізовано |
| Додаткова авторизація | Необов'язковий Google Authenticator / TOTP зі збереженням прив'язки до блокчейну | Наявний функціонал; потрібен подальший аудит |
| Системний захист | Windows Credential Locker; Linux Secret Service/KWallet; macOS Keychain; опційна апаратна та біометрична перевірка | Адаптер сховища реалізовано; інтеграція входу та перевірка на реальних пристроях попереду |
| Фізичні приватні ключі | Автентифіковане шифрування та безпечне відновлення | Реалізовано переносимий формат і підготовку копій; інтеграція з активним гаманцем та міграція попереду |
| Постквантові підписи | Оцінити гібрид Ed25519 + ML-DSA (кандидат ML-DSA-87) | Заплановано |
| Постквантовий P2P | Оцінити ML-KEM (кандидат ML-KEM-1024) в автентифікованому гібридному протоколі | Заплановано |
| CI | Матриця Windows, Linux, macOS | Переносимий формат пройшов CI на трьох ОС; повна матриця IDE попереду |

### Обов'язкові правила

1. Не прив'язувати криптографію, формат ключів, адреси, консенсус або протокол до конкретної ОС. Платформені адаптери повинні перевіряти доступність можливостей. Відсутність Windows Hello, TPM, Keychain чи іншого механізму не може означати успішну авторизацію.
2. Зберігати переносимі зашифровані резервні копії. Автоматичний вхід на вже налаштованому пристрої можливий через захищене системне сховище; для нового пристрою потрібне відновлення або реєстрація з надійним секретом. Короткий PIN не може бути єдиним захистом переносимої копії.
3. Зберігати двосторонню синхронізацію: ПК → хмара та хмара → ПК. Перед копіюванням перевіряти ідентичність і цілісність; не перезаписувати конфліктні ключі й не послаблювати 2FA. Після міграції зберігати однакові канонічні зашифровані копії.
4. Google Drive — провайдер резервного копіювання, а не доказ прав власника. Підтримати офіційний клієнт там, де він доступний, та налаштовану змонтовану/синхронізовану папку або перевірений адаптер на Linux.
5. MEMBER і OWNER використовують спільний процес входу в гаманець. Додаткова вкладка керування доступна лише після криптографічної перевірки канонічного ключа власника. Пошта, адреса, наявність файлу та прапорець UI не надають прав. Перевірку виконувати також у ядрі. Службову діагностику власника не показувати звичайним користувачам.
6. Зберігати оригінальні приватні ключі, адреси, баланси, права власника, історію блокчейну і прив'язку 2FA. Не генерувати заміну для наявної ідентичності та не переписувати історію.
7. Перед міграцією фізичних ключів перевірити розшифрування та відновлення на штучних тестових даних. Передбачити атомарні записи, відновлення після збою, конфлікти та захист від переходу на незашифрований формат. Не видаляти старі копії автоматично до підтвердження відновлення; документувати залишкові незашифровані копії.
8. Постквантові підписи та P2P впроваджувати лише через перевірені бібліотеки, версійний протокол, автентифіковану реєстрацію ключів, захист від повторного відтворення та послаблення алгоритмів, узгоджену активацію в мережі й тести сумісності. Остаточні параметри вибирати після вимірювань продуктивності.
9. Не читати, не збирати, не передавати, не комітити й не виводити справжні ключі, секрети TOTP, паролі відновлення чи вміст сховищ у процесі розробки. Використовувати лише штучні тестові ключі. Локальна програма може працювати з обліковими даними тільки в межах авторизованих функцій.
10. Перевіряти встановлення, запуск, синхронізацію, відновлення, ролі, 2FA, підписи та перенесення даних на Windows, Linux і macOS. Не видавати результати однієї ОС за перевірку всіх платформ.

### Критерії готовності

- Усі наявні регресійні тести успішні; функціонал не урізано, захист не послаблено.
- Нові тести перевіряють неправильні паролі, пошкодження, підміну, конфлікти, аварійне завершення запису, відновлення та відмову в доступі звичайним користувачам.
- CI перевіряє три цільові ОС; пропуски тестів явно позначені.
- Справжні ключі та реєстр користувача не використовуються як тестові дані.
- Зміни протоколу мають документовані правила сумісності та активації.

### Portable encrypted key staging / Підготовка зашифрованих ключів

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-001).

### Device enrollment / Реєстрація пристрою

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-002).

### Explicit mounted vault and recovery integration / Явний шлях і відновлення

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-003).

### Backup UI / Інтерфейс резервного копіювання

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-004).

### Immutable backup revisions / Незмінні версії резервних копій

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-005).

### Authenticated revision manifests / Автентифіковані маніфести версій

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-006).

### Native trusted checkpoints / Довірені контрольні точки пристрою

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-007).

### Encrypted startup preflight / Попередня перевірка зашифрованого запуску

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-008).

### Wallet storage boundary / Єдиний інтерфейс збереження гаманця

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-009).

### Legacy recovery safety / Безпека старих форматів

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-010).

### Encrypted preference commits / Зашифрований запис налаштувань

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-011).

### Native process transaction lock / Міжпроцесний замок

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-012).

### Explicit encrypted storage session / Сеанс зашифрованого сховища

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-013).

### Independent owner revisions / Незалежні резервні копії OWNER

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-014).

### Independent encrypted owner signing preview / Перевірка зашифрованого підпису OWNER

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-015).

### Explicit encrypted owner ledger operations

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-016).

### Owner operation dialog / Вибір ключа для операцій OWNER

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-017).

### Short-lived encrypted owner UI authorization

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-018).

### Current wallet device enrollment / Реєстрація пристрою

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-019).

### Explicit encrypted chain startup / Явний запуск зашифрованого гаманця

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-020).

### Cabinet and chat authentication storage boundary

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-021).

### Encrypted application password/PIN rotation

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-022).

### Authenticator protection rewrap / Зміна захисту Authenticator

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-023).

### Versioned authenticator binding (v2)

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-024).

### Network adoption and local V2 binding anchors

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-025).

### Independent ledger anchors, explicit startup selection and encrypted repair

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-026).

### Startup fence and explicit encrypted repair UI

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-027).

### Independent OWNER startup policy and MEMBER activation UI

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-028).

### OWNER activation, independent recovery and administrative simulation

[Full binding section / original evidence](SECURITY_WALLET_RECOVERY.md#blackchpok-section-029).

### Read-only historical compatibility audit

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-001).

### Offline archive attestation preparation / Підготовка історичного архіву

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-002).

### Read-only historical state reconstruction

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-003).

### Signed historical state review (not activation)

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-004).

### Native historical review pin and migration readiness

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-005).

### Portable signed historical review bundle

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-006).

### Offline dual-signed prelaunch transition certificate

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-007).

### Unattributed balances and historical member-key security

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-008).

### Reserved simulation identities and local PoI validation

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-009).

### Local transaction audit and committed-state reconciliation

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-010).

### Independent MEMBER rotation staging

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-011).

### Independent chain process

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-012).

### Standalone health client and IDE status fallback

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-013).

### Authenticated read-only review control

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-014).

### Authenticated diagnostics on the independent relay

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-015).

### Exact-byte ledger publication and recovery refusal

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-016).

### Encrypted historical recovery and native selection

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-017).

### Generated backup recovery phrases

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-018).

### OWNER checkpoint cards

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-019).

### Cabinet migration recovery

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-020).

### Opening-state rehearsal

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-021).

### Isolated v2 transfer-rule rehearsal

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-022).

### Initial native CHPOK cabinet and status connection (2026-12-20)

[Full binding section / original evidence](SECURITY_CHAIN_RECOVERY.md#blackchpok-section-023).

### Self-development and independently replaceable modules — architecture requirements

See [NATIVE_MODULAR_ARCHITECTURE.md](NATIVE_MODULAR_ARCHITECTURE.md). Candidate source, build scripts, artifacts, model suggestions and health reports are untrusted until independently verified. Never let a candidate update its own trust roots, Guardian enforcement, approval service, recovery launcher or signing key in the same activation. Full owner workspace mode is not OS administrator permission or deployment consent. Keep legal/OWNER/wallet signing credentials separate from update keys. Only use authorized local worktrees and isolated builds, approved dependencies and exact artifact-bound approvals. Signed metadata, version/expiry/rollback rules, capability scope, process identity, single-writer fencing and durable operation IDs remain required; old and new workers cannot both own a ledger or perform a financial action. No plaintext secrets in manifests/logs, no automatic network/source publication, no hidden privilege expansion. Preserve independent verification and use fail-closed recovery for ambiguous effects or incompatible state migrations. Critical security and financial components require independent reviewed restart/activation; do not label native DLL unload or raw Rust ABI interchange safe. These are proposed controls, not evidence of implemented self-update.
