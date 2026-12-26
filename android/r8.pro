# Readable stack traces are worth more here than the few kilobytes that short names would save.
-dontobfuscate
-keepattributes SourceFile,LineNumberTable

# Rust and Android call these by name.
-keep class dev.telka.** { *; }

# Annotations and optional modules that are not there.
-dontwarn **
