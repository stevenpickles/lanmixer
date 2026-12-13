---
title: "Triage: PR #82 Gate 2 nits (line wraps, remaining M5 wording)"
status: "done"
rank: 570
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-03T14:33:06Z"
updated_at: "2026-12-13T00:24:23Z"
---
## Requirements

Gate 1 (Fable, 2026-12-12), checked against `dev` at 09f5733. Part of the one-PR batch on `feature/triage-f2/foundation-nits-2`. Docs and one example file.

1. **Overlong lines: closed, not done.** The files have no enforced width: `docs/SPEC.md` has 55 prose lines over 80 characters today (and the §2 tree and the tables run to 110 and more by design), and the four lines named have moved (the 116-character one is now a short line at 4419). Rewrapping single lines changes nothing a reader sees and a whole-file rewrap would conflict with every open PR.
2. **"M5" in user-facing configuration text.** `docs/PLAN.md` §2 and §7 define M5 as the UI milestone that ships as 1.0.0, so "M5" stays in the design text (SPEC lines 135-136, 200, 258, 1141, 4011, 4896, 4904, 4945-4946; `server/runtime.rs:1134`). Change it only where a user reads it as configuration help, to the wording `config/client.example.toml` already uses ("planned for 1.0"):
   * `config/server.example.toml:7`: `# takes effect in M5` becomes `# planned for 1.0; no effect yet`.
   * `config/server.example.toml:18`: `# local API (M5), loopback only` becomes `# local API (planned for 1.0), loopback only`.
   * `docs/SPEC.md` §3.3, the copy of that file (lines 468 and 479): the same two comments, byte for byte (`config_examples` compares them).
   * `docs/SPEC.md` §3.3 table: `network.mdns_enabled` (line 416) "Advertise over mDNS (M5). Before M5 lands it is accepted…" becomes "Advertise over mDNS (planned for 1.0). Until then it is accepted…"; `server.api_bind` (line 426) "Local HTTP/WS API (M5)." becomes "Local HTTP/WS API (planned for 1.0).".
   Keep the `#` comment columns aligned as they are. **Overlap:** PR #166 changes the next line in both places (`dscp_ef`, `server.example.toml:8` and SPEC line 469). Do this item last, after merging `origin/dev`; if #166 is not in `dev` yet, make the edit anyway and note in the handoff that whichever PR merges second gets a two-line conflict there (keep both changes).

## Acceptance

- [x] `grep -n "M5" config/*.toml` is empty; `docs/SPEC.md` lines for `network.mdns_enabled`, `server.api_bind` and the §3.3 server example say "planned for 1.0"
- [x] `cargo test -p lanmixer --locked config_examples` passes; `config_cli` still passes
- [x] The other "M5" mentions in SPEC and PLAN are unchanged

## [fable] 2026-12-12 23:18 UTC · decision
Gate 1 (Fable): READY, item 2 remains in a narrowed form; item 1 closed (no enforced line width; 55 overlong prose lines in SPEC today; the named lines have moved). Stays on 0.2.1. Decision on item 2: PLAN defines M5 = UI milestone = 1.0.0, so the design text keeps "M5"; only the configuration help a user reads (server example file, its SPEC copy, two rows of the 3.3 table) moves to "planned for 1.0", matching the client example from 839bba. This extends the 839bba human decision ("only the three named M5 places" for 0.1.0) by six more lines of the same kind; it is wording only. Overlap with PR #166 on the adjacent `dscp_ef` line in both files: flagged in the requirement.

## [sonnet-worker] 2026-12-12 23:48 UTC · handoff
Files: config/server.example.toml (lines 7 and 18), docs/SPEC.md (3.3 table rows network.mdns_enabled and server.api_bind, and the 3.3 copy of the server example, byte for byte). Done last, after merging origin/dev (PR #166 is in dev; the dscp_ef line is untouched and kept). No M5 left in config/*.toml; the other M5 mentions in SPEC and PLAN are unchanged. config_examples and the other config_ tests pass.

## [sonnet-worker] 2026-12-13 00:13 UTC · handoff
Gate 2 fix: SPEC 3.3 server.api_bind row now ends "Accepted but unused until then." (was "before M5"), consistent with the mdns_enabled row.

## [orchestrator] 2026-12-13 00:23 UTC · review
Gate 2 (Fable, PR #169): round 1 CHANGES REQUIRED (c8af7c mutant (b) was hidden by the skip rule; 9ecba6 comment claimed a kill), fixed in a1f8a83 (kernel-based expected value on every fade frame; w_lag 30 run; N1-N5); round 2 APPROVE. Mutant (b) is now killed at w_lag 12 (1.2-2.1x tol) and w_lag 30 (about 660x). CI green on a1f8a83, all 14 checks.
