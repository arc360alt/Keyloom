//! Interactive pieces drawn by the main view: sliders, the color picker and the keyboard picture.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::{
    AnyElement, BoxShadow, Context, Div, FontWeight, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, Point, SharedString, Styled, Window, canvas, div, linear_color_stop,
    linear_gradient, point, prelude::*, px, relative,
};

use crate::app::{SliderFn, Studio, Tab};
use crate::theme;
use crate::widgets::{body, overline};

impl Studio {
    fn slider_value(&self, id: &'static str, pos: Point<Pixels>, min: f32, max: f32) -> Option<f32> {
        let bounds = *self.sliders.bounds.borrow().get(id)?;
        let w: f32 = bounds.size.width.into();
        if w <= 0.0 {
            return None;
        }
        let x: f32 = (pos.x - bounds.origin.x).into();
        Some(min + (x / w).clamp(0.0, 1.0) * (max - min))
    }

    pub fn on_drag_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((id, min, max, f)) = self.sliders.dragging.clone() {
            if ev.pressed_button != Some(MouseButton::Left) {
                self.sliders.dragging = None;
                return;
            }
            if let Some(v) = self.slider_value(id, ev.position, min, max) {
                f(self, v, false, cx);
                cx.notify();
            }
        }
    }

    pub fn on_drag_end(&mut self, ev: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((id, min, max, f)) = self.sliders.dragging.take() {
            if let Some(v) = self.slider_value(id, ev.position, min, max) {
                f(self, v, true, cx);
                cx.notify();
            }
        }
    }

    /// A Material slider. `track` replaces the default track (e.g. a hue gradient).
    pub fn slider<F: Fn(&mut Studio, f32, bool, &mut Context<Studio>) + 'static>(
        &self,
        id: &'static str,
        value: f32,
        min: f32,
        max: f32,
        track: Option<Div>,
        cx: &mut Context<Self>,
        on_change: F,
    ) -> impl IntoElement + use<F> {
        let frac = ((value - min) / (max - min)).clamp(0.0, 1.0);
        let bounds_map = self.sliders.bounds.clone();
        let f: SliderFn = Rc::new(on_change);
        let custom = track.is_some();
        let track = track.unwrap_or_else(|| {
            div()
                .h(px(4.))
                .w_full()
                .rounded(px(2.))
                .bg(theme::primary_alpha(0x3d))
                .child(div().h_full().w(relative(frac)).rounded(px(2.)).bg(theme::primary()))
        });
        div()
            .id(SharedString::from(id))
            .relative()
            .h(px(28.))
            .w_full()
            .flex()
            .items_center()
            .cursor_pointer()
            .child(
                canvas(move |b, _, _| {
                    bounds_map.borrow_mut().insert(id, b);
                }, |_, _, _, _| {})
                .absolute()
                .size_full(),
            )
            .child(track)
            .child(
                div()
                    .absolute()
                    .top(px(6.))
                    .left(relative(frac))
                    .ml(px(-8.))
                    .size(px(16.))
                    .rounded_full()
                    .when(custom, |d| d.bg(gpui::white()).border_2().border_color(gpui::rgb(0x121212)))
                    .when(!custom, |d| d.bg(theme::primary()))
                    .shadow_sm(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    if let Some(v) = this.slider_value(id, ev.position, min, max) {
                        f(this, v, false, cx);
                    }
                    this.sliders.dragging = Some((id, min, max, f.clone()));
                    cx.notify();
                }),
            )
    }

    pub fn labeled_slider(
        &self,
        label: &str,
        value_text: String,
        slider: impl IntoElement,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(px(13.))
                    .child(div().text_color(theme::text_medium()).child(label.to_string()))
                    .child(div().text_color(theme::text_high()).child(value_text)),
            )
            .child(slider)
    }

    /// Swatches, hue / saturation / brightness sliders and a hex field.
    pub fn color_picker(&self, cx: &mut Context<Self>) -> Div {
        let (h, s, v) = self.hsv;
        let current = self.color;
        let hue_track = {
            let stops = [0xff0000u32, 0xffff00, 0x00ff00, 0x00ffff, 0x0000ff, 0xff00ff, 0xff0000];
            let mut row = div().flex().h(px(10.)).w_full().rounded(px(5.)).overflow_hidden();
            for pair in stops.windows(2) {
                row = row.child(div().flex_1().h_full().bg(linear_gradient(
                    90.,
                    linear_color_stop(theme::hsla_of(pair[0]), 0.),
                    linear_color_stop(theme::hsla_of(pair[1]), 1.),
                )));
            }
            row
        };
        let sat_track = div().h(px(10.)).w_full().rounded(px(5.)).bg(linear_gradient(
            90.,
            linear_color_stop(theme::hsla_of(theme::hsv_to_rgb(h, 0., v.max(0.2))), 0.),
            linear_color_stop(theme::hsla_of(theme::hsv_to_rgb(h, 1., v.max(0.2))), 1.),
        ));
        let val_track = div().h(px(10.)).w_full().rounded(px(5.)).bg(linear_gradient(
            90.,
            linear_color_stop(theme::hsla_of(0x000000), 0.),
            linear_color_stop(theme::hsla_of(theme::hsv_to_rgb(h, s, 1.)), 1.),
        ));
        let swatches = div().flex().flex_wrap().gap(px(8.)).children(theme::SWATCHES.iter().enumerate().map(|(i, &c)| {
            div()
                .id(("swatch", i))
                .size(px(26.))
                .rounded_full()
                .bg(theme::rgb_u32(c))
                .cursor_pointer()
                .border_2()
                .border_color(if c == current { gpui::rgb(0xffffff) } else { gpui::rgba(0x00000000) })
                .hover(|s| s.shadow_md())
                .on_click(cx.listener(move |this, _, _, cx| this.set_color(c, cx)))
        }));
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .size(px(40.))
                            .flex_none()
                            .rounded_full()
                            .bg(theme::rgb_u32(current))
                            .border_1()
                            .border_color(theme::divider())
                            .shadow(vec![glow(current, 14.)]),
                    )
                    .child(div().w(px(130.)).child(self.hex_input.clone()))
                    .child(body("Enter a hex color, or pick one below").text_size(px(12.))),
            )
            .child(swatches)
            .child(self.labeled_slider(
                "Hue",
                format!("{:.0}°", h * 360.),
                self.slider("hue", h, 0., 1., Some(hue_track), cx, |this, x, _, cx| {
                    let (_, s, v) = this.hsv;
                    this.set_hsv((x.min(0.999), s, v), cx)
                }),
            ))
            .child(self.labeled_slider(
                "Saturation",
                format!("{:.0} %", s * 100.),
                self.slider("sat", s, 0., 1., Some(sat_track), cx, |this, x, _, cx| {
                    let (h, _, v) = this.hsv;
                    this.set_hsv((h, x, v), cx)
                }),
            ))
            .child(self.labeled_slider(
                "Brightness",
                format!("{:.0} %", v * 100.),
                self.slider("val", v, 0., 1., Some(val_track), cx, |this, x, _, cx| {
                    let (h, s, _) = this.hsv;
                    this.set_hsv((h, s, x), cx)
                }),
            ))
    }

    /// The keyboard drawn from the model's key map. In the Keys tab caps show what each key does on the
    /// current profile / layer; in the lighting tabs keys glow in their LED's color.
    pub fn keyboard_view(&self, max_w: f32, max_h: f32, colors: Option<&HashMap<i64, u32>>, cx: &mut Context<Self>) -> AnyElement {
        let Some(kb) = &self.kb else {
            return div().into_any_element();
        };
        if kb.keys.is_empty() {
            return body("This keyboard model has no key map.").into_any_element();
        }
        let keys_tab = self.tab == Tab::Keys;
        let items = drawable_keys(&kb.keys, keys_tab);
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for k in &items {
            x0 = x0.min(k.x);
            y0 = y0.min(k.y);
            x1 = x1.max(k.x + k.w);
            y1 = y1.max(k.y + k.h);
        }
        if let Some(sc) = &kb.screen {
            x0 = x0.min(sc.left);
            y0 = y0.min(sc.top);
            x1 = x1.max(sc.left + sc.width);
            y1 = y1.max(sc.top + sc.height);
        }
        let pad = 14.0;
        let scale = ((max_w - 2. * pad) / (x1 - x0)).min((max_h - 2. * pad) / (y1 - y0)).max(0.2);
        let width = (x1 - x0) * scale + 2. * pad;
        let height = (y1 - y0) * scale + 2. * pad;
        let tx = |x: f32| (x - x0) * scale + pad;
        let ty = |y: f32| (y - y0) * scale + pad;

        let layer = self.profile().map(|p| if self.fn_layer { &p.fn_keys } else { &p.keys });
        let selected = self.selected_key.clone();
        let live_limit = if self.tab == Tab::Live { kb.live_leds } else { i64::MAX };
        let font = (11.0 * scale / 0.62).clamp(8.5, 13.0);

        let mut case = div()
            .relative()
            .w(px(width))
            .h(px(height))
            .flex_none()
            .rounded(px(10.))
            .bg(theme::keyboard_case())
            .border_1()
            .border_color(gpui::rgb(0x2a2a2a))
            .shadow_lg();

        if let Some(sc) = &kb.screen {
            case = case.child(
                div()
                    .absolute()
                    .left(px(tx(sc.left) + 3.))
                    .top(px(ty(sc.top) + 3.))
                    .w(px(sc.width * scale - 6.))
                    .h(px(sc.height * scale - 6.))
                    .rounded(px(4.))
                    .bg(gpui::rgb(0x0b0b0b))
                    .border_1()
                    .border_color(gpui::rgb(0x333333))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(10.))
                    .text_color(theme::text_disabled())
                    .child("screen"),
            );
        }

        let mut knobs_drawn: HashSet<String> = HashSet::new();
        for (i, k) in items.iter().enumerate() {
            let is_knob = k.shape.as_deref() == Some("knob");
            if k.logic < 0 && !is_knob {
                // an LED without a key (light bar): only in the lighting views
                let color = colors.and_then(|c| c.get(&k.led)).copied().filter(|_| k.led < live_limit);
                let lit = color.filter(|c| *c != 0);
                let led = k.led;
                case = case.child(
                    div()
                        .id(("strip", i))
                        .absolute()
                        .left(px(tx(k.x) + 3.))
                        .top(px(ty(k.y) + 3.))
                        .w(px((k.w * scale - 6.).max(4.)))
                        .h(px((k.h * scale - 6.).max(4.)))
                        .rounded(px(4.))
                        .cursor_pointer()
                        .when_some(lit, |d, c| d.bg(theme::rgb_u32(c)).shadow(vec![glow(c, 14.)]))
                        .when(lit.is_none(), |d| d.bg(gpui::rgb(0x262626)).border_1().border_color(theme::key_cap_border()))
                        .hover(|s| s.border_color(gpui::rgb(0xffffff)))
                        .on_click(cx.listener(move |this, _, _, cx| this.paint_key(led, cx))),
                );
                continue;
            }
            if is_knob {
                let name = k.knob.clone().unwrap_or_default();
                if !knobs_drawn.insert(name.clone()) {
                    continue;
                }
                let d = (k.w.min(k.h) * scale - 6.).max(16.);
                let cxp = tx(k.x) + k.w * scale / 2.;
                let cyp = ty(k.y) + k.h * scale / 2.;
                let sel = selected
                    .as_ref()
                    .map(|s| kb.keys.iter().any(|o| &o.name == s && o.knob.as_deref() == Some(name.as_str())))
                    .unwrap_or(false);
                let press = kb.knobs.iter().find(|kn| kn.name == name).map(|kn| kn.press.clone()).unwrap_or(k.name.clone());
                case = case.child(
                    div()
                        .id(("knob", i))
                        .absolute()
                        .left(px(cxp - d / 2.))
                        .top(px(cyp - d / 2.))
                        .size(px(d))
                        .rounded_full()
                        .bg(linear_gradient(
                            160.,
                            linear_color_stop(theme::hsla_of(0x4a4a4a), 0.),
                            linear_color_stop(theme::hsla_of(0x1c1c1c), 1.),
                        ))
                        .border_2()
                        .border_color(if sel { theme::primary() } else { theme::key_cap_border() })
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(9.))
                        .text_color(theme::text_medium())
                        .child("◉")
                        .when(keys_tab, |d| {
                            d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                                this.selected_key = Some(press.clone());
                                cx.notify();
                            }))
                        }),
                );
                continue;
            }

            let left = tx(k.x) + 2.;
            let top = ty(k.y) + 2.;
            let w = (k.w * scale - 4.).max(8.);
            let h = (k.h * scale - 4.).max(8.);
            let is_sel = selected.as_deref() == Some(k.name.as_str());

            let mut cap = div()
                .id(("key", i))
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(w))
                .h(px(h))
                .rounded(px(5.))
                .overflow_hidden()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .cursor_pointer();

            if keys_tab {
                let binding = layer.and_then(|l| l.get(&k.name));
                let changed = binding.map(|b| b.changed).unwrap_or(false);
                let label = binding.map(|b| b.cap.clone()).unwrap_or_default();
                let show_orig = changed || (self.fn_layer && !label.is_empty() && label != k.show);
                cap = cap
                    .bg(if is_sel { theme::primary_alpha(0x40) } else { theme::key_cap() })
                    .border_1()
                    .border_color(if is_sel {
                        theme::primary()
                    } else if changed {
                        theme::primary_alpha(0x90)
                    } else {
                        theme::key_cap_border()
                    })
                    .border_b_4()
                    .hover(|s| s.bg(gpui::rgb(0x363636)))
                    .when(show_orig, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top(px(2.))
                                .left(px(4.))
                                .text_size(px((font - 2.5).max(7.)))
                                .text_color(theme::text_disabled())
                                .child(k.show.clone()),
                        )
                    })
                    .child(
                        div()
                            .px(px(2.))
                            .text_size(px(font))
                            .line_height(px(font + 2.))
                            .font_weight(if changed { FontWeight::BOLD } else { FontWeight::MEDIUM })
                            .text_color(if changed {
                                theme::primary()
                            } else if self.fn_layer && label.is_empty() {
                                theme::text_disabled()
                            } else {
                                theme::text_high()
                            })
                            .text_center()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(if label.is_empty() { k.show.clone() } else { label }),
                    );
                let name = k.name.clone();
                cap = cap.on_click(cx.listener(move |this, _, _, cx| {
                    this.selected_key = Some(name.clone());
                    cx.notify();
                }));
            } else {
                let has_led = k.led >= 0 && k.led < live_limit;
                let color = colors.and_then(|c| c.get(&k.led)).copied().filter(|_| has_led);
                match color {
                    Some(c) if c != 0 => {
                        cap = cap
                            .bg(theme::rgb_u32(c))
                            .border_1()
                            .border_color(gpui::rgba(0xffffff40))
                            .shadow(vec![glow(c, 10.)])
                            .text_color(theme::text_on(c));
                    }
                    _ => {
                        cap = cap
                            .bg(gpui::rgb(0x202020))
                            .border_1()
                            .border_color(theme::key_cap_border())
                            .text_color(if has_led { theme::text_medium() } else { theme::text_disabled() });
                    }
                }
                cap = cap
                    .child(
                        div()
                            .text_size(px((font - 1.).max(8.)))
                            .font_weight(FontWeight::MEDIUM)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(k.show.clone()),
                    )
                    .hover(|s| s.border_color(gpui::white()));
                if has_led {
                    let led = k.led;
                    cap = cap.on_click(cx.listener(move |this, _, _, cx| this.paint_key(led, cx)));
                }
            }
            case = case.child(cap);
        }
        case.into_any_element()
    }

    pub fn legend(&self, items: &[(&str, gpui::Rgba)]) -> Div {
        div().flex().gap(px(16.)).children(items.iter().map(|(t, c)| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(div().size(px(10.)).rounded(px(2.)).border_1().border_color(*c))
                .child(overline(t))
        }))
    }
}

pub fn glow(c: u32, radius: f32) -> BoxShadow {
    BoxShadow {
        color: theme::hsla_of(c).opacity(0.55),
        offset: point(px(0.), px(0.)),
        blur_radius: px(radius),
        spread_radius: px(0.),
    }
}

/// The entries worth drawing, with sizes evened out:
/// - some models' key maps give keys only their label area (half the row height); those are made full height
/// - LEDs without a key (logic -1) are light bars (side strips); ones inside a key (a second LED under it) are
///   dropped, and on the Keys tab all of them are.
fn drawable_keys(keys: &[crate::app::KeyInfo], keys_tab: bool) -> Vec<crate::app::KeyInfo> {
    let real: Vec<&crate::app::KeyInfo> =
        keys.iter().filter(|k| k.logic >= 0 && k.shape.as_deref() != Some("knob")).collect();
    let median = |mut v: Vec<f32>| -> f32 {
        if v.is_empty() {
            return 0.;
        }
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[v.len() / 2]
    };
    let unit_w = {
        let mut w: Vec<f32> = real.iter().map(|k| k.w).collect();
        w.sort_by(|a, b| a.partial_cmp(b).unwrap());
        w.get(w.len() / 4).copied().unwrap_or(0.)
    };
    let med_h = median(real.iter().map(|k| k.h).collect());
    // row pitch: the most common gap between distinct key tops
    let mut tops: Vec<f32> = real.iter().map(|k| k.y.round()).collect();
    tops.sort_by(|a, b| a.partial_cmp(b).unwrap());
    tops.dedup();
    let pitch = median(tops.windows(2).map(|w| w[1] - w[0]).filter(|d| *d > 4.).collect());
    let grow = med_h > 0. && unit_w > 0. && med_h < 0.7 * unit_w && pitch > med_h * 1.4;
    let new_h = if grow { (pitch - 2.).min(unit_w) } else { 0. };

    let mut out: Vec<crate::app::KeyInfo> = vec![];
    for k in keys {
        let mut k = k.clone();
        let knob = k.shape.as_deref() == Some("knob");
        if k.logic >= 0 && !knob && grow && (k.h - med_h).abs() < 1. {
            k.h = new_h;
        }
        out.push(k);
    }
    let rects: Vec<(f32, f32, f32, f32)> =
        out.iter().filter(|k| k.logic >= 0).map(|k| (k.x, k.y, k.x + k.w, k.y + k.h)).collect();
    out.retain(|k| {
        if k.logic >= 0 || k.shape.as_deref() == Some("knob") {
            return true;
        }
        if keys_tab || k.led < 0 {
            return false;
        }
        let (cx, cy) = (k.x + k.w / 2., k.y + k.h / 2.);
        !rects.iter().any(|(l, t, r, b)| cx > *l && cx < *r && cy > *t && cy < *b)
    });
    out
}
