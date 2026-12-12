use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::preview_release::{self, Feed, Package, allowed_delivery, copy_verified};
use super::{State, set};

const API: &str = "https://api.github.com/repos/native-rs/path";
const INSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\native.Path.Rebuilt.Preview_is1";
const VERSION: &str = env!("NATIVE_PATH_VERSION");

pub(super) const DOWNLOAD_ERROR: &str = "Path setup could not be downloaded or verified";
pub(super) const JOBS_ERROR: &str = "Path has unfinished file operations";
pub(super) const LAUNCH_ERROR: &str = "Path setup could not be started";

struct Prepared {
    package: Package,
    directory: tempfile::TempDir,
}

impl Prepared {
    fn path(&self) -> PathBuf {
        self.directory.path().join(&self.package.name)
    }
}

static PREPARED: Mutex<Option<Prepared>> = Mutex::new(None);

/// A portable build can share the on-disk layout. Match the executable with Inno's installation record.
pub(super) fn root() -> Option<&'static Path> {
    static ROOT: OnceLock<Option<PathBuf>> = OnceLock::new();
    ROOT.get_or_init(|| {
        let location = windows_registry::CURRENT_USER.open(INSTALL_KEY).ok()?.get_string("InstallLocation").ok()?;
        let root = PathBuf::from(location.trim_end_matches(['\\', '/']));
        let actual = std::env::current_exe().ok()?.canonicalize().ok()?;
        (root.join("current/Path.exe").canonicalize().ok()? == actual).then_some(root)
    }).as_deref()
}

fn agent(duration: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .timeout_global(Some(duration))
        .build().into()
}

/// The optional token is scoped to the GitHub API. Redirects are fetched separately without it.
fn token() -> Option<String> {
    std::env::var("PATH_RELEASE_TOKEN").ok().filter(|value| !value.is_empty())
}

fn release() -> Result<Option<Package>, &'static str> {
    let budget = Duration::from_secs(20);
    let deadline = Instant::now() + budget;
    let client = agent(budget);
    let token = token();
    let mut feed = Feed::new(VERSION)?;
    for page in 1u32.. {
        let remaining = deadline.checked_duration_since(Instant::now()).ok_or(preview_release::FEED_ERROR)?;
        let mut request = client.get(format!("{API}/releases?per_page=30&page={page}"))
            .config().timeout_global(Some(remaining)).build()
            .header("User-Agent", format!("native-path/{VERSION}"))
            .header("Accept", "application/vnd.github+json");
        if let Some(token) = &token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        let mut response = request.call().map_err(|_| preview_release::FEED_ERROR)?;
        let headers = response.headers();
        let quota = headers.get("x-ratelimit-remaining").and_then(|v| v.to_str().ok());
        if let Some(error) = preview_release::response_error(response.status().as_u16(), quota, headers.contains_key("retry-after")) {
            return Err(error);
        }
        // Only use Link as a continuation flag. All authenticated requests go to the same API.
        let more = headers.get_all("link").iter().filter_map(|v| v.to_str().ok())
            .any(preview_release::has_next_page);
        let json = response.body_mut().with_config().limit(2 * 1024 * 1024).read_to_string().map_err(|_| preview_release::FEED_ERROR)?;
        feed.read_page(&json)?;
        if !more {
            return feed.finish();
        }
    }
    Err(preview_release::FEED_ERROR)
}

fn fetch(package: Package) -> Result<Prepared, ()> {
    let client = agent(Duration::from_secs(180));
    let token = token();
    let address = if token.is_some() {
        format!("{API}/releases/assets/{}", package.id)
    } else {
        format!("{}/releases/download/{}/{}", super::REPO, package.tag, package.name)
    };
    let mut request = client.get(address).header("Accept", "application/octet-stream");
    if let Some(token) = token {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    let mut response = request.call().map_err(|_| ())?;
    if response.status().is_redirection() {
        let location = response.headers().get("Location").and_then(|value| value.to_str().ok()).ok_or(())?;
        if !allowed_delivery(location) {
            return Err(());
        }
        response = client.get(location).call().map_err(|_| ())?;
    }
    if response.status() != 200 {
        return Err(());
    }
    let prepared = Prepared { package, directory: tempfile::Builder::new().prefix("native-path-update-").tempdir().map_err(|_| ())? };
    let staging = prepared.directory.path().join("download.part");
    let file = File::create_new(&staging).map_err(|_| ())?;
    let reader = response.body_mut().with_config().limit(prepared.package.size + 1).reader();
    copy_verified(reader, file, prepared.package.size, &prepared.package.sha256, |percent| {
        set(State::Downloading(prepared.package.version.clone(), percent));
    }).map_err(|_| ())?;
    std::fs::rename(staging, prepared.path()).map_err(|_| ())?;
    Ok(prepared)
}

pub(super) fn check(download: bool, quiet: bool) {
    let Ok(mut pending) = PREPARED.try_lock() else { return };
    let waiting = pending.as_ref().map(|old| State::Ready(old.package.version.clone()));
    if !quiet || waiting.is_none() {
        set(State::Checking);
    }
    let package = match release() {
        Ok(Some(package)) => package,
        Ok(None) => {
            *pending = None;
            return set(State::UpToDate);
        }
        Err(reason @ (preview_release::EMPTY_FEED | preview_release::NO_PACKAGE)) => {
            *pending = None;
            return set(State::Failed(reason.into()));
        }
        Err(reason) => return set(waiting.unwrap_or_else(|| State::Failed(reason.into()))),
    };
    if pending.as_ref().is_some_and(|old| old.package.id == package.id && old.package.sha256 == package.sha256) {
        set(State::Ready(package.version));
    } else if !download {
        *pending = None;
        set(State::Available(package.version));
    } else {
        *pending = None;
        set(State::Downloading(package.version.clone(), 0));
        match fetch(package) {
            Ok(prepared) => {
                let version = prepared.package.version.clone();
                *pending = Some(prepared);
                set(State::Ready(version));
            }
            Err(()) => set(State::Failed(DOWNLOAD_ERROR.into())),
        }
    }
}

pub(super) fn launch(root: &Path) {
    let Ok(mut pending) = PREPARED.try_lock() else { return };
    let Some(prepared) = pending.as_ref() else { return };
    if has_pending_jobs(root) {
        set(State::Failed(JOBS_ERROR.into()));
        return;
    }
    let path = prepared.path();
    // Keep write and delete sharing disabled through the integrity check and launch.
    let mut file = match OpenOptions::new().read(true).share_mode(1).open(&path) {
        Ok(file) => file,
        Err(_) => {
            *pending = None;
            return set(State::Failed(DOWNLOAD_ERROR.into()));
        }
    };
    if copy_verified(&mut file, io::sink(), prepared.package.size, &prepared.package.sha256, |_| {}).is_err() {
        drop(file);
        *pending = None;
        return set(State::Failed(DOWNLOAD_ERROR.into()));
    }
    let dir = format!("/DIR={}", root.display());
    let setup = std::process::Command::new(path)
        .arg(dir).arg("/NORESTART").env_remove("PATH_RELEASE_TOKEN").spawn();
    match setup {
        Ok(mut child) => {
            drop(file);
            set(State::Installing);
            if child.wait().is_ok_and(|status| status.success()) {
                *pending = None;
                set(State::Idle);
            } else {
                // If the user cancels the setup, offer the verified copy again.
                set(State::Ready(prepared.package.version.clone()));
            }
        }
        Err(_) => set(State::Failed(LAUNCH_ERROR.into())),
    }
}

fn has_pending_jobs(root: &Path) -> bool {
    match std::fs::read_dir(root.join("data/jobs")) {
        Ok(mut jobs) => jobs.any(|job| job.and_then(|job| job.file_type()).map_or(true, |kind| kind.is_file())),
        Err(error) => error.kind() != io::ErrorKind::NotFound,
    }
}

