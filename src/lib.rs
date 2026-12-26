#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod all_apps;
mod brand;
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
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod tv_input;
mod ui;

#[cfg(target_os = "android")]
mod android;
#[cfg(not(target_os = "android"))]
mod desktop;
#[cfg(not(target_os = "android"))]
pub use desktop::main;
