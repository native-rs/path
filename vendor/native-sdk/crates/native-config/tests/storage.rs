use native_config::{Error, JsonFile, Schema, VersionedFile};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{fs, thread};

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
struct Capture {
    remember_mode: bool,
}

impl Schema for Capture {
    const APP_ID: &'static str = "native.srez";
    const VERSION: u32 = 1;

    fn migrate(version: u32, mut value: Value) -> Result<Value, &'static str> {
        if version != 0 {
            return Err("unsupported migration");
        }
        let fields = value.as_object_mut().ok_or("expected an object")?;
        let previous = fields.remove("remember").ok_or("missing previous value")?;
        fields.insert("remember_mode".into(), previous);
        Ok(value)
    }

    fn validate(&self) -> Result<(), &'static str> {
        Ok(())
    }
}

#[test]
fn legacy_json_round_trips_in_place_for_an_active_application() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("settings.json");
    let file = JsonFile::new(&path);
    assert_eq!(file.load::<Capture>().unwrap(), None);
    file.save(&Capture {
        remember_mode: true,
    })
    .unwrap();
    assert_eq!(
        file.load::<Capture>().unwrap(),
        Some(Capture {
            remember_mode: true
        })
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(path).unwrap()).unwrap(),
        json!({"remember_mode": true})
    );
}

#[test]
fn migration_backs_up_original_and_rejects_stale_saves() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("settings.json");
    let legacy = br#"{"remember":true}"#;
    fs::write(&path, legacy).unwrap();
    let file = VersionedFile::<Capture>::new(&path);
    let old = file.load().unwrap().unwrap();
    assert_eq!(old.revision, 0);
    assert_eq!(
        old.value,
        Capture {
            remember_mode: true
        }
    );
    assert_eq!(fs::read(&path).unwrap(), legacy);
    let revision = file.save(&old.value, Some(0)).unwrap();
    assert_eq!(revision, 1);
    assert_eq!(fs::read(file.backup_path()).unwrap(), legacy);
    assert_eq!(file.load().unwrap().unwrap().revision, 1);
    assert!(matches!(
        file.save(&old.value, Some(0)),
        Err(Error::Conflict)
    ));
}

#[test]
fn future_or_damaged_documents_remain_available_for_recovery() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("settings.json");
    let file = VersionedFile::<Capture>::new(&path);
    let future =
        br#"{"app_id":"native.srez","schema_version":2,"revision":7,"settings":{},"future":true}"#;
    for (bytes, is_future) in [(future.as_slice(), true), (b"{ damaged".as_slice(), false)] {
        fs::write(&path, bytes).unwrap();
        let result = file.save(
            &Capture {
                remember_mode: true,
            },
            Some(7),
        );
        if is_future {
            assert!(matches!(result, Err(Error::FutureVersion(2))));
        } else {
            assert!(matches!(result, Err(Error::InvalidJson(_))));
        }
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn legacy_save_keeps_an_unreadable_document_for_recovery() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("settings.json");
    let file = JsonFile::new(&path);
    for bytes in [b"{ damaged".as_slice(), br#"{"remember_mode":12}"#] {
        fs::write(&path, bytes).unwrap();
        assert!(matches!(
            file.save(&Capture {
                remember_mode: true
            }),
            Err(Error::InvalidJson(_))
        ));
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn concurrent_writers_cannot_publish_the_same_revision() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("settings.json");
    VersionedFile::<Capture>::new(&path)
        .save(
            &Capture {
                remember_mode: true,
            },
            None,
        )
        .unwrap();
    let writes: Vec<_> = (0..8)
        .map(|i| {
            let path = path.clone();
            thread::spawn(move || {
                VersionedFile::<Capture>::new(&path).save(
                    &Capture {
                        remember_mode: i % 2 == 0,
                    },
                    Some(1),
                )
            })
        })
        .collect();
    let results: Vec<_> = writes.into_iter().map(|t| t.join().unwrap()).collect();
    assert_eq!(
        results
            .iter()
            .filter(|result| matches!(result, Ok(2)))
            .count(),
        1
    );
    assert_eq!(
        results
            .iter()
            .filter(|result| matches!(result, Err(Error::Conflict)))
            .count(),
        7
    );
}
