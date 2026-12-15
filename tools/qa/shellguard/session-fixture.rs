#![windows_subsystem = "windows"]
// Harmless test peers only. No shell registration, hooks, Windows Explorer paths, message injection or registry APIs.
use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
    thread,
    time::Duration,
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> *mut std::ffi::c_void;
    fn SetEvent(event: *mut std::ffi::c_void) -> i32;
    fn WaitForSingleObject(handle: *mut std::ffi::c_void, millis: u32) -> u32;
    fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
}

fn event(name: &str, access: u32, f: impl FnOnce(*mut std::ffi::c_void) -> bool) -> bool {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    unsafe {
        let handle = OpenEventW(access, 0, wide.as_ptr());
        if handle.is_null() {
            return false;
        }
        let result = f(handle);
        CloseHandle(handle);
        result
    }
}

fn mark(dir: &Path, file: &str, step: &str) -> io::Result<()> {
    let mut trace = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(file))?;
    let line = format!("{} {step}\n", std::process::id());
    trace.write_all(line.as_bytes())?;
    trace.sync_all()
}

fn main() -> std::process::ExitCode {
    std::process::ExitCode::from(run().unwrap_or(3))
}

fn run() -> io::Result<u8> {
    let dir = env::current_dir()?;
    let image = env::current_exe()?;
    if image.file_name().and_then(|n| n.to_str()) == Some("FixtureReturn.exe") {
        mark(&dir, "fallback-ready.tmp", "fallback")?;
        fs::rename(
            dir.join("fallback-ready.tmp"),
            dir.join("fallback-observed.txt"),
        )?;
        thread::sleep(Duration::from_secs(60)); // The external Job always cleans this up.
        return Ok(0);
    }
    if image.file_name().and_then(|n| n.to_str()) != Some("FixtureHost.exe") {
        return Ok(2);
    }
    let scenario = fs::read_to_string(dir.join("scenario.txt"))?;
    mark(&dir, "host-trace.txt", "start")?;
    if scenario == "timeout-then-return" {
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dir.join("withheld-once"))
        {
            Ok(_) => {
                mark(&dir, "host-trace.txt", "withheld")?;
                thread::sleep(Duration::from_secs(90)); // The tested guard should stop this at 30 s.
                return Ok(4);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    if !matches!(
        scenario.as_str(),
        "return" | "crash-loop" | "timeout-then-return"
    ) {
        return Ok(2);
    }
    let ready = env::var("RUSTYFILES_SHELL_READY_EVENT").unwrap_or_default();
    if !ready.starts_with(r"Local\rustyfiles-shell-ready-")
        || !event(&ready, 0x0002, |h| unsafe { SetEvent(h) != 0 })
        || !event(
            r"Local\rustyfiles-test-ShellReadyEvent",
            0x100000,
            |h| unsafe { WaitForSingleObject(h, 5000) == 0 },
        )
    {
        return Ok(5);
    }
    mark(&dir, "host-trace.txt", "ready-ack")?;
    let step = if scenario == "crash-loop" {
        "crash"
    } else {
        "return"
    };
    mark(&dir, "host-trace.txt", step)?;
    Ok(if step == "crash" { 77 } else { 78 })
}
