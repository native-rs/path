pub mod flow_link;
pub use native_contracts::{TransferMode, archive_name, core};
use std::path::{Path, PathBuf};

pub fn open_archive(path: &Path) -> std::io::Result<()> {
    use native_contracts::{
        Action,
        runtime::{Catalog, request},
    };
    let catalog = Catalog::current()?;
    if !catalog.enabled("native.path") {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    let archive = path
        .to_str()
        .ok_or(std::io::ErrorKind::InvalidInput)?
        .to_string();
    let req = request("native.path", Action::OpenArchive { archive })?;
    let _process = catalog.dispatch(&req)?;
    Ok(())
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Companion {
    Peek,
    Find,
    Disk,
}

impl Companion {
    pub fn name(self) -> &'static str {
        match self {
            Self::Peek => "Peek",
            Self::Find => "Find",
            Self::Disk => "Disk",
        }
    }

    fn route(self) -> (&'static str, native_contracts::manifest::Intent) {
        use native_contracts::manifest::Intent;
        match self {
            Self::Peek => ("native.peek", Intent::Preview),
            Self::Find => ("native.find", Intent::Search),
            Self::Disk => ("native.disk", Intent::Analyze),
        }
    }

    pub fn open(self, path: &Path) -> std::io::Result<()> {
        self.dispatch(&native_contracts::runtime::Catalog::current()?, path)
    }

    fn dispatch(self, catalog: &native_contracts::runtime::Catalog, path: &Path) -> std::io::Result<()> {
        use native_contracts::{Action, AppId, runtime::request};
        let (id, intent) = self.route();
        let path = path.to_str().ok_or(std::io::ErrorKind::InvalidInput)?.to_owned();
        let app = AppId::parse(id).expect("built-in component ID");
        let req = request("native.path", Action::OpenWith { app, intent, path })?;
        catalog.dispatch(&req)?;
        Ok(())
    }

    /// Only switch to Path's own view before handing anything to an external process.
    pub fn open_or_local(self, path: &Path) -> std::io::Result<Handoff> {
        let catalog = native_contracts::runtime::Catalog::current()?;
        let (id, intent) = self.route();
        if !catalog.enabled("native.path") { return Ok(Handoff::Local); }
        choose_handoff(catalog.resolve(id, Some(intent.name())), || self.dispatch(&catalog, path))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handoff { External, Local }

fn choose_handoff<T>(resolved: std::io::Result<T>, send: impl FnOnce() -> std::io::Result<()>) -> std::io::Result<Handoff> {
    use std::io::ErrorKind::{NotFound, PermissionDenied};
    match resolved {
        Err(e) if matches!(e.kind(), NotFound | PermissionDenied) => Ok(Handoff::Local),
        Err(e) => Err(e),
        Ok(_) => { send()?; Ok(Handoff::External) }
    }
}

#[cfg(test)]
mod companion_handoff_tests {
    use super::{choose_handoff, Handoff};
    use std::io::{ErrorKind as E, Result};
    #[test]
    fn local_only_for_known_unavailable_before_delivery() {
        for error in [E::NotFound, E::PermissionDenied] {
            assert_eq!(choose_handoff::<()>(Err(error.into()), || panic!("must not start a child")).unwrap(), Handoff::Local);
        }
        assert_eq!(choose_handoff::<()>(Err(E::Unsupported.into()), || panic!("must not send")).unwrap_err().kind(), E::Unsupported);
    }
    #[test]
    fn preserve_every_post_dispatch_error_without_fallback_or_retry() {
        assert_eq!(choose_handoff(Ok(()), || Ok(())).unwrap(), Handoff::External);
        for error in [E::TimedOut, E::NotFound, E::PermissionDenied, E::InvalidData, E::BrokenPipe] {
            let mut calls=0;
            let result=choose_handoff(Ok(()), || -> Result<()> { calls+=1; Err(error.into()) });
            assert_eq!(result.unwrap_err().kind(), error);
            assert_eq!(calls, 1);
        }
    }
}

/// Only fall back before submission. A lost acknowledgement must not cause a second copy.
pub fn submit_to_flow(
    use_flow: bool,
    mode: TransferMode,
    paths: &[PathBuf],
    target: &Path,
) -> Result<Option<String>, String> {
    use native_contracts::{
        Action, ConflictPolicy, Status, flow,
        runtime::{Catalog, request},
    };
    if !use_flow {
        return Ok(None);
    }
    let Ok(catalog) = Catalog::current() else {
        return Ok(None);
    };
    if !flow_link::available(&catalog) {
        return Ok(None);
    }
    let Some(sources) = paths
        .iter()
        .map(|p| p.to_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(None);
    };
    let Some(dest) = target.to_str() else {
        return Ok(None);
    };
    let id = request("native.path", Action::Hello {})
        .map_err(|e| e.to_string())?
        .request_id;
    let Ok(req) = request(
        "native.path",
        Action::TransferSubmit {
            operation_id: id.clone(),
            mode,
            sources,
            destination: dest.to_owned(),
            conflict: ConflictPolicy::Ask,
        },
    ) else {
        return Ok(None);
    };
    if native_contracts::encode_frame(&req).is_err() {
        return Ok(None);
    }
    match flow::call(&catalog, &req) {
        Ok(r) if r.status == Status::Accepted => Ok(Some(id)),
        // An explicit refusal or an absent binary cannot have queued this job.
        Ok(r) if matches!(r.status, Status::Denied | Status::Unsupported) => Ok(None),
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
            ) =>
        {
            Ok(None)
        }
        Ok(_) => Err("Flow не принял задание. Проверьте очередь".into()),
        Err(_) => Err("Нет подтверждения от Flow. Проверьте очередь перед повтором".into()),
    }
}
