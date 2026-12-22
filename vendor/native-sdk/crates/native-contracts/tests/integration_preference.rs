use native_contracts::{
    Action,
    runtime::{Catalog, request},
};
use std::{fs, io, path::PathBuf};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> io::Result<Self> {
        let root = std::env::temp_dir().join(request("native.hub", Action::Hello {})?.request_id);
        fs::create_dir(&root)?;
        Ok(Self(root))
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn preference_is_three_way_and_preserves_invalid_or_foreign_data() -> io::Result<()> {
    let f = Fixture::new()?;
    let c = Catalog::new(f.0.clone())?;
    for id in ["native.clip", "native.srez"] {
        assert!(c.read_integration_enabled(id)?);
        c.set_enabled(id, false)?;
        assert!(!c.read_integration_enabled(id)?);
        c.set_enabled(id, true)?;
        assert!(c.read_integration_enabled(id)?);
    }
    assert!(c.read_integration_enabled("native.unknown").is_err());
    assert!(c.read_integration_enabled("../native.clip").is_err());
    let dir = f.0.join("native/components");
    let off = dir.join("native.clip.off");
    fs::create_dir(&off)?;
    fs::write(off.join("mine"), "keep")?;
    for enabled in [false, true] {
        assert_eq!(
            c.read_integration_enabled("native.clip")
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        assert!(c.set_enabled("native.clip", enabled).is_err());
        assert_eq!(fs::read_to_string(off.join("mine"))?, "keep");
    }
    fs::remove_dir_all(&off)?;
    fs::remove_dir(&dir)?;
    fs::write(&dir, "keep")?;
    assert!(c.read_integration_enabled("native.clip").is_err());
    assert!(c.set_enabled("native.clip", false).is_err());
    assert_eq!(fs::read_to_string(&dir)?, "keep");
    Ok(())
}

#[cfg(unix)]
#[test]
fn redirected_marker_or_directory_does_not_confirm_or_mutate_target() -> io::Result<()> {
    use std::os::unix::fs::symlink;
    let f = Fixture::new()?;
    let c = Catalog::new(f.0.clone())?;
    let registry = f.0.join("native/components");
    let off = registry.join("native.srez.off");
    fs::create_dir_all(&registry)?;
    let own = f.0.join("ordinary-user-file");
    fs::write(&own, "keep")?;
    symlink(&own, &off)?;
    assert!(c.read_integration_enabled("native.srez").is_err());
    assert!(c.set_enabled("native.srez", true).is_err());
    assert!(fs::symlink_metadata(&off)?.file_type().is_symlink());
    assert_eq!(fs::read_to_string(&own)?, "keep");
    fs::remove_file(&off)?;
    symlink(f.0.join("missing"), &off)?;
    assert!(c.read_integration_enabled("native.srez").is_err());
    fs::remove_file(&off)?;
    fs::remove_dir(&registry)?;
    let external = f.0.join("other");
    fs::create_dir(&external)?;
    symlink(&external, &registry)?;
    assert!(c.read_integration_enabled("native.clip").is_err());
    assert!(c.set_enabled("native.clip", false).is_err());
    assert_eq!(fs::read_dir(external)?.count(), 0);
    Ok(())
}
