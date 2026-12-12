use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gpui_kit::*;
use rf_core::{Entry, history::redact_credentials};
use rf_win::ftp::{self, FtpUrl};

use super::{Item, Summary, open, open_summary};
use crate::t;

fn item(url: &str, name: String, location: String, entry: Option<&Entry>) -> Item {
    Item {
        key: format!("ftp:{url}"),
        name,
        folder: entry.is_none_or(|e| e.is_dir()),
        type_label: entry.filter(|e| !e.is_dir()).map(crate::icons::type_label),
        network_kind: None,
        size: entry.filter(|e| !e.is_dir()).map(|e| e.size),
        location: Some(location),
        created: entry.map(|e| e.created_ms).filter(|&t| t != 0),
        modified: entry.map(|e| e.modified_ms).filter(|&t| t != 0),
        deleted: None,
    }
}

fn directory(url: &str) -> Item {
    let name = FtpUrl::parse(url).map(|u| {
        u.path.rsplit('/').find(|s| !s.is_empty()).map(str::to_owned).unwrap_or(u.host)
    }).unwrap_or_else(|| url.to_owned());
    item(url, name, url.to_owned(), None)
}

/// The open FTP tab already has these facts. Opening Properties must work offline too.
pub(crate) fn open_directory<'a>(dir: &Path, entries: impl Iterator<Item = &'a Entry>, cx: &mut App) {
    let url = redact_credentials(&dir.to_string_lossy().replace('\\', "/"));
    let mut items: Vec<_> = entries.map(|e| {
        item(&ftp::child_url(&url, &e.name), e.name.to_string(), url.clone(), Some(e))
    }).collect();
    if items.is_empty() { items.push(directory(&url)); }
    open(items, true, cx);
}

/// Shortcuts and other views can supply a URL without a listing. Read each parent once,
/// off the UI thread, and never download the file to discover its properties.
pub(in crate::properties_view) fn open_paths(paths: Vec<PathBuf>, cx: &mut App) {
    let keys: Vec<_> = paths.iter().map(|p| redact_credentials(&p.to_string_lossy().replace('\\', "/"))).collect();
    let name = match keys.as_slice() {
        [one] => directory(one).name,
        _ => crate::i18n::items(keys.len()),
    };
    let work = cx.background_spawn(async move { lookup(paths) });
    cx.spawn(async move |cx| {
        let result = work.await;
        let _ = cx.update(|cx| match result {
            Ok(items) => open(items, true, cx),
            Err(error) => {
                let message = match error.kind() {
                    std::io::ErrorKind::NotFound => t!("Öğe bulunamadı").to_owned(),
                    std::io::ErrorKind::InvalidInput => t!("geçersiz FTP adresi").to_owned(),
                    _ => error.to_string(),
                };
                let info = Summary { name, icon: super::L::Info, rows: vec![(t!("Hata"), message)] };
                open_summary(keys.into_iter().map(|s| format!("ftp-error:{s}")).collect(), info, None, true, cx);
            }
        });
    }).detach();
}

pub(in crate::properties_view) fn open_hashes(path: PathBuf, size: u64, cx: &mut App) {
    let url = redact_credentials(&path.to_string_lossy().replace('\\', "/"));
    let info = Summary { name: directory(&url).name, icon: super::L::File, rows: Vec::new() };
    open_summary(vec![format!("ftp-hashes:{url}")], info, Some(super::Detail::Hashes(path, size)), true, cx);
}

fn lookup(paths: Vec<PathBuf>) -> std::io::Result<Vec<Item>> {
    let mut listings = HashMap::new();
    let mut items = Vec::with_capacity(paths.len());
    for path in paths {
        let raw = path.to_string_lossy().replace('\\', "/");
        let u = FtpUrl::parse(&raw).ok_or(std::io::ErrorKind::InvalidInput)?;
        let url = redact_credentials(&raw);
        if u.path == "/" {
            items.push(directory(&url));
            continue;
        }
        let (parent, name) = raw.trim_end_matches('/').rsplit_once('/').ok_or(std::io::ErrorKind::InvalidInput)?;
        let listing = match listings.entry(parent.to_owned()) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(ftp::list(parent)?.into_iter().map(|e| (e.name.clone(), e)).collect::<HashMap<_, _>>())
            }
        };
        let entry = listing.get(name).ok_or(std::io::ErrorKind::NotFound)?;
        items.push(item(&url, name.to_owned(), redact_credentials(parent), Some(entry)));
    }
    Ok(items)
}
