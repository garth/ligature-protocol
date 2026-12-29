#!/bin/sh
# Checks that a directory holds exactly the files a list of checksums names,
# each with its checksum (#11):
#
#   scripts/check-files.sh DIR < SUMS
#
# SUMS has a line per file, as sha256sum writes them. The release workflow
# runs this on the files one job hands to the next, against the checksums the
# first job reported, so that what is signed is what was built and what is
# published is what was signed.
set -eu

dir=$1
sums=$(cat)
listed=$(printf '%s\n' "$sums" | awk 'NF { print $2 }' | LC_ALL=C sort)
present=$(cd "$dir" && find . -type f | sed 's|^\./||' | LC_ALL=C sort)
if [ -z "$listed" ] || [ "$listed" != "$present" ]; then
    printf 'check-files.sh: %s does not hold the files listed.\nListed:\n%s\nPresent:\n%s\n' \
        "$dir" "$listed" "$present" >&2
    exit 1
fi
cd "$dir"
printf '%s\n' "$sums" | sed '/^[[:space:]]*$/d' | sha256sum --strict -c -
