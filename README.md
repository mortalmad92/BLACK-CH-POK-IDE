# BlackChpok — native Rust development

**Development version: 0.1.0-dev.21. Not STABLE or production.**

**Continue development** on RUST using [AGENTS.md](AGENTS.md), the [current blockers](docs/blackchpok_handoff.md) and the [three-role build and release checks](docs/blackchpok_roadmap.md). Use historical Python for behavior only and reuse reviewed Rust with regression tests.

BlackChpok is a native Rust ecosystem combining a post-quantum blockchain, a lightweight node and an AI-powered IDE. The development branch is RUST; main and STABLE are historical references for this development scope.

| Product | Current development capability | Not yet accepted |
| --- | --- | --- |
| BlackChpok IDE | Native window, editor/browser/search, EN/UK, preferences, Model Hub inspection/unified searchable local catalog, durable queue/history with exact indexed task lookup, guarded agent preparation with independently pinned Windows x64 Engine V5/Guardian profile, retained Explorer and advanced pinned offline Chain and Light Node inspection and explicit Windows service registration/Start/Stop and startup controls | Independent Engine/Guardian runtime admission, ordinary native model Start, final UI/hardware acceptance |
| BlackChpok Chain | Deterministic accounting, canonical multi-asset/replay and cryptographic review, retained archive/service, recovery fences | Live authenticated consensus network, external authority, operational/physical and economic activation |
| BlackChpok Light Node | Native retained-only service, independent receipt recovery, pinned public cache/Explorer consumption | Live synchronized node, full discovery and service installation/operation |

The IDE includes BlackChpok AI Agent, Engine V5, Guardian and Model Hub in the same application; Chain and Light Node are independent native roles. Windows executable names: `blackchpok.exe`, `blackchpok_chain.exe`, `blackchpok_light_node.exe`. No end-user BAT/CMD or Python runtime. Current GUI uses eframe pending a verified native replacement. The architecture targets Windows, Linux and macOS x64/ARM64; platform CI is not physical acceptance.

## Development build

Rust 1.88+ (CI pins 1.88.0), appropriate native platform build toolchain and existing locked dependencies. From repository root:

```sh
cargo build --locked --bin blackchpok
cargo test --locked
cargo test --locked --manifest-path chain/Cargo.toml
cargo build --locked --manifest-path crypto/Cargo.toml --features chain-admission --bins
cargo test --locked --manifest-path crypto/Cargo.toml --features chain-admission
```

`cargo run --locked --bin blackchpok` opens the development IDE. The three product binaries support `--version` (metadata only). Native role build does not authorize a service, live network, genesis, signing, or real data migration. See [deployment](docs/blackchpok_deployment.md) for reviewed retained-only modes and explicit admission requirements. Language maps: `languages/en` and `languages/uk`; additional locales may be copied and translated under the existing language contract.

## Chain and safety

Native asset CHPOK has an immutable lifetime issuance cap of 777,000,000; no live issuance is authorized. Additional native assets, independent transaction authorization, durable recovery, privacy-preserving Internet discovery and bounded old-hardware participation are part of approved scope. No production claim follows from passing isolated CI. The website [BlackChpok](https://blackchpok.pages.dev/) is separate; public retained snapshots are not live network state or wallet authority.

## Documentation

- [Contributor rules](AGENTS.md) and [current handoff](docs/blackchpok_handoff.md)
- [Changelog](CHANGELOG.md) and [acceptance ledger](docs/blackchpok_progress.md)
- [Domain contracts, historical code and exact archives](docs/blackchpok_reference.md)
- [License](LICENSE), [copyright](COPYRIGHT.md), [trademark policy](TRADEMARK_POLICY.md)

The full earlier README is preserved at [README.md](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/9509432fc30f13de1d278b11c1bcd720cc69cef4/README.md). Historical design statements are not current implementation or release evidence.
