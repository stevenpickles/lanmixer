---
title: "Hold before the first lock on an unseeded session: underrun and 2000 ppm excursion"
status: "backlog"
rank: 330
tags: ["epic:m2-windows", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-06T15:52:05Z"
updated_at: "2026-12-06T18:38:08Z"
---
## Requirements

Found while specifying `c11f29` (Gate 1 note, "not fixed here"). A network hold that arrives before the first lock of a session that has no burst seed (a new client name, or the first session after a server restart) is not covered by the target: it underruns, and the acquisition loop answers the fill step at its +-2000 ppm clamp for about 4 s (an audible pitch excursion). The pre-lock rules were kept unchanged by `c11f29` (D6).

Options to weigh: a larger pre-lock head, holding the target rise without a loop restart before the lock, or a slower acquisition response to a fill step caused by a late burst. The persisted burst memory (`9c2f1b`) covers the restart case for known names only.

## Acceptance

- [ ] A clock_sim run with a hold 5 s after the start of an unseeded session shows the current behaviour (underrun, trim at the clamp) and the chosen fix removes or bounds it
- [ ] SPEC §5.6.3/§5.6.4 updated for any rule change; the loss-free matrix and the c11f29 hold runs still pass
