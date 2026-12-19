//! Aurora Mobile browser — Rust core.
//!
//! The Java layer (`MainActivity`) is a thin shell: it owns WebViews and forwards
//! every event here. All browser logic (tabs, history, settings, URL handling,
//! themes, incognito) lives in this crate and is fully unit-tested on the host.

pub mod app;
pub mod ffi;
pub mod json;
pub mod model;
pub mod urlutil;

#[cfg(target_os = "android")]
mod jni;
