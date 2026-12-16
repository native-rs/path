//! Scoped hosted test only: no code on the candidate/release branches.
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use super::{DiskTree, live::Collector};

pub(super) fn active(root: &Path) -> bool {
    if option_env!("RF_LIVE_MAP_GUI_QA").is_none() {
        return false;
    }
    std::env::var_os("RF_LIVE_QA_ROOT").is_some_and(|p| {
        let path = Path::new(&p);
        path == root || std::fs::canonicalize(path).ok().zip(std::fs::canonicalize(root).ok()).is_some_and(|(a,b)| a == b)
    })
}

pub(super) fn hold(cancel: &AtomicBool) -> bool {
    log::info!(target: "rf_disk_usage_live", "LIVE_QA_HOLD files=512 purpose=proof_only");
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end && !cancel.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(12));
    }
    cancel.load(Ordering::Relaxed)
}

pub(super) fn result(root: &Path, t: &DiskTree, live: &Collector) {
    let mut contents: Vec<_> = (1..t.len() as u32).map(|id| {
        let path = t.path(id);
        (path.strip_prefix(root).unwrap_or(&path).to_path_buf(), t.is_dir(id), t.size(id), t.allocated(id), t.files(id))
    }).collect();
    contents.sort_unstable();
    let mut hash = DefaultHasher::new();
    contents.hash(&mut hash);
    let (named, name_bytes, published) = live.gui_qa_state();
    log::info!(target: "rf_disk_usage_live",
        "LIVE_QA_RESULT entries={} files={} bytes={} allocated={} skipped={} cancelled={} named={} name_bytes={} published={} digest={:016x}",
        t.len()-1,t.files(0),t.size(0),t.allocated(0),t.skipped(),t.cancelled(),named,name_bytes,published,hash.finish());
}
