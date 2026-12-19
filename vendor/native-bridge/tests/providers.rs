use native_contracts::{
    Action, Status,
    manifest::Intent,
    runtime::{Catalog, request},
};
#[test]
fn providers_obey_both_sides_and_disappear_after_removal() {
    let dir =
        std::env::temp_dir().join(request("native.hub", Action::Hello {}).unwrap().request_id);
    let slot = dir.join("Programs/native/apps/reader");
    std::fs::create_dir_all(&slot).unwrap();
    let catalog = Catalog::new(dir.clone()).unwrap();
    let ask = || {
        native_bridge::host::handle(
            &catalog,
            &request(
                "native.path",
                Action::Providers {
                    intent: Intent::Preview,
                },
            )
            .unwrap(),
        )
    };
    std::fs::write(slot.join("reader.exe"), []).unwrap();
    let decl = slot.join("native.json");
    std::fs::write(&decl,r#"{"schema":1,"id":"native.reader","version":"0.1.0","group":"files","name":"Reader","help":"Reader","intents":["file.preview"]}"#).unwrap();
    assert_eq!(ask().result.unwrap()[0]["id"], "native.reader");
    catalog.set_enabled("native.reader", false).unwrap();
    assert_eq!(ask().result.unwrap(), serde_json::json!([]));
    catalog.set_enabled("native.reader", true).unwrap();
    catalog.set_enabled("native.path", false).unwrap();
    assert_eq!(ask().status, Status::Denied);
    catalog.set_enabled("native.path", true).unwrap();
    std::fs::remove_file(decl).unwrap();
    assert_eq!(ask().result.unwrap(), serde_json::json!([]));
    std::fs::remove_dir_all(dir).unwrap();
}
