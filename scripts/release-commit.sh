#!/bin/sh
# Checks the commit a release is made from (#11):
#
#   scripts/release-commit.sh VERSION untagged|tagged
#
# HEAD has to be on origin's main. For `untagged` the tag vVERSION must not
# exist on origin, since a version is signed before it is tagged; for `tagged`
# it has to name HEAD. The release workflow asks before it builds, signs and
# publishes, as a tag or main can change while a run waits.
set -eu

version=$1
state=$2
refuse() {
    echo "release-commit.sh: $1" >&2
    exit 1
}
head=$(git rev-parse HEAD)
git fetch --quiet origin refs/heads/main
git merge-base --is-ancestor "$head" FETCH_HEAD || refuse "$head is not on main"
# An annotated tag is followed by the commit it names.
refs=$(git ls-remote origin "refs/tags/v$version" "refs/tags/v$version^{}")
tagged=$(printf '%s\n' "$refs" | awk 'END { print $1 }')
case $state in
untagged) [ -z "$tagged" ] || refuse "v$version is already tagged: merge the next release first" ;;
tagged) [ "$tagged" = "$head" ] || refuse "v$version is on ${tagged:-no commit}, not on $head" ;;
*) refuse "the second argument is untagged or tagged" ;;
esac
