//! Pre-dispatch choice for actions with an ordinary Windows/standalone equivalent.
//! This layer reads the existing per-user catalog. It registers nothing, starts nothing,
//! and does not change Windows defaults or the user's saved choice.
use crate::{
    Action, AppId, Request,
    manifest::Intent,
    runtime::{Catalog, request},
};
use std::{io, path::Path};

/// Only capabilities with an existing wire action are exposed. A transfer is deliberately
/// not such an action: retrying after uncertain delivery can duplicate user data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Capability<'a> {
    Folder(&'a Path),
    Archive(&'a Path),
    Run,
    OpenWith { intent: Intent, target: &'a Path },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StockReason {
    NotSelected,
    CallerDisabled,
    ProviderDisabled,
    ProviderMissing,
    NotAdvertised,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RoutePlan {
    /// Nothing has been sent to an application. The caller may use its ordinary action.
    Stock(StockReason),
    /// Still a plan, not an acknowledgement or a promise of availability.
    Forward(Request),
}

impl Catalog {
    /// Resolve an explicit per-caller, per-capability selection without a Shell process.
    /// No implicit "first provider wins". A direct executable path is not a provider ID.
    /// Call for the actual user gesture, not only when drawing the preferences page.
    pub fn plan_route(
        &self,
        caller: &AppId,
        capability: Capability<'_>,
        selected: Option<&AppId>,
    ) -> io::Result<RoutePlan> {
        use RoutePlan::Stock;
        use StockReason::*;
        let Some(provider) = selected else {
            return Ok(Stock(NotSelected));
        };
        if !self.enabled(caller.as_str()) {
            return Ok(Stock(CallerDisabled));
        }
        let (required, name) = match capability {
            Capability::Folder(_) => (Some("native.path"), "path.folder.open"),
            Capability::Archive(_) => (Some("native.pack"), "pack.archive.open"),
            Capability::Run => (Some("native.run"), "run.open"),
            Capability::OpenWith { intent, .. } => (None, intent.name()),
        };
        if required.is_some_and(|id| id != provider.as_str()) {
            return Ok(Stock(NotAdvertised));
        }
        if let Err(e) = self.resolve(provider.as_str(), Some(name)) {
            return Ok(Stock(match e.kind() {
                io::ErrorKind::NotFound => ProviderMissing,
                io::ErrorKind::PermissionDenied => ProviderDisabled,
                io::ErrorKind::Unsupported => NotAdvertised,
                _ => return Err(e),
            }));
        }
        let path = |p: &Path| {
            p.to_str()
                .map(str::to_owned)
                .ok_or(io::ErrorKind::InvalidInput)
        };
        let action = match capability {
            Capability::Folder(p) => Action::OpenFolder { folder: path(p)? },
            Capability::Archive(p) => Action::OpenArchive { archive: path(p)? },
            Capability::Run => Action::RunOpen {},
            Capability::OpenWith { intent, target } => Action::OpenWith {
                app: provider.clone(),
                intent,
                path: path(target)?,
            },
        };
        // Same v1.2 validation/ID generation as normal callers; actual dispatch rechecks
        // live availability and target type. No network file is opened by this preflight.
        Ok(RoutePlan::Forward(request(caller.as_str(), action)?))
    }
}
