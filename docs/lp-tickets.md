# LP ticket keys

Until 14 December 2026 the project's work was tracked in an Alba Ticket project with the key
`LP`, so older commit messages, code comments, ADRs, milestone plans, security audits and
changelog entries name work as `LP-NNN`. Those references stay as they are. The tracker is
private, so a key cannot be looked up there; the commits that name it can be listed with
`git log --grep 'LP-NNN\b'`, and the plans and audits record what each one decided.

Since then every change goes through a pull request, and work to be done is tracked in
[GitHub issues](https://github.com/garth/ligature-protocol/issues), named as `#N`
(`CONTRIBUTING.md`).

## Open tickets moved to issues

The tickets still open on 14 December 2026 that were still relevant were copied to issues.
Each issue's description ends with "Migrated from LP-NNN", so searching the issues for a
key finds the issue that carries it on. Tickets already done or closed were not copied.
