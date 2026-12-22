# Guardian local container backend

Custom Python tools are denied by default until a trusted local operator provisions the isolated backend. There is no automatic Docker installation, image pull, daemon startup, or host execution fallback.

Use a reviewed, locally available Linux Python base identified by immutable digest and review the Dockerfile and harness before building. The image must include Python at /usr/local/bin/python3. Build from this directory using a trusted local Docker CLI and the reviewed base; record the resulting local image ID (sha256: followed by 64 lowercase hex digits). Configure the following environment variables **before launching IDE**, outside the project:

- BLACKCHPOK_GUARDIAN_DOCKER: absolute path to the trusted Docker executable.
- BLACKCHPOK_GUARDIAN_IMAGE: reviewed local image ID.
- BLACKCHPOK_GUARDIAN_APPROVED: 1, only after operator isolation checks.

The adapter uses the local Docker Desktop Linux engine pipe on Windows and /var/run/docker.sock on POSIX. The existing CodeMesh adapter enforces Linux resource controllers and seccomp preflight, no network, no host mounts, read-only root, unprivileged UID, dropped capabilities, limited scratch storage and bounded output/time. A failed cleanup blocks further runs in that IDE process. An operator must inspect and resolve the local daemon state before restarting.

Custom tools receive reviewed JSON arguments, not the workspace or the host environment. Tools requiring host filesystem/network access cannot run via this backend; use separately designed permission-controlled host APIs instead. A Docker container is not a VM and does not protect against a compromised daemon or kernel. Physical isolation acceptance and host protection against an agent running arbitrary shell/project code remain separate open gates.

Windows skill approval and custom tool code also use the system AMSI interface. A provider error or blocked/suspicious result denies these paths; a clean result is not proof of safety. The OS/provider may have its own cloud protection policy. No equivalent platform scanner is implemented here for Linux/macOS.

References: https://learn.microsoft.com/en-us/windows/win32/amsi/antimalware-scan-interface-portal and https://learn.microsoft.com/en-us/windows/win32/api/amsi/nf-amsi-amsiscanstring .


## Bounded project unittest snapshots (host API)

The separate `BLACKCHPOK_GUARDIAN_TESTS=1` setting is an explicit operator
opt-in, in addition to the existing container approval. Rebuild and review
the image after the harness change; old images cannot execute the new protocol.
The host API `guardian_sandbox.run_python_snapshot(root, files, test_file)`
accepts an explicit list of at most 32 UTF-8 Python files, with a combined
64 KiB limit. It sends only those bytes, rejects linked/sensitive files and
invalid paths, and loads exactly one selected unittest module with a fixed runner in the disposable
container. Empty and wholly skipped suites do not count as success. No host execution, dependency installation, network, mounts or
automatic file discovery is allowed. Results carry hashes of the copied files,
not a claim that the live workspace or full project was tested.

The agent exposes the fixed `isolated_python_tests(files, test_file)` tool
only when project test configuration is approved. Explicit no-test/no-command
and read-only restrictions remain enforced. The tool does not accept a shell
command or model-supplied cancellation callback. The host compares selected
file hashes after the run and refuses stale evidence. A selected test snapshot
does not satisfy a generic shell/build command requirement. The distinct
`isolated_test_success` evidence contract requires fresh hashes for all
changed files when combined with a file-change requirement. A successful
child exit is not proof that untrusted test code is honest. Physical
container isolation and end-to-end acceptance remain required.


## Rust metadata snapshots (migration only)

The separately approved Rust route requires BLACKCHPOK_GUARDIAN_RUST=1
and the existing approved local Guardian image. The image must contain the
updated harness and the actual Rust 1.85.1 compiler at /usr/local/bin/rustc;
a Python-only image will not suffice. Provision and verify the immutable
image externally; no automated pull, install or fallback to host compilation
is performed. This route sends a bounded candidate source only, invokes fixed
rustc metadata flags without Cargo, linking, dependencies or execution, and
returns the source SHA-256 and bounded error codes. Updated harnesses also
return bounded primary line/column positions, without diagnostic text or paths.
Older approved images remain compatible but do not supply positions. Rebuild
and independently review the local image to enable the new diagnostic fields. The candidate remains
review-only regardless of compile status. Linux metadata compilation is
not Windows/macOS acceptance, behavior parity, or integration. Existing
sandbox resource limits may block larger candidates. No sandbox approval is
inferred from a successful host Rust build.


## Optional deterministic Python-to-Rust tools

The migration fast path can use py2many and Depyler as additional candidate
producers. Upstream: https://github.com/py2many/py2many and
https://github.com/paiml/depyler. Both projects advertise MIT licensing; review
the exact release, all transitive dependencies, integrity hashes, required
notices and compatibility before provisioning. No package or upstream code is
bundled by this change. Do not use unpinned uvx/cargo install in the migration
worker.

Provision the reviewed immutable Guardian image with the updated harness,
Rust 1.85.1, and one or both fixed entrypoints /usr/local/bin/py2many and
/usr/local/bin/depyler. Set BLACKCHPOK_GUARDIAN_TRANSPILERS=1 in the trusted
launch environment alongside the existing Guardian Rust approvals. An old
image or absent tool falls back to the ordinary migration route. There is no
automatic download, package execution on the host or dependency installation.
The protocol passes only a bounded source snapshot and requests conversion;
never uses the tool's compile/run mode or executes the generated Rust.

The initial lane is restricted to fresh single-part, single-function source.
A generated candidate must pass the existing static review, supported bounded
expression parity, and separately approved exact-source rustc metadata check
before staging. No automatic integration follows; the normal functional and
acceptance gates remain. Unsupported code uses the usual local/cloud route.
The current rustc metadata gate has no Cargo dependencies: import-to-crate
hints are advisory only. A future offline locked Cargo profile needs independent
supply-chain review, licensing and sandbox acceptance.


## Optional locked Cargo dependency profile

Provision the same reviewed immutable image with /opt/blackchpok/rust-deps/
containing a reviewed Cargo.toml (single library src/lib.rs, build=false, no
workspace/path/git dependencies), Cargo.lock, and complete cargo vendor tree.
Review exact versions, integrity, licensing, advisories and all transitive
sources before provisioning. No packages are bundled or installed by this
change. Existing noexec scratch restrictions and resource limits remain;
profiles requiring executable build scripts/proc macros may be blocked.

Set BLACKCHPOK_GUARDIAN_CARGO_PROFILE in the trusted launch environment to
SHA-256 of (manifest byte length as 8-byte big-endian integer) + manifest
bytes + lock bytes. The approved immutable image binds vendor sources.
The fixed protocol sends only candidate source and that profile hash.
It invokes cargo check --locked --offline --lib --jobs 1 with unsafe_code
forbidden in the candidate, never a model-generated manifest or command.
Unresolved-import META errors trigger this optional check. Its separate
cargo-receipt.json records exact source SHA-256, image and profile; it
does not count as std-only META, functional parity or integration. Existing
quality locks and acceptance gates remain unchanged. Transpiler draft cache
is source- and image-bound and always re-reviewed and recompiled.


## Offline dependency bundle preparation

tools.rust_migration_provision prepares a fresh Docker build context without
installing host packages or changing approvals. Supply bundle.json with
version=1, base (immutable repository@sha256 reference of a reviewed, locally
available Python/Rust image), and files (relative path to SHA-256 mapping).
Allowed paths: wheels/*.whl, bin/depyler, rust-deps/Cargo.toml,
rust-deps/Cargo.lock, rust-deps/vendor/**, notices/**. Include upstream
licenses and transitive notices. Independently review the exact manifest hash,
all artifacts, and their licenses and advisories. The helper verifies copied
bytes, rejects links, uses the existing wheel review and checks pinned Cargo
dependencies. It generates a wheel hash lock, fixed Dockerfile and Cargo
profile hash; it does not fetch or build an image.

Example (substitute reviewed paths and pin):
python -m tools.rust_migration_provision --bundle C:\reviewed-bundle --manifest-sha256 REVIEWED_SHA256 --output C:\guardian-context

Build the unchanged context with a trusted local Docker CLI, --network=none
and --pull=false, using the already locally available pinned base. Independently
review the resulting image ID and test physical isolation and actual tools before
updating Guardian approvals. Optional TRANSPILERS=1 and CARGO_PROFILE=<64 lowercase
hex> registry values alongside the existing IMAGE in
HKCU\Software\BlackChpokIDE\RustMigration are now read by the worker; remove
or update these when changing image. Explicit environment settings win.


### Optional one-command build and smoke

Pass --docker with the absolute trusted local Docker executable to the
provision command. It verifies the reviewed local base digest and rejects
base ONBUILD triggers/volumes, builds the freshly prepared context with
--network=none and --pull=false, records the local immutable image ID, and
runs fixed synthetic metadata, requested transpiler and Cargo checks through
the existing Guardian container backend. Transpiler smoke requires independent
expression parity and metadata success. build-smoke.json distinguishes
build failure, unavailable isolation, failed probes, uncertain cleanup, and
successful smoke. It never overwrites the current approved image or registry.
The build uses the trusted local daemon; build-step network isolation is not
a guarantee that the daemon itself cannot access a network. The reviewed base
must already be present. Physical acceptance, licensing and explicit image
approval remain separate.


The bundle preflight additionally checks every vendored crate's name/version
against Cargo.lock, the registry package checksum in .cargo-checksum.json,
and the exact vendored file inventory and per-file checksums. Extra, missing,
modified or duplicate crates/files are rejected before building. These
consistency checks do not replace independent review of the original crate
archives and the manifest SHA-256.


## Automated acquisition from a reviewed download plan

A single command can now acquire exact reviewed artifacts, create the bundle,
prepare the context and optionally build and smoke the image. The plan uses
JSON {"version":1,"base":"repository@sha256:...","files":{...}}. Each file
entry has its independently reviewed "sha256" and either "local" (the exact
relative destination name under the plan directory) or "url". Remote wheel
URLs must be exact files.pythonhosted.org package URLs; remote notices use a
commit-pinned raw.githubusercontent.com path. Depyler binaries, the manifest
and lock are currently supplied as pinned local files. Cargo registry crates
are automatically fetched from static.crates.io using the exact checksums in
the pinned Cargo.lock. No live resolver, arbitrary mirrors, source builds,
credentials, proxy environment, redirects, or host package installation.
Archives are manually unpacked with path/type/size checks, then matched to
the full lock and per-file checksums. Actual notices and all transitive
licenses must be reviewed as before.

python -m tools.rust_migration_provision --fetch-plan C:\reviewed\plan.json --plan-sha256 REVIEWED_SHA256 --bundle C:\migration-bundle --output C:\guardian-context --docker C:\trusted\docker.exe

The bundle and context must be fresh directories. Transient errors are retried
within the acquisition call, and a failed fetch leaves no published bundle.
A provider Retry-After is not bypassed. The existing approved image remains
unchanged. No real dependency set or independent review pin is shipped by
this change.


The preparation receipt also pins the complete generated context inventory
(including Dockerfile, harness and wheel lock). Build verifies the in-process
pin before contacting the daemon, again immediately before build and after
build before smoke. Extra or changed files invalidate it. This detects
ordinary local mutation, not a hostile concurrent writer; keep the context
in an operator-controlled directory.

### Optional precompiled metadata profile

For independently reviewed and pinned dependencies only, `--precompile-cargo` prepares a fixed offline Docker build step for a synthetic library. With `--docker` this builds dependency metadata as a non-root user with build networking disabled. No candidate source enters that build step. The immutable image carries only Rust metadata from this step (no executable dependency artifacts); profiles containing active procedural macros are rejected. The runtime keeps the existing read-only, noexec, no-network Guardian and uses rustc metadata with fixed extern arguments. This is dependency-aware metadata, not functional acceptance or full Cargo compilation of candidate code. The existing Cargo profile and image approval still require independent review, physical smoke and operator approval. The base must contain the fixed Python/Rust/Cargo paths used by Guardian. No automatic approval.

For the pinned official Rust 1.85.1 x86_64 Bookworm base, Cargo context generation now supplies fixed compatibility links for `/usr/bin/python3` and the real binaries under `/usr/local/rustup/toolchains/1.85.1-x86_64-unknown-linux-gnu/bin` if the harness paths are absent. This does not download or invoke rustup to install tools. The build checks the pinned compiler and Cargo versions and exposes local Docker build diagnostics. Regenerate the context after upgrading the provisioning code; do not edit the prior pinned context in place.

Provisioning normalizes the trusted checked-out Python harness to LF before hashing and building the Linux context, so Windows CRLF conversion cannot corrupt the interpreter line. Smoke receipts expose bounded backend status and typed compiler codes, not raw candidate text or credentials. A failed smoke never activates an image.

Optional compiler machine-applicable suggestion groups are now exported from the isolated Rust metadata and precompiled Cargo checks. Only complete bounded groups targeting the exact candidate file are admitted; the host checks UTF-8 byte boundaries and conflicts. Migration tries a reviewed patch in memory, then uses the existing isolated compile and staged recovery gates. Older approved images without suggestions remain compatible. New suggestion functionality requires a freshly built, independently smoke-tested and explicitly approved image; it never changes the active image automatically.

Newly prepared contexts require a synthetic E0384 negative/repair/recompile smoke for the metadata backend and, when enabled, the precompiled Cargo backend. A missing or incorrect suggestion group, wrong receipt identity, missing typed location or failed recompile prevents a passing smoke report. This uses the same host patch validator and in-memory patch application as the migration engine. Older preparation records remain readable; rebuild from the current trusted checkout to require the new capability. No activation is performed.

For split migration modules, a bounded functional failure in any exact reviewed part prevents a new quality lock even when the whole assembly compiles. Repair trials must retain independently checked behavior; losing bounded coverage of a previously passing changed part is not evidence of improvement. A collection of passing part checks still does not establish whole-module runtime parity. Existing locked snapshots are never silently overwritten.

The bounded non-executing oracle additionally recognizes a single integer comparison returning bool and a single two-branch integer conditional (Python conditional expression or simple return-based if; Rust if/else expression). It probes comparison thresholds and adjacent values, checks Rust integer width on evaluated paths, and rejects unsupported syntax as not-covered. Existing v1/v2 receipts retain their recorded contract; a newly detected regression in a locked snapshot blocks restoration without modifying the snapshot. This is finite synthetic evidence, not general semantic equivalence.

The bounded integer oracle now distinguishes Python floor division/modulo from Rust truncating signed division/remainder in direct integer-return expressions (integer-expression-v3). It uses no floating point for the quotient, rejects unexpected zero division and MIN/-1 overflow, and records Python-undefined inputs as skipped, not successful. Conditional/predicate receipts retain their original integer-control-v3 contract and grammar; division in conditions remains outside the supported subset. V1/V2 and control-v3 locks retain their recorded evidence and new evidence of regression blocks reuse without modifying the golden bytes. Reference: https://doc.rust-lang.org/reference/expressions/operator-expr.html
