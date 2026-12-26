fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    // Report a missing symbol now instead of crashing when Android loads the library.
    println!("cargo::rustc-link-arg-cdylib=-Wl,-z,defs");
}
