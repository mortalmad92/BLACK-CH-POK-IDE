# Live Studio review — S1 / IDE-08 — 2026-12-06

Base integration: `985a68313a46af5a5df11903b55f94546673cb94`. Owner branch: `automation/live-studio`.

## Independent UI package
- Scope graph redraw signature and scroll position to the actual selected chat and source, even when two chats have identical sanitized projections. Preserve position on unchanged refresh; reset after owner/source change or invalid snapshot.
- Distinguish a legitimately empty graph from missing chat, scan limit and unavailable snapshot. Reuse existing localized message IDs; on projection failure clear old graph/cost and show the actual unavailable state. On owner lookup failure disable remote selector and reset only the display selection, not the execution mode. No backend dispatch, fallback, new window, model, payment or protocol changes.
- Two real Tk regression methods in the existing workspace dock suite. Synthetic fixtures only.

## Evidence
- Read AGENTS.md, MASTER_ROADMAP, branch heads and relevant review/fix/automation diffs, PR #16 and #18 files, CI metadata. Codex #16 changes the ribbon width and interrupted status projection/color; this package deliberately does not duplicate those hunks. Merge after reviewing the shared file context. Plus performance PR #18 touches other modules. No changes to canonical roadmap.
- Linux Python 3.13.5 / Tk 8.6 under Xvfb, isolated copies: original widget Git blob `06719e1cf46a9c6b42a68eb8d17c56550ed5b4df`, projection blob `d100f7bb86b43f5e2e144d5d4ac821763ce9cf70` matched GitHub. New widget blob `e19a8185aac8e5dd6c85df03cc659fb6ee4d512c`. Executed the two added test methods in a standalone Tk harness using actual widget and projection code, synthetic queue constants and minimal theme/i18n adapters. Baseline: both fail (wrong empty message, yview 0.799902 instead of 0); candidate: both pass (0.184s on final run). Adapter tests message ID selection, not actual translation rendering or full application. Direct git fetch DNS unavailable; connector used for source. No full application suite or real Windows/macOS, model, screenshots or performance acceptance claimed.
- CI metadata: [47632086338](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/47632086338) CodeMesh and [47632091956](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/47632091956) Windows runtime canceled at base; [47632091914](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/47632091914) portable failed at base; [47633777656](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/47633777656) portable passed on b8bbbf4, not this package. [47631273825](https://github.com/mortalmad92/BLACK-CH-POK-IDE/actions/runs/47631273825) older Linux success does not validate current head. No independent full log audit in this UI run (CI specialist owns that). New CI pending/unverified.
- No readiness increase; S0 remains open. No S2 backend expansion.

## Next
Coordinator: review this small UI delta against Codex #16 and queue recovery changes; verify actual workspace tests under full Tk environment and run current commit-specific CI. Continue accessible static graph/list presentation and real language/theme switching, measured event-loop lag and embedded lifecycle. Mixed network/asset rendering waits for authoritative stable contracts. No main/integration writes or CI cancellations.

## Follow-up — truthful session failure and cancellation status

- Preserve actual negative/stop session outcomes when the background session has no graph (including its real exception path). Never infer verified work from missing rows. Reject invalid node field types with an explicit projection error.
- Distinguish local cancellation from remote confirmation; project only the bounded local count of unconfirmed remote cancellations, or an explicit unknown. Do not claim released resources or payment. UK/EN detail text; embedded only.
- Four headless tests and one actual Tk regression added; strict suite manifest updated. CI and full application validation pending. No private data, remote dispatch, protocol, settlement or production changes.
