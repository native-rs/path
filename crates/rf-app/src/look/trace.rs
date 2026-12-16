//! `RUSTYFILES_LOOK_TRACE=1`: gösterimden itibaren geçen süreyi stderr'e yazar (her olay bir kez).

use std::sync::Mutex;
use std::time::Instant;

static STATE: Mutex<Option<(Instant, Vec<&'static str>)>> = Mutex::new(None);

fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("RUSTYFILES_LOOK_TRACE").is_some())
}

/// Yeni gösterim başladı.
pub fn start() {
    if on() {
        *STATE.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), Vec::new()));
    }
}

/// Olay (bu gösterimde ilk kez görüldüyse yazılır).
pub fn mark(what: &'static str) {
    if !on() {
        return;
    }
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((t, seen)) = g.as_mut() {
        if !seen.contains(&what) {
            seen.push(what);
            eprintln!("look: {what} {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
        }
    }
}

// A process-local, one-shot diagnostic for a single Space trial. Never record the
// file name or pixels. The first call is in DirectLook, not in Path. No thread,
// timer, file, or I/O on the preview path; dump only after window close.
struct Startup {
    start: Instant,
    unix_us: u128,
    stages: Vec<(&'static str, u128)>,
}

static STARTUP: std::sync::OnceLock<Mutex<Option<Startup>>> = std::sync::OnceLock::new();

pub(super) fn begin_startup() {
    if std::env::var_os("PATH_LOOK_STARTUP_TRACE").as_deref() != Some(std::ffi::OsStr::new("1")) {
        return;
    }
    STARTUP.get_or_init(|| {
        let start = Instant::now();
        let unix_us = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_micros();
        Mutex::new(Some(Startup { start, unix_us, stages: Vec::with_capacity(32) }))
    });
}

pub(crate) fn stage(name: &'static str) {
    let Some(state) = STARTUP.get() else { return };
    let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = guard.as_mut()
        && !s.stages.iter().any(|(key, _)| *key == name)
    {
        s.stages.push((name, s.start.elapsed().as_micros()));
    }
}

pub(super) fn take_startup() -> Option<String> {
    use std::fmt::Write;
    let s = STARTUP.get()?.lock().unwrap_or_else(|e| e.into_inner()).take()?;
    let mut out = format!("pid={} unix_us={}", std::process::id(), s.unix_us);
    for (name, us) in s.stages {
        let _ = write!(out, " {name}={us}");
    }
    Some(out)
}
