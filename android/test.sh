#!/bin/sh
# Tests the classes that need nothing of Android on this computer. Needs a JDK.
set -eu
cd "$(dirname "$0")"
work="$PWD/../target/java-test"
rm -rf "$work"
mkdir -p "$work"
javac -d "$work" java/dev/telka/SecureLink.java java/dev/telka/LimitedInput.java test/dev/telka/*.java
java -cp "$work" dev.telka.LimitedInputTest
exec java -cp "$work" dev.telka.SecureLinkTest
