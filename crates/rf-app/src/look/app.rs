//! DirectLook programının girişi: ayrı süreç, kendi tek örnek borusu, kendi bildirim alanı simgesi.
//! rustyfiles'tan iletiler (`ipc::Msg`) ve isteğe bağlı sistem geneli klavye kancasıyla çalışır.
//! rustyfiles'ın `settings.toml`'undan yalnız dil ve temayı okur, hiç yazmaz.

use gpui_kit::*;

use super::config::LookSettings;
use super::ipc::{Msg, ToApp, app_name};
use super::{LookManager, ShowOpts};

/// Açılış argümanları: `--msg <ileti>` (rustyfiles), `--look <yol> [top,pin]` (komut satırı),
/// `--background` (Windows'la başlama, ön ısıtma).
pub fn parse_args(args: &[&str]) -> Msg {
    match args.first().copied() {
        Some("--msg") => args.get(1).and_then(|m| Msg::decode(m)).unwrap_or(Msg::Wake),
        Some("--look") => match super::system::parse_look_args(args) {
            Some((p, o)) => Msg::Show(p, o),
            None => Msg::Wake,
        },
        // yalnız bir yol: göster
        Some(p) if !p.starts_with("--") => Msg::Show(p.into(), ShowOpts::default()),
        _ => Msg::Wake,
    }
}

/// An arrow key: tells rustyfiles to move its selection by one (see `ToApp::Step`). Nothing happens when rustyfiles is not running
/// or the preview was not opened from it: it then has no list to step through.
pub(crate) fn step(forward: bool) {
    std::thread::spawn(move || {
        let _ = rf_win::single_instance::send_to(&rf_win::single_instance::instance_name(), &ToApp::Step(forward).encode());
    });
}

/// The word that the icon is to be looked at again reaches the app through this (the wait below runs on a thread of its own).
static AGAIN: std::sync::OnceLock<futures::channel::mpsc::UnboundedSender<Msg>> = std::sync::OnceLock::new();

#[derive(Default)]
struct PngSaves {
    pending: usize,
    quit_requested: bool,
}

impl Global for PngSaves {}

impl PngSaves {
    fn request_quit(&mut self) -> bool {
        self.quit_requested = self.pending != 0;
        !self.quit_requested
    }

    fn finish(&mut self) -> bool {
        self.pending -= 1;
        self.pending == 0 && std::mem::take(&mut self.quit_requested)
    }
}

pub(super) fn png_save_started(cx: &mut App) {
    cx.default_global::<PngSaves>().pending += 1;
}

pub(super) fn png_save_finished(cx: &mut App) {
    if cx.default_global::<PngSaves>().finish() {
        quit(cx);
    }
}

fn quit(cx: &mut App) {
    cx.quit();
}

fn handle(msg: Msg, cx: &mut App) {
    match msg {
        Msg::Show(p, o) => LookManager::show(p, o, cx),
        Msg::Toggle(p) => {
            if LookManager::is_visible(cx) {
                LookManager::close(cx);
            } else {
                super::system::app_source(cx);
                super::system::show_filtered(p, ShowOpts::default(), cx);
            }
        }
        Msg::Follow(p) => {
            if LookManager::is_visible(cx) {
                LookManager::switch(p, cx);
            }
        }
        Msg::Compare(a, b) => {
            // (the type filter is not asked: two files were chosen to be compared, whatever they are)
            super::system::app_source(cx);
            LookManager::compare(a, b, cx);
        }
        Msg::Close => LookManager::close(cx),
        Msg::Reload => {
            cx.set_global(LookSettings::load());
            // rustyfiles' settings too: language, theme, and whether it has a tray icon
            let settings = crate::settings::Settings::load();
            let explorer_theme_changed = cx.global::<crate::settings::Settings>().windows_file_explorer_theme != settings.windows_file_explorer_theme;
            cx.set_global(settings);
            if explorer_theme_changed {
                cx.refresh_windows();
            }
        }
        Msg::Quit => {
            // A standalone rustyfiles picker can send Quit as it hands back the save path.
            if cx.default_global::<PngSaves>().request_quit() {
                quit(cx);
            } else {
                log::debug!("look: waiting for pending PNG saves before quitting");
            }
        }
        Msg::Wake => {}
        Msg::TrayAgain => {}
    }
}

/// Only the initial synchronous Show/Toggle dispatch may enable the handoff.
/// No preload, persistent worker or changes to follow, reload, compare or RAW.
static FIRST_PAINT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn first_paint_enabled() -> bool {
    FIRST_PAINT.load(std::sync::atomic::Ordering::Relaxed)
}

/// directlook.exe
pub fn main() {
    super::trace::begin_startup();
    // (not in the installation folder: see `rf_win::ownfolder`)
    rf_win::ownfolder::leave();
    crate::install_panic_log();
    rf_win::shell::suppress_critical_error_dialogs();
    super::trace::stage("pre_gdi");
    rf_win::thumbs::keep_gdiplus_alive();
    super::trace::stage("gdi");
    // Into rustyfiles.log too, as the app's own lines (the file takes lines from several processes). WHY (issue 660): DirectLook has no
    // console, so its warnings went to a stderr nobody reads; "no audio-related lines in the log" while its sound failed to open.
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn"))
        .target(env_logger::Target::Pipe(Box::new(crate::logfile::Tee::new())))
        .format_timestamp_millis()
        .init();
    crate::background::DIRECTLOOK_PROCESS.store(true, std::sync::atomic::Ordering::Relaxed);
    super::trace::stage("logging");

    let raw: Vec<String> = std::env::args().skip(1).collect();
    let first = parse_args(&raw.iter().map(String::as_str).collect::<Vec<_>>());
    let _instance = match rf_win::single_instance::acquire_app(&app_name(), &first.encode()) {
        rf_win::single_instance::Role::Forwarded => return,
        rf_win::single_instance::Role::Primary(g) => g,
    };
    super::trace::stage("primary");
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<Msg>();
    let _ = AGAIN.set(tx.clone());
    {
        let tx = tx.clone();
        rf_win::single_instance::serve_app(&app_name(), move |m| {
            if let Some(msg) = Msg::decode(&m) {
                let _ = tx.unbounded_send(msg);
            }
        });
    }
    // (DirectLook opens on the card: the fast start is for the file manager's own window only, see `fast_start::before_app`)
    crate::fast_start::before_app(false);
    super::trace::stage("before_gpui");
    gpui_kit::application().with_assets(crate::path_assets::PathAssets).run(move |cx| {
        super::trace::stage("gpui_run");
        rf_win::shell::mark_ui_thread();
        gpui_kit::init(cx);
        super::trace::stage("gpui_init");
        // rustyfiles'ın ayarları: yalnız dil, tema, tarih biçimi için okunur, asla yazılmaz
        cx.set_global(crate::settings::Settings::load());
        super::trace::stage("settings");
        if !rf_win::encoding::user_locale_is_turkish() {
            rf_core::textload::set_locale_hint(None);
        }
        crate::settings::apply_component_theme(cx);
        super::trace::stage("theme");
        cx.set_global(LookSettings::load());
        super::trace::stage("look_config");
        // önizleme penceresi kapanınca DirectLook çalışmayı sürdürür (arka planda bekler)
        cx.set_quit_mode(gpui_kit::QuitMode::Explicit);
        cx.on_window_closed(|cx, _| {
            // The test closes the real preview only AFTER the independent screen capture.
            if let Some(record) = super::trace::take_startup() {
                log::warn!("PATH_LOOK_TIMINGS_V1 {record}");
            }
            if !LookManager::is_visible(cx) {
                let stays = cx.global::<LookSettings>().stays_alone();
                std::thread::spawn(move || {
                    let told = rf_win::single_instance::send_to(&rf_win::single_instance::instance_name(), &ToApp::LookClosed.encode());
                    // rustyfiles is gone and nothing else needs DirectLook (issue 440): it leaves too
                    if !told && !stays && let Some(tx) = AGAIN.get() {
                        let _ = tx.unbounded_send(Msg::Quit);
                    }
                });
                // with no preview open for a while, the memory the last one used goes back to Windows (issue 440: ~200 MB idle)
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(std::time::Duration::from_secs(20)).await;
                    if !cx.update(LookManager::is_visible) {
                        rf_win::memory::trim_working_set();
                    }
                })
                .detach();
            }
        })
        .detach();
        super::system::sync(cx);
        cx.observe_global::<LookSettings>(|cx| {
            super::system::sync(cx);
        })
        .detach();
        super::trace::stage("dispatch");
        let first_paint = matches!(&first, Msg::Toggle(_) | Msg::Show(_, _))
            && std::env::var_os("PATH_LOOK_FIRST_PAINT").as_deref() == Some(std::ffi::OsStr::new("1"));
        FIRST_PAINT.store(first_paint, std::sync::atomic::Ordering::Relaxed);
        handle(first.clone(), cx);
        FIRST_PAINT.store(false, std::sync::atomic::Ordering::Relaxed);
        cx.spawn(async move |cx| {
            use futures::StreamExt;
            while let Some(m) = rx.next().await {
                cx.update(|cx| handle(m, cx));
            }
        })
        .detach();
        drop(tx);
    });
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{PngSaves, parse_args};
    use crate::look::ShowOpts;
    use crate::look::ipc::Msg;

    #[test]
    fn a_picker_quit_waits_for_every_pending_png_save() {
        let mut saves = PngSaves { pending: 2, ..PngSaves::default() };
        assert!(!saves.request_quit());
        assert!(!saves.finish());
        assert!(saves.finish());
        assert!(saves.request_quit());
    }

    #[test]
    fn launch_arguments() {
        assert_eq!(parse_args(&["--background"]), Msg::Wake);
        assert_eq!(parse_args(&[]), Msg::Wake);
        let m = Msg::Toggle(PathBuf::from(r"C:\a.jpg"));
        assert_eq!(parse_args(&["--msg", &m.encode()]), m);
        assert_eq!(parse_args(&["--look", r"C:\x.mp4", "top"]), Msg::Show(PathBuf::from(r"C:\x.mp4"), ShowOpts { topmost: true, pin: false }));
        assert_eq!(parse_args(&[r"C:\y.png"]), Msg::Show(PathBuf::from(r"C:\y.png"), ShowOpts::default()));
    }
}
