use native_contracts::{Action, Request, encode_frame, read_frame, runtime::*};
use std::fs;
#[test]
fn discovery_custom_directory_disable_and_uninstall() {
    let root = std::env::temp_dir().join(format!(
        "native-{}",
        request("native.hub", Action::Hello {}).unwrap().request_id
    ));
    let catalog = Catalog::new(root.clone()).unwrap();
    let mut changes = Subscription::new(&catalog);
    let dir = root.join("native/components");
    fs::create_dir_all(&dir).unwrap();
    let exe = root.join("Мои программы/Pack.exe");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::write(&exe, []).unwrap();
    let marker = dir.join("native.pack.path");
    for wrong in ["../Pack.exe", "other.exe", ""] {
        fs::write(&marker, wrong).unwrap();
        assert!(catalog.find("native.pack").is_none());
    }
    fs::write(&marker, exe.to_str().unwrap()).unwrap();
    assert_eq!(changes.poll(&catalog).unwrap().len(), 1);
    assert!(changes.poll(&catalog).is_none());
    assert_eq!(
        catalog
            .resolve("native.pack", Some("pack.archive.open"))
            .unwrap(),
        exe
    );
    assert!(
        catalog
            .resolve("native.pack", Some("clip.history.open"))
            .is_err()
    );
    assert!(catalog.set_enabled("native.unknown", false).is_err());
    catalog.set_enabled("native.pack", false).unwrap();
    assert!(!changes.poll(&catalog).unwrap()[0].enabled);
    assert!(catalog.resolve("native.pack", None).is_err());
    catalog.set_enabled("native.pack", true).unwrap();
    fs::remove_file(exe).unwrap();
    assert!(changes.poll(&catalog).unwrap().is_empty());
    fs::remove_dir_all(root).unwrap();
}
#[test]
fn new_actions_round_trip() {
    for action in [
        Action::Catalog {},
        Action::CaptureSettings {},
        Action::ClipOpen {},
        Action::HubOpen {},
        Action::RunOpen {},
        Action::CtrlOpen {},
        Action::ShiftOpen {},
    ] {
        let msg = request("native.hub", action).unwrap();
        assert_eq!(
            read_frame(&mut encode_frame(&msg).unwrap().as_slice()).unwrap(),
            msg
        );
    }
    for c in COMPONENTS {
        let msg = activate("native.hub", c.id).unwrap();
        assert!(Request::decode(&native_contracts::encode_payload(&msg).unwrap()).is_ok());
    }
    assert!(
        request(
            "native.path",
            Action::TransferCancel {
                operation_id: "bad".into()
            }
        )
        .is_err()
    );
}
