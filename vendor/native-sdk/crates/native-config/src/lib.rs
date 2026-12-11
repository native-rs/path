//! Shared settings persistence.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    marker::PhantomData,
    path::{Path, PathBuf},
};

const MAX_FILE: u64 = 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("settings I/O failed")]
    Io(#[from] io::Error),
    #[error("invalid settings JSON")]
    InvalidJson(#[from] serde_json::Error),
    #[error("settings file exceeds the size limit")]
    TooLarge,
    #[error("settings are for a different application")]
    WrongApp,
    #[error("settings schema {0} is newer than supported")]
    FutureVersion(u32),
    #[error("settings migration failed: {0}")]
    Migration(&'static str),
    #[error("settings validation failed: {0}")]
    InvalidValue(&'static str),
    #[error("settings changed since they were loaded")]
    Conflict,
}

impl Error {
    pub fn into_io(self) -> io::Error {
        match self {
            Self::Io(error) => error,
            Self::Conflict => io::Error::other(self),
            other => io::Error::new(io::ErrorKind::InvalidData, other),
        }
    }
}

/// Flat JSON settings for existing applications whose old builds still read the file.
pub struct JsonFile {
    path: PathBuf,
}

impl JsonFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn load<T: DeserializeOwned>(&self) -> Result<Option<T>, Error> {
        read_bytes(&self.path)?
            .map(|bytes| serde_json::from_slice(&bytes).map_err(Error::from))
            .transpose()
    }

    pub fn save<T: Serialize + DeserializeOwned>(&self, value: &T) -> Result<(), Error> {
        let _lock = lock(&self.path)?;
        if let Some(previous) = read_bytes(&self.path)? {
            serde_json::from_slice::<T>(&previous)?;
        }
        write_atomic(&self.path, &serde_json::to_vec_pretty(value)?)
    }
}

pub trait Schema: Serialize + DeserializeOwned {
    const APP_ID: &'static str;
    const VERSION: u32;

    /// Convert a single older version to the next version. Raw legacy JSON starts at zero.
    fn migrate(version: u32, settings: Value) -> Result<Value, &'static str>;

    fn validate(&self) -> Result<(), &'static str>;
}

#[derive(Debug)]
pub struct Snapshot<T> {
    pub value: T,
    pub revision: u64,
}

pub struct VersionedFile<T> {
    path: PathBuf,
    schema: PhantomData<T>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    app_id: String,
    schema_version: u32,
    revision: u64,
    settings: Value,
}

impl<T: Schema> VersionedFile<T> {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            schema: PhantomData,
        }
    }

    pub fn backup_path(&self) -> PathBuf {
        companion(&self.path, ".backup")
    }

    pub fn load(&self) -> Result<Option<Snapshot<T>>, Error> {
        read_bytes(&self.path)?
            .map(|bytes| Self::decode(&bytes).map(|(snapshot, _)| snapshot))
            .transpose()
    }

    /// Pass None to create a settings file or the observed revision to update it.
    pub fn save(&self, value: &T, expected: Option<u64>) -> Result<u64, Error> {
        value.validate().map_err(Error::InvalidValue)?;
        let _lock = lock(&self.path)?;
        let bytes = read_bytes(&self.path)?;
        let previous = bytes.as_deref().map(Self::decode).transpose()?;
        let actual = previous.as_ref().map(|(snapshot, _)| snapshot.revision);
        if actual != expected {
            return Err(Error::Conflict);
        }
        let revision = actual.unwrap_or(0).checked_add(1).ok_or(Error::Conflict)?;
        let envelope = Envelope {
            app_id: T::APP_ID.into(),
            schema_version: T::VERSION,
            revision,
            settings: serde_json::to_value(value)?,
        };
        let output = serde_json::to_vec_pretty(&envelope)?;
        if let (Some((_, true)), Some(original)) = (previous, bytes) {
            write_atomic(&self.backup_path(), &original)?;
        }
        write_atomic(&self.path, &output)?;
        Ok(revision)
    }

    fn decode(bytes: &[u8]) -> Result<(Snapshot<T>, bool), Error> {
        let document: Value = serde_json::from_slice(bytes)?;
        let (version, revision, mut settings) = if document.get("schema_version").is_some() {
            if let Some(version) = document["schema_version"]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
            {
                if version > T::VERSION {
                    return Err(Error::FutureVersion(version));
                }
            }
            let envelope: Envelope = serde_json::from_value(document)?;
            if envelope.app_id != T::APP_ID {
                return Err(Error::WrongApp);
            }
            (
                envelope.schema_version,
                envelope.revision,
                envelope.settings,
            )
        } else {
            (0, 0, document)
        };
        for from in version..T::VERSION {
            settings = T::migrate(from, settings).map_err(Error::Migration)?;
        }
        let value: T = serde_json::from_value(settings)?;
        value.validate().map_err(Error::InvalidValue)?;
        Ok((Snapshot { value, revision }, version < T::VERSION))
    }
}

fn companion(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path.as_os_str());
    name.push(suffix);
    PathBuf::from(name)
}

fn directory(path: &Path) -> &Path {
    path.parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn lock(path: &Path) -> Result<File, Error> {
    fs::create_dir_all(directory(path))?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(companion(path, ".lock"))?;
    fs2::FileExt::lock_exclusive(&file)?;
    Ok(file)
}

fn read_bytes(path: &Path) -> Result<Option<Vec<u8>>, Error> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(Error::TooLarge);
    }
    Ok(Some(bytes))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    if bytes.len() as u64 > MAX_FILE {
        return Err(Error::TooLarge);
    }
    let mut temp = tempfile::Builder::new()
        .prefix(".native-settings-")
        .tempfile_in(directory(path))?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    for _ in 0..3 {
        match temp.persist(path) {
            Ok(_) => return Ok(()),
            Err(error)
                if cfg!(windows) && matches!(error.error.raw_os_error(), Some(5 | 32 | 33)) =>
            {
                temp = error.file;
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(error) => return Err(error.error.into()),
        }
    }
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}
