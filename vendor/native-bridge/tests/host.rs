use native_contracts::{
    Action, Status,
    runtime::{Catalog, request},
};
#[test]
fn handler_correlates_responses_and_rejects_unsupported_actions() {
    let root = std::env::temp_dir().join(format!("native-host-test-{}", std::process::id()));
    let catalog = Catalog::new(root).unwrap();
    for (action, status) in [
        (Action::Hello {}, Status::Ok),
        (Action::Catalog {}, Status::Ok),
        (Action::ClipOpen {}, Status::Unavailable),
        (Action::ShiftOpen {}, Status::Unsupported),
    ] {
        let req = request("native.hub", action).unwrap();
        let reply = native_bridge::host::handle(&catalog, &req);
        assert_eq!(reply.status, status);
        assert_eq!(reply.request_id, req.request_id);
    }
}
#[cfg(windows)]
#[test]
fn real_host_catalog() {
    let exe = env!("CARGO_BIN_EXE_native-host");
    let mut child = std::process::Command::new(exe)
        .arg("--once")
        .spawn()
        .unwrap();
    let mut success = false;
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        if std::process::Command::new(exe)
            .arg("--probe")
            .status()
            .unwrap()
            .success()
        {
            success = true;
            break;
        }
        if child.try_wait().unwrap().is_some() {
            break;
        }
    }
    if !success {
        let _ = child.kill();
    }
    assert!(child.wait().unwrap().success() && success);
}

#[test]
fn transfer_respects_the_link_and_never_uses_an_unregistered_handler() {
    let dir =
        std::env::temp_dir().join(request("native.path", Action::Hello {}).unwrap().request_id);
    let catalog = Catalog::new(dir.clone()).unwrap();
    let req = request(
        "native.path",
        Action::TransferStatus {
            operation_id: "11111111-2222-3333-4444-555555555555".into(),
        },
    )
    .unwrap();
    assert_eq!(
        native_bridge::host::handle(&catalog, &req).status,
        Status::Unavailable
    );
    catalog.set_enabled("native.path", false).unwrap();
    assert_eq!(
        native_bridge::host::handle(&catalog, &req).status,
        Status::Denied
    );
    std::fs::remove_dir_all(dir).unwrap();
}
