# Running the S1 probe on Computer C

This kit is for Skald story `9ccfe2`, "Run the S1 probe on Computer C and
paste the report". The probe was built by story `f69926`. It measures
WASAPI on C, the Windows client: engine periods, render wake jitter,
loopback chunk sizes with and without the silent keepalive, and whether
endpoint volume and mute change the loopback data.

The total hands-on time is about **10 minutes**: four commands, run one
after another.

## What the probe does and does not do

- It opens extra **shared-mode** streams only. It never uses exclusive
  mode.
- It never changes the default device, the volume, mute or the device
  format. It only *reads* the volume and mute state. In step 4, **you**
  change the volume and mute by hand.
- Render phases write silence, flagged `AUDCLNT_BUFFERFLAGS_SILENT`. The
  probe plays sound only with `--tone`: a 1 kHz tone at −40 dBFS (quiet)
  with 50 ms fades. `--tone` is refused with `--label win-a`.
- Each command finishes in under 5 minutes. **Ctrl+C** stops it at any
  time and releases every stream; the report then holds partial results.
- It needs no admin rights, registry access, network or installer. The exe
  is statically linked, so the VC++ redistributable is not needed.
- Reports never contain the host name or user name. Device names are
  redacted if they contain either.

## 0. Get the exe onto C

The exe is built on A and is not in git. Its location on A is in the
handoff note on story `f69926`. Normally it is:

```
spikes\s1-wasapi-probe\target\x86_64-pc-windows-msvc\release\s1-wasapi-probe.exe
```

That path is inside the checkout or worktree that built it. Copy the exe
to a new folder on C, for example `C:\s1\`. Open **PowerShell** or
**cmd** in that folder. Reports and CSVs are written next to the exe;
`--out <dir>` writes them elsewhere.

To rebuild it instead (any Windows machine with Rust 1.100 and the MSVC
Build Tools):

```
cd spikes\s1-wasapi-probe
cargo build --release
```

If linking fails with `LNK1104` on a long path (deep worktree folders hit
the 260-character limit), point the intermediate build directory at a
short path:

```
set CARGO_BUILD_BUILD_DIR=C:\s1b
cargo build --release
```

## 1. List endpoints (2 s)

```
.\s1-wasapi-probe.exe --label win-c list
```

Find the endpoint that lanmixer will capture from (`capture_device`). That
is normally the default device, marked `(default)`. If it is **not** the
default, for example a VB-Cable, add `--device <index>` to every command
below, using the index from this list.

## 2. Silent run (about 3–4 min)

Stop all audio on C: close or pause every player, browser tab, game and
call app. Do **not** mute anything. Then run:

```
.\s1-wasapi-probe.exe --label win-c all --signal silent
```

This runs the endpoint list, 60 s of render timing at the minimum engine
period, 60 s at the default period, then 20 s of loopback with the
keepalive off and 20 s with it on. Between phases it waits up to 15 s for
the engine to return to its default period. You hear nothing.

## 3. Playing run (about 1 min)

Start music at a normal listening level on the same endpoint, and leave
it playing. Then run:

```
.\s1-wasapi-probe.exe --label win-c loopback --signal playing
```

## 4. Volume / mute phase (interactive, about 2 min)

Keep the music playing. Use the Windows volume flyout or Sound settings
for **this endpoint**, not the player's own volume. Then run:

```
.\s1-wasapi-probe.exe --label win-c volume
```

The probe asks for four steps, one at a time, and captures 5 s after each
Enter:

1. Leave the volume where it is (not muted).
2. Change the volume to a clearly different level, such as half of step 1.
3. Mute the endpoint without moving the slider.
4. Unmute it again.

Type `q` and Enter to stop early. Steps 1–3 are the required minimum.

If you cannot play music, run the same command with a quiet probe tone
instead:

```
.\s1-wasapi-probe.exe --label win-c volume --tone
```

## 5. Paste the results back

Each command writes `s1-win-c-<command>-<UTC time>.md` plus raw `.csv`
files next to the exe. The `.md` file is also printed to the console.

Paste the three or four `.md` files into **one** Skald note on story
`9ccfe2`, with this header first:

```
Machine (hw:* tag):     hw:win-c
OS and build:           <from the "OS:" line of the report>
Audio device:           <endpoint name and driver>
Audio format:           <mix format line; engine periods default/min>
lanmixer commit:        <git SHA of spikes/s1-wasapi-probe used to build the exe>
Commands run:           <the commands above, as run>
Duration:               <total minutes>

Telemetry
  Underruns:            n/a (probe)
  Overruns:             n/a (probe)
  Buffer fill:          n/a (probe)
  Trim (ppm):           <"rate vs nominal ppm" of row (b), render min>
  Added latency:        n/a (probe)

Verdict:                PASS | INCONCLUSIVE   (PASS = all runs completed)
Notes:                  <anything odd: errors, glitches heard, Ctrl+C>
```

To do this from a shell with `skald`, put the header in `header.txt`,
then run (PowerShell):

```
Get-Content header.txt, s1-win-c-*.md | skald note 9ccfe2 - --as human
```

Pasting the same text into the chat works too. Keep the CSVs: they are
needed only if a number looks wrong.

## What the numbers are for (expected, from A's dry run)

| Measurement | A's result (USB DAC, 48 kHz) | Decides |
| :--- | :--- | :--- |
| Engine period default/min | 480 / 336 frames (10 / 7 ms) | SPEC §6.1/§6.2, OI-2 |
| Loopback frames per packet, keepalive off / on | 480 / 336 | burst size in §5.6.4, OI-1 |
| Loopback with nothing playing, keepalive off | 0 packets in 20 s (stall) | §6.2 keepalive is mandatory |
| Loopback with nothing playing, keepalive on | steady packets, no stall | §6.2 |
| Volume / mute effect on loopback | not measured on A | §6.2 |

On C, the important lines are in the **Summary** tables and the
"Volume / mute summary" table.
