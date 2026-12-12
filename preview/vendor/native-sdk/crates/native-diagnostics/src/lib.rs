//! Structured diagnostic events shared by native. applications.

pub use native_contracts::AppId;
use serde::Serialize;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    Ok,
    AccessDenied,
    NotFound,
    BadData,
    Conflict,
    Unsupported,
    Timeout,
    Cancelled,
    Failed,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    SettingsLoad,
    SettingsSave,
    SettingsMigrate,
    AppStart,
    Capture,
    Listing,
    Transfer,
    BridgeRequest,
    UpdateCheck,
    UpdateInstall,
}

/// Intentionally limited to typed fields. User content and filesystem paths are outside this model.
#[derive(Debug, Serialize)]
pub struct Event<'a> {
    component: &'a AppId,
    operation: Operation,
    code: Code,
    timestamp_unix_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    os_code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    elapsed_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    build: Option<[u32; 3]>,
}

impl<'a> Event<'a> {
    pub fn new(component: &'a AppId, operation: Operation, code: Code) -> Self {
        Self {
            component,
            operation,
            code,
            timestamp_unix_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |time| time.as_millis() as u64),
            os_code: None,
            elapsed_ms: None,
            build: None,
        }
    }

    pub fn with_os_code(mut self, code: i32) -> Self {
        self.os_code = Some(code);
        self
    }

    pub fn with_elapsed_ms(mut self, elapsed: u64) -> Self {
        self.elapsed_ms = Some(elapsed);
        self
    }

    pub fn with_build(mut self, version: [u32; 3]) -> Self {
        self.build = Some(version);
        self
    }
}

pub struct Journal {
    directory: PathBuf,
    max_bytes: u64,
}

impl Journal {
    pub fn new(directory: impl Into<PathBuf>, max_bytes: u64) -> io::Result<Self> {
        if !(512..=16 * 1024 * 1024).contains(&max_bytes) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid diagnostic log limit",
            ));
        }
        Ok(Self {
            directory: directory.into(),
            max_bytes,
        })
    }

    pub fn record(&self, event: &Event<'_>) -> io::Result<()> {
        let mut line = serde_json::to_vec(event)?;
        line.push(b'\n');
        let _lock = self.lock()?;
        let current = self.directory.join("diagnostics.jsonl");
        let previous = self.directory.join("diagnostics.previous.jsonl");
        let size = match fs::metadata(&current) {
            Ok(meta) => meta.len(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => 0,
            Err(error) => return Err(error),
        };
        if size.saturating_add(line.len() as u64) > self.max_bytes {
            fs::rename(&current, &previous)?;
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(current)?
            .write_all(&line)
    }

    pub fn export(&self) -> io::Result<Vec<u8>> {
        let _lock = self.lock()?;
        let mut export = Vec::new();
        for name in ["diagnostics.previous.jsonl", "diagnostics.jsonl"] {
            self.append_complete_lines(&self.directory.join(name), &mut export)?;
        }
        Ok(export)
    }

    fn append_complete_lines(&self, path: &Path, output: &mut Vec<u8>) -> io::Result<()> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        let mut bytes = Vec::new();
        file.take(self.max_bytes).read_to_end(&mut bytes)?;
        if let Some(end) = bytes.iter().rposition(|b| *b == b'\n') {
            output.extend_from_slice(&bytes[..=end]);
        }
        Ok(())
    }

    fn lock(&self) -> io::Result<File> {
        fs::create_dir_all(&self.directory)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.directory.join("diagnostics.lock"))?;
        fs2::FileExt::lock_exclusive(&file)?;
        Ok(file)
    }
}
