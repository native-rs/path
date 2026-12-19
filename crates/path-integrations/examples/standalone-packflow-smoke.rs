//! Released Path integration from the real crate, compiled separately from its GUI.
use native_contracts::{flow, runtime::Catalog, TransferMode};
use path_integrations::{open_archive, submit_to_flow};
use std::{env, fs, io, path::{Path, PathBuf}, thread, time::{Duration, Instant}};

fn dispatch(id: &str, target: &Path, enabled: bool, expected: io::ErrorKind) {
    if id == "native.pack" {
        let result = open_archive(target);
        if enabled { result.expect("real archive ACK"); } else { assert_eq!(result.unwrap_err().kind(), expected); }
        return;
    }
    let dest = target.parent().unwrap().join("принято");
    fs::create_dir_all(&dest).unwrap();
    let result=submit_to_flow(true, TransferMode::Copy, &[target.to_path_buf()], &dest).unwrap();
    let copied = dest.join(target.file_name().unwrap());
    if !enabled {
        assert!(result.is_none(), "no new submission; UI may now use its local transfer");
        return;
    }
    let op=result.expect("real Flow ACK");
    let begin=Instant::now();
    loop {
        if let Ok(p)=flow::progress(&op) {
            if p.finished() {
                assert_eq!(p.state, "done"); assert_eq!(p.completed,1); assert_eq!(p.skipped,0);
                assert_eq!(fs::read(target).unwrap(), fs::read(&copied).unwrap());
                assert_eq!(fs::read_dir(&dest).unwrap().count(), 1); break;
            }
        }
        assert!(begin.elapsed() < Duration::from_secs(30), "transfer not finished");
        thread::sleep(Duration::from_millis(100));
    }
}
fn main() -> io::Result<()> {
    let mut args=env::args().skip(1);
    let id=args.next().unwrap();
    let stage=args.next().unwrap();
    let target=PathBuf::from(args.next().unwrap());
    let cat=Catalog::current()?;
    assert!(cat.find("native.shell").is_none());
    match stage.as_str() {
        "absent" | "removed" => { assert!(cat.find(&id).is_none()); dispatch(&id,&target,false,io::ErrorKind::NotFound); }
        "locate" => println!("{}",cat.find(&id).unwrap().executable.display()),
        "on" => dispatch(&id,&target,true,io::ErrorKind::Other),
        "off" | "sender-off" => {
            let off=if stage=="off"{id.as_str()}else{"native.path"};
            cat.set_enabled(off,false)?; dispatch(&id,&target,false,io::ErrorKind::PermissionDenied);
            cat.set_enabled(off,true)?;
        },
        _ => panic!("invalid case")
    }
    Ok(())
}
