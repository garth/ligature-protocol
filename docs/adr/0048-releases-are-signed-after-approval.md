# 0048. A release is signed only after approval, and only with the project's keys

**Status:** Accepted (by the owner's direction, 2026-12-28, #11)
**Date:** 2026-12-28
**Supersedes:** the part of [ADR 0042](0042-signed-releases-and-the-update-check.md)
decision 1 on where the CI copy of the release key lives and on a release built without it
**Extends:** ADR 0042 decision 3, on what `lpctl upgrade` does with a release that does not
verify

## Context

ADR 0042 put the release key in the repository's CI secrets and let the workflow sign with a
key made for the run when the secret was absent. The APK's keystore followed the same
pattern. Two things have changed since. The project publishes packages that people install,
so a release signed with a key nobody can check is of no use to them. And a release needs
trials on real devices before it is published, with the packages that will be published,
while the workflow could build packages only by publishing them.

## Decision

1. **The signing keys belong to one job, and it waits for a person.** The release key and
   the APK's keystore are secrets of the GitHub environment `release`, which has a required
   reviewer. The job that runs in it receives the finished packages, signs them and runs
   nothing that the build jobs compiled. Building needs no key, and publishing needs none.
2. **A missing key stops the release.** The workflow and `scripts/sign-release.sh` sign with
   the project's keys or fail, and the checksum file's signature is verified against the key
   compiled into `lpctl` before anything is published.
3. **What is signed is what was built.** Each job reports the checksums of its files, and the
   next job refuses a set of files that differs from them in any way.
4. **A dry run is a release without the publishing.** Started by hand on `main`, it takes the
   same jobs, the same approval and the same keys, and leaves the packages on the workflow
   run. Only a pushed version tag reaches the job that publishes. A dry run is refused for a
   version that already has a tag, so two different packages never carry a released version.
5. **`lpctl upgrade` passes over a release that does not verify.** It says so, tries the next
   newest that is still newer than the one running, and installs the first that passes every
   check of ADR 0042 decision 3. It asks only GitHub's hosts, over HTTPS, wherever a redirect
   leads.

## Consequences

Every release and every dry run needs the reviewer once, after the builds have finished. A
fork has to make its own `release` environment and keys, and put its own public key in
`lpctl` and `install.sh`, before its workflow signs anything. GitHub creates an environment a
workflow names when it does not exist, without a reviewer, so the environment is made before
the workflow that names it is merged. A signed package of an unpublished version can exist
outside the releases page, on the runs of people who may start one; it is the project's, and
the version it carries is published or superseded soon after. A release with a damaged
checksum file no longer blocks upgrades to a good one below it.
