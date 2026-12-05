# BLACKCHPOK IDE — Cross-platform security architecture

[Українська](#українська) | [English](#english)

## English

**Status:** mandatory architectural direction; planned items below are not claims of completed implementation. Baseline: `c7e8979`, 210 passing tests reported on Windows. Linux and macOS execution has not been verified by that result.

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

`blackchpok_ide/portable_key_vault.py` implements authenticated, role-bound encrypted envelopes using the existing AES-256-GCM / Argon2id v2 codec. It preserves the exact input bytes, validates canonical wallet/owner identity, and stages identical `.key.enc` copies in two explicitly selected directories. Existing conflicting or partial files are never overwritten. A missing second copy can be resumed from the first. A recovery passphrase of at least 16 characters is required; length alone does not guarantee entropy. This is a library foundation, not an active wallet migration: no startup changes, no automatic plaintext deletion, no OS keychain integration, and no production keys used in tests. Directory locations must be trusted; a mounted folder is not proof of remote upload durability. Interrupted partial ciphertext requires explicit recovery. Test on all target platforms before enabling migration.

Модуль зберігає точні байти ключа й поля 2FA, перевіряє роль та ідентичність, створює однакові зашифровані копії без перезапису наявних файлів. Автоматична міграція, системне сховище облікових даних і видалення старих копій ще не активовані.

### Device enrollment / Реєстрація пристрою

The `device_key_store.py` adapter uses explicit native keyring backends. Enrollment requires consent and authenticated decryption first. Records are scoped to ciphertext digest and role, not a global password. No plaintext or third-party file backend fallback. Revocation deletes only the remembered credential. The adapter currently stores the recovery passphrase in the selected native store; it does not establish hardware-bound non-exportability, biometric verification or isolation from malware running as the same user. Updating ciphertext requires re-enrollment. Real native backend availability must be tested on each desktop; CI uses mocks and does not enroll real credentials. The wallet does not yet call this adapter automatically. Linux KWallet may require optional system D-Bus dependencies. See https://keyring.readthedocs.io/en/stable/.

Адаптер дозволяє запам'ятати пароль відновлення лише за явною згодою та після успішного розшифрування; прив'язка до шифротексту і ролі. Не записує пароль у звичайний файл. Не є гарантією апаратного захисту або біометрії; шкідливе ПЗ у тому самому сеансі залишається загрозою. Тести використовують імітації провайдерів; інтеграція в активний гаманець та перевірка реальних системних сховищ попереду.

### Explicit mounted vault and recovery integration / Явний шлях і відновлення

`BLACKCHPOK_VAULT_DIR` may specify an existing absolute path to a trusted synchronized vault directory on any supported OS. An invalid explicit path does not fall back to another account. The folder's existence does not prove remote upload durability or provider authentication; only use a trusted, configured mount. `BlackChpokChain.prepare_encrypted_key_backup` is an opt-in staging API requiring matching existing local/cloud identities and explicit owner authorization for owner backups. `recover_encrypted_pair` can recover exact key bytes in memory and restore a missing encrypted copy without a plaintext source. Neither is wired into startup/UI; legacy files remain unchanged. Full migration and provider verification are still pending.

Змінна `BLACKCHPOK_VAULT_DIR` задає наявну абсолютну папку синхронізованого сховища для будь-якої ОС. За неправильного шляху автоматичний перехід до іншого сховища заборонений. Реалізовано API підготовки копій у ядрі та відновлення з шифротексту без відкритого файлу; автоматичний вхід і видалення старих копій ще не активовано.

### Backup UI / Інтерфейс резервного копіювання

The Wallet & Key page now exposes an explicit encrypted snapshot action with masked recovery phrase confirmation, a separate owner opt-in visible only to a verified owner, and fresh TOTP verification when configured. It calls the chain's staging API, which independently checks identity, copy equality and 2FA before writing. This is not active key migration: plaintext originals and historical plaintext backups remain, and subsequent wallet changes may make a staged snapshot stale. Conflicting snapshots are not automatically overwritten; updating snapshots safely and enabling encrypted-only startup remain future work. The UI reports only local/mounted-folder verification, not remote upload completion. No real keys are used in tests.

### Immutable backup revisions / Незмінні версії резервних копій

The backup UI creates an explicit new snapshot under `encrypted_key_revisions/<random revision ID>/` in each vault. The previous snapshot is never replaced. Recovery selects an explicit revision ID and authenticates the ciphertext before restoring a missing copy. Each snapshot has its own recovery phrase, and an interrupted multi-file snapshot may be incomplete; no automatic latest-version selection or rollback protection is claimed. Existing legacy encrypted snapshots remain readable. Encrypted recovery evidence blocks fresh wallet generation when the plaintext wallet is missing, including in the configured cloud folder if accessible. Encrypted-only startup and migration remain pending. No plaintext originals are removed.

### Authenticated revision manifests / Автентифіковані маніфести версій

New revisions include an AES-256-GCM / Argon2id encrypted manifest containing the revision identifier, declared roles and SHA-256 digests of the exact encrypted key files. It is written after the declared keys and independently verified. Recovery authenticates all declared files before restoring missing copies; a mismatched revision ID, substituted ciphertext, incomplete owner snapshot or conflicting copies fail closed. Snapshots made before manifests require explicit legacy recovery (`allow_legacy=True`), never an automatic fallback. `verify_revision_checkpoint` returns a ciphertext digest which may be retained in a separate trusted store and supplied as `expected_manifest_sha256` on recovery. This detects rollback relative to that trusted checkpoint, but does not establish freshness on a new device without an independent anchor. It is not yet integrated into an active wallet or automatic checkpoint storage. No plaintext is deleted and no ledger rules change.

Нові версії мають зашифрований маніфест, який прив'язує ідентифікатор версії, ролі та хеші шифротекстів. Відновлення перевіряє весь знімок перед записом. Захист від відкату діє відносно незалежно збереженої контрольної суми; автоматичне збереження контрольної точки й активна міграція ще попереду.

### Native trusted checkpoints / Довірені контрольні точки пристрою

The native credential-store adapter can now explicitly pin an authenticated revision to a wallet address, and recover only that pinned revision. Advancement requires the previous trusted checkpoint and verification of the previous and new snapshots, preserving wallet identity, existing protected fields and any previously pinned owner key. A malformed or unavailable store fails closed. This is a library-level integration; checkpoint enrollment and recovery are not yet wired into the wallet UI or startup. It does not prove chronological freshness or prevent rollback by an attacker controlling the OS credential store, nor provide cross-device monotonic counters. Explicit checkpoint advancement is not automatic latest-version selection. Tests use mocked native stores and synthetic credentials only.

### Encrypted startup preflight / Попередня перевірка зашифрованого запуску

The native checkpoint reader now supports explicit recovery credentials or an opt-in remembered credential for the exact pinned wallet ciphertext. It authenticates the complete revision and its wallet address in memory, without writing plaintext or repairing missing files. `BlackChpokChain.verify_encrypted_wallet_startup` compares the resulting dictionary with the running wallet, including security settings, and refuses stale or conflicting snapshots. This API is a read-only preflight, not encrypted-only startup. All live wallet writers and background synchronization must be migrated before activation. Native enrollment is not transaction/2FA authorization, and a shared owner/wallet snapshot passphrase is not independent owner isolation. No automatic enrollment, migration or real credential access in tests.

### Wallet storage boundary / Єдиний інтерфейс збереження гаманця

The chain now routes ordinary wallet metadata reads and updates through validated storage methods. Named-field updates preserve unrelated and future metadata, refuse identity replacement and refuse removal of existing protected fields. Missing or invalid wallets are not silently created by preference setters. Incomplete password-verifier metadata is not authorization. The backend remains the legacy JSON writer; existing plaintext files and backups remain. Initial provisioning and legacy restore, discovery, owner key access, synchronization, cross-process concurrency and encrypted-only activation still require separate review. No consensus changes or automatic migration in this step.

### Legacy recovery safety / Безпека старих форматів

Legacy wallet discovery validates candidates and refuses ambiguous wallet copies; non-destructive migration preserves the legacy wallet and split identity files. Unknown split identity metadata is not silently replaced. Legacy encrypted exports are incomplete snapshots: the compatibility restore method verifies the active wallet identity and existing authenticator (including its ledger commitment where present), never replaces active wallet metadata, and restores only a missing, canonically validated owner key when authorized. This deliberately restricts old restore semantics; full wallet recovery uses the portable revision mechanism and still requires startup integration. Legacy sources and plaintext backups are retained; cross-process locking and encrypted-only activation remain pending.

### Encrypted preference commits / Зашифрований запис налаштувань

`commit_pinned_wallet_preferences` writes a new immutable encrypted revision, verifies both mounted copies and their manifest, then advances the trusted native checkpoint. A failed preparation leaves the prior revision authoritative. A native-store write/readback failure may leave commit status uncertain; reopen from the actual checkpoint rather than assuming rollback. The API rejects stale expected checkpoints, identity changes, credential changes and weakening authentication preferences. Existing explicit wallet-only device enrollment can be extended to a new ciphertext before the checkpoint changes; old enrollment records and older snapshots are retained for now. Owner snapshots require manual recovery credentials for updates, and their owner bytes are preserved. This is a storage-layer API, not yet called by active wallet startup or preference setters. The in-process lock is not a cross-process transaction or remote cloud durability guarantee. Credential rotation, actual OS-store integration testing, encrypted-only activation and cleanup remain pending.

### Native process transaction lock / Міжпроцесний замок

Checkpoint reads, enrollment, recovery, pinning and encrypted preference commits now share one stable per-user local OS lock, in addition to the existing in-process lock. Windows uses non-blocking byte-range locking; Linux/macOS use flock. A busy or unavailable lock is an error, not a fallback. The stable lock file contains no key data and is not deleted on release; the OS releases the handle at process exit. Tests launch disposable child processes and simulate interruption. This protects cooperating processes using the same local lock path, not different devices, malicious same-user software or arbitrary external keyring writers. It does not yet lock the legacy wallet writer or activate encrypted startup. The lock path must reside in a trusted local filesystem.

### Explicit encrypted storage session / Сеанс зашифрованого сховища

The new EncryptedWalletStorage backend reads and commits wallet-only preferences through the native checkpoint and enrolled credential, verifying both mounted copies. It retains no decrypted wallet dictionary or passphrase as object state, refuses stale checkpoints and closes on any read/commit error. The chain exposes an explicit preview that checks equality with the current wallet; it does not install the backend into the running node or switch its writers. No production migration or live preview should be used until activation is complete. Shared-passphrase owner snapshots are now denied by wallet-only enrollment; existing stored enrollment credentials are not automatically revoked. Owner-specific storage, independent owner credentials, active ledger integration, cloud repair and coordinated activation are still pending. Tests use synthetic fixtures and mock credential providers.

### Independent owner revisions / Незалежні резервні копії OWNER

New backups made through the chain and cabinet use a wallet-only revision and, when explicitly requested by a verified owner, a distinct owner-only revision under `encrypted_owner_revisions`. The owner phrase must differ from the wallet phrase; users must choose independently generated strong phrases (string inequality alone cannot ensure entropy). The owner manifest binds the canonical owner public key, revision ID and ciphertext digest. Recovery requires the explicitly retained owner manifest digest and owner phrase, without native wallet enrollment or plaintext writes. The cabinet displays the owner revision and digest for independent safekeeping. Prior combined snapshots remain readable for compatibility but are not retroactively isolated. A failure between wallet and owner backup creation can leave a valid wallet-only revision; no prior snapshots are deleted. This is backup/recovery infrastructure, not active owner signing or automatic migration. Actual credential-store integration and plaintext cleanup remain pending.

### Independent encrypted owner signing preview / Перевірка зашифрованого підпису OWNER

EncryptedOwnerSigner verifies both owner revision copies against an independent trusted manifest digest, decrypts only in memory, validates the canonical Ed25519 identity, and verifies the resulting signature. The owner passphrase is supplied explicitly for each signing call; no native wallet enrollment is used. BlackChpokChain.verify_encrypted_owner_signing retains existing owner authorization and authenticator checks (including the current wallet ledger commitment) and signs a random domain-separated challenge, never a transaction. Real mint, governance and transfer operations still use the existing owner backend. The preflight requires the legacy owner key to remain available; it is not automatic migration or live encrypted signing. Tests use synthetic owner credentials only. Python memory cannot guarantee secure erasure of immutable strings.

### Explicit encrypted owner ledger operations

Mint, governance and treasury transfer now accept an explicit per-call encrypted owner authorization tuple (revision, independently retained manifest digest, owner recovery phrase). The encrypted path revalidates wallet identity, account, canonical owner key and applicable authenticator commitments, and never falls back to a plaintext owner key. It uses the existing block signature format and full ledger validation before committing the candidate. The ordinary UI and startup still use legacy owner selection; no automatic activation or credential persistence is introduced. Encrypted authorization is not a general-purpose replacement for OS account authentication and does not fix historic ledger incompatibilities or establish cryptographic freshness without an independent checkpoint. All regression fixtures use disposable keys.

### Owner operation dialog / Вибір ключа для операцій OWNER

The cabinet's mint, governance and owner transfer handlers offer an explicit per-operation choice of encrypted or legacy signing. Encrypted signing asks for the independent revision ID, externally retained manifest digest and masked owner phrase; cancel, invalid input, revoked owner access or backend error aborts without retry or fallback. The UI checks owner access again after prompts and requests an authenticator when the current wallet or treasury has a binding. Ordinary members do not receive owner prompts. No passphrase or checkpoint is persisted by the dialog. The OWNER tab still requires legacy synchronized owner authorization; this is a transitional UI, not encrypted-only login or migration. The existing background sync, old owner key and ledger remain unchanged. UI tests use mock providers and no live transactions.

### Short-lived encrypted owner UI authorization

An explicit encrypted-owner login can issue a domain-separated Ed25519 proof valid for 120 seconds without the legacy owner key. The proof binds the wallet data, account, current authenticator commitments, mounted vault path, owner ciphertext digest and independent manifest checkpoint. Role checks verify expiry, signature and both encrypted copies, without retaining the recovery phrase. The cabinet offers access when a local owner revision directory exists; the directory alone grants no privileges. In an encrypted UI session mint, governance and treasury transfer require the owner recovery phrase again and do not offer legacy fallback. Existing non-signing owner-only tools and creation of new owner backups still require legacy authorization; ordinary member login and background plaintext synchronization are unchanged. This is not automatic startup, cross-device session revocation, or plaintext migration. Tests use synthetic keys and mocked GUI prompts.

### Current wallet device enrollment / Реєстрація пристрою

The cabinet now exposes an explicit enrollment action. It requires a wallet-only encrypted revision exactly matching both active plaintext copies, consent, and the existing verified authenticator when bound. The native-store transaction authenticates both encrypted copies, stages and verifies the unlock credential, then pins the revision; it refuses to replace an existing different checkpoint. A post-enrollment preflight verifies opening without reentering the phrase. Failure never claims enrollment success, but a native write/readback interruption can leave a staged credential or uncertain checkpoint. This prepares automatic encrypted opening; the ordinary startup, active wallet writers, legacy sync and plaintext storage remain unchanged. Existing bound encrypted TOTP without an independently verifiable commitment is deliberately refused until a dedicated recovery flow is available. Real native providers still need live integration testing; tests use synthetic keys and mock providers. No real keys were accessed or deleted during development.

### Explicit encrypted chain startup / Явний запуск зашифрованого гаманця

BlackChpokChain now accepts an explicit encrypted_wallet_address constructor argument. It loads only an enrolled wallet-only revision, requires the existing ledger and both mounted copies, preserves the user identity and does not discover, migrate or synchronize legacy keys through this path. Wallet reads and supported preference updates use the encrypted backend. Legacy owner authorization, legacy backup/export/restore, new 2FA binding and unsupported credential writes are refused in this mode. Existing authenticator metadata and ledger commitments are checked; a missing/corrupt encrypted copy fails without reading retained plaintext. This is an integration-test entry point, not the ordinary IDE startup or a persisted activation flag. Do not enable it for a production wallet yet: remaining GUI and external sync entry points, credential rotation, operation-wide authorization and persistent mode selection still need integration. Existing plaintext files are retained. Tests use disposable ledgers, wallets and mocked OS stores; no actual user credentials were accessed.

### Cabinet and chat authentication storage boundary

The numeric authenticator dialog now queries the selected wallet storage backend instead of checking for a legacy .key file. Submitted codes use the chain's login verification and lockout check, with wallet identity and available ledger commitment validation. Cabinet/chat entry rejects missing bound authenticator material, cancellation and rebind sentinels; legacy short-lived login caching is address scoped, and encrypted mode requires fresh confirmation for each new window. A preference save no longer extends an authentication session. Cabinet polling and chat refresh use sync_wallet_storage rather than directly invoking plaintext reconciliation. This is a partial GUI integration; ordinary startup activation, all external callers, secure credential rotation, background session expiry and ledger-level chat authorization still require review. Tests use disposable data and mocked prompts; no real keys or OS credentials were accessed.

### Encrypted application password/PIN rotation

The explicit encrypted-chain rotation API verifies the current application password/PIN against the pinned revision under the native transaction lock, requires the current authenticator when bound (including the authenticator vault PIN for nested encryption), and upgrades the application verifier to Argon2id (64 MiB, 3 iterations, 4 lanes, 16-byte random salt). Existing PBKDF2 verifiers remain readable. The new revision preserves identity and all unrelated fields; it uses the same staged-copy and checkpoint publication mechanism as preference updates. The separate recovery phrase and authenticator vault PIN are not rotated; previous snapshots and their verifiers remain accessible with recovery credentials. This is not a revocation mechanism for old backups. The active GUI has not been connected to this explicit rotation API. First-time setup without a previous verifier requires explicit consent and any bound authenticator. Native credential access and ledger-binding changes remain separate. Tests use disposable wallets and mocked stores.

### Authenticator protection rewrap / Зміна захисту Authenticator

The encrypted wallet can re-encrypt its existing bound TOTP secret using a distinct long inner vault phrase (minimum 16 characters), instead of a short PIN. Current application credentials, existing inner vault credentials where present, and the current authenticator code are verified; ledger commitments are checked. The authenticated secret and ledger binding are unchanged, so no cross-file ledger transaction is needed. Old encrypted revisions remain accessible with their old credentials. The new encrypted-mode cabinet actions expose both application password/PIN rotation and authenticator rewrapping, and the authenticator dialog supports the new phrase format. The legacy mode remains unchanged. Actual replacement of a TOTP secret is deliberately not implemented here: the existing binding block signature message does not include the commitment payload, and a secure protocol migration and crash-safe ledger/checkpoint coordination must be designed before enabling rebinding. Ordinary startup selection remains pending. All tests use synthetic credentials.

### Versioned authenticator binding (v2)

New locally generated CHPOK_2FA_BIND blocks use 2FA_COMMIT_V2:<64 lowercase hex digits>. The Ed25519 message includes the exact commitment payload as a suffix to the existing transaction message. The full ledger validator enforces the payload format, zero monetary/token fields, and the matching signed message. A historical v1 binding remains readable and can be upgraded to v2 with the same commitment; v2-to-v1 downgrade and a different v2 commitment for an already bound address are rejected. The local binding writer audits the candidate before publishing it, and refuses secret replacement. No existing block is rewritten. This is a staged protocol change: older peers will not accept v2 signatures, so a coordinated network upgrade and explicit legacy acceptance cutoff/checkpoint remain necessary. Historical v1 commitments are not retroactively authenticated. The existing public commitment-derived transaction proof does NOT establish knowledge of a TOTP code; it must not be described as cryptographic on-chain 2FA. Local authenticator checking remains separate. Crash-safe credential/ledger coordination and actual secret rebinding are still pending. Tests use disposable keys and ledgers only.

### Network adoption and local V2 binding anchors

Full peer-history adoption now goes through BlackChpokChain.accept_external_chain. Length comparison, full audit, existing finalized hash check, and preservation of all previously observed V2 binding blocks at their original positions are performed under the ledger lock before committing. This prevents a longer otherwise valid history from removing or substituting a locally accepted V2 binding. An honest competing fork that diverges before such an anchor is also conservatively refused; this policy can reduce availability and is not distributed consensus or a trusted external checkpoint. The anchor is derived from the current ledger and is not protection against local disk rollback or replacement. Peer status advertises authenticator_binding_version=2 for informational compatibility only; it is not signed capability negotiation and does not prove enforcement. Historical V1 remains accepted by the audit, and a network-wide activation cutoff still requires a coordinated release policy. No production chain was modified. Tests use disposable histories only.

### Independent ledger anchors, explicit startup selection and encrypted repair

The native credential store can pin the tip of a caller-audited ledger by wallet address. Advancement is explicit, compare-and-set and requires the prior hash at its original height. A configured encrypted startup audits the ledger and requires that prefix; candidate ledger writes also check it. This protects only the pinned prefix, not subsequent unpinned blocks, and is not distributed finality. Startup selection is opt-in through a programmatic preflight, not exposed to the ordinary UI. It verifies the existing synchronized wallet, current application credentials and bound authenticator, exact enrolled wallet snapshot, identity metadata and matching disk ledger before pinning a native ledger anchor and publishing the nonsecret local startup marker. An existing marker must match the native startup selection; invalid markers fail closed. A subsequent ordinary constructor selects the encrypted backend without legacy discovery. The presence of the marker blocks the central legacy sync, discovery, migration, dual-key verifier and atomic wallet writer. The marker is not protected against deliberate deletion or old software; this does not provide a complete migration or universal filesystem rollback defense. OWNER activation is deliberately refused pending its separate migration flow. The active legacy instance must restart after selection; this internal API is not ready for live use until the remaining callers and recovery UI are integrated. Missing encrypted files can be explicitly restored using the enrolled, independently pinned wallet revision and native credential, with no plaintext writes or overwriting conflicts. Historical plaintext files and backup revisions are retained. Tests use mock native stores and disposable data only.

### Startup fence and explicit encrypted repair UI

Startup publication now retains a second independent local activation fence. If either marker survives, legacy paths are blocked; if both are absent but encrypted wallet artifacts remain, the native selection is still consulted. An unavailable native store with encrypted evidence fails closed during startup, including installations with only staged backups. The default live directory's legacy entry points consult the same guard; alternate directories require their local fence for direct legacy calls, while their constructors still validate native selection. The native selection must have both wallet and ledger checkpoints. This is not protection against simultaneous deletion of all local activation evidence and the OS credential record, old software, or same-user malware. Configured repair restores only missing files of the native-pinned encrypted revision. An active repair also requires the same previously opened checkpoint and wallet identity, clears cached nested authenticator state, and closes the old cabinet after success. The cabinet distinguishes legacy backup controls from active encrypted repair and explicit ledger anchor advancement. A failed configured startup can offer ciphertext-only recovery and a restart; it never changes ledger history or silently selects plaintext. Production activation remains programmatic while OWNER migration and remaining authorization paths are reviewed. Tests use synthetic wallets, mock credential stores and mock dialogs.

### Independent OWNER startup policy and MEMBER activation UI

The native startup policy now optionally pins the independent OWNER revision, manifest hash and ciphertext hash together with the wallet address. Old member-only native selections remain readable. OWNER activation preflight requires both matching authenticated legacy owner copies and a fresh canonical Ed25519 proof from the independent encrypted owner revision, plus any bound authenticator. Configured startup verifies the owner ciphertext pair without decrypting it; no owner privilege is granted by metadata alone. Owner login uses the pinned revision instead of asking for revision identifiers, and each owner signing operation still requires the independent owner phrase and configured 2FA. Missing or conflicting owner copies block configured startup and signing. OWNER activation is still a programmatic integration path: the ordinary GUI exposes explicit MEMBER activation only, because legacy owner administrative actions, owner recovery UI, and historical ledger compatibility require further work. MEMBER activation checks an exact enrolled snapshot, current credentials and ledger anchor, stops legacy worker/network services, and requires a restart. Older plaintext files are retained and are not securely erased by this feature. A ledger that fails full signature audit must be reviewed independently, not repaired by rewriting history. The native credential store contains public owner checkpoint metadata, never the owner passphrase. Tests use mock providers and disposable keys only.
