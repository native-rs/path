use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

struct Transfer {
    id: u64,
    destination: PathBuf,
    started: SystemTime,
    names: Arc<HashSet<String>>,
}

static ACTIVE: Mutex<Vec<Transfer>> = Mutex::new(Vec::new());
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// Keeps the destination registered until the file operation finishes or fails.
pub(super) struct Arriving(u64);

impl Arriving {
    pub(super) fn bringing(dest: &Path, sources: &[PathBuf]) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let names = sources
            .iter()
            .filter_map(|path| path.file_name())
            .map(|name| name.to_string_lossy().to_ascii_lowercase())
            .collect();
        ACTIVE.lock().unwrap().push(Transfer {
            id,
            destination: dest.to_owned(),
            started: SystemTime::now(),
            names: Arc::new(names),
        });
        Self(id)
    }
}

impl Drop for Arriving {
    fn drop(&mut self) {
        ACTIVE
            .lock()
            .unwrap()
            .retain(|transfer| transfer.id != self.0);
    }
}

/// A render pass borrows the name indexes of its transfers through Arc.
#[derive(Default)]
pub(crate) struct ArrivingNames(Vec<Arc<HashSet<String>>>);

impl ArrivingNames {
    pub(crate) fn contains(&self, name: &str) -> bool {
        if self.0.is_empty() {
            return false;
        }
        let folded;
        let key = if name.bytes().any(|b| b.is_ascii_uppercase()) {
            folded = name.to_ascii_lowercase();
            folded.as_str()
        } else {
            name
        };
        self.0.iter().any(|names| names.contains(key))
    }
}

pub(crate) fn arriving_names_in(dir: &Path) -> ArrivingNames {
    ArrivingNames(
        ACTIVE
            .lock()
            .unwrap()
            .iter()
            .filter(|t| t.destination == dir)
            .map(|t| Arc::clone(&t.names))
            .collect(),
    )
}

/// A recently created item in an active destination may still be receiving its contents.
pub fn still_arriving(item: &Path) -> bool {
    let Some(parent) = item.parent() else {
        return false;
    };
    let earliest = ACTIVE
        .lock()
        .unwrap()
        .iter()
        .filter(|t| t.destination == parent)
        .map(|t| t.started)
        .min();
    let Some(started) = earliest else {
        return false;
    };
    // Some file systems round creation times down to a whole second.
    std::fs::metadata(item)
        .and_then(|m| m.created())
        .is_ok_and(|made| made + Duration::from_secs(1) >= started)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_transfers_keep_their_own_names_and_drop_independently() {
        let dir = Path::new("incoming-test");
        let other = Path::new("other-test");
        let first = Arriving::bringing(dir, &["from/One.TXT".into(), "from/Ёж.txt".into()]);
        let second = Arriving::bringing(dir, &["from/one.txt".into(), "from/Two".into()]);
        let _unrelated = Arriving::bringing(other, &["from/Three".into()]);
        let snapshot = arriving_names_in(dir);
        assert!(
            snapshot.contains("ONE.txt") && snapshot.contains("Ёж.TXT") && snapshot.contains("Two")
        );
        assert!(!snapshot.contains("ёж.txt") && !snapshot.contains("Three"));
        drop(first);
        let remaining = arriving_names_in(dir);
        assert!(remaining.contains("one.txt") && !remaining.contains("Ёж.txt"));
        drop(second);
        assert!(!arriving_names_in(dir).contains("Two"));
        assert!(snapshot.contains("Ёж.txt"));
        assert!(arriving_names_in(other).contains("Three"));
    }
}
