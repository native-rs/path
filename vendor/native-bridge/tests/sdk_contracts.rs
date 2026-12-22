use native_contracts::{
    Action, AppId, PROTOCOL,
    routing::{Capability, RoutePlan, StockReason},
    runtime::{Catalog, request},
};
use std::io::ErrorKind;

#[test]
fn pinned_sdk_contracts_keep_stock_fallback_and_guard_shell_and_off_state() {
    // The independently shipped host keeps the v1.2 wire contract.
    assert_eq!((PROTOCOL.major, PROTOCOL.minor), (1, 2));
    let id = request("native.path", Action::Hello {}).unwrap().request_id;
    let dir = std::env::temp_dir().join(id);
    std::fs::create_dir(&dir).unwrap();
    let catalog = Catalog::new(dir.clone()).unwrap();
    let caller = AppId::parse("native.path").unwrap();
    assert!(matches!(
        catalog.plan_route(&caller, Capability::Run, None).unwrap(),
        RoutePlan::Stock(StockReason::NotSelected)
    ));
    assert_eq!(
        catalog.resolve("native.shell", None).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
    assert!(catalog.read_integration_enabled("native.clip").unwrap());
    catalog.set_enabled("native.clip", false).unwrap();
    let marker = dir.join("native/components/native.clip.off");
    assert!(marker.is_file());
    std::fs::remove_file(&marker).unwrap();
    std::fs::create_dir(&marker).unwrap();
    assert!(catalog.read_integration_enabled("native.clip").is_err());
    assert!(catalog.set_enabled("native.clip", true).is_err());
    assert!(marker.is_dir());
    std::fs::remove_dir_all(dir).unwrap();
}
