#!/bin/sh
# Tests SecureLink.java, which needs nothing of Android, on this computer. Needs a JDK.
set -eu
cd "$(dirname "$0")"
work="$PWD/../target/java-test"
rm -rf "$work"
mkdir -p "$work"
javac -d "$work" java/dev/telka/SecureLink.java test/dev/telka/SecureLinkTest.java
exec java -cp "$work" dev.telka.SecureLinkTest
