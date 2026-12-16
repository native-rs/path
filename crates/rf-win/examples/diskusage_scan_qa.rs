//! Windows/NTFS scanner QA only. Does not launch GUI, elevate, or modify settings.
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
    sync::{
        Barrier,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use rf_win::diskusage::{DiskTree, Progress};
use windows::Win32::{
    Foundation::FILETIME,
    System::{
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
        Threading::{GetCurrentProcess, GetProcessTimes},
    },
};

fn cpu_us() -> u64 {
    fn ticks(t: FILETIME) -> u64 {
        (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
    }
    let [mut born, mut died, mut kernel, mut user] = [FILETIME::default(); 4];
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut born, &mut died, &mut kernel, &mut user) }.unwrap();
    (ticks(kernel) + ticks(user)) / 10
}

fn memory_bytes() -> (usize, usize) {
    let mut m = PROCESS_MEMORY_COUNTERS_EX { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, m.cb) };
    ok.expect("GetProcessMemoryInfo");
    (m.PrivateUsage, m.PeakWorkingSetSize)
}

fn measure(root: &Path, cancel_ms: u64) {
    let stop = AtomicBool::new(false);
    let p = Progress::default();
    let start = Barrier::new(2);
    let (tree, wall_us, cpu_us, stop_us, cancelled_us) = std::thread::scope(|s| {
        let cancel = (cancel_ms > 0).then(|| {
            let start = &start;
            let stop = &stop;
            s.spawn(move || {
                start.wait();
                std::thread::sleep(Duration::from_millis(cancel_ms));
                let at = Instant::now();
                stop.store(true, Ordering::Relaxed);
                at
            })
        });
        let cpu = cpu_us();
        let t0 = Instant::now();
        if cancel.is_some() {
            start.wait();
        }
        let tree = DiskTree::build(root, &stop, &p);
        let end = Instant::now();
        let delta_cpu = cpu_us() - cpu;
        let at = cancel.map(|th| th.join().unwrap());
        (
            tree, (end - t0).as_micros(), delta_cpu,
            at.map_or(0, |t| (t-t0).as_micros()),
            at.map_or(0, |t| end.saturating_duration_since(t).as_micros()),
        )
    });
    let (private, peak) = memory_bytes();
    let mut sum = 0;
    let mut alloc_sum = 0;
    let mut count = 0;
    let mut hash = DefaultHasher::new();
    let mut paths: Vec<_> = (1..tree.len() as u32).map(|id| {
        assert!(tree.parent(id).is_some_and(|p| p < id), "uninitialized/orphan id {id}");
        let k = tree.path(id);
        (k.strip_prefix(root).unwrap().to_path_buf(), id)
    }).collect();
    paths.sort_unstable_by(|a,b| a.0.cmp(&b.0));
    assert!(paths.windows(2).all(|pair|pair[0].0 != pair[1].0));
    for (name,id) in paths {
        let size = tree.size(id);
        let allocated = tree.allocated(id);
        (name, tree.is_dir(id), size, allocated).hash(&mut hash);
        if !tree.is_dir(id) {
            sum += size;
            alloc_sum += allocated;
            count += 1;
        }
    }
    assert_eq!(tree.files(0), count);
    assert_eq!(tree.size(0),sum);
    assert_eq!(tree.allocated(0), alloc_sum);
    assert_eq!(p.entries.load(Ordering::Relaxed), (tree.len()-1) as u64);
    assert_eq!(p.bytes.load(Ordering::Relaxed),sum);
    assert_eq!(tree.skipped(),0);
    println!("wall_us={wall_us} cpu_us={cpu_us} cancel_at_us={stop_us} cancel_to_tree_us={cancelled_us} \
              entries={} files={count} bytes={sum} allocated={alloc_sum} skipped={} cancelled={} \
              digest={:016x} private_bytes={private} peak_ws_bytes={peak}",
              tree.len()-1,tree.skipped(),tree.cancelled(),hash.finish());
}

struct Timing;
impl log::Log for Timing {
    fn enabled(&self,m:&log::Metadata<'_>)->bool {m.target()=="rf_disk_usage_timing"}
    fn log(&self,r:&log::Record<'_>){if self.enabled(r.metadata()){eprintln!("{}",r.args());}}
    fn flush(&self){}
}
static TIMING:Timing=Timing;
fn main() {
    if std::env::var_os("DISK_QA_LOG_TIMING").is_some(){
        log::set_logger(&TIMING).expect("install phase logger");
        log::set_max_level(log::LevelFilter::Debug);
    }
    let mut a=std::env::args_os().skip(1);
    let root=a.next().expect("fixture path");
    let cancel=a.next().expect("cancel delay");
    measure(Path::new(&root),cancel.to_str().unwrap().parse().unwrap());
}
