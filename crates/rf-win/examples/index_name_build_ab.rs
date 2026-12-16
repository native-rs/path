//! QA ONLY: first ordinary name-index build in a caller-created synthetic NTFS VHD.
//! Usage: index_name_build_ab.exe <letter> <16–32 lowercase hex nonce> [stock|append]
//! The orchestrator must mount and verify its own disposable VHD. This executable cannot create a disk.
use std::io::Read;
use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use anyhow::{Context as _, ensure};
use rf_win::nameindex::{Index, bench_qa_append_names};
use serde_json::json;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumeInformationW};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::core::PCWSTR;

fn memory() -> windows::core::Result<PROCESS_MEMORY_COUNTERS_EX2> {
    let mut m = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
            m.cb,
        )?
    };
    Ok(m)
}
fn cpu_ms() -> windows::core::Result<f64> {
    let (mut created, mut exit, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exit,
            &mut kernel,
            &mut user,
        )?
    };
    let ticks = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
    Ok((ticks(kernel) + ticks(user)) as f64 / 10_000.0)
}
fn fixture_root(letter: &str, nonce: &str) -> anyhow::Result<PathBuf> {
    ensure!(
        letter.len() == 1 && letter.as_bytes()[0].is_ascii_uppercase(),
        "explicit uppercase drive letter required"
    );
    ensure!(
        (16..=32).contains(&nonce.len())
            && nonce
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)),
        "explicit lowercase hex fixture nonce required"
    );
    let drive = format!("{letter}:");
    let system = std::env::var("SystemDrive").context("no SystemDrive guard")?;
    ensure!(
        !drive.eq_ignore_ascii_case(&system),
        "refusing the system volume"
    );
    let volume: Vec<u16> = format!("{drive}\\").encode_utf16().chain([0]).collect();
    ensure!(
        unsafe { GetDriveTypeW(PCWSTR(volume.as_ptr())) } == 3,
        "refusing anything but a fixed local fixture volume"
    );
    let mut fs = [0u16; 32];
    unsafe {
        GetVolumeInformationW(
            PCWSTR(volume.as_ptr()),
            None,
            None,
            None,
            None,
            Some(&mut fs),
        )?
    };
    let len = fs.iter().position(|&n| n == 0).unwrap_or(fs.len());
    ensure!(
        String::from_utf16_lossy(&fs[..len]).eq_ignore_ascii_case("NTFS"),
        "expected NTFS for fixture"
    );
    let root = PathBuf::from(format!("{drive}\\rf-index-ab-{nonce}"));
    let st = std::fs::symlink_metadata(&root).context("fixture root does not exist")?;
    ensure!(
        st.is_dir() && st.file_attributes() & 0x400 == 0,
        "fixture root is a reparse point or not a directory"
    );
    let mark = root.join(".rf-index-ab-owned");
    let st = std::fs::symlink_metadata(&mark).context("missing owned-VHD marker")?;
    ensure!(
        st.is_file() && st.file_attributes() & 0x400 == 0 && st.len() <= 64,
        "invalid owned-VHD marker"
    );
    let mut ticket = String::new();
    std::fs::File::open(&mark)?
        .take(65)
        .read_to_string(&mut ticket)?;
    ensure!(ticket.trim() == nonce, "wrong marker nonce");
    Ok(root)
}
struct EndSampler<'a>(&'a AtomicBool);
impl Drop for EndSampler<'_> {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}
fn main() -> anyhow::Result<()> {
    let mut a = std::env::args().skip(1);
    let drive = a.next().context("missing fixture drive")?;
    let nonce = a.next().context("missing fixture nonce")?;
    let mode = a.next().unwrap_or_else(|| "stock".into());
    ensure!(
        a.next().is_none() && matches!(mode.as_str(), "stock" | "append"),
        "expected stock or append"
    );
    let root = fixture_root(&drive, &nonce)?;
    bench_qa_append_names(mode == "append");

    // One arm per process; neither the digest nor any fixture creation is timed.
    let before = memory()?;
    let peak = AtomicUsize::new(before.PrivateUsage);
    let n_samples = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let (ix, wall_ms, cpu, after) = std::thread::scope(|scope| -> anyhow::Result<_> {
        let _guard = EndSampler(&stop);
        scope.spawn(|| {
            while !stop.load(Relaxed) {
                if let Ok(m) = memory() {
                    peak.fetch_max(m.PrivateUsage, Relaxed);
                    n_samples.fetch_add(1, Relaxed);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let start_cpu = cpu_ms()?;
        let started = Instant::now();
        let ix = Index::build(&root, &AtomicBool::new(false));
        let wall = started.elapsed().as_secs_f64() * 1000.0;
        let cpu = cpu_ms()? - start_cpu;
        let after = memory()?;
        peak.fetch_max(after.PrivateUsage, Relaxed);
        Ok((ix, wall, cpu, after))
    })?;
    ensure!(ix.live() > 1, "empty index; invalid benchmark fixture");
    let digest = ix.bench_qa_listing_digest();
    println!(
        "{}",
        json!({
            "mode":mode, "live":ix.live(), "digest":digest,
            "journal":ix.journal(), "wall_ms":wall_ms, "cpu_ms":cpu,
            "private_before_bytes":before.PrivateUsage, "private_after_bytes":after.PrivateUsage,
            "sampled_peak_private_bytes":peak.load(Relaxed), "private_samples":n_samples.load(Relaxed),
            "working_set_before_bytes":before.WorkingSetSize, "working_set_after_bytes":after.WorkingSetSize,
            "peak_working_set_bytes":after.PeakWorkingSetSize, "process_id":std::process::id()
        })
    );
    Ok(())
}
