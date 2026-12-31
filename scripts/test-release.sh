#!/usr/bin/env bash
# Tests the release scripts and install.sh (#11), as CI does on Linux and macOS:
#
#   scripts/test-release.sh
#
# Everything happens in a temporary directory, with a release key made for the
# run and stand-ins for gh, apksigner and the service managers. Needs git, a C
# compiler and minisign.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=test@example.org
export GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=test@example.org

# passes WHAT COMMAND...: it succeeds.
passes() {
    local what=$1
    shift
    "$@" > "$work/out" 2>&1 || { echo "FAIL: $what"; cat "$work/out"; exit 1; }
    echo "ok: $what"
}
# refuses WHAT TEXT COMMAND...: it fails and says TEXT.
refuses() {
    local what=$1 text=$2
    shift 2
    if "$@" > "$work/out" 2>&1 || ! grep -qF -- "$text" "$work/out"; then
        echo "FAIL: $what, expected a refusal with: $text"
        cat "$work/out"
        exit 1
    fi
    echo "ok, refused: $what"
}
sums() { if command -v sha256sum > /dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi; }

# A repository with the scripts and a version, and the origin it came from.
repo=$work/repo
mkdir -p "$repo/impl/crates/lpctl/src" "$work/bin"
cp -R "$root/scripts" "$repo/scripts"
cp "$root/impl/crates/lpctl/src/upgrade.rs" "$repo/impl/crates/lpctl/src/"
set_version() { printf '[workspace.package]\nversion = "%s"\n\n[workspace.dependencies]\n' "$1" > "$repo/impl/Cargo.toml"; }
set_version 1.2.3-alpha
git init -q -b main "$repo"
git -C "$repo" add -A
git -C "$repo" commit -q -m one
git clone -q --bare "$repo" "$work/origin.git"
git -C "$repo" remote add origin "$work/origin.git"
cd "$repo"

echo "# version.sh"
passes "a version" scripts/version.sh
[ "$(cat "$work/out")" = 1.2.3-alpha ]
# shellcheck disable=SC2016
for bad in '' 1.2 '1.2.3 x' '1.2.3-$(id)' '1.2.3/..' '1.2.3";id;"'; do
    set_version "$bad"
    refuses "the version '$bad'" "is not X.Y.Z" scripts/version.sh
done
set_version 1.2.3-alpha

echo "# check-files.sh"
files=$work/files
mkdir "$files"
echo a > "$files/a.txt"
echo b > "$files/b.apk"
good=$(cd "$files" && sums a.txt b.apk)
check() { printf '%s\n' "$1" | scripts/check-files.sh "$files"; }
passes "the files listed" check "$good"
refuses "an empty list" "the list of checksums is empty" check ""
refuses "a job that reported nothing" "no checksum was reported for a.txt" check "  a.txt
${good#*$'\n'}"
refuses "a short digest" "not a checksum and a file name" check "abc  a.txt"
refuses "a name with a space" "not a checksum and a file name" check "$good c"
refuses "a path" "not a checksum and a file name" check "${good/a.txt/../a.txt}"
refuses "a missing file" "does not hold the files listed" check "$good
${good%% *}  c.txt"
refuses "a changed file" "FAILED" check "${good/#????/0000}"
echo c > "$files/more than listed"
refuses "a file too many" "does not hold the files listed" check "$good"

echo "# sign-release.sh and verify-release.sh"
keys=$work/keys
mkdir "$keys"
minisign -G -W -p "$keys/pub" -s "$keys/key" > /dev/null
minisign -G -W -p "$keys/other.pub" -s "$keys/other" > /dev/null
public=$(sed -n 2p "$keys/pub")
fresh() {
    rm -rf "$work/release"
    mkdir "$work/release"
    for f in android.apk linux-aarch64.tar.gz linux-x86_64.tar.gz macos-universal.tar.gz; do
        echo "$f" > "$work/release/ligature-1.2.3-alpha-$f"
    done
}
sign() { scripts/sign-release.sh "$work/release" "${2:-1.2.3-alpha}" "$keys/$1" "$public"; }
verify() { scripts/verify-release.sh "$work/release" "${1:-1.2.3-alpha}" "$public"; }
fresh
passes "a release is signed" sign key
passes "and verifies" verify
cp -R "$work/release" "$work/signed"
refuses "another version" "not v1.2.4-alpha" verify 1.2.4-alpha
refuses "lpctl's key, when none is given" "not signed with the release key" \
    scripts/verify-release.sh "$work/release" 1.2.3-alpha
echo x >> "$work/release/ligature-1.2.3-alpha-android.apk"
refuses "a changed package" "FAILED" verify
fresh
refuses "a key that is not the release key" "not signed with the release key" sign other
refuses "no key" "no release key in" sign missing
rm "$work/release/ligature-1.2.3-alpha-android.apk"
refuses "a package missing" "does not list the four packages" sign key
fresh
echo x > "$work/release/a package with spaces.apk"
refuses "a package too many, with spaces" "does not list the four packages" sign key

echo "# release-commit.sh"
commit() { scripts/release-commit.sh 1.2.3-alpha "$1"; }
passes "a commit on main, not tagged" commit untagged
refuses "a tag that is missing" "is on no commit" commit tagged
git tag -a v1.2.3-alpha -m test
git push -q origin v1.2.3-alpha
passes "an annotated tag on the commit" commit tagged
refuses "a version tagged already" "already tagged" commit untagged
git commit -q --allow-empty -m two
refuses "a commit that is not on main" "is not on main" commit untagged
git push -q origin main
refuses "a tag on another commit" "not on $(git rev-parse HEAD)" commit tagged

echo "# fetch-signed.sh"
export STAND_IN=$work/stand-in
mkdir "$STAND_IN"
cat > "$work/bin/gh" <<'STUB'
#!/bin/sh
case "$*" in
*/workflows/release.yml/runs*"head_sha=$(git rev-parse HEAD)"*) cat "$STAND_IN/runs" ;;
*/actions/runs/*/artifacts*) for a in "$@"; do case $a in */runs/*) a=${a%/artifacts}; cat "$STAND_IN/${a##*/}" ;; esac; done ;;
"run download 7 -n signed-1.2.3-alpha-attempt-2 -D "*) cp -R "$STAND_IN/../signed" "$7" ;;
*) echo "unexpected: gh $*" >&2; exit 1 ;;
esac
STUB
chmod +x "$work/bin/gh"
export PATH=$work/bin:$PATH
fetch() { rm -rf "$work/fetched"; scripts/fetch-signed.sh "$work/fetched" "$public"; }
: > "$STAND_IN/runs"
refuses "a commit without a dry run" "no finished dry run" fetch
echo 7 > "$STAND_IN/runs"
: > "$STAND_IN/7"
refuses "a dry run whose files are gone" "no finished dry run" fetch
echo signed-1.2.3-alpha-attempt-2 > "$STAND_IN/7"
passes "the one signed set" fetch
grep -qF "commit $(git rev-parse HEAD), run 7, artifact signed-1.2.3-alpha-attempt-2" "$work/out"
cmp "$work/signed/SHA256SUMS" "$work/fetched/SHA256SUMS"
refuses "a directory that exists" "exists already" scripts/fetch-signed.sh "$work/fetched"
refuses "files another key signed" "not signed with the release key" scripts/fetch-signed.sh "$work/fetched-2"
printf '%s\n' signed-1.2.3-alpha-attempt-1 signed-1.2.3-alpha-attempt-2 > "$STAND_IN/7"
refuses "two attempts" "more than one signed set" fetch
echo signed-1.2.3-alpha-attempt-1 | tee "$STAND_IN/7" > "$STAND_IN/8"
printf '7\n8\n' > "$STAND_IN/runs"
refuses "two runs" "8 signed-1.2.3-alpha-attempt-1" fetch

echo "# check-tag.sh, on the tag that fetch-signed.sh says to make"
echo signed-1.2.3-alpha-attempt-2 > "$STAND_IN/7"
echo 7 > "$STAND_IN/runs"
passes "the signed set again" fetch
command=$(sed -n 's/^  \(git tag -a \)/\1/p' "$work/out")
sum=$(sums < "$work/fetched/SHA256SUMS")
sum=${sum%% *}
git tag -d v1.2.3-alpha > /dev/null
eval "$command"
check_tag() { scripts/check-tag.sh 1.2.3-alpha "${1:-$work/fetched}" "${2:-origin}"; }
# retag MESSAGE...: the version's tag again, each argument a paragraph.
retag() {
    local paragraphs=()
    for m in "$@"; do paragraphs+=(-m "$m"); done
    git tag -f -a v1.2.3-alpha "${paragraphs[@]}" > /dev/null
    git push -qf origin v1.2.3-alpha
}
passes "the command's tag, before it is pushed" check_tag "$work/fetched" .
refuses "while origin has the tag of another commit" "not on $(git rev-parse HEAD)" check_tag
git push -qf origin v1.2.3-alpha
git tag -f v1.2.3-alpha HEAD > /dev/null
passes "the pushed tag, though the checkout kept only its commit" check_tag
# The set that was tried has gone, and another one of the same commit is left.
cp -R "$work/fetched" "$work/another"
echo >> "$work/another/SHA256SUMS"
refuses "another signed set of the commit" "is for the files with $sum" check_tag "$work/another"
git push -qf origin v1.2.3-alpha
refuses "a tag without a message" "is not an annotated tag" check_tag
retag "Ligature Protocol v1.2.3-alpha"
refuses "a message without the checksum" "needs one line" check_tag
retag "one" "SHA256SUMS: $sum" "SHA256SUMS: $sum"
refuses "the checksum twice" "needs one line" check_tag
retag "one" "SHA256SUMS: $sum
SHA256SUMS: none"
refuses "a second line of another shape" "needs one line" check_tag
retag "one" "SHA256SUMS: ${sum%?}"
refuses "a checksum cut short" "needs one line" check_tag
retag "one" "SHA256SUMS: $sum and more"
refuses "a line with more on it" "needs one line" check_tag
git tag -d v1.2.3-alpha > /dev/null
git push -q origin :v1.2.3-alpha
refuses "no tag at all" "there is no tag" check_tag

echo "# sign-apk.sh"
export ANDROID_HOME=$work/sdk ANDROID_KEYSTORE_PASSWORD=p ANDROID_KEY_ALIAS=1 ANDROID_KEY_PASSWORD=p
ANDROID_KEYSTORE_BASE64=$(echo keystore | base64)
export ANDROID_KEYSTORE_BASE64
mkdir -p "$ANDROID_HOME/build-tools/36.0.0"
cat > "$ANDROID_HOME/build-tools/36.0.0/apksigner" <<'STUB'
#!/bin/sh
if [ "$1" = verify ]; then
    cat "$STAND_IN/certificates"
    exit
fi
while [ $# -gt 1 ]; do
    case $1 in
    --ks) [ "$(cat "$2")" = keystore ] && [ -z "$(find "$2" -perm -040 -o -perm -004)" ] || exit 1; echo "$2" > "$STAND_IN/keystore" ;;
    --out) out=$2 ;;
    esac
    shift
done
cp "$1" "$out"
STUB
chmod +x "$ANDROID_HOME/build-tools/36.0.0/apksigner"
apk() { scripts/sign-apk.sh "$files/b.apk" "$work/signed.apk" "$@"; }
certificate() { echo "Signer #$1 certificate SHA-256 digest: $2"; }
ours=678042d42daee113c66fa79036a4cffe6943268e29c10184aa147869ee1f1bea
certificate 1 "$ours" > "$STAND_IN/certificates"
passes "the project's certificate" apk
[ -f "$work/signed.apk" ] && [ ! -e "$(cat "$STAND_IN/keystore")" ]
certificate 1 "${ours/6/7}" > "$STAND_IN/certificates"
refuses "another certificate" "is not the project's" apk
[ ! -e "$work/signed.apk" ]
{ certificate 1 "$ours"; certificate 2 "${ours/6/7}"; } > "$STAND_IN/certificates"
refuses "a second signer" "is not the project's" apk
: > "$STAND_IN/certificates"
refuses "no certificate" "is not the project's" apk

echo "# install.sh"
export HOME=$work/home LIGATURE_BIN_DIR=$work/home/bin LIGATURE_APP_DIR=$work/home/apps
for stub in systemctl launchctl; do
    # shellcheck disable=SC2016
    printf '#!/bin/sh\n[ "$1" != print ]\n' > "$work/bin/$stub"
    chmod +x "$work/bin/$stub"
done
package=$work/ligature-1.2.3-alpha-linux-x86_64
mkdir -p "$package/Ligature.app" "$work/build/Ligature.app" "$HOME"
cp "$root/packaging/install.sh" "$package/"
cp "$root/impl/crates/ligatured/systemd/ligatured.service" \
    "$root/impl/crates/ligatured/launchd/org.ligatureprotocol.ligatured.plist" "$package/"
for b in ligatured lpctl lpview; do
    printf '#!/bin/sh\n' | tee "$package/$b" > "$work/build/$b"
    chmod +x "$package/$b" "$work/build/$b"
done
installed() { "$@" && [ -x "$LIGATURE_BIN_DIR/lpctl" ] && rm -r "$LIGATURE_BIN_DIR"; }
cd "$package"
refuses "a release that nobody checked" "--verified was not given" ./install.sh
refuses "nor with its directory named" "--verified was not given" ./install.sh . --no-start
[ ! -e "$LIGATURE_BIN_DIR" ]
passes "a release checked before it was unpacked" installed ./install.sh --verified
passes "a build from a checkout" installed "$root/packaging/install.sh" "$work/build"
# Released updaters check the tarball and then run the script without options.
printf '#include <stdlib.h>\nint main(void) { return system("exec sh install.sh") != 0; }\n' > "$work/lpctl.c"
cc -o "$work/lpctl" "$work/lpctl.c"
passes "an earlier lpctl upgrade" installed "$work/lpctl"
echo "all passed"
