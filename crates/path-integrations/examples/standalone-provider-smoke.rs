//! QA only: call Path's actual release integration, not a mock of the wire protocol.
use native_contracts::runtime::Catalog;
use path_integrations::Companion;
use std::{env, io, path::PathBuf};

fn main() -> io::Result<()> {
    let mut args = env::args().skip(1);
    let id = args.next().unwrap();
    let stage = args.next().unwrap();
    let target = PathBuf::from(args.next().unwrap());
    let tool = match id.as_str() {
        "native.peek" => Companion::Peek,
        "native.find" => Companion::Find,
        "native.disk" => Companion::Disk,
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    let cat = Catalog::current()?;
    assert!(cat.find("native.shell").is_none(), "test must not have native Shell");
    match stage.as_str() {
        "absent" | "removed" => {
            assert!(cat.find(&id).is_none(), "catalog still contains {id}");
            assert_eq!(tool.open(&target).unwrap_err().kind(), io::ErrorKind::NotFound);
        }
        "locate" => println!("{}", cat.find(&id).expect("installer failed to register").executable.display()),
        "on" => { assert!(cat.enabled(&id)); tool.open(&target)?; },
        "off" => {
            cat.set_enabled(&id, false)?;
            assert!(!cat.enabled(&id));
            assert_eq!(tool.open(&target).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
            cat.set_enabled(&id, true)?;
        }
        "sender-off" => {
            cat.set_enabled("native.path", false)?;
            assert_eq!(tool.open(&target).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
            cat.set_enabled("native.path", true)?;
        }
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    }
    Ok(())
}
