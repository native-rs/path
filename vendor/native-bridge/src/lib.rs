//! Windows integration and local IPC for native. components.
//!
//! A resident process built on this crate needs only Win32: a message-only window for hotkeys
//! and tray events, a session-scoped Named Pipe, a single-instance lock and autostart. No GPU
//! context is created here; the UI process applies DWM chrome through [`window`].

pub mod autostart;
pub mod host;
pub mod hotkey;
pub mod instance;
pub mod integration_binding;
pub mod ipc;
pub mod message_window;
pub mod theme;
pub mod tray;
pub mod window;
pub mod work_area;
