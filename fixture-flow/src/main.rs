#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
use native_flow::Queue;
use std::io::{self, Write};
const ID: &str = "native.flow";

#[cfg(windows)]
mod window;

fn main() {
    if let Err(e) = start() {
        eprintln!("{e}");
        #[cfg(windows)]
        if !std::env::args_os()
            .nth(1)
            .is_some_and(|s| s == "--native-request")
        {
            use windows_sys::{Win32::UI::WindowsAndMessaging::MessageBoxW, w};
            let msg = format!("Не удалось открыть Flow. {e}")
                .encode_utf16()
                .chain([0])
                .collect::<Vec<_>>();
            unsafe {
                MessageBoxW(std::ptr::null_mut(), msg.as_ptr(), w!("native. / Flow"), 16);
            }
        }
        std::process::exit(1)
    }
}
fn start() -> Result<(), Box<dyn std::error::Error>> {
    let arg = std::env::args_os().nth(1);
    if arg.as_deref() == Some(std::ffi::OsStr::new("--native-register")) {
        native_contracts::runtime::register_self(ID)?;
        return Ok(());
    }
    let queue = Queue::current()?;
    #[cfg(windows)]
    match arg.as_ref().and_then(|s| s.to_str()) {
        Some("--send-to") => {
            queue.offer(std::env::args_os().skip(2).map(Into::into).collect(), None)?
        }
        Some("--paste-here") => {
            let folder = std::env::args_os()
                .nth(2)
                .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
            queue.offer(window::clipboard_files()?, Some(folder.into()))?;
        }
        _ => {}
    }
    if arg.as_deref() == Some(std::ffi::OsStr::new("--native-request")) {
        let req = native_contracts::read_frame(&mut io::stdin().lock())?;
        let reply = queue.handle(&req);
        let mut bytes = reply.encode_payload()?;
        bytes.push(b'\n');
        let mut pipe = io::stdout().lock();
        let result = pipe.write_all(&bytes).and_then(|_| pipe.flush());
        drop(pipe);
        // A lost ACK must not discard an already persisted submission.
        if reply.status != native_contracts::Status::Accepted
            || !matches!(req.action, native_contracts::Action::TransferSubmit { .. })
        {
            result?;
            return Ok(());
        }
    }
    #[cfg(windows)]
    {
        window::run(queue)
    }
    #[cfg(not(windows))]
    {
        let _ = queue;
        Err("Requires Windows 11".into())
    }
}
