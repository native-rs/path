use super::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Resolve virtual members off the UI thread. A real directory named e.g. reports.zip
/// still opens with the ordinary filesystem properties.
pub(in crate::properties_view) fn open_or_filesystem(
    paths: Vec<PathBuf>, images: Entity<ImageCache>, locked: bool, cx: &mut App,
) {
    let first = paths[0].clone();
    let task = cx.background_spawn(async move { crate::archive_view::split_inside(&first) });
    cx.spawn(async move |cx| {
        let member = task.await;
        cx.update(|cx| {
            if let Some((archive, _)) = member
                && paths.iter().all(|p| p.starts_with(&archive) && p != &archive)
            {
                let name = match paths.as_slice() {
                    [p] => super::super::file_name(p),
                    many => crate::i18n::items(many.len()),
                };
                let keys = paths.iter().map(|p| format!("archive:{}", p.display())).collect();
                let info = Summary { name, icon: L::FileArchive, rows: vec![(t!("Durum"), t!("Yükleniyor…").into())] };
                open_summary(keys, info, Some(Detail::Archive(archive, paths)), true, cx);
            } else {
                super::super::open_on(paths, images, locked, super::super::Page::General, cx);
            }
        });
    }).detach();
}

pub(super) fn details(archive: &Path, paths: &[PathBuf]) -> (L, Vec<(&'static str, String)>) {
    let mut rows = vec![(t!("Arşiv"), super::super::file_name(archive))];
    let entries = match crate::archive_view::listing(archive) {
        Ok(entries) => entries,
        Err(error) => {
            log::warn!("archive properties: {error:#}");
            rows.push((t!("Durum"), t!("Kullanılamıyor").into()));
            return (L::FileArchive, rows);
        }
    };
    let roots: HashSet<_> = paths.iter().filter_map(|p| p.strip_prefix(archive).ok())
        .map(|p| p.to_string_lossy().replace('\\', "/")).collect();
    let stats = rf_archive::selection::count_members(&entries, &roots);
    if stats.selected_files + stats.selected_dirs != roots.len() {
        rows.push((t!("Durum"), t!("Arşivde bulunamadı").into()));
        return (L::FileArchive, rows);
    }
    let single = roots.len() == 1;
    let icon = if single {
        rows.push((t!("Tür"), if stats.selected_dirs == 1 { t!("Klasör") } else { t!("Dosya") }.into()));
        let inner = roots.iter().next().unwrap();
        if let Some((parent, _)) = inner.rsplit_once('/') {
            rows.push((t!("Konum"), parent.replace('/', "\\")));
        }
        if stats.selected_dirs == 1 { L::Folder } else { L::File }
    } else {
        rows.push((t!("Seçim"), super::super::contents_text(stats.selected_files as u64, stats.selected_dirs as u64)));
        L::Files
    };
    rows.push((t!("Boyut"), crate::preview::size_and_bytes(stats.bytes)));
    if stats.selected_dirs > 0 {
        rows.push((t!("İçerik"), super::super::contents_text(stats.files as u64, (stats.dirs - usize::from(single)) as u64)));
    }
    if stats.modified_ms > 0 && single {
        rows.push((t!("Değiştirme tarihi"), format::datetime_full(stats.modified_ms)));
    }
    (icon, rows)
}
