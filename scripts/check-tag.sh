#!/bin/sh
# Checks that a version's tag is for the release files in a directory (ADR 0048):
#
#   scripts/check-tag.sh VERSION DIR [REMOTE]
#
# The tag vVERSION has to be annotated and to name HEAD, and one line of its
# message has to give the SHA-256 of DIR/SHA256SUMS, which lists the packages:
#
#   SHA256SUMS: <64 hexadecimal digits>
#
# fetch-signed.sh prints the command that makes such a tag. The release workflow
# runs this on the files it is about to publish, so they are the ones that were
# tried, and not another signed set of the same commit. The tag is read from
# REMOTE, which is origin unless another is given; `.` reads one that has not
# been pushed yet. An actions/checkout may keep only the commit of the tag it
# checks out, so the local copy is not used.
set -eu

version=$1
dir=$2
refuse() {
    echo "check-tag.sh: $1" >&2
    exit 1
}
git fetch --quiet --no-tags "${3:-origin}" "refs/tags/v$version" || refuse "there is no tag v$version"
tag=$(git rev-parse FETCH_HEAD)
[ "$(git cat-file -t "$tag")" = tag ] \
    || refuse "v$version is not an annotated tag; make it with the command fetch-signed.sh prints"
head=$(git rev-parse HEAD)
commit=$(git rev-parse "$tag^{commit}")
[ "$commit" = "$head" ] || refuse "v$version is on $commit, not on $head"
lines=$(git cat-file tag "$tag" | sed '1,/^$/d' | grep '^SHA256SUMS:' || true)
printf '%s\n' "$lines" | grep -Eqx 'SHA256SUMS: [0-9a-f]{64}' && [ "$(printf '%s\n' "$lines" | grep -c '')" -eq 1 ] \
    || refuse "the message of v$version needs one line \"SHA256SUMS: \" with a SHA-256, as fetch-signed.sh prints it"
if command -v sha256sum >/dev/null 2>&1; then
    sum=$(sha256sum < "$dir/SHA256SUMS")
else
    sum=$(shasum -a 256 < "$dir/SHA256SUMS")
fi
sum=${sum%% *}
[ "${lines#SHA256SUMS: }" = "$sum" ] \
    || refuse "v$version is for the files with ${lines#SHA256SUMS: }, and these have $sum"
echo "v$version is for these files, on $commit"
