# Optional PyO3 / Maturin migration bridge

The extension wraps the existing five Point Edit wire operations; the Python
validation, preimage checks and fallback remain authoritative. The independent
Cargo workspace keeps the root dependency-free offline build and Cargo.lock
unchanged. No package download or extension import occurs at normal startup.

Pinned direct build dependencies: PyO3 0.30.1 and Maturin 1.16.0.
Upstream licenses: PyO3 and Maturin are MIT/Apache-2.0 dual-licensed; verify
the exact versions and all transitive dependencies and retain required notices.
The optional workspace's transitive Cargo.lock still needs to be generated and
reviewed; do not distribute or enable a wheel before that and real tests.

With the reviewed dependencies and lock available, in an isolated development
environment at the repo root, build with a trusted Maturin installation:

    maturin build --manifest-path rust/python_bridge/Cargo.toml --release --locked --offline

Install the reviewed resulting wheel into a dedicated test environment (no
automatic installation into the IDE). Set BLACKCHPOK_PYO3_POINT_EDIT to the
absolute installed _blackchpok_native extension path and BLACKCHPOK_PYO3_SHA256
to its independently trusted SHA-256. Then from the repository root:

    python -c "import runpy; runpy.run_path('tests/test_point_edit.py')['run_pyo3_adapter_checks']()"

The same explicit environment opt-in applies to a normal IDE launch and the
migration worker. Existing --rust-point-edit takes precedence. Absent or
invalid PyO3 configuration leaves Python selected; no automatic search of
sys.path or DLL folders. The bridge does not select image accelerators or local
formula extensions. It is a candidate, not evidence of integrated migration.

## Native CI candidate

The separate Rust PyO3 bridge candidate workflow builds wheels on Windows, Linux
and macOS. While the lock is absent it resolves a candidate lock in the disposable
CI runner, prints it and retains it as a review artifact. A checked-in lock is
used unchanged when available. The build itself uses locked offline Cargo after
fetching dependencies. Maturin is version-pinned but the CI bootstrap is not yet
a reviewed hash-pinned package bundle. CI installs only its own wheel locally
and exercises the same explicit hash-bound Python adapter and differential
oracle. Nothing is published to PyPI, installed on the user's PC, or activated
in the normal IDE by this workflow.
