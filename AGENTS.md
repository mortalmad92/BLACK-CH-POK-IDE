# BlackChpok RUST branch — contributor instructions

Owner decisions, 2026-12-24.

- Work on RUST for the new product. STABLE and main are historical/reference branches for this scope; do not modify, reset or merge them without explicit authorization.
- All first-party source, module, test, asset, script and custom documentation filenames begin with `blackchpok_` (lowercase, snake_case). Preserve the prefix exactly once. Only externally mandated or established tooling/legal entrypoint names are exempt: Cargo.toml, Cargo.lock, .gitignore, AGENTS.md, README.md, LICENSE, COPYRIGHT.md, TRADEMARK_POLICY.md and other demonstrably required tool conventions. Document any additional exception before introducing it.
- The product chain is named **BlackChpok Chain**. Its native token ticker is **$CHPOK** (machine symbol CHPOK). Design native support for additional independently identified fungible tokens issued on BlackChpok Chain from the initial protocol architecture.
- Follow [the protocol requirements](docs/blackchpok_protocol.md). They define architectural direction, not authorized tokenomics or a live network configuration.
- Build a new Rust blockchain first, then a Web Node and explorer on the existing website, Light Node, wallet, IDE and agent/runtime. Old Python and Rust are references only, not translation targets. Preserve their branches and data.
- Aim for zero third-party Cargo dependencies. Prefer Rust std and native platform APIs; never invent cryptographic primitives. Audit and obtain approval for necessary security-provider exceptions. Do not remove the current GUI dependency before a verified native replacement; no flicker acceptance at high refresh rates.
- English code and comments, bilingual UA/EN product. No private keys, paid services, deployment, real issuance, ledger changes or production activation without explicit authorization.
- Pin HEAD, review code and tests, verify changes and update [handoff](docs/blackchpok_handoff.md). Distinguish implementation, tests and acceptance.
