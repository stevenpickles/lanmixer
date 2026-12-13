---
title: "Hardware verification: C → A 1 h soak"
status: "ready"
rank: 350
tags: ["epic:m2-windows", "hw:win-a", "hw:win-c", "owner:human", "release:0.2.1"]
blocked_by: ["06af49", "1a0079", "632685", "66ca91", "fc1f21"]
created_at: "2026-12-01T15:03:22Z"
updated_at: "2026-12-13T17:13:03Z"
---
## Requirements

Milestone exit verification per SPEC §7 M2 using docs/hw-report-template.md.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] 1 h with zero underruns per telemetry
- [ ] Silence handling verified
- [ ] DAC unplug/replug recovery verified
- [ ] Measured added latency recorded
- [ ] hw:win-c (moved here from 632685 at its Gate 1, C being unavailable until about 2026-12-12; agent-run, read-only): on C, `lanmixer --list-devices` with the client config lists the same render endpoint names and default as `Get-PnpDevice -Class AudioEndpoint -Status OK` / Sound settings, and each endpoint's mix format and engine periods equal the S1 probe's (`spikes/s1-wasapi-probe`, expected 480 / 480 / 480 / 480 at 48 kHz per SPEC §6.1); output recorded in the hardware report. A mismatch is filed as a bug story against 632685's code
- [ ] hw:win-a (from 632685 Gate 2; the Mesh Card was absent on 2026-12-06, so 632685 was checked on Realtek): with the Mesh Card connected, `lanmixer --list-devices` with the server config on A lists it with the same name, id and default as `Get-PnpDevice -Class AudioEndpoint -Status OK`, and its mix format and periods equal the S1 probe's; output recorded in the hardware report
- [ ] Render-line-step rule (story 66ca91, SPEC §5.11 "Render-line-step window", human decision 2026-12-13): the server runs with `LANMIXER_WAKE_LOG` set (to a file in the scratchpad) for the whole soak; the identification script of the 66ca91 note on this story is applied to the wake log; the hardware report lists every window with the step time (first and last off-period wake), size, peak `|fill_ms − setpoint_ms|`, peak trim deviation and settle time, and the excluded total; TH-10 is judged outside the windows, inside them the fill within 2.5 ms and the trim within 180 ppm; at most 8 steps per hour, each at most 1.5 ms (else report and stop); counters at zero over the whole soak, windows included

## [opus-worker] 2026-12-13 17:13 UTC
Render-line-step identification script (story 66ca91, SPEC §5.11 "Render-line-step window"), kept here so that it survives a cleaned scratchpad. Usage: `python -I identify_steps.py <wake.log> ...` (read-only on the logs). On the 3e2d19 R1 and pilot logs it finds exactly the seven measured steps (R1: 15:02:10.337 to 15:02:33.157, 15:14:47.202 to 15:15:09.853, 15:27:10.522, 15:39:29.928, 15:53:01.302, 16:08:31.078; pilot: 14:56:54.878; sizes +0.966 to +0.995 ms), and none on the c59652 Realtek R1 log. For the soak, add per window the peak fill error, the peak trim deviation and the settle time from the server telemetry (`fill_ms − setpoint_ms` and the trim, against the trim median over the 60 s before the window), and merge overlapping windows for the excluded total.

```python
"""66ca91: offline check of Q1's render-line-step identification rule.

Usage: python -I identify_steps.py <wake.log> [<wake.log> ...]

Read-only on the wake logs (SPEC 6.1 format). For every stream in a log:

* period P = period_frames / fs; a wake interval is off-period when it is
  0.5 ms or more off P;
* render line phase e (ms) = (Y - r t) / fs, Y the cumulative frames
  written, t the wake time, r the stream's least-squares rate;
* group: consecutive off-period wakes, each within 10 s of the one before
  (the group ends where the phase holds, no off-period wake, for 10 s);
* identified step: |median e over the 5 s after the group's last wake -
  median e over the 5 s before its first| >= 0.5 ms, and no late wake of
  1.5 periods or more, no timeout, no wake that wrote other than one
  period and no padding 0 within 10 s of the group;
* window: 2 s before the first off-period wake to W after the last one.

Prints every identified step (first and last off-period wake, UTC; size;
wakes in the group) and the count of groups that are not steps.
"""
import bisect
import datetime as dt
import re
import statistics as st
import sys

UTC = dt.timezone.utc
OFF_MS = 0.5
HOLD_S = 10.0
MED_S = 5.0
STEP_MS = 0.5
LATE_PERIODS = 1.5
W_S = 150.0
W_PRE_S = 2.0


def utc(t):
    return dt.datetime.fromtimestamp(t, UTC).strftime("%H:%M:%S.%f")[:-3]


def read(path):
    streams = []
    with open(path, encoding="utf-8") as fh:
        for line in fh:
            if line.startswith("# open"):
                h = {k: v.strip('"') for k, v in re.findall(r'(\w+)=("[^"]*"|\S+)', line)}
                streams.append((h, []))
            elif line.startswith("#") or not line.strip():
                continue
            else:
                a, b, p, f, o = (int(x) for x in line.split(","))
                streams[-1][1].append((a, p, f, o))
    return streams


def analyse(h, w):
    fs = int(h["fs"])
    per = int(h["period_frames"])
    p_s = per / fs
    off_unix = (int(h["unix_ns"]) - int(h["monotonic_ns"])) / 1e9
    t = [(x[0] - w[0][0]) / 1e9 for x in w]
    y, acc = [], 0
    for x in w:
        acc += x[2]
        y.append(acc)
    n = len(t)
    mt, my = sum(t) / n, sum(y) / n
    r = sum((a - mt) * (b - my) for a, b in zip(t, y)) / sum((a - mt) ** 2 for a in t)
    e = [(yi - r * ti) / fs * 1e3 for ti, yi in zip(t, y)]
    t_unix = [w[0][0] / 1e9 + off_unix + ti for ti in t]

    off = [i for i in range(1, n) if abs(t[i] - t[i - 1] - p_s) * 1e3 >= OFF_MS]
    # Anomalies that disqualify a group (the first wake of a stream is not one).
    bad = [
        t[i]
        for i in range(1, n)
        if t[i] - t[i - 1] >= LATE_PERIODS * p_s or w[i][3] != 0 or w[i][2] != per or w[i][1] == 0
    ]
    groups = []
    for i in off:
        if groups and t[i] - t[groups[-1][-1]] < HOLD_S:
            groups[-1].append(i)
        else:
            groups.append([i])
    steps, not_steps = [], []
    for g in groups:
        t0, t1 = t[g[0]], t[g[-1]]
        lo = bisect.bisect_left(t, t0 - MED_S)
        hi = bisect.bisect_right(t, t1 + MED_S)
        before = e[lo : g[0]]
        after = e[g[-1] + 1 : hi]
        if len(before) < 100 or len(after) < 100:
            not_steps.append((g, "edge"))
            continue
        d = st.median(after) - st.median(before)
        k = bisect.bisect_left(bad, t0 - HOLD_S)
        disq = k < len(bad) and bad[k] <= t1 + HOLD_S
        if abs(d) >= STEP_MS and not disq:
            steps.append((t_unix[g[0]], t_unix[g[-1]], d, len(g)))
        else:
            not_steps.append((g, f"{d:+.3f} ms" + (" disqualified" if disq else "")))
    return {
        "device": h.get("device"),
        "period_ms": p_s * 1e3,
        "wakes": n,
        "span_min": (t[-1] - t[0]) / 60,
        "off": len(off),
        "groups": len(groups),
        "bad": len(bad),
        "steps": steps,
        "not_steps": not_steps,
        "t_unix": t_unix,
    }


def main():
    for path in sys.argv[1:]:
        print(f"== {path}")
        for h, w in read(path):
            if len(w) < 1000:
                print(f"  stream {h.get('device')}: {len(w)} wakes, skipped")
                continue
            a = analyse(h, w)
            print(
                f"  stream {a['device']}: period {a['period_ms']:.2f} ms, {a['wakes']} wakes, "
                f"{a['span_min']:.1f} min, {a['off']} off-period wakes in {a['groups']} groups, "
                f"{a['bad']} disqualifying wakes"
            )
            excl = 0.0
            for t0, t1, d, k in a["steps"]:
                excl += (t1 + W_S) - (t0 - W_PRE_S)
                print(
                    f"    STEP first {utc(t0)} last {utc(t1)} ({t1 - t0:.3f} s, {k} off-period wakes) "
                    f"size {d:+.3f} ms; window {utc(t0 - W_PRE_S)} to {utc(t1 + W_S)}"
                )
            print(f"    identified steps: {len(a['steps'])}; windows total {excl / 60:.1f} min (W = {W_S:.0f} s, overlaps not merged)")
            sizes = {}
            for g, why in a["not_steps"]:
                sizes[why.split(" ")[-1] if "disq" in why else "small"] = sizes.get(
                    why.split(" ")[-1] if "disq" in why else "small", 0
                ) + 1
            worst = max(
                (abs(float(why.split()[0])) for g, why in a["not_steps"] if why != "edge" and "disq" not in why),
                default=0.0,
            )
            print(f"    groups not steps: {len(a['not_steps'])} {sizes}; largest phase move of those {worst:.3f} ms")


if __name__ == "__main__":
    main()
```
