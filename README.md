# BLACK CH·POK IDE — RUST

New first-party Rust product foundation. Official blockchain: **BlackChpok Chain**. Native token: **$CHPOK** (symbol CHPOK). Additional independently identified tokens on the same chain are a required protocol capability; nothing has been issued or activated.

The presentation-only shell preserves existing artwork and UI primitives from STABLE commit `40d155931fb66121775cc0b65c0cdcb255c8cdd8`, `rust/native_menu/src/main.rs`. It is not full visual or functional parity. The old Python runtime, migration engine, wallet, chain, filesystem editing and AI services are not included. Empty panels are presentation surfaces, not implemented services.

See [contributor rules](AGENTS.md), [protocol requirements](docs/blackchpok_protocol.md) and [handoff](docs/blackchpok_handoff.md). First-party filenames use `blackchpok_` except established tool/legal conventions. Current visual backend is eframe 0.33.3 pending a verified first-party replacement.

Build: `cargo check`; tests: `cargo test`; run: `cargo run`. Rust 1.88+. The seed has not been compile-tested in this environment. Generate and review Cargo.lock at the first verified build. STABLE and main remain unchanged.
