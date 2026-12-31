# Security Policy

Ligature Protocol is alpha. It has been audited by the project itself, not independently
(see [Audits](#audits)), and the findings still open are recorded there. Do not rely on it
to protect anything yet.

## Reporting a vulnerability

Please report security issues privately through
[GitHub Security Advisories](https://docs.github.com/en/code-security/security-advisories/guidance-on-reporting-and-writing-information-about-vulnerabilities/privately-reporting-a-security-vulnerability)
on this repository ("Report a vulnerability" under the Security tab). Do not open a public
issue for a suspected vulnerability.

Include what you can of:

- the affected component (spec chapter, schema, or crate),
- a description of the issue and its impact,
- steps to reproduce or a proof of concept.

You should receive an acknowledgement within a few days. Because the project is alpha
there is no formal disclosure timeline yet; we will agree one with you case by case.

## Audits

The project audits itself against the threat model in
[chapter 09](docs/spec/09-threat-model.md) and a checklist for a peer-to-peer daemon and
its app, and keeps every report, dated, under [`docs/security-audit/`](docs/security-audit/).
The latest is the
[audit of 2026-11-08](docs/security-audit/ligature-security-audit-2026-11-08.md). A report
records Medium and lower findings openly, with evidence and a recommendation each, and
names a Critical or High finding only once it is fixed or has a security advisory. A
release is preceded by a pre-release check against the latest report.

## Release signing

Every release carries `SHA256SUMS` over its files and `SHA256SUMS.minisig`, its signature
by the project's release key in the minisign format
([ADR 0042](docs/adr/0042-signed-releases-and-the-update-check.md)). The release workflow signs
only after a maintainer approves the run, and stops when a key is missing
([ADR 0048](docs/adr/0048-releases-are-signed-after-approval.md)). The public key and
the commands that verify a download are in the
[install guide](docs/guide/install.md#verifying-a-download); `lpctl upgrade` verifies the
same signature before it installs anything. A release whose checksum file does not verify
against that key is not the project's. A compromise of the release key would be announced
as a security advisory, with the new key.

## Scope

In scope: the specification in `docs/spec/`, the schemas in `schemas/`, and the
reference implementation in `impl/`. Specification-level weaknesses (for example in the
device-binding or recovery flows) are especially welcome at this stage.
