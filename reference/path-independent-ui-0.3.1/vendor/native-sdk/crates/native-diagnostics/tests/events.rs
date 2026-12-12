use native_diagnostics::{AppId, Code, Event, Journal, Operation};
use std::io::Read;

#[test]
fn log_has_coded_fields_and_retains_a_bounded_window() {
    let dir = tempfile::tempdir().unwrap();
    let journal = Journal::new(dir.path(), 512).unwrap();
    let app = AppId::parse("native.srez").unwrap();
    for i in 0..30 {
        journal
            .record(
                &Event::new(&app, Operation::SettingsLoad, Code::AccessDenied)
                    .with_os_code(5)
                    .with_elapsed_ms(i),
            )
            .unwrap();
    }
    let mut exported = String::new();
    journal
        .export()
        .unwrap()
        .as_slice()
        .read_to_string(&mut exported)
        .unwrap();
    assert!(exported.lines().count() > 0);
    assert!(exported.lines().count() < 30);
    let lines: Vec<serde_json::Value> = exported
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.last().unwrap()["elapsed_ms"], 29);
    assert_eq!(lines.last().unwrap()["component"], "native.srez");
    assert_eq!(lines.last().unwrap()["code"], "access_denied");
    assert!(exported.len() <= 1024);
    assert!(AppId::parse("C:\\Users\\private.txt").is_err());
}
