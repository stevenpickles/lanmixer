# Hardware report

Copy this template into a Skald note (for example
`skald note <id> - --kind handoff --as <your-name>`) after a run on a physical machine.
See [PLAN.md](PLAN.md) section 3, Gate 2, step 7.

```
Machine (hw:* tag):     hw:win-a | hw:win-c | hw:linux-d | hw:mac-b
OS and build:           <e.g. Windows 11 23H2 build 22631>
Audio device:           <name, driver>
Audio format:           <sample rate, channels, sample format, device period>
lanmixer commit:        <git SHA, or CI artifact name>
Commands run:           <exact command lines>
Duration:               <e.g. 10 min, 1 h>

Telemetry
  Underruns:            <count>
  Overruns:             <count>
  Buffer fill:          <target / observed min-max, ms>
  Target and holds:     <target_ms range; setpoint_ms range; burst_ms max; target_capped seen yes/no>
  Re-buffers/re-acq.:   <rebuffers; reacquires (0 expected)>
  Restarts:             <restarts: timelines ended under an audible stream>
  Trim (ppm):           <final and range>
  Added latency:        <ms over local playback, and how measured>

Verdict:                PASS | FAIL | INCONCLUSIVE
Notes:                  <glitches heard, anomalies, follow-up stories>
```
