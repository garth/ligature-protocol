#!/bin/sh
# Writes SHA256SUMS over a release's assets and signs it with the project's
# release key (LP-139, ADR 0042):
#
#   scripts/sign-release.sh ASSET_DIR VERSION SECRET_KEY [PUBLIC_KEY]
#
# ASSET_DIR holds the tarballs and the APK and receives SHA256SUMS (bare file
# names, so it checks from inside the directory) and SHA256SUMS.minisig.
# SECRET_KEY is the release key's file, made without a password by minisign or
# rsign. The signature is then verified against PUBLIC_KEY, which is the one
# compiled into lpctl unless another is given, so a wrong key fails here and not
# at the next `lpctl upgrade`. The trusted comment is "ligature-protocol
# vVERSION": lpctl checks it against the version it asked for, so one release's
# checksums cannot stand in for another's. Signs with minisign or rsign
# (rsign2), whichever is on PATH; the release workflow runs this on the
# collected assets.
set -eu

[ $# -ge 3 ] && [ -n "$3" ] || {
    echo "usage: sign-release.sh ASSET_DIR VERSION SECRET_KEY [PUBLIC_KEY]" >&2
    exit 2
}
root=$(cd "$(dirname "$0")/.." && pwd)
dir=$1
version=$2
[ -s "$3" ] || { echo "sign-release.sh: no release key in $3" >&2; exit 1; }
key=$(cd "$(dirname "$3")" && pwd)/$(basename "$3")
public=${4:-$(sed -n 's/^pub const RELEASE_PUBLIC_KEY: &str = "\(.*\)";$/\1/p' "$root/impl/crates/lpctl/src/upgrade.rs")}
comment="ligature-protocol v$version"

cd "$dir"
rm -f SHA256SUMS SHA256SUMS.minisig
assets=
for f in *.tar.gz *.apk; do
    [ -e "$f" ] && assets="$assets $f"
done
[ -n "$assets" ] || { echo "sign-release.sh: no tarball or APK in $dir" >&2; exit 1; }
# shellcheck disable=SC2086
if command -v sha256sum >/dev/null 2>&1; then
    sha256sum $assets > SHA256SUMS
else
    shasum -a 256 $assets > SHA256SUMS
fi

# A key rsign made without a password is one with an empty password to
# minisign, which asks for it: the empty line answers.
if command -v minisign >/dev/null 2>&1; then
    echo | minisign -S -s "$key" -x SHA256SUMS.minisig -t "$comment" -m SHA256SUMS >/dev/null
    minisign -V -q -P "$public" -x SHA256SUMS.minisig -m SHA256SUMS
elif command -v rsign >/dev/null 2>&1; then
    rsign sign -W -s "$key" -x SHA256SUMS.minisig -t "$comment" SHA256SUMS </dev/null >/dev/null
    rsign verify -q -P "$public" -x SHA256SUMS.minisig SHA256SUMS
else
    echo "sign-release.sh: neither minisign nor rsign is on PATH" >&2
    exit 1
fi
cat SHA256SUMS
echo "signed as SHA256SUMS.minisig (trusted comment: $comment)"
