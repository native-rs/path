//! Shell folders without a file-system path (an MTP phone, Phone Link's mobile devices):
//! copying items out and the notice for what a first, read-only version leaves out.

use std::path::PathBuf;

use rf_win::shellfolder::ShellChild;

use crate::t;

/// A short message in the Status Center: what was asked for cannot be done in a shell folder.
pub fn read_only_notice(cx: &mut gpui_kit::App) {
    crate::status_center::start(cx, t!("Bu klasör salt okunur").to_string(), |_| {
        Err(anyhow::anyhow!(t!("Telefon gibi cihazlardaki öğeler burada değiştirilemez; kopyalayıp başka bir klasöre yapıştırabilirsiniz.")))
    });
}

/// Copies from a device that have not put their files on the clipboard yet (see [`device_copy_pending`]).
static PENDING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Holds one copy in [`PENDING`] for as long as it runs.
struct Pending;
impl Pending {
    fn begin() -> Pending {
        PENDING.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Pending
    }
}
impl Drop for Pending {
    fn drop(&mut self) {
        PENDING.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Whether a copy from a phone (or another device) is still pulling its files: the clipboard is empty until it has, so a paste must
/// wait for it. Issue 475: a paste made while the pull ran found an empty clipboard and did nothing, without a word; the phone was
/// then unplugged, which stopped the pull too, and nothing had arrived anywhere.
pub fn device_copy_pending() -> bool {
    PENDING.load(std::sync::atomic::Ordering::SeqCst) > 0
}

/// A virtual provider owns the move, including conflict handling and deletion of its source.
fn cut_remote(cx: &mut gpui_kit::App, paths: Vec<PathBuf>) {
    let pending = Pending::begin();
    let (tx, rx) = std::sync::mpsc::channel();
    rf_win::sta::run(move |owner| {
        let _pending = pending;
        let _ = tx.send(rf_win::clipboard::cut_remote(owner, paths));
    });
    crate::status_center::start(cx, t!("Kes").to_string(), move |_| Ok(rx.recv()??));
}

type FtpCut = std::sync::Arc<rf_win::ftp::StagedCut>;
static FTP_CUT: std::sync::Mutex<Option<(u32, FtpCut)>> = std::sync::Mutex::new(None);

/// Hand the original shell data object to the destination on the shell apartment.
pub(crate) fn paste_remote(cx: &mut gpui_kit::App, dest: &std::path::Path) -> bool {
    {
        let mut pending = FTP_CUT.lock().unwrap();
        if let Some((seq, cut)) = pending.as_ref() {
            if *seq != rf_win::clipboard::sequence() {
                *pending = None;
            } else if dest.is_absolute() && !rf_win::ftp::is_ftp(dest) && crate::archive_view::split(dest).is_none() {
                let (expected, cut) = (*seq, cut.clone());
                *pending = None;
                drop(pending);
                let dest = dest.to_owned();
                let (tx, rx) = futures::channel::oneshot::channel();
                rf_win::sta::run(move |owner| {
                    let matches = rf_win::clipboard::get_files(owner).ok().flatten().is_some_and(|(paths, kind)| {
                        kind == rf_win::fileops::Transfer::Copy && paths == cut.paths
                    });
                    if matches && rf_win::clipboard::sequence() == expected {
                        let _ = tx.send(cut);
                    }
                });
                cx.spawn(async move |cx| {
                    if let Ok(cut) = rx.await {
                        cx.update(|cx| crate::status_center::paste_ftp_cut(cx, cut, dest));
                    }
                }).detach();
                return true;
            }
        }
    }
    let Some(sequence) = rf_win::clipboard::remote_cut_sequence() else { return false };
    let dir = dest.to_path_buf();
    let (tx, rx) = std::sync::mpsc::channel();
    rf_win::sta::run(move |owner| {
        let _ = tx.send(rf_win::clipboard::paste_remote(owner, &dir, sequence));
    });
    crate::status_center::start(cx, t!("Yapıştır").to_string(), move |_| Ok(rx.recv()??));
    true
}

pub fn copy_items(cx: &mut gpui_kit::App, items: Vec<ShellChild>, cut: bool) {
    if items.is_empty() {
        return;
    }
    if cut {
        cut_remote(cx, items.into_iter().map(|item| item.fs_path.unwrap_or_else(|| PathBuf::from(item.parsing))).collect());
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    rf_win::sta::run(move |owner| {
        if let Err(e) = rf_win::clipboard::clear(owner) {
            log::warn!("clipboard: {e:#}");
        }
        let _ = tx.send(rf_win::clipboard::sequence());
    });
    let names = items.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", ");
    let title = format!("{} {}", t!("Cihazdan kopyalanıyor:"), names);
    let pending = Pending::begin();
    crate::status_center::start(cx, title, move |_| {
        // (held until the files are on the clipboard, or the copy gave up)
        let _pending = pending;
        let seq = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap_or(0);
        let real = copy_to_temp(&items)?;
        if real.is_empty() {
            return Ok(false);
        }
        if rf_win::clipboard::sequence() != seq {
            return Ok(true);
        }
        let (tx, rx) = std::sync::mpsc::channel();
        rf_win::sta::run(move |owner| {
            let result = if rf_win::clipboard::sequence() == seq {
                rf_win::clipboard::set_files(owner, &real, rf_win::fileops::Transfer::Copy)
            } else {
                Ok(())
            };
            let _ = tx.send(result);
        });
        rx.recv()??;
        Ok(true)
    });
}

impl crate::folder_view::FolderView {
    pub(crate) fn shell_menu_selection(&self) -> Vec<ShellChild> {
        let mut selected: Vec<u32> = self.selected.iter().copied().collect();
        selected.sort_unstable();
        selected.into_iter().filter_map(|i| self.shell_items.get(i as usize).cloned()).collect()
    }

    pub(crate) fn shell_properties(&self, cx: &mut gpui_kit::App) {
        let location = self.location();
        if let rf_core::history::Location::Shell { parsing, .. } = location {
            crate::properties_view::open_shell(self.shell_menu_selection(), parsing.clone(), crate::i18n::location_title(location), self.images.clone(), cx);
        }
    }

    /// Right-click in a shell folder (a phone, Libraries…): the shell's own menu for the selected
    /// items, found by their parsing names (they have no path), or for the folder's background.
    /// Path shows Properties. The shell carries out the device's other commands; the
    /// listing is read again afterwards.
    pub fn show_shell_folder_menu(&mut self, background: bool, cx: &mut gpui_kit::Context<Self>) {
        let location = self.location().clone();
        let rf_core::history::Location::Shell { parsing, .. } = &location else { return };
        let folder_name = crate::i18n::location_title(&location);
        let folder_parsing = parsing.clone();
        let selected = if background { Vec::new() } else { self.shell_menu_selection() };
        let target = match selected.as_slice() {
            [] => rf_win::ctxmenu::ShellTarget::Background(PathBuf::from(parsing)),
            [one] => rf_win::ctxmenu::ShellTarget::One(PathBuf::from(&one.parsing)),
            _ => rf_win::ctxmenu::ShellTarget::Items(selected.iter().map(|item| PathBuf::from(&item.parsing)).collect()),
        };
        let label = cx.global::<crate::settings::Settings>().menu.properties.then(|| t!("Özellikler"));
        let mut pt = windows::Win32::Foundation::POINT::default();
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt);
        }
        let (tx, rx) = futures::channel::oneshot::channel();
        rf_win::sta::run(move |owner| {
            let r = rf_win::ctxmenu::show_for_namespace(owner, &target, (pt.x, pt.y), label);
            let _ = tx.send(r.map_err(|e| format!("{e:#}")));
        });
        cx.spawn(async move |this, cx| {
            match rx.await {
                Ok(Ok(rf_win::ctxmenu::MenuOutcome::Dismissed)) | Err(_) => {}
                Ok(Ok(rf_win::ctxmenu::MenuOutcome::Properties(_))) => {
                    let _ = this.update(cx, move |v, cx| {
                        crate::properties_view::open_shell(selected, folder_parsing, folder_name, v.images.clone(), cx);
                    });
                }
                Ok(Ok(_)) => {
                    // the device may have changed (a deletion, a new folder): list it again
                    let _ = this.update(cx, |v, cx| v.refresh(cx));
                }
                Ok(Err(e)) => log::info!("shell folder menu: {e}"),
            }
        })
        .detach();
    }
}

/// Other programs get ordinary copies. Only a verified move in Path can remove FTP sources.
pub fn copy_ftp(cx: &mut gpui_kit::App, items: Vec<(String, bool)>, cut: bool) {
    if items.is_empty() {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    rf_win::sta::run(move |owner| {
        if let Err(e) = rf_win::clipboard::clear(owner) {
            log::warn!("clipboard: {e:#}");
        }
        let _ = tx.send(rf_win::clipboard::sequence());
    });
    let names = items.iter().map(|(u, _)| u.rsplit('/').next().unwrap_or_default()).collect::<Vec<_>>().join(", ");
    let title = if cut {
        t!("Taşımak için Path içine yapıştırın; diğer uygulamalar kopyalar.").to_owned()
    } else {
        format!("{} {}", t!("Cihazdan kopyalanıyor:"), names)
    };
    let pending = Pending::begin();
    crate::status_center::start(cx, title, move |_| {
        // (held until the files are on the clipboard, or the copy gave up)
        let _pending = pending;
        let seq = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap_or(0);
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dest = crate::archive_view::temp_root().join(format!("ftp-{stamp:x}"));
        std::fs::create_dir_all(&dest)?;
        let staged = if cut { Some(std::sync::Arc::new(rf_win::ftp::StagedCut::download(&items, &dest)?)) } else { None };
        let real = if let Some(cut) = &staged {
            cut.paths.clone()
        } else {
            items.iter().map(|(url, is_dir)| rf_win::ftp::download_into(url, *is_dir, &dest)).collect::<Result<Vec<_>, _>>()?
        };
        if rf_win::clipboard::sequence() != seq {
            return Ok(true);
        }
        let (tx, rx) = std::sync::mpsc::channel();
        rf_win::sta::run(move |owner| {
            let result = if rf_win::clipboard::sequence() == seq {
                rf_win::clipboard::set_files(owner, &real, rf_win::fileops::Transfer::Copy).map(|()| {
                    *FTP_CUT.lock().unwrap() = staged.map(|cut| (rf_win::clipboard::sequence(), cut));
                })
            } else {
                Ok(())
            };
            let _ = tx.send(result);
        });
        rx.recv()??;
        Ok(true)
    });
}

/// Real files for the items: file-system items as they are, the others copied (blocking) into
/// a new folder under the temp root that `archive_view::clean_temp` clears after two days.
fn copy_to_temp(items: &[ShellChild]) -> anyhow::Result<Vec<PathBuf>> {
    let mut out: Vec<PathBuf> = items.iter().filter_map(|c| c.fs_path.clone()).collect();
    let virtual_items: Vec<String> = items.iter().filter(|c| c.fs_path.is_none()).map(|c| c.parsing.clone()).collect();
    if virtual_items.is_empty() {
        return Ok(out);
    }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let dest = crate::archive_view::temp_root().join(format!("cihaz-{stamp:x}"));
    std::fs::create_dir_all(&dest)?;
    if !rf_win::shellfolder::copy_out(&virtual_items, &dest)? {
        return Ok(Vec::new());
    }
    // what arrived: the shell names the copies, so the folder is read rather than guessed at
    for e in std::fs::read_dir(&dest)? {
        out.push(e?.path());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Items inside a `.zip` have no file-system path, like a phone's: `copy_to_temp` pulls them
    /// out into a temp folder and returns real files; items with a path pass through.
    #[test]
    fn items_without_a_path_become_real_files() {
        if rf_win::engine_guard::not_run_without_shell("items_without_a_path_become_real_files") {
            return;
        }
        let dir = std::env::temp_dir().join(format!("rf-shellview-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("note.txt");
        std::fs::write(&src, b"abc").unwrap();
        let zip = dir.join("t.zip");
        let ok = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &format!("Compress-Archive -Path '{}' -DestinationPath '{}'", src.display(), zip.display())])
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let mut kids = Vec::new();
        rf_win::shellfolder::list(&zip.to_string_lossy(), &|| false, &mut |b| kids.extend(b)).unwrap();
        let on_disk = ShellChild { name: "x".into(), parsing: src.to_string_lossy().into(), is_folder: false, fs_path: Some(src.clone()), size: None, modified_ms: None, created_ms: None, network_kind: None };
        kids.push(on_disk);
        let real = copy_to_temp(&kids).unwrap();
        assert_eq!(real.len(), 2, "{real:?}");
        assert!(real.iter().all(|p| p.is_file()), "{real:?}");
        assert!(real.contains(&src));
        let copy = real.iter().find(|p| **p != src).unwrap();
        assert_eq!(std::fs::read(copy).unwrap(), b"abc");
        let _ = std::fs::remove_dir_all(copy.parent().unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
