#!/bin/sh
# Compiles hearth's Java together with Media3 (ExoPlayer), and leaves the classes that are really
# used in the directory given as $1. cargo-apk2 could compile Java but not fetch libraries or remove
# unused code. It does add everything in that directory to the APK. Called by build.sh.
set -eu
classes="$1"
cd "$(dirname "$0")"
work="$PWD/../target/media3"
mkdir -p "$work"

google=https://dl.google.com/dl/android/maven2
central=https://repo1.maven.org/maven2
media3=1.11.2
jars=""

# fetch <SHA-256> <URL>: downloads a library once and adds it to $jars.
fetch() {
    file="$work/${2##*/}"
    if [ ! -f "$file" ]; then
        curl --fail --silent --show-error --location --output "$file.part" "$2"
        if ! echo "$1  $file.part" | shasum -a 256 --check --status; then
            echo "wrong checksum: $2" >&2
            exit 1
        fi
        case "$file" in
            *.aar) unzip -p "$file.part" classes.jar > "$file.jar" ;;
        esac
        mv "$file.part" "$file"
    fi
    case "$file" in
        *.aar) jars="$jars:$file.jar" ;;
        *) jars="$jars:$file" ;;
    esac
}

fetch 0a0a63a7b8a04373dcec765d9172c3b5013f3945ffe5dc98192bbadc4f9f6d8e \
    "$google/androidx/media3/media3-common/$media3/media3-common-$media3.aar"
fetch 930fca2f018f06f1d08c12599f8c97f31eddbd728edee5de06eb53a882f8fc54 \
    "$google/androidx/media3/media3-container/$media3/media3-container-$media3.aar"
fetch 520e6f814e42a7d428db187ac073b453c0fcba0f4f5f4edd1cf33fafd2cfb740 \
    "$google/androidx/media3/media3-database/$media3/media3-database-$media3.aar"
fetch 490fd23c7562a6a1183d63bf854b291ae3a77dce5a151450aa1937148c80c60b \
    "$google/androidx/media3/media3-datasource/$media3/media3-datasource-$media3.aar"
fetch c3bcd704959026e0d644b0260f9e682a2e26e7357c2cf82d990bcb323f800d49 \
    "$google/androidx/media3/media3-decoder/$media3/media3-decoder-$media3.aar"
fetch 80f9c174ffd0fbdda8aa0078cd48c756a1954ec11b289a1e6fac41f6d02c8f17 \
    "$google/androidx/media3/media3-exoplayer/$media3/media3-exoplayer-$media3.aar"
fetch 6b2d58d23a0c53425249d8b7c945600019d61a8b404c8fb8cd9ca860c5738508 \
    "$google/androidx/media3/media3-extractor/$media3/media3-extractor-$media3.aar"
fetch 60b10b5ef5769b79570172e015b8159405c92f034ba88b9391a977589c9deb4e \
    "$google/androidx/annotation/annotation-jvm/1.6.0/annotation-jvm-1.6.0.jar"
fetch 2c3e41d1b380f2044d257947a3aa82dabf3ae4b978622745254aa18b6cf89ab0 \
    "$central/com/google/guava/guava/33.3.1-android/guava-33.3.1-android.jar"
fetch 8a8f81cf9b359e3f6dfa691a1e776985c061ef2f223c9b2c80753e1b458e8064 \
    "$central/com/google/guava/failureaccess/1.0.2/failureaccess-1.0.2.jar"

android_jar="$ANDROID_HOME/platforms/android-34/android.jar"
build_tools="$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -n 1)"
jars="${jars#:}"

rm -rf "$work/own" "$work/used.jar" "$classes"
mkdir -p "$work/own" "$classes"
javac -nowarn -d "$work/own" -classpath "$android_jar:$jars" java/dev/hearth/*.java
(cd "$work/own" && jar --create --file "$work/own.jar" .)
(
    # The jars are separate arguments.
    IFS=:
    java -cp "$build_tools/lib/d8.jar" com.android.tools.r8.R8 --classfile --release \
        --pg-conf r8.pro --lib "$android_jar" --output "$work/used.jar" "$work/own.jar" $jars
)
unzip -q "$work/used.jar" '*.class' -d "$classes"
