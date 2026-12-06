//! The keyboard page: Keys, Lighting, Live RGB, Macros and Device tabs.

use std::collections::HashMap;

use gpui::{
    AnyElement, Context, Div, FontWeight, IntoElement, ParentElement, Styled, Window, div, prelude::*, px, uniform_list,
};

use crate::app::{ActionItem, Confirm, LiveSource, SLOTS, Studio, Tab, slot_label};
use crate::theme;
use crate::ui::info_row;
use crate::widgets::*;

const PANEL_W: f32 = 380.;

impl Studio {
    pub fn device_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(e) = self.kb_error.clone() {
            return div()
                .p(px(24.))
                .child(
                    card()
                        .p(px(24.))
                        .gap(px(12.))
                        .max_w(px(640.))
                        .child(div().flex().items_center().gap(px(10.)).child(icon("warning", 26., theme::warning())).child(div().text_size(px(18.)).child("This keyboard can't be configured right now")))
                        .child(body(e))
                        .child(div().flex().gap(px(8.))
                            .child(button("err-settings", "Open settings", Btn::Outlined, Some("settings"), true, cx.listener(|this, _, _, cx| {
                                this.route = crate::app::Route::Settings;
                                cx.notify();
                            })))),
                )
                .into_any_element();
        }
        if self.kb.is_none() {
            return div()
                .p(px(24.))
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(body("Loading the keyboard…"))
                .child(linear_progress(None, self.started.elapsed().as_secs_f32() / 1.6))
                .into_any_element();
        }
        let vw: f32 = window.viewport_size().width.into();
        let vh: f32 = window.viewport_size().height.into();
        if self.hw.is_some() {
            return match self.tab {
                Tab::Keys => self.keys_tab(vw, vh, cx),
                Tab::Device => self.hw_device_tab(cx),
                Tab::Settings => self.hw_settings_tab(cx),
                _ => self.hw_lighting_tab(vw, vh, cx),
            };
        }
        match self.tab {
            Tab::Keys => self.keys_tab(vw, vh, cx),
            Tab::Lighting => self.lighting_tab(vw, vh, cx),
            Tab::Live => self.live_tab(vw, vh, cx),
            Tab::Macros => self.macros_tab(cx),
            Tab::Device | Tab::Settings => self.device_tab(cx),
        }
    }

    // ---------------------------------------------------------------------------------------------
    // Keys

    fn keys_tab(&mut self, vw: f32, vh: f32, cx: &mut Context<Self>) -> AnyElement {
        let kb = self.kb.clone().unwrap();
        let profile = self.profile().cloned();
        let is_std = self.slot == "standard";

        let hw = self.hw.clone();
        let slot_chips = div().flex().flex_wrap().gap(px(8.)).when_some(hw.clone(), |d, hw| {
            d.children(hw.slots.into_iter().enumerate().map(|(i, s)| {
                let id = s.id.clone();
                chip(("hw-slot", i), &s.label, self.slot == s.id, cx.listener(move |this, _, _, cx| {
                    this.slot = id.clone();
                    cx.notify();
                }))
            }))
        }).when(hw.is_none(), |d| d.children(SLOTS.iter().map(|s| {
            let name = self.profiles.iter().find(|p| p.slot == *s).map(|p| p.name.clone()).unwrap_or_else(|| slot_label(s));
            let label = if name == slot_label(s) || s == &"standard" { slot_label(s) } else { format!("{} · {}", slot_label(s), name) };
            chip(("slot", s.len() + s.as_bytes()[0] as usize), &label, self.slot == *s, cx.listener(move |this, _, _, cx| this.select_slot(s, cx)))
        })));
        let layer_chips = div()
            .flex()
            .gap(px(8.))
            .when(hw.is_none(), |d| d.child(chip("layer-normal", "Normal", !self.fn_layer, cx.listener(|this, _, _, cx| {
                this.fn_layer = false;
                cx.notify();
            }))))
            .when(kb.fn_layer && !is_std, |d| {
                d.child(chip("layer-fn", "Hold Fn", self.fn_layer, cx.listener(|this, _, _, cx| {
                    this.fn_layer = true;
                    cx.notify();
                })))
            });

        let (status_text, status_color) = match profile.as_ref().and_then(|p| p.status.clone()).as_deref() {
            Some("applied") => ("On the keyboard", theme::success()),
            Some("changed") => ("Changed — apply to write", theme::warning()),
            Some("not_written") => ("Not written yet", theme::warning()),
            Some("unknown") => ("Not set up here yet", theme::text_medium()),
            Some("error") => ("Can't be compiled", theme::error()),
            _ => ("", theme::text_medium()),
        };
        let note = if is_std {
            "The keyboard's built-in layout. Used on every connection (also 2.4 GHz / Bluetooth). Plain key changes only."
        } else if kb.wireless_standard_only {
            "Profiles 1–3 are used on the USB cable; over 2.4 GHz the keyboard uses the Standard profile."
        } else {
            "Profiles are stored in the keyboard and switched with its Fn shortcuts or from here."
        };

        let left_w = (vw - PANEL_W - 24. * 3.).max(420.);
        let kb_h = (vh - 64. - 48. - 300.).clamp(220., 420.);
        let keyboard = self.keyboard_view(left_w - 32., kb_h, None, cx);

        let busy = self.busy.clone();
        let actions_bar = if let Some(hw) = hw.clone() {
            card()
                .child(div().flex().flex_col().gap(px(4.)).p(px(12.))
                    .child(div().flex().items_center().gap(px(8.))
                        .child(div().text_size(px(16.)).font_weight(FontWeight::MEDIUM).child(hw.slots.iter().find(|s| s.id == self.slot).map(|s| s.label.clone()).unwrap_or_default()))
                        .child(badge(hw.driver_label.clone(), theme::secondary())))
                    .child(body(hw.keys_note.clone()).text_size(px(12.))))
                .when_some(busy.clone(), |d, b| d.child(self.busy_bar(&b)))
        } else { card()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .p(px(12.))
                    .child(div().flex().flex_col().flex_1().gap(px(4.))
                        .child(div().flex().items_center().gap(px(8.))
                            .child(div().text_size(px(16.)).font_weight(FontWeight::MEDIUM).child(profile.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| slot_label(&self.slot))))
                            .when(!status_text.is_empty(), |d| d.child(badge(status_text, status_color)))
                            .when(profile.as_ref().map(|p| p.changed > 0).unwrap_or(false), |d| d.child(badge(format!("{} changed keys", profile.as_ref().unwrap().changed), theme::primary()))))
                        .child(body(note).text_size(px(12.))))
                    .child(button("reset-profile", "Reset", Btn::Text, Some("undo"), busy.is_none(), cx.listener(|this, _, _, cx| {
                        this.confirm = Some(Confirm::ResetProfile(this.slot.clone()));
                        cx.notify();
                    })))
                    .child(button("use-profile", "Switch to", Btn::Outlined, Some("swap"), busy.is_none(), cx.listener(|this, _, _, cx| {
                        let s = this.slot.clone();
                        this.switch_mode(s, cx)
                    })))
                    .child(button("apply-profile", "Apply to keyboard", Btn::Contained, Some("upload"), busy.is_none(), cx.listener(|this, _, _, cx| this.request_apply(cx)))),
            )
            .when_some(busy, |d, b| d.child(self.busy_bar(&b))) };

        let extras = div()
            .flex()
            .items_end()
            .gap(px(12.))
            .when(!is_std && hw.is_none(), |d| d.child(div().w(px(260.)).child(self.profile_name.clone())).child(button("rename", "Rename", Btn::Text, None, true, cx.listener(|this, _, _, cx| {
                let n = this.profile_name.read(cx).text();
                this.rename_profile(n, cx)
            }))))
            .children(self.presets.clone().into_iter().enumerate().map(|(i, (title, name))| {
                button(("preset", i), &format!("Load {name} preset"), Btn::Text, Some("layers"), true, cx.listener(move |this, _, _, cx| this.load_preset(title.clone(), cx)))
            }));

        let left = div()
            .id("keys-left")
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(16.))
            .p(px(24.))
            .overflow_y_scroll()
            .child(div().flex().flex_wrap().items_center().justify_between().gap(px(12.)).child(slot_chips).child(layer_chips))
            .child(
                card()
                    .p(px(16.))
                    .items_center()
                    .gap(px(10.))
                    .child(keyboard)
                    .child(self.legend(&[("changed key", theme::primary()), ("selected", gpui::rgb(0xffffff))])),
            )
            .child(actions_bar)
            .child(extras);

        div()
            .flex()
            .size_full()
            .child(left)
            .child(self.binding_panel(cx))
            .into_any_element()
    }

    fn busy_bar(&self, b: &crate::app::Busy) -> Div {
        let frac = (b.total > 0).then(|| b.done as f32 / b.total as f32);
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .px(px(12.))
            .pb(px(12.))
            .child(div().text_size(px(12.)).text_color(theme::text_medium()).child(if b.total > 0 {
                format!("{} — {} / {} packets", b.label, b.done, b.total)
            } else {
                format!("{}…", b.label)
            }))
            .child(linear_progress(frac, self.started.elapsed().as_secs_f32() / 1.6))
    }

    fn binding_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let panel = div()
            .id("binding-panel")
            .flex()
            .flex_col()
            .w(px(PANEL_W))
            .flex_none()
            .h_full()
            .bg(theme::surface2())
            .border_l_1()
            .border_color(theme::divider())
            .overflow_y_scroll();
        let kb = self.kb.clone().unwrap();
        let Some(key_name) = self.selected_key.clone() else {
            return panel
                .child(
                    div().flex().flex_col().items_center().gap(px(12.)).p(px(32.)).pt(px(80.))
                        .child(icon("keyboard", 48., theme::text_disabled()))
                        .child(div().text_size(px(16.)).child("Pick a key"))
                        .child(body("Click a key on the keyboard to choose what it does in this profile. Keys you changed are shown in purple.").text_center()),
                )
                .into_any_element();
        };
        let key = kb.keys.iter().find(|k| k.name == key_name).cloned();
        let knob = key.as_ref().and_then(|k| k.knob.clone()).and_then(|n| kb.knobs.iter().find(|kn| kn.name == n).cloned());
        let profile = self.profile().cloned();
        let layer = profile.as_ref().map(|p| if self.fn_layer { p.fn_keys.clone() } else { p.keys.clone() }).unwrap_or_default();
        let current = layer.get(&key_name).cloned().unwrap_or_default();
        let is_std = self.slot == "standard";
        let title = match (&knob, &key) {
            (Some(kn), Some(k)) => format!("{} — {}", kn.name, k.knob_role.as_deref().map(|r| match r { "left" => "turn left", "right" => "turn right", _ => "press" }).unwrap_or("")),
            (_, Some(k)) => k.show.clone(),
            _ => key_name.clone(),
        };

        let header = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(16.))
            .child(overline(&format!("{} · {}", slot_label(&self.slot), if self.fn_layer { "with Fn held" } else { "normal" })))
            .child(div().flex().items_center().justify_between()
                .child(div().text_size(px(22.)).font_weight(FontWeight::MEDIUM).child(title))
                .child(icon_button("close-panel", "close", theme::text_medium(), cx.listener(|this, _, _, cx| {
                    this.selected_key = None;
                    cx.notify();
                }))))
            .child(
                div().flex().items_center().gap(px(8.))
                    .child(div().text_size(px(14.)).text_color(theme::text_medium()).child("Does:"))
                    .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(if current.label.is_empty() || current.label == "Not set" { "Nothing set".to_string() } else { current.label.clone() }))
                    .when(current.changed, |d| d.child(badge("changed", theme::primary())))
                    .child(div().flex_1())
                    .when(current.changed, |d| d.child(button("reset-key", "Default", Btn::Text, Some("undo"), true, cx.listener(|this, _, _, cx| this.bind(None, cx))))),
            )
            .when_some(knob.clone(), |d, kn| {
                d.child(div().flex().gap(px(8.)).children([("left", "Turn left", kn.left.clone()), ("press", "Press", kn.press.clone()), ("right", "Turn right", kn.right.clone())].into_iter().map(|(id, label, name)| {
                    let sel = name == key_name;
                    chip(("knob-part", id.len()), label, sel, cx.listener(move |this, _, _, cx| {
                        this.selected_key = Some(name.clone());
                        cx.notify();
                    }))
                })))
            });

        // categories
        let mut cats: Vec<String> = vec!["All".into()];
        if knob.is_some() {
            cats.push("Knob".into());
        }
        for a in &self.actions.actions {
            if !cats.contains(&a.category) {
                cats.push(a.category.clone());
            }
        }
        if !is_std && self.hw.is_none() {
            cats.push("Macros".into());
        }
        let cat = if cats.contains(&self.action_category) { self.action_category.clone() } else { "All".into() };
        let query = self.search.read(cx).text().to_lowercase();

        let mut items: Vec<(ActionItem, bool)> = vec![];
        if cat == "Knob" || (cat == "All" && knob.is_some()) {
            for a in &self.actions.knob_actions {
                items.push((ActionItem { category: "Knob".into(), ..a.clone() }, false));
            }
        }
        if cat != "Knob" && cat != "Macros" {
            for a in &self.actions.actions {
                if cat == "All" || a.category == cat {
                    items.push((a.clone(), false));
                }
            }
        }
        if !is_std && self.hw.is_none() && (cat == "Macros" || cat == "All") {
            for m in &self.actions.macros {
                items.push((ActionItem { name: format!("macro:{m}"), label: format!("Macro “{m}”"), category: "Macros".into() }, true));
            }
        }
        if !query.is_empty() {
            items.retain(|(a, _)| {
                a.label.to_lowercase().contains(&query) || a.name.to_lowercase().contains(&query) || a.category.to_lowercase().contains(&query)
            });
        }
        let total = items.len();
        let cur_binding = current.binding.clone().unwrap_or_default();
        let has_binding = current.binding.is_some();
        let items = std::rc::Rc::new(items);
        let rows = items.clone();
        let list = uniform_list("actions", items.len(), cx.processor(move |_this, range: std::ops::Range<usize>, _w, cx| {
            range.map(|i| {
                let (a, is_macro) = &rows[i];
                let selected = a.name == cur_binding || (*is_macro && has_binding && a.name == cur_binding);
                let name = a.name.clone();
                list_row(("action", i), selected)
                    .w_full().h(px(48.))
                    .child(div().flex().flex_col().flex_1().min_w_0()
                        .child(div().text_size(px(14.)).child(a.label.clone()))
                        .child(div().text_size(px(11.)).text_color(theme::text_disabled()).child(format!("{} · {}", a.category, a.name))))
                    .when(selected, |d| d.child(icon("check", 18., theme::primary())))
                    .on_click(cx.listener(move |this, _, _, cx| this.bind(Some(name.clone()), cx)))
            }).collect::<Vec<_>>()
        })).h(px(((total.max(1)) as f32 * 48.).min(384.)))
            // keep the wheel inside the list: the page around it scrolls too
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation());

        let combo = div()
            .flex()
            .items_end()
            .gap(px(8.))
            .px(px(16.))
            .child(div().flex_1().child(self.combo.clone()))
            .child(button("set-combo", "Set", Btn::Outlined, None, true, cx.listener(|this, _, _, cx| this.bind_combo(cx))));

        let repeat = div().flex().flex_wrap().gap(px(6.)).px(px(16.)).children(
            [("times", "Run once"), ("while_held", "While held"), ("toggle", "Toggle")].into_iter().map(|(id, label)| {
                chip(("repeat", id.len()), label, self.macro_repeat == id, cx.listener(move |this, _, _, cx| {
                    this.macro_repeat = id.to_string();
                    cx.notify();
                }))
            }),
        );

        panel
            .child(header)
            .child(divider())
            .child(div().flex().flex_col().gap(px(10.)).py(px(12.))
                .child(combo)
                .child(div().px(px(16.)).child(body("Type a key or shortcut such as ctrl+c, super+d, f13, esc — then press Enter.").text_size(px(12.))))
                .child(div().px(px(16.)).flex().items_center().gap(px(8.)).child(icon("search", 20., theme::text_medium())).child(div().flex_1().child(self.search.clone())))
                .child(div().flex().flex_wrap().gap(px(6.)).px(px(16.)).children(cats.into_iter().map(|c| {
                    let sel = c == cat;
                    let cc = c.clone();
                    chip(gpui::SharedString::from(format!("cat-{c}")), &c, sel, cx.listener(move |this, _, _, cx| {
                        this.action_category = cc.clone();
                        cx.notify();
                    }))
                })))
                .when(cat == "Macros" && !is_std, |d| d.child(overline("Macro repeats").px(px(16.))).child(repeat))
                .when(cat == "Macros" && self.actions.macros.is_empty(), |d| d.child(div().px(px(16.)).child(body("No macros yet — make one in the Macros tab."))))
                .when(is_std && knob.is_none(), |d| d.child(div().px(px(16.)).child(body("The Standard profile only takes plain key changes (no macros, no Fn layer).").text_size(px(12.))))))
            .child(divider())
            .child(list)
            .into_any_element()
    }

    // ---------------------------------------------------------------------------------------------
    // Lighting (stored in the keyboard)

    fn lighting_tab(&mut self, vw: f32, vh: f32, cx: &mut Context<Self>) -> AnyElement {
        let colors = self.preview.as_ref().and_then(|p| p.current()).cloned();
        let kb_w = (vw - 48. - 32.).min(1100.);
        let kb_h = (vh - 64. - 48. - 380.).clamp(200., 360.);
        let keyboard = self.keyboard_view(kb_w, kb_h, colors.as_ref(), cx);
        let painting = self.editor.as_ref().map(|e| e.kind == "keys").unwrap_or(false);
        let previewing = if let Some(ed) = &self.editor {
            format!("Previewing your {} effect", kind_label(&ed.kind).to_lowercase())
        } else if let Some(g) = &self.selected_effect {
            format!("Previewing “{}”", self.effects.iter().find(|e| &e.guid == g).map(|e| e.name.clone()).unwrap_or_default())
        } else {
            "Click an effect to preview it".to_string()
        };

        let top = card()
            .p(px(16.))
            .items_center()
            .gap(px(10.))
            .child(keyboard)
            .child(div().flex().items_center().gap(px(8.)).child(icon(if painting { "brush" } else { "lightbulb" }, 18., theme::text_medium())).child(body(if painting {
                "Click keys to paint them with the selected color; click again to clear.".to_string()
            } else {
                previewing
            })));

        let left: AnyElement = if self.editor.is_some() { self.effect_editor(cx) } else { self.effect_library(cx) };
        let right = self.custom_list_card(cx);

        div()
            .id("lighting")
            .size_full()
            .overflow_y_scroll()
            .child(
                div().flex().flex_col().gap(px(16.)).p(px(24.))
                    .child(top)
                    .child(div().flex().gap(px(16.)).items_start()
                        .child(div().flex_1().min_w_0().child(left))
                        .child(div().w(px(400.)).flex_none().child(right))),
            )
            .into_any_element()
    }

    fn effect_library(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let effects = self.effects.clone();
        let mine = effects.iter().filter(|e| e.source == "mine").count();
        card()
            .child(
                div().flex().items_center().justify_between().pr(px(8.))
                    .child(card_header("Effects", Some(format!("{mine} of yours, {} from the official library", effects.len() - mine))))
                    .child(button("new-effect", "New effect", Btn::Contained, Some("add"), true, cx.listener(|this, _, _, cx| this.new_effect(cx)))),
            )
            .when(effects.is_empty(), |d| {
                d.child(div().p(px(16.)).child(body("No effects yet. Make your own with New effect. (The official effect library comes with the official keyboard data — see Settings.)")))
            })
            .child(
                {
                    let rows = std::rc::Rc::new(effects);
                    let n = rows.len();
                    uniform_list("effect-list", n, cx.processor(move |this, range: std::ops::Range<usize>, _w, cx| {
                        range.map(|i| {
                            let e = &rows[i];
                            let selected = this.selected_effect.as_deref() == Some(e.guid.as_str());
                            let in_list = this.lighting.custom.iter().any(|c| c.guid == e.guid);
                            let g1 = e.guid.clone();
                            let g2 = e.guid.clone();
                            let g3 = e.guid.clone();
                            let e2 = e.clone();
                            let is_mine = e.source == "mine";
                            list_row(("fx", i), selected)
                                .w_full().h(px(52.))
                                .on_click(cx.listener(move |this, _, _, cx| this.preview_effect(g1.clone(), cx)))
                                .child(icon(if is_mine { "brush" } else { "palette" }, 20., if selected { theme::primary() } else { theme::text_medium() }))
                                .child(div().flex().flex_col().flex_1().min_w_0()
                                    .child(div().text_size(px(14.)).child(e.name.clone()))
                                    .child(div().text_size(px(11.)).text_color(theme::text_disabled()).child(if is_mine { kind_label(e.kind.as_deref().unwrap_or("")).to_string() } else { "Official library".to_string() })))
                                .when(in_list, |d| d.child(badge("on keyboard list", theme::secondary())))
                                .when(is_mine, |d| {
                                    d.child(icon_button(("edit-fx", i), "edit", theme::text_medium(), cx.listener(move |this, _, _, cx| this.edit_effect(&e2, cx))))
                                        .child(icon_button(("del-fx", i), "delete", theme::text_medium(), cx.listener(move |this, _, _, cx| {
                                            this.confirm = Some(Confirm::DeleteEffect(g3.clone()));
                                            cx.notify();
                                        })))
                                })
                                .child(icon_button(("add-fx", i), "add", theme::primary(), cx.listener(move |this, _, _, cx| this.add_to_custom(g2.clone(), cx))))
                        }).collect::<Vec<_>>()
                    })).h(px((n as f32 * 52.).min(420.))).mb(px(8.)).on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                },
            )
            .into_any_element()
    }

    fn effect_editor(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let ed = self.editor.as_ref().unwrap();
        let kind = ed.kind.clone();
        let editing = ed.guid.is_some();
        let (speed_min, speed_max, speed_label) = match kind.as_str() {
            "breathing" => (4., 60., "Fade time (ticks)"),
            "sweep" => (1., 10., "Step time (ticks)"),
            _ => (20., 400., "Cycle length (ticks)"),
        };
        let speed = ed.speed.clamp(speed_min, speed_max);
        let hold = ed.hold;
        let length = ed.length;
        let width = ed.width;
        let direction = ed.direction.clone();
        let background = ed.background;
        let uses_color = matches!(kind.as_str(), "solid" | "keys" | "breathing" | "cycle" | "sweep");
        let has_speed = matches!(kind.as_str(), "breathing" | "cycle" | "wave" | "sweep");
        let has_dir = matches!(kind.as_str(), "wave" | "sweep");

        let kinds = div().flex().flex_wrap().gap(px(8.)).children(
            [("solid", "One color"), ("keys", "Paint keys"), ("breathing", "Breathing"), ("cycle", "Color cycle"), ("wave", "Rainbow wave"), ("sweep", "Sweep")]
                .into_iter()
                .map(|(id, label)| {
                    chip(("kind", id.len() * 7 + id.as_bytes()[0] as usize), label, kind == id, cx.listener(move |this, _, _, cx| {
                        if let Some(ed) = this.editor.as_mut() {
                            ed.kind = id.to_string();
                            ed.speed = match id { "breathing" => 20., "sweep" => 2., _ => 120. };
                        }
                        this.mark_editor_dirty();
                        cx.notify();
                    }))
                }),
        );

        let mut controls = div().flex().flex_col().gap(px(14.));
        if has_speed {
            controls = controls.child(self.labeled_slider(speed_label, format!("{speed:.0}"), self.slider("fx-speed", speed, speed_min, speed_max, None, cx, |this, v, _, cx| {
                if let Some(ed) = this.editor.as_mut() { ed.speed = v; }
                this.mark_editor_dirty();
                cx.notify();
            })));
        }
        if kind == "breathing" {
            controls = controls.child(self.labeled_slider("Hold (ticks)", format!("{hold:.0}"), self.slider("fx-hold", hold, 0., 40., None, cx, |this, v, _, cx| {
                if let Some(ed) = this.editor.as_mut() { ed.hold = v; }
                this.mark_editor_dirty();
                cx.notify();
            })));
        }
        if kind == "wave" {
            controls = controls.child(self.labeled_slider("Rainbows across the keyboard", format!("{:.2}", (length * 4.).round() / 4.), self.slider("fx-length", length, 0.5, 4., None, cx, |this, v, _, cx| {
                if let Some(ed) = this.editor.as_mut() { ed.length = v; }
                this.mark_editor_dirty();
                cx.notify();
            })));
        }
        if kind == "sweep" {
            controls = controls.child(self.labeled_slider("Band width", format!("{width:.0}"), self.slider("fx-width", width, 1., 6., None, cx, |this, v, _, cx| {
                if let Some(ed) = this.editor.as_mut() { ed.width = v; }
                this.mark_editor_dirty();
                cx.notify();
            })));
        }
        if has_dir {
            controls = controls.child(div().flex().flex_col().gap(px(6.)).child(overline("Direction")).child(div().flex().flex_wrap().gap(px(8.)).children(
                [("right", "Left → right"), ("left", "Right → left"), ("down", "Top → bottom"), ("up", "Bottom → top")].into_iter().map(|(id, label)| {
                    chip(("dir", id.len() * 3 + id.as_bytes()[0] as usize), label, direction == id, cx.listener(move |this, _, _, cx| {
                        if let Some(ed) = this.editor.as_mut() { ed.direction = id.to_string(); }
                        this.mark_editor_dirty();
                        cx.notify();
                    }))
                }),
            )));
        }
        if kind == "keys" {
            controls = controls.child(div().flex().flex_wrap().gap(px(8.))
                .child(button("fill-all", "Fill all keys", Btn::Outlined, Some("fill"), true, cx.listener(|this, _, _, cx| {
                    let c = this.color;
                    let leds: Vec<i64> = this.kb.as_ref().map(|k| k.keys.iter().filter(|k| k.led >= 0 && k.shape.is_none()).map(|k| k.led).collect()).unwrap_or_default();
                    if let Some(ed) = this.editor.as_mut() {
                        for l in leds { ed.painted.insert(l, c); }
                    }
                    this.mark_editor_dirty();
                    cx.notify();
                })))
                .child(button("bg-toggle", if background.is_some() { "Unpainted keys: off" } else { "Unpainted keys: color" }, Btn::Text, None, true, cx.listener(|this, _, _, cx| {
                    let c = this.color;
                    if let Some(ed) = this.editor.as_mut() {
                        ed.background = if ed.background.is_some() { None } else { Some(c) };
                    }
                    this.mark_editor_dirty();
                    cx.notify();
                })))
                .child(button("clear-paint", "Clear", Btn::Text, Some("delete"), true, cx.listener(|this, _, _, cx| {
                    if let Some(ed) = this.editor.as_mut() { ed.painted.clear(); ed.background = None; }
                    this.mark_editor_dirty();
                    cx.notify();
                }))));
        }

        card()
            .child(card_header(if editing { "Edit effect" } else { "New effect" }, Some("Effects are stored in the keyboard and play without the computer".into())))
            .child(
                div().flex().flex_col().gap(px(16.)).px(px(16.)).pb(px(16.))
                    .child(self.effect_name.clone())
                    .child(div().flex().flex_col().gap(px(6.)).child(overline("Type")).child(kinds))
                    .child(div().flex().gap(px(24.)).items_start()
                        .when(uses_color, |d| d.child(div().flex_1().min_w(px(260.)).flex().flex_col().gap(px(6.)).child(overline(if kind == "keys" { "Paint color" } else { "Color" })).child(self.color_picker(cx))))
                        .child(div().flex_1().min_w(px(220.)).child(controls))),
            )
            .child(divider())
            .child(div().flex().justify_end().gap(px(8.)).p(px(8.))
                .child(button("cancel-fx", "Cancel", Btn::Text, None, true, cx.listener(|this, _, _, cx| {
                    this.editor = None;
                    this.preview = None;
                    if let Some(g) = this.selected_effect.clone() { this.preview_effect(g, cx); }
                    cx.notify();
                })))
                .child(button("save-fx", "Save effect", Btn::Contained, Some("check"), true, cx.listener(|this, _, _, cx| this.save_effect(cx)))))
            .into_any_element()
    }

    fn custom_list_card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let list = self.lighting.custom.clone();
        let slots = self.lighting.slots.max(1);
        let status = self.lighting.status.clone();
        let (st, col) = match status.as_deref() {
            Some("applied") => ("On the keyboard", theme::success()),
            Some("changed") => ("Changed — write to update", theme::warning()),
            _ => ("Not written from here yet", theme::text_medium()),
        };
        let busy = self.busy.clone();
        let mut rows = div().flex().flex_col();
        for i in 0..slots {
            let item = list.get(i).cloned();
            let n = list.len();
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(48.))
                    .px(px(16.))
                    .child(div().size(px(26.)).flex_none().rounded_full().flex().items_center().justify_center()
                        .bg(if item.is_some() { theme::primary_alpha(0x30) } else { gpui::rgba(0xffffff0d) })
                        .text_size(px(12.)).text_color(if item.is_some() { theme::primary() } else { theme::text_disabled() })
                        .child(format!("{}", i + 1)))
                    .child(div().flex_1().min_w_0().text_size(px(14.)).text_color(if item.is_some() { theme::text_high() } else { theme::text_disabled() })
                        .child(item.as_ref().map(|x| x.name.clone()).unwrap_or_else(|| "Empty slot".into())))
                    .when(item.is_some(), |d| {
                        d.when(i > 0, |d| d.child(icon_button(("up", i), "arrow_up", theme::text_medium(), cx.listener(move |this, _, _, cx| {
                            let mut g: Vec<String> = this.lighting.custom.iter().map(|c| c.guid.clone()).collect();
                            g.swap(i, i - 1);
                            this.set_custom(g, cx);
                        }))))
                        .when(i + 1 < n, |d| d.child(icon_button(("down", i), "arrow_down", theme::text_medium(), cx.listener(move |this, _, _, cx| {
                            let mut g: Vec<String> = this.lighting.custom.iter().map(|c| c.guid.clone()).collect();
                            g.swap(i, i + 1);
                            this.set_custom(g, cx);
                        }))))
                        .child(icon_button(("rm", i), "close", theme::text_medium(), cx.listener(move |this, _, _, cx| {
                            let mut g: Vec<String> = this.lighting.custom.iter().map(|c| c.guid.clone()).collect();
                            g.remove(i);
                            this.set_custom(g, cx);
                        })))
                    }),
            );
        }
        card()
            .child(card_header("On the keyboard", Some("Your custom effects; cycle them with Fn + ] (Fn + − on some models)".into())))
            .child(div().px(px(16.)).pb(px(8.)).flex().child(badge(st, col)))
            .child(rows)
            .child(div().px(px(16.)).py(px(8.)).child(body("The Fn shortcuts differ between models: usually Fn + ] or Fn + − cycles your effects, Fn + [ or Fn + = the built-in ones, Fn + ↑/↓ changes brightness and Fn + ←/→ speed. The keyboard plays effects a little slower than the preview.").text_size(px(12.))))
            .when_some(busy.clone(), |d, b| d.child(self.busy_bar(&b)))
            .child(divider())
            .child(div().flex().justify_end().p(px(8.)).child(button("write-custom", "Write to keyboard", Btn::Contained, Some("upload"), busy.is_none() && !list.is_empty(), cx.listener(|this, _, _, cx| this.request_write_custom(cx)))))
            .into_any_element()
    }

    // ---------------------------------------------------------------------------------------------
    // Live RGB (the PC drives the LEDs)

    fn live_tab(&mut self, vw: f32, vh: f32, cx: &mut Context<Self>) -> AnyElement {
        let kb = self.kb.clone().unwrap();
        if !kb.live_mode {
            return div().p(px(24.)).child(card().p(px(24.)).child(body("This keyboard model doesn't support live (PC-driven) lighting."))).into_any_element();
        }
        let paint = self.live.source == LiveSource::Paint;
        let colors: Option<HashMap<i64, u32>> = if paint {
            Some(self.live.colors.clone())
        } else {
            self.preview.as_ref().and_then(|p| p.current()).cloned()
        };
        let kb_w = (vw - 48. - 32. - 420. - 16.).max(480.);
        let kb_h = (vh - 64. - 48. - 140.).clamp(200., 380.);
        let keyboard = self.keyboard_view(kb_w, kb_h, colors.as_ref(), cx);
        let running = self.live.running;

        let source = div().flex().gap(px(8.))
            .child(chip("src-effect", "Animated effect", !paint, cx.listener(|this, _, _, cx| {
                this.live.source = LiveSource::Effect;
                if let Some(g) = this.live.effect.clone() { this.preview_effect(g, cx); }
                this.push_live(cx);
                cx.notify();
            })))
            .child(chip("src-paint", "Paint keys", paint, cx.listener(|this, _, _, cx| {
                this.live.source = LiveSource::Paint;
                this.push_live(cx);
                cx.notify();
            })));

        let live_rows = std::rc::Rc::new(self.effects.clone());
        let live_n = live_rows.len();
        let effect_list = uniform_list("live-effects", live_n, cx.processor(move |this, range: std::ops::Range<usize>, _w, cx| {
            range.map(|i| {
                let e = &live_rows[i];
                let sel = this.live.effect.as_deref() == Some(e.guid.as_str());
                let g = e.guid.clone();
                list_row(("live-fx", i), sel)
                    .w_full().h(px(44.))
                    .child(icon(if e.source == "mine" { "brush" } else { "palette" }, 18., theme::text_medium()))
                    .child(div().flex_1().text_size(px(14.)).child(e.name.clone()))
                    .when(sel, |d| d.child(icon("check", 18., theme::primary())))
                    .on_click(cx.listener(move |this, _, _, cx| this.select_live_effect(g.clone(), cx)))
            }).collect::<Vec<_>>()
        })).h(px((live_n as f32 * 44.).min(264.)))
            // keep the wheel inside the list: the page around it scrolls too
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation());

        let speed = self.live.speed;
        let bright = self.live.brightness;
        let typing = self.live.typing.clone();
        let exit = self.live.exit.clone();
        let tcol = self.live.typing_color;

        let controls = card()
            .child(card_header("Live RGB", Some("Your computer drives every LED in real time while Keyloom is open".into())))
            .child(
                div().flex().flex_col().gap(px(14.)).px(px(16.)).pb(px(16.))
                    .child(source)
                    .when(!paint, |d| d.child(if self.effects.is_empty() { body("No effects yet — make one in the Lighting tab.").into_any_element() } else { effect_list.into_any_element() }))
                    .when(paint, |d| d.child(self.color_picker(cx)).child(div().flex().gap(px(8.))
                        .child(button("live-fill", "Fill all", Btn::Outlined, Some("fill"), true, cx.listener(|this, _, _, cx| {
                            let c = this.color;
                            let lim = this.kb.as_ref().map(|k| k.live_leds).unwrap_or(132);
                            let leds: Vec<i64> = this.kb.as_ref().map(|k| k.keys.iter().filter(|k| k.led >= 0 && k.led < lim && k.shape.is_none()).map(|k| k.led).collect()).unwrap_or_default();
                            for l in leds { this.live.colors.insert(l, c); }
                            this.push_live(cx);
                            cx.notify();
                        })))
                        .child(button("live-clear", "Clear", Btn::Text, Some("delete"), true, cx.listener(|this, _, _, cx| {
                            this.live.colors.clear();
                            this.push_live(cx);
                            cx.notify();
                        })))))
                    .child(self.labeled_slider("Brightness", format!("{bright:.0} %"), self.slider("live-bright", bright, 0., 100., None, cx, |this, v, done, cx| {
                        this.live.brightness = v;
                        if done { this.push_live(cx); }
                    })))
                    .when(!paint, |d| d.child(self.labeled_slider("Speed", format!("{speed:.2}×"), self.slider("live-speed", speed, 0.25, 3.0, None, cx, |this, v, done, cx| {
                        this.live.speed = v;
                        if done { this.push_live(cx); }
                    }))))
                    .child(div().flex().flex_col().gap(px(6.)).child(overline("When a key is pressed")).child(div().flex().flex_wrap().gap(px(8.)).children(
                        [("off", "Nothing"), ("glow", "Key lights up"), ("ripple", "Ripple")].into_iter().map(|(id, label)| {
                            chip(("typing", id.len()), label, typing == id, cx.listener(move |this, _, _, cx| {
                                this.live.typing = id.to_string();
                                this.push_live(cx);
                                cx.notify();
                            }))
                        }),
                    )).when(typing != "off", |d| d.child(div().flex().gap(px(6.)).children([0xffffffu32, 0xbb86fc, 0x03dac6, 0xff1744, 0xffea00, 0x2979ff].into_iter().map(|c| {
                        div().id(("tcol", c as usize)).size(px(22.)).rounded_full().bg(theme::rgb_u32(c)).cursor_pointer()
                            .border_2().border_color(if c == tcol { gpui::rgb(0xffffff) } else { gpui::rgba(0x0) })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.live.typing_color = c;
                                this.push_live(cx);
                                cx.notify();
                            }))
                    })))))
                    .child(div().flex().flex_col().gap(px(6.)).child(overline("Afterwards, switch the keyboard to")).child(div().flex().flex_wrap().gap(px(8.)).children(SLOTS.iter().map(|s| {
                        chip(("exit", s.len() + s.as_bytes()[0] as usize), &slot_label(s), exit == *s, cx.listener(move |this, _, _, cx| {
                            this.live.exit = s.to_string();
                            this.push_live(cx);
                            cx.notify();
                        }))
                    })))),
            )
            .child(divider())
            .child(div().flex().items_center().justify_between().p(px(8.))
                .child(if running { badge("● Running", theme::secondary()) } else { badge("Off", theme::text_medium()) })
                .child(if running {
                    button("live-stop", "Stop", Btn::Danger, Some("stop"), true, cx.listener(|this, _, _, cx| this.stop_live(cx)))
                } else {
                    button("live-start", "Start live RGB", Btn::Secondary, Some("play"), paint || self.live.effect.is_some(), cx.listener(|this, _, _, cx| this.start_live(cx)))
                }));

        div()
            .id("live")
            .size_full()
            .overflow_y_scroll()
            .child(
                div().flex().gap(px(16.)).p(px(24.)).items_start()
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(px(12.))
                        .child(card().p(px(16.)).items_center().gap(px(10.)).child(keyboard)
                            .child(body(if paint { "Click keys to paint them. Changes show on the keyboard immediately while live RGB runs." } else { "Preview of the effect. Live RGB plays it at full speed, with your typing effects on top." }).text_size(px(12.))))
                        .child(card().p(px(16.)).gap(px(6.))
                            .child(div().flex().items_center().gap(px(8.)).child(icon("info", 18., theme::text_medium())).child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child("How live RGB works")))
                            .child(body("The keyboard enters its online mode and shows frames sent by your computer about 20 times a second. Typing keeps working normally. Stopping live RGB, closing Keyloom or writing a profile puts the keyboard back on a stored profile with its own lighting.").text_size(px(13.)))))
                    .child(div().w(px(420.)).flex_none().child(controls)),
            )
            .into_any_element()
    }

    // ---------------------------------------------------------------------------------------------
    // Macros

    fn macros_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let macros = self.macros.clone();
        let editing = self.editing_macro.clone();
        let list = card()
            .child(div().flex().items_center().justify_between().pr(px(8.))
                .child(card_header("Macros", Some(format!("{} saved", macros.len()))))
                .child(button("new-macro", "New", Btn::Contained, Some("add"), true, cx.listener(|this, _, _, cx| this.edit_macro(None, cx)))))
            .when(macros.is_empty(), |d| d.child(div().p(px(16.)).child(body("No macros yet. A macro plays a sequence of key presses, waits and clicks when you press its key."))))
            .children(macros.into_iter().enumerate().map(|(i, m)| {
                let sel = editing.as_deref() == Some(m.name.as_str());
                let n = m.name.clone();
                list_row(("macro", i), sel)
                    .child(icon("code", 20., theme::text_medium()))
                    .child(div().flex().flex_col().flex_1().min_w_0()
                        .child(div().text_size(px(14.)).child(m.name.clone()))
                        .child(div().text_size(px(11.)).text_color(theme::text_disabled()).whitespace_nowrap().overflow_hidden().child(format!("{} steps · {}", m.steps, m.text))))
                    .on_click(cx.listener(move |this, _, _, cx| this.edit_macro(Some(n.clone()), cx)))
            }));

        let editor = match editing {
            None => card().p(px(24.)).items_center().gap(px(10.))
                .child(icon("code", 44., theme::text_disabled()))
                .child(body("Pick a macro to edit it, or make a new one.")),
            Some(old) => {
                let is_new = old.is_empty();
                card()
                    .child(card_header(if is_new { "New macro" } else { "Edit macro" }, None))
                    .child(div().flex().flex_col().gap(px(12.)).px(px(16.)).pb(px(16.))
                        .child(self.macro_name.clone())
                        .child(self.macro_text.clone())
                        .child(div().p(px(12.)).rounded(px(4.)).bg(gpui::rgba(0xffffff0a)).flex().flex_col().gap(px(4.))
                            .child(overline("How to write steps"))
                            .child(body("a — tap a key   ·   +shift — press and hold   ·   -shift — release"))
                            .child(body("ctrl+v — press ctrl, tap v, release ctrl   ·   100ms — wait"))
                            .child(body("click:left / click:right — mouse click   ·   +click:left / -click:left"))
                            .child(body("Example: +ctrl c -ctrl 100ms +ctrl v -ctrl"))
                            .child(body("Bind a macro to a key in the Keys tab (profiles 1–3), then apply that profile.").text_size(px(12.)))))
                    .child(divider())
                    .child(div().flex().justify_between().p(px(8.))
                        .child(if is_new { div().into_any_element() } else {
                            button("del-macro", "Delete", Btn::Text, Some("delete"), true, cx.listener(move |this, _, _, cx| {
                                this.confirm = Some(Confirm::DeleteMacro(old.clone()));
                                cx.notify();
                            })).into_any_element()
                        })
                        .child(button("save-macro", "Save", Btn::Contained, Some("check"), true, cx.listener(|this, _, _, cx| this.save_macro(cx)))))
            }
        };
        div()
            .id("macros")
            .size_full()
            .overflow_y_scroll()
            .child(div().flex().gap(px(16.)).p(px(24.)).items_start()
                .child(div().w(px(380.)).flex_none().child(list))
                .child(div().flex_1().min_w_0().child(editor)))
            .into_any_element()
    }

    // ---------------------------------------------------------------------------------------------
    // Device

    fn device_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let dev = self.dev.clone().unwrap_or_default();
        let kb = self.kb.clone().unwrap();
        let info = card()
            .child(card_header("Keyboard", None))
            .child(div().flex().flex_col().gap(px(6.)).px(px(16.)).pb(px(16.))
                .child(info_row("Name", dev.title()))
                .child(info_row("Model ID", dev.model_id.map(|m| m.to_string()).unwrap_or_default()))
                .child(info_row("Firmware", format!("{} ({})", dev.firmware_version.clone().unwrap_or_default(), dev.firmware_id.clone().unwrap_or_default())))
                .child(info_row("Connection", if dev.wired { "USB cable".into() } else { "2.4 GHz receiver".into() }))
                .child(info_row("Key matrix", dev.matrix.as_ref().map(|m| format!("{} × {}", m.first().unwrap_or(&0), m.get(1).unwrap_or(&0))).unwrap_or_default()))
                .child(info_row("Keys / knobs", format!("{} keys, {} knobs", kb.keys.iter().filter(|k| k.shape.is_none()).count(), kb.knobs.len())))
                .child(info_row("Fn layer", if kb.fn_layer { "yes".into() } else { "no".into() }))
                .child(info_row("Device node", dev.path.clone())));

        let profiles = card()
            .child(card_header("Active profile", Some("Switch the keyboard between its stored profiles".into())))
            .child(div().flex().flex_wrap().gap(px(8.)).px(px(16.)).pb(px(16.)).children(SLOTS.iter().map(|s| {
                button(("mode", s.len() + s.as_bytes()[0] as usize), &slot_label(s), Btn::Outlined, Some("swap"), true, cx.listener(move |this, _, _, cx| this.switch_mode(s.to_string(), cx)))
            })))
            .child(div().px(px(16.)).pb(px(16.)).child(body("On the keyboard: Fn + Esc + Q (hold) resets it to factory settings if anything goes wrong.").text_size(px(12.))));

        let layout = card()
            .child(card_header("Physical layout", Some("Which variant of the model's key map your keyboard has".into())))
            .child(div().flex().flex_wrap().gap(px(8.)).px(px(16.)).pb(px(16.)).children(kb.layouts.iter().enumerate().map(|(i, l)| {
                let id = l.id.clone();
                chip(("layout", i), &l.label, kb.layout == l.id, cx.listener(move |this, _, _, cx| this.set_layout(id.clone(), cx)))
            })));

        let backup = card()
            .child(card_header("Backup & import", Some("Your profiles, macros and effects live on this computer: the keyboard can't send them back".into())))
            .child(div().flex().flex_wrap().gap(px(8.)).px(px(16.)).pb(px(16.))
                .child(button("export", "Export backup", Btn::Outlined, Some("download"), true, cx.listener(|this, _, _, cx| this.export_backup(cx))))
                .child(button("import", "Import files…", Btn::Outlined, Some("upload"), true, cx.listener(|this, _, _, cx| this.import_files(cx)))))
            .child(div().px(px(16.)).pb(px(16.)).child(body("Import takes a Keyloom / OpenGK6X backup, or the official app's .gpr / .cmf profiles, .cms macros, .le effects, or its whole GK6XPlus-CMS folder.").text_size(px(12.))));

        div()
            .id("device-tab")
            .size_full()
            .overflow_y_scroll()
            .child(div().flex().gap(px(16.)).p(px(24.)).items_start()
                .child(div().flex_1().flex().flex_col().gap(px(16.)).child(info).child(layout))
                .child(div().flex_1().flex().flex_col().gap(px(16.)).child(profiles).child(backup)))
            .into_any_element()
    }
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "solid" => "One color",
        "keys" => "Painted keys",
        "breathing" => "Breathing",
        "cycle" => "Color cycle",
        "wave" => "Rainbow wave",
        "sweep" => "Sweep",
        _ => "Effect",
    }
}
