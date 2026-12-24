# BlackChpok platform coverage and portability policy

Owner decision 2026-12-24: maximize supported operating systems and CPU architectures without paid runners, redundant implementations or weaker security. Shared Rust protocol, crypto and networking remain identical across targets.

## Required native CI matrix

All six native 64-bit targets: Windows x86_64 and ARM64, Linux x86_64 and ARM64 (GNU libc), macOS Intel and Apple Silicon. Chain core, approved Crypto and current IDE shell use standard public GitHub runners. Linux ARM64 uses ubuntu-24.04-arm, aarch64-unknown-linux-gnu. Native Chain and Light Node executables when implemented require independent gates. Native jobs retain exact Rust 1.88.0 host/target assertions. Preserve in-progress runs rather than intentionally cancelling them on a new push; GitHub may still replace pending runs. No paid or larger runner.

Linux distributions and devices: prioritize supported Debian/Ubuntu/Mint, Fedora/RHEL-family, Arch-family, SUSE-family and Raspberry Pi OS 64-bit; distro-specific GUI, glibc, packaging, permissions and hardware require actual acceptance. Linux ARM64 is not proof of physical Raspberry Pi or GPU/NPU compatibility. Windows Server and headless Linux service support require separate OS/service tests. WSL2 and ChromeOS Linux environments are compatibility candidates, not distinct native OS ports.

## Additional source-level portability gate

New dependency-free Chain workflow uses Rust 1.88.0 cross-target standard libraries and cargo check --all-targets --offline --locked, without linking or running target binaries. Four independent groups, 16 candidates:

- legacy32: `i686-pc-windows-msvc`, `i686-unknown-linux-gnu`, `arm-unknown-linux-gnueabihf`, `armv7-unknown-linux-gnueabihf`.
- musl: `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl`, `armv7-unknown-linux-musleabihf`.
- server-cpus: `riscv64gc-unknown-linux-gnu`, `powerpc64le-unknown-linux-gnu`, `powerpc64-unknown-linux-gnu`, `s390x-unknown-linux-gnu`, `loongarch64-unknown-linux-gnu`.
- unix: `x86_64-unknown-freebsd`, `aarch64-unknown-freebsd`, `x86_64-unknown-netbsd`, `x86_64-unknown-illumos`.

Every target prints SOURCE_CHECK_ONLY PASS/FAIL; a missing target or failed check is visible and fails the group, never silently skipped. Cross-checking the Chain crate is not acceptance of the crypto provider, platform adapters, binaries, IDE or Light Node. No target runtime tests, emulated execution or new toolchain/dependency changes. Scope additions: old 32-bit Windows/Linux/ARM, musl/Alpine Linux, RISC-V, PowerPC (both endian variants), IBM Z, LoongArch, FreeBSD, NetBSD and illumos. Maintain checked integer math and canonical bytes independent of endianness and pointer width.

## Further port candidates

OpenBSD, additional BSD architectures and other maintained Unix targets may require a native compiler/OS or supported custom Rust toolchain. Do not invent availability of prebuilt Rust 1.88.0 target libraries or weaken crypto for such systems. Android/iOS remain future Internet-only clients, not current mandatory mobile development; browser/WASM is a restricted future client role, not full native validator. No obsolete unsupported OS, bare-metal/no-std or unsafe platform promise. Do not install third-party CI actions, VM providers, paid SDK accounts or volunteer self-hosted runners without separate review/authorization.

## Acceptance

Source check -> native link/build -> target runtime tests -> real approved crypto vectors and dependency audit -> OS security adapters, process lifecycle, crash recovery, network privacy, packaging, representative physical device resource measurements. Record per-role and per-platform evidence separately; no universal compatibility based on Rust target availability. Prefer CPU-only Light Node where resources are constrained, with identical verification requirements. Free software does not imply every hardware platform is available for free testing.

References: https://docs.github.com/en/actions/reference/runners/github-hosted-runners ; https://doc.rust-lang.org/rustc/platform-support.html ; https://doc.rust-lang.org/rustc/platform-support/freebsd.html ; https://doc.rust-lang.org/rustc/platform-support/illumos.html . Exact Rust 1.88.0 target availability is tested by CI; current upstream support tables do not alone prove old toolchain availability.

Exact prior commit b1a512e190f726b48c6ce398cfb2a3a0f0270e38: [Chain CI 51653035747](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51653035747) completed successfully. Actual logs show 40/40 debug and release on each of Windows x64 (159663539238), Windows ARM64 (159663539302), Linux x64 (159663539217), macOS Intel (159663538815), Apple Silicon (159663539234); all five architecture/host assertion steps succeeded, 400 nonempty test executions, zero failed/ignored. [Platform CI 51653035782](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/51653035782) still incomplete at inspection; actual Windows ARM64 Crypto job 159663538880 passed 4/4 debug and release, IDE shell job 159663538474 passed 14/14. No complete platform matrix, physical GUI, release or Light Node binary claimed.

New native Linux ARM64 and cross-target CI not executed at publication. No production release, code/dependency changes, website or real network activation.
