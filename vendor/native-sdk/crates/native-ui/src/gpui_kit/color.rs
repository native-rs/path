//! Choosing an accent: the colour wheel, and the wheel with a sample of the result.

use super::{Button, Handler, NativeTheme, dip, focus_stop, gpui_rgb, handler, kept, sub_id};
use crate::{Accent, Profile, Rgb, ThemeMode};
use gpui::{
    App, Bounds, ElementId, Image, ImageFormat, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, RenderOnce, SharedString, Window, canvas, div,
    img, prelude::*, px,
};
use std::{cell::RefCell, sync::Arc};

/// The wheel is drawn once at this many pixels a side, enough for a 200 % screen.
const WHEEL_PIXELS: u32 = 2 * 168;

/// The colour wheel: hue around it, saturation from the centre to the rim. Brightness is
/// not chosen: [`Accent::Custom`] makes the colour lighter or darker until it reads in the
/// theme in use.
///
/// Arrows left and right turn the hue by 5°, up and down change the saturation by 5 %.
#[derive(IntoElement)]
pub struct ColorWheel {
    id: ElementId,
    color: Rgb,
    disabled: bool,
    on_change: Option<Handler<Rgb>>,
}

impl ColorWheel {
    pub fn new(id: impl Into<ElementId>, color: Rgb) -> Self {
        Self {
            id: id.into(),
            color,
            disabled: false,
            on_change: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Called with the colour under the pointer while it is dragged, and after an arrow key.
    pub fn on_change(mut self, f: impl Fn(&Rgb, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(handler(f));
        self
    }
}

/// The colour at `position` of a wheel that fills `area`; outside the rim, the nearest one.
fn color_at(position: Point<Pixels>, area: Bounds<Pixels>) -> Rgb {
    let radius = (f32::from(area.size.width) / 2.0).max(1.0);
    let centre = area.center();
    let (dx, dy) = (
        f32::from(position.x - centre.x),
        f32::from(position.y - centre.y),
    );
    Rgb::from_wheel(dy.atan2(dx).to_degrees(), dx.hypot(dy) / radius)
}

impl RenderOnce for ColorWheel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = NativeTheme::get(cx).tokens;
        let m = theme.metrics;
        let (focus, visible) = focus_stop(self.id.clone(), window, cx);
        let bounds = window.use_keyed_state(sub_id(&self.id, "bounds"), cx, |_, _| {
            Bounds::<Pixels>::default()
        });
        let (dragging, _) = kept(sub_id(&self.id, "drag"), window, cx, || false);
        let (hue, saturation) = self.color.wheel();
        // White has no hue of its own: at the centre the hue turned to last is kept here,
        // so the arrows still turn it and the next step outwards goes that way.
        let (turned, kept_hue) = kept(sub_id(&self.id, "hue"), window, cx, || hue);
        let hue = if saturation == 0.0 { kept_hue } else { hue };
        let size = f32::from(m.color_wheel_size);
        let thumb = f32::from(m.color_wheel_thumb);
        let reach = size / 2.0 * saturation;
        let (left, top) = (
            size / 2.0 + reach * hue.to_radians().cos() - thumb / 2.0,
            size / 2.0 + reach * hue.to_radians().sin() - thumb / 2.0,
        );
        let mut root = div()
            .id(self.id)
            .relative()
            .flex_none()
            .size(px(size))
            .rounded(px(size / 2.0))
            .when(self.disabled, |s| s.opacity(theme.wash.disabled_opacity))
            .child(img(wheel_image()).size_full())
            .child({
                let bounds = bounds.clone();
                let (drag, change) = (dragging.clone(), self.on_change.clone());
                canvas(
                    move |area, _, cx| bounds.update(cx, |b, _| *b = area),
                    move |area, _, window, _| {
                        // A drag follows the pointer anywhere in the window until release.
                        let Some(change) = change else { return };
                        let moved = drag.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase == gpui::DispatchPhase::Bubble && *moved.read(cx) {
                                change(&color_at(event.position, area), window, cx);
                            }
                        });
                        window.on_mouse_event(move |_: &gpui::MouseUpEvent, _, _, cx| {
                            if *drag.read(cx) {
                                drag.update(cx, |d, _| *d = false);
                            }
                        });
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full()
            })
            .child(
                // The mark of the chosen point: the colour itself in a ring of `paper`.
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .size(px(thumb))
                    .rounded(px(thumb / 2.0))
                    .p(dip(if visible {
                        m.focus_width
                    } else {
                        m.hairline_width
                    }))
                    .bg(gpui_rgb(if visible {
                        theme.colors.focus
                    } else {
                        theme.colors.edge
                    }))
                    .child(
                        div()
                            .size_full()
                            .rounded(px(thumb / 2.0))
                            .p(px(2.0))
                            .bg(gpui_rgb(theme.colors.paper))
                            .child(
                                div()
                                    .size_full()
                                    .rounded(px(thumb / 2.0))
                                    .bg(gpui_rgb(Rgb::from_wheel(hue, saturation))),
                            ),
                    ),
            );
        let (Some(change), false) = (self.on_change, self.disabled) else {
            return root;
        };
        root = root
            .track_focus(&focus)
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, {
                let change = change.clone();
                move |event: &MouseDownEvent, window, cx| {
                    dragging.update(cx, |d, _| *d = true);
                    change(&color_at(event.position, *bounds.read(cx)), window, cx)
                }
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let (hue, saturation) = match event.keystroke.key.as_str() {
                    "left" => (hue - 5.0, saturation),
                    "right" => (hue + 5.0, saturation),
                    "up" => (hue, saturation + 0.05),
                    "down" => (hue, saturation - 0.05),
                    _ => return,
                };
                cx.stop_propagation();
                turned.update(cx, |kept, _| *kept = hue.rem_euclid(360.0));
                change(&Rgb::from_wheel(hue, saturation), window, cx);
            });
        root
    }
}

/// The wheel as a picture, made once for the thread that draws.
fn wheel_image() -> Arc<Image> {
    thread_local! {
        static WHEEL: RefCell<Option<Arc<Image>>> = const { RefCell::new(None) };
    }
    WHEEL.with(|wheel| {
        wheel
            .borrow_mut()
            .get_or_insert_with(|| {
                Arc::new(Image::from_bytes(
                    ImageFormat::Png,
                    png(WHEEL_PIXELS, &wheel_pixels(WHEEL_PIXELS)),
                ))
            })
            .clone()
    })
}

/// RGBA rows of the wheel, `side` pixels a side, with a smooth rim.
pub(crate) fn wheel_pixels(side: u32) -> Vec<u8> {
    let radius = side as f32 / 2.0;
    let mut pixels = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            let (dx, dy) = (x as f32 + 0.5 - radius, y as f32 + 0.5 - radius);
            let distance = dx.hypot(dy);
            let color = Rgb::from_wheel(dy.atan2(dx).to_degrees(), distance / radius);
            let alpha = ((radius - distance + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
            let (r, g, b) = color.components();
            pixels.extend([r, g, b, alpha]);
        }
    }
    pixels
}

/// A PNG of `side` × `side` RGBA pixels, stored without compression: the picture is made
/// once and read once, so a codec is not worth a dependency.
pub(crate) fn png(side: u32, rgba: &[u8]) -> Vec<u8> {
    let row = side as usize * 4;
    let mut raw = Vec::with_capacity(rgba.len() + side as usize);
    for line in rgba.chunks_exact(row) {
        raw.push(0);
        raw.extend_from_slice(line);
    }
    // zlib: header, stored blocks of up to 65535 bytes, Adler-32 of the data.
    let mut data = vec![0x78, 0x01];
    let mut blocks = raw.chunks(0xffff).peekable();
    while let Some(block) = blocks.next() {
        data.push(u8::from(blocks.peek().is_none()));
        let length = block.len() as u16;
        data.extend(length.to_le_bytes());
        data.extend((!length).to_le_bytes());
        data.extend_from_slice(block);
    }
    let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), byte| {
        let a = (a + u32::from(*byte)) % 65521;
        (a, (b + a) % 65521)
    });
    data.extend(((b << 16) | a).to_be_bytes());

    let mut header = Vec::with_capacity(13);
    header.extend(side.to_be_bytes());
    header.extend(side.to_be_bytes());
    // 8 bits a channel, RGBA, no interlace.
    header.extend([8, 6, 0, 0, 0]);
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    for (kind, body) in [
        (b"IHDR", &header[..]),
        (b"IDAT", &data[..]),
        (b"IEND", &[][..]),
    ] {
        out.extend((body.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        let crc = crc32(&out[start..]);
        out.extend(crc.to_be_bytes());
    }
    out
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
            (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg())
        })
    })
}

/// The choice of an accent: the wheel, a sample of the main button and of a selected row in
/// the theme in use, the colour as `#RRGGBB`, and the way back to the program's own colour.
///
/// `accent` is what is chosen now and `own` what Design gives the program
/// ([`Accent::of_app`]). The program stores the change ([`Profile::with_app_accent`]) and
/// applies it; nothing is kept here.
#[derive(IntoElement)]
pub struct AccentPicker {
    id: ElementId,
    accent: Accent,
    own: Accent,
    button: SharedString,
    row: SharedString,
    reset: SharedString,
    on_change: Option<Handler<Accent>>,
}

impl AccentPicker {
    /// `button` and `row` are the words on the two samples, `reset` the label of the
    /// button that returns the program's own colour.
    pub fn new(
        id: impl Into<ElementId>,
        accent: Accent,
        own: Accent,
        button: impl Into<SharedString>,
        row: impl Into<SharedString>,
        reset: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            accent,
            own,
            button: button.into(),
            row: row.into(),
            reset: reset.into(),
            on_change: None,
        }
    }

    /// Called with the accent to store: a custom colour from the wheel, or `own`.
    pub fn on_change(mut self, f: impl Fn(&Accent, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(handler(f));
        self
    }
}

impl RenderOnce for AccentPicker {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let native = NativeTheme::get(cx);
        let (scheme, theme) = (native.scheme, native.tokens);
        let m = theme.metrics;
        // The sample shows the accent being chosen, which may belong to another program.
        let sample = Profile {
            mode: match scheme {
                crate::ColorScheme::Light => ThemeMode::Light,
                crate::ColorScheme::Dark => ThemeMode::Dark,
            },
            accent: self.accent,
            ..native.profile
        }
        .theme(false)
        .colors;
        let shown = self.accent.colors(scheme).action;
        // The point on the wheel is the colour as chosen, not as corrected for the theme.
        let point = match self.accent {
            Accent::Custom(color) => color,
            named => named.colors(crate::ColorScheme::Light).action,
        };
        let pill = |fill: Rgb, text: Rgb, label: SharedString| {
            div()
                .h(dip(m.button_height))
                .px(dip(m.gap_md))
                .flex()
                .items_center()
                .rounded(dip(m.control_radius))
                .bg(gpui_rgb(fill))
                .text_color(gpui_rgb(text))
                .text_size(dip(theme.typography.body_size))
                .child(label)
        };
        let (change, reset, own) = (self.on_change.clone(), self.on_change, self.own);
        // In a narrow place the samples go under the wheel instead of being cut off.
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(dip(m.gap_xl))
            .child({
                let mut wheel = ColorWheel::new(sub_id(&self.id, "wheel"), point);
                if let Some(change) = change {
                    wheel = wheel.on_change(move |color: &Rgb, window, cx| {
                        change(&Accent::Custom(*color), window, cx)
                    });
                }
                wheel
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(dip(m.gap_sm))
                    .min_w(dip(m.sidebar_width))
                    .child(pill(sample.action, sample.action_text, self.button))
                    .child(pill(sample.selected, sample.ink, self.row).w_full())
                    .child(
                        div()
                            .text_size(dip(theme.typography.secondary_size))
                            .text_color(gpui_rgb(theme.colors.muted))
                            .child(SharedString::from(format!("#{:06X}", shown.hex()))),
                    )
                    .child({
                        let mut button = Button::new(sub_id(&self.id, "reset"), self.reset)
                            .disabled(self.accent == own);
                        if let Some(reset) = reset {
                            button = button.on_click(move |_, window, cx| reset(&own, window, cx));
                        }
                        button
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_picture_is_a_png_of_the_whole_disc() {
        let side = 16;
        let pixels = wheel_pixels(side);
        assert_eq!(pixels.len(), (side * side * 4) as usize);
        // Corners are outside the disc, the centre is opaque and nearly white.
        assert_eq!(pixels[3], 0);
        let centre = ((side / 2 * side + side / 2) * 4) as usize;
        assert_eq!(pixels[centre + 3], 255);
        assert!(pixels[centre..centre + 3].iter().all(|c| *c > 220));
        let file = png(side, &pixels);
        assert_eq!(&file[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&file[file.len() - 8..file.len() - 4], b"IEND");
        // The check value of the empty IEND chunk is known.
        assert_eq!(&file[file.len() - 4..], [0xae, 0x42, 0x60, 0x82]);
    }

    #[test]
    fn pointer_picks_hue_by_angle_and_saturation_by_distance() {
        let area = Bounds::new(
            gpui::point(px(100.0), px(50.0)),
            gpui::size(px(168.0), px(168.0)),
        );
        let at = |x: f32, y: f32| color_at(gpui::point(px(x), px(y)), area);
        assert_eq!(at(184.0, 134.0), Rgb::from_hex(0xffffff));
        assert_eq!(at(268.0, 134.0), Rgb::from_hex(0xff0000));
        // Beyond the rim the nearest colour of the rim is taken.
        assert_eq!(at(900.0, 134.0), Rgb::from_hex(0xff0000));
        assert_eq!(at(100.0, 134.0), Rgb::from_hex(0x00ffff));
    }
}
