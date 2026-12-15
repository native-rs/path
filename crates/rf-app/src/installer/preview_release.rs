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
    name: Option<String>,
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

pub(super) const EMPTY_FEED: &str = "No published Path releases";
pub(super) const NO_PACKAGE: &str = "No compatible setup for a newer Path release";
pub(super) const FEED_ERROR: &str = "Path release feed unavailable";
pub(super) const ACCESS_ERROR: &str = "Cannot access Path releases";
pub(super) const LIMIT_ERROR: &str = "GitHub release request limit reached";

pub(super) fn has_next_page(link: &str) -> bool {
    link.split(',').any(|entry| entry.split(';').skip(1).any(|param| param.trim() == r#"rel="next""#))
}

pub(super) fn response_error(status: u16, remaining: Option<&str>, retry_after: bool) -> Option<&'static str> {
    match status {
        200 => None,
        429 => Some(LIMIT_ERROR),
        403 if remaining == Some("0") || retry_after => Some(LIMIT_ERROR),
        401 | 403 | 404 => Some(ACCESS_ERROR),
        _ => Some(FEED_ERROR),
    }
}

pub(super) struct Feed {
    installed: [u16; 3],
    newest: Option<[u16; 3]>,
    candidate: Option<([u16; 3], Package)>,
}

impl Feed {
    pub fn new(installed: &str) -> Result<Self, &'static str> {
        Ok(Self { installed: version(installed).ok_or(FEED_ERROR)?, newest: None, candidate: None })
    }

    pub fn read_page(&mut self, json: &str) -> Result<(), &'static str> {
        let releases: Vec<Entry> = serde_json::from_str(json).map_err(|_| FEED_ERROR)?;
        for entry in releases.into_iter().filter(|entry| !entry.draft) {
            let label = entry.tag_name.strip_prefix('v').unwrap_or(&entry.tag_name);
            let Some(target) = version(label) else { continue };
            let setup = format!("Path-Rebuilt-Preview-Setup-{label}.exe");
            // Hub's lightweight Path shares this repository and its numeric version tags.
            if !entry.name.as_deref().is_some_and(|name| name.starts_with("Path Rebuilt "))
                && !entry.assets.iter().any(|asset| asset.name == setup)
            {
                continue;
            }
            self.newest = self.newest.max(Some(target));
            if target <= self.installed || self.candidate.as_ref().is_some_and(|(best, _)| target <= *best) {
                continue;
            }
            if let Some(package) = entry.package(setup) {
                self.candidate = Some((target, package));
            }
        }
        Ok(())
    }

    pub fn finish(self) -> Result<Option<Package>, &'static str> {
        if let Some((_, package)) = self.candidate {
            return Ok(Some(package));
        }
        if self.newest.ok_or(EMPTY_FEED)? > self.installed {
            return Err(NO_PACKAGE);
        }
        Ok(None)
    }
}

impl Entry {
    fn package(self, name: String) -> Option<Package> {
        let tag = self.tag_name;
        let label = tag.strip_prefix('v').unwrap_or(&tag);
        let mut matched = self.assets.into_iter().filter(|asset| asset.name == name);
        let asset = matched.next()?;
        if matched.next().is_some() || asset.state != "uploaded" || asset.id == 0 || !(1..=MAX_SETUP_SIZE).contains(&asset.size) {
            return None;
        }
        let digest = asset.digest.as_deref()?.strip_prefix("sha256:")?;
        if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        Some(Package {
            version: label.to_string(), tag, id: asset.id, name, size: asset.size, sha256: digest.to_ascii_lowercase(),
        })
    }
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

    fn select(json: &str, installed: &str) -> Result<Option<Package>, &'static str> {
        let mut feed = Feed::new(installed)?;
        feed.read_page(json)?;
        feed.finish()
    }

    #[test]
    fn distinguishes_no_publications_from_an_up_to_date_installation() {
        assert_eq!(select("[]", "0.3.8").unwrap_err(), EMPTY_FEED);
        let draft = json!([release("0.3.10", true, vec![])]);
        assert_eq!(select(&draft.to_string(), "0.3.8").unwrap_err(), EMPTY_FEED);
        let old = json!([release("0.3.7", false, vec![])]);
        assert!(select(&old.to_string(), "0.3.8").unwrap().is_none());
    }

    #[test]
    fn only_a_next_link_advances_pagination() {
        assert!(has_next_page(r#"<https://api.github.com/releases?page=2>; rel="next", <https://api.github.com/releases?page=5>; rel="last""#));
        assert!(!has_next_page(r#"<https://api.github.com/releases?page=1>; rel="prev""#));
        assert!(!has_next_page(""));
    }

    #[test]
    fn later_pages_can_supply_a_compatible_setup() {
        let mut feed = Feed::new("0.3.8").unwrap();
        feed.read_page(&json!([release("0.3.9", false, vec![])]).to_string()).unwrap();
        feed.read_page(&json!([release("0.3.10", false, vec![asset("0.3.10", 2)])]).to_string()).unwrap();
        assert_eq!(feed.finish().unwrap().unwrap().id, 2);
    }

    #[test]
    fn distinguishes_access_rate_limits_and_server_errors() {
        assert_eq!(response_error(200, Some("0"), false), None);
        for code in [401, 403, 404] {
            assert_eq!(response_error(code, None, false), Some(ACCESS_ERROR));
        }
        assert_eq!(response_error(403, Some("0"), false), Some(LIMIT_ERROR));
        assert_eq!(response_error(403, Some("30"), true), Some(LIMIT_ERROR));
        assert_eq!(response_error(429, None, false), Some(LIMIT_ERROR));
        assert_eq!(response_error(503, None, false), Some(FEED_ERROR));
    }

    fn asset(version: &str, id: u64) -> serde_json::Value {
        json!({
            "id": id, "name": format!("Path-Rebuilt-Preview-Setup-{version}.exe"),
            "state": "uploaded", "size": 42, "digest": format!("sha256:{}", "ab".repeat(32)),
        })
    }

    fn release(version: &str, draft: bool, assets: Vec<serde_json::Value>) -> serde_json::Value {
        json!({"tag_name": format!("v{version}"), "name": format!("Path Rebuilt {version} Preview"), "draft": draft, "assets": assets})
    }

    #[test]
    fn lightweight_releases_do_not_determine_rebuilt_update_status() {
        let mut light = release("0.3.15", false, vec![asset("0.3.15", 1)]);
        light["name"] = json!("Path 0.3.15 Preview");
        light["assets"][0]["name"] = json!("Path-Preview-Setup-0.3.15-x64.exe");
        let only_light = json!([light]).to_string();
        for installed in ["0.3.1", "0.3.15", "0.3.60"] {
            assert_eq!(select(&only_light, installed).unwrap_err(), EMPTY_FEED);
        }
        let mut rebuilt = release("0.3.10", false, vec![asset("0.3.10", 2)]);
        rebuilt["name"] = serde_json::Value::Null;
        let both = json!([light, rebuilt]).to_string();
        assert_eq!(select(&both, "0.3.8").unwrap().unwrap().id, 2);
        assert!(select(&both, "0.3.10").unwrap().is_none());
        let incomplete = json!([light, release("0.3.12", false, vec![])]).to_string();
        assert_eq!(select(&incomplete, "0.3.10").unwrap_err(), NO_PACKAGE);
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
        assert_eq!(select(&feed.to_string(), "0.3.10").unwrap_err(), NO_PACKAGE);
    }

    #[test]
    fn previous_path_accepts_the_same_installer_in_a_regular_release() {
        let mut current = release("0.3.71", false, vec![asset("0.3.71", 71)]);
        current["name"] = json!("Path 0.3.71");
        current["prerelease"] = json!(false);
        let mut previous = release("0.3.70", false, vec![asset("0.3.70", 70)]);
        previous["prerelease"] = json!(true);
        let selected = select(&json!([previous, current]).to_string(), "0.3.70").unwrap().unwrap();
        assert_eq!(selected.version, "0.3.71");
        assert_eq!(selected.name, "Path-Rebuilt-Preview-Setup-0.3.71.exe");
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
        assert_eq!(select(&feed.to_string(), "0.3.8").unwrap_err(), NO_PACKAGE);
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
