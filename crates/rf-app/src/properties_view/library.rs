use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::libraries::{Changed, Configuration, Edit, Template};

use super::{OPEN, card, fit_size, open_window_for, same_items};
use crate::path_controls::{self, ButtonTone};
use crate::select_box::{Choice, select_box};
use crate::t;
use crate::theme::{self, Palette};

pub(crate) fn open(file: PathBuf, name: String, cx: &mut App) {
    open_on_display(file, name, true, cx);
}

fn open_on_display(file: PathBuf, name: String, retry: bool, cx: &mut App) {
    let key = same_items(std::slice::from_ref(&file));
    if let Some(existing) = open_window_for(&key, false, cx)
        && existing.update(cx, |_, window, _| window.activate_window()).is_ok()
    {
        return;
    }
    let display = match cx.active_window().map(|w| w.update(cx, |_, w, cx| w.display(cx).map(|d| d.id()))) {
        Some(Ok(display)) => display,
        Some(Err(_)) if retry => {
            cx.defer(move |cx| open_on_display(file, name, false, cx));
            return;
        }
        _ => None,
    };
    let screen = display.and_then(|id| cx.find_display(id)).or_else(|| cx.primary_display()).map(|d| d.bounds().size);
    let [width, height] = fit_size([620., 520.], screen.map(|s| [f32::from(s.width), f32::from(s.height)]));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(display, size(px(width), px(height)), cx))),
        display_id: display,
        window_min_size: Some(size(px(450.), px(360.))),
        window_background: theme::cleartype_material(WindowBackgroundAppearance::MicaBackdrop),
        ..TitleBar::window_options()
    };
    match gpui_kit::open_window(options, cx, move |window, cx| {
        crate::glass::keep_out_of_capture(crate::look::window::hwnd_of(window));
        cx.new(|cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            let mut view = LibraryView { file, name, focus, edit: None, selected: None, busy: false, error: None };
            view.reload(cx);
            view
        })
    }) {
        Ok((window, _)) => OPEN.with(|items| items.borrow_mut().push((key, false, window))),
        Err(error) => log::error!("library properties: {error:#}"),
    }
}

struct Draft {
    baseline: Arc<Edit>,
    config: Configuration,
}

struct LibraryView {
    file: PathBuf,
    name: String,
    focus: FocusHandle,
    edit: Option<Draft>,
    selected: Option<PathBuf>,
    busy: bool,
    error: Option<&'static str>,
}

impl LibraryView {
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.busy = true;
        self.error = None;
        let file = self.file.clone();
        let work = cx.background_spawn(async move { Edit::load(file) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |view, cx| {
                view.busy = false;
                match result {
                    Ok(edit) => view.set_baseline(edit),
                    Err(error) => {
                        log::warn!("load library: {error:#}");
                        view.error = Some(t!("Kitaplık yüklenemedi"));
                    }
                }
                cx.notify();
            });
        }).detach();
    }

    fn set_baseline(&mut self, edit: Edit) {
        if self.selected.as_ref().is_some_and(|path| !edit.current.folders.contains(path)) {
            self.selected = None;
        }
        self.edit = Some(Draft { config: edit.current.clone(), baseline: Arc::new(edit) });
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.edit.is_none() {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        let (tx, rx) = futures::channel::oneshot::channel();
        let title = t!("Kitaplığa klasör ekle");
        rf_win::sta::run(move |owner| {
            let _ = tx.send(rf_win::dialogs::pick(owner, title, rf_win::dialogs::Pick::Folder));
        });
        cx.spawn(async move |this, cx| {
            let folder = rx.await.ok().flatten();
            let _ = this.update(cx, |view, cx| {
                view.busy = false;
                if let (Some(folder), Some(draft)) = (folder, &mut view.edit) {
                    if !draft.config.folders.contains(&folder) {
                        draft.config.folders.push(folder.clone());
                    }
                    view.selected = Some(folder);
                }
                cx.notify();
            });
        }).detach();
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        let (Some(path), Some(draft)) = (self.selected.take(), &mut self.edit) else { return };
        let config = &mut draft.config;
        config.folders.retain(|folder| folder != &path);
        if config.private_save.as_ref() == Some(&path) {
            config.private_save = None;
        }
        if config.public_save.as_ref() == Some(&path) {
            config.public_save = None;
        }
        cx.notify();
    }

    fn set_save_folder(&mut self, public: bool, cx: &mut Context<Self>) {
        let (Some(path), Some(draft)) = (&self.selected, &mut self.edit) else { return };
        if public {
            draft.config.public_save = Some(path.clone());
        } else {
            draft.config.private_save = Some(path.clone());
        }
        cx.notify();
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = &self.edit else { return };
        if self.busy || draft.config == draft.baseline.current {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        let baseline = draft.baseline.clone();
        let desired = draft.config.clone();
        let file = self.file.clone();
        let work = cx.background_spawn(async move {
            baseline.save(&desired)?;
            Ok::<_, anyhow::Error>(Edit::load(file))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let committed = result.is_ok();
            let _ = this.update(cx, |view, cx| {
                view.busy = false;
                match result {
                    Ok(Ok(edit)) => view.set_baseline(edit),
                    Ok(Err(error)) => {
                        log::warn!("reread saved library: {error:#}");
                        view.edit = None;
                        view.error = Some(t!("Kitaplık kaydedildi ancak okunamadı"));
                    }
                    Err(error) if error.is::<Changed>() => {
                        view.error = Some(t!("Kitaplık başka bir uygulamada değiştirildi"));
                    }
                    Err(error) => {
                        log::warn!("save library: {error:#}");
                        view.error = Some(t!("Kitaplık kaydedilemedi"));
                    }
                }
                cx.notify();
            });
            if committed {
                cx.update(crate::workspace::refresh_places_everywhere);
            }
        }).detach();
    }
}

fn template_label(template: Template) -> &'static str {
    match template {
        Template::General => t!("Genel öğeler"),
        Template::Documents => t!("Belgeler"),
        Template::Music => t!("Müzik"),
        Template::Pictures => t!("Resimler"),
        Template::Videos => t!("Videolar"),
        Template::Other(_) => t!("Özel"),
    }
}

fn button(p: &Palette, id: &'static str, text: &'static str, enabled: bool, tone: ButtonTone) -> Stateful<Div> {
    path_controls::button(
        div().id(id).role(Role::Button).aria_label(text).h(px(32.)).px_3().flex().items_center().text_sm().child(text),
        p, enabled, tone,
    )
}

impl Render for LibraryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_window(window);
        let title = format!("{} — {}", self.name, t!("Özellikler"));
        window.set_window_title(&title);
        let editable = !self.busy && self.edit.is_some();
        let selected = editable && self.selected.is_some();
        let dirty = self.edit.as_ref().is_some_and(|draft| draft.config != draft.baseline.current);
        let contents = self.edit.as_ref().map(|draft| {
            let config = &draft.config;
            let rows = config.folders.iter().enumerate().map(|(index, path)| {
                let active = Some(path) == self.selected.as_ref();
                let title = path.display().to_string();
                let name = path.file_name().map_or_else(|| title.clone(), |name| name.to_string_lossy().into_owned());
                let private = config.private_save.as_ref() == Some(path);
                let public = config.public_save.as_ref() == Some(path);
                let path = path.clone();
                path_controls::button(
                    h_flex().id(("library-folder", index)).role(Role::Button).aria_label(title.clone()).aria_selected(active)
                        .min_h(px(48.)).w_full().gap_3().px_2()
                        .child(Icon::new(L::Folder).size(px(16.)).text_color(p.text_secondary))
                        .child(v_flex().min_w_0().flex_1()
                            .child(div().text_sm().truncate().child(name))
                            .child(div().text_xs().text_color(p.text_secondary).truncate().child(title.clone())))
                        .when(private || public, |row| row.child(div().flex_shrink_0().text_xs().text_color(p.text_secondary)
                            .child(match (private, public) {
                                (true, true) => t!("Herkes için kayıt"),
                                (true, false) => t!("Kişisel kayıt"),
                                _ => t!("Ortak kayıt"),
                            }))),
                    &p, editable, if active { ButtonTone::Selected } else { ButtonTone::Quiet },
                ).tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(title.clone()).build(window, cx))
                .on_click(cx.listener(move |view, _, _, cx| {
                    if !view.busy {
                        view.selected = Some(path.clone());
                        cx.notify();
                    }
                })).into_any_element()
            }).collect::<Vec<_>>();
            let kind = config.template;
            let this = cx.entity().downgrade();
            v_flex().gap_3()
                .child(div().font_weight(FontWeight::SEMIBOLD).text_sm().child(t!("Kitaplık klasörleri")))
                .child(if rows.is_empty() {
                    div().text_sm().text_color(p.text_secondary).child(t!("Kitaplıkta klasör yok")).into_any_element()
                } else {
                    card(&p, rows)
                })
                .child(h_flex().gap_2().flex_wrap()
                    .child(button(&p, "add-library-folder", t!("Klasör ekle"), editable, ButtonTone::Quiet)
                        .on_click(cx.listener(|view, _, _, cx| view.add(cx))))
                    .child(button(&p, "remove-library-folder", t!("Kitaplıktan kaldır"), selected, ButtonTone::Quiet)
                        .on_click(cx.listener(move |view, _, _, cx| { if selected { view.remove(cx); } }))))
                .child(h_flex().gap_2().flex_wrap()
                    .child(button(&p, "library-save-private", t!("Kişisel kayıt klasörü yap"), selected, ButtonTone::Quiet)
                        .on_click(cx.listener(move |view, _, _, cx| { if selected { view.set_save_folder(false, cx); } })))
                    .child(button(&p, "library-save-public", t!("Ortak kayıt klasörü yap"), selected, ButtonTone::Quiet)
                        .on_click(cx.listener(move |view, _, _, cx| { if selected { view.set_save_folder(true, cx); } }))))
                .child(h_flex().gap_3().mt_2().justify_between().items_center()
                    .child(div().text_sm().child(t!("Kitaplığı şuna göre düzenle")))
                    .child(if editable {
                        select_box("library-template", &p, template_label(kind), move |_| {
                            Template::OPTIONS.into_iter().map(|template| {
                                let this = this.clone();
                                Choice::new(template_label(template), kind == template, move |_, cx| {
                                    let _ = this.update(cx, |view, cx| {
                                        if !view.busy && let Some(draft) = &mut view.edit {
                                            draft.config.template = template;
                                            cx.notify();
                                        }
                                    });
                                })
                            }).collect()
                        })
                    } else {
                        div().text_sm().child(template_label(kind)).into_any_element()
                    }))
        });
        v_flex().size_full().bg(p.window_bg).text_color(p.text).track_focus(&self.focus)
            .on_key_down(|ev: &KeyDownEvent, window, cx| match ev.keystroke.key.as_str() {
                "escape" => { window.remove_window(); cx.stop_propagation(); }
                "tab" => {
                    if ev.keystroke.modifiers.shift { window.focus_prev(cx); } else { window.focus_next(cx); }
                    cx.stop_propagation();
                }
                _ => {}
            })
            .child(TitleBar::new().h(theme::TITLEBAR_H).bg(p.titlebar_bg)
                .child(div().max_w(px(280.)).truncate().text_xs().child(title)))
            .child(h_flex().flex_shrink_0().gap_3().px_5().py_4()
                .child(Icon::new(L::Folder).size(px(32.)).text_color(p.text_secondary))
                .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(self.name.clone())))
            .child(v_flex().id("library-content").flex_1().min_h_0().overflow_y_scroll().px_5().pb_4()
                .children(contents)
                .when(self.busy && self.edit.is_none(), |body| body.child(div().text_sm().child(t!("Yükleniyor…"))))
                .when_some(self.error, |body, error| body.child(div().mt_3().text_sm().text_color(p.danger).child(error))))
            .child(h_flex().justify_end().gap_2().px_5().py_3().border_t_1().border_color(p.divider)
                .when(self.error.is_some(), |footer| footer.child(
                    button(&p, "reload-library", t!("Yenile"), !self.busy, ButtonTone::Quiet)
                        .mr_auto()
                        .on_click(cx.listener(|view, _, _, cx| { if !view.busy { view.reload(cx); } }))
                ))
                .child(button(&p, "close-library", if dirty { t!("İptal") } else { t!("Kapat") }, true, ButtonTone::Quiet)
                    .on_click(|_, window, _| window.remove_window()))
                .child(button(&p, "apply-library", t!("Uygula"), editable && dirty, ButtonTone::Selected)
                    .on_click(cx.listener(|view, _, _, cx| view.apply(cx)))))
    }
}
