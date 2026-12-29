#!/bin/sh
# Prints the project version: `version` under `[workspace.package]` in
# impl/Cargo.toml, the one version every crate and the Android app carry (LP-85).
# Fails unless it is X.Y.Z or X.Y.Z-pre, since it goes into file names and tags.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
version=$(sed -n '/^\[workspace\.package\]/,/^\[/{s/^version = "\(.*\)"$/\1/p;}' "$root/impl/Cargo.toml")
case $version in
*[!0-9A-Za-z.-]*) ;;
*)
    if printf '%s\n' "$version" | grep -Eqx '[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?'; then
        printf '%s\n' "$version"
        exit 0
    fi
    ;;
esac
echo "version.sh: \"$version\" in impl/Cargo.toml is not X.Y.Z or X.Y.Z-pre" >&2
exit 1
