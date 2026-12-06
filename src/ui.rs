//! The window: app bar, home (keyboard list), settings, dialogs and snackbars.

use gpui::{
    AnyElement, ClipboardItem, Context, FontWeight, IntoElement, MouseButton, ParentElement, Render, Styled,
    Window, div, linear_color_stop, linear_gradient, prelude::*, px,
};

use crate::app::{BackendState, Confirm, DeviceInfo, Route, SetupKind, Studio, Tab, slot_label};
use crate::setup;
use crate::theme;
use crate::widgets::*;

impl Render for Studio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page: AnyElement = match self.route {
            Route::Home => self.home(window, cx),
            Route::Device => self.device_page(window, cx),
            Route::Settings => self.settings_page(window, cx),
        };
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(theme::background())
            .font_family(theme::FONT)
            .text_color(theme::text_high())
            .on_mouse_move(cx.listener(Self::on_drag_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_drag_end))
            .child(self.app_bar(cx))
            .child(div().flex_1().min_h_0().flex().flex_col().child(page))
            .children(self.confirm_dialog(cx))
            .children(self.setting_picker_dialog(cx))
            .when_some(self.snack.clone(), |d, (text, _)| d.child(snackbar(&text)))
    }
}

impl Studio {
    fn app_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let (title, subtitle) = match self.route {
            Route::Home => ("Keyloom".to_string(), Some("Keyboard configurator: Skyloong / GK6X, Royal Kludge, Redragon, Razer, Logitech, QMK / VIA".to_string())),
            Route::Settings => ("Settings".to_string(), None),
            Route::Device => (
                self.dev.as_ref().map(|d| d.title()).unwrap_or_default(),
                self.dev.as_ref().map(|d| {
                    if d.is_hw() {
                        return format!(
                            "{} · {}",
                            self.hw.as_ref().map(|h| h.driver_label.clone()).unwrap_or_else(|| d.driver.to_uppercase()),
                            d.usb_id.clone().unwrap_or_else(|| "USB".into())
                        );
                    }
                    format!(
                        "Model {} · Firmware {} · {}",
                        d.model_id.unwrap_or(0),
                        d.firmware_version.clone().unwrap_or_default(),
                        if d.wired { "USB cable" } else { "2.4 GHz receiver" }
                    )
                }),
            ),
        };
        let bar = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(64.))
            .px(px(8.))
            .child(if self.route == Route::Home {
                div()
                    .size(px(40.))
                    .ml(px(4.))
                    .rounded(px(10.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(linear_gradient(
                        135.,
                        linear_color_stop(theme::hsla_of(0xbb86fc), 0.),
                        linear_color_stop(theme::hsla_of(0x03dac6), 1.),
                    ))
                    .child(icon("keyboard", 24., theme::on_primary()))
                    .into_any_element()
            } else {
                icon_button("back", "arrow_back", theme::text_high(), cx.listener(|this, _, _, cx| {
                    this.route = Route::Home;
                    this.scan(cx);
                    cx.notify();
                }))
                .into_any_element()
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .ml(px(8.))
                    .child(div().text_size(px(20.)).font_weight(FontWeight::MEDIUM).child(title))
                    .when_some(subtitle, |d, s| {
                        d.child(div().text_size(px(12.)).text_color(theme::text_medium()).child(s))
                    }),
            )
            .when(self.live.running, |d| d.child(badge("● LIVE", theme::secondary())))
            .when(self.route == Route::Home, |d| {
                d.child(icon_button("refresh", "refresh", theme::text_high(), cx.listener(|this, _, _, cx| {
                    this.scan(cx);
                })))
            })
            .when(self.route != Route::Settings, |d| {
                d.child(icon_button("settings", "settings", theme::text_high(), cx.listener(|this, _, _, cx| {
                    this.route = Route::Settings;
                    this.load_env(cx);
                    cx.notify();
                })))
            });
        let mut header = div().flex().flex_col().flex_none().bg(theme::surface4()).shadow_md().child(bar);
        if self.route == Route::Device && self.kb.is_some() {
            let tabs = [
                (Tab::Keys, "keyboard", "Keys"),
                (Tab::Lighting, "palette", "Lighting"),
                (Tab::Settings, "tune", "Settings"),
                (Tab::Live, "bolt", "Live RGB"),
                (Tab::Macros, "code", "Macros"),
                (Tab::Device, "info", "Device"),
            ];
            let hw = self.hw.clone();
            let tabs: Vec<_> = tabs
                .into_iter()
                .filter(|(t, _, _)| match &hw {
                    None => *t != Tab::Settings,
                    Some(h) => match t {
                        Tab::Keys => !h.slots.is_empty(),
                        Tab::Lighting => h.lighting.is_some(),
                        Tab::Settings => !h.settings.is_empty(),
                        Tab::Device => true,
                        _ => false,
                    },
                })
                .collect();
            header = header.child(div().flex().px(px(8.)).children(tabs.into_iter().map(|(t, ic, label)| {
                tab(("tab", t as usize), ic, label, self.tab == t, cx.listener(move |this, _, _, cx| {
                    this.tab = t;
                    if t != Tab::Lighting {
                        this.editor = None;
                    }
                    if t == Tab::Live {
                        if let Some(g) = this.live.effect.clone() {
                            this.preview_effect(g, cx);
                        }
                    }
                    if t == Tab::Lighting {
                        this.preview = None;
                        if let Some(g) = this.selected_effect.clone() {
                            this.preview_effect(g, cx);
                        }
                    }
                    cx.notify();
                }))
            })));
        }
        header.into_any_element()
    }

    // ---------------------------------------------------------------------------------------------
    // home

    fn home(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // the home column: up to 1200 px wide, 24 px padding each side
        let col_w = f32::from(window.viewport_size().width).min(1200.) - 48.;
        let mut col = div().flex().flex_col().gap(px(20.)).p(px(24.)).max_w(px(1200.)).w_full().mx_auto();

        let ready = self.backend == BackendState::Ready;
        // Python missing: nothing works yet, so setup comes first. Otherwise GK6X support is an optional extra
        // shown under the keyboard list.
        let gk6x_missing = !self.paths.opengk6x_installed() || self.needs_data();
        let setup_first = !ready || self.setup_progress.is_some();
        if setup_first {
            col = col.child(self.setup_card(col_w, cx));
        }

        col = col.child(
            div()
                .flex()
                .items_end()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(div().text_size(px(24.)).child("Keyboards & mice"))
                        .child(body("Pick a keyboard or mouse to set up its keys, lighting and settings.")),
                )
                .when(self.scanning, |d| d.child(badge("Scanning…", theme::text_medium()))),
        );

        if ready {
            let real: Vec<DeviceInfo> = self.devices.clone();
            if real.is_empty() {
                col = col.child(
                    card().p(px(32.)).items_center().gap(px(12.))
                        .child(icon("usb", 56., theme::text_disabled()))
                        .child(div().text_size(px(18.)).child("No keyboard or mouse found"))
                        .child(body("Connect your keyboard or mouse. Keyloom works with Skyloong / GK6X, Royal Kludge, Redragon and QMK / VIA keyboards, and Razer and Logitech keyboards and mice; settings are written over the cable and keep working on 2.4 GHz and Bluetooth afterwards.").text_center().max_w(px(560.)))
                        .child(button("rescan", "Refresh", Btn::Outlined, Some("refresh"), true, cx.listener(|this, _, _, cx| this.scan(cx)))),
                );
            } else {
                col = col.child(div().flex().flex_wrap().gap(px(20.)).children(
                    real.into_iter().enumerate().map(|(i, d)| self.device_card(i, d, cx)),
                ));
            }
        } else if let BackendState::Failed(e) = &self.backend {
            col = col.child(
                card().p(px(16.)).gap(px(8.))
                    .child(div().flex().items_center().gap(px(8.)).child(icon("warning", 22., theme::error())).child("The keyboard backend failed to start"))
                    .child(div().text_size(px(12.)).text_color(theme::text_medium()).child(e.clone()))
                    .child(div().flex().gap(px(8.))
                        .child(button("retry", "Retry", Btn::Outlined, Some("refresh"), true, cx.listener(|this, _, _, cx| this.start_backend(cx))))
                        .child(button("reinstall", "Reinstall backend", Btn::Text, None, true, cx.listener(|this, _, _, cx| this.run_setup(SetupKind::Backend, None, cx))))),
            );
        }
        if !setup_first && gk6x_missing {
            col = col.child(self.setup_card(col_w, cx));
        }
        div().id("home").size_full().overflow_y_scroll().child(col).into_any_element()
    }

    fn device_card(&self, i: usize, d: DeviceInfo, cx: &mut Context<Self>) -> AnyElement {
        let ok = d.ok;
        let banner_from = if ok { 0x3700b3 } else { 0x3a3a3a };
        let banner_to = if ok { 0x018786 } else { 0x222222 };
        let status = if !ok {
            badge("Not available", theme::error())
        } else if d.supported == Some(false) {
            badge("No layout data", theme::warning())
        } else {
            badge("Ready", theme::success())
        };
        let detail = if ok && d.is_hw() {
            format!(
                "{} · {}",
                match d.driver.as_str() {
                    "via" => "QMK / VIA",
                    "rk" => "Royal Kludge",
                    "redragon" => "Redragon",
                    "razer" => "Razer (OpenRazer)",
                    "logitech" => "Logitech (Solaar)",
                    other => other,
                },
                d.usb_id.clone().unwrap_or_else(|| "USB".into())
            )
        } else if ok {
            format!(
                "Model {} · Firmware {}",
                d.model_id.unwrap_or(0),
                d.firmware_version.clone().unwrap_or_default()
            )
        } else {
            d.error.clone().unwrap_or_default()
        };
        let link = if d.wired { "USB" } else { "2.4 GHz" };
        let dev = d.clone();
        let live_here = self.live.running && self.dev.as_ref().map(|x| x.path == d.path).unwrap_or(false);
        let el = card()
            .id(("device", i))
            .w(px(340.))
            .cursor_pointer()
            .hover(|s| s.shadow_xl().bg(theme::surface2()))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_device(dev.clone(), cx);
                cx.notify();
            }))
            .child(
                div()
                    .relative()
                    .h(px(132.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(linear_gradient(
                        135.,
                        linear_color_stop(theme::hsla_of(banner_from), 0.),
                        linear_color_stop(theme::hsla_of(banner_to), 1.),
                    ))
                    .child(mini_keyboard(ok))
                    .child(div().absolute().top(px(12.)).right(px(12.)).child(badge(link, theme::text_high()))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .p(px(16.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(20.)).font_weight(FontWeight::MEDIUM).child(d.title()))
                            .child(status),
                    )
                    .child(body(detail).text_size(px(13.)))
                    .when(live_here, |c| c.child(badge("Live RGB running", theme::secondary()))),
            )
            .child(divider())
            .child(
                div().flex().justify_end().p(px(8.)).child(button(
                    ("configure", i),
                    "Configure",
                    Btn::Text,
                    Some("settings"),
                    ok,
                    {
                        let dev = d.clone();
                        cx.listener(move |this, _, _, cx| this.open_device(dev.clone(), cx))
                    },
                )),
            )
            ;
        // the ink goes on last so it shows over the banner too
        with_ripple(el, ("device", i), gpui::rgba(0xffffff33).into(), false).into_any_element()
    }

    fn setup_card(&self, col_w: f32, cx: &mut Context<Self>) -> AnyElement {
        let python_ok = self.python.as_ref().map(|(_, v)| setup::python_ok(v)).unwrap_or(false);
        let backend_ok = self.paths.opengk6x_installed();
        let mut c = card()
            .child(
                div()
                    .flex()
                    .w_full()
                    .items_center()
                    .gap(px(16.))
                    .p(px(20.))
                    .child(
                        div()
                            .size(px(48.))
                            .flex_none()
                            .rounded_full()
                            .bg(theme::primary_alpha(0x30))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("download", 26., theme::primary())),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(4.))
                            .child(div().text_size(px(20.)).font_weight(FontWeight::MEDIUM).child(if !python_ok {
                                "Set up Keyloom"
                            } else if backend_ok {
                                "Download GK6X keyboard data"
                            } else {
                                "Add Skyloong / GK6X support"
                            }))
                            .child(body(if !python_ok {
                                "Keyloom needs Python 3.11 or newer to talk to keyboards. Skyloong / GK6X keyboards \
                                 also need the OpenGK6X driver and keyboard data, which can be downloaded below."
                            } else {
                                "Only needed for Skyloong / GK6X keyboards: Keyloom drives them through OpenGK6X, an \
                                 open-source GK6X driver, with each model's key layout and the lighting-effect library \
                                 from the official GK6X software. Everything is downloaded into Keyloom's own folder; \
                                 nothing runs as root."
                            // GPUI wraps text to the whole row's width otherwise (icon and padding not counted)
                            }).max_w(px((col_w - 104.).max(200.)))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .px(px(20.))
                    .pb(px(12.))
                    .child(check_row(python_ok, &match &self.python {
                        Some((_, v)) if python_ok => format!("Python {v}"),
                        Some((_, v)) => format!("Python {v} is too old (3.11 or newer needed)"),
                        None => "Python 3 not found: install python3 (3.11 or newer)".into(),
                    }))
                    .child(check_row(backend_ok, if backend_ok { "OpenGK6X backend downloaded" } else { "OpenGK6X backend (≈ 1 MB from GitHub)" }))
                    .child(check_row(!self.needs_data(), if self.needs_data() {
                        "Keyboard data: official GK6X installer from Epomaker (144 MB, unpacked with a downloaded 7-Zip)"
                    } else {
                        "Keyboard data installed"
                    })),
            );
        if let Some(p) = &self.setup_progress {
            let g = p.lock().unwrap().clone();
            let frac = g.total.map(|t| g.done as f32 / t.max(1) as f32);
            let phase = self.started.elapsed().as_secs_f32() / 1.6;
            c = c.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .px(px(20.))
                    .pb(px(20.))
                    .child(div().flex().justify_between().text_size(px(13.))
                        .child(g.step.clone())
                        .child(div().text_color(theme::text_medium()).child(match g.total {
                            Some(t) => format!("{:.1} / {:.1} MB", g.done as f64 / 1e6, t as f64 / 1e6),
                            None if g.done > 0 => format!("{:.1} MB", g.done as f64 / 1e6),
                            None => String::new(),
                        })))
                    .child(linear_progress(frac, phase)),
            );
        } else {
            c = c.child(divider()).child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .p(px(12.))
                    .child(button("setup-full", if backend_ok { "Download official data" } else { "Set up" }, Btn::Contained, Some("download"), python_ok, cx.listener(|this, _, _, cx| this.run_setup(SetupKind::Official, None, cx))))
                    .child(button("setup-light", "Lightweight (layouts only, 10 MB)", Btn::Outlined, None, python_ok, cx.listener(|this, _, _, cx| this.run_setup(SetupKind::Light, None, cx))))
                    .child(button("setup-local", "Use a downloaded installer…", Btn::Text, Some("folder"), python_ok, cx.listener(|this, _, _, cx| this.pick_installer(cx)))),
            );
        }
        if let Some(e) = &self.setup_error {
            c = c.child(
                div()
                    .flex()
                    .gap(px(8.))
                    .mx(px(20.))
                    .mb(px(16.))
                    .p(px(12.))
                    .rounded(px(4.))
                    .bg(gpui::rgba(0xcf667922))
                    .child(icon("warning", 20., theme::error()))
                    .child(div().text_size(px(13.)).child(e.clone())),
            );
        }
        c.into_any_element()
    }

    // ---------------------------------------------------------------------------------------------
    // settings

    fn settings_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // GPUI wraps text to the column's width without the cards' padding: cap paragraphs to what fits
        let text_w = f32::from(window.viewport_size().width).min(860.) - 48. - 32.;
        let backend_version = self.paths.opengk6x_version();
        let installed = self.paths.opengk6x_installed();
        let env = self.env.clone().unwrap_or_default();
        let update_available = matches!((&self.latest_backend, &backend_version), (Some(l), Some(c)) if l != c);
        let busy = self.setup_progress.is_some();

        let backend_card = card()
            .child(card_header("Keyboard backend", Some("OpenGK6X (GPL-3.0), downloaded from GitHub and run with your Python".into())))
            .child(
                div().flex().flex_col().gap(px(6.)).px(px(16.)).pb(px(12.))
                    .child(info_row("Status", match (&self.backend, installed) {
                        (BackendState::Ready, _) => "Running".to_string(),
                        (BackendState::Starting, _) => "Starting…".to_string(),
                        (BackendState::Failed(e), _) => format!("Failed: {e}"),
                        (_, false) => "Not downloaded".to_string(),
                        _ => "Not running".to_string(),
                    }))
                    .child(info_row("OpenGK6X version", backend_version.clone().unwrap_or_else(|| "—".into())))
                    .when_some(self.latest_backend.clone(), |d, l| d.child(info_row("Latest on GitHub", l)))
                    .child(info_row("Python", self.python.as_ref().map(|(e, v)| format!("{v} ({e})")).unwrap_or_else(|| "not found".into())))
                    .child(info_row("Folder", self.paths.opengk6x().display().to_string())),
            )
            .child(divider())
            .child(
                div().flex().gap(px(8.)).p(px(8.))
                    .child(button("backend-update", if installed { if update_available { "Update now" } else { "Reinstall / update" } } else { "Download" }, if update_available { Btn::Contained } else { Btn::Outlined }, Some("download"), !busy, cx.listener(|this, _, _, cx| this.run_setup(SetupKind::Backend, None, cx))))
                    .child(button("backend-check", "Check for updates", Btn::Text, Some("refresh"), !busy, cx.listener(|this, _, _, cx| this.check_backend_update(cx))))
                    .child(button("backend-restart", "Restart backend", Btn::Text, None, installed && !busy, cx.listener(|this, _, _, cx| this.start_backend(cx)))),
            );

        let data_card = card()
            .child(card_header("Keyboard data", Some("Key layouts for every GK6X model and the official lighting-effect library".into())))
            .child(
                div().flex().flex_col().gap(px(6.)).px(px(16.)).pb(px(12.))
                    .child(info_row("Models", if env.models > 0 { env.models.to_string() } else { "none installed".into() }))
                    .child(info_row("Library effects", env.library_effects.to_string()))
                    .child(info_row("Folder", env.vendor_dir.clone().unwrap_or_else(|| self.paths.vendor().display().to_string())))
                    .child(info_row("7-Zip", if self.paths.sevenzip_installed() { "downloaded (tools/7zip)".into() } else { "downloaded when needed".to_string() })),
            )
            .when_some(self.setup_progress.as_ref().map(|p| p.lock().unwrap().clone()), |d, g| {
                let frac = g.total.map(|t| g.done as f32 / t.max(1) as f32);
                d.child(div().flex().flex_col().gap(px(6.)).px(px(16.)).pb(px(12.))
                    .child(div().text_size(px(13.)).child(g.step.clone()))
                    .child(linear_progress(frac, self.started.elapsed().as_secs_f32() / 1.6)))
            })
            .when_some(self.setup_error.clone(), |d, e| {
                d.child(div().px(px(16.)).pb(px(12.)).text_size(px(13.)).text_color(theme::error()).child(e))
            })
            .child(divider())
            .child(
                div().flex().flex_wrap().gap(px(8.)).p(px(8.))
                    .child(button("data-official", "Download official data (144 MB)", Btn::Outlined, Some("download"), !busy, cx.listener(|this, _, _, cx| this.run_setup(SetupKind::Official, None, cx))))
                    .child(button("data-light", "Lightweight data", Btn::Text, None, !busy, cx.listener(|this, _, _, cx| this.run_setup(SetupKind::Light, None, cx))))
                    .child(button("data-local", "Use local installer…", Btn::Text, Some("folder"), !busy, cx.listener(|this, _, _, cx| this.pick_installer(cx)))),
            );

        let cmd = format!(
            "printf '%s' '{}' | sudo tee /etc/udev/rules.d/70-keyloom.rules >/dev/null && sudo udevadm control --reload && sudo udevadm trigger",
            setup::UDEV_RULE.replace('\'', "'\\''")
        );
        let access_card = card()
            .child(card_header("Device access", Some("Only needed if a keyboard shows “No permission”".into())))
            .child(
                div().flex().flex_col().gap(px(8.)).px(px(16.)).pb(px(12.))
                    .child(body("Linux only lets programs open a keyboard's configuration interface with a udev rule. OpenRGB's rules already include GK6X keyboards. To add Keyloom's own rule, run this once in a terminal, then replug the keyboard:").max_w(px(text_w)))
                    .child(
                        div().p(px(12.)).rounded(px(4.)).bg(gpui::rgb(0x0d0d0d)).font_family("monospace")
                            .text_size(px(12.)).text_color(theme::text_high())
                            .child(setup::UDEV_RULE.trim().to_string()),
                    ),
            )
            .child(divider())
            .child(div().flex().p(px(8.)).child(button("copy-udev", "Copy install command", Btn::Text, Some("content_copy"), true, cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(cmd.clone()));
                this.toast("Command copied. Paste it into a terminal.", cx);
            }))));

        let root = self.paths.root.clone();
        let about_card = card()
            .child(card_header("About", None))
            .child(
                div().flex().flex_col().gap(px(6.)).px(px(16.)).pb(px(16.))
                    .child(body("Keyloom 0.1 — one Material Design configurator for Skyloong / GK6X, Royal Kludge, Redragon, Razer, Logitech and QMK / VIA keyboards.").max_w(px(text_w)))
                    .child(body("Keyboard protocol: OpenGK6X by AbdulWasayWk (GPL-3.0), building on pixeltris/GK6X (MIT). Razer: OpenRazer (GPL-2.0) with Polychromatic's key maps (GPL-3.0). Logitech: your installed Solaar (GPL-2.0). Keyboard data © the GK6X software's makers, extracted from your own download. 7-Zip by Igor Pavlov (LGPL). Roboto font (Apache-2.0).").max_w(px(text_w)))
                    .child(info_row("Your settings", env.config_dir.clone()))
                    .child(info_row("Downloads & tools", root.display().to_string())),
            )
            .child(divider())
            .child(div().flex().p(px(8.)).child(button("open-folder", "Open folder", Btn::Text, Some("folder"), true, cx.listener(move |_, _, _, cx| {
                cx.open_url(&format!("file://{}", root.display()));
            }))));

        div()
            .id("settings")
            .size_full()
            .overflow_y_scroll()
            .child(
                div().flex().flex_col().gap(px(16.)).p(px(24.)).max_w(px(860.)).w_full().mx_auto()
                    .child(backend_card)
                    .child(data_card)
                    .child(access_card)
                    .child(about_card),
            )
            .into_any_element()
    }

    // ---------------------------------------------------------------------------------------------
    // dialogs

    fn confirm_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.confirm.clone()?;
        let (title, text, ok, danger) = match &c {
            Confirm::ApplyProfile(slot) if slot == "standard" => (
                "Change the keyboard's own layout?".to_string(),
                "The Standard profile is the keyboard's built-in layout; it's also used over 2.4 GHz and Bluetooth. \
                 If something goes wrong, hold Fn + Esc + Q for a few seconds to reset the keyboard to factory settings."
                    .to_string(),
                "Write",
                false,
            ),
            Confirm::ApplyProfile(slot) => (
                format!("Write {}?", slot_label(slot)),
                "Keyloom hasn't written this profile before. Writing replaces whatever the keyboard has in it \
                 (for example settings made with the official app); keyboards can't send their settings back, so \
                 those can't be saved first. The keyboard switches to this profile afterwards."
                    .to_string(),
                "Write",
                false,
            ),
            Confirm::WriteCustom => (
                "Replace the keyboard's custom effects?".to_string(),
                "This replaces the effects you cycle through with Fn + ] (for example the ones the keyboard came with \
                 or ones from the official app). They can't be read back from the keyboard."
                    .to_string(),
                "Replace",
                false,
            ),
            Confirm::DeleteEffect(_) => (
                "Delete this effect?".to_string(),
                "It's removed from your library and from the keyboard's list (re-write the list to update the keyboard)."
                    .to_string(),
                "Delete",
                true,
            ),
            Confirm::DeleteMacro(name) => (
                format!("Delete macro “{name}”?"),
                "Keys that run it stop working until you bind them to something else.".to_string(),
                "Delete",
                true,
            ),
            Confirm::ResetProfile(slot) => (
                format!("Reset {}?", slot_label(slot)),
                "Every key goes back to the keyboard's default. Nothing is written until you apply.".to_string(),
                "Reset",
                true,
            ),
        };
        let cancel = button("dlg-cancel", "Cancel", Btn::Text, None, true, cx.listener(|this, _, _, cx| {
            this.confirm = None;
            cx.notify();
        }));
        let confirm = button("dlg-ok", ok, if danger { Btn::Danger } else { Btn::Contained }, None, true, cx.listener(move |this, _, _, cx| {
            this.confirm = None;
            match c.clone() {
                Confirm::ApplyProfile(slot) => this.apply_profile(slot, cx),
                Confirm::WriteCustom => this.write_custom(cx),
                Confirm::DeleteEffect(g) => this.delete_effect(g, cx),
                Confirm::DeleteMacro(n) => this.delete_macro(n, cx),
                Confirm::ResetProfile(s) => this.reset_profile(s, cx),
            }
            cx.notify();
        }));
        Some(
            dialog(&title, body(text).into_any_element(), vec![cancel.into_any_element(), confirm.into_any_element()])
                .into_any_element(),
        )
    }
}

fn check_row(ok: bool, text: &str) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(13.))
        .child(icon(if ok { "check_circle" } else { "info" }, 18., if ok { theme::success() } else { theme::text_disabled() }))
        .child(div().text_color(if ok { theme::text_high() } else { theme::text_medium() }).child(text.to_string()))
}

pub fn info_row(label: &str, value: String) -> gpui::Div {
    div()
        .flex()
        .gap(px(16.))
        .text_size(px(13.))
        .child(div().w(px(150.)).flex_none().text_color(theme::text_medium()).child(label.to_string()))
        .child(div().flex_1().min_w_0().text_color(theme::text_high()).child(value))
}

/// A tiny stylised keyboard for the device cards.
fn mini_keyboard(lit: bool) -> gpui::Div {
    let rows: [&[f32]; 5] = [
        &[1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 2.],
        &[1.5, 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1.5],
        &[1.75, 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 2.25],
        &[2.25, 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1.75],
        &[1.25, 1.25, 1.25, 6.25, 1., 1., 1., 1., 1.],
    ];
    let unit = 15.0;
    let mut col = div().flex().flex_col().gap(px(2.)).p(px(6.)).rounded(px(6.)).bg(gpui::rgba(0x000000a0)).shadow_lg();
    let mut n = 0u32;
    for row in rows {
        let mut r = div().flex().gap(px(2.));
        for w in row {
            let hue = (n as f32 * 0.037) % 1.0;
            n += 1;
            let c = if lit { theme::hsv_to_rgb(hue, 0.75, 1.0) } else { 0x3a3a3a };
            r = r.child(
                div()
                    .w(px(unit * w - 2.))
                    .h(px(unit - 2.))
                    .rounded(px(2.))
                    .bg(theme::rgb_u32(c))
                    .when(lit, |d| d.opacity(0.9)),
            );
        }
        col = col.child(r);
    }
    col
}
