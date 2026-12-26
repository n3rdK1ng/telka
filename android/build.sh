#!/bin/sh
# Builds target/android/apk/hearth.apk for 32-bit and 64-bit ARM, or for one of them:
#   android/build.sh armv7-linux-androideabi
set -eu
cd "$(dirname "$0")"

export ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
export ANDROID_NDK_ROOT="${ANDROID_NDK_ROOT:-$ANDROID_HOME/ndk/27.1.12297006}"
export ANDROID_NDK="$ANDROID_NDK_ROOT"

# There is no prebuilt Skia for 32-bit ARM, and the 64-bit one needs a newer NDK than r27.
export FORCE_SKIA_BUILD=1
if ! command -v ninja >/dev/null; then
    SKIA_NINJA_COMMAND="$(ls "$ANDROID_HOME"/cmake/*/bin/ninja | tail -n 1)"
    export SKIA_NINJA_COMMAND
fi
# Python from python.org knows no certificate authorities, and downloads Skia's dependencies.
if [ -z "${SSL_CERT_FILE:-}" ] && [ -f /etc/ssl/cert.pem ]; then
    export SSL_CERT_FILE=/etc/ssl/cert.pem
fi

if [ ! -f hearth.keystore ]; then
    keytool -genkeypair -keystore hearth.keystore -storepass android -alias hearth \
        -keyalg RSA -keysize 2048 -validity 10000 -dname CN=hearth
fi

./java.sh "$PWD/../target/android/apk/classes"
exec cargo apk2 build --lib --profile android ${1:+--target "$1"}
