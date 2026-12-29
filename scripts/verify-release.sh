#!/bin/sh
# Verifies the six files of a release before anyone uses or publishes them (#11):
#
#   scripts/verify-release.sh DIR VERSION [PUBLIC_KEY]
#
# DIR has to hold the four packages of VERSION, SHA256SUMS and
# SHA256SUMS.minisig and nothing else; the signature has to be PUBLIC_KEY's,
# which is the one compiled into lpctl unless another is given, and to name
# VERSION in its trusted comment; and each package has to match its checksum.
# Uses minisign or rsign (rsign2), whichever is on PATH.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$1"
version=$2
public=${3:-$(sed -n 's/^pub const RELEASE_PUBLIC_KEY: &str = "\(.*\)";$/\1/p' "$root/impl/crates/lpctl/src/upgrade.rs")}
refuse() {
    echo "verify-release.sh: $1" >&2
    exit 1
}

for f in SHA256SUMS SHA256SUMS.minisig; do
    [ -f "$f" ] || refuse "there is no $f"
done
if command -v minisign >/dev/null 2>&1; then
    minisign -V -q -P "$public" -x SHA256SUMS.minisig -m SHA256SUMS \
        || refuse "SHA256SUMS is not signed with the release key"
elif command -v rsign >/dev/null 2>&1; then
    rsign verify -q -P "$public" -x SHA256SUMS.minisig SHA256SUMS \
        || refuse "SHA256SUMS is not signed with the release key"
else
    refuse "neither minisign nor rsign is on PATH"
fi
# The signature above covers this line too.
comment=$(sed -n '3s/^trusted comment: //p' SHA256SUMS.minisig)
[ "$comment" = "ligature-protocol v$version" ] || refuse "the signature is for \"$comment\", not v$version"

names=$(sed 's/^.\{66\}//' SHA256SUMS | LC_ALL=C sort)
expected="ligature-$version-android.apk
ligature-$version-linux-aarch64.tar.gz
ligature-$version-linux-x86_64.tar.gz
ligature-$version-macos-universal.tar.gz"
[ "$names" = "$expected" ] || refuse "SHA256SUMS does not list the four packages of $version"
if command -v sha256sum >/dev/null 2>&1; then
    own=$(sha256sum SHA256SUMS SHA256SUMS.minisig)
else
    own=$(shasum -a 256 SHA256SUMS SHA256SUMS.minisig)
fi
printf '%s\n%s\n' "$(cat SHA256SUMS)" "$own" | "$root/scripts/check-files.sh" .
echo "verified the release files of $version"
