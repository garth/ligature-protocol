#!/bin/sh
# Checks that a directory holds exactly the files a list of checksums names,
# each with its checksum (#11):
#
#   scripts/check-files.sh DIR < SUMS
#
# SUMS has a line per file, as sha256sum writes them: 64 hexadecimal digits, two
# spaces and a plain file name. The release workflow's sign job runs this on the
# packages it receives, against the checksums the build jobs reported, so that
# what is signed is what was built; verify-release.sh runs it on a release.
set -eu

dir=$1
sums=$(cat)
refuse() {
    echo "check-files.sh: $1" >&2
    exit 1
}
[ -n "$sums" ] || refuse "the list of checksums is empty"
malformed=$(printf '%s\n' "$sums" | grep -Evx '[0-9a-f]{64} [ *][A-Za-z0-9][A-Za-z0-9._+-]*' || true)
case $malformed in
'') ;;
' '*) refuse "no checksum was reported for$(printf '%s\n' "$malformed" | sed -n '1s/  */ /p')" ;;
*) refuse "not a checksum and a file name: $malformed" ;;
esac
listed=$(printf '%s\n' "$sums" | sed 's/^.\{66\}//' | LC_ALL=C sort)
present=$(cd "$dir" && find . ! -type d | sed 's|^\./||' | LC_ALL=C sort)
if [ "$listed" != "$present" ]; then
    printf 'check-files.sh: %s does not hold the files listed.\nListed:\n%s\nPresent:\n%s\n' \
        "$dir" "$listed" "$present" >&2
    exit 1
fi
cd "$dir"
if command -v sha256sum >/dev/null 2>&1; then
    printf '%s\n' "$sums" | sha256sum -c -
else
    printf '%s\n' "$sums" | shasum -a 256 -c -
fi
