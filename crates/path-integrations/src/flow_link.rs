//! A single observer owns all Path jobs. It reads only the SDK's public snapshots.
use native_contracts::{
    flow::{self, Progress},
    runtime::Catalog,
};
use std::{
    io::{self, Read},
    path::PathBuf,
    sync::mpsc,
    time::Duration,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Badge {
    pub text: String,
    pub percent: Option<u8>,
}
impl Badge {
    fn from_progress(p: &Progress) -> Self {
        let percent = if p.total == 0 {
            None
        } else {
            Some(((p.bytes as u128 * 100 / p.total as u128).min(100)) as u8)
        };
        let (text, show) = match p.state.as_str() {
            "running" => (
                percent.map_or_else(|| "РџРµСЂРµРґР°С‡Р°".into(), |x| format!("{x}%")),
                true,
            ),
            "verifying" => ("РџСЂРѕРІРµСЂРєР°".into(), true),
            "scanning" => ("РџРѕРґРіРѕС‚РѕРІРєР°".into(), false),
            "finishing" => ("Р—Р°РІРµСЂС€РµРЅРёРµ".into(), false),
            "paused" => ("РџР°СѓР·Р°".into(), true),
            "confirm" => ("РџРѕРґС‚РІРµСЂРґРёС‚СЊ".into(), false),
            "conflict" => ("РЎРѕРІРїР°РґРµРЅРёРµ РёРјС‘РЅ".into(), false),
            "failed" => ("РћС€РёР±РєР°".into(), false),
            _ => ("Р’ РѕС‡РµСЂРµРґРё".into(), false),
        };
        Self {
            text,
            percent: if show { percent } else { None },
        }
    }
    fn idle() -> Self {
        Self {
            text: String::new(),
            percent: None,
        }
    }
}
pub enum Event {
    Track {
        id: String,
        origin: PathBuf,
        destination: PathBuf,
    },
    Enable(bool),
}
pub struct Update {
    pub badge: Option<Badge>,
    pub completed: Vec<(PathBuf, PathBuf, &'static str)>,
}
struct Tracked {
    id: String,
    origin: PathBuf,
    destination: PathBuf,
    misses: u8,
}
pub fn available(c: &Catalog) -> bool {
    c.enabled("native.path")
        && c.resolve("native.flow", Some("flow.transfer.submit"))
            .is_ok()
}
pub fn open() -> io::Result<()> {
    let catalog = Catalog::current()?;
    if !available(&catalog) {
        return Err(io::ErrorKind::NotFound.into());
    }
    let executable = catalog.resolve("native.flow", Some("flow.transfer.get_status"))?;
    let mut child = std::process::Command::new(executable)
        .arg("--show-queue")
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
fn current() -> Option<Progress> {
    let file = std::fs::File::open(flow::directory().ok()?.join("current.json")).ok()?;
    let id: String = serde_json::from_reader(file.take(128)).ok()?;
    flow::progress(&id)
        .ok()
        .filter(|p| !matches!(p.state.as_str(), "cancelled" | "done"))
}
fn poll(
    jobs: &mut Vec<Tracked>,
    active: Option<Progress>,
    lookup: impl Fn(&str) -> io::Result<Progress>,
) -> Update {
    let mut badge = active.as_ref().map(Badge::from_progress);
    let mut completed = vec![];
    jobs.retain_mut(|job| {
        let p = match lookup(&job.id) {
            Ok(p) => p,
            Err(_) => {
                job.misses += 1;
                if job.misses < 6 {
                    return true;
                }
                completed.push((
                    job.origin.clone(),
                    job.destination.clone(),
                    "РЎС‚Р°С‚СѓСЃ РїРµСЂРµРґР°С‡Рё РЅРµРґРѕСЃС‚СѓРїРµРЅ. РџСЂРѕРІРµСЂСЊС‚Рµ РѕС‡РµСЂРµРґСЊ Flow",
                ));
                return false;
            }
        };
        job.misses = 0;
        if p.finished() {
            let message = match p.state.as_str() {
                "done" if p.skipped == 0 => "Flow Р·Р°РІРµСЂС€РёР» РѕРїРµСЂР°С†РёСЋ",
                "done" => "Flow Р·Р°РІРµСЂС€РёР» РѕРїРµСЂР°С†РёСЋ СЃ РїСЂРѕРїСѓСЃРєР°РјРё",
                "cancelled" => "РћРїРµСЂР°С†РёСЏ РѕС‚РјРµРЅРµРЅР° РІ Flow",
                _ => "РџСЂРѕРІРµСЂСЊС‚Рµ РѕРїРµСЂР°С†РёСЋ РІ Flow",
            };
            completed.push((job.origin.clone(), job.destination.clone(), message));
            false
        } else {
            if badge.is_none() {
                badge = Some(Badge::from_progress(&p));
            }
            true
        }
    });
    Update {
        badge: Some(badge.unwrap_or_else(Badge::idle)),
        completed,
    }
}
pub fn observe(mut enabled: bool) -> (mpsc::Sender<Event>, async_channel::Receiver<Update>) {
    let (send, commands) = mpsc::channel();
    let (publish, updates) = async_channel::bounded(2);
    std::thread::spawn(move || {
        let mut jobs = vec![];
        let mut previous = None;
        let mut delay = Duration::ZERO;
        loop {
            match commands.recv_timeout(delay) {
                Ok(Event::Track {
                    id,
                    origin,
                    destination,
                }) => jobs.push(Tracked {
                    id,
                    origin,
                    destination,
                    misses: 0,
                }),
                Ok(Event::Enable(value)) => enabled = value,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            let connected = enabled && Catalog::current().is_ok_and(|c| available(&c));
            let update = if connected {
                poll(&mut jobs, current(), flow::progress)
            } else {
                // Never re-submit already accepted operations as local transfers.
                let completed = jobs.drain(..).map(|job| (job.origin, job.destination, "Связь с Flow прервана. Проверьте очередь")).collect();
                Update {
                    badge: None,
                    completed,
                }
            };
            delay = if !connected {
                Duration::from_secs(2)
            } else if jobs.is_empty() && update.badge.as_ref().is_none_or(|b| b.text.is_empty()) {
                Duration::from_millis(950)
            } else {
                Duration::from_millis(350)
            };
            if previous != update.badge || !update.completed.is_empty() {
                previous = update.badge.clone();
                if publish.send_blocking(update).is_err() {
                    break;
                }
            }
        }
    });
    (send, updates)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn progress(state: &str) -> Progress {
        Progress {
            state: state.into(),
            operation_id: "job".into(),
            bytes: 67,
            total: 100,
            completed: 0,
            skipped: 0,
        }
    }
    fn tracked() -> Tracked {
        Tracked {
            id: "job".into(),
            origin: "from".into(),
            destination: "to".into(),
            misses: 0,
        }
    }
    #[test]
    fn paused_job_is_watched_until_completion() {
        let mut jobs = vec![tracked()];
        for state in [
            "queued",
            "confirm",
            "conflict",
            "paused",
            "running",
            "verifying",
            "finishing",
        ] {
            let u = poll(&mut jobs, None, |_| Ok(progress(state)));
            assert_eq!(jobs.len(), 1);
            assert!(u.completed.is_empty());
            if state == "running" {
                assert_eq!(u.badge.unwrap().percent, Some(67));
            }
        }
        let u = poll(&mut jobs, None, |_| Ok(progress("done")));
        assert!(jobs.is_empty());
        assert_eq!(u.completed.len(), 1);
        assert!(u.badge.unwrap().text.is_empty());
    }
    #[test]
    fn external_activity_does_not_hide_our_completion() {
        let mut jobs = vec![tracked()];
        let u = poll(&mut jobs, Some(progress("running")), |_| {
            Ok(progress("cancelled"))
        });
        assert_eq!(u.badge.unwrap().percent, Some(67));
        assert_eq!(u.completed.len(), 1);
    }
    #[test]
    fn unknown_size_and_extreme_totals() {
        let mut p = progress("running");
        p.total = 0;
        assert_eq!(Badge::from_progress(&p).percent, None);
        p.total = u64::MAX;
        p.bytes = u64::MAX;
        assert_eq!(Badge::from_progress(&p).percent, Some(100));
        p.total = 1;
        assert_eq!(Badge::from_progress(&p).percent, Some(100));
    }
    #[test]
    fn no_install_disabled_and_uninstalled_return_to_local() {
        let dir = tempfile::tempdir().unwrap();
        let cat = Catalog::new(dir.path().into()).unwrap();
        assert!(!available(&cat));
        let exe = dir.path().join("Flow.exe");
        std::fs::write(&exe, []).unwrap();
        let markers = dir.path().join("native/components");
        std::fs::create_dir_all(&markers).unwrap();
        std::fs::write(markers.join("native.flow.path"), exe.to_str().unwrap()).unwrap();
        assert!(available(&cat));
        for id in ["native.flow", "native.path"] {
            cat.set_enabled(id, false).unwrap();
            assert!(!available(&cat));
            cat.set_enabled(id, true).unwrap();
            assert!(available(&cat));
        }
        std::fs::remove_file(exe).unwrap();
        assert!(!available(&cat));
    }
}
