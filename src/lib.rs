mod brand;
// Mostly for Android, but built everywhere for the tests and the demo.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod catalog;
mod config;
#[cfg(all(debug_assertions, not(target_os = "android")))]
mod demo;
#[cfg(not(target_os = "android"))]
mod handoff;
mod input;
#[cfg(not(target_os = "android"))]
mod launch;
mod library;
mod nav;
// The demo shows it too.
#[cfg(any(debug_assertions, target_os = "android"))]
mod qr;
#[cfg(any(target_os = "android", test))]
mod remote;
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod tv_input;
mod ui;

// Only Android has a player of its own. The rest builds these for their tests.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod history;
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod player;
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod subtitles;

#[cfg(target_os = "android")]
mod android;
#[cfg(not(target_os = "android"))]
mod desktop;
#[cfg(target_os = "android")]
mod playback;
#[cfg(not(target_os = "android"))]
pub use desktop::main;
