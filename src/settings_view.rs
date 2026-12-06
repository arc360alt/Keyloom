//! Generic device settings (Logitech through Solaar): every setting the driver reports, drawn by kind. Switches for
//! on/off, chips or a picker dialog for choices, sliders for numbers, and one row per key for per-key settings.
//! Each change is written to the device right away.

use std::cell::RefCell;
use std::collections::HashMap;

use gpui::{AnyElement, Context, Div, ParentElement, Styled, div, prelude::*, px};
use serde_json::{Value, json};

use crate::app::{HwChoice, HwSetting, Studio};
use crate::theme;
use crate::widgets::*;

/// Choice lists up to this long are chips; longer ones open a picker.
const MAX_CHIPS: usize = 6;

thread_local! {
    static IDS: RefCell<HashMap<String, &'static str>> = RefCell::new(HashMap::new());
}

/// Sliders key their bounds by `&'static str`: give each setting one, made once and kept.
fn static_id(s: String) -> &'static str {
    IDS.with(|m| *m.borrow_mut().entry(s.clone()).or_insert_with(|| Box::leak(s.into_boxed_str())))
}

fn choice_label(choices: &[HwChoice], v: &Value) -> String {
    v.as_i64()
        .and_then(|i| choices.iter().find(|c| c.id == i))
        .map(|c| c.label.clone())
        .unwrap_or_else(|| "—".into())
}

fn setting_card(s: &HwSetting) -> Div {
    card().child(
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .px(px(16.))
            .pt(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().text_size(px(16.)).font_weight(gpui::FontWeight::MEDIUM).child(s.label.clone()))
                    .when(s.unreadable, |d| d.child(badge("Couldn't read", theme::warning()))),
            )
            .when(!s.description.is_empty(), |d| {
                d.child(div().text_size(px(13.)).text_color(theme::text_medium()).child(s.description.clone()))
            }),
    )
}

impl Studio {
    pub fn hw_settings_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let settings = self.hw.as_ref().map(|h| h.settings.clone()).unwrap_or_default();
        let mut col = div()
            .id("hw-settings")
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .p(px(24.))
                    .max_w(px(760.))
                    .w_full()
                    .mx_auto()
                    .child(body("Changes are written to the device as soon as you make them, through Solaar.")),
            );
        let mut list = div().flex().flex_col().gap(px(12.)).px(px(24.)).pb(px(24.)).max_w(px(760.)).w_full().mx_auto();
        for s in settings {
            list = list.child(self.setting_view(&s, cx));
        }
        col = col.child(list);
        col.into_any_element()
    }

    fn setting_view(&self, s: &HwSetting, cx: &mut Context<Self>) -> AnyElement {
        let name = s.name.clone();
        let body_div = div().px(px(16.)).pb(px(14.)).pt(px(8.));
        match s.kind.as_str() {
            "toggle" => {
                let on = s.value.as_bool().unwrap_or(false);
                let n = name.clone();
                card()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(16.))
                            .p(px(16.))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(2.))
                                    .child(div().text_size(px(16.)).font_weight(gpui::FontWeight::MEDIUM).child(s.label.clone()))
                                    .when(!s.description.is_empty(), |d| {
                                        d.child(div().text_size(px(13.)).text_color(theme::text_medium()).child(s.description.clone()))
                                    }),
                            )
                            .child(switch(gpui::SharedString::from(format!("sw-{name}")), on, !s.unreadable || s.value.is_boolean(),
                                cx.listener(move |this, _, _, cx| this.hw_setting(&n, None, json!(!on), cx)))),
                    )
                    .into_any_element()
            }
            "choice" => setting_card(s)
                .child(body_div.child(self.choice_control(&name, None, &s.choices, &s.value, cx)))
                .into_any_element(),
            "range" => {
                let (min, max) = (s.min.unwrap_or(0) as f32, s.max.unwrap_or(100) as f32);
                let v = s.value.as_i64().unwrap_or(min as i64) as f32;
                setting_card(s)
                    .child(body_div.child(self.number_control(&name, None, v, min, max, cx)))
                    .into_any_element()
            }
            "map" => {
                let mut rows = div().flex().flex_col();
                for k in &s.keys {
                    let control: AnyElement = if k.choices.is_empty() {
                        let (min, max) = (k.min.unwrap_or(0) as f32, k.max.unwrap_or(100) as f32);
                        let v = k.value.as_i64().unwrap_or(min as i64) as f32;
                        self.number_control(&name, Some(k.key), v, min, max, cx).into_any_element()
                    } else {
                        self.choice_control(&name, Some(k.key), &k.choices, &k.value, cx)
                    };
                    rows = rows.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .py(px(6.))
                            .border_t_1()
                            .border_color(theme::divider())
                            .child(div().w(px(220.)).flex_none().text_size(px(14.)).child(k.label.clone()))
                            .child(div().flex_1().min_w_0().child(control)),
                    );
                }
                setting_card(s).child(body_div.child(rows)).into_any_element()
            }
            "toggles" => {
                let mut rows = div().flex().flex_col();
                for k in &s.keys {
                    let on = k.value.as_bool().unwrap_or(false);
                    let (n, key) = (name.clone(), k.key);
                    rows = rows.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .py(px(6.))
                            .border_t_1()
                            .border_color(theme::divider())
                            .child(div().text_size(px(14.)).child(k.label.clone()))
                            .child(switch(gpui::SharedString::from(format!("sw-{name}-{key}")), on, true,
                                cx.listener(move |this, _, _, cx| this.hw_setting(&n, Some(key), json!(!on), cx)))),
                    );
                }
                setting_card(s).child(body_div.child(rows)).into_any_element()
            }
            _ => setting_card(s)
                .child(body_div.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .when(!s.text.is_empty(), |d| d.child(div().text_size(px(13.)).font_family("monospace").child(s.text.clone())))
                        .child(div().text_size(px(12.)).text_color(theme::text_disabled()).child("Change this one in Solaar.")),
                ))
                .into_any_element(),
        }
    }

    /// Chips for a few choices, otherwise a button that opens the picker dialog.
    fn choice_control(&self, name: &str, key: Option<i64>, choices: &[HwChoice], value: &Value, cx: &mut Context<Self>) -> AnyElement {
        let cur = value.as_i64();
        if choices.len() <= MAX_CHIPS {
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .children(choices.iter().map(|c| {
                    let (n, id) = (name.to_string(), c.id);
                    chip(gpui::SharedString::from(format!("ch-{name}-{}-{id}", key.unwrap_or(-1))), &c.label, cur == Some(id),
                        cx.listener(move |this, _, _, cx| this.hw_setting(&n, key, json!(id), cx)))
                }))
                .into_any_element()
        } else {
            let n = name.to_string();
            div()
                .flex()
                .child(button(
                    gpui::SharedString::from(format!("pick-{name}-{}", key.unwrap_or(-1))),
                    &choice_label(choices, value),
                    Btn::Outlined,
                    Some("arrow_down"),
                    true,
                    cx.listener(move |this, _, _, cx| {
                        this.setting_picker = Some((n.clone(), key));
                        cx.notify();
                    }),
                ))
                .into_any_element()
        }
    }

    /// A slider that shows its value while dragging and writes it when let go.
    fn number_control(&self, name: &str, key: Option<i64>, v: f32, min: f32, max: f32, cx: &mut Context<Self>) -> Div {
        let id = static_id(format!("set-{name}-{}", key.unwrap_or(-1)));
        let n = name.to_string();
        div()
            .flex()
            .items_center()
            .gap(px(16.))
            .child(div().flex_1().child(self.slider(id, v, min, max, None, cx, move |this, x, done, cx| {
                let x = x.round() as i64;
                if done {
                    this.hw_setting(&n, key, json!(x), cx);
                } else if let Some(s) = this.hw.as_mut().and_then(|h| h.settings.iter_mut().find(|s| s.name == n)) {
                    match key {
                        None => s.value = json!(x),
                        Some(k) => {
                            if let Some(i) = s.keys.iter_mut().find(|i| i.key == k) {
                                i.value = json!(x);
                            }
                        }
                    }
                }
            })))
            .child(div().w(px(56.)).flex_none().text_right().text_size(px(14.)).child(format!("{}", v.round() as i64)))
    }

    /// The choice list for a setting with too many options for chips.
    pub fn setting_picker_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (name, key) = self.setting_picker.clone()?;
        let s = self.hw.as_ref()?.settings.iter().find(|s| s.name == name)?.clone();
        let (title, choices, value) = match key {
            None => (s.label.clone(), s.choices.clone(), s.value.clone()),
            Some(k) => {
                let item = s.keys.iter().find(|i| i.key == k)?;
                (format!("{}: {}", s.label, item.label), item.choices.clone(), item.value.clone())
            }
        };
        let cur = value.as_i64();
        // virtualized: DPI lists can have hundreds of steps, and building them all every frame stalls the app
        let n = choices.len();
        let choices = std::rc::Rc::new(choices);
        let list = gpui::uniform_list("picker-list", n, cx.processor(move |_this, range: std::ops::Range<usize>, _w, cx| {
            range
                .map(|i| {
                    let c = &choices[i];
                    let (n, id) = (name.clone(), c.id);
                    list_row(gpui::SharedString::from(format!("pick-{id}")), cur == Some(id))
                        .w_full()
                        .child(div().flex_1().text_size(px(14.)).child(c.label.clone()))
                        .when(cur == Some(id), |d| d.child(icon("check", 18., theme::primary())))
                        .on_click(cx.listener(move |this, _, _, cx| this.hw_setting(&n, key, json!(id), cx)))
                })
                .collect::<Vec<_>>()
        }))
        .h(px((n as f32 * 44.).min(420.)))
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation());
        let cancel = button("picker-cancel", "Cancel", Btn::Text, None, true, cx.listener(|this, _, _, cx| {
            this.setting_picker = None;
            cx.notify();
        }));
        Some(dialog(&title, list.into_any_element(), vec![cancel.into_any_element()]).into_any_element())
    }
}
