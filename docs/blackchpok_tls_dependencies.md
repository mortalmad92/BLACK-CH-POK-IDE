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
