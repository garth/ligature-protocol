# Contributing to Ligature Protocol

Thanks for your interest. LP is alpha: the reference implementation runs on real devices,
and the most useful contributions right now are design review, prior-art research,
threat-model critique and findings against the
[latest security audit](docs/security-audit/), as much as code.

## Where things live

- Specification drafts: `docs/spec/`. Each file is a chapter. Open questions are listed
  inline so they can be discussed in issues.
- Architecture decisions: `docs/adr/`. Propose a change to an existing decision by opening
  a new ADR that supersedes it, not by editing the old one.
- Schemas: `schemas/`. JSON Schema 2020-12, one file per type, marked draft.
- Reference implementation: `impl/`. A Rust cargo workspace.

## Issues

Work is tracked in [GitHub issues](https://github.com/garth/ligature-protocol/issues). Use
the templates: a bug report, a feature request, or a proposed protocol change. Labels mark
the kind of issue (`bug`, `task`, `epic`), its area (`protocol`, `android`, `security`,
`dependencies`) and its milestone (`milestone-N`). A suspected vulnerability is never an
issue: report it privately as [`SECURITY.md`](SECURITY.md) describes.

Older commits, code comments, ADRs and milestone plans name work by `LP-NNN` keys from the
project's earlier tracker. [`docs/lp-tickets.md`](docs/lp-tickets.md) says how those keys
map to issues.

## Commits and pull requests

Every change goes in through a pull request against `main`. When it relates to an issue,
name the issue in the standard form, in the pull request description or the commit body:
`Fixes #42` when merging it finishes the issue, so GitHub closes it, or `Refs #42` when it
does not. A change does not need an issue first. Keep each pull request to one change.

A change worth a release note gets a line under Unreleased in `CHANGELOG.md`, in the same
pull request, ending with its issue in parentheses, `(#42)`, or the pull request's number
when there is no issue.

## Development

```sh
cd impl
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

CI runs the same three commands plus a Markdown lint over `docs/` and the top-level
Markdown files, and compiles every schema with ajv. Please run them before opening a pull request.

## Proposing a protocol change

1. Open an issue describing the problem and the constraint it comes from.
2. If the change touches an architectural decision, draft an ADR in `docs/adr/` with status
   "Proposed" using the format in `0001-record-architecture-decisions.md`.
3. Update the relevant spec chapter and any affected schema.
4. Open a pull request. Spec changes and code changes can land separately.

## Licensing of contributions

By contributing you agree that code is licensed under Apache-2.0 and specification text
under CC-BY-4.0, matching the repository's `LICENSE` and `LICENSE-SPEC` files.

## Conduct

This project follows the [Contributor Covenant](CODE_OF_CONDUCT.md).
