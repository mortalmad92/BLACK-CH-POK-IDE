# Optional PyO3 / Maturin migration bridge

The extension wraps the existing five Point Edit wire operations and five
optional image wire operations; Python validation, preimage checks and fallback
remain authoritative. The independent
Cargo workspace keeps the root dependency-free offline build and Cargo.lock
unchanged. No package download or extension import occurs at normal startup.

The bridge workspace contains an exact copy of the repository's controlling
BCCL-1.0 LICENSE because Maturin rejects a Cargo license path outside this
independent workspace. The root LICENSE remains canonical. Update both copies
in the same change; CI rejects drift and verifies the full license inside the
built wheel before installing or retaining it. This is a packaging repair,
not a license change, distribution approval, or new runtime dependency.

Pinned direct build dependencies: PyO3 0.30.1 and Maturin 1.16.0.
Upstream licenses: PyO3 and Maturin are MIT/Apache-2.0 dual-licensed; verify
the exact versions and all transitive dependencies and retain required notices.
The optional workspace now has a Cargo-generated candidate Cargo.lock captured
from the successful Linux build in Actions run 50296146538. Independent
license/security review and real tests are still required before distribution.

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
sys.path or DLL folders. Current wheels also advertise the bounded image operations (PNG scanline
reconstruction, full-frame decode, RGB crop/resize and PNG row packing).
They use the existing Rust implementation and 32 MiB image limit; old wheels
retain Python image fallback. Local formula extensions remain separate.
The bridge is a candidate, not evidence of release acceptance.

## Native CI candidate

The separate Rust PyO3 bridge candidate workflow builds wheels on Windows, Linux
and macOS. The checked-in Cargo.lock is required and used unchanged; the lock is retained
as a review artifact. The test locates the actual installed extension from wheel
metadata, not the generated Python package's __init__.py. The build itself uses locked offline Cargo after
fetching dependencies. Maturin is version-pinned but the CI bootstrap is not yet
a reviewed hash-pinned package bundle. CI installs only its own wheel locally
and exercises the same explicit hash-bound Python adapter and differential
oracle. Nothing is published to PyPI, installed on the user's PC, or activated
in the normal IDE by this workflow.

## Candidate performance and evidence

The workflow compares eight identical Point Edit workloads (two input sizes,
four operations) with seven timing samples per workload. It requires exact
input/output hash parity and a successful differential oracle before reporting
speedup. There is no performance threshold on shared runners. The candidate
artifact contains the wheel, wheel SHA-256 and JSON benchmark; dependency
metadata and the exact lock are separate review evidence. These temporary CI
artifacts are not released or automatically activated. Cargo metadata records
licenses declared by dependencies, not a legal or security audit. The CI
bootstrap remains version-pinned, not hash-pinned. On the owner's PC, real
measurements may differ; native memory/VRAM are not measured by this benchmark.

The current bridge adds a safe exact-size apply output path: Rust fills the
final Python bytes allocation using the same validated wire parser instead of
allocating a Rust output Vec and then slicing a tagged Python response. Legacy
wheels retain the tagged ABI; ctypes is unchanged. All output length and UTF-8
checks remain. The new CI benchmark measures this change; no improvement is
assumed in advance.

The direct append lane now computes only the validated Rust suffix and fills
one final Python bytes allocation. The original full file is still checked
for UTF-8, NUL, size and unchanged prefix. Python's bounded text validator
also avoids allocating a decoded Unicode copy for ASCII-only files; non-ASCII
inputs retain strict UTF-8 decoding. Existing tagged and ctypes paths remain
compatible. Benchmark evidence is required before claiming a speedup.


## Windows owner hardware test (no installation)

The CI-tested Windows candidate from run 50352407635, revision b0ec714,
is pinned by its GitHub Actions archive digest. From the repository root
on Windows x64 with Python 3.12+ and authenticated GitHub CLI, run:

    python -c "import runpy; runpy.run_path('tests/test_point_edit.py')['run_windows_pyo3_candidate']()"

The helper checks that the local implementation matches that candidate,
downloads the exact Actions archive via gh, verifies the archive, wheel and
extension hashes (including the successful benchmark's extension hash), and
extracts only the native binary into a temporary directory. A separate child
process runs all differential cases and local benchmarks. The JSON report
is retained in a fresh temporary report directory and the extension is
removed after the child exits. No installation into Python, no persistent
environment changes, no automatic IDE or migration activation. If the artifact
expires or implementation changes, the pin must be refreshed from verified CI.


## Explicit hybrid developer session

tools/run_rust_migration.cmd --pyo3 selects the hash-pinned Windows candidate
already tested by the owner. It checks native build inputs and runs both
the native and hybrid 7,489-case oracles in a separate process before
launching the IDE. --pyo3 --overnight is the supervised staging variant.
The session uses native line span/line change, Python append/exact search/
apply, based on the owner's measured workload (not a universal speed claim).
The original full-native mode remains available for benchmarking. The
extension is temporary and no wheel or environment is installed persistently.
Preflight failure uses the existing ctypes launcher; IDE failure is not
silently retried. A verified native backend is still required for overnight
migration. The current pinned PyO3 wheel supports image accelerators.
Formula accelerators still require the separate ctypes build.

Current wheel CI runs the same public image differential tests as ctypes, including 3440x1440 RGB, exact PNG bytes, crop/resize hashes, actual native dispatch and hybrid-policy behavior. Startup checks each advertised image operation before backend selection. The Windows pin now refers to the successful image-enabled CI wheel; owner-side hardware verification remains required. No dependency or lockfile changes.
