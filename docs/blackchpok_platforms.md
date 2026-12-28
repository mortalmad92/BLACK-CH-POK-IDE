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

## Compact systems, SBCs and accelerator coverage

The owner's maximum platform coverage includes single-board computers, mini PCs, compact AI workstations and NAS/server appliances, selected by measured OS/CPU/accelerator capabilities, not a model-name whitelist. Maintain generic CPU-only operation where the required cryptographic provider and OS safety boundaries are supported; use the same protocol and verification rules. These hardware families are acceptance candidates, not certified devices.

| Device family | Native target / acceptance focus |
|---|---|
| Raspberry Pi 3/4/5, Compute Modules, Zero 2 W | Raspberry Pi OS ARM64 where supported; ARM32 fallback separately verified. Light Node first, subject to memory, crypto, storage endurance and bandwidth gates. Original Pi/Zero ARMv6 and Pi 2 variants require exact CPU/ABI/OS and provider testing; no blanket support claim. |
| Orange Pi, ROCK Pi, Radxa, ODROID, other ARM SBCs | Maintained Linux ARM64/ARM32, board-specific kernel and driver support; no dependence on board vendor. |
| Intel NUC-class, ASUS, Beelink, Minisforum, GMKtec, other Intel/AMD mini PCs | Windows/Linux x86_64; CPU-only Light Node, resource-qualified Chain and IDE. |
| Apple Mac mini / Mac Studio | macOS Intel or Apple Silicon as appropriate; separate Metal runtime evaluation. |
| NVIDIA RTX Spark N1X, Qualcomm Snapdragon X PCs | Windows ARM64; CPU code and GPU/NPU acceleration are independent acceptance gates. RTX Spark uses Grace Arm and Blackwell RTX GPU with shared memory; validate native NVIDIA driver/CUDA API availability, not x64 emulation. |
| NVIDIA DGX Spark and compatible GB10 OEM systems | Linux ARM64 / DGX OS; separately verify native CUDA and unified-memory accounting. |
| NVIDIA Jetson Orin/Thor families | Maintained vendor Linux ARM64, exact JetPack/driver ABI, thermal/power constraints; CPU fallback only when safe. |
| NAS / home servers / thin clients / RISC-V SBCs | Maintained compatible OS/ISA; no mandatory display, accelerator or AI inference for Light Node. Vendor appliance restrictions, secure persistent storage and actual provider support require tests. |

Runtime acceleration is independent from CPU/OS portability: evaluate NVIDIA CUDA (including Windows ARM64 RTX Spark and Linux ARM64), AMD ROCm/HIP where officially supported, Vulkan compute on compatible AMD/Intel/other GPUs, Apple Metal, and supported NPU backends (e.g. Qualcomm/Intel/AMD) individually. These are candidates, not implemented backends or authorization for new libraries, downloads, accounts or paid SDKs. Detect actual device, driver/API, supported tensor operations, memory topology and precision; unknown or unsupported acceleration must not silently claim readiness. Use existing automatic resource admission, account unified memory once, preserve OS and Chain/Light Node headroom, avoid mandatory accelerator on Chain and Light Node. Do not require GUI/IDE runtime on headless nodes. No weakened crypto, arbitrary drivers or network scanning. No per-brand forks or artificial minimum GPU. For very low RAM devices, fail closed or defer optional work, never skip required proofs/signatures.

Physical acceptance per device family: native host/CPU features; actual link/run with approved provider; idle and peak RAM/CPU/network; storage write amplification and recovery; thermal throttling; network reconnect; OS security lifecycle; GUI/backend and model correctness if appropriate. No physical boards or accelerators tested by this change. References: https://www.raspberrypi.com/software/operating-systems/ ; https://www.raspberrypi.com/news/raspberry-pi-os-64-bit/ ; https://docs.nvidia.com/rtx-spark/rtx-spark-porting-guide/latest/overview.html ; https://www.nvidia.com/en-us/products/rtx-spark/specifications/ ; https://www.nvidia.com/en-us/support/dgx-spark/ ; https://build.nvidia.com/rtx-spark/pair .

## CI evidence — native Linux ARM64 and source portability

Exact prior commit decdbf6d7e1e854fe0b4c2e8cacbb871c4934778: Chain run 51653640376 succeeded on all six native host entries. Actual Linux ARM64 job 159665527194 host assertion passed and logs show 40 passed, zero failed/ignored in each debug/release run. This is a hosted Linux ARM64 machine, not a physical Pi/Jetson/Spark. Portability run 51653640557: 15/16 source checks passed, including arm-unknown-linux-gnueabihf and armv7-unknown-linux-gnueabihf (job 159665527412). Other successful groups: musl 159665527966, server-cpus 159665527868. Unix job 159665527770: x86_64 FreeBSD/NetBSD/illumos passed; aarch64-unknown-freebsd blocked because Rust 1.88.0 has no prebuilt target artifacts. Preserve that visible blocker; no unsupported toolchain upgrade or fake pass. Current full platform run 51653640402 pending at inspection. No full provider/IDE or physical-device acceptance claimed.

Hardware signer/authenticator/archive adapters require separate model, firmware, exact cryptographic capability and OS/architecture verification on the mandatory native targets. No Bluetooth discovery, forced purchase, automatic firmware updates or support inferred from host CI. See [hardware recovery](blackchpok_hardware_recovery.md).

## 2026-12-28 — FreeBSD ARM64 source-check toolchain exception

Exact S46 candidate eede0a87e30491ce1ee3d1762900cb8751fd11da, portability job 161971587518: FreeBSD ARM64 blocked before compilation because Rust 1.88.0 has no prebuilt target artifacts. The other three Unix targets and all three other groups passed. Rust now documents aarch64-unknown-freebsd as Tier 2 with host tools (https://doc.rust-lang.org/stable/rustc/platform-support/freebsd.html); Rust 1.100.1 is an official stable release (https://blog.rust-lang.org/releases/latest/). Use the exact 1.100.1 Linux x64 host toolchain exclusively for FreeBSD ARM64 source check, with the same --all-targets --offline --locked command and strict failure handling. Exact availability and successful compilation remain to be demonstrated by CI; no source or native runtime credit until actual success. All native/other target checks and the package rust-version retain 1.88.0; no dependency, runtime or MSRV change. A specific [blackchpok-freebsd-ci] commit marker in the existing portability workflow requests just the missing target, avoiding repeat runs of successful groups; the full milestone still checks all 16 and takes precedence. S46 candidate remains immutable, including its recorded failed job.
