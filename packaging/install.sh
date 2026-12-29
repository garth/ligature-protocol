#!/bin/sh
# Installs ligatured, lpctl and lpview for the current user and runs the daemon as a
# service: a systemd user unit on Linux, a launchd agent on macOS (LP-85).
#
#   ./install.sh [SOURCE_DIR] [--no-start]
#
# SOURCE_DIR holds the two binaries; it defaults to this script's directory,
# which is the case in a release tarball. From a checkout, point it at
# impl/target/release after `cargo build --release -p ligatured -p lpctl -p lpview`.
# lpview, the screen viewer, is installed when it is there.
# --no-start installs and enables the service without starting it, for a
# machine where a daemon is still running by hand.
#
# Binaries go to ~/.local/bin (LIGATURE_BIN_DIR overrides). On macOS the
# daemon goes instead into Ligature.app in ~/Applications (LIGATURE_APP_DIR
# overrides), since macOS shows notifications only from a bundled process
# (LP-94): a release tarball carries the bundle, and from a checkout it is
# built here with macos-bundle.sh. State lives in the
# platform data directory and the control socket in the platform runtime
# directory, both defaults of the binaries, so lpctl needs no --data-dir. A
# daemon that was run by hand with --data-dir keeps its identity if that
# directory is moved to the platform location before the service starts:
#   Linux: mv data ~/.local/share/ligature
#   macOS: mv data "$HOME/Library/Application Support/ligature"
#
# A tarball unpacked beside the SHA256SUMS of its release is checked against it
# before anything is installed, and so is that file's signature when
# SHA256SUMS.minisig is there and minisign or rsign is on PATH (#11). This
# script came out of the same tarball and cannot vouch for it: the commands
# under "Verifying a download" in the install guide, run before unpacking, do.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
source_dir=$here
start=yes
for arg in "$@"; do
    case $arg in
        --no-start) start=no ;;
        --help|-h) sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) source_dir=$(cd "$arg" && pwd) ;;
    esac
done

# The project's release key (ADR 0042), as lpctl has it compiled in.
release_key=RWRG8kOII0tLS+Ll66WZ15knTjMWMnxqIxyRfwJRiMB64wBRsGxJy2BJ

# Checks the tarball this directory was unpacked from, when it and the
# release's SHA256SUMS are still beside it.
check_download() {
    package=$(basename "$here").tar.gz
    signed=
    cd "$here/.."
    [ -f SHA256SUMS ] && [ -f "$package" ] || return 0
    if [ ! -f SHA256SUMS.minisig ]; then
        echo "note: no SHA256SUMS.minisig beside SHA256SUMS, so its signature is not checked"
    elif command -v minisign >/dev/null 2>&1; then
        minisign -V -q -P "$release_key" -m SHA256SUMS || refuse "SHA256SUMS is not signed by the project"
        signed=yes
    elif command -v rsign >/dev/null 2>&1; then
        rsign verify -q -P "$release_key" -x SHA256SUMS.minisig SHA256SUMS \
            || refuse "SHA256SUMS is not signed by the project"
        signed=yes
    else
        echo "note: neither minisign nor rsign is on your PATH, so the signature of SHA256SUMS is not checked"
    fi
    expected=$(awk -v f="$package" '$2 == f || $2 == "*" f { print $1 }' SHA256SUMS)
    [ -n "$expected" ] || refuse "SHA256SUMS does not list $package; it may be another release's"
    if command -v sha256sum >/dev/null 2>&1; then
        actual=$(sha256sum "$package")
    else
        actual=$(shasum -a 256 "$package")
    fi
    [ "${actual%% *}" = "$expected" ] || refuse "$package does not match SHA256SUMS"
    echo "checked $package against SHA256SUMS${signed:+, which the project signed}"
}
refuse() {
    echo "install.sh: $1; nothing was installed" >&2
    exit 1
}
(check_download)

bin_dir=${LIGATURE_BIN_DIR:-$HOME/.local/bin}
app_dir=${LIGATURE_APP_DIR:-$HOME/Applications}
case $(uname -s) in
Darwin) required="lpctl" ;;
*) required="ligatured lpctl" ;;
esac
for b in $required; do
    [ -x "$source_dir/$b" ] || { echo "install.sh: $source_dir/$b not found" >&2; exit 1; }
done

# The unit files: beside this script in a tarball, under the crate in a checkout.
unit_dir=$here
[ -e "$here/ligatured.service" ] || [ -e "$here/org.ligatureprotocol.ligatured.plist" ] \
    || unit_dir=$here/../impl/crates/ligatured

mkdir -p "$bin_dir"
case $(uname -s) in
Darwin)
    # The daemon lives in the bundle; a bare copy left by an earlier install
    # would show no notifications if run, so it goes.
    rm -f "$bin_dir/ligatured"
    install -m 755 "$source_dir/lpctl" "$bin_dir/"
    installed="lpctl"
    ;;
*)
    install -m 755 "$source_dir/ligatured" "$source_dir/lpctl" "$bin_dir/"
    installed="ligatured and lpctl"
    ;;
esac
if [ -x "$source_dir/lpview" ]; then
    install -m 755 "$source_dir/lpview" "$bin_dir/"
    installed="$installed and lpview"
fi
echo "installed $installed in $bin_dir"
case ":$PATH:" in
    *":$bin_dir:"*) ;;
    *) echo "note: $bin_dir is not on your PATH" ;;
esac

case $(uname -s) in
Linux)
    unit=$unit_dir/ligatured.service
    [ -e "$unit" ] || unit=$unit_dir/systemd/ligatured.service
    mkdir -p "$HOME/.config/systemd/user"
    install -m 644 "$unit" "$HOME/.config/systemd/user/ligatured.service"
    systemctl --user daemon-reload
    if [ "$start" = yes ]; then
        if systemctl --user is-active --quiet ligatured; then
            systemctl --user restart ligatured
            echo "restarted the ligatured user service"
        else
            systemctl --user enable --now ligatured
            echo "enabled and started the ligatured user service"
        fi
    else
        systemctl --user enable ligatured
        echo "enabled the ligatured user service; start it with: systemctl --user start ligatured"
    fi
    echo "logs: journalctl --user -u ligatured -f"
    ;;
Darwin)
    plist=$unit_dir/org.ligatureprotocol.ligatured.plist
    [ -e "$plist" ] || plist=$unit_dir/launchd/org.ligatureprotocol.ligatured.plist
    domain=gui/$(id -u)
    job=$domain/org.ligatureprotocol.ligatured
    if launchctl print "$job" >/dev/null 2>&1; then
        launchctl bootout "$job" || true
        # bootout returns before launchd has removed the job; bootstrapping
        # the same label while it is still going fails with error 5 (LP-159).
        waited=0
        while launchctl print "$job" >/dev/null 2>&1 && [ "$waited" -lt 50 ]; do
            sleep 0.2
            waited=$((waited + 1))
        done
    fi
    # The bundle: shipped in a release tarball, built from the binary in a
    # checkout.
    if [ -d "$source_dir/Ligature.app" ]; then
        app_source=$source_dir/Ligature.app
    else
        [ -x "$source_dir/ligatured" ] || { echo "install.sh: $source_dir/ligatured not found" >&2; exit 1; }
        stage=$(mktemp -d)
        trap 'rm -rf "$stage"' EXIT
        "$here/macos-bundle.sh" "$source_dir" "$stage" >/dev/null
        app_source=$stage/Ligature.app
    fi
    mkdir -p "$app_dir"
    rm -rf "$app_dir/Ligature.app"
    cp -R "$app_source" "$app_dir/Ligature.app"
    echo "installed Ligature.app in $app_dir"
    # A downloaded file carries the quarantine attribute, which Gatekeeper
    # would act on; the bundle and the binaries are signed ad hoc.
    xattr -dr com.apple.quarantine "$app_dir/Ligature.app" 2>/dev/null || true
    xattr -d com.apple.quarantine "$bin_dir/lpctl" "$bin_dir/lpview" 2>/dev/null || true
    mkdir -p "$HOME/Library/Logs/ligature" "$HOME/Library/LaunchAgents"
    target=$HOME/Library/LaunchAgents/org.ligatureprotocol.ligatured.plist
    sed -e "s|HOME/Applications|$app_dir|g" -e "s|HOME|$HOME|g" "$plist" > "$target"
    if [ "$start" = yes ]; then
        tries=0
        until launchctl bootstrap "$domain" "$target" 2>/dev/null; do
            tries=$((tries + 1))
            if [ "$tries" -ge 5 ]; then
                echo "install.sh: the ligatured launchd agent did not load, so the daemon is not running." >&2
                echo "install.sh: load it with: launchctl bootstrap $domain $target" >&2
                exit 1
            fi
            sleep 1
        done
        echo "loaded the ligatured launchd agent"
    else
        echo "agent written to $target; load it with: launchctl bootstrap $domain $target"
    fi
    echo "logs: tail -f ~/Library/Logs/ligature/ligatured.log"
    echo "the first notification from another device asks to allow Ligature's notifications"
    ;;
*)
    echo "install.sh: no service for $(uname -s); the binaries are installed" >&2
    ;;
esac
echo "status: lpctl status"
