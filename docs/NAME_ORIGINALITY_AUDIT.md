# Product originality and preliminary naming audit

Date: 2026-12-20. Scope: public-web collision screening, not a legal opinion, comprehensive registry clearance, code similarity audit or proof of worldwide uniqueness. No product or protocol names changed.

| Current label | Finding | Proposed treatment (not approved new brands) |
|---|---|---|
| BLACK CH·POK IDE / BlackChpok | No unrelated exact full-name match identified in sampled web results; CHPOK component has potential separate name collisions; own repository aliases and derivative listings are excluded | Retain current project name; no rebrand inferred from own search hits; legal review before public release |
| CHPOK / CHPOK Blockchain | Czech word and figurative mark records 606697 and 606713, class 9 includes software, filed 2025-12-17, reported registered 2026-07-08; one distinct BSC token listing shares ticker CHPOK; relationship/owner not established | Verify official mark records, ownership, scope and territories; retain native network identity pending owner decision |
| NEUROMESH | Exact names used for AI products and AI code-context projects | Avoid standalone public mark; functional label Neural Memory or Collective Memory under a cleared umbrella |
| CodeMesh | Existing AI coding/context products and projects | Use descriptive Distributed Compute / Code Network label under cleared umbrella, as appropriate to function |
| Guardian | Existing agent security products | Use descriptive Security & Verification under cleared umbrella |
| CORE KNOWLEDGE | Similar AI mark record 98728974 | Use descriptive Agent Knowledge / Knowledge Vault; no claim of name availability |
| Live Studio | Existing streaming products | Use descriptive Streaming & Media |
| Adaptive AI Engine | Descriptive phrase in use | Retain as functional description, not exclusive mark |
| Model Hub | Existing AI model catalogs | Use Models / Model Library descriptively |
| GPU Fabric | Established computing/networking term | Descriptive Distributed GPU Fabric |
| Light Node | Standard blockchain term | Descriptive light node |
| Native Rust Migration Supervisor, Point Edit, RAG, DAG, CRDT, LoRA, DiLoCo | Technical descriptions or established algorithm names; no comprehensive clearance | Functional labels and accurate technical provenance; do not claim invention of established algorithms |

## Evidence / follow-up
- Czech mark listings (secondary registry-derived data): https://oz.kurzy.cz/mark/chpok-p606697/ and https://oz.kurzy.cz/mark/chpok-p606713/ . Confirm in official registry: https://upv.gov.cz/en/information-sources/national-databases/trademark-databases .
- Two listings of the same BSC token/pool (not two independent tokens): https://dexscreener.com/bsc/0xecdf9202109e7882fedd4075e0d008d19807fca1 and https://apespace.io/bsc/0x413f59c707a58ad39840877d01a533bdea5cd16e . Listings establish potential confusion, not legitimacy or ownership of a mark.
- Name-use examples: https://github.com/pinoox/neuromesh ; https://codemesh.cloud/ ; https://semgrep.dev/products/semgrep-guardian/ ; https://uspto.report/TM/98728974 ; https://cloudera.github.io/Model-Hub/ .
- Next gate: WIPO https://www.wipo.int/en/web/global-brand-database/index , TMview https://www.tmdn.org/tmview/ , USPTO https://www.uspto.gov/trademarks/search , Ukraine national records and Czech official registry. Search related spellings and phonetics, relevant classes including 9, 42, and where applicable 36/38/41, unregistered commercial use and domains. No direct comprehensive registry search completed here. Counsel to evaluate risk before release.
- Copyright distinction: https://www.wipo.int/en/web/copyright/activities/software ; ideas and their expression differ; patent and trademark rights are separate.

## Independent engineering gate
1. Define our own user needs, trust boundaries and measurable requirements from existing modules.
2. Research concepts and public standards; record provenance without borrowing implementation or branding. Review patents and licenses as applicable.
3. Design a native Rust solution, using existing approved first-party components and approved libraries rather than reimplementing security primitives.
4. Write independent fixtures, adversarial tests, cross-platform checks and performance baselines. Review code provenance and dependency notices; do not claim complete originality of all dependencies or existing history.
5. Only accepted slices are candidates for publication under the existing rolling release policy. Keep private data and protected knowledge scoped. No imitation of third-party UI, logos, token economics or proprietary protocol.
6. If a rebrand is approved, first inventory display strings, application IDs, package names, registry/credential-store service names, data directories, wire domains, genesis, wallet addresses, signature contexts and migration compatibility. Separate presentation from canonical IDs; preserve historical verification and recovery. No automatic rename or destructive migration.

Research-only audit. No runtime modifications, no new brand adopted, no legal clearance, no readiness credit for the Migration Supervisor. 

## Recheck and identity correction — 2026-12-20
- GitHub get_repo resolves both https://github.com/mortalmad92/BlackChpokIDE and https://github.com/mortalmad92/BLACK-CH-POK-IDE to the same canonical repository, numeric ID 1452750386, owner mortalmad92. GitHub metadata reports creation 2026-11-10. Old links, mirrors, forks and derivative descriptions of our project are not evidence of independent competing implementations. Example derivative listing: https://aigregate.com/story/mortalmad92-black-ch-pok-ide-6647241 . No unrelated exact BlackChpok IDE product was identified in this sampled recheck.
- The BSC references above refer to ONE token contract 0x413f59c707a58ad39840877d01a533bdea5cd16e and its associated pool 0xecdf9202109e7882fedd4075e0d008d19807fca1. A third-party listing https://www.blockoshi.com/bsc/0x413f59c707a58ad39840877d01a533bdea5cd16e reports launch 2026-11-28. Direct BscScan verification was unavailable during this recheck. Do not infer affiliation, ownership, legitimacy, market value, or multiple independent assets from these listings. Our native chain source at the audited revision uses chpok1 addresses derived from public keys and a 21 million CHPOK supply cap; a BSC contract address is not our native asset identifier. Identical ticker alone does not establish copying or trademark infringement.
- Czech listings 606697 (word, registration 415627) and 606713 (figurative, registration 415630) remain distinct registry records, reported filed 2025-12-17 and registered 2026-07-08. The secondary data does not establish who owns the marks or whether they are legally conflicting with our full product name; official ownership/scope verification remains open. Do not conflate a mark record with a competing blockchain or IDE.
- Keep BLACK CH·POK IDE and CHPOK unchanged. Search exclusions should include both repository spellings, owner handle and derivative listings, and use stable repository/contract/chain identifiers rather than display strings alone. Future naming decisions require evidence of actual independent use and owner approval. No legal clearance or name change in this correction.


The durable inventory, evidence statuses, intake template and legal release procedure are maintained in [NAME_REGISTER.md](NAME_REGISTER.md). This audit supplies preliminary observations only; it does not certify trademark clearance.
