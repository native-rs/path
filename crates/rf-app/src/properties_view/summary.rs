pub(super) mod archive;
pub(super) mod ftp;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_core::desktop::virtuals::VirtualKind;
use rf_core::format;
use rf_win::recycle::RecycleItem;
use rf_win::shellfolder::{NetworkKind, ShellChild};

use super::{OPEN, card, fit_size, open_window_for, row};
use crate::image_cache::ImageCache;
use crate::t;
use crate::theme::{self, Palette};

struct Item {
    key: String,
    name: String,
    folder: bool,
    type_label: Option<String>,
    network_kind: Option<NetworkKind>,
    size: Option<u64>,
    location: Option<String>,
    created: Option<i64>,
    modified: Option<i64>,
    deleted: Option<i64>,
}

pub(crate) fn open_recycled(items: Vec<RecycleItem>, cx: &mut App) {
    open(items.into_iter().map(|item| Item {
        key: format!("bin:{}:{}:{}:{}", item.parsing_path, item.original_location, item.name, item.deleted_ms),
        name: item.name,
        folder: item.is_dir,
        type_label: None,
        network_kind: None,
        size: (!item.is_dir || item.size != 0).then_some(item.size),
        location: (!item.original_location.is_empty()).then_some(item.original_location),
        created: None,
        modified: None,
        deleted: (item.deleted_ms != 0).then_some(item.deleted_ms),
    }).collect(), true, cx);
}

pub(crate) fn open_shell(
    items: Vec<ShellChild>, folder_parsing: String, folder_name: String, images: Entity<ImageCache>, cx: &mut App,
) {
    let library = match items.as_slice() {
        [] => Some((&folder_parsing, &folder_name)),
        [item] => Some((&item.parsing, &item.name)),
        _ => None,
    };
    if let Some((parsing, name)) = library
        && let Some(file) = rf_win::libraries::file_for_parsing_name(parsing)
    {
        super::library::open(file, name.clone(), cx);
        return;
    }
    let system_item = match items.as_slice() {
        [] => VirtualKind::from_clsid(&folder_parsing),
        [item] if item.fs_path.is_none() => VirtualKind::from_clsid(&item.parsing),
        _ => None,
    };
    if let Some(kind @ (VirtualKind::ThisPc | VirtualKind::Network)) = system_item {
        open_system(kind, cx);
        return;
    }
    if !items.is_empty() && items.iter().all(|item| item.fs_path.is_some()) {
        super::open(items.into_iter().filter_map(|item| item.fs_path).collect(), images, cx);
        return;
    }

    let items = if items.is_empty() {
        vec![Item {
            key: format!("shell:{folder_parsing}"),
            name: folder_name,
            folder: true,
            type_label: None,
            network_kind: None,
            size: None,
            location: None,
            created: None,
            modified: None,
            deleted: None,
        }]
    } else {
        items.into_iter().map(|item| Item {
            key: format!("shell:{}", item.parsing),
            name: item.name,
            folder: item.is_folder,
            type_label: None,
            network_kind: item.network_kind,
            size: item.size,
            location: item.fs_path.as_deref().and_then(std::path::Path::parent)
                .map(|path| path.display().to_string()).or_else(|| Some(folder_name.clone())),
            created: item.created_ms,
            modified: item.modified_ms,
            deleted: None,
        }).collect()
    };
    open(items, true, cx);
}

pub(crate) fn open_system(kind: VirtualKind, cx: &mut App) {
    let (name, icon, settings) = match kind {
        VirtualKind::ThisPc => (t!("Bu bilgisayar"), L::Monitor, "ms-settings:about"),
        VirtualKind::Network => (t!("Ağ"), L::Network, "ms-settings:network"),
        _ => return,
    };
    open_summary(
        vec![format!("shell:{}", kind.parsing_name())],
        Summary { name: name.into(), icon, rows: vec![(t!("Durum"), t!("Yükleniyor…").into())] },
        Some(Detail::System(kind, settings)),
        true,
        cx,
    );
}

fn system_rows(kind: VirtualKind) -> Vec<(&'static str, String)> {
    match kind {
        VirtualKind::ThisPc => {
            let machine = rf_win::bench::system_info();
            [
                (t!("Cihaz adı"), std::env::var("COMPUTERNAME").unwrap_or_default()),
                (t!("İşletim sistemi"), machine.windows),
                (t!("İşlemci"), machine.cpu),
                (t!("Bellek"), (machine.ram_gb > 0).then(|| format::size(u64::from(machine.ram_gb) << 30)).unwrap_or_default()),
            ].into_iter().filter(|(_, value)| !value.is_empty()).collect()
        }
        VirtualKind::Network => {
            use rf_win::sysstatus::network::{self, Link, Reach};
            let net = network::read_once();
            let status = match (net.available, net.reach) {
                (false, _) => t!("Kullanılamıyor"),
                (true, Reach::None) => t!("Bağlı değil"),
                (true, Reach::Local) => t!("Yerel ağ"),
                (true, Reach::Internet) => t!("Bağlı"),
            };
            let link = match net.link {
                Link::Disconnected => None,
                Link::Ethernet => Some("Ethernet".to_owned()),
                Link::WiFi { name, .. } if !name.is_empty() => Some(name),
                Link::WiFi { .. } => Some("Wi-Fi".to_owned()),
                Link::Cellular => Some(t!("Hücresel").to_owned()),
                Link::Other => None,
            };
            let mut rows = vec![(t!("Durum"), status.to_owned())];
            rows.extend(link.map(|link| (t!("Ağ bağlantısı"), link)));
            rows.extend(net.address.map(|address| (t!("IP adresi"), address)));
            rows.extend(net.gateway.map(|gateway| (t!("Ağ geçidi"), gateway)));
            if !net.dns.is_empty() {
                rows.push(("DNS", net.dns.join(", ")));
            }
            rows
        }
        _ => Vec::new(),
    }
}

fn open(items: Vec<Item>, may_wait: bool, cx: &mut App) {
    if items.is_empty() {
        return;
    }
    let keys = items.iter().map(|item| item.key.clone()).collect();
    open_summary(keys, Summary::from_items(&items), None, may_wait, cx);
}

enum Detail {
    Archive(std::path::PathBuf, Vec<std::path::PathBuf>),
    System(VirtualKind, &'static str),
    Hashes(std::path::PathBuf, u64),
}

fn open_summary(
    mut keys: Vec<String>, info: Summary, extra: Option<Detail>, may_wait: bool, cx: &mut App,
) {
    keys.sort();
    keys.dedup();
    if let Some(window) = open_window_for(&keys, true, cx)
        && window.update(cx, |_, window, _| window.activate_window()).is_ok()
    {
        return;
    }

    let display = match cx.active_window().map(|w| w.update(cx, |_, w, cx| w.display(cx).map(|d| d.id()))) {
        Some(Ok(display)) => display,
        Some(Err(_)) if may_wait => {
            cx.defer(move |cx| open_summary(keys, info, extra, false, cx));
            return;
        }
        _ => None,
    };
    let screen = display.and_then(|id| cx.find_display(id)).or_else(|| cx.primary_display()).map(|d| d.bounds().size);
    let [w, h] = fit_size([460., 420.], screen.map(|s| [f32::from(s.width), f32::from(s.height)]));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(display, size(px(w), px(h)), cx))),
        display_id: display,
        window_min_size: Some(size(px(330.), px(260.))),
        window_background: theme::cleartype_material(WindowBackgroundAppearance::MicaBackdrop),
        ..TitleBar::window_options()
    };
    match gpui_kit::open_window(options, cx, move |window, cx| {
        crate::glass::keep_out_of_capture(crate::look::window::hwnd_of(window));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let (system, hash, archive) = match extra {
            Some(Detail::System(kind, uri)) => (Some((kind, uri)), None, None),
            Some(Detail::Hashes(path, size)) => (None, Some(cx.new(|cx| crate::hash_panel::HashPanel::with_ftp_size(path, Some(size), cx))), None),
            Some(Detail::Archive(archive, paths)) => (None, None, Some((archive, paths))),
            None => (None, None, None),
        };
        let view = cx.new(|_| SummaryView { info, focus, settings: system.map(|(_, uri)| uri), hash });
        if let Some((archive, paths)) = archive {
            let work = cx.background_spawn(async move { archive::details(&archive, &paths) });
            let weak = view.downgrade();
            cx.spawn(async move |cx| {
                let (icon, rows) = work.await;
                let _ = weak.update(cx, |view, cx| {
                    view.info.icon = icon;
                    view.info.rows = rows;
                    cx.notify();
                });
            }).detach();
        }
        if let Some((kind, _)) = system {
            let work = cx.background_spawn(async move { system_rows(kind) });
            let weak = view.downgrade();
            cx.spawn(async move |cx| {
                let mut rows = work.await;
                if rows.is_empty() {
                    rows.push((t!("Durum"), t!("Kullanılamıyor").into()));
                }
                let _ = weak.update(cx, |view, cx| {
                    view.info.rows = rows;
                    cx.notify();
                });
            }).detach();
        }
        view
    }) {
        Ok((handle, _)) => OPEN.with(|o| o.borrow_mut().push((keys, true, handle))),
        Err(error) => log::error!("item properties: {error:#}"),
    }
}

struct Summary {
    name: String,
    icon: L,
    rows: Vec<(&'static str, String)>,
}

impl Summary {
    fn from_items(items: &[Item]) -> Self {
        match items {
            [item] => {
                let (kind, icon) = match item.network_kind {
                    Some(kind) => (kind.label_ru(), crate::icons::network_icon(kind)),
                    None if item.folder => (t!("Klasör"), L::Folder),
                    None => (t!("Dosya"), L::File),
                };
                let mut rows = vec![(t!("Tür"), item.type_label.clone().unwrap_or_else(|| kind.to_owned()))];
                if let Some(location) = item.location.as_ref().filter(|location| !location.is_empty()) {
                    let label = if item.deleted.is_some() || item.key.starts_with("bin:") {
                        t!("Özgün konum")
                    } else {
                        t!("Konum")
                    };
                    rows.push((label, location.clone()));
                }
                if let Some(bytes) = item.size {
                    rows.push((t!("Boyut"), crate::preview::size_and_bytes(bytes)));
                }
                for (label, timestamp) in [
                    (t!("Silinme tarihi"), item.deleted),
                    (t!("Değiştirme tarihi"), item.modified),
                    (t!("Oluşturma tarihi"), item.created),
                ] {
                    if let Some(timestamp) = timestamp {
                        rows.push((label, format::datetime_full(timestamp)));
                    }
                }
                Self { name: item.name.clone(), icon, rows }
            }
            many => {
                let name = crate::i18n::items(many.len());
                let network = many.iter().all(|item| item.network_kind.is_some());
                let mut rows = if network {
                    vec![("Сетевые устройства", many.len().to_string())]
                } else {
                    let folders = many.iter().filter(|item| item.folder).count();
                    vec![(t!("Dosyalar"), (many.len() - folders).to_string()), (t!("Klasörler"), folders.to_string())]
                };
                if let Some(size) = many.iter().try_fold(0_u64, |sum, item| sum.checked_add(item.size?)) {
                    rows.push((t!("Boyut"), crate::preview::size_and_bytes(size)));
                }
                if let Some(location) = many.first().and_then(|item| item.location.as_ref())
                    && many.iter().all(|item| item.location.as_ref() == Some(location))
                {
                    rows.push((t!("Konum"), location.clone()));
                }
                Self { name, icon: if network { L::Network } else { L::Files }, rows }
            }
        }
    }
}

struct SummaryView {
    info: Summary,
    focus: FocusHandle,
    settings: Option<&'static str>,
    hash: Option<Entity<crate::hash_panel::HashPanel>>,
}

impl Render for SummaryView {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_window(window);
        let title = format!("{} — {}", self.info.name, t!("Özellikler"));
        window.set_window_title(&title);
        v_flex()
            .size_full()
            .bg(p.window_bg)
            .text_color(p.text)
            .track_focus(&self.focus)
            .on_key_down(|ev: &KeyDownEvent, window, cx| {
                if matches!(ev.keystroke.key.as_str(), "escape" | "enter") {
                    window.remove_window();
                    cx.stop_propagation();
                }
            })
            .child(TitleBar::new().h(theme::TITLEBAR_H).bg(p.titlebar_bg)
                .child(div().max_w(px(252.)).truncate().text_xs().child(title)))
            .when(self.hash.is_none(), |view| view.child(h_flex().flex_shrink_0().gap_3().px_5().py_4()
                .child(Icon::new(self.info.icon).size(px(38.)).text_color(p.text_secondary))
                .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(self.info.name.clone()))))
            .child(v_flex().id("summary-properties").flex_1().min_h_0().overflow_y_scroll().px_5().pb_4()
                .children(self.hash.clone())
                .when(!self.info.rows.is_empty(), |body| {
                    body.child(card(&p, self.info.rows.iter().map(|(label, value)| row(&p, label, value.clone())).collect()))
                }))
            .child(h_flex().flex_shrink_0().justify_end().px_5().py_3().border_t_1().border_color(p.divider)
                .children(self.settings.map(|uri| {
                    crate::properties_view::link_button(&p, "system-settings", L::ExternalLink, t!("Windows Ayarları"))
                        .mr_auto()
                        .on_click(move |_, _, _| rf_win::sta::run(move |_| {
                            if let Err(error) = rf_win::shell::open(std::path::Path::new(uri)) {
                                log::warn!("system properties: {uri}: {error:#}");
                            }
                        }))
                }))
                .child(crate::path_controls::button(
                    div().id("close-item-properties").h(px(32.)).px_4().flex().items_center().text_sm().child(t!("Kapat")),
                    &p, true, crate::path_controls::ButtonTone::Selected,
                ).on_click(|_, window, _| window.remove_window())))
    }
}
