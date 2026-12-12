use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use gpui_kit::*;
use path_integrations::{flow_link, TransferMode};
use rf_win::fileops::Transfer;

struct Queue {
    sender: Option<Sender<flow_link::Event>>,
    pending: usize,
    label: String,
}
impl Global for Queue {}

fn notice(message: String, cx: &mut App) {
    if let Some(window) = cx.active_window() {
        let _ = window.update(cx, |_, w, cx| crate::prompt::notice("Flow", message, w, cx));
    }
}

fn track(id: String, folders: Vec<PathBuf>, cx: &mut App) {
    if cx.try_global::<Queue>().and_then(|q| q.sender.as_ref()).is_none() {
        let (sender, updates) = flow_link::observe(true);
        cx.set_global(Queue { sender: Some(sender), pending: 0, label: String::new() });
        cx.spawn(async move |cx| {
            while let Ok(update) = updates.recv().await {
                let finished = cx.update(|cx| {
                    let queue = cx.global_mut::<Queue>();
                    queue.pending = queue.pending.saturating_sub(update.completed.len());
                    let finished = queue.pending == 0;
                    if finished {
                        queue.sender.take();
                        queue.label.clear();
                    } else {
                        queue.label = update.badge.map(|badge| badge.text)
                            .filter(|text| !text.is_empty()).unwrap_or_else(|| "В очереди".into());
                    }
                    for (folders, message) in update.completed {
                        let touched = rf_core::touched::Touched::within(&folders, Default::default(), |_| true);
                        crate::workspace::reread_touched(&touched, cx);
                        if let Some(message) = message { notice(message.into(), cx); }
                    }
                    cx.refresh_windows();
                    finished
                });
                if finished { break; }
            }
        }).detach();
    }
    let queue = cx.global_mut::<Queue>();
    if queue.sender.as_ref().is_some_and(|s| s.send(flow_link::Event::Track { id, folders }).is_ok()) {
        queue.pending += 1;
        if queue.label.is_empty() { queue.label = "В очереди".into(); }
    }
    cx.refresh_windows();
}

pub fn transfer(cx: &mut App, kind: Transfer, paths: Vec<PathBuf>, dest: PathBuf, after: impl FnOnce(Vec<PathBuf>, &mut App) + 'static) {
    if !cx.global::<crate::settings::Settings>().use_native_flow
        || paths.iter().any(|p| p.parent() == Some(dest.as_path()))
    {
        crate::status_center::transfer_then(cx, kind, paths, dest, after);
        return;
    }
    let work = cx.background_spawn(async move {
        let mode = match kind { Transfer::Copy => TransferMode::Copy, Transfer::Move => TransferMode::Move };
        let eligible = dest.is_absolute()
            && !crate::status_center::is_shell_name(&dest)
            && crate::archive_view::split(&dest).is_none()
            && paths.iter().all(|p| p.is_absolute()
                && !crate::status_center::is_shell_name(p)
                && crate::archive_view::split_inside(p).is_none());
        let result = path_integrations::submit_to_flow(eligible, mode, &paths, &dest);
        let mut folders = Vec::new();
        if matches!(result, Ok(Some(_))) {
            let mut changed = HashSet::from([dest.as_path()]);
            if kind == Transfer::Move {
                changed.extend(paths.iter().filter_map(|path| path.parent()));
            }
            folders.extend(changed.into_iter().map(Path::to_owned));
        }
        (result, paths, dest, folders)
    });
    cx.spawn(async move |cx| {
        let (result, paths, dest, folders) = work.await;
        cx.update(|cx| match result {
            Ok(Some(id)) => track(id, folders, cx),
            Ok(None) => crate::status_center::transfer_then(cx, kind, paths, dest, after),
            Err(error) => notice(error, cx),
        });
    }).detach();
}

pub fn badge(p: &crate::theme::Palette, cx: &App) -> Option<AnyElement> {
    let queue = cx.try_global::<Queue>()?;
    if queue.label.is_empty() { return None; }
    let button = div().id("flow-queue").role(Role::Button).aria_label("Открыть очередь Flow")
        .px_2().text_color(p.text_secondary).child(format!("Flow · {}", queue.label))
        .on_click(|_, _, cx| {
            let open = cx.background_spawn(async { flow_link::open() });
            cx.spawn(async move |cx| {
                if open.await.is_err() { cx.update(|cx| notice("Не удалось открыть очередь Flow".into(), cx)); }
            }).detach();
        });
    Some(crate::path_controls::button(button, p, true, crate::path_controls::ButtonTone::Quiet).into_any_element())
}
