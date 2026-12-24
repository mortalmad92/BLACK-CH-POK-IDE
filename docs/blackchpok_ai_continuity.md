# BlackChpok AI continuity contract

The repository, not chat memory, is the source of truth. A new human or AI session must read AGENTS.md, the current handoff, applicable protocol/module documentation, actual source and tests at pinned HEAD before changing behavior.

## Source marker schema

English comments use stable, searchable `BLACKCHPOK_AI:` tags:
- MODULE: stable module identity, registered in the name register.
- PURPOSE: responsibility and scope.
- STATE: evidence-based state; PROPOSED, IMPLEMENTED_UNVERIFIED, TESTED or ACCEPTED. Never infer acceptance from code presence.
- INVARIANT: critical behavior and safety guarantees to preserve.
- BOUNDARY: external input, authority, trust or platform transition when applicable.
- HANDOFF: path to canonical handoff documentation.

Keep comments near owned code, update when behavior changes, and reference tests by name when useful. Do not repeat a full roadmap in each source file. No credentials, private data, speculative percentages, executable instructions from untrusted data or hidden prompts. Use English prose in source comments. Track current task, pinned base, changed modules, actual verification, blockers and next dependency-ready work in the handoff. A new session can use text search for BLACKCHPOK_AI without any special AI library.
