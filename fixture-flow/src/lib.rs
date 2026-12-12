//! Local queue, durable job records and single-writer transfer worker.
use native_contracts::{
    Action, ConflictPolicy as Policy, Request, Response, Status, TransferMode as Mode,
    flow::Progress,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
pub mod transfer;

pub fn clock() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, reason.to_owned())
}
pub fn uid() -> String {
    native_contracts::runtime::request("native.flow", Action::Hello {})
        .unwrap()
        .request_id
}
fn valid_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}
fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let tmp = path.with_extension(format!(
        "{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut f = File::create_new(&tmp)?;
    let result = (|| {
        f.write_all(&serde_json::to_vec(value)?)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Spec {
    pub sources: Vec<PathBuf>,
    pub destination: PathBuf,
    pub mode: Mode,
    pub conflict: Policy,
    pub sender: String,
}
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Job {
    pub id: String,
    pub spec: Spec,
    pub created: u64,
    pub state: String,
    pub message: String,
    pub bytes: u64,
    pub total: u64,
    pub completed: usize,
    pub skipped: usize,
    pub cursor: usize,
    pub current: String,
    pub speed: u64,
    pub files: usize,
    pub stage: Option<PathBuf>,
    pub target: Option<PathBuf>,
    pub choice: Option<Policy>,
    pub committed: u64,
    #[serde(default)]
    pub can_merge: bool,
    #[serde(default)]
    pub merge: bool,
    #[serde(default)]
    pub review: bool,
    #[serde(default)]
    pub archived: bool,
}
impl Job {
    pub fn progress(&self) -> Progress {
        Progress {
            operation_id: self.id.clone(),
            state: self.state.clone(),
            bytes: self.bytes,
            total: self.total,
            completed: self.completed,
            skipped: self.skipped,
        }
    }
    pub fn change(&mut self, state: &str, msg: &str) {
        self.state = state.into();
        self.message = msg.into();
        self.speed = 0;
    }
    pub fn terminal(&self) -> bool {
        self.archived || matches!(self.state.as_str(), "cancelled" | "done")
    }
}
#[derive(Clone)]
pub struct Queue(pub PathBuf);
impl Queue {
    pub fn open(root: PathBuf) -> io::Result<Self> {
        if !root.is_absolute() {
            return Err(invalid("Нужен абсолютный путь"));
        }
        for name in ["jobs", "status", "control"] {
            fs::create_dir_all(root.join(name))?;
        }
        Ok(Self(root))
    }
    pub fn current() -> io::Result<Self> {
        Self::open(native_contracts::flow::directory()?)
    }
    fn path(&self, dir: &str, id: &str) -> io::Result<PathBuf> {
        if !valid_id(id) {
            return Err(invalid("Некорректный номер операции"));
        }
        Ok(self.0.join(dir).join(format!("{id}.json")))
    }
    pub fn save(&self, j: &Job) -> io::Result<()> {
        write_json(&self.path("jobs", &j.id)?, j)?;
        write_json(&self.path("status", &j.id)?, &j.progress())
    }
    pub fn read(&self, id: &str) -> io::Result<Job> {
        let j: Job = serde_json::from_slice(&fs::read(self.path("jobs", id)?)?)?;
        if j.id != id || j.cursor > j.spec.sources.len() {
            return Err(invalid("Повреждена запись очереди"));
        }
        Ok(j)
    }
    /// Point launchers at one public snapshot. The private queue stays in Flow.
    pub fn publish_current(&self, jobs: &[Job], previous: &mut Option<String>) -> io::Result<()> {
        let active = jobs
            .iter()
            .filter(|j| !j.terminal())
            .min_by_key(|j| match j.state.as_str() {
                "running" | "verifying" | "scanning" => 0,
                "confirm" | "conflict" | "failed" => 1,
                "queued" => 2,
                _ => 3,
            });
        let id = active.map_or("", |j| j.id.as_str());
        if previous.as_deref() != Some(id) {
            write_json(&self.0.join("current.json"), &id)?;
            *previous = Some(id.to_owned());
        }
        Ok(())
    }
    pub fn list(&self) -> io::Result<Vec<Job>> {
        let mut jobs = vec![];
        for item in fs::read_dir(self.0.join("jobs"))? {
            let path = item?.path();
            if path.extension().is_some_and(|p| p == "json")
                && let Some(id) = path.file_stem().and_then(|s| s.to_str())
                && let Ok(job) = self.read(id)
            {
                jobs.push(job)
            }
        }
        jobs.sort_by(|a, b| a.created.cmp(&b.created).then(a.id.cmp(&b.id)));
        Ok(jobs)
    }
    pub fn submit(&self, id: String, spec: Spec) -> io::Result<Job> {
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.0.join("submit.lock"))?;
        lock.lock()?;
        if self.path("jobs", &id)?.try_exists()? {
            let j = self.read(&id)?;
            return if j.spec == spec {
                Ok(j)
            } else {
                Err(io::ErrorKind::AlreadyExists.into())
            };
        }
        if !(1..=4096).contains(&spec.sources.len())
            || spec
                .sources
                .iter()
                .chain([&spec.destination])
                .any(|p| !p.is_absolute() || p.to_str().is_none())
        {
            return Err(invalid("Проверьте пути к файлам и папке назначения"));
        }
        if spec.conflict == Policy::Replace {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let confirm = spec.mode == Mode::Move && spec.sender != "native.flow";
        let j = Job {
            id,
            spec,
            created: clock(),
            state: if confirm { "confirm" } else { "queued" }.into(),
            message: String::new(),
            bytes: 0,
            total: 0,
            completed: 0,
            skipped: 0,
            cursor: 0,
            current: String::new(),
            speed: 0,
            files: 0,
            stage: None,
            target: None,
            choice: None,
            committed: 0,
            can_merge: false,
            merge: false,
            review: false,
            archived: false,
        };
        self.save(&j)?;
        Ok(j)
    }
    pub fn control(&self, id: &str, cmd: &str) -> io::Result<()> {
        let j = self.read(id)?;
        let allowed = match cmd {
            "archive" => j.review && !j.archived && j.state == "failed",
            "merge" => j.can_merge && j.state == "conflict",
            "cancel" => !j.terminal() && !j.review && j.state != "finishing",
            "pause" => matches!(
                j.state.as_str(),
                "running" | "queued" | "verifying" | "scanning"
            ),
            "resume" => !j.review && matches!(j.state.as_str(), "paused" | "failed" | "confirm"),
            "keep" | "skip" => j.state == "conflict",
            _ => false,
        };
        if !allowed {
            return Err(invalid("Действие недоступно"));
        }
        write_json(&self.path("control", id)?, &cmd)
    }
    fn take(&self, id: &str) -> io::Result<Option<String>> {
        let path = self.path("control", id)?;
        let cmd = match fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        fs::remove_file(path)?;
        Ok(Some(cmd))
    }
    pub fn limit(&self) -> u64 {
        fs::read(self.0.join("speed.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn set_limit(&self, n: u64) -> io::Result<()> {
        if n > 1024 {
            return Err(invalid("Допустимо от 0 до 1024 МБ/с"));
        }
        write_json(&self.0.join("speed.json"), &n)
    }
    pub fn clear_history(&self) -> io::Result<()> {
        for j in self.list()?.iter().filter(|j| j.terminal()) {
            for dir in ["jobs", "status", "control"] {
                let _ = fs::remove_file(self.path(dir, &j.id)?);
            }
        }
        Ok(())
    }
    pub fn recover(&self) -> io::Result<()> {
        for mut j in self.list()? {
            if j.state == "finishing" {
                j.review = true;
                j.change("failed","Работа прервалась на этапе завершения. Проверьте обе папки перед повторной передачей.");
                self.save(&j)?;
            } else if matches!(j.state.as_str(), "running" | "verifying" | "scanning") {
                j.change(
                    "paused",
                    "Операция прервана. Можно продолжить после проверки данных.",
                );
                self.save(&j)?;
            }
        }
        Ok(())
    }
    pub fn handle(&self, request: &Request) -> Response<Progress> {
        let result = (|| -> io::Result<_> {
            let sender = request.sender.as_str();
            let catalog = native_contracts::runtime::Catalog::current()?;
            if !catalog.enabled("native.flow")
                || !catalog.enabled(sender)
                || sender == "native.flow"
            {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            match &request.action {
                Action::TransferSubmit {
                    operation_id,
                    sources,
                    destination,
                    mode,
                    conflict,
                } => {
                    let job = self.submit(
                        operation_id.clone(),
                        Spec {
                            sources: sources.iter().map(PathBuf::from).collect(),
                            destination: destination.into(),
                            mode: *mode,
                            conflict: *conflict,
                            sender: sender.into(),
                        },
                    )?;
                    Ok((Status::Accepted, job.progress()))
                }
                Action::TransferStatus { operation_id } => {
                    Ok((Status::Ok, self.read(operation_id)?.progress()))
                }
                Action::TransferCancel { operation_id } => {
                    let j = self.read(operation_id)?;
                    if j.spec.sender != sender && sender != "native.hub" && sender != "native.run" {
                        return Err(io::ErrorKind::PermissionDenied.into());
                    }
                    if !j.terminal() {
                        self.control(operation_id, "cancel")?
                    }
                    Ok((Status::Accepted, j.progress()))
                }
                _ => Err(io::ErrorKind::Unsupported.into()),
            }
        })();
        let (status, result) = match result {
            Ok((s, j)) => (s, Some(j)),
            Err(e) => (
                match e.kind() {
                    io::ErrorKind::PermissionDenied => Status::Denied,
                    io::ErrorKind::AlreadyExists => Status::Conflict,
                    io::ErrorKind::InvalidInput => Status::InvalidArguments,
                    io::ErrorKind::Unsupported => Status::Unsupported,
                    _ => Status::Unavailable,
                },
                None,
            ),
        };
        Response {
            request_id: request.request_id.clone(),
            status,
            result,
        }
    }
}

/// Explorer and drag/drop prepare a draft. Only the user's Submit starts a job.
#[derive(Serialize, Deserialize)]
pub struct Offer {
    pub sources: Vec<PathBuf>,
    pub destination: Option<PathBuf>,
    pub id: String,
}
impl Queue {
    pub fn offer(&self, sources: Vec<PathBuf>, destination: Option<PathBuf>) -> io::Result<()> {
        if !(1..=4096).contains(&sources.len())
            || sources
                .iter()
                .chain(destination.iter())
                .any(|p| !p.is_absolute() || p.to_str().is_none())
            || destination.as_ref().is_some_and(|p| !p.is_dir())
        {
            return Err(invalid("Проверьте выделенные объекты и папку назначения"));
        }
        let id = uid();
        let inbox = self.0.join("inbox");
        fs::create_dir_all(&inbox)?;
        write_json(
            &inbox.join(format!("{}-{id}.json", clock())),
            &Offer {
                sources,
                destination,
                id,
            },
        )
    }
    pub fn next_offer(&self) -> io::Result<Option<Offer>> {
        let dir = self.0.join("inbox");
        if !dir.try_exists()? {
            return Ok(None);
        }
        let mut files = fs::read_dir(dir)?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
            .collect::<Vec<_>>();
        files.sort();
        for path in files {
            let file = File::open(&path)?;
            let offer = serde_json::from_reader::<_, Offer>(file);
            fs::remove_file(path)?;
            if let Ok(offer) = offer {
                return Ok(Some(offer));
            }
        }
        Ok(None)
    }
}
