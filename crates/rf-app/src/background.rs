//! Running in the background (no icon in the notification area: the process stays after the last window closes) and notifications for
//! long operations — Files' "leave app running in the background" and its toasts.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui_kit::*;

use crate::status_center::{OpPhase, Ops};
use crate::t;

/// Set while "Quit" closes the windows (so closing them really exits).
static QUITTING: AtomicBool = AtomicBool::new(false);

/// Operations shorter than this never notify.
const NOTIFY_AFTER: Duration = Duration::from_secs(10);

/// The argument of the start at sign-in (`rf_win::dialogs::set_start_with_windows`): the app starts with no window. What runs in the
/// background starts as at any start (the Dock, DirectLook, the update check, the tray icon when the setting has it); the first window
/// comes when the user opens rustyfiles, at once, since the process is already there. A start like this while rustyfiles already runs
/// only greets it (`search_pipe::START_MSG`, which opens nothing).
pub const START_ARG: &str = "--background";

pub fn quitting() -> bool {
    QUITTING.load(Ordering::Relaxed)
}

/// Bu süreç DirectLook: rustyfiles'ın bildirim alanı simgesi gösterilmez (DirectLook'un kendisi var).
pub static DIRECTLOOK_PROCESS: AtomicBool = AtomicBool::new(false);

/// This process is the dock (`rustyfiles --dock`): a side process like DirectLook, so it owns no tray icon, no name index and no
/// hotkey, and does not start or stop the dock itself.
pub static DOCK_PROCESS: AtomicBool = AtomicBool::new(false);

/// A process that only helps the main rustyfiles (DirectLook, the dock) and must leave the machine-wide things to it.
pub fn side_process() -> bool {
    DIRECTLOOK_PROCESS.load(Ordering::Relaxed) || DOCK_PROCESS.load(Ordering::Relaxed)
}

/// Settings changed: Explorer windows that other programs open are taken over while the setting is on (issue 37). Only the file
/// manager's own process watches (not the Dock's, DirectLook's or an Open / Save window's); a window taken over is shown by
/// starting this program with its place, which a running copy receives.
pub fn sync_explorer_catch(on: bool) {
    if side_process() || std::env::args().nth(1).as_deref() == Some("--pick") {
        return;
    }
    rf_win::explorer_catch::set(on, |c| {
        if let Ok(exe) = std::env::current_exe() {
            if let Err(e) = std::process::Command::new(exe).args(rf_win::explorer_catch::args_for(&c)).spawn() {
                log::warn!("explorer catch: {e}");
            }
        }
    });
}

/// "Çıkış" (the tray icon's, the toolbar's "..." menu's and the dock's, issue 410): the sessions are saved and every window closes, so
/// the process ends whatever keeps it running otherwise (background mode). The Dock and DirectLook, processes of their own, are told
/// to end too (the reporter on 1.0.3: "clicking Exit only closes the file explorer window. The Dock and other background processes
/// continue running"); the next start of rustyfiles brings the Dock back, its switch is left as it is. NOT the Dock while there is no
/// Explorer: it is the taskbar then, and quitting the file manager must not take the taskbar away.
pub fn quit_all(cx: &mut App) {
    QUITTING.store(true, Ordering::Relaxed);
    if rf_win::engine_guard::shell_present() {
        crate::dock::control::stop_now();
    }
    // (sent here and now, not from a thread of its own: this process is about to end). Also when DirectLook has work of its own, the
    // Space key in Explorer and on the desktop: it has no icon of its own any more, so this Exit is the only way to end it. The next
    // start of rustyfiles, or the next sign-in, brings it back (issue 681 kept it alive while its icon still had a Quit).
    rf_win::single_instance::send_to(&crate::look::ipc::app_name(), &crate::look::ipc::Msg::Quit.encode());
    crate::workspace::save_all_sessions(cx);
    let windows = cx.windows();
    if !crate::workspace::any_main_window(cx) {
        crate::quit_when_idle(cx);
    }
    for w in windows {
        let _ = w.update(cx, |_, window, _| window.remove_window());
    }
}

/// An operation ended: notify when it was long and rustyfiles is not in front, and give a sound when it was long, if so set.
pub fn op_finished(ops: &Entity<Ops>, id: u64, cx: &mut App) {
    let (notify, sound) = {
        let s = cx.global::<crate::settings::Settings>();
        (s.notify_long_ops, s.sound_long_ops)
    };
    if !notify && !sound {
        return;
    }
    let Some((title, phase, took)) = ops.read(cx).summary(id) else { return };
    if took < NOTIFY_AFTER {
        return;
    }
    let toast = notify && !rf_win::window::app_in_front();
    // a chime as the copy ends, in front or not (discussion 929: "like in TeraCopy"); Windows' own sounds, as the user set them. Not
    // with the notification, which sounds itself.
    if sound && !toast {
        match phase {
            OpPhase::Done => rf_win::sound::notify(),
            OpPhase::Failed(_) => rf_win::sound::error(),
            OpPhase::Cancelled | OpPhase::Running => {}
        }
    }
    if !toast {
        return;
    }
    let (head, body) = match phase {
        OpPhase::Done => (t!("İşlem tamamlandı"), title),
        OpPhase::Failed(e) => (t!("İşlem başarısız oldu"), format!("{title}\n{e}")),
        OpPhase::Cancelled | OpPhase::Running => return,
    };
    rf_win::tray::notify(head, &body);
}
