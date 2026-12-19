#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use native_bridge::host;
    use native_contracts::{Action, runtime::request};
    match std::env::args().nth(1).as_deref() {
        Some("--once") => host::serve(true),
        Some("--probe") => {
            let reply = host::call(&request("native.hub", Action::Catalog {})?)?;
            if reply.status != native_contracts::Status::Ok
                || !reply.result.is_some_and(|r| r.is_array())
            {
                return Err("invalid catalog".into());
            }
            Ok(())
        }
        None | Some("--serve") => host::serve(false),
        _ => Err("expected --serve, --once or --probe".into()),
    }
}
#[cfg(not(windows))]
fn main() {
    eprintln!("native-host requires Windows");
}
