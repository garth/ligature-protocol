---
name: technical-writer
description: USE after a change to user-facing behaviour, the protocol, a platform's behaviour or a developer convention. Contains the documentation locations, the writing conventions and the lint rules.
---

# Technical Writer

## Where things are documented

| Document                 | Location                                                                                                                                                                                                                             | Update when                                                  |
| ------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------ |
| Spec chapters            | `docs/spec/NN-*.md`, one per layer, plus platform notes (08), threat model (09), groups (10)                                                                                                                                         | The protocol changes, after its ADR is accepted              |
| ADRs                     | `docs/adr/NNNN-*.md`; superseded ones in `docs/adr/superseded/`                                                                                                                                                                      | A decision is made or replaced                               |
| Schemas                  | `schemas/*.schema.json`, draft 2020-12, one per type                                                                                                                                                                                 | A message or fact changes                                    |
| Milestone plan           | `docs/milestones/NN-*.md`: goal, non-goals, decisions, diagrams, exit criteria, work breakdown, risks, after                                                                                                                         | Written before the work; status line updated when done       |
| Implementation decisions | `docs/milestones/NN-implementation-decisions.md`                                                                                                                                                                                     | A non-protocol choice is made while implementing             |
| User guide               | `docs/guide/*.md`: one page per topic, commands as a user types them, platform limits stated                                                                                                                                         | A feature, an install step or a platform's behaviour changes |
| Site                     | `docs/index.md` (landing page), `docs/SUMMARY.md` (navigation: a new guide page or chapter needs a line; ADRs, plans and audits stay off the site), `site/book.toml`, `impl/crates/lp-book` (links that leave the site go to GitHub) | A page is added or moved; the landing page's status changes  |
| README                   | `README.md`: what works today, install, releases, roadmap, documentation list                                                                                                                                                        | A milestone closes, install or release changes               |
| Changelog                | `CHANGELOG.md`, Unreleased section                                                                                                                                                                                                   | Any change worth a release note, in its commit               |
| Security policy          | `SECURITY.md`: how to report, the alpha status, the link to the latest audit                                                                                                                                                         | The reporting route or the status changes; an audit          |
| Security audits          | `docs/security-audit/ligature-security-audit-YYYY-MM-DD.md`, written by the `security-audit` skill                                                                                                                                   | An audit runs; the README and SECURITY.md link the latest    |
| Contributing             | `CONTRIBUTING.md`: how to propose a change, the status                                                                                                                                                                               | The workflow or the status changes                           |
| Android app              | `impl/android/README.md`                                                                                                                                                                                                             | The app's build, first run or features change                |
| macOS service            | `impl/crates/ligatured/launchd/README.md`                                                                                                                                                                                            | The agent's install changes                                  |
| Conformance vectors      | `vectors/README.md`                                                                                                                                                                                                                  | The vector format changes                                    |
| Developer guide          | `CLAUDE.md` in the repository root (checked in)                                                                                                                                                                                      | Conventions, layout, commands change                         |
| Glossary, prior art      | `docs/glossary.md`, `docs/prior-art.md`                                                                                                                                                                                              | A term is coined, a comparison is drawn                      |

Update only what the change affects. A fix needs a changelog line and sometimes a platform
note; a milestone close updates the plan's status, the README, CLAUDE.md, chapter 08 and
`CHANGELOG.md`.

## The shape of each kind of text

- **A spec section** opens with an intent paragraph, states the rule in prose, and carries
  its open questions inline ("Open question: …"). It links schemas by relative path and ADRs
  by number. Chapters and schemas stay marked draft until their ADR is accepted. No wire
  formats or state machines without an accepted ADR.
- **An ADR** is Nygard form: Context, Decision, Consequences, with a status line. Changing a
  decision is a new ADR that supersedes the old; the old moves to `superseded/` and current
  docs never mention the superseded idea.
- **A milestone plan** follows the numbered shape of `05-rich-clipboard.md`: goal and
  non-goals, numbered decisions with a bold lead, two or three Mermaid sequence diagrams,
  exit criteria that a run with the real devices can tick off, a work breakdown with a
  flowchart and one bullet per task, and risks; the plans from milestone 6 on close with
  "After this milestone".
- **A changelog entry** is one sentence of what changed for the user, with the issue number in
  parentheses (`(#123)`), or the pull request's when no issue covers it, under Added, Changed or Fixed.

## Writing conventions

- British spelling, as the existing text ("recognised", "licence", "synchronising").
- Prose in sentences; a bulleted list for parallel items; a table where columns help. Code
  names (`lpctl`, `maxBytes`) only where the reader has to go there.
- Issues are named by number (`#117`) where a decision or a run is recorded; a commit is
  named only where a reader needs the exact tree (the audit report's header), since GitHub
  links each issue to the commits and pull requests that name it. `LP-NNN` keys already in
  the text are the old tracker's and stay as they are (`docs/lp-tickets.md`).
- Documentation describes the current design only.
- A platform limit is always named, with its cause, where a reader would otherwise take
  the behaviour for the app's own choice (the Mac polls its pasteboard because macOS gives
  no change event; the phone sends on a tap because Android lets only a focused app read).
- Nothing about Claude or the tool shell goes into the repository's documents.

## Diagrams

Every diagram is Mermaid in a ```mermaid fence; never ASCII art. A semicolon inside a
sequence-diagram note or message is a statement separator, so avoid it. Check a diagram
renders:

```sh
echo '{"executablePath":"/usr/bin/chromium","args":["--no-sandbox"]}' > /tmp/puppeteer.json
npx --yes @mermaid-js/mermaid-cli -p /tmp/puppeteer.json -i /tmp/x.mmd -o /tmp/x.svg
```

(under `/tmp`, since nothing in the repository ignores the files it writes).

## Lint

`markdownlint-cli2` with the repository's `.markdownlint-cli2.jsonc`: 100-column lines
(tables and code blocks excepted), repeated changelog headings allowed, licence files and
the code of conduct ignored. CI lints every Markdown file in the repository, the skills and
the READMEs under `impl/` and `vectors/` included, with the version its action bundles
(0.23.2 today; the local pin moves with the action under `update-dependencies`); run the
same on every Markdown change:

```sh
npx --yes markdownlint-cli2@0.24.0 "**/*.md"
```

Every schema must compile under draft 2020-12 with formats, with `-r` for each schema it
references (the command is in CLAUDE.md). The site must build and pass its link check,
which catches a broken link or anchor that markdownlint does not: `site/build.sh` (with
cargo on `PATH`: `mise exec rust@stable -- site/build.sh` here), which fetches mdBook and
lychee pinned the first time. mdBook's Markdown is CommonMark with tables, footnotes and
strikethrough: no admonitions, tabs or attribute lists; raw HTML where a page needs more,
as the landing page's sponsor logos do with `<picture>`.
