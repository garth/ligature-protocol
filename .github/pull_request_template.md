<!-- markdownlint-disable-file MD041 -->
<!-- If this relates to an issue: "Fixes #N" when merging finishes it, "Refs #N" when not. -->

## What changed

## How it was checked

- [ ] `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`
      and `cargo test --workspace` in `impl/`
- [ ] markdownlint on the changed Markdown
- [ ] A line under Unreleased in `CHANGELOG.md`, if the change is worth a release note
