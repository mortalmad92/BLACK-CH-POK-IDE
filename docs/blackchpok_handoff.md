# BlackChpok engineering handoff

RUST 0.1.0-dev.21 · reviewed through b9fe88abd275d611a7c11ae3929cc731516348cf · development only.
Check newer runs before acting. Follow [AGENTS](../AGENTS.md) and the [delivery order](blackchpok_roadmap.md).

## 1. Chain and Light Node recovery

[Platform 53163677088](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/53163677088) failed on Linux x64 at b9fe88a. The child exceeded the rejection deadline at crypto/tests/blackchpok_archive_process.rs:2334. The shared assertion cannot identify which input timed out or prove that a service started.

Run from the repository root on an isolated Linux host with role leases provisioned as in [Platform Verification](../.github/workflows/blackchpok_platform_verification.yml). The test is ignored by default. Require one pass and zero ignored tests.

    cargo test --locked --manifest-path crypto/Cargo.toml --features chain-admission --test blackchpok_archive_process blackchpok_native_roles_export_and_independently_verify_two_blocks -- --exact --ignored --nocapture

Label the tampered, symlink and replay calls separately. Trace the failing child through validation, lease acquisition and service startup. Fix the cause and require prompt rejection, unchanged head and journals, valid resume once and correct restart. Confirm the named test actually ran. Compare the historical STABLE recovery hints with current Rust receipts only for behavior. Never treat a hint as a checkpoint.

## 2. IDE and Guardian

[Native Bridge 53162828624](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/53162828624) failed at 2c26701 on Windows x64. The hosted Guardian integration returned ContextFull at src/blackchpok_native_bridge.rs:608 with the 8192-token fixture. Identify the exact return in src/blackchpok_agent.rs using bounded counts for events, bytes, prompt tokens, output reserve and retries. Keep private content out of logs.

Compare STABLE 40d1559 rust/blackchpok_context_policy.rs with src/blackchpok_context.rs and main 143591b tests/test_context_policy.py for continuation and long-turn behavior. Port applicable cases to Rust. Re-run blackchpok_v5_hosted_guardian_integration in the native bridge workflow with the pinned model and isolated compiler. Preserve strict action validation and approval boundaries.

## Integration and evidence

The next deliverable is the three-role preview in the roadmap. Hosted LPAC compilation and isolated TLS checks do not establish installed operation. [TLS 53163677169](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/53163677169) passed at b9fe88a. Keep the [ledger](blackchpok_progress.md), [source index](blackchpok_reference.md) and [prior technical notes](https://github.com/mortalmad92/BLACK-CH-POK-IDE/blob/b9fe88abd275d611a7c11ae3929cc731516348cf/docs/blackchpok_handoff.md) available for details.
