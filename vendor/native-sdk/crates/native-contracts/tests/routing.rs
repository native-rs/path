use native_contracts::{
    Action, AppId,
    manifest::Intent,
    routing::{Capability, RoutePlan, StockReason},
    runtime::Catalog,
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> io::Result<Self> {
        let path = std::env::temp_dir().join(format!("native-route-plan-{}", std::process::id()));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn explicit_selection_rechecks_each_action_without_a_host_or_state_writes() -> io::Result<()> {
    use RoutePlan::Stock;
    use StockReason::*;
    let f = Fixture::new()?;
    let c = Catalog::new(f.0.clone())?;
    let id = |s| AppId::parse(s).unwrap();
    let caller = id("native.path");
    let peek = id("native.peek");
    let run = id("native.run");
    let file = Path::new("C:/reports/note.txt");
    let preview = Capability::OpenWith {
        intent: Intent::Preview,
        target: file,
    };
    assert_eq!(c.plan_route(&caller, preview, None)?, Stock(NotSelected));
    assert_eq!(
        c.plan_route(&caller, preview, Some(&peek))?,
        Stock(ProviderMissing)
    );
    assert_eq!(fs::read_dir(&f.0)?.count(), 0);
    let ext = f.0.join("Programs/native/apps/peek");
    fs::create_dir_all(&ext)?;
    fs::write(ext.join("peek.exe"), b"unit fixture, never executed")?;
    fs::write(
        ext.join("native.json"),
        r#"{"schema":1,"id":"native.peek","name":"Peek","version":"0.1.1","group":"files","help":"Preview","intents":["file.preview"]}"#,
    )?;
    let RoutePlan::Forward(req) = c.plan_route(&caller, preview, Some(&peek))? else {
        panic!("expected typed route")
    };
    assert_eq!(req.sender, caller);
    assert_eq!(
        req.action,
        Action::OpenWith {
            app: peek.clone(),
            intent: Intent::Preview,
            path: "C:/reports/note.txt".into()
        }
    );
    assert_eq!(
        c.plan_route(&caller, Capability::Run, Some(&peek))?,
        Stock(NotAdvertised)
    );
    assert_eq!(
        c.plan_route(
            &caller,
            Capability::OpenWith {
                intent: Intent::Analyze,
                target: file
            },
            Some(&peek)
        )?,
        Stock(NotAdvertised)
    );
    assert!(
        c.plan_route(
            &caller,
            Capability::OpenWith {
                intent: Intent::Preview,
                target: Path::new("relative")
            },
            Some(&peek)
        )
        .is_err()
    );
    c.set_enabled("native.peek", false)?;
    assert_eq!(
        c.plan_route(&caller, preview, Some(&peek))?,
        Stock(ProviderDisabled)
    );
    assert_eq!(
        c.dispatch(&req).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    c.set_enabled("native.peek", true)?;
    c.set_enabled("native.path", false)?;
    assert_eq!(
        c.plan_route(&caller, preview, Some(&peek))?,
        Stock(CallerDisabled)
    );
    c.set_enabled("native.path", true)?;
    fs::remove_file(ext.join("peek.exe"))?;
    assert_eq!(
        c.plan_route(&caller, preview, Some(&peek))?,
        Stock(ProviderMissing)
    );
    assert_eq!(
        c.plan_route(&caller, Capability::Run, Some(&run))?,
        Stock(ProviderMissing)
    );
    // A built-in executable in the default folder is launchable, not a declaration
    // of a wire capability. Never convert that legacy installation into a provider.
    let default_run = f.0.join("Programs/native/Run");
    fs::create_dir_all(&default_run)?;
    let run_exe = default_run.join("Run.exe");
    fs::write(&run_exe, b"unit fixture, never executed")?;
    assert_eq!(
        c.plan_route(&caller, Capability::Run, Some(&run))?,
        Stock(NotAdvertised)
    );
    fs::write(
        f.0.join("native/components/native.run.path"),
        run_exe.to_str().unwrap(),
    )?;
    let RoutePlan::Forward(req) = c.plan_route(&caller, Capability::Run, Some(&run))? else {
        panic!("expected registered Run")
    };
    assert_eq!(req.action, Action::RunOpen {});
    Ok(())
}
