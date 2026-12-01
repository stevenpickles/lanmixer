# Contributing to lanmixer

Thank you for your interest. lanmixer is pre-alpha and licensed under the
MIT license; by contributing you agree that your contributions are
licensed under the same terms (see [LICENSE](LICENSE)). Please read the
[Code of Conduct](CODE_OF_CONDUCT.md) first.

Project process is described in full in [docs/PLAN.md](docs/PLAN.md). This
file summarizes what contributors need.

## Reporting issues

Use the GitHub issue templates for bugs and feature requests. Report
security problems privately as described in [SECURITY.md](SECURITY.md).
External contributors do not need to use Skald: maintainers triage issues
into Skald stories that cite the issue URL.

## Branching

* `dev` is the integration branch and the default branch. **Pull requests
  target `dev`.**
* `main` holds released code only; only release branches merge into it.
* Work happens on `feature/<story-id>/<slug>`, `fix/*` or `chore/*`
  branches.
* **Merge commits only.** No squash and no rebase-merge, so that
  per-commit `Skald-Story:` trailers and cited SHAs stay intact.

## Skald workflow

The backlog is tracked with Skald; stories live in `.skald/stories/`.
Maintainers and agents:

1. Read [.skald/AGENTS.md](.skald/AGENTS.md).
2. Claim a story, work it on its own branch, tick its acceptance items
   only after verifying them, and move it to review with a handoff note.
3. Put story file changes in the same commit as the code they describe,
   and add the trailer: `git commit -m "..." --trailer "Skald-Story: <id>"`.

## Review gates

* **Gate 1:** feature review before work starts, at claim time.
* **Gate 2:** adversarial review of every merge into `dev`.
* **Gate 3:** review of the whole `release/*` to `main` diff.

Details are in [docs/PLAN.md](docs/PLAN.md) section 3. Stories that need a
physical machine (`hw:*` tags) also need a hardware report; use
[docs/hw-report-template.md](docs/hw-report-template.md).

## Real-time rules

On audio threads: no allocation, no locks, no unbounded blocking. WASAPI
event loops do make bounded waits. CoreAudio and PipeWire callbacks only
push into an SPSC ring, and a separate sender thread does `sendto`. The
network receive thread is in the latency path and gets elevated
priority. See [docs/PLAN.md](docs/PLAN.md) section 6, item 11.

Tests for DSP, ingest, mixer and codec hot paths must wrap the per-block
call in `lanmixer_testkit::no_alloc::assert_no_alloc(|| ...)`, with
`lanmixer-testkit` as a dev-dependency. It panics if the current thread
allocates, reallocates or deallocates inside the closure; return values
out of the closure so their drop happens outside it. `count_allocs`
returns the counts instead. Limits: counting is per thread (threads
spawned inside are not covered), `println!` and panic formatting
allocate, and locks and syscalls are not detected, so review still
checks them. Binaries linking the testkit cannot define their own global
allocator.

Every `unsafe` block needs a `// SAFETY:` comment explaining why it is
sound.

## Local checks

Once the Cargo workspace exists, run these before opening a PR:

```
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## CI checks

Not set up yet. This section is filled in by story 01a000.

## Release process

Not defined yet. This section is filled in by story 3aea44.
