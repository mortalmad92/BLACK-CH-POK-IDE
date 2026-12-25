# BlackChpok TLS dependency evidence

State: representative native tests successful for initial isolated probe; retained lock and automated audit pending. No production acceptance.

Exact base 68df6e6b7a9732095a5734970c94e00bb645021a isolated TLS CI 51838824563: all six native jobs success (macOS Intel 160264576638, Windows ARM64 160264576873, Linux ARM64 160264576913, Windows x64 160264576916, Linux x64 160264576933, Apple Silicon 160264577022). Actual logs each 3/3 debug and offline release, 36 executions zero failed/ignored. All six independently generated identical 7608-byte normalized Cargo.lock (extract through final zeroize checksum, exclude subsequent download/tree logs). 34 lock packages including first-party probe; same exact AWS-LC 1.20.0 and aws-lc-sys 0.48.0 as production review crypto. Rustls 0.23.49, webpki 0.103.17, pki-types 1.16.0. Feature trees on all six do not show ring as active; unfiltered metadata includes ring due to optional dependency resolution, and ring plus its platform dependencies remain in the lock/audit scope. Linux actual compiler logs no ring compilation. Do not conflate lock packages with linked runtime code. Prior multi-node CI 51836077531 rerun all 12 job conclusions success; Apple Silicon Crypto 160262751578 actual 127/127 debug and release, completes 1520 representative executions across six targets for that commit.

## Exact lock inventory

Cargo metadata from Linux x64 job 160264576933. Manifest license expressions, not a redistribution legal opinion. All registry entries declare licenses. Retain applicable copyright, license and attribution texts, including bundled AWS-LC notices; select permissive alternatives where available. Exact notice inventory and transitive security scan must pass before distribution. No automatic license reassignment to BCCL.

| Crate | Version | Manifest license | Declared Rust MSRV |
|---|---|---|---|
| aws-lc-rs | 1.20.0 | ISC AND (Apache-2.0 OR ISC) | 1.71.0 |
| aws-lc-sys | 0.48.0 | ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) | 1.71.0 |
| cc | 1.16.0 | MIT OR Apache-2.0 | 1.65.0 |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | 1.32 |
| cmake | 0.1.58 | MIT OR Apache-2.0 | 1.65 |
| dunce | 1.0.5 | CC0-1.0 OR MIT-0 OR Apache-2.0 | Not declared |
| find-msvc-tools | 0.1.18 | MIT OR Apache-2.0 | 1.65.0 |
| getrandom | 0.2.17 | MIT OR Apache-2.0 | Not declared |
| getrandom | 0.4.4 | MIT OR Apache-2.0 | 1.85 |
| jobserver | 0.1.36 | MIT OR Apache-2.0 | 1.85 |
| libc | 0.2.192 | MIT OR Apache-2.0 | 1.65 |
| once_cell | 1.21.4 | MIT OR Apache-2.0 | 1.65 |
| pkg-config | 0.3.34 | MIT OR Apache-2.0 | 1.63 |
| r-efi | 7.2.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | 1.68 |
| ring | 0.17.14 | Apache-2.0 AND ISC | 1.66.0 |
| rustls | 0.23.49 | Apache-2.0 OR ISC OR MIT | 1.71 |
| rustls-pki-types | 1.16.0 | MIT OR Apache-2.0 | 1.60 |
| rustls-webpki | 0.103.17 | ISC | 1.71 |
| shlex | 2.0.1 | MIT OR Apache-2.0 | 1.46.0 |
| subtle | 2.6.1 | BSD-3-Clause | Not declared |
| untrusted | 0.9.0 | ISC | Not declared |
| wasi | 0.11.1+wasi-snapshot-preview1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Not declared |
| windows-sys | 0.52.0 | MIT OR Apache-2.0 | 1.56 |
| windows-targets | 0.52.6 | MIT OR Apache-2.0 | 1.56 |
| windows_aarch64_gnullvm | 0.52.6 | MIT OR Apache-2.0 | 1.56 |
| windows_aarch64_msvc | 0.52.6 | MIT OR Apache-2.0 | 1.56 |
| windows_i686_gnu | 0.52.6 | MIT OR Apache-2.0 | 1.56 |
| windows_i686_gnullvm | 0.52.6 | MIT OR Apache-2.0 | 1.56 |
| windows_i686_msvc | 0.52.6 | MIT OR Apache-2.0 | 1.56 |
| windows_x86_64_gnu | 0.52.6 | MIT OR Apache-2.0 | 1.56 |
| windows_x86_64_gnullvm | 0.52.6 | MIT OR Apache-2.0 | 1.56 |
| windows_x86_64_msvc | 0.52.6 | MIT OR Apache-2.0 | 1.56 |
| zeroize | 1.9.2 | Apache-2.0 OR MIT | 1.85 |

## Security gate

Upstream sources: https://github.com/rustls/rustls/security/advisories ; https://github.com/rustls/webpki/security/advisories ; https://github.com/aws/aws-lc-rs/security/advisories ; https://rustsec.org/ . Known Rustls PQ downgrade and related fixes in 0.23.46 are older than the tested 0.23.49; webpki distrusted intermediates fixed in 0.103.16 before tested 0.103.17. Manual inspection is incomplete. GitHub public advisory API was unavailable through the connector; no claim of zero known vulnerabilities until actual RustSec audit succeeds. CI installs pinned cargo-audit 0.23.0 (free external audit CLI, not a product dependency) in runner temp only, no fix feature, strict --deny warnings; full lock scanned without exclusions or automatic upgrades. Tool build uses runner stable compiler and logs its version, while product probe still tests Rust 1.88. Exact lock retained from actual Cargo output, no synthetic checksums. Added negative ciphertext-authentication regression. All gates rerun on retained graph. No new production dependency, no sockets or deployment. Further prerequisites: actual audit and license notices, bounded handshakes, independent pin provisioning/revocation and real encrypted transport integration.

## 2026-12-25 — bounded TLS handshake gate prototype

Exact base dab9bea3f627f5e8e3eea7e21ada76670af2ad64 CI 51840389114 completed 7/7 jobs successfully: native Windows x64 160269548198, Windows ARM64 160269548242, Linux x64 160269548315, Linux ARM64 160269548308, macOS Intel 160269548322, Apple Silicon 160269548233; each actual logs 4/4 Debug and offline Release, 48 executions, zero failed/ignored, including tampered ciphertext regression. RustSec job 160269548116 loaded 1691 advisories and scanned all 34 lock packages successfully with --deny warnings. Audit-tool installation itself warned of yanked pin-project-lite 0.2.17 and serde/serde_core/serde_derive 1.0.229 in the separate cargo-audit build lock; these are not in the product probe lock. Tool supply-chain upgrade/assessment remains open, not suppressed or silently changed.
Added a private test-only BlackChpok TLS Handshake Gate using existing pinned Rustls factories and real nonblocking std TCP loopback endpoints, no external interface. Own connection and socket until successful exact TLS1.3 / X25519MLKEM768 / AES256-GCM / ALPN / independent peer SPKI checks, with ML-DSA-65 verification enforced by existing config. One bounded TLS write and read per step, 1024-byte step budget, 65536-byte aggregate wire budget each direction, 10-second absolute monotonic timeout checked before and after I/O/crypto, no plaintext before handoff, errors drop connection and socket. Rustls buffer limit and wire quotas are not a total allocation bound. Three tests authored (seven total isolated probe tests): actual loopback mutual TLS plus payload, deadline/capacity/premature handoff, wrong pin rejection over loopback. CI pending. No production manifest/lock change, no new dependency, unsafe or paid resource; all keys ephemeral. Reference-first pinned STABLE light_node/blackchpok_light/transport.py at 40d155931fb66121775cc0b65c0cdcb255c8cdd8 shared absolute I/O deadline and bounded reads; upstream Rustls v/0.23.49 conn.rs/vecbuf.rs for read_tls/write_tls/Connection and vectored writer contract. No production attachment, global handshake pool, OS readiness poller, peer pin lifecycle or final license notice closure. Existing audit result is a point-in-time scan, not a security proof. Local dirty state inaccessible. Next: verify loopback CI, complete license notices and audit tool hygiene, then promote bounded TLS channel into integrated review transport after acceptance gates.

## 2026-12-25 — bounded pending TLS handshake pool

Exact base 12439155e816ead190a44afb76f9a00b3fc3ec65 CI 51842732713 completed 7/7 jobs successfully: Linux x64 160277016410, ARM64 160277016452; macOS Intel 160277016483, Apple Silicon 160277016507; Windows x64 160277016496, ARM64 160277016515. Actual logs each 7/7 Debug and offline Release, 84 executions zero failed/ignored. RustSec job 160277016148 loaded 1691 advisories and scanned 34 retained lock packages successfully.
Added private isolated BlackChpok TLS Handshake Pool around the existing gate. Configurable up to 16 pending gates and 8 construction attempts per rolling second; charge before invoking the trusted connection factory, retain credits after failures/cancellation, reject capacity without allocating TLS state, no packet-derived ID or IP table. Use non-recycled local handles, bounded monotonic start deque, absolute deadline including construction time, explicit expiry/cancellation and one bounded gate step per readiness callback. Completed handshakes remain counted until one-time authenticated transfer; premature transfer preserves pending state, expired or failed gate drops its owned socket. Limits are conservative review defaults, not measured network capacity. Three tests authored (10 total probe tests): 100000 denied starts without factory calls, capacity/cancel/expiry with actual loopback sockets, successful mutual handshake transfer once. CI pending; no new dependencies, unsafe, production attachment or public endpoint. Reference-first current chain/src/blackchpok_adaptive_shield.rs global quota survives reconnect, and pinned STABLE light_node/blackchpok_light/transport.py 40d155931fb66121775cc0b65c0cdcb255c8cdd8 bounded service workers and absolute deadlines. Private factory must be nonblocking and use already vetted configs; pool does not bound OS accept queues, DNS, upstream socket allocations or TLS internal peak memory. Authenticated session capacity after handoff is separate; no per-peer fairness or availability guarantee under flooding, no automatic OS poller. Exact license notice closure and audit-tool supply-chain hygiene remain open. Local checkout dirty state unavailable. Next: verify pool CI and integrate a bounded TLS application channel in isolated review, with production gate unchanged.

## 2026-12-25 — bounded authenticated TLS application channel prototype

Exact base 709530b9374ac05a3aaa1b2e80d2eeffd502bb97 CI 51844173268 completed 7/7 jobs successfully: Linux x64 160281638313, ARM64 160281638440; macOS Intel 160281638280, Apple Silicon 160281638435; Windows x64 160281638334, ARM64 160281638393. Actual logs each 10/10 Debug and offline Release, 120 executions zero failed/ignored. RustSec job 160281638076 loaded 1691 advisories and scanned 34 retained lock packages successfully.
Added private BlackChpok TLS Channel constructed only by completed pool handoff in the isolated probe. Real nonblocking TCP loopback, existing TLS1.3/X25519MLKEM768/AES256-GCM/ML-DSA-65 pinned authentication unchanged. Implements Read/Write with no hidden socket I/O, max 1024 plaintext bytes per call, one bounded encrypted write and read per explicit wire readiness step, no retry loop. Reject a new plaintext write while ciphertext is pending; flush reports local ciphertext drained, not remote receipt. Honor Rustls wants_read, drain pending ciphertext before reads, reduce Rustls outgoing buffer limit to 16384 bytes; these are not a total memory guarantee. On EOF/TLS errors drop connection; conservative peer close discards buffered plaintext. Three tests authored (13 total), pending CI: plaintext API/backpressure/no hidden wire I/O, bidirectional exact short I/O across actual loopback, peer EOF and fail-closed subsequent calls. Reference-first current crypto/src/blackchpok_phase_transport.rs Read/Write contract; pinned STABLE light_node/blackchpok_light/transport.py 40d155931fb66121775cc0b65c0cdcb255c8cdd8 bounded reads/deadlines; pinned upstream Rustls common_state.rs wants_read semantics. No production manifest/lock change, new dependency, unsafe, paid service or public listener. Prototype is not yet attached to Phase Transport; separate owner must drive wire readiness fairly and enforce frame/idle deadlines, connection count and pin lifecycle. Conservative write-first backpressure can stall under simultaneous blocked writers; future integrated deadline and fairness tests required. No claim of full remote peer liveness or memory hard limit. Exact license notice closure and cargo-audit tool hygiene remain open; local dirty state inaccessible. Next: verify native CI, integrate authenticated channel with bounded phase vote transport in isolated review, close dependency acceptance gates before production integration.
