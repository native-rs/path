use rf_win::rename_batch::RenameBatch;
use std::cell::Cell;
use std::fs;
use std::path::Path;

#[test]
fn rename_and_history_keep_each_file_with_its_content() {
    let dir = std::env::temp_dir().join(format!(
        "path-rename-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let names = ["А.txt", "Б.txt", "В.txt"];
    let paths = names.map(|n| dir.join(n));
    for (path, content) in paths.iter().zip([b"A", b"B", b"C"]) {
        fs::write(path, content).unwrap();
    }
    let check = |expected: [&[u8]; 3]| {
        for (path, bytes) in paths.iter().zip(expected) {
            assert_eq!(fs::read(path).unwrap(), bytes);
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
    };
    let pairs = |from: &str, to: &str| (from.to_owned(), to.to_owned());
    // The second destination is already occupied. Even the first rename must be undone.
    assert!(
        RenameBatch::apply(
            &dir,
            &[pairs(names[0], "Первый.txt"), pairs(names[1], names[2])]
        )
        .is_err()
    );
    check([b"A", b"B", b"C"]);

    let swap = RenameBatch::apply(
        &dir,
        &[pairs(names[0], names[1]), pairs(names[1], names[0])],
    )
    .unwrap();
    check([b"B", b"A", b"C"]);
    assert!(swap.replay(true, || false).unwrap());
    check([b"A", b"B", b"C"]);

    use std::os::windows::fs::OpenOptionsExt;
    let locked = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&paths[1])
        .unwrap();
    assert!(swap.replay(false, || false).is_err());
    drop(locked);
    check([b"A", b"B", b"C"]);

    let cycle = [
        pairs(names[0], names[1]),
        pairs(names[1], names[2]),
        pairs(names[2], names[0]),
    ];
    let batch = RenameBatch::apply(&dir, &cycle).unwrap();
    check([b"C", b"A", b"B"]);
    assert!(batch.replay(true, || false).unwrap());
    check([b"A", b"B", b"C"]);
    // Cancel partway through the final phase of a cycle.
    let steps = Cell::new(0);
    assert!(
        !batch
            .replay(false, || {
                steps.set(steps.get() + 1);
                steps.get() == 5
            })
            .unwrap()
    );
    check([b"A", b"B", b"C"]);
    assert!(batch.replay(false, || false).unwrap());
    check([b"C", b"A", b"B"]);

    // A replacement object with the same name must survive an undo attempt.
    let original = dir.join("original");
    fs::rename(&paths[1], &original).unwrap();
    fs::write(&paths[1], b"replacement").unwrap();
    assert!(batch.replay(true, || false).is_err());
    assert_eq!(fs::read(&paths[1]).unwrap(), b"replacement");
    fs::remove_file(&paths[1]).unwrap();
    fs::rename(original, &paths[1]).unwrap();
    assert!(batch.replay(true, || false).unwrap());
    check([b"A", b"B", b"C"]);
    for path in &paths {
        fs::remove_file(path).unwrap();
    }

    let folder = dir.join("Фото");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("1.jpg"), b"picture").unwrap();
    let renamed = RenameBatch::apply(&dir, &[pairs("Фото", "ФОТО")]).unwrap();
    let spelling = || {
        fs::read_dir(&dir)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .file_name()
    };
    assert_eq!(spelling(), Path::new("ФОТО").as_os_str());
    assert!(renamed.replay(true, || false).unwrap());
    assert_eq!(spelling(), Path::new("Фото").as_os_str());
    assert_eq!(fs::read(folder.join("1.jpg")).unwrap(), b"picture");
    fs::remove_file(folder.join("1.jpg")).unwrap();
    fs::remove_dir(folder).unwrap();
    fs::remove_dir(dir).unwrap();
}
