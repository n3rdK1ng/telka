#[cfg(not(target_os = "android"))]
fn main() -> std::process::ExitCode {
    telka::main()
}

/// Android loads the library in `android/` instead.
#[cfg(target_os = "android")]
fn main() {}
