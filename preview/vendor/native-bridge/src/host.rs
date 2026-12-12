//! Typed request broker. Each client owns one session-local connection per request.
use native_contracts::{Action, Request, Response, Status, runtime::Catalog};
use serde_json::{Value, json};
use std::io;

pub fn handle(catalog: &Catalog, req: &Request) -> Response<Value> {
    let (status, result) = match &req.action {
        Action::Hello {} => (
            Status::Ok,
            Some(
                json!({"protocol":native_contracts::PROTOCOL,"service":"native.host","features":["bridge.providers","bridge.open_with"]}),
            ),
        ),
        _ if !catalog.enabled(req.sender.as_str()) => (Status::Denied, None),
        Action::Catalog {} => (Status::Ok, Some(json!(catalog.list()))),
        Action::Providers { intent } => (Status::Ok, Some(json!(catalog.providers(*intent)))),
        Action::TransferSubmit { .. }
        | Action::TransferStatus { .. }
        | Action::TransferCancel { .. } => match native_contracts::flow::call(catalog, req) {
            Ok(reply) => (reply.status, reply.result.map(|p| json!(p))),
            Err(e) => (
                match e.kind() {
                    io::ErrorKind::PermissionDenied => Status::Denied,
                    io::ErrorKind::TimedOut => Status::TimedOut,
                    io::ErrorKind::Unsupported => Status::Unsupported,
                    io::ErrorKind::InvalidInput => Status::InvalidArguments,
                    _ => Status::Unavailable,
                },
                None,
            ),
        },
        _ => match catalog.dispatch(req) {
            Ok(process) => (Status::Accepted, Some(json!({"pid":process.id()}))),
            Err(e) => (
                match e.kind() {
                    io::ErrorKind::PermissionDenied => Status::Denied,
                    io::ErrorKind::NotFound => Status::Unavailable,
                    io::ErrorKind::InvalidInput => Status::InvalidArguments,
                    io::ErrorKind::TimedOut => Status::TimedOut,
                    io::ErrorKind::Unsupported => Status::Unsupported,
                    _ => Status::Unavailable,
                },
                None,
            ),
        },
    };
    Response {
        request_id: req.request_id.clone(),
        status,
        result,
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::{
        instance::{SingleInstance, current_session_id},
        ipc::{PipeListener, connect_pipe, read_frame, write_frame},
    };
    use std::{
        fs::File,
        io::{Read, Write},
        os::windows::io::AsRawHandle,
        thread,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;
    type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
    fn read_bounded(stream: &mut File, timeout: Duration) -> Result<Vec<u8>> {
        let deadline = Instant::now() + timeout;
        let mut bytes = Vec::new();
        let mut need = 4;
        loop {
            if Instant::now() >= deadline {
                return Err(io::Error::from(io::ErrorKind::TimedOut).into());
            }
            let mut count = 0;
            // Peek before reading so an idle client cannot monopolise the host.
            if unsafe {
                PeekNamedPipe(
                    stream.as_raw_handle(),
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    &mut count,
                    std::ptr::null_mut(),
                )
            } == 0
            {
                return Err(io::Error::last_os_error().into());
            }
            if count == 0 {
                thread::sleep(Duration::from_millis(5));
                continue;
            }
            let old = bytes.len();
            let size = (count as usize).min(need - old);
            bytes.resize(old + size, 0);
            stream.read_exact(&mut bytes[old..])?;
            if bytes.len() == 4 && need == 4 {
                let n = u32::from_le_bytes(bytes[..4].try_into()?) as usize;
                if !(1..=crate::ipc::MAX_FRAME).contains(&n) {
                    return Err("invalid size".into());
                }
                need += n;
            }
            if bytes.len() == need {
                return Ok(read_frame(&mut bytes.as_slice())?);
            }
        }
    }
    fn exchange(mut pipe: File, req: &Request, timeout: Duration) -> Result<Response<Value>> {
        // A direct File::flush on a named pipe can wait indefinitely for the peer.
        let frame = native_contracts::encode_frame(req)?;
        pipe.write_all(&frame)?;
        let body = read_bounded(&mut pipe, timeout)?;
        Ok(Response::decode(&body, req)?)
    }
    pub fn call(req: &Request) -> Result<Response<Value>> {
        let pipe = connect_pipe("host", current_session_id()?, Duration::from_millis(400))?;
        exchange(pipe, req, Duration::from_secs(8))
    }
    /// Fall back only if no host was listening. Never replay a possibly sent command.
    pub fn dispatch(catalog: &Catalog, req: &Request) -> Result<Response<Value>> {
        dispatch_at("host", catalog, req, Duration::from_secs(8))
    }
    fn dispatch_at(
        endpoint: &str,
        catalog: &Catalog,
        req: &Request,
        timeout: Duration,
    ) -> Result<Response<Value>> {
        match connect_pipe(endpoint, current_session_id()?, Duration::from_millis(400)) {
            Ok(pipe) => exchange(pipe, req, timeout),
            Err(crate::ipc::IpcError::Io(e)) if e.kind() == io::ErrorKind::NotFound => {
                Ok(handle(catalog, req))
            }
            Err(e) => Err(e.into()),
        }
    }
    #[cfg(test)]
    #[test]
    fn offline_fallback_but_no_retry_after_send() {
        let name = format!("test-dispatch-{}", std::process::id());
        let c = Catalog::new(std::env::temp_dir()).unwrap();
        let req = native_contracts::runtime::request("native.run", Action::Hello {}).unwrap();
        let timeout = Duration::from_millis(150);
        assert_eq!(
            dispatch_at(&name, &c, &req, timeout).unwrap().status,
            Status::Ok
        );
        let mut listener = PipeListener::bind(&name, current_session_id().unwrap()).unwrap();
        let (stop, wait) = std::sync::mpsc::channel::<()>();
        let peer = thread::spawn(move || {
            let mut pipe = listener.accept().unwrap();
            let body = read_frame(&mut pipe).unwrap();
            let _ = wait.recv_timeout(Duration::from_secs(5));
            Request::decode(&body).unwrap().request_id
        });
        let err = dispatch_at(&name, &c, &req, timeout).unwrap_err();
        let _ = stop.send(());
        assert_eq!(peer.join().unwrap(), req.request_id);
        assert_eq!(
            err.downcast_ref::<io::Error>().unwrap().kind(),
            io::ErrorKind::TimedOut
        );
    }
    fn serve_one(catalog: &Catalog, mut pipe: File) -> Result<()> {
        let req = Request::decode(&read_bounded(&mut pipe, Duration::from_secs(3))?)?;
        let response = handle(catalog, &req);
        write_frame(&mut pipe, &response.encode_payload()?)?;
        Ok(())
    }
    pub fn serve(once: bool) -> Result<()> {
        let _guard = SingleInstance::acquire("host")?;
        let mut listener = PipeListener::bind("host", current_session_id()?)?;
        let catalog = Catalog::current()?;
        if once {
            return serve_one(&catalog, listener.accept()?);
        }
        let (tx, rx) = std::sync::mpsc::sync_channel::<File>(16);
        let clients = std::sync::Arc::new(std::sync::Mutex::new(rx));
        for _ in 0..4 {
            let clients = clients.clone();
            let catalog = catalog.clone();
            thread::spawn(move || {
                loop {
                    let conn = clients.lock().unwrap().recv();
                    let Ok(pipe) = conn else { break };
                    let _ = serve_one(&catalog, pipe);
                }
            });
        }
        loop {
            let _ = tx.try_send(listener.accept()?);
        }
    }
}
#[cfg(windows)]
pub use windows::{call, dispatch, serve};
