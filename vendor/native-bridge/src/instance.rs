//! Single-instance mutex guard and Windows session ID lookup.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum InstanceError {
    #[error("invalid application identifier")]
    InvalidAppId,
    #[error("another instance is already running")]
    AlreadyRunning,
    #[error("OS error while acquiring instance lock: {0}")]
    Os(#[from] std::io::Error),
}

/// Formats the per-session Windows mutex name for a `native.` application.
pub fn mutex_name(app_id: &str) -> Result<String, InstanceError> {
    if !app_id.starts_with(|c: char| c.is_ascii_lowercase())
        || app_id.len() > 48
        || !app_id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(InstanceError::InvalidAppId);
    }
    Ok(format!("Local\\native.{app_id}.instance"))
}

#[cfg(windows)]
mod win {
    use super::{InstanceError, mutex_name};
    use std::io;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE},
        System::{
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{CreateMutexW, GetCurrentProcessId},
        },
    };

    /// Returns the current Windows terminal-services session ID for scoping Named Pipes.
    pub fn current_session_id() -> Result<u32, InstanceError> {
        let pid = unsafe { GetCurrentProcessId() };
        let mut session_id = 0u32;
        let ok = unsafe { ProcessIdToSessionId(pid, &mut session_id) };
        if ok == 0 {
            return Err(InstanceError::Os(io::Error::last_os_error()));
        }
        Ok(session_id)
    }

    pub struct SingleInstance {
        handle: HANDLE,
    }

    impl SingleInstance {
        pub fn acquire(app_id: &str) -> Result<Self, InstanceError> {
            let name = mutex_name(app_id)?;
            let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
            let handle = unsafe { CreateMutexW(std::ptr::null(), 1, wide.as_ptr()) };
            if handle.is_null() {
                return Err(InstanceError::Os(io::Error::last_os_error()));
            }
            if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                unsafe { CloseHandle(handle) };
                return Err(InstanceError::AlreadyRunning);
            }
            Ok(Self { handle })
        }
    }

    impl Drop for SingleInstance {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.handle);
            }
        }
    }
}

#[cfg(windows)]
pub use win::{SingleInstance, current_session_id};
