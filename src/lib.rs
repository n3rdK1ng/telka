#[cfg(any(target_os = "android", test))]
mod catalog;
mod config;
#[cfg(not(target_os = "android"))]
mod handoff;
mod input;
#[cfg(not(target_os = "android"))]
mod launch;
mod library;
mod nav;
#[cfg(any(target_os = "android", test))]
mod remote;
mod ui;

#[cfg(target_os = "android")]
mod android;
#[cfg(not(target_os = "android"))]
mod desktop;
#[cfg(not(target_os = "android"))]
pub use desktop::main;
