---
title: "SPEC accuracy sweep from the 0.1.0 triage stories"
status: "ready"
rank: 670
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0", "triage"]
blocked_by: ["0e1b25", "9d54f9", "fcf759"]
created_at: "2026-12-02T20:49:15Z"
updated_at: "2026-12-03T03:52:17Z"
---
## Requirements

SPEC accuracy items collected from the 0.1.0 triage stories (human decision 2026-12-02: only items that affect correctness or the SPEC's accuracy stay in 0.1.0). Full text of each item is in the source story. SPEC, PLAN and doc comments only; blocked by the correctness story because they overlap.

1. 30bf95 items 1-6 (items 4-5 adjusted to the merged code).
2. ba6bfb items 1-3, plus both context notes; not item 4.
3. 901ac0 item 4 (SPEC §5.7); 017cf5 item 3 (§5.5.3; may already be partly covered, check first); 8e90fc item 2 (§7 TH-7); e20c97 items 4-5.
4. 4fa500 items 6-9 (§1.3, §3.2/§5.3.4, §4.A.5/§4.A.6).
5. 995537 items 1, 2, 5; ddd8e7 item 3 (§5.12 counter for receive error 997).
6. 2f1cdd item 1 (PLAN CI wording). Only the PLAN line.
7. PR #76 (0e1b25), checked against the merged code: §4.A.6 closing cap (64, oldest dropped); a `goodbye` can be lost when a connection is dropped 200 ms into the stop.

Style-only rewraps are left out.

## Acceptance

- [ ] Items 1-7 applied; §4.D, step numbers and TH IDs unchanged; every changed sentence checked against the code
- [ ] 30bf95 and 995537 moved to Done (995537's other items are in fcf759)

## [claude] 2026-12-03 02:47 UTC · context
From PR #78 Gate 2 round 1 (Fable, nit 7): SPEC 5.6.3 describes acquisition only as pitch wobble; as noise it measures -73 to -80 dB THD+N on a quiet host (lock-switch-disabled mutant: -77.6 to -82.3 dB on Linux). Add a line.

## [claude] 2026-12-03 03:37 UTC · context
From PR #79 Gate 2 (Fable, nit 2): docs/SPEC.md:501, the goodbye-reason table says version_mismatch applies to protocol_version in hello or welcome for either side; per 4.A.2 and fcf759 it applies only to the message being awaited (client_hello at the server in AwaitHello, server_welcome at the client while awaiting welcome); in a session it is protocol_error. Fix the table row.

## [claude] 2026-12-03 03:52 UTC · context
From 9d54f9 Gate 1 (Q2): SPEC lines ~250 and ~336 and config/client.example.toml say mDNS discovery arrives in 'M5'; use the public roadmap wording 'planned for 1.0' (mDNS story e3cfe2 is release:1.0). The client error text is changed in 9d54f9.
