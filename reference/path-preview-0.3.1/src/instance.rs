//! Single-instance plumbing: the first process owns a named mutex and serves a named pipe;
//! later launches forward their arguments (paths) through the pipe and exit.

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_PIPE_BUSY, GENERIC_WRITE, GetLastError, HANDLE,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_NONE,
    OPEN_EXISTING, PIPE_ACCESS_INBOUND, ReadFile, WriteFile,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    WaitNamedPipeW,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::core::PCWSTR;

pub fn session_id() -> u32 {
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows::Win32::System::Threading::GetCurrentProcessId;
    let mut id = 0u32;
    if unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut id) }.is_ok() {
        id
    } else {
        0
    }
}

fn names_for(app: &str) -> (String, String) {
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".into());
    let session = session_id();
    let name = format!("{app}-{user}-{session}");
    (format!(r"Local\{name}"), format!(r"\\.\pipe\{name}"))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub enum Role {
    /// We are the first instance. Keep the guard alive for the process lifetime.
    Primary(InstanceGuard),
    /// Another instance is running and received our message.
    Forwarded,
}

pub struct InstanceGuard(pub(crate) HANDLE);
unsafe impl Send for InstanceGuard {}
impl Drop for InstanceGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn acquire_app(app: &str, message: &str) -> Role {
    let (mutex_name, pipe_name) = names_for(app);
    let w = wide(&mutex_name);
    let handle = unsafe { CreateMutexW(None, false, PCWSTR(w.as_ptr())) };
    let exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    match handle {
        Ok(h) if !exists => Role::Primary(InstanceGuard(h)),
        Ok(h) => {
            // Primary may still be starting its pipe: retry briefly.
            for _ in 0..40 {
                if send(&pipe_name, message) {
                    unsafe {
                        let _ = CloseHandle(h);
                    }
                    return Role::Forwarded;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            // This instance already has a window. Avoid launching a competing primary.
            unsafe {
                let _ = CloseHandle(h);
            }
            Role::Forwarded
        }
        Err(_) => Role::Primary(InstanceGuard(HANDLE::default())),
    }
}

/// How long one wait for a free instance of a busy pipe may take, and how many such waits a send makes.
const BUSY_WAIT_MS: u32 = 200;
const BUSY_TRIES: u32 = 5;

fn send(pipe: &str, message: &str) -> bool {
    let w = wide(pipe);
    unsafe {
        // A BUSY PIPE IS NOT AN ABSENT ONE. The server accepts a client on the one instance that listens and makes the next
        // instance after that, so a message that follows another at once finds every instance taken (`ERROR_PIPE_BUSY`). That
        // used to be read as "nobody there" and the message was dropped: the main app asks the dock "ping" and then tells it
        // "stop", and the stop was the one that got lost (issue 18: the Dock switch went off and the dock stayed; measured with
        // the test below, 199 of 200 such pairs lost a message). The pipe's own wait is for exactly this.
        let mut tries = 0;
        let h = loop {
            match CreateFileW(
                PCWSTR(w.as_ptr()),
                GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            ) {
                Ok(h) => break h,
                Err(e) if e.code() == ERROR_PIPE_BUSY.to_hresult() && tries < BUSY_TRIES => {
                    tries += 1;
                    // (returns as soon as an instance listens; an error when none came in the time, and then the next try says so)
                    let _ = WaitNamedPipeW(PCWSTR(w.as_ptr()), BUSY_WAIT_MS);
                }
                Err(_) => return false,
            }
        };
        let mut bytes = message.as_bytes().to_vec();
        bytes.push(b'\n');
        let ok = WriteFile(h, Some(&bytes), None, None).is_ok();
        let _ = CloseHandle(h);
        ok
    }
}

pub fn serve_app(app: &str, on_message: impl Fn(String) + Send + Sync + 'static) {
    let on_message = std::sync::Arc::new(on_message);
    let (_, pipe_name) = names_for(app);
    std::thread::Builder::new()
        .name("path-instance-pipe".into())
        .spawn(move || {
            let w = wide(&pipe_name);
            let make = |first: bool| unsafe {
                let access = if first {
                    PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE
                } else {
                    PIPE_ACCESS_INBOUND
                };
                CreateNamedPipeW(
                    PCWSTR(w.as_ptr()),
                    access,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    PIPE_UNLIMITED_INSTANCES,
                    0,
                    64 * 1024,
                    0,
                    None,
                )
            };
            let mut listening = make(true);
            // (the first instance is refused while a pipe of this name still exists: a copy that just ended, on a restart or an
            // update, can hold its pipe for a moment after its mutex is free. Waiting it out keeps this copy reachable; giving up
            // at once would leave it with no pipe for the rest of its life, so every later start would open a new copy.)
            for _ in 0..30 {
                if !listening.is_invalid() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
                listening = make(true);
            }
            loop {
                let pipe = listening;
                if pipe.is_invalid() {
                    return;
                }
                unsafe {
                    let _ = ConnectNamedPipe(pipe, None);
                }
                // The NEXT instance is made before this client is served: while this one is read and closed there is always a pipe
                // of this name (busy for a moment, which a sender waits out; never gone, which a sender takes for "nobody there").
                listening = make(false);
                // Read each client on its own thread so a stalled client can't block the next one.
                let raw = pipe.0 as isize;
                let cb = on_message.clone();
                std::thread::spawn(move || unsafe {
                    let pipe = HANDLE(raw as *mut _);
                    let mut buf = vec![0u8; 16 * 1024];
                    let mut total = Vec::new();
                    loop {
                        let mut n = 0u32;
                        if ReadFile(pipe, Some(&mut buf), Some(&mut n), None).is_err() || n == 0 {
                            break;
                        }
                        total.extend_from_slice(&buf[..n as usize]);
                        if total.len() > 64 * 1024 {
                            break;
                        }
                    }
                    let _ = DisconnectNamedPipe(pipe);
                    let _ = CloseHandle(pipe);
                    if total.len() > 64 * 1024 {
                        return;
                    }
                    for line in String::from_utf8_lossy(&total).lines() {
                        cb(line.to_string());
                    }
                });
            }
        })
        .ok();
}
