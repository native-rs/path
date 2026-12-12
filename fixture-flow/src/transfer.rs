#[path = "finish.rs"]
mod finish;
use super::*;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::{Duration, Instant};

const CHUNK: usize = 256 * 1024;
#[derive(PartialEq, Eq)]
struct Item {
    path: PathBuf,
    dir: bool,
    size: u64,
    modified: SystemTime,
}
struct Plan {
    src: PathBuf,
    entries: Vec<Item>,
    size: u64,
}

fn regular(path: &Path) -> io::Result<fs::Metadata> {
    let m = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Err(invalid(
                "Ссылки и точки повторного анализа не поддерживаются",
            ));
        }
    }
    if !(m.is_file() || m.is_dir()) || path.to_str().is_none() {
        return Err(invalid("Ссылки и специальные файлы не поддерживаются"));
    }
    Ok(m)
}
fn ensure_dir(p: &Path) -> io::Result<()> {
    match fs::create_dir(p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && regular(p)?.is_dir() => Ok(()),
        Err(e) => Err(e),
    }
}
fn rename_new(src: &Path, dst: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        // No REPLACE_EXISTING or COPY_ALLOWED. Never overwrite or fall back to copy+delete.
        if unsafe {
            windows_sys::Win32::Storage::FileSystem::MoveFileExW(
                wide(src).as_ptr(),
                wide(dst).as_ptr(),
                0,
            )
        } != 0
        {
            return Ok(());
        }
    }
    #[cfg(target_os = "linux")]
    {
        use std::{ffi::CString, os::unix::ffi::OsStrExt};
        let a = CString::new(src.as_os_str().as_bytes())?;
        let b = CString::new(dst.as_os_str().as_bytes())?;
        if unsafe {
            libc::renameat2(
                libc::AT_FDCWD,
                a.as_ptr(),
                libc::AT_FDCWD,
                b.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        } == 0
        {
            return Ok(());
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    return Err(io::ErrorKind::Unsupported.into());
    Err(io::Error::last_os_error())
}
fn distinct_name(path: &Path, dir: bool) -> io::Result<PathBuf> {
    let s = if dir {
        path.file_name()
    } else {
        path.file_stem()
    }
    .and_then(|s| s.to_str())
    .ok_or_else(|| invalid("Не удалось определить имя"))?;
    let ext = if dir {
        String::new()
    } else {
        path.extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default()
    };
    for i in 2..=10000 {
        let name = path.with_file_name(format!("{s} ({i}){ext}"));
        if !name.try_exists()? {
            return Ok(name);
        }
    }
    Err(invalid("Не удалось подобрать свободное имя"))
}
fn stage_ok(j: &Job, dest: &Path) -> io::Result<Option<PathBuf>> {
    if let Some(p) = &j.stage {
        if p.parent() != Some(dest)
            || !p
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.starts_with(&format!(".flow-{}-", j.id)))
            || !regular(p)?.is_dir()
        {
            return Err(invalid("Подменена рабочая папка"));
        }
        return Ok(Some(p.clone()));
    }
    Ok(None)
}
fn cleanup(j: &mut Job) {
    if let Ok(dest) = j.spec.destination.canonicalize()
        && let Ok(Some(p)) = stage_ok(j, &dest)
        && fs::remove_dir_all(p).is_ok()
    {
        j.stage = None;
    }
}
struct Worker<'a> {
    queue: &'a Queue,
    stop: &'a AtomicBool,
    last: Instant,
    sample: Instant,
    at: u64,
    limit: u64,
    paced: Instant,
    charged: u64,
}
impl Worker<'_> {
    fn tick(&mut self, j: &mut Job, force: bool) -> io::Result<()> {
        if !force
            && self.last.elapsed() < Duration::from_millis(120)
            && !self.stop.load(Ordering::Relaxed)
        {
            return Ok(());
        }
        self.last = Instant::now();
        if self.stop.load(Ordering::Relaxed) {
            j.change("paused", "Продолжите при следующем запуске");
            return Err(io::ErrorKind::Interrupted.into());
        }
        if let Some(cmd) = self.queue.take(&j.id)? {
            match cmd.as_str() {
                "pause" => j.change("paused", ""),
                "cancel" => {
                    cleanup(j);
                    j.change("cancelled", "")
                }
                _ => return Ok(()),
            }
            return Err(io::ErrorKind::Interrupted.into());
        }
        // Waiting jobs must remain responsive during a long copy.
        self.queue.pending(Some(&j.id))?;
        let limit = self.queue.limit().min(1024);
        if limit != self.limit {
            self.limit = limit;
            self.paced = Instant::now();
            self.charged = 0
        }
        if self.sample.elapsed().as_millis() >= 400 {
            j.speed = (j.bytes.saturating_sub(self.at) as f64 / self.sample.elapsed().as_secs_f64())
                as u64;
            self.at = j.bytes;
            self.sample = Instant::now();
        }
        self.queue.save(j)
    }
    fn pace(&mut self, j: &mut Job, n: u64) -> io::Result<()> {
        self.charged += n;
        while self.limit > 0 {
            let delay =
                Duration::from_secs_f64(self.charged as f64 / (self.limit * 1048576) as f64)
                    .saturating_sub(self.paced.elapsed());
            if delay.is_zero() {
                break;
            }
            thread::sleep(delay.min(Duration::from_millis(35)));
            self.tick(j, false)?;
        }
        if self.paced.elapsed().as_secs() >= 1 {
            self.paced = Instant::now();
            self.charged = 0;
        }
        Ok(())
    }
    fn scan(&mut self, j: &mut Job, src: &Path) -> io::Result<Plan> {
        let mut stack = vec![src.to_owned()];
        let mut entries = vec![];
        let mut size = 0u64;
        while let Some(p) = stack.pop() {
            self.tick(j, false)?;
            let m = regular(&p)?;
            if m.is_dir() {
                for f in fs::read_dir(&p)? {
                    self.tick(j, false)?;
                    stack.push(f?.path());
                    if stack.len() + entries.len() > 500_000 {
                        return Err(invalid("Слишком много объектов в одной папке"));
                    }
                }
            } else {
                size = size
                    .checked_add(m.len())
                    .ok_or_else(|| invalid("Превышен размер задания"))?;
            }
            entries.push(Item {
                path: p,
                dir: m.is_dir(),
                size: if m.is_dir() { 0 } else { m.len() },
                modified: m.modified()?,
            });
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(Plan {
            src: src.to_owned(),
            entries,
            size,
        })
    }
    fn copy_file(&mut self, j: &mut Job, item: &Item, out: &Path) -> io::Result<()> {
        let path = &item.path;
        j.current = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into();
        j.state = "running".into();
        if !regular(path)?.is_file() {
            return Err(invalid("Источник изменился"));
        }
        let mut opts = File::options();
        opts.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            opts.share_mode(1);
        }
        let mut source = opts.open(path)?;
        let mut a = vec![0; CHUNK];
        let mut b = vec![0; CHUNK];
        let mut hash = Sha256::new();
        let mut offset = 0;
        let mut target = if out.try_exists()? {
            let meta = regular(out)?;
            if !meta.is_file() || meta.len() > item.size {
                return Err(invalid("Повреждён временный файл"));
            }
            let mut partial = File::open(out)?;
            single_link(&partial)?;
            while offset < meta.len() {
                self.tick(j, false)?;
                let n = (meta.len() - offset).min(CHUNK as u64) as usize;
                partial.read_exact(&mut b[..n])?;
                source.read_exact(&mut a[..n])?;
                if a[..n] != b[..n] {
                    return Err(invalid(
                        "Источник изменился. Отмените задание и создайте новое",
                    ));
                }
                hash.update(&a[..n]);
                offset += n as u64;
                j.bytes += n as u64;
            }
            drop(partial);
            let f = File::options().append(true).open(out)?;
            single_link(&f)?;
            f
        } else {
            File::create_new(out)?
        };
        while offset < item.size {
            self.tick(j, false)?;
            let n = (item.size - offset).min(CHUNK as u64) as usize;
            source.read_exact(&mut a[..n])?;
            self.pace(j, n as u64)?;
            target.write_all(&a[..n])?;
            hash.update(&a[..n]);
            offset += n as u64;
            j.bytes += n as u64;
        }
        target.set_modified(item.modified)?;
        target.sync_all()?;
        drop(target);
        j.state = "verifying".into();
        let mut check = File::open(out)?;
        let mut digest = Sha256::new();
        loop {
            self.tick(j, false)?;
            let n = check.read(&mut b)?;
            if n == 0 {
                break;
            }
            digest.update(&b[..n]);
        }
        if digest.finalize() != hash.finalize() {
            return Err(invalid("Не совпала контрольная сумма SHA-256"));
        }
        if source.metadata()?.len() != item.size || source.metadata()?.modified()? != item.modified
        {
            return Err(invalid("Исходный файл изменился"));
        }
        Ok(())
    }
    fn copy(&mut self, j: &mut Job, p: &Plan, dest: &Path, target: &Path) -> io::Result<()> {
        let dir = match stage_ok(j, dest)? {
            Some(path) => path,
            None => {
                let path = tempfile::Builder::new()
                    .prefix(&format!(".flow-{}-", j.id))
                    .tempdir_in(dest)?
                    .keep();
                j.stage = Some(path.clone());
                self.queue.save(j)?;
                path
            }
        };
        let data = dir.join("data");
        for item in &p.entries {
            self.tick(j, false)?;
            let rel = item
                .path
                .strip_prefix(&p.src)
                .map_err(|_| invalid("Неверное имя"))?;
            let out = if rel.as_os_str().is_empty() {
                data.clone()
            } else {
                data.join(rel)
            };
            if item.dir {
                ensure_dir(&out)?;
            } else {
                self.copy_file(j, item, &out)?;
            }
        }
        if self.scan(j, &p.src)?.entries != p.entries {
            return Err(invalid("Содержимое источника изменилось"));
        }
        let staged = self.scan(j, &data)?;
        if staged.entries.len() != p.entries.len()
            || staged.entries.iter().zip(&p.entries).any(|(a, b)| {
                a.dir != b.dir
                    || a.size != b.size
                    || a.path.strip_prefix(&data).ok() != b.path.strip_prefix(&p.src).ok()
            })
        {
            return Err(invalid("Содержимое рабочей папки изменилось"));
        }
        self.tick(j, true)?;
        // Once publication starts we can no longer replay the whole operation.
        j.change("finishing", "");
        self.queue.save(j)?;
        let mapped = if j.merge {
            Some(finish::merge(p, &data, target)?)
        } else {
            rename_new(&data, target)?;
            None
        };
        let _ = fs::remove_dir(&dir);
        j.stage = None;
        if j.spec.mode == Mode::Move {
            finish::retire(p, target, mapped.as_deref())?;
        }
        Ok(())
    }
    fn execute(&mut self, j: &mut Job) -> io::Result<()> {
        j.change("scanning", "");
        j.bytes = j.committed;
        j.total = j.committed;
        self.tick(j, true)?;
        let dest = j.spec.destination.canonicalize()?;
        if !regular(&dest)?.is_dir() {
            return Err(invalid("Нужна папка назначения"));
        }
        let private = self.queue.0.canonicalize()?;
        if dest.starts_with(&private) {
            return Err(invalid("Выберите другую папку назначения"));
        }
        let mut plans: Vec<Plan> = vec![];
        let mut files = 0;
        for index in j.cursor..j.spec.sources.len() {
            let source = j.spec.sources[index].clone();
            regular(&source)?;
            let src = source.canonicalize()?;
            if src.file_name().is_none()
                || dest.starts_with(&src)
                || private.starts_with(&src)
                || src.starts_with(&private)
                || plans
                    .iter()
                    .any(|p| src.starts_with(&p.src) || p.src.starts_with(&src))
            {
                return Err(invalid(
                    "Вложенные или повторяющиеся исходные пути недопустимы",
                ));
            }
            let plan = self.scan(j, &src)?;
            files += plan.entries.iter().filter(|e| !e.dir).count();
            j.total = j
                .total
                .checked_add(plan.size)
                .ok_or_else(|| invalid("Превышен размер задания"))?;
            plans.push(plan);
        }
        j.files = files;
        for p in plans {
            j.current = p.src.file_name().unwrap().to_string_lossy().into_owned();
            let mut target = dest.join(p.src.file_name().unwrap());
            j.can_merge = false;
            if target.try_exists()? {
                if j.merge {
                    if !p.src.is_dir()
                        || !regular(&target)?.is_dir()
                        || p.src.starts_with(target.canonicalize()?)
                    {
                        return Err(invalid("Нельзя объединить эти папки"));
                    }
                } else {
                    match j.choice.unwrap_or(j.spec.conflict) {
                        Policy::Skip => {
                            cleanup(j);
                            j.cursor += 1;
                            j.choice = None;
                            j.skipped += 1;
                            j.committed += p.size;
                            j.bytes = j.committed;
                            self.queue.save(j)?;
                            continue;
                        }
                        Policy::KeepBoth => target = distinct_name(&target, p.src.is_dir())?,
                        _ => {
                            j.can_merge = p.src.is_dir()
                                && regular(&target)?.is_dir()
                                && !p.src.starts_with(target.canonicalize()?);
                            j.change(
                                "conflict",
                                "В папке назначения уже есть объект с таким именем",
                            );
                            return Ok(());
                        }
                    }
                }
            } else {
                j.merge = false;
            }
            j.target = Some(target.clone());
            j.state = "running".into();
            self.tick(j, true)?;
            if j.spec.mode == Mode::Copy || j.merge || j.stage.is_some() {
                self.copy(j, &p, &dest, &target)?;
            } else {
                j.change("finishing", "");
                self.queue.save(j)?;
                match rename_new(&p.src, &target) {
                    Ok(()) => {}
                    Err(e)
                        if e.kind() == io::ErrorKind::CrossesDevices
                            || (cfg!(windows) && e.raw_os_error() == Some(17)) =>
                    {
                        j.change("running", "");
                        self.copy(j, &p, &dest, &target)?;
                    }
                    Err(e) => {
                        j.change("running", "");
                        return Err(e);
                    }
                }
            }
            j.merge = false;
            j.state = "running".into();
            j.cursor += 1;
            j.choice = None;
            j.completed += 1;
            j.committed += p.size;
            j.bytes = j.committed;
            self.queue.save(j)?;
        }
        j.change("done", "");
        Ok(())
    }
}

#[cfg(unix)]
fn single_link(f: &File) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    if f.metadata()?.nlink() != 1 {
        return Err(invalid("Ссылка вместо временного файла"));
    }
    Ok(())
}
#[cfg(windows)]
fn single_link(f: &File) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if info.nNumberOfLinks != 1 {
        return Err(invalid("Ссылка вместо временного файла"));
    }
    Ok(())
}

impl Queue {
    fn pending(&self, active: Option<&str>) -> io::Result<()> {
        for entry in fs::read_dir(self.0.join("control"))? {
            let path = entry?.path();
            if path.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if Some(id) == active || !valid_id(id) {
                continue;
            }
            let Ok(mut j) = self.read(id) else {
                continue;
            };
            if let Some(cmd) = self.take(&j.id)? {
                match cmd.as_str() {
                    "archive" if j.review && j.state == "failed" => {
                        cleanup(&mut j);
                        j.archived = true;
                    }
                    "merge" if j.can_merge && j.state == "conflict" => {
                        j.merge = true;
                        j.change("queued", "");
                    }
                    "cancel" if !j.terminal() && !j.review => {
                        cleanup(&mut j);
                        j.change("cancelled", "")
                    }
                    "pause" if j.state == "queued" => j.change("paused", ""),
                    "resume"
                        if !j.review
                            && matches!(j.state.as_str(), "paused" | "failed" | "confirm") =>
                    {
                        j.change("queued", "")
                    }
                    "keep" | "skip" if j.state == "conflict" => {
                        j.choice = Some(if cmd == "keep" {
                            Policy::KeepBoth
                        } else {
                            Policy::Skip
                        });
                        j.change("queued", "")
                    }
                    _ => {}
                }
                self.save(&j)?;
            }
        }
        Ok(())
    }
    pub fn step(&self, stop: &AtomicBool) -> io::Result<bool> {
        self.pending(None)?;
        let Some(mut j) = self.list()?.into_iter().find(|job| job.state == "queued") else {
            return Ok(false);
        };
        let mut worker = Worker {
            queue: self,
            stop,
            last: Instant::now(),
            sample: Instant::now(),
            at: j.committed,
            limit: self.limit(),
            paced: Instant::now(),
            charged: 0,
        };
        if let Err(e) = worker.execute(&mut j)
            && !matches!(j.state.as_str(), "paused" | "cancelled")
        {
            if j.state == "finishing" {
                j.review = true;
                j.change("failed",&format!("Проверьте исходную и целевую папки. Часть объектов могла быть передана. {e}"));
            } else {
                j.change("failed", &e.to_string());
            }
        }
        self.save(&j)?;
        Ok(true)
    }
}
