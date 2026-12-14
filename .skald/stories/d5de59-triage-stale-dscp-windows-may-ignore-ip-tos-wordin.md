---
title: "Triage: stale DSCP 'Windows may ignore IP_TOS' wording after 3ad29e; afeb67 default=false on C"
status: "ready"
rank: 950
tags: ["triage"]
blocked_by: []
created_at: "2026-12-14T20:59:50Z"
updated_at: "2026-12-14T20:59:50Z"
---
## Found by

Gate 2 round 1 of PR #179 (stories 3ad29e and afeb67, 2026-12-14).

## Requirements

1. **Stale DSCP wording.** 3ad29e measured TOS `0xB8` on all three flows between C and A with no QoS policy (Windows 11, A build 10.0.26300; C's build not recorded), and corrected SPEC §4.D and the README. These places still say that Windows may ignore or drop the mark without a policy:
   - `crates/lanmixer/src/dscp.rs:14-15` (module docs: "Windows may ignore `IP_TOS` unless a Policy-based QoS policy matches the program");
   - `crates/lanmixer/src/dscp.rs:134` (test comment: "it may ignore it on the wire without a QoS policy, SPEC §4.D");
   - `crates/lanmixer/tests/skeleton.rs:108` ("on Windows the mark may be dropped without a QoS policy");
   - `docs/PLAN.md:214` ("Windows may ignore `IP_TOS` without a QoS policy, and the docs say so");
   - `config/server.example.toml:8` and the SPEC §3 example comment that must match it (test `server_example_matches_spec`): "best effort; Windows may need a QoS policy".
   Decide the wording (one measurement on one path is not proof for every Windows setup) and change all of them together, the example file and the SPEC block in one commit.
2. **afeb67's `default=false`.** C's D0 client start (2026-12-14 20:05:32, build `e280ac2`, `client-c.toml` naming `capture_device = "Speakers (3- SoundWire Speakers)"`) logged `capture opened ... default=false`. The two later starts with the same config (20:25:51 and 20:38:06) logged `default=true`. C's `--list-devices` before (17:18) and after (20:46) both mark that endpoint as the default, and C changed no setting. Decide whether the default really changed in between, or whether the `default=` field can be wrong (check how the client computes it for a capture device named in full).
