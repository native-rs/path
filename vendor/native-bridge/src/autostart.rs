//! Per-user Windows autostart registration (`HKCU\...\Run`).

use thiserror::Error;

#[derive(Debug, Error)]
pub enum AutostartError {
    #[error("invalid autostart entry name")]
    InvalidName,
    #[error("executable path must be absolute and free of quotes and control characters")]
    InvalidPath,
    #[error("registry operation failed with win32 code {0}")]
    Registry(u32),
}

/// Validates a `native.` autostart registry value name (e.g. `native.clip`).
pub fn validate_entry_name(name: &str) -> Result<(), AutostartError> {
    if name.is_empty()
        || name.strip_prefix("native.").unwrap_or(name).len() > 48
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_')
    {
        return Err(AutostartError::InvalidName);
    }
    Ok(())
}

/// Builds the quoted `Run` command line for an absolute executable path.
pub fn run_command(exe_path: &str) -> Result<String, AutostartError> {
    let bytes = exe_path.as_bytes();
    let drive = bytes.len() > 3 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == b":\\";
    let unc = exe_path.starts_with("\\\\");
    if !(drive || unc) || exe_path.chars().any(|c| c == '"' || c.is_control()) {
        return Err(AutostartError::InvalidPath);
    }
    Ok(format!("\"{exe_path}\""))
}

#[cfg(windows)]
mod win {
    use super::{AutostartError, run_command, validate_entry_name};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW,
    };

    const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run\0";

    /// Enables or disables per-user login autostart for a `native.` utility.
    pub fn set_autostart(name: &str, exe_path: &str, enabled: bool) -> Result<(), AutostartError> {
        validate_entry_name(name)?;
        let command = if enabled {
            run_command(exe_path)?
        } else {
            String::new()
        };
        let subkey: Vec<u16> = RUN_SUBKEY.encode_utf16().collect();
        let mut hkey: HKEY = std::ptr::null_mut();
        // A fresh profile may have no `Run` key yet: create it when enabling,
        // and treat its absence as already disabled.
        let status = unsafe {
            if enabled {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    subkey.as_ptr(),
                    0,
                    std::ptr::null(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE,
                    std::ptr::null(),
                    &mut hkey,
                    std::ptr::null_mut(),
                )
            } else {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    subkey.as_ptr(),
                    0,
                    KEY_SET_VALUE,
                    &mut hkey,
                )
            }
        };
        if status == 2 && !enabled {
            return Ok(());
        }
        if status != 0 {
            return Err(AutostartError::Registry(status));
        }

        let wide_name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let result = if enabled {
            let wide_val: Vec<u16> = command.encode_utf16().chain(std::iter::once(0)).collect();
            let status = unsafe {
                RegSetValueExW(
                    hkey,
                    wide_name.as_ptr(),
                    0,
                    REG_SZ,
                    wide_val.as_ptr().cast::<u8>(),
                    (wide_val.len() * std::mem::size_of::<u16>()) as u32,
                )
            };
            if status == 0 {
                Ok(())
            } else {
                Err(AutostartError::Registry(status))
            }
        } else {
            let status = unsafe { RegDeleteValueW(hkey, wide_name.as_ptr()) };
            // ERROR_FILE_NOT_FOUND (2) is fine when disabling an entry that isn't present.
            if status == 0 || status == 2 {
                Ok(())
            } else {
                Err(AutostartError::Registry(status))
            }
        };

        unsafe { RegCloseKey(hkey) };
        result
    }

    /// Checks whether a per-user autostart entry currently exists.
    pub fn is_autostart_enabled(name: &str) -> bool {
        if validate_entry_name(name).is_err() {
            return false;
        }
        let subkey: Vec<u16> = RUN_SUBKEY.encode_utf16().collect();
        let mut hkey: HKEY = std::ptr::null_mut();
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) } != 0
        {
            return false;
        }
        let wide_name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let status = unsafe {
            RegQueryValueExW(
                hkey,
                wide_name.as_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        unsafe { RegCloseKey(hkey) };
        status == 0
    }
}

#[cfg(windows)]
pub use win::{is_autostart_enabled, set_autostart};
