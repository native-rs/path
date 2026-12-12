//! Run against a disposable, writable loopback FTP server. The server root and the
//! local working directory must belong to this test, so remote changes can be simulated.
#![cfg(windows)]

use rf_win::fileops::{Tracker, Transfer};
use rf_win::ftp::StagedCut;
use std::fs;
use std::sync::{Arc, atomic::AtomicBool};

#[test]
#[ignore = "requires an isolated loopback FTP fixture"]
fn verified_cut() {
    let port: u16 = std::env::var("PATH_TEST_FTP_PORT").unwrap().parse().unwrap();
    let fixture = std::path::PathBuf::from(std::env::var_os("PATH_TEST_FTP_FIXTURE").unwrap());
    // Refuse to reuse a server directory containing any pre-existing test or user files.
    let server = fixture.join("server").join("verified-cut");
    fs::create_dir(&server).unwrap();
    let base = format!("ftp://127.0.0.1:{port}/verified-cut");
    // Listing, addressing and local paths must agree on one name in both directions.
    let folder = "Папка FTP";
    let name = "Проверка.txt";
    let original = fixture.join(name);
    fs::write(&original, b"round trip").unwrap();
    rf_win::ftp::make_dir(&base, folder).unwrap();
    let dir = rf_win::ftp::child_url(&base, folder);
    rf_win::ftp::upload(&original, &dir).unwrap();
    assert_eq!(rf_win::ftp::list(&dir).unwrap()[0].name.to_string(), name);
    let src = rf_win::ftp::child_url(&dir, name);
    let remote_root = std::path::Path::new(&base);
    let nested = server.join(folder).join("Вложенная");
    fs::create_dir(&nested).unwrap();
    fs::write(nested.join("one.bin"), [7; 4096]).unwrap();
    let empty = nested.join("Пустая");
    fs::create_dir(&empty).unwrap();
    let size = rf_win::foldersize::shared_cache().get_or_compute(remote_root, &|| false, &mut |_| {}).unwrap();
    assert_eq!((size.bytes, size.files, size.dirs, size.allocated), (4106, 2, 3, None));
    fs::write(nested.join("one.bin"), [1; 16]).unwrap();
    let batch = rf_win::foldersize::SizeBatch::start(vec![remote_root.to_owned()]);
    let start = std::time::Instant::now();
    while !batch.finished() {
        assert!(start.elapsed().as_secs() < 15);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(matches!(batch.state(0), rf_win::foldersize::SizeState::Done(s) if (s.bytes, s.files, s.dirs) == (26, 2, 3)));
    assert!(rf_win::foldersize::shared_cache().get(remote_root).is_none());
    let cancelled = rf_win::foldersize::folder_size(remote_root, &|| true, &mut |_| {}).unwrap_err();
    assert!(cancelled.downcast_ref::<rf_win::hash::Cancelled>().is_some());
    fs::remove_dir_all(&nested).unwrap();
    let digest = rf_win::ftp::hashes(&src, 10, &mut |_, _| {}, &|| false).unwrap();
    assert_eq!(digest.size, 10);
    assert_eq!(digest.sha256, "dcdd22226bc947f5071f8796d4769af5c2302717c477f1c2baed1a1f06db0675");
    let cancelled = rf_win::ftp::hashes(&src, 10, &mut |_, _| {}, &|| true).unwrap_err();
    assert!(cancelled.downcast_ref::<rf_win::hash::Cancelled>().is_some());
    let dest = fixture.join("Результат.txt");
    rf_win::ftp::download(&src, &dest).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), b"round trip");
    rf_win::ftp::rename(&src, "Новое имя.txt").unwrap();
    assert!(server.join(folder).join("Новое имя.txt").is_file());
    let stage = fixture.join("Подготовка");
    let target = fixture.join("Назначение");
    fs::create_dir(&stage).unwrap();
    fs::create_dir(&target).unwrap();
    let renamed = "Новое имя.txt";
    let cut = StagedCut::download(&[(rf_win::ftp::child_url(&dir, renamed), false)], &stage).unwrap();
    let cancelled = Arc::new(AtomicBool::new(false));
    let tracker = Arc::new(Tracker::new(Box::new(|_,_,_| {}), cancelled.clone()));
    assert!(rf_win::fastcopy::transfer(Transfer::Move, &cut.paths, &target, tracker.clone()).unwrap());
    assert!(cut.finish(&tracker.results.lock().unwrap(), &cancelled).unwrap());
    assert_eq!(fs::read(target.join(renamed)).unwrap(), b"round trip");
    assert!(!server.join(folder).join(renamed).exists());
    rf_win::ftp::delete(&dir, true).unwrap();
    assert!(!server.join(folder).exists());
    let cancel = AtomicBool::new(false);
    let bytes: Vec<u8> = (0..196613).map(|i| (i % 251) as u8).collect();
    for case in ["success", "keep-both", "copy", "stage-cleanup", "retry", "zero", "truncated", "corrupt", "remote-change", "missing-receipt", "cancel", "empty"] {
        let src = server.join(format!("{case}.bin"));
        let original = if case == "empty" { &bytes[..0] } else { &bytes };
        fs::write(&src, original).unwrap();
        let staging = fixture.join(format!("stage-{case}"));
        let landed = fixture.join(format!("out-{case}"));
        fs::create_dir(&staging).unwrap();
        fs::create_dir(&landed).unwrap();
        let cut = StagedCut::download(&[(format!("{base}/{case}.bin"), false)], &staging).unwrap();
        assert_eq!(fs::read(&cut.paths[0]).unwrap(), original);
        assert!(cut.staging_intact());
        if case == "stage-cleanup" {
            fs::remove_file(&cut.paths[0]).unwrap();
            assert!(!cut.staging_intact());
            assert!(!cut.finish(&[], &cancel).unwrap());
            assert_eq!(fs::read(src).unwrap(), original);
            continue;
        }
        let target = landed.join(format!("{case}.bin"));
        if matches!(case, "keep-both" | "retry") { fs::write(&target, b"existing").unwrap(); }
        if case == "retry" {
            let mut conflict = Tracker::new(Box::new(|_,_,_| {}), Arc::new(AtomicBool::new(false)));
            conflict.ask = Some(Box::new(|_| None));
            assert!(!rf_win::fastcopy::transfer(Transfer::Move, &cut.paths, &landed, Arc::new(conflict)).unwrap());
            assert!(cut.staging_intact());
            assert_eq!(fs::read(&src).unwrap(), original);
        }
        let kind = if case == "copy" { Transfer::Copy } else { Transfer::Move };
        let tracker = Arc::new(Tracker::new(Box::new(|_,_,_| {}), Arc::new(AtomicBool::new(false))));
        assert!(rf_win::fastcopy::transfer(kind, &cut.paths, &landed, tracker.clone()).unwrap());
        let mut pairs = tracker.results.lock().unwrap().clone();
        assert_eq!(pairs.len(), 1);
        let dest = pairs[0].1.clone();
        let mut expected = original.to_vec();
        match case {
            "zero" => fs::write(&dest, []).unwrap(),
            "truncated" => fs::write(&dest, &bytes[..65536]).unwrap(),
            "corrupt" => fs::write(&dest, vec![7; bytes.len()]).unwrap(),
            "remote-change" => {
                expected[65536] ^= 1;
                fs::write(&src, &expected).unwrap();
            }
            "missing-receipt" => pairs.clear(),
            _ => {}
        }
        let done = cut.finish(&pairs, &AtomicBool::new(case == "cancel")).unwrap();
        if matches!(case, "success" | "empty" | "keep-both" | "retry") {
            assert!(done && !src.exists());
            assert_eq!(fs::read(dest).unwrap(), original);
            if matches!(case, "keep-both" | "retry") { assert_eq!(fs::read(target).unwrap(), b"existing"); }
        } else {
            assert!(!done, "{case}");
            assert_eq!(fs::read(src).unwrap(), expected, "{case}");
        }
    }

    for added in [false, true] {
        let name = if added { "changed-tree" } else { "tree" };
        let src = server.join(name);
        fs::create_dir(&src).unwrap();
        fs::create_dir(src.join("inner")).unwrap();
        fs::write(src.join("inner/summary"), &bytes).unwrap();
        let staging = fixture.join(format!("stage-{name}"));
        let landed = fixture.join(format!("out-{name}"));
        fs::create_dir(&staging).unwrap();
        fs::create_dir(&landed).unwrap();
        let cut = StagedCut::download(&[(format!("{base}/{name}"), true)], &staging).unwrap();
        if added { fs::write(src.join("new.txt"), b"new").unwrap(); }
        let tracker = Arc::new(Tracker::new(Box::new(|_,_,_| {}), Arc::new(AtomicBool::new(false))));
        assert!(rf_win::fastcopy::transfer(Transfer::Move, &cut.paths, &landed, tracker.clone()).unwrap());
        let result = cut.finish(&tracker.results.lock().unwrap(), &cancel);
        if added {
            assert!(result.is_err());
            assert_eq!(fs::read(src.join("new.txt")).unwrap(), b"new");
        } else {
            assert!(result.unwrap() && !src.exists());
        }
        assert_eq!(fs::read(landed.join(name).join("inner/summary")).unwrap(), bytes);
    }
}
