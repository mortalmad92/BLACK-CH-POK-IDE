# BlackChpok RUST handoff

2026-12-24 — base `010137e4ac6914ca1377d83b012c2c85091b7b94`.

- Owner decisions: first-party filenames use `blackchpok_`; official chain name BlackChpok Chain, native ticker $CHPOK (CHPOK), additional native-issued fungible assets required from the initial architecture.
- Rename the existing Rust entrypoint to `src/blackchpok_main.rs` without changing its bytes. Cargo explicitly selects it and disables automatic binary discovery. Keep established tool/legal filenames as documented exceptions.
- Add binding contributor instructions and an initial protocol design. Existing `eframe` dependency and visual code remain unchanged; native replacement is future verified work.
- Verification: source identity and manifest path to be checked against the committed tree. No local Rust compile, UI execution, protocol implementation, token issuance, live genesis, website deployment or old-chain mutation in this slice.
- Next: specify canonical transaction/asset encoding, state-machine invariants and vetted post-quantum provider interface; implement isolated testnet core with Rust tests. Preserve existing visual foundation.
