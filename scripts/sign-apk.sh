#!/bin/sh
# Signs an APK with the project's Android key and checks whose it is (#11):
#
#   scripts/sign-apk.sh UNSIGNED SIGNED [CERTIFICATE_SHA256]
#
# The key comes in the environment: ANDROID_KEYSTORE_BASE64,
# ANDROID_KEYSTORE_PASSWORD, ANDROID_KEY_ALIAS and ANDROID_KEY_PASSWORD. The
# signed APK has to carry one certificate, the one below unless another is
# given: Android installs an update only over an app with the same one.
# ANDROID_HOME names the SDK, whose newest apksigner signs.
set -eu

unsigned=$1
signed=$2
# The certificate of every release since the first one signed with the project's
# keystore, as `apksigner verify --print-certs` prints it.
certificate=${3:-678042d42daee113c66fa79036a4cffe6943268e29c10184aa147869ee1f1bea}

umask 077
keystore=$(mktemp)
trap 'rm -f "$keystore"' EXIT
printf '%s' "$ANDROID_KEYSTORE_BASE64" | base64 -d > "$keystore"
apksigner=$(printf '%s\n' "$ANDROID_HOME"/build-tools/*/apksigner | sort -V | tail -n 1)
# Signature scheme v2 alone, as Gradle signed the earlier releases.
"$apksigner" sign --ks "$keystore" --ks-key-alias "$ANDROID_KEY_ALIAS" \
    --ks-pass env:ANDROID_KEYSTORE_PASSWORD --key-pass env:ANDROID_KEY_PASSWORD \
    --v3-signing-enabled false --v4-signing-enabled false \
    --out "$signed" "$unsigned"
chmod 644 "$signed"
printed=$("$apksigner" verify --print-certs "$signed")
printf '%s\n' "$printed"
found=$(printf '%s\n' "$printed" | sed -n 's/^.*certificate SHA-256 digest: //p')
if [ "$found" != "$certificate" ]; then
    rm -f "$signed"
    echo "sign-apk.sh: the APK's certificate is not the project's, $certificate" >&2
    exit 1
fi
