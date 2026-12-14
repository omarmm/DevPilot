//! DevPilot core: domain rules, use cases and adapters for external tools.
//!
//! This crate has no GUI dependency. The Tauri shell (`app/src-tauri`) is a thin
//! IPC layer over it, and every behaviour here is testable headlessly with
//! [`process::FakeRunner`] and temporary home directories.

pub mod cancel;
pub mod config;
pub mod error;
pub mod fsutil;
pub mod paths;
pub mod process;
pub mod redact;
pub mod tasks;

pub use error::{CoreError, CoreResult, ErrorCode};
