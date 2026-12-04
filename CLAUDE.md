@AGENTS.md

# Claude Code notes for lanmixer

lanmixer is a pre-alpha Rust LAN audio mixer. This file is a pointer;
the sources below are authoritative and are not copied here.

* Task tracking: `.skald/AGENTS.md` (read it before any task; work is
  tracked in Skald stories under `.skald/stories/`).
* Branching, review gates and worker protocol: `docs/PLAN.md` section 1
  (branching) and section 3 (Gates 1-3 and the worker protocol).
* Real-time safety rules: `docs/PLAN.md` section 6, item 11, and the
  "Real-time rules" section of `CONTRIBUTING.md`.
* Security and threat model: `docs/PLAN.md` section 6, item 15.

Reminders:

* Commits carry a `Skald-Story: <id>` trailer, and story file changes go
  in the same commit as the code they describe.
* PRs target `dev` and are merged with merge commits only.
* Do not push, merge or change GitHub settings unless told to.
* Never put email addresses in files.
