use std::io::{self, Read, Write};

use serde::Deserialize;
use sha2::{Digest, Sha256};

const MAX_SETUP_SIZE: u64 = 512 * 1024 * 1024;

pub(super) fn allowed_delivery(url: &str) -> bool {
    url.starts_with("https://release-assets.githubusercontent.com/")
        || url.starts_with("https://objects.githubusercontent.com/")
}

#[derive(Clone, Debug)]
pub(super) struct Package {
    pub version: String,
    pub tag: String,
    pub id: u64,
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Deserialize)]
struct Entry {
    tag_name: String,
    draft: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    id: u64,
    name: String,
    state: String,
    size: u64,
    digest: Option<String>,
}

fn version(text: &str) -> Option<[u16; 3]> {
    let mut parts = text.split('.');
    let mut result = [0; 3];
    for number in &mut result {
        let part = parts.next()?;
        *number = part.parse().ok()?;
        if part != number.to_string() {
            return None;
        }
    }
    parts.next().is_none().then_some(result)
}

pub(super) fn select(json: &str, installed: &str) -> Result<Option<Package>, ()> {
    let installed = version(installed).ok_or(())?;
    let releases: Vec<Entry> = serde_json::from_str(json).map_err(|_| ())?;
    Ok(releases.into_iter().filter(|release| !release.draft).filter_map(|release| {
        let tag = release.tag_name;
        let label = tag.strip_prefix('v').unwrap_or(&tag);
        let target = version(label)?;
        if target <= installed {
            return None;
        }
        let name = format!("Path-Rebuilt-Preview-Setup-{label}.exe");
        let mut matched = release.assets.into_iter().filter(|asset| asset.name == name);
        let asset = matched.next()?;
        if matched.next().is_some() || asset.state != "uploaded" || asset.id == 0 || !(1..=MAX_SETUP_SIZE).contains(&asset.size) {
            return None;
        }
        let digest = asset.digest.as_deref()?.strip_prefix("sha256:")?;
        if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        Some((target, Package {
            version: label.to_string(),
            tag,
            id: asset.id,
            name,
            size: asset.size,
            sha256: digest.to_ascii_lowercase(),
        }))
    }).max_by_key(|(target, _)| *target).map(|(_, package)| package))
}

/// Bytes may be streamed to a staging file, which can only become a setup after this succeeds.
pub(super) fn copy_verified(
    mut source: impl Read,
    mut destination: impl Write,
    size: u64,
    sha256: &str,
    mut progress: impl FnMut(u8),
) -> io::Result<()> {
    let mut hash = Sha256::new();
    let mut total = 0;
    let mut reported = 0;
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = source.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        total += count as u64;
        if total > size {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        let bytes = &buffer[..count];
        hash.update(bytes);
        destination.write_all(bytes)?;
        let percent = (total.saturating_mul(100) / size).min(99) as u8;
        if percent != reported {
            reported = percent;
            progress(percent);
        }
    }
    if total != size || !format!("{:x}", hash.finalize()).eq_ignore_ascii_case(sha256) {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    destination.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn accepts_only_github_asset_delivery_origins() {
        assert!(allowed_delivery("https://release-assets.githubusercontent.com/file?signature=abc"));
        assert!(allowed_delivery("https://objects.githubusercontent.com/file"));
        assert!(!allowed_delivery("https://release-assets.githubusercontent.com.example.org/file"));
        assert!(!allowed_delivery("https://release-assets.githubusercontent.com@elsewhere.example/file"));
        assert!(!allowed_delivery("http://release-assets.githubusercontent.com/file"));
    }

    fn asset(version: &str, id: u64) -> serde_json::Value {
        json!({
            "id": id, "name": format!("Path-Rebuilt-Preview-Setup-{version}.exe"),
            "state": "uploaded", "size": 42, "digest": format!("sha256:{}", "ab".repeat(32)),
        })
    }

    fn release(version: &str, draft: bool, assets: Vec<serde_json::Value>) -> serde_json::Value {
        json!({"tag_name": format!("v{version}"), "draft": draft, "assets": assets})
    }

    #[test]
    fn selects_newest_published_compatible_program_by_numeric_version() {
        let feed = json!([
            release("0.3.8", false, vec![asset("0.3.8", 1)]),
            release("0.3.11", true, vec![asset("0.3.11", 2)]),
            release("0.3.10", false, vec![asset("0.3.10", 3)]),
            release("0.3.12", false, vec![asset("0.3.4", 4)]),
        ]);
        let selected = select(&feed.to_string(), "0.3.8").unwrap().unwrap();
        assert_eq!(selected.version, "0.3.10");
        assert_eq!(selected.id, 3);
        assert!(select(&feed.to_string(), "0.3.10").unwrap().is_none());
    }

    #[test]
    fn refuses_ambiguous_impostor_and_incomplete_assets() {
        let mut missing = asset("0.3.11", 2);
        missing["digest"] = serde_json::Value::Null;
        let mut huge = asset("0.3.10", 4);
        huge["size"] = json!(2_000_000_000u64);
        let feed = json!([
            release("0.3.11", false, vec![missing]),
            release("0.3.10", false, vec![huge]),
            release("0.3.9", false, vec![asset("0.3.9", 5), asset("0.3.9", 6)]),
            release("0.3.12/../../foo", false, vec![asset("0.3.12/../../foo", 7)]),
        ]);
        assert!(select(&feed.to_string(), "0.3.8").unwrap().is_none());
        assert!(select(&feed.to_string(), "0.3.8.9").is_err());
        assert!(select("{}", "0.3.8").is_err());
    }

    #[test]
    fn verifies_exact_size_and_hash_before_accepting_a_package() {
        let bytes = b"abc";
        let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let mut verified = Vec::new();
        copy_verified(&bytes[..], &mut verified, 3, digest, |_| {}).unwrap();
        assert_eq!(verified, bytes);
        assert!(copy_verified(&bytes[..], std::io::sink(), 2, digest, |_| {}).is_err());
        assert!(copy_verified(&bytes[..], std::io::sink(), 4, digest, |_| {}).is_err());
        assert!(copy_verified(&b"abd"[..], std::io::sink(), 3, digest, |_| {}).is_err());
    }
}
