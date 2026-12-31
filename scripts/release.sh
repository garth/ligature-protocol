#!/usr/bin/env bash
# Cuts a release (LP-85):
#
#   scripts/release.sh X.Y.Z
#
# The release is X.Y.Z-alpha: every release carries the -alpha suffix while
# the project is alpha (a version given with its own suffix is kept as it is).
# Sets the version under [workspace.package] in impl/Cargo.toml (every crate and
# the Android app take theirs from it), refreshes Cargo.lock, moves the
# Unreleased section of CHANGELOG.md under the version with today's date,
# and commits as "Release vX.Y.Z-alpha". It never pushes or tags: the commit
# goes to main through a pull request, and once that is merged a dry run of the
# release workflow builds and signs the packages. When they have been tried, the
# tag vX.Y.Z-alpha is made on that same commit, with their checksum in its
# message, and pushed (the script prints the steps), and the workflow publishes
# those packages as a GitHub release, marked a pre-release, with the changelog
# section as its notes.
#
# Needs a clean working tree and a non-empty Unreleased section.
set -euo pipefail

usage() { sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2; }
[ $# -eq 1 ] || usage
version=$1
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] \
    || { echo "release.sh: $version is not X.Y.Z or X.Y.Z-pre" >&2; exit 2; }
[[ $version == *-* ]] || version=$version-alpha

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
if ! git diff --quiet || ! git diff --cached --quiet; then
    echo "release.sh: the working tree has uncommitted changes" >&2
    exit 1
fi
if git rev-parse -q --verify "refs/tags/v$version" >/dev/null; then
    echo "release.sh: tag v$version exists" >&2
    exit 1
fi
old=$(scripts/version.sh)
[ "$old" != "$version" ] || { echo "release.sh: the version is already $version" >&2; exit 1; }

unreleased=$(awk '/^## \[Unreleased\]/ { found = 1; next } /^## \[/ { if (found) exit } found && NF { print }' CHANGELOG.md)
[ -n "$unreleased" ] || { echo "release.sh: the Unreleased section of CHANGELOG.md is empty" >&2; exit 1; }

cargo=(cargo)
command -v cargo >/dev/null 2>&1 && cargo --version >/dev/null 2>&1 || cargo=(mise exec rust@stable -- cargo)

# The workspace version and the version each path dependency names.
perl -pi -e 's/^(version = )"\Q'"$old"'\E"$/$1"'"$version"'"/ if $in; $in = 1 if /^\[workspace\.package\]/; $in = 0 if /^\[workspace\.dependencies\]/' impl/Cargo.toml
perl -pi -e 's/(path = "crates\/[a-z-]+", version = )"\Q'"$old"'\E"/$1"'"$version"'"/' impl/Cargo.toml
[ "$(scripts/version.sh)" = "$version" ] || { echo "release.sh: failed to set the version" >&2; exit 1; }
(cd impl && "${cargo[@]}" update --workspace --offline --quiet)

today=$(date -u +%F)
perl -0pi -e 's/^## \[Unreleased\]\n/## [Unreleased]\n\n## ['"$version"'] - '"$today"'\n/m' CHANGELOG.md

git add impl/Cargo.toml impl/Cargo.lock CHANGELOG.md
git commit -q -m "Release v$version"
cat <<EOT
committed the release of v$version on $(git branch --show-current). Next:
  git push -u origin $(git branch --show-current)    # then open a pull request against main
once the pull request is merged, a dry run builds and signs the packages; approve it on
its page:
  gh workflow run release.yml --ref main
fetch them from a checkout of main's commit, keep the command it prints and try them:
  git fetch origin && git switch --detach origin/main
  scripts/fetch-signed.sh ../ligature-v$version
then run that command, which tags the commit with the checksum of the files you tried,
check the tag and push it, which publishes the same files:
  scripts/check-tag.sh $version ../ligature-v$version .
  git push origin v$version
EOT
