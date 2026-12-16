//! Opt-in CPU/wall separation for Quick Search's two independent startup sources.
use std::sync::OnceLock;
use std::time::Instant;

use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};

fn ticks(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}

fn current_thread_cpu_us() -> Option<u64> {
    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: this reads the current thread's pseudo handle into four valid FILETIME values.
    unsafe {
        GetThreadTimes(
            GetCurrentThread(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    }
    .ok()?;
    Some((ticks(kernel) + ticks(user)) / 10)
}

pub(crate) struct Span {
    name: &'static str,
    began: Instant,
    process_ms: u64,
    cpu_us: Option<u64>,
}

impl Span {
    pub(crate) fn start(name: &'static str) -> Option<Self> {
        static ENABLED: OnceLock<bool> = OnceLock::new();
        if !*ENABLED.get_or_init(|| std::env::var_os("RUSTYFILES_TRACE_QUICK_SOURCES").is_some()) {
            return None;
        }
        Some(Self {
            name,
            began: Instant::now(),
            process_ms: crate::process_age_ms(),
            cpu_us: current_thread_cpu_us(),
        })
    }

    pub(crate) fn finish(self, result: &'static str, rows: usize) {
        let cpu = self
            .cpu_us
            .and_then(|before| current_thread_cpu_us()?.checked_sub(before));
        // No labels, IDs, queries or user paths. Thread CPU need not equal process-wide CPU if Shell
        // does work on other threads or in a provider; pair these spans with total process samples.
        log::info!(
            "quick-source: source={} outcome={result} rows={rows} process_start_ms={} wall_us={} thread_cpu_us={}",
            self.name,
            self.process_ms,
            self.began.elapsed().as_micros(),
            cpu.map_or(-1, |us| us as i64)
        );
    }
}
