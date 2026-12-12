mod signature;

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    process::Command,
    time::Duration,
};

pub const REPOSITORY: &str = "https://github.com/native-rs/path";
pub const RELEASES: &str = "https://github.com/native-rs/path/releases";
const API: &str = "https://api.github.com/repos/native-rs/path/releases";
const MAX_SETUP: u64 = 120 * 1024 * 1024;
const MAX_METADATA: u64 = 1024 * 1024;

pub enum State {
    Idle,
    Checking,
    Current,
    Available(Release),
    Downloading,
    Error(String),
}

#[derive(Clone)]
pub struct Release {
    pub version: String,
    asset: Asset,
}

#[derive(Deserialize)]
struct Metadata {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Clone, Deserialize)]
struct Asset {
    id: u64,
    name: String,
    state: String,
    size: u64,
    digest: Option<String>,
}

pub fn check() -> Result<State, String> {
    let response = get(
        &format!("{API}/latest"),
        "application/vnd.github+json",
        Duration::from_secs(8),
    );
    let response = match response {
        Err(ureq::Error::StatusCode(401 | 403)) if release_token().is_none() => {
            return Err("Для закрытых выпусков нужен доступ GitHub (PATH_RELEASE_TOKEN).".into());
        }
        Err(ureq::Error::StatusCode(404)) => {
            return Err("Выпусков пока нет или GitHub не дал доступ.".into());
        }
        Err(error) => return Err(format!("GitHub недоступен ({error})")),
        Ok(response) => response,
    };
    let mut body = Vec::new();
    response
        .into_body()
        .into_reader()
        .take(MAX_METADATA + 1)
        .read_to_end(&mut body)
        .map_err(|_| "Не удалось прочитать данные выпуска.".to_string())?;
    if body.len() as u64 > MAX_METADATA {
        return Err("GitHub вернул слишком большой ответ.".into());
    }
    let metadata: Metadata = serde_json::from_slice(&body)
        .map_err(|_| "Не удалось разобрать данные выпуска.".to_string())?;
    select(metadata)
}

fn select(metadata: Metadata) -> Result<State, String> {
    let version = metadata.tag_name.strip_prefix('v').unwrap_or("");
    let current = numeric_version(env!("CARGO_PKG_VERSION")).expect("numeric package version");
    let version_parts =
        numeric_version(version).ok_or_else(|| "У выпуска неверный номер версии.".to_string())?;
    if metadata.draft || metadata.prerelease || version_parts <= current {
        return Ok(State::Current);
    }
    let expected = format!("Path-Setup-{version}.exe");
    let asset = metadata
        .assets
        .into_iter()
        .find(|asset| {
            asset.name == expected
                && asset.state == "uploaded"
                && (1..=MAX_SETUP).contains(&asset.size)
                && digest(asset).is_some()
        })
        .ok_or_else(|| "В выпуске нет проверяемого установщика для Windows.".to_string())?;
    Ok(State::Available(Release {
        version: version.into(),
        asset,
    }))
}

pub fn download_and_run(release: &Release) -> Result<(), String> {
    let asset = &release.asset;
    let exe = std::env::current_exe()
        .map_err(|error| format!("Не удалось определить путь к установленному Path ({error})."))?;
    let publisher = signature::trusted_publisher(&exe).map_err(|code| {
        format!("Windows не подтвердила подпись установленного Path (0x{code:08X}).")
    })?;
    let expected_version = numeric_version(&release.version)
        .ok_or_else(|| "У выпуска неверный номер версии.".to_string())?;
    let response = get(
        &format!("{API}/assets/{}", asset.id),
        "application/octet-stream",
        Duration::from_secs(120),
    )
    .map_err(|error| format!("Не удалось скачать установщик ({error})"))?;
    let file = tempfile::Builder::new()
        .prefix("native-path-update-")
        .suffix(".exe")
        .tempfile()
        .map_err(|error| format!("Не удалось создать файл установщика ({error})"))?;
    let (mut output, path) = file.into_parts();
    write_verified_payload(asset, response.into_body().into_reader(), &mut output)?;
    output
        .sync_all()
        .map_err(|_| "Не удалось сохранить установщик.".to_string())?;
    drop(output);
    signature::verify_setup(&path, expected_version, &publisher)?;
    Command::new(&path)
        .spawn()
        .map_err(|error| format!("Не удалось запустить установщик ({error})"))?;
    path.keep()
        .map_err(|_| "Не удалось сохранить установщик.".to_string())?;
    Ok(())
}

fn write_verified_payload(
    asset: &Asset,
    reader: impl Read,
    mut output: impl Write,
) -> Result<(), String> {
    let hash = digest(asset).ok_or_else(|| "У установщика отсутствует SHA-256.".to_string())?;
    if !(1..=MAX_SETUP).contains(&asset.size) {
        return Err("Размер установщика выходит за допустимые пределы.".into());
    }
    let mut reader = reader.take(asset.size + 1);
    let mut buffer = [0; 64 * 1024];
    let mut written = 0u64;
    let mut hasher = Sha256::new();
    loop {
        let n = reader
            .read(&mut buffer)
            .map_err(|_| "Загрузка прервалась.".to_string())?;
        if n == 0 {
            break;
        }
        written += n as u64;
        if written > asset.size {
            break;
        }
        hasher.update(&buffer[..n]);
        output
            .write_all(&buffer[..n])
            .map_err(|_| "Не удалось записать установщик.".to_string())?;
    }
    if written != asset.size {
        return Err("Размер загруженного установщика не совпал с размером из выпуска.".into());
    }
    if !format!("{:x}", hasher.finalize()).eq_ignore_ascii_case(hash) {
        return Err("Установщик не прошёл проверку SHA-256.".into());
    }
    Ok(())
}

fn get(
    url: &str,
    accept: &str,
    timeout: Duration,
) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .https_only(true)
        .build()
        .into();
    let mut request = agent
        .get(url)
        .header("User-Agent", "native-path")
        .header("Accept", accept);
    if let Some(token) = release_token() {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    request.call()
}

fn release_token() -> Option<String> {
    std::env::var("PATH_RELEASE_TOKEN").ok().filter(|token| {
        !token.is_empty()
            && token
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    })
}

fn digest(asset: &Asset) -> Option<&str> {
    let hash = asset.digest.as_deref()?.strip_prefix("sha256:")?;
    (hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(hash)
}

fn numeric_version(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.');
    let mut numbers = [0; 3];
    for number in &mut numbers {
        let part = parts.next()?;
        if part.is_empty()
            || !part.bytes().all(|byte| byte.is_ascii_digit())
            || (part.len() > 1 && part.starts_with('0'))
        {
            return None;
        }
        *number = part.parse().ok()?;
    }
    parts.next().is_none().then_some(numbers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updater_accepts_only_newer_numeric_releases_with_a_verified_setup() {
        let metadata = |tag: &str, digest: Option<String>| Metadata {
            tag_name: tag.into(),
            draft: false,
            prerelease: false,
            assets: vec![Asset {
                id: 2,
                name: format!("Path-Setup-{}.exe", tag.trim_start_matches('v')),
                state: "uploaded".into(),
                size: 1024,
                digest,
            }],
        };
        let digest = || Some(format!("sha256:{}", "a".repeat(64)));
        assert!(matches!(
            select(metadata("v99.1.0", digest())),
            Ok(State::Available(_))
        ));
        assert!(matches!(
            select(metadata("v0.1.0", digest())),
            Ok(State::Current)
        ));
        assert!(select(metadata("v99.1.0-preview", digest())).is_err());
        assert!(select(metadata("v99.1.0", None)).is_err());
    }

    #[test]
    fn update_payload_must_have_the_expected_contents_and_length() {
        let payload = vec![0x4bu8; 128 * 1024 + 17];
        let asset = Asset {
            id: 2,
            name: "Path-Setup-99.1.0.exe".into(),
            state: "uploaded".into(),
            size: payload.len() as u64,
            digest: Some(format!("sha256:{:x}", Sha256::digest(&payload))),
        };
        let mut saved = Vec::new();
        write_verified_payload(&asset, &payload[..], &mut saved).unwrap();
        assert_eq!(saved, payload);
        assert!(
            write_verified_payload(&asset, &payload[..payload.len() - 1], &mut Vec::new()).is_err()
        );
        let mut corrupt = payload.clone();
        corrupt[70_000] ^= 0x11;
        assert!(write_verified_payload(&asset, &corrupt[..], &mut Vec::new()).is_err());
        corrupt = payload;
        corrupt.push(0);
        let mut output = Vec::new();
        assert!(write_verified_payload(&asset, &corrupt[..], &mut output).is_err());
        assert!(output.len() as u64 <= asset.size);
    }

    #[test]
    #[ignore = "requires PATH_TEST_UPDATE_INSTALLER and its .sha256 file"]
    fn stages_the_built_installer_and_refuses_it_without_authenticode() {
        let source =
            std::path::PathBuf::from(std::env::var_os("PATH_TEST_UPDATE_INSTALLER").unwrap());
        let checksum_path = source.with_extension("exe.sha256");
        let checksum = std::fs::read_to_string(checksum_path).unwrap();
        let hash = checksum.split_whitespace().next().unwrap();
        let asset = Asset {
            id: 2,
            name: source.file_name().unwrap().to_string_lossy().into_owned(),
            state: "uploaded".into(),
            size: std::fs::metadata(&source).unwrap().len(),
            digest: Some(format!("sha256:{hash}")),
        };
        let work = tempfile::tempdir().unwrap();
        let staged = work.path().join("Path-Setup.exe");
        let mut output = std::fs::File::create(&staged).unwrap();
        write_verified_payload(&asset, std::fs::File::open(&source).unwrap(), &mut output).unwrap();
        drop(output);
        assert_eq!(
            std::fs::read(&source).unwrap(),
            std::fs::read(&staged).unwrap()
        );
        let version = numeric_version(env!("CARGO_PKG_VERSION")).unwrap();
        let error = signature::verify_setup(&staged, version, b"").unwrap_err();
        assert!(error.contains("подпись установщика"), "{error}");
    }
}
