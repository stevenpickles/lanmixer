# Running the S1 probe on Computer C

This kit is for Skald story `9ccfe2`, "Run the S1 probe on Computer C and
paste the report". The probe was built by story `f69926`. It measures
WASAPI on C, the Windows client: engine periods, render wake jitter,
loopback chunk sizes with and without the silent keepalive, and whether
endpoint volume and mute change the loopback data.

The total hands-on time is about **10 minutes**: four commands, run one
after another. That excludes installing the build tools and building the
exe (section 0), which can take 30 minutes or more on a fresh PC.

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
  Do not close the console window instead: that skips the cleanup.
- The *probe* needs no admin rights, registry access, network access or
  installer. The exe is statically linked, so the VC++ redistributable is
  not needed. (The *build* in section 0 does need admin rights, the
  network and an installer; see its prerequisites.)
- Reports never contain the host name or user name. Device names are
  redacted if they contain either.

## 0. Get the exe onto C

**Primary route: build it from source on C.** The probe is built from the
`dev` branch of lanmixer, at or after the merge of PR #21 (story
`b09243`, the fixes this kit relies on). Building needs, on C:

- **Git** (<https://git-scm.com/download/win>);
- **rustup** (<https://rustup.rs>), which installs Rust;
- **Visual Studio Build Tools** with the "Desktop development with C++"
  workload (needs admin rights and several GB of disk);
- network access, to download crates from crates.io.

For the posting step in section 5 you also need **PowerShell 7**
(`pwsh`; <https://aka.ms/powershell>) and **`skald`**
(`pip install skald-kanban`, which needs Python and pip).

**After installing Git, rustup and the Build Tools, close PowerShell and
open a new one**, so the updated PATH is picked up. Check with
`git --version` and `cargo --version`. Then run:

```
git clone https://github.com/stevenpickles/lanmixer.git
cd lanmixer
git switch dev
git pull
git log --oneline -1
git merge-base --is-ancestor 8e57168 HEAD; if ($LASTEXITCODE -eq 0) { "OK: checkout contains the PR #21 merge" } else { "STOP: checkout is too old, run git pull" }
cd spikes\s1-wasapi-probe
cargo build --release --locked
```

The `if` line must print `OK: ...`. If it prints `STOP`, do not use this
build: the fixes this kit relies on are missing.

If linking fails with `LNK1104` on a long path (deep checkout folders hit
the 260-character limit), point the intermediate build directory at a
short path and build again (PowerShell syntax; the exe still ends up in
`target` as below):

```
$env:CARGO_BUILD_BUILD_DIR='C:\s1b'
cargo build --release --locked
```

Write down the `git log --oneline -1` output (the short commit hash): it
goes in the report header as "lanmixer commit". The
first build downloads and compiles dependencies, which takes a few minutes.

The exe is at
`spikes\s1-wasapi-probe\target\x86_64-pc-windows-msvc\release\s1-wasapi-probe.exe`
inside the checkout. Create `C:\s1`, copy the exe there and work from that
folder (you are still in `spikes\s1-wasapi-probe`):

```
New-Item -ItemType Directory -Force C:\s1
Copy-Item .\target\x86_64-pc-windows-msvc\release\s1-wasapi-probe.exe C:\s1\
cd C:\s1
```

Run every command in sections 1-4 from `C:\s1`. Reports and CSVs are
written next to the exe; `--out <dir>` writes them elsewhere.

**Fallback: copy a prebuilt exe.** An exe built on A is not in git, and
it normally sits in a temporary worktree that may have been deleted. Only
use it if the handoff note on `f69926` or `9ccfe2` says where it is. After
copying it to C, run:

```
Get-FileHash .\s1-wasapi-probe.exe -Algorithm SHA256
```

Record that SHA-256 in the header's "lanmixer commit" line, next to the
commit that built it, so the exe can be matched to its source.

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

**First stop the music from step 3** (pause the player), otherwise it
swamps the quiet tone. The probe plays its own steady 1 kHz tone at
-40 dBFS, so the result does not depend on what the music does. Use the
Windows volume flyout or Sound settings for **this endpoint**, not a
player's own volume. Then run:

```
.\s1-wasapi-probe.exe --label win-c volume --tone
```

(Only if the probe says `NO TONE PLAYED`, because the mix format is one it
cannot write: start music, keep it playing, and run the same command
without `--tone`.)

The probe asks for four steps, one at a time, and captures 5 s after each
Enter:

1. Leave the volume where it is (not muted).
2. Change the volume to a clearly different level, such as half of step 1.
3. Mute the endpoint without moving the slider.
4. Unmute it again.

Type `q` and Enter to stop early. Steps 1-3 are the required minimum.
You will hear a faint tone during the captures (nothing while muted).
Do not close the console window while it runs: closing it kills the probe
without cleanup, and the stream is only released when Windows tears the
process down. Press **Ctrl+C** instead.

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
lanmixer commit:        <git SHA of the probe source the exe was built from (git log --oneline -1);
                         if you copied a prebuilt exe, also its SHA-256 from Get-FileHash>
Commands run:           <the commands above, as run>
Duration:               <total minutes>

Telemetry
  Underruns:            n/a (probe)
  Overruns:             n/a (probe)
  Buffer fill:          n/a (probe)
  Trim (ppm):           <"rate vs nominal ppm" of row (b), render min; the report shows it as "≈ +8 ±1", i.e. about 1 ppm precision>
  Added latency:        n/a (probe)

Verdict:                PASS | INCONCLUSIVE   (PASS = all runs completed)
Notes:                  <anything odd: errors, glitches heard, Ctrl+C>
```

**Before pasting, skim every `.md` for personal names.** Device names
can contain a person's name (for example "X's AirPods"), and paths can
contain your Windows profile folder. The probe redacts the host and user
name, but not other names. Edit them out by hand if you see any.

To post from a shell with `skald`, use **PowerShell 7 (`pwsh`)**. `skald`
must run **inside the lanmixer checkout** (it finds the story there),
while the reports are in `C:\s1`. Put the header in `C:\s1\header.txt`, then
run from the checkout:

```
cd <path to the lanmixer checkout, the folder you cloned in section 0>
Get-Content C:\s1\header.txt, C:\s1\s1-win-c-*.md | skald note 9ccfe2 - --as human
```

The `s1-win-c-*.md` pattern also matches reports from earlier re-runs.
Delete or move any old reports out of `C:\s1` first, so only the runs you
want are posted.

Do **not** do this in Windows PowerShell 5.1 (the blue `powershell.exe`):
it re-encodes piped text and mangles non-ASCII characters such as the
"≈" and "±" in the reports. If you only have 5.1, paste the text by hand
into the chat instead.

Keep the CSVs: they are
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
