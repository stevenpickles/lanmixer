## Summary

<!-- What changed and why. Link the Skald story or GitHub issue. -->

## Checklist

- [ ] This PR targets `dev`
- [ ] Commits carry a `Skald-Story: <id>` trailer, with story file changes in the same commit
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass locally
- [ ] RT-safety: no allocation, locks or unbounded blocking on audio threads (see CONTRIBUTING.md)
- [ ] Every `unsafe` block has a `// SAFETY:` comment
- [ ] No email addresses or secrets in the diff
