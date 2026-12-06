//! Lighting and device pages for keyboards driven by drivers.py (Redragon, Royal Kludge, QMK/VIA, Razer, Logitech): the keyboard
//! stores one lighting mode with brightness / speed / color, all written right away.

use gpui::{AnyElement, Context, ParentElement, Styled, div, prelude::*, px, uniform_list};
use serde_json::json;

use crate::app::Studio;
use crate::theme;
use crate::ui::info_row;
use crate::widgets::*;

impl Studio {
    pub fn hw_lighting_tab(&mut self, vw: f32, vh: f32, cx: &mut Context<Self>) -> AnyElement {
        let hw = self.hw.clone().unwrap_or_default();
        let Some(light) = hw.lighting.clone() else {
            return div()
                .p(px(24.))
                .child(card().p(px(24.)).child(body("This keyboard's lighting can't be changed from here.")))
                .into_any_element();
        };
        let st = light.state.clone();
        let mode = light.modes.iter().find(|m| m.id == st.mode).cloned();
        let custom = light.custom_mode == Some(st.mode);
        let random_ok = light.has_random && mode.as_ref().and_then(|m| m.random).unwrap_or(true);
        let random_on = st.random && random_ok;
        let panel_w = 380.;

        // keyboard preview: painted colors in Custom mode, the chosen color otherwise
        let left_w = (vw - panel_w - 24. * 3.).max(420.);
        let kb_h = (vh - 64. - 48. - 200.).clamp(220., 460.);
        let fill = crate::app::parse_hex(&st.color).unwrap_or(0xffffff);
        let colors: std::collections::HashMap<i64, u32> = if hw.paint && custom {
            self.hw_paint.clone()
        } else if mode.as_ref().map(|m| m.color).unwrap_or(false) && !random_on {
            self.kb.as_ref().map(|k| k.keys.iter().map(|k| (k.led, fill)).collect()).unwrap_or_default()
        } else {
            Default::default()
        };
        let keyboard = self.keyboard_view(left_w - 32., kb_h, Some(&colors), cx);
        // mice and other devices without a key layout (Logitech): no picture to show
        let has_keys = self.kb.as_ref().map(|k| !k.keys.is_empty()).unwrap_or(false);

        let custom_label = light
            .custom_mode
            .and_then(|m| light.modes.iter().find(|x| x.id == m))
            .map(|m| m.label.clone())
            .unwrap_or_else(|| "Custom".into());
        // Writing per-key colors also selects the per-key effect, so the buttons only exist while it's selected.
        let saved_note = card().flex_none().child(div().flex().items_center().gap(px(10.)).p(px(16.))
            .child(icon("check", 20., theme::success()))
            .child(div().max_w(px(left_w - 110.)).child(body(if hw.driver == "logitech" {
                "Effects are applied through Solaar as soon as you pick them. Solaar sets them again whenever the \
                 device reconnects, as long as it's running in the background."
                    .to_string()
            } else {
                format!(
                    "Effects and settings are saved to the keyboard as soon as you pick them, and stay after unplugging.{}",
                    if hw.paint && !custom { format!(" To color keys one by one, pick {}.", custom_label) } else { String::new() }
                )
            }))));
        // devices without a key layout (mice etc.): a swatch of the current effect instead of a keyboard picture
        let swatch = {
            let label = mode.as_ref().map(|m| m.label.clone()).unwrap_or_default();
            let shows = mode.as_ref().map(|m| m.color).unwrap_or(false) && !random_on;
            let area = div().h(px(120.)).w_full().rounded(px(8.));
            let area = if shows {
                area.bg(gpui::rgb(fill)).shadow(vec![crate::controls::glow(fill, 24.)])
            } else if mode.as_ref().map(|m| m.speed).unwrap_or(false) {
                area.bg(gpui::linear_gradient(90., gpui::linear_color_stop(gpui::rgb(0xff3d71), 0.), gpui::linear_color_stop(gpui::rgb(0x3d8bff), 1.)))
            } else {
                area.bg(gpui::rgba(0xffffff14))
            };
            card().flex_none().p(px(16.)).gap(px(12.))
                .child(area)
                .child(div().flex().justify_between().text_size(px(14.))
                    .child(label)
                    .child(div().text_color(theme::text_medium()).child(if shows { format!("#{}", st.color.trim_start_matches('#')) } else { String::new() })))
        };
        let paint_card = (hw.paint && custom).then(|| {
            card().flex_none()
                .child(card_header("Per-key colors", Some("Pick a color, click keys to paint them, then write the colors to the keyboard".into())))
                .child(div().flex().gap(px(8.)).px(px(16.)).pb(px(16.))
                    .child(button("hw-fill", "Fill all", Btn::Outlined, Some("fill"), true, cx.listener(|this, _, _, cx| {
                        let c = this.color;
                        let leds: Vec<i64> = this.kb.as_ref().map(|k| k.keys.iter().map(|k| k.led).collect()).unwrap_or_default();
                        for l in leds {
                            this.hw_paint.insert(l, c);
                        }
                        cx.notify();
                    })))
                    .child(button("hw-clear", "Clear", Btn::Text, Some("undo"), true, cx.listener(|this, _, _, cx| {
                        this.hw_paint.clear();
                        cx.notify();
                    })))
                    .child(div().flex_1())
                    .child(button("hw-write-paint", "Write colors", Btn::Contained, Some("upload"), self.busy.is_none(), cx.listener(|this, _, _, cx| this.hw_write_paint(cx)))))
        });

        let left = div()
            .id("hw-light-left")
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(16.))
            .p(px(24.))
            .overflow_y_scroll()
            .h_full()
            .min_h_0()
            .when(has_keys, |d| d.child(card().flex_none().p(px(16.)).items_center().child(keyboard)))
            .when(!has_keys, |d| d.child(swatch))
            .when_some(self.busy.clone(), |d, b| d.child(card().child(div().p(px(12.)).child(body(format!("{}…", b.label))))))
            .when(!(hw.paint && custom), |d| d.child(saved_note))
            .children(paint_card)
            .when(!hw.lighting_note.is_empty(), |d| d.child(body(hw.lighting_note.clone()).text_size(px(12.))));

        // modes (virtualized: VIA's RGB matrix has 40+)
        let modes = std::rc::Rc::new(light.modes.clone());
        let n = modes.len();
        let cur = st.mode;
        let mode_list = uniform_list("hw-modes", n, cx.processor(move |_this, range: std::ops::Range<usize>, _w, cx| {
            range
                .map(|i| {
                    let m = &modes[i];
                    let id = m.id;
                    list_row(("hw-mode", i), m.id == cur)
                        .w_full()
                        .h(px(40.))
                        .child(div().flex_1().text_size(px(14.)).child(m.label.clone()))
                        .when(m.id == cur, |d| d.child(icon("check", 18., theme::primary())))
                        .on_click(cx.listener(move |this, _, _, cx| this.hw_light(json!({"mode": id}), cx)))
                })
                .collect::<Vec<_>>()
        }))
        .h(px((n as f32 * 40.).min(320.)))
            // keep the wheel inside the list: the page around it scrolls too
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation());

        let shows_color = mode.as_ref().map(|m| m.color).unwrap_or(true);
        let shows_speed = mode.as_ref().map(|m| m.speed).unwrap_or(true) && light.speed_max > 0;
        let shows_bright = mode.as_ref().map(|m| m.brightness).unwrap_or(true) && light.brightness_max > 0;
        let (bmax, smax) = (light.brightness_max as f32, light.speed_max as f32);
        let speed_min = light.speed_min.map(|m| m as f32).unwrap_or(if light.speed_max <= 5 { 1. } else { 0. });

        let mut controls = div().flex().flex_col().gap(px(14.)).px(px(16.)).pb(px(16.));
        if shows_bright {
            controls = controls.child(self.labeled_slider(
                "Brightness",
                format!("{} / {}", st.brightness, light.brightness_max),
                self.slider("hw-bright", st.brightness as f32, 0., bmax, None, cx, |this, v, done, cx| {
                    let v = v.round() as i64;
                    if let Some(l) = this.hw.as_mut().and_then(|h| h.lighting.as_mut()) {
                        l.state.brightness = v;
                    }
                    if done {
                        this.hw_light(json!({"brightness": v}), cx);
                    }
                    cx.notify();
                }),
            ));
        }
        if shows_speed {
            controls = controls.child(self.labeled_slider(
                "Speed",
                format!("{} / {}", st.speed, light.speed_max),
                self.slider("hw-speed", st.speed as f32, speed_min, smax, None, cx, |this, v, done, cx| {
                    let v = v.round() as i64;
                    if let Some(l) = this.hw.as_mut().and_then(|h| h.lighting.as_mut()) {
                        l.state.speed = v;
                    }
                    if done {
                        this.hw_light(json!({"speed": v}), cx);
                    }
                    cx.notify();
                }),
            ));
        }
        if light.has_sleep {
            controls = controls.child(self.labeled_slider(
                "Sleep after",
                format!("{} / 5", st.sleep),
                self.slider("hw-sleep", st.sleep as f32, 1., 5., None, cx, |this, v, done, cx| {
                    let v = v.round() as i64;
                    if let Some(l) = this.hw.as_mut().and_then(|h| h.lighting.as_mut()) {
                        l.state.sleep = v;
                    }
                    if done {
                        this.hw_light(json!({"sleep": v}), cx);
                    }
                    cx.notify();
                }),
            ));
        }
        if random_ok && shows_color {
            let random = random_on;
            controls = controls.child(div().flex().gap(px(8.))
                .child(chip("hw-fixed", "One color", !random, cx.listener(|this, _, _, cx| this.hw_light(json!({"random": false}), cx))))
                .child(chip("hw-random", "Random colors", random, cx.listener(|this, _, _, cx| this.hw_light(json!({"random": true}), cx)))));
        }
        if shows_color || (hw.paint && custom) {
            controls = controls.child(self.color_picker(cx));
            if shows_color && !(hw.paint && custom) {
                controls = controls.child(div().flex().child(button("hw-apply-color", "Use this color", Btn::Contained, Some("palette"), true, cx.listener(|this, _, _, cx| {
                    let c = format!("{:06x}", this.color);
                    this.hw_light(json!({"color": c, "random": false}), cx)
                }))));
            }
        }

        let right = div()
            .id("hw-light-right")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(panel_w))
            .gap(px(16.))
            .p(px(24.))
            .pl(px(0.))
            .h_full()
            .min_h_0()
            .overflow_y_scroll()
            .child(card().flex_none().child(card_header("Effect", Some(if hw.driver == "logitech" { format!("Applied through Solaar · {}", hw.driver_label) } else { format!("Stored in the keyboard · {}", hw.driver_label) }))).child(mode_list).child(div().h(px(8.))))
            .child(card().flex_none().child(card_header("Settings", None)).child(controls))
            .child(div().flex_none().h(px(8.)));

        div().flex().size_full().child(left).child(right).into_any_element()
    }

    pub fn hw_device_tab(&mut self, _cx: &mut Context<Self>) -> AnyElement {
        let dev = self.dev.clone().unwrap_or_default();
        let hw = self.hw.clone().unwrap_or_default();
        let kb = self.kb.clone();
        div()
            .id("hw-device")
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(24.))
            .max_w(px(760.))
            .overflow_y_scroll()
            .child(
                card()
                    .child(card_header("Keyboard", None))
                    .child(div().flex().flex_col().gap(px(6.)).px(px(16.)).pb(px(16.))
                        .child(info_row("Name", dev.title()))
                        .child(info_row("Driver", hw.driver_label.clone()))
                        .child(info_row("USB ID", dev.usb_id.clone().unwrap_or_default()))
                        .child(info_row("Keys", kb.map(|k| k.keys.len().to_string()).unwrap_or_default()))
                        .child(info_row("Key layers", hw.slots.iter().map(|s| s.label.clone()).collect::<Vec<_>>().join(", ")))
                        .child(info_row("Device node", dev.path.clone()))),
            )
            .child(card().child(card_header("About this driver", None)).child(div().px(px(16.)).pb(px(16.)).child(body(match hw.driver.as_str() {
                "via" => "QMK keyboards with VIA enabled: the layout comes from the VIA keyboard definitions (usevia.app); keys and lighting are read from and written to the keyboard directly, like in VIA.",
                "rk" => "Royal Kludge and related SinoWealth keyboards: layouts and key codes come from the Rangoli project (github.com/rnayabed/rangoli). The keyboard can't report its settings, so the last ones written from here are shown.",
                "redragon" => "Redragon Antonium Pro 108: based on the REDriver reverse engineering (USB captures of the official software). The keyboard can't report its settings, so the last ones written from here are shown.",
                "logitech" => "Logitech mice, keyboards and other HID++ devices through Solaar (pwr-solaar.github.io/Solaar), which you install from your distribution. Keyloom runs your Solaar installation for every read and write, the same way `solaar config` does, so a running Solaar window and its saved settings stay in step.",
                "razer" => "Razer devices through the OpenRazer kernel driver (openrazer.github.io), which you install from your distribution. Only the effects the driver offers for this model are listed; matrix sizes come from OpenRazer and key positions from Polychromatic's device maps. Razer keyboards can't remap keys in hardware.",
                _ => "",
            }))))
            .into_any_element()
    }
}
