#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{ffi::OsStr, io};

fn main() {
    if std::env::args_os().nth(1).as_deref() == Some(OsStr::new("--native-register-preview")) {
        std::process::exit(i32::from(register_preview().is_err()));
    }
    rf_app::main();
}

fn register_preview() -> io::Result<()> {
    use native_contracts::runtime::{Catalog, register_self};
    let current = std::env::current_exe()?;
    if let Some(installed) = Catalog::current()?.find("native.path") {
        if installed.executable == current { return Ok(()); }
        let marker = std::fs::read_to_string(installed.executable.with_file_name("installed.path"));
        if marker.as_deref().map(str::trim).unwrap_or("") != "native.Path.Preview" {
            return Ok(());
        }
    }
    register_self("native.path")
}
