# BlackChpok ML-DSA provider evaluation — independent development oracle

2026-12-24. Chain and Shield are independent of AI, cloud and paid services. Production cryptographic provider remains a separate necessary approved security exception, not a hand-written primitive.

## Actual independent check

Executed development-only `tools/blackchpok_mldsa_oracle.py --openssl /usr/bin/openssl` with local OpenSSL 3.5.5 (27 Jan 2026). 15/15 checks: original signature verified before and after 13 rejected modifications (outer domain, length, inner domain, network, actor, nonce, operation, asset tag, amount, signature, other key, truncated/extended message). Synthetic throwaway ML-DSA-65 key pairs only in a private temporary directory, removed on normal completion. No wallet keys, network, payment or production data. 3309-byte signature. Independently encoded exact 173-byte review message SHA-256 81cb26a96ecc9b5ca1826cfb2adf3e9985853c9f7f4bf9d209975389ba00b355. Script uses Python stdlib and an explicitly supplied trusted local executable ONLY for engineering verification; not a runtime dependency or application launcher. The local script executed before publication; compare the stored script with SHA-256 004c10844962afff0aee48d670fb773c8d1d00fc072a207a04669467f002ee8a. A new Rust test compares the complete independent byte vector, not signatures. 40 unique Rust tests authored; new CI pending. Same-provider signing/verification is not an independent algorithm-validation suite and does not prove AWS-LC interoperability.

## Provider candidate and decision gate

Recommend evaluating exactly aws-lc-rs 1.20.0 (upstream latest release inspected 2026-12-24; stable pure ML-DSA-65 verification, empty context). It is a local cryptographic library, not an AWS cloud API or paid service. It uses compiled native C/assembly through aws-lc-sys; the default non-FIPS graph is not a claim of FIPS module certification. Upstream 1.20.0 release lists sys 0.48.0 / AWS-LC 5.16.0 and ML-DSA context cleanup; actual resolved graph may differ and must be locked/audited. Published GHSA-xv35-xp83-5wrf patches older affected cipher versions; absence of that specific issue is not a complete security audit. Do not import the historical private implementation or claim that version selection alone guarantees safety.

Official sources: https://csrc.nist.gov/pubs/fips/204/final ; https://docs.openssl.org/3.5/man7/EVP_SIGNATURE-ML-DSA/ ; https://github.com/aws/aws-lc-rs/releases/tag/v1.20.0 ; https://docs.rs/aws-lc-rs/1.20.0/aws_lc_rs/signature/index.html ; https://github.com/aws/aws-lc-rs/security/advisories/GHSA-xv35-xp83-5wrf ; https://github.com/aws/aws-lc-rs/security/advisories .

No new dependency added; AGENTS requires approval of the security-provider exception. After approval, isolate the adapter and exact lock graph from the dependency-free core; audit licenses/advisories and native build inputs, test real OpenSSL-produced vectors with the Rust provider, official NIST ACVP vectors, negative cases, Windows/Linux and old CPU capabilities. No fallback, no shell or external executable in production signature checks. Native issuance stays locked. No release or real chain activation.

## Owner approval and implementation follow-up

AWS-LC-RS 1.20.0 exception approved on 2026-12-24. See [shared crypto](blackchpok_crypto.md) for the new adapter and test gates. Existing independent oracle byte-compatibility test passed prior Windows/Linux CI (40/40 per configuration); direct cross-provider signature acceptance remains pending.
