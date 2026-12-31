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
while the workflow could build packages only by publishing them. A second build of the same
commit gives other files, and a device that already runs a version does not upgrade to it, so
the trials have to use the files that are published.

## Decision

1. **The signing keys belong to one job, and it waits for a person.** The release key and
   the APK's keystore are secrets of the GitHub environment `release`, which has a required
   reviewer. The job that runs in it receives the finished packages, signs them and runs
   nothing that the build jobs compiled. Building needs no key, and publishing needs none.
   The commit has to be on `main`, and its version not tagged yet.
2. **A missing key stops the release.** The workflow and `scripts/sign-release.sh` sign with
   the project's keys or fail. The checksum file's signature is verified against the key
   compiled into `lpctl`, and the APK's certificate has to be the one every release has had,
   which `scripts/sign-apk.sh` names by its SHA-256.
3. **What is signed is what was built.** Each job reports the checksums of its files, and the
   next job refuses a set of files that differs from them in any way.
4. **A release is built and signed once, before its tag.** The workflow is started by hand on
   `main`, as a dry run: it builds, waits for the approval, signs, and leaves the six files on
   its run. The devices are tried with those files. Pushing the version's tag on the same commit
   publishes them, and builds and signs nothing. `scripts/fetch-signed.sh` finds them by the
   commit, for the trials and for the publishing job alike, and verifies them. A commit can be
   signed more than once, so the tag also names the files: it is annotated, and one line of its
   message, `SHA256SUMS:` and 64 hexadecimal digits, is the SHA-256 of the checksum file that
   was tried. `fetch-signed.sh` prints the command that makes the tag, and
   `scripts/check-tag.sh` compares it with the files before they are published. The job refuses a
   tag that is not on `main`, that moves while it runs or that is not for the files it found, a
   commit without signed files, and a commit with more than one set of them.
5. **`lpctl upgrade` passes over a release that does not verify.** It says so, tries the next
   newest that is still newer than the one running, and installs the first that passes every
   check of ADR 0042 decision 3. A release that lacks a file it lists is passed over too, while
   a network failure ends the upgrade. `--check` and the daily notice name a version only once
   its checksum file verifies. `lpctl` asks only GitHub's hosts, over HTTPS, and checks the
   address again at every redirect.
6. **A download is verified before it is unpacked.** The install guide gives the key and the
   commands. `install.sh` comes out of the tarball and cannot vouch for it: a changed tarball
   would bring its own. In a release it therefore only reminds, and stops until it is told, with
   `--verified`, that the check was made. `lpctl upgrade` makes the check and passes the option;
   its versions up to 0.2.0-alpha do not know it, so `install.sh` leaves the reminder out when
   the program that started it is called `lpctl`, whichever program that is.

## Alternatives considered

The tag's run could build, sign and then wait for a second approval while its packages are
tried. The tag would then be public before the trials, a failed trial would use up the version,
and GitHub ends a job that has waited 30 days. Publishing the dry run's files needs one approval
and no tag until the trials have passed.

## Consequences

Every dry run needs the reviewer once, after the builds have finished, and a tag needs no
approval, since it can publish only what was approved. Who may push a version tag is left to the
repository's tag rules. A release has to be tagged while GitHub still keeps the dry run's files,
90 days by default. A tag pushed before its dry run has finished publishes nothing, and its
version cannot be signed afterwards, so the next version is used.

A fork has to make its own `release` environment and keys, and put its own public key in
`lpctl` and the install guide and its own certificate in `scripts/sign-apk.sh`, before its
workflow signs anything. GitHub creates an environment a workflow names when it does not exist,
without a reviewer, so the environment is made before the workflow that names it is merged. A
signed package of an unpublished version can exist outside the releases page, on a run that
anyone signed in to GitHub can open. It is the project's, but two dry runs of one version can
differ, and only the published one is the release. A release with a damaged checksum file no
longer blocks upgrades to a good one below it.

The daily notice stays silent about a release that does not verify, and only `lpctl upgrade`
names one. A release signed with a new key does not verify in the versions that know the old one,
so they would not announce it. How their users are told is to be decided before the release key
is ever changed.
