#!/bin/sh
# Installs ligatured, lpctl and lpview for the current user and runs the daemon as a
# service: a systemd user unit on Linux, a launchd agent on macOS (LP-85).
#
#   ./install.sh [SOURCE_DIR] [--no-start] [--verified]
#
# SOURCE_DIR holds the binaries; it defaults to this script's directory,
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
# --verified says that you checked the release this script came in before you
# unpacked it, as the install guide shows. The script checks nothing itself and
# cannot: a changed tarball would bring its own install.sh. Without the option
# it stops with a reminder when it would install a release's own directory. The
# reminder is left out when the program that started the script is called lpctl,
# whichever program that is, since `lpctl upgrade` checks the tarball before it
# unpacks it and up to 0.2.0-alpha runs this script without the option (#11).
set -eu

here=$(cd "$(dirname "$0")" && pwd -P)
source_dir=$here
start=yes
verified=
for arg in "$@"; do
    case $arg in
        --no-start) start=no ;;
        --verified) verified=yes ;;
        --help|-h) sed -n '2,33p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) source_dir=$(cd "$arg" && pwd -P) ;;
    esac
done

bin_dir=${LIGATURE_BIN_DIR:-$HOME/.local/bin}
app_dir=${LIGATURE_APP_DIR:-$HOME/Applications}
case $(uname -s) in
Darwin) required="lpctl" ;;
*) required="ligatured lpctl" ;;
esac
for b in $required; do
    [ -x "$source_dir/$b" ] || { echo "install.sh: $source_dir/$b not found" >&2; exit 1; }
done

parent=$(ps -o comm= -p "$PPID" 2>/dev/null || cat "/proc/$PPID/comm" 2>/dev/null || true)
if [ "$source_dir" = "$here" ] && [ -z "$verified" ] && [ "${parent##*/}" != lpctl ]; then
    cat >&2 <<EOT
install.sh: nothing was installed, since --verified was not given.
Check the tarball against the project's release key before you unpack it, as in
  https://ligatureprotocol.org/guide/install.html#verifying-a-download
then unpack it and run: ./install.sh --verified
EOT
    exit 1
fi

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
