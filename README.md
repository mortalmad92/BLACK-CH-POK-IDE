# BLACK CH·POK IDE — RUST

Clean presentation-only foundation for the new Rust product. Existing artwork and UI primitives are extracted from STABLE commit `40d155931fb66121775cc0b65c0cdcb255c8cdd8`, `rust/native_menu/src/main.rs`. The shell uses its default panel layout, colors, bilingual controls, icon and quick-action rendering; it is not full visual or functional parity.

The old Python runtime, migration engine, process launchers, wallet, chain, filesystem editing and AI services are intentionally not included. Empty panels are presentation surfaces, not implemented services. STABLE and main retain prior work. No production or data activation.

Build: `cargo check`; tests: `cargo test`; run: `cargo run`. Rust 1.88+ and eframe 0.33.3. The seed is not compile-tested in the authoring environment. Generate and review Cargo.lock at the first verified build.
