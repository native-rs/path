//! Verification and selection of native. release artifacts.

use ed25519_dalek::{Signature, VerifyingKey};
use native_contracts::AppId;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    io::{self, Read},
};
use url::Url;

const MAX_CATALOG: usize = 1024 * 1024;
const MAX_ARTIFACT: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("release catalog exceeds the size limit")]
    CatalogSize,
    #[error("invalid release catalog signature")]
    Signature,
    #[error("invalid release catalog JSON")]
    InvalidJson(#[from] serde_json::Error),
    #[error("unsupported release catalog schema")]
    UnsupportedSchema,
    #[error("release catalog validity interval is invalid")]
    Validity,
    #[error("release catalog has expired")]
    Expired,
    #[error("invalid release entry")]
    InvalidRelease,
    #[error("the package size differs from the signed catalog")]
    ArtifactSize,
    #[error("the package SHA-256 differs from the signed catalog")]
    ArtifactHash,
    #[error("unable to read the package")]
    Io(#[from] io::Error),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    Stable,
    Preview,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Architecture {
    X64,
    Arm64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Default, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactKind {
    #[default]
    SetupExe,
    Msi,
}

#[derive(Clone, Copy, Debug)]
pub struct WindowsTarget {
    pub architecture: Architecture,
    pub build: u32,
}

impl WindowsTarget {
    pub const fn x64(build: u32) -> Self {
        Self {
            architecture: Architecture::X64,
            build,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct Artifact {
    app_id: AppId,
    version: Version,
    channel: Channel,
    architecture: Architecture,
    minimum_build: u32,
    #[serde(default)]
    kind: ArtifactKind,
    url: String,
    size: u64,
    sha256: String,
    publisher: String,
    notes: String,
}

#[derive(Debug, Deserialize)]
struct Catalog {
    schema_version: u32,
    issued_at: u64,
    expires_at: u64,
    releases: Vec<Artifact>,
}

/// A catalog authenticated using a trusted public key supplied by the caller.
pub struct VerifiedCatalog(Catalog);

impl VerifiedCatalog {
    pub fn parse(
        bytes: &[u8],
        signature: &[u8; 64],
        public_key: &[u8; 32],
        now: u64,
    ) -> Result<Self, Error> {
        if bytes.is_empty() || bytes.len() > MAX_CATALOG {
            return Err(Error::CatalogSize);
        }
        let public_key = VerifyingKey::from_bytes(public_key).map_err(|_| Error::Signature)?;
        public_key
            .verify_strict(bytes, &Signature::from_bytes(signature))
            .map_err(|_| Error::Signature)?;
        let catalog: Catalog = serde_json::from_slice(bytes)?;
        if catalog.schema_version != 1 {
            return Err(Error::UnsupportedSchema);
        }
        if catalog.issued_at >= catalog.expires_at || now < catalog.issued_at {
            return Err(Error::Validity);
        }
        let mut keys = HashSet::with_capacity(catalog.releases.len());
        for release in &catalog.releases {
            if !release.is_valid()
                || !keys.insert((
                    &release.app_id,
                    &release.version,
                    release.channel,
                    release.architecture,
                    release.kind,
                ))
            {
                return Err(Error::InvalidRelease);
            }
        }
        Ok(Self(catalog))
    }

    /// An expired authenticated catalog can still be displayed by an offline client.
    pub fn entries(&self) -> impl Iterator<Item = &Artifact> {
        self.0.releases.iter()
    }

    pub fn update(
        &self,
        app: &str,
        current: &Version,
        channel: Channel,
        target: WindowsTarget,
        now: u64,
    ) -> Result<Option<&Artifact>, Error> {
        self.update_for_kind(app, current, channel, target, ArtifactKind::SetupExe, now)
    }

    pub fn update_for_kind(
        &self,
        app: &str,
        current: &Version,
        channel: Channel,
        target: WindowsTarget,
        kind: ArtifactKind,
        now: u64,
    ) -> Result<Option<&Artifact>, Error> {
        if now >= self.0.expires_at {
            return Err(Error::Expired);
        }
        if now < self.0.issued_at {
            return Err(Error::Validity);
        }
        Ok(self
            .entries()
            .filter(|release| {
                release.app_id.as_str() == app
                    && release.channel == channel
                    && release.architecture == target.architecture
                    && release.kind == kind
                    && release.minimum_build <= target.build
                    && release.version.cmp_precedence(current).is_gt()
            })
            .max_by(|a, b| a.version.cmp_precedence(&b.version)))
    }
}

impl Artifact {
    pub fn app_id(&self) -> &AppId {
        &self.app_id
    }
    pub fn version(&self) -> &Version {
        &self.version
    }
    pub fn channel(&self) -> Channel {
        self.channel
    }
    pub fn minimum_build(&self) -> u32 {
        self.minimum_build
    }
    pub fn kind(&self) -> ArtifactKind {
        self.kind
    }
    pub fn url(&self) -> &str {
        &self.url
    }
    pub fn publisher(&self) -> &str {
        &self.publisher
    }
    pub fn notes_url(&self) -> &str {
        &self.notes
    }
    pub fn size(&self) -> u64 {
        self.size
    }

    /// Verifies catalog length and SHA-256. The installation caller checks the platform signer.
    pub fn verify_bytes(&self, mut source: impl Read) -> Result<(), Error> {
        let mut sha = Sha256::new();
        let mut count = 0u64;
        let mut buffer = [0; 64 * 1024];
        loop {
            let len = source.read(&mut buffer)?;
            if len == 0 {
                break;
            }
            count += len as u64;
            if count > self.size {
                return Err(Error::ArtifactSize);
            }
            sha.update(&buffer[..len]);
        }
        if count != self.size {
            return Err(Error::ArtifactSize);
        }
        if !format!("{:x}", sha.finalize()).eq_ignore_ascii_case(&self.sha256) {
            return Err(Error::ArtifactHash);
        }
        Ok(())
    }

    fn is_valid(&self) -> bool {
        self.minimum_build > 0
            && (1..=MAX_ARTIFACT).contains(&self.size)
            && (self.channel != Channel::Stable || self.version.pre.is_empty())
            && self.version.build.is_empty()
            && self.sha256.len() == 64
            && self.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            && !self.publisher.trim().is_empty()
            && self.publisher.len() <= 256
            && !self.publisher.chars().any(char::is_control)
            && secure_url(&self.url)
            && secure_url(&self.notes)
    }
}

fn secure_url(raw: &str) -> bool {
    if raw.len() > 4096 || raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    Url::parse(raw).is_ok_and(|url| {
        url.scheme() == "https"
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
    })
}
