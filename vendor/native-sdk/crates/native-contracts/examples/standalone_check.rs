//! cargo run -p native-contracts --example standalone_check
//! Exercise real process boundaries without Hub, user settings or desktop access.
//! Copies of this example stand in for the three clients. No actual clipboard IO.
use native_contracts::{
    Action, AppId, CaptureMode,
    manifest::Intent,
    read_frame,
    runtime::{Catalog, acknowledge, activate, request},
};
use std::{
    env, fs,
    io::{self, ErrorKind},
    path::PathBuf,
};

struct Sandbox(PathBuf);
impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn main() -> io::Result<()> {
    let exe = env::current_exe()?;
    let args: Vec<_> = env::args_os().skip(1).collect();
    match exe.file_name().unwrap().to_str().unwrap() {
        "Srez.exe" => {
            assert_eq!(args, ["--native-capture"]);
            return Ok(());
        }
        "Buffer.exe" => {
            assert!(args.is_empty());
            return Ok(());
        }
        "peek.exe" => {
            assert_eq!(args, ["--native-request"]);
            let req = read_frame(&mut io::stdin().lock()).unwrap();
            assert_eq!(req.sender.as_str(), "native.path");
            let Action::OpenWith { app, intent, path } = &req.action else {
                panic!("wrong action")
            };
            assert_eq!(app.as_str(), "native.peek");
            assert_eq!(*intent, Intent::Preview);
            assert_eq!(fs::read(path)?, b"preview");
            return acknowledge(&req, io::stdout().lock());
        }
        _ => {}
    }
    let root = env::temp_dir().join(request("native.path", Action::Hello {})?.request_id);
    fs::create_dir(&root)?;
    let _cleanup = Sandbox(root.clone());
    let cat = Catalog::new(root.clone())?;
    let markers = root.join("native/components");
    fs::create_dir_all(&markers)?;
    for (id, name) in [("native.srez", "Srez.exe"), ("native.clip", "Buffer.exe")] {
        let dest = root.join(name);
        fs::copy(&exe, &dest)?;
        fs::write(markers.join(format!("{id}.path")), dest.to_str().unwrap())?;
    }
    assert!(cat.find("native.hub").is_none());
    let capture = request(
        "native.clip",
        Action::CaptureOpen {
            mode: CaptureMode::Region,
        },
    )?;
    let history = activate("native.srez", "native.clip")?;
    for req in [&capture, &history] {
        assert!(cat.dispatch(req)?.wait()?.success());
    }
    for id in ["native.srez", "native.clip"] {
        cat.set_enabled(id, false)?;
        for req in [&capture, &history] {
            assert_eq!(
                cat.dispatch(req).unwrap_err().kind(),
                ErrorKind::PermissionDenied
            );
        }
        cat.set_enabled(id, true)?;
    }
    fs::remove_file(markers.join("native.srez.path"))?;
    assert_eq!(
        cat.dispatch(&capture).unwrap_err().kind(),
        ErrorKind::NotFound
    );
    assert!(cat.dispatch(&history)?.wait()?.success());
    println!("OK: capture, history, four stale menu actions, removed peer");
    let slot = root.join("Programs/native/apps/peek");
    fs::create_dir_all(&slot)?;
    fs::copy(exe, slot.join("peek.exe"))?;
    let decl = slot.join("native.json");
    fs::write(
        &decl,
        r#"{"schema":1,"id":"native.peek","version":"0.1.0","group":"files","name":"Peek","help":"Preview","intents":["file.preview"]}"#,
    )?;
    // Protocol paths use Windows syntax. On Unix a drive prefix is part of a filename.
    #[cfg(not(windows))]
    let path = PathBuf::from(format!(
        r"C:\Мои файлы\{}.txt",
        root.file_name().unwrap().to_str().unwrap()
    ));
    #[cfg(windows)]
    let path = root.join("Мои файлы.txt");
    let mut file = fs::File::create_new(&path)?;
    io::Write::write_all(&mut file, b"preview")?;
    drop(file);
    let req = request(
        "native.path",
        Action::OpenWith {
            app: AppId::parse("native.peek").unwrap(),
            intent: Intent::Preview,
            path: path.to_str().unwrap().into(),
        },
    )?;
    let result = cat.dispatch(&req).and_then(|mut child| child.wait());
    fs::remove_file(path)?;
    assert!(result?.success());
    fs::remove_file(decl)?;
    assert_eq!(cat.dispatch(&req).unwrap_err().kind(), ErrorKind::NotFound);
    println!("OK: framed request, Unicode path, acknowledgement, removed manifest");
    Ok(())
}
