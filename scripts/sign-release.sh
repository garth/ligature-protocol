#!/bin/sh
# Writes SHA256SUMS over a release's packages and signs it with the project's
# release key (LP-139, ADR 0042):
#
#   scripts/sign-release.sh ASSET_DIR VERSION SECRET_KEY [PUBLIC_KEY]
#
# ASSET_DIR holds the three tarballs and the APK and receives SHA256SUMS (bare
# file names, so it checks from inside the directory) and SHA256SUMS.minisig.
# SECRET_KEY is the release key's file, which has no password. The result is
# then verified with verify-release.sh against PUBLIC_KEY, which is the one
# compiled into lpctl unless another is given, so a wrong key fails here and not
# at the next `lpctl upgrade`. The trusted comment is "ligature-protocol
# vVERSION": lpctl checks it against the version it asked for, so one release's
# checksums cannot stand in for another's. Signs with minisign or rsign
# (rsign2), whichever is on PATH; the release workflow runs this with minisign.
set -eu

[ $# -ge 3 ] && [ -n "$3" ] || {
    echo "usage: sign-release.sh ASSET_DIR VERSION SECRET_KEY [PUBLIC_KEY]" >&2
    exit 2
}
scripts=$(cd "$(dirname "$0")" && pwd)
dir=$1
version=$2
[ -s "$3" ] || { echo "sign-release.sh: no release key in $3" >&2; exit 1; }
key=$(cd "$(dirname "$3")" && pwd)/$(basename "$3")
public=${4:-}
comment="ligature-protocol v$version"

cd "$dir"
rm -f SHA256SUMS SHA256SUMS.minisig
set --
for f in *.tar.gz *.apk; do
    if [ -e "$f" ]; then set -- "$@" "$f"; fi
done
[ $# -gt 0 ] || { echo "sign-release.sh: no tarball or APK in $dir" >&2; exit 1; }
if command -v sha256sum >/dev/null 2>&1; then
    sha256sum -- "$@" > SHA256SUMS
else
    shasum -a 256 -- "$@" > SHA256SUMS
fi

# "No password" is two things. `minisign -G -W` writes a key that is not
# encrypted, which rsign 0.6.7 refuses. `rsign generate -W` writes one encrypted
# with an empty password, which minisign asks for: the empty line answers.
if command -v minisign >/dev/null 2>&1; then
    echo | minisign -S -s "$key" -x SHA256SUMS.minisig -t "$comment" -m SHA256SUMS >/dev/null
elif command -v rsign >/dev/null 2>&1; then
    rsign sign -W -s "$key" -x SHA256SUMS.minisig -t "$comment" SHA256SUMS </dev/null >/dev/null
else
    echo "sign-release.sh: neither minisign nor rsign is on PATH" >&2
    exit 1
fi
"$scripts/verify-release.sh" . "$version" ${public:+"$public"}
