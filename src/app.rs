//! The application state and everything that isn't drawing: talking to the bridge, setup, routing.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AppContext, Bounds, Context, Entity, Pixels, Subscription, Window};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::bridge::Bridge;
use crate::setup::{self, Paths, Progress, SharedProgress};
use crate::text_input::{InputEvent, TextInput};

// ---------------------------------------------------------------------------------------------------
// Data from the bridge

#[derive(Deserialize, Clone, Debug, Default)]
pub struct DeviceInfo {
    pub path: String,
    pub link: String,
    #[serde(default)]
    pub wired: bool,
    #[serde(default)]
    pub product: String,
    #[serde(default)]
    pub ok: bool,
    pub model_id: Option<i64>,
    pub firmware_id: Option<String>,
    pub firmware_version: Option<String>,
    pub matrix: Option<Vec<u32>>,
    pub model_name: Option<String>,
    pub supported: Option<bool>,
    pub error: Option<String>,
    /// "gk6x" (OpenGK6X), or a drivers.py driver: "redragon", "rk", "via", "razer"
    #[serde(default)]
    pub driver: String,
    pub usb_id: Option<String>,
}

impl DeviceInfo {
    pub fn is_hw(&self) -> bool {
        !self.driver.is_empty() && self.driver != "gk6x"
    }
}

/// A keyboard handled by drivers.py (Redragon, Royal Kludge, QMK/VIA, Razer): what `hw_open` returns besides the
/// layout, key layers and actions (which reuse the GK6X types).
#[derive(Deserialize, Clone, Debug, Default)]
pub struct HwInfo {
    pub driver: String,
    pub driver_label: String,
    pub slots: Vec<SlotOpt>,
    pub lighting: Option<HwLighting>,
    #[serde(default)]
    pub paint: bool,
    #[serde(default)]
    pub keys_note: String,
    #[serde(default)]
    pub lighting_note: String,
    /// generic device settings (Logitech via Solaar): DPI, scroll wheel, Fn swap, key diversion, …
    #[serde(default)]
    pub settings: Vec<HwSetting>,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct HwChoice {
    pub id: i64,
    pub label: String,
}

/// One device setting. `kind`: toggle, choice, range, map (a choice or number per key), toggles (one switch per
/// key) or other (shown read-only as `text`).
#[derive(Deserialize, Clone, Debug, Default)]
pub struct HwSetting {
    pub name: String,
    pub label: String,
    #[serde(default)]
    pub description: String,
    pub kind: String,
    #[serde(default)]
    pub value: Value,
    #[serde(default)]
    pub choices: Vec<HwChoice>,
    pub min: Option<i64>,
    pub max: Option<i64>,
    #[serde(default)]
    pub keys: Vec<HwSettingKey>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub unreadable: bool,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct HwSettingKey {
    pub key: i64,
    pub label: String,
    #[serde(default)]
    pub value: Value,
    #[serde(default)]
    pub choices: Vec<HwChoice>,
    pub min: Option<i64>,
    pub max: Option<i64>,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct SlotOpt {
    pub id: String,
    pub label: String,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct HwLighting {
    pub modes: Vec<HwMode>,
    pub brightness_max: i64,
    pub speed_max: i64,
    pub speed_min: Option<i64>,
    #[serde(default)]
    pub has_random: bool,
    #[serde(default)]
    pub has_sleep: bool,
    pub state: HwLightState,
    pub custom_mode: Option<i64>,
    #[serde(default)]
    pub paint_colors: HashMap<String, String>,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct HwMode {
    pub id: i64,
    pub label: String,
    #[serde(default)]
    pub color: bool,
    #[serde(default)]
    pub speed: bool,
    #[serde(default)]
    pub brightness: bool,
    /// Whether "Random colors" applies to this mode (missing: every color mode, when the driver has random)
    #[serde(default)]
    pub random: Option<bool>,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct HwLightState {
    pub mode: i64,
    pub brightness: i64,
    pub speed: i64,
    pub color: String,
    #[serde(default)]
    pub random: bool,
    #[serde(default)]
    pub sleep: i64,
}

impl DeviceInfo {
    pub fn title(&self) -> String {
        match &self.model_name {
            Some(n) => n.clone(),
            None if self.ok => format!("GK6X keyboard {}", self.model_id.unwrap_or(0)),
            None => if self.product.is_empty() { "GK6X device".into() } else { self.product.clone() },
        }
    }
}

#[derive(Deserialize, Clone, Debug)]
pub struct KeyInfo {
    pub name: String,
    pub show: String,
    pub logic: i64,
    pub led: i64,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub shape: Option<String>,
    pub knob: Option<String>,
    pub knob_role: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct KnobInfo {
    pub name: String,
    pub left: String,
    pub right: String,
    pub press: String,
}

#[derive(Deserialize, Clone, Debug)]
pub struct LayoutOpt {
    pub id: String,
    pub label: String,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "PascalCase")]
pub struct Area {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Deserialize, Clone, Debug)]
pub struct KeyboardModel {
    pub model: i64,
    pub model_name: Option<String>,
    pub layout: String,
    pub layouts: Vec<LayoutOpt>,
    pub keys: Vec<KeyInfo>,
    pub knobs: Vec<KnobInfo>,
    pub screen: Option<Area>,
    pub fn_layer: bool,
    pub profile_lighting: bool,
    pub live_mode: bool,
    pub wireless_standard_only: bool,
    pub live_leds: i64,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct Binding {
    pub cap: String,
    pub label: String,
    pub binding: Option<String>,
    #[serde(default)]
    pub changed: bool,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct ProfileData {
    pub slot: String,
    pub exists: bool,
    pub name: String,
    pub status: Option<String>,
    pub status_text: String,
    pub keys: HashMap<String, Binding>,
    pub fn_keys: HashMap<String, Binding>,
    pub changed: usize,
}

#[derive(Deserialize, Clone, Debug)]
pub struct ActionItem {
    pub name: String,
    pub label: String,
    #[serde(default)]
    pub category: String,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct ActionsData {
    pub actions: Vec<ActionItem>,
    pub knob_actions: Vec<ActionItem>,
    pub macros: Vec<String>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct EffectItem {
    pub guid: String,
    pub name: String,
    pub source: String,
    pub kind: Option<String>,
    pub params: Option<Value>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct NamedGuid {
    pub guid: String,
    pub name: String,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct LightingData {
    pub custom: Vec<NamedGuid>,
    pub status: Option<String>,
    pub slots: usize,
    pub status_text: String,
}

#[derive(Deserialize, Clone, Debug)]
pub struct MacroItem {
    pub name: String,
    pub text: String,
    pub steps: usize,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct EnvInfo {
    pub python: String,
    pub vendor_dir: Option<String>,
    pub models: usize,
    pub library_effects: usize,
    pub config_dir: String,
}

/// Frames of a lighting preview: LED → 0xRRGGBB.
#[derive(Clone, Default)]
pub struct Preview {
    pub frames: Vec<HashMap<i64, u32>>,
    pub index: usize,
}

impl Preview {
    fn from_json(v: &Value) -> Self {
        let frames = v["frames"]
            .as_array()
            .map(|fs| {
                fs.iter()
                    .map(|f| {
                        f.as_array()
                            .map(|leds| {
                                leds.iter()
                                    .filter_map(|e| {
                                        let led = e.get(0)?.as_i64()?;
                                        let col = u32::from_str_radix(e.get(1)?.as_str()?, 16).ok()?;
                                        Some((led, col))
                                    })
                                    .collect()
                            })
                            .unwrap_or_default()
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self { frames, index: 0 }
    }
    pub fn current(&self) -> Option<&HashMap<i64, u32>> {
        self.frames.get(self.index)
    }
}

// ---------------------------------------------------------------------------------------------------
// UI state

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Route {
    Home,
    Device,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Keys,
    Lighting,
    Live,
    Macros,
    Device,
    /// generic device settings (Logitech via Solaar)
    Settings,
}

#[derive(Clone, PartialEq, Debug)]
pub enum BackendState {
    /// Python missing, OpenGK6X not downloaded, …
    NeedsSetup,
    Starting,
    Ready,
    Failed(String),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum SetupKind {
    /// OpenGK6X + 7-Zip + the official installer's data (layouts + effect library)
    Official,
    /// OpenGK6X + pixeltris layouts
    Light,
    /// only download / update OpenGK6X
    Backend,
}

#[derive(Clone, Debug)]
pub enum Confirm {
    ApplyProfile(String),
    WriteCustom,
    DeleteEffect(String),
    DeleteMacro(String),
    ResetProfile(String),
}

#[derive(Clone, Debug)]
pub struct Busy {
    pub label: String,
    pub done: u64,
    pub total: u64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum LiveSource {
    Effect,
    Paint,
}

pub struct LiveState {
    pub running: bool,
    pub source: LiveSource,
    pub effect: Option<String>,
    pub colors: HashMap<i64, u32>,
    pub speed: f32,
    pub brightness: f32,
    pub typing: String,
    pub typing_color: u32,
    pub exit: String,
}

pub struct EffectEditor {
    pub guid: Option<String>,
    pub kind: String,
    pub speed: f32,
    pub hold: f32,
    pub length: f32,
    pub width: f32,
    pub direction: String,
    pub painted: HashMap<i64, u32>,
    pub background: Option<u32>,
    pub dirty_preview: Option<Instant>,
}

impl Default for EffectEditor {
    fn default() -> Self {
        Self {
            guid: None,
            kind: "wave".into(),
            speed: 120.0,
            hold: 5.0,
            length: 1.0,
            width: 2.0,
            direction: "right".into(),
            painted: HashMap::new(),
            background: None,
            dirty_preview: None,
        }
    }
}

/// Called with the slider's new value; `done` is true when the mouse button is released.
pub type SliderFn = Rc<dyn Fn(&mut Studio, f32, bool, &mut Context<Studio>)>;

/// Which slider is being dragged, plus every slider's last bounds (for mouse position → value).
#[derive(Default)]
pub struct SliderState {
    pub bounds: Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>,
    pub dragging: Option<(&'static str, f32, f32, SliderFn)>,
}

pub struct Studio {
    pub paths: Paths,
    pub python: Option<(String, String)>,
    pub bridge: Option<Arc<Bridge>>,
    pub backend: BackendState,
    pub env: Option<EnvInfo>,
    pub setup_progress: Option<SharedProgress>,
    pub setup_error: Option<String>,
    pub latest_backend: Option<String>,

    pub route: Route,
    pub devices: Vec<DeviceInfo>,
    pub scanning: bool,
    pub last_scan: Option<Instant>,

    // the open keyboard
    pub dev: Option<DeviceInfo>,
    pub hw: Option<HwInfo>,
    pub hw_paint: HashMap<i64, u32>,
    pub kb: Option<KeyboardModel>,
    pub kb_error: Option<String>,
    pub tab: Tab,
    pub profiles: Vec<ProfileData>,
    pub slot: String,
    pub fn_layer: bool,
    pub selected_key: Option<String>,
    pub actions: ActionsData,
    pub action_category: String,
    pub macro_repeat: String,
    pub presets: Vec<(String, String)>,

    pub effects: Vec<EffectItem>,
    pub lighting: LightingData,
    pub selected_effect: Option<String>,
    pub preview: Option<Preview>,
    pub editor: Option<EffectEditor>,
    pub color: u32,
    pub hsv: (f32, f32, f32),

    pub live: LiveState,
    pub macros: Vec<MacroItem>,
    pub editing_macro: Option<String>,

    pub confirm: Option<Confirm>,
    pub busy: Option<Busy>,
    pub snack: Option<(String, Instant)>,
    pub sliders: SliderState,
    /// open choice list for a long setting: (setting name, key for per-key settings)
    pub setting_picker: Option<(String, Option<i64>)>,
    pub started: Instant,

    // text fields
    pub search: Entity<TextInput>,
    pub combo: Entity<TextInput>,
    pub effect_name: Entity<TextInput>,
    pub macro_name: Entity<TextInput>,
    pub macro_text: Entity<TextInput>,
    pub profile_name: Entity<TextInput>,
    pub hex_input: Entity<TextInput>,
    _subs: Vec<Subscription>,
}

pub const SLOTS: [&str; 4] = ["standard", "1", "2", "3"];

pub fn slot_label(slot: &str) -> String {
    if slot == "standard" { "Standard".into() } else { format!("Profile {slot}") }
}

impl Studio {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new(cx, "", "Search actions"));
        let combo = cx.new(|cx| TextInput::new(cx, "Custom shortcut", "e.g. ctrl+shift+t"));
        let effect_name = cx.new(|cx| TextInput::new(cx, "Effect name", "My effect"));
        let macro_name = cx.new(|cx| TextInput::new(cx, "Macro name", "copy-paste"));
        let macro_text = cx.new(|cx| TextInput::new(cx, "Steps", "+ctrl c -ctrl 100ms enter"));
        let profile_name = cx.new(|cx| TextInput::new(cx, "Profile name", "Gaming"));
        let hex_input = cx.new(|cx| TextInput::new(cx, "Hex", "#ff0000"));

        let mut subs = vec![];
        for input in [&search, &effect_name, &macro_name, &macro_text, &profile_name] {
            subs.push(cx.subscribe(input, |_, _, _: &InputEvent, cx| cx.notify()));
        }
        subs.push(cx.subscribe_in(&combo, window, |this, _, ev: &InputEvent, _, cx| {
            if let InputEvent::Submit = ev {
                this.bind_combo(cx);
            }
            cx.notify();
        }));
        subs.push(cx.subscribe_in(&hex_input, window, |this, input, ev: &InputEvent, _, cx| {
            if let InputEvent::Submit = ev {
                let t = input.read(cx).text();
                let t = t.trim().trim_start_matches('#').trim_start_matches("0x");
                if let Ok(c) = u32::from_str_radix(t, 16) {
                    if t.len() == 6 {
                        this.set_color(c & 0xffffff, cx);
                    }
                }
            }
        }));
        subs.push(cx.subscribe_in(&profile_name, window, |this, input, ev: &InputEvent, _, cx| {
            if let InputEvent::Submit = ev {
                let name = input.read(cx).text();
                this.rename_profile(name, cx);
            }
        }));
        subs.push(cx.on_app_quit(|this: &mut Self, _cx| {
            if let Some(b) = this.bridge.take() {
                b.shutdown();
            }
            async {}
        }));

        let python = setup::python();
        let paths = Paths::new();
        let mut this = Self {
            paths,
            python,
            bridge: None,
            backend: BackendState::NeedsSetup,
            env: None,
            setup_progress: None,
            setup_error: None,
            latest_backend: None,
            route: Route::Home,
            devices: vec![],
            scanning: false,
            last_scan: None,
            dev: None,
            kb: None,
            kb_error: None,
            tab: Tab::Keys,
            profiles: vec![],
            slot: "1".into(),
            fn_layer: false,
            selected_key: None,
            actions: ActionsData::default(),
            action_category: "All".into(),
            macro_repeat: "times".into(),
            presets: vec![],
            effects: vec![],
            lighting: LightingData::default(),
            selected_effect: None,
            preview: None,
            editor: None,
            color: 0xbb86fc,
            hsv: (0.0, 0.0, 1.0),
            live: LiveState {
                running: false,
                source: LiveSource::Effect,
                effect: None,
                colors: HashMap::new(),
                speed: 1.0,
                brightness: 100.0,
                typing: "glow".into(),
                typing_color: 0xffffff,
                exit: "standard".into(),
            },
            macros: vec![],
            editing_macro: None,
            hw: None,
            hw_paint: HashMap::new(),
            confirm: None,
            busy: None,
            snack: None,
            sliders: SliderState::default(),
            setting_picker: None,
            started: Instant::now(),
            search,
            combo,
            effect_name,
            macro_name,
            macro_text,
            profile_name,
            hex_input,
            _subs: subs,
        };
        this.set_color(0xbb86fc, cx);
        this.start_backend(cx);
        this.start_ticker(cx);
        this
    }

    // -----------------------------------------------------------------------------------------------
    // plumbing

    pub fn toast(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.snack = Some((text.into(), Instant::now()));
        cx.notify();
    }

    /// Run a bridge command in the background; `done` gets the result on the UI thread.
    pub fn call(
        &mut self,
        cmd: &'static str,
        args: Value,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, anyhow::Result<Value>, &mut Context<Self>) + 'static,
    ) {
        let Some(bridge) = self.bridge.clone() else {
            done(self, Err(anyhow::anyhow!("The backend isn't running. Open Settings to set it up.")), cx);
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { bridge.call(cmd, args) }).await;
            this.update(cx, |this, cx| {
                done(this, result, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Like `call`, but failures become a snackbar and `ok` only runs on success.
    pub fn call_ok(
        &mut self,
        cmd: &'static str,
        args: Value,
        cx: &mut Context<Self>,
        ok: impl FnOnce(&mut Self, Value, &mut Context<Self>) + 'static,
    ) {
        self.call(cmd, args, cx, move |this, r, cx| match r {
            Ok(v) => ok(this, v, cx),
            Err(e) => this.toast(e.to_string(), cx),
        });
    }

    fn start_ticker(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(50)).await;
                if this.update(cx, |this, cx| this.tick(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let mut dirty = false;
        if let Some(bridge) = self.bridge.clone() {
            for ev in bridge.take_events() {
                match ev["event"].as_str() {
                    Some("progress") => {
                        if let Some(b) = self.busy.as_mut() {
                            b.done = ev["done"].as_u64().unwrap_or(0);
                            b.total = ev["total"].as_u64().unwrap_or(0);
                            dirty = true;
                        }
                    }
                    Some("live") => {
                        let running = ev["running"].as_bool().unwrap_or(false);
                        self.live.running = running;
                        if !running {
                            if let Some(e) = ev["error"].as_str() {
                                self.toast(format!("Live mode ended: {e}"), cx);
                            }
                        }
                        dirty = true;
                    }
                    _ => {}
                }
            }
            if !bridge.is_alive() && self.backend == BackendState::Ready {
                self.backend = BackendState::Failed(format!("The backend stopped.\n{}", bridge.last_errors()));
                dirty = true;
            }
        }
        // animate whatever preview is on screen
        let animating = self.route == Route::Device
            && matches!(self.tab, Tab::Lighting | Tab::Live)
            && !(self.tab == Tab::Live && self.live.source == LiveSource::Paint);
        if animating {
            if let Some(p) = self.preview.as_mut() {
                if p.frames.len() > 1 {
                    p.index = (p.index + 1) % p.frames.len();
                    dirty = true;
                }
            }
        }
        if let Some(ed) = self.editor.as_mut() {
            if let Some(t) = ed.dirty_preview {
                if t.elapsed() > Duration::from_millis(250) {
                    ed.dirty_preview = None;
                    self.preview_editor(cx);
                }
            }
        }
        if self.setup_progress.is_some() || self.busy.is_some() || self.scanning {
            dirty = true;
        }
        if let Some((_, t)) = &self.snack {
            if t.elapsed() > Duration::from_secs(5) {
                self.snack = None;
                dirty = true;
            }
        }
        // rescan for keyboards now and then on the home page
        if self.route == Route::Home
            && self.backend == BackendState::Ready
            && !self.scanning
            && self.last_scan.map(|t| t.elapsed() > Duration::from_secs(4)).unwrap_or(true)
        {
            self.scan(cx);
        }
        if dirty {
            cx.notify();
        }
    }

    // -----------------------------------------------------------------------------------------------
    // backend + setup

    pub fn start_backend(&mut self, cx: &mut Context<Self>) {
        let Some((python, version)) = self.python.clone() else {
            self.backend = BackendState::NeedsSetup;
            return;
        };
        // OpenGK6X is optional: without it the bridge still runs every other driver
        if !setup::python_ok(&version) {
            self.backend = BackendState::NeedsSetup;
            return;
        }
        if let Some(old) = self.bridge.take() {
            cx.background_executor().spawn(async move { old.shutdown() }).detach();
        }
        self.backend = BackendState::Starting;
        let paths = self.paths.clone();
        cx.spawn(async move |this, cx| {
            let r = cx.background_executor().spawn(async move { Bridge::start(&paths, &python) }).await;
            this.update(cx, |this, cx| {
                match r {
                    Ok(b) => {
                        this.bridge = Some(Arc::new(b));
                        this.backend = BackendState::Ready;
                        this.load_env(cx);
                        this.scan(cx);
                    }
                    Err(e) => this.backend = BackendState::Failed(e.to_string()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn load_env(&mut self, cx: &mut Context<Self>) {
        self.call("env", json!({}), cx, |this, r, _| {
            if let Ok(v) = r {
                this.env = serde_json::from_value(v).ok();
            }
        });
    }

    pub fn needs_data(&self) -> bool {
        !self.paths.vendor_ready()
    }

    pub fn run_setup(&mut self, kind: SetupKind, local_zip: Option<std::path::PathBuf>, cx: &mut Context<Self>) {
        if self.setup_progress.is_some() {
            return;
        }
        let Some((python, version)) = self.python.clone() else {
            self.setup_error = Some("Python 3 isn't installed. Install python3 (3.11 or newer) and restart.".into());
            cx.notify();
            return;
        };
        if !setup::python_ok(&version) {
            self.setup_error = Some(format!("Python {version} is too old: OpenGK6X needs 3.11 or newer."));
            cx.notify();
            return;
        }
        // live mode would be cut by restarting the backend
        if self.live.running {
            self.stop_live(cx);
        }
        let progress: SharedProgress = Arc::new(std::sync::Mutex::new(Progress::default()));
        self.setup_progress = Some(progress.clone());
        self.setup_error = None;
        let paths = self.paths.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { do_setup(&paths, &python, kind, local_zip, &progress) })
                .await;
            this.update(cx, |this, cx| {
                this.setup_progress = None;
                match result {
                    Ok(msg) => this.toast(msg, cx),
                    Err(e) => this.setup_error = Some(format!("{e:#}")),
                }
                this.start_backend(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub fn check_backend_update(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let latest =
                cx.background_executor().spawn(async move { setup::latest_commit(setup::OPENGK6X_REPO) }).await;
            this.update(cx, |this, cx| {
                this.latest_backend = latest.clone();
                match (latest, this.paths.opengk6x_version()) {
                    (Some(l), Some(cur)) if l == cur => this.toast("OpenGK6X is up to date.", cx),
                    (Some(_), _) => this.toast("A newer OpenGK6X is available: press Update.", cx),
                    (None, _) => this.toast("Couldn't reach GitHub to check for updates.", cx),
                }
            })
            .ok();
        })
        .detach();
    }

    // -----------------------------------------------------------------------------------------------
    // devices

    pub fn scan(&mut self, cx: &mut Context<Self>) {
        if self.scanning || self.bridge.is_none() {
            return;
        }
        self.scanning = true;
        self.call("devices", json!({}), cx, |this, r, cx| {
            this.scanning = false;
            this.last_scan = Some(Instant::now());
            match r {
                Ok(v) => this.devices = serde_json::from_value(v).unwrap_or_default(),
                Err(e) => this.toast(e.to_string(), cx),
            }
            // KEYLOOM_OPEN=1 [KEYLOOM_TAB=keys|lighting|live|macros|device]: open the first keyboard
            if this.dev.is_none() && std::env::var_os("KEYLOOM_OPEN").is_some() {
                let want = std::env::var("KEYLOOM_OPEN").unwrap_or_default();
                if let Some(d) = this.devices.iter().find(|d| d.ok && (d.driver == want || !d.is_hw() && want == "1")).cloned() {
                    this.open_device(d, cx);
                    this.tab = match std::env::var("KEYLOOM_TAB").unwrap_or_default().as_str() {
                        "lighting" => Tab::Lighting,
                        "live" => Tab::Live,
                        "macros" => Tab::Macros,
                        "device" => Tab::Device,
                        "settings" => Tab::Settings,
                        _ => Tab::Keys,
                    };
                }
            }
        });
    }

    pub fn open_device(&mut self, dev: DeviceInfo, cx: &mut Context<Self>) {
        self.route = Route::Device;
        self.kb = None;
        self.kb_error = None;
        self.selected_key = None;
        self.preview = None;
        self.editor = None;
        self.selected_effect = None;
        self.profiles.clear();
        self.tab = Tab::Keys;
        self.slot = "1".into();
        self.fn_layer = false;
        let model = dev.model_id;
        self.dev = Some(dev.clone());
        self.hw = None;
        self.hw_paint.clear();
        if !dev.ok {
            self.kb_error = dev.error.clone();
            return;
        }
        if dev.is_hw() {
            self.open_hw(dev, cx);
            return;
        }
        let Some(model) = model else { return };
        if dev.supported == Some(false) {
            self.kb_error = Some(format!(
                "There's no layout data for this keyboard (model {model}) in the installed keyboard data. \
                 Try Settings → Keyboard data → Download official data."
            ));
            return;
        }
        self.call("keyboard", json!({"model": model}), cx, |this, r, _| match r {
            Ok(v) => match serde_json::from_value::<KeyboardModel>(v) {
                Ok(kb) => this.kb = Some(kb),
                Err(e) => this.kb_error = Some(format!("Unexpected keyboard data: {e}")),
            },
            Err(e) => this.kb_error = Some(e.to_string()),
        });
        self.reload_profiles(cx);
        self.reload_actions(cx);
        self.reload_effects(cx);
        self.reload_lighting(cx);
        self.reload_macros(cx);
        self.call_ok("presets", json!({"model": model}), cx, |this, v, _| {
            this.presets = v
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|p| Some((p["title"].as_str()?.to_string(), p["name"].as_str()?.to_string())))
                        .collect()
                })
                .unwrap_or_default();
        });
    }

    fn open_hw(&mut self, dev: DeviceInfo, cx: &mut Context<Self>) {
        self.presets.clear();
        self.effects.clear();
        self.macros.clear();
        self.call("hw_open", json!({"path": dev.path}), cx, |this, r, cx| {
            let v = match r {
                Ok(v) => v,
                Err(e) => {
                    this.kb_error = Some(e.to_string());
                    return;
                }
            };
            let hw: HwInfo = match serde_json::from_value(v.clone()) {
                Ok(h) => h,
                Err(e) => {
                    this.kb_error = Some(format!("Unexpected keyboard data: {e}"));
                    return;
                }
            };
            this.profiles = serde_json::from_value(v["profiles"].clone()).unwrap_or_default();
            this.actions = serde_json::from_value(v["actions"].clone()).unwrap_or_default();
            if let Some(l) = &hw.lighting {
                this.hw_paint = l
                    .paint_colors
                    .iter()
                    .filter_map(|(k, c)| Some((k.parse().ok()?, parse_hex(c)?)))
                    .collect();
                if let Some(c) = parse_hex(&l.state.color) {
                    this.set_color(c, cx);
                }
            }
            match hw.slots.first() {
                Some(s) => this.slot = s.id.clone(),
                None if hw.lighting.is_none() && !hw.settings.is_empty() => this.tab = Tab::Settings,
                None => this.tab = Tab::Lighting,
            }
            this.hw = Some(hw);
            match serde_json::from_value::<KeyboardModel>(v["keyboard"].clone()) {
                Ok(kb) => this.kb = Some(kb),
                Err(e) => this.kb_error = Some(format!("Unexpected keyboard data: {e}")),
            }
            this.sync_profile_name(cx);
        });
    }

    /// Change the lighting of a drivers.py keyboard (written right away).
    pub fn hw_light(&mut self, settings: Value, cx: &mut Context<Self>) {
        if let Some(l) = self.hw.as_mut().and_then(|h| h.lighting.as_mut()) {
            // optimistic: the UI follows at once, the reply corrects it
            if let Some(m) = settings["mode"].as_i64() {
                l.state.mode = m;
            }
            if let Some(b) = settings["brightness"].as_i64() {
                l.state.brightness = b;
            }
            if let Some(b) = settings["speed"].as_i64() {
                l.state.speed = b;
            }
            if let Some(b) = settings["sleep"].as_i64() {
                l.state.sleep = b;
            }
            if let Some(b) = settings["random"].as_bool() {
                l.state.random = b;
            }
            if let Some(c) = settings["color"].as_str() {
                l.state.color = c.to_string();
            }
        }
        cx.notify();
        let args = json!({"path": self.path(), "settings": settings});
        self.call_ok("hw_light", args, cx, |this, v, cx| {
            // Solaar ignores zone effects while LED control is off, so the driver turned it on
            if let Some(h) = this.hw.as_mut().filter(|h| h.driver == "logitech") {
                for s in h.settings.iter_mut().filter(|s| s.name == "led_control" || s.name == "rgb_control") {
                    s.value = json!(true);
                }
            }
            if let Ok(st) = serde_json::from_value::<HwLightState>(v) {
                if let Some(l) = this.hw.as_mut().and_then(|h| h.lighting.as_mut()) {
                    l.state = st;
                }
            }
            cx.notify();
        });
    }

    /// Change one generic device setting (`key` for per-key settings); the UI updates at once.
    pub fn hw_setting(&mut self, name: &str, key: Option<i64>, value: Value, cx: &mut Context<Self>) {
        if let Some(s) = self.hw.as_mut().and_then(|h| h.settings.iter_mut().find(|s| s.name == name)) {
            match key {
                None => s.value = value.clone(),
                Some(k) => {
                    if let Some(item) = s.keys.iter_mut().find(|i| i.key == k) {
                        item.value = value.clone();
                    }
                }
            }
        }
        self.setting_picker = None;
        cx.notify();
        let args = json!({"path": self.path(), "name": name, "key": key, "value": value});
        self.call_ok("hw_setting", args, cx, |_, _, cx| cx.notify());
    }

    pub fn hw_write_paint(&mut self, cx: &mut Context<Self>) {
        let colors: serde_json::Map<String, Value> =
            self.hw_paint.iter().map(|(k, v)| (k.to_string(), json!(format!("{v:06x}")))).collect();
        let custom = self.hw.as_ref().and_then(|h| h.lighting.as_ref()).and_then(|l| l.custom_mode);
        self.busy = Some(Busy { label: "Writing key colors".into(), done: 0, total: 0 });
        cx.notify();
        let args = json!({"path": self.path(), "colors": colors});
        self.call("hw_paint", args, cx, move |this, r, cx| {
            this.busy = None;
            match r {
                Ok(_) => {
                    if let (Some(m), Some(l)) = (custom, this.hw.as_mut().and_then(|h| h.lighting.as_mut())) {
                        l.state.mode = m;
                    }
                    this.toast("Key colors written.", cx)
                }
                Err(e) => this.toast(e.to_string(), cx),
            }
        });
    }

    pub fn model(&self) -> Option<i64> {
        self.dev.as_ref().and_then(|d| d.model_id)
    }

    pub fn matrix(&self) -> Value {
        self.dev.as_ref().and_then(|d| d.matrix.clone()).map(|m| json!(m)).unwrap_or(Value::Null)
    }

    pub fn path(&self) -> String {
        self.dev.as_ref().map(|d| d.path.clone()).unwrap_or_default()
    }

    // -----------------------------------------------------------------------------------------------
    // keys

    pub fn reload_profiles(&mut self, cx: &mut Context<Self>) {
        let Some(model) = self.model() else { return };
        self.call_ok("profiles", json!({"model": model, "matrix": self.matrix()}), cx, |this, v, cx| {
            this.profiles = serde_json::from_value(v).unwrap_or_default();
            this.sync_profile_name(cx);
        });
    }

    pub fn profile(&self) -> Option<&ProfileData> {
        self.profiles.iter().find(|p| p.slot == self.slot)
    }

    fn store_profile(&mut self, v: Value, cx: &mut Context<Self>) {
        if let Ok(p) = serde_json::from_value::<ProfileData>(v) {
            if let Some(slot) = self.profiles.iter_mut().find(|x| x.slot == p.slot) {
                *slot = p;
            } else {
                self.profiles.push(p);
            }
        }
        self.sync_profile_name(cx);
    }

    fn sync_profile_name(&mut self, cx: &mut Context<Self>) {
        let name = self.profile().map(|p| p.name.clone()).unwrap_or_default();
        self.profile_name.update(cx, |i, cx| i.set_text(name, cx));
    }

    pub fn select_slot(&mut self, slot: &str, cx: &mut Context<Self>) {
        self.slot = slot.to_string();
        if slot == "standard" {
            self.fn_layer = false;
        }
        self.sync_profile_name(cx);
        cx.notify();
    }

    pub fn bind(&mut self, binding: Option<String>, cx: &mut Context<Self>) {
        if self.hw.is_some() {
            let Some(key) = self.selected_key.clone() else { return };
            let args = json!({"path": self.path(), "slot": self.slot, "key": key, "binding": binding});
            self.busy = Some(Busy { label: "Writing the key".into(), done: 0, total: 0 });
            cx.notify();
            self.call("hw_bind", args, cx, |this, r, cx| {
                this.busy = None;
                match r {
                    Ok(v) => this.store_profile(v, cx),
                    Err(e) => this.toast(e.to_string(), cx),
                }
            });
            return;
        }
        let (Some(model), Some(key)) = (self.model(), self.selected_key.clone()) else { return };
        let args = json!({
            "model": model, "slot": self.slot, "key": key, "fn": self.fn_layer, "binding": binding,
            "repeat": self.macro_repeat, "count": 1, "matrix": self.matrix(),
        });
        self.call_ok("bind", args, cx, |this, v, cx| this.store_profile(v, cx));
    }

    pub fn bind_combo(&mut self, cx: &mut Context<Self>) {
        let text = self.combo.read(cx).text();
        if text.trim().is_empty() {
            return;
        }
        if self.selected_key.is_none() {
            self.toast("Pick a key on the keyboard first.", cx);
            return;
        }
        let text = text.trim().to_string();
        self.bind(Some(if self.hw.is_some() { format!("combo-text:{text}") } else { text }), cx);
    }

    pub fn rename_profile(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(model) = self.model() else { return };
        let args = json!({"model": model, "slot": self.slot, "name": name, "matrix": self.matrix()});
        self.call_ok("profile_rename", args, cx, |this, v, cx| {
            this.store_profile(v, cx);
            this.toast("Profile renamed.", cx);
        });
    }

    pub fn load_preset(&mut self, title: String, cx: &mut Context<Self>) {
        let Some(model) = self.model() else { return };
        let args = json!({"model": model, "slot": self.slot, "title": title, "matrix": self.matrix()});
        self.call_ok("load_preset", args, cx, |this, v, cx| {
            this.store_profile(v, cx);
            this.toast("Preset loaded. Apply it to write it to the keyboard.", cx);
        });
    }

    pub fn request_apply(&mut self, cx: &mut Context<Self>) {
        let first = self
            .profile()
            .map(|p| matches!(p.status.as_deref(), Some("unknown") | Some("not_written") | None))
            .unwrap_or(true);
        if first {
            self.confirm = Some(Confirm::ApplyProfile(self.slot.clone()));
            cx.notify();
        } else {
            self.apply_profile(self.slot.clone(), cx);
        }
    }

    pub fn apply_profile(&mut self, slot: String, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(Busy { label: format!("Writing {} to the keyboard", slot_label(&slot)), done: 0, total: 0 });
        let args = json!({"path": self.path(), "slot": slot});
        self.call("apply", args, cx, move |this, r, cx| {
            this.busy = None;
            match r {
                Ok(v) => {
                    let unexpected = v["unexpected"].as_u64().unwrap_or(0);
                    let mut msg = format!(
                        "{} written ({} packets, {:.1} s). The keyboard is on it now.",
                        slot_label(&slot),
                        v["packets"],
                        v["seconds"].as_f64().unwrap_or(0.0)
                    );
                    if unexpected > 0 {
                        msg.push_str(&format!(" {unexpected} replies were unusual; see the log."));
                    }
                    this.toast(msg, cx);
                    this.live.running = false;
                }
                Err(e) => this.toast(format!("Writing failed: {e}"), cx),
            }
            this.reload_profiles(cx);
        });
        cx.notify();
    }

    pub fn reset_profile(&mut self, slot: String, cx: &mut Context<Self>) {
        let Some(model) = self.model() else { return };
        self.call_ok("profile_reset", json!({"model": model, "slot": slot, "matrix": self.matrix()}), cx, |this, v, cx| {
            this.store_profile(v, cx);
            this.toast("Every key is back to its default. Apply to write it.", cx);
        });
    }

    pub fn switch_mode(&mut self, slot: String, cx: &mut Context<Self>) {
        let args = json!({"path": self.path(), "slot": slot});
        self.call_ok("mode", args, cx, move |this, _, cx| {
            this.live.running = false;
            this.toast(format!("The keyboard is on {} now.", slot_label(&slot)), cx);
        });
    }

    pub fn reload_actions(&mut self, cx: &mut Context<Self>) {
        let Some(model) = self.model() else { return };
        self.call_ok("actions", json!({"model": model}), cx, |this, v, _| {
            this.actions = serde_json::from_value(v).unwrap_or_default();
        });
    }

    pub fn set_layout(&mut self, layout: String, cx: &mut Context<Self>) {
        let Some(model) = self.model() else { return };
        self.call_ok("set_layout", json!({"model": model, "layout": layout}), cx, |this, v, cx| {
            if let Ok(kb) = serde_json::from_value::<KeyboardModel>(v) {
                this.kb = Some(kb);
            }
            this.selected_key = None;
            this.reload_profiles(cx);
        });
    }

    // -----------------------------------------------------------------------------------------------
    // lighting

    pub fn reload_effects(&mut self, cx: &mut Context<Self>) {
        let Some(model) = self.model() else { return };
        self.call_ok("effects", json!({"model": model}), cx, |this, v, _| {
            this.effects = serde_json::from_value(v).unwrap_or_default();
        });
    }

    pub fn reload_lighting(&mut self, cx: &mut Context<Self>) {
        let Some(model) = self.model() else { return };
        self.call_ok("lighting", json!({"model": model, "matrix": self.matrix()}), cx, |this, v, _| {
            this.lighting = serde_json::from_value(v).unwrap_or_default();
        });
    }

    pub fn preview_effect(&mut self, guid: String, cx: &mut Context<Self>) {
        self.selected_effect = Some(guid.clone());
        self.call_ok("preview", json!({"guid": guid, "ticks": 160}), cx, |this, v, _| {
            this.preview = Some(Preview::from_json(&v));
        });
    }

    pub fn set_custom(&mut self, guids: Vec<String>, cx: &mut Context<Self>) {
        let Some(model) = self.model() else { return };
        self.call_ok("lighting_set", json!({"model": model, "guids": guids, "matrix": self.matrix()}), cx, |this, v, _| {
            this.lighting = serde_json::from_value(v).unwrap_or_default();
        });
    }

    pub fn add_to_custom(&mut self, guid: String, cx: &mut Context<Self>) {
        let mut guids: Vec<String> = self.lighting.custom.iter().map(|c| c.guid.clone()).collect();
        let slots = self.lighting.slots.max(1);
        if guids.len() >= slots {
            self.toast(format!("The keyboard holds {slots} custom effects; remove one first."), cx);
            return;
        }
        guids.push(guid);
        self.set_custom(guids, cx);
    }

    pub fn request_write_custom(&mut self, cx: &mut Context<Self>) {
        if self.lighting.custom.is_empty() {
            self.toast("Add at least one effect to the list first.", cx);
            return;
        }
        if self.lighting.status.as_deref() == Some("unknown") || self.lighting.status.is_none() {
            self.confirm = Some(Confirm::WriteCustom);
            cx.notify();
        } else {
            self.write_custom(cx);
        }
    }

    pub fn write_custom(&mut self, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(Busy { label: "Writing the custom effects".into(), done: 0, total: 0 });
        self.call("lighting_apply", json!({"path": self.path()}), cx, |this, r, cx| {
            this.busy = None;
            match r {
                Ok(v) => this.toast(
                    format!("{} effects written. Cycle through them with Fn + ] on the keyboard (Fn + − on some models).", v["count"]),
                    cx,
                ),
                Err(e) => this.toast(format!("Writing failed: {e}"), cx),
            }
            this.live.running = false;
            this.reload_lighting(cx);
        });
        cx.notify();
    }

    pub fn delete_effect(&mut self, guid: String, cx: &mut Context<Self>) {
        let model = self.model();
        self.call_ok("effect_delete", json!({"guid": guid, "model": model}), cx, |this, _, cx| {
            this.reload_effects(cx);
            this.reload_lighting(cx);
            this.preview = None;
            this.selected_effect = None;
        });
    }

    pub fn new_effect(&mut self, cx: &mut Context<Self>) {
        self.editor = Some(EffectEditor::default());
        self.effect_name.update(cx, |i, cx| i.set_text("My effect", cx));
        self.mark_editor_dirty();
        cx.notify();
    }

    pub fn edit_effect(&mut self, e: &EffectItem, cx: &mut Context<Self>) {
        let p = e.params.clone().unwrap_or(Value::Null);
        let mut ed = EffectEditor { guid: Some(e.guid.clone()), ..Default::default() };
        ed.kind = e.kind.clone().unwrap_or_else(|| "solid".into());
        let num = |k: &str, d: f32| p[k].as_f64().map(|x| x as f32).unwrap_or(d);
        ed.speed = num("speed", ed.speed);
        ed.hold = num("hold", ed.hold);
        ed.length = num("length", ed.length);
        ed.width = num("width", ed.width);
        if let Some(d) = p["direction"].as_str() {
            ed.direction = d.into();
        }
        if let Some(c) = p["color"].as_str().and_then(parse_hex) {
            self.set_color(c, cx);
        }
        if let Some(map) = p["colors"].as_object() {
            ed.painted = map
                .iter()
                .filter_map(|(k, v)| Some((k.parse().ok()?, v.as_str().and_then(parse_hex)?)))
                .collect();
        }
        ed.background = p["background"].as_str().and_then(parse_hex);
        self.effect_name.update(cx, |i, cx| i.set_text(e.name.clone(), cx));
        self.editor = Some(ed);
        self.mark_editor_dirty();
        cx.notify();
    }

    pub fn mark_editor_dirty(&mut self) {
        if let Some(ed) = self.editor.as_mut() {
            ed.dirty_preview = Some(Instant::now());
        }
    }

    pub fn editor_params(&self) -> Option<(String, Value)> {
        let ed = self.editor.as_ref()?;
        let color = hex(self.color);
        let params = match ed.kind.as_str() {
            "solid" => json!({"color": color}),
            "keys" => json!({
                "colors": ed.painted.iter().map(|(l, c)| (l.to_string(), json!(hex(*c)))).collect::<serde_json::Map<_, _>>(),
                "background": ed.background.map(hex),
            }),
            "breathing" => json!({"color": color, "speed": ed.speed.round(), "hold": ed.hold.round()}),
            "cycle" => json!({"color": color, "speed": ed.speed.round()}),
            "wave" => json!({"speed": ed.speed.round(), "direction": ed.direction, "length": (ed.length * 4.0).round() / 4.0}),
            "sweep" => json!({"color": color, "speed": ed.speed.round(), "width": ed.width.round(), "direction": ed.direction}),
            _ => json!({}),
        };
        Some((ed.kind.clone(), params))
    }

    fn preview_editor(&mut self, cx: &mut Context<Self>) {
        let (Some(model), Some((kind, params))) = (self.model(), self.editor_params()) else { return };
        if kind == "keys" {
            // painting is shown directly; no need to ask the backend
            let ed = self.editor.as_ref().unwrap();
            let mut frame: HashMap<i64, u32> = HashMap::new();
            if let (Some(bg), Some(kb)) = (ed.background, &self.kb) {
                for k in &kb.keys {
                    frame.insert(k.led, bg);
                }
            }
            frame.extend(ed.painted.iter().map(|(k, v)| (*k, *v)));
            self.preview = Some(Preview { frames: vec![frame], index: 0 });
            cx.notify();
            return;
        }
        self.call_ok("preview", json!({"model": model, "kind": kind, "params": params, "ticks": 200}), cx, |this, v, _| {
            this.preview = Some(Preview::from_json(&v));
        });
    }

    pub fn save_effect(&mut self, cx: &mut Context<Self>) {
        let (Some(model), Some((kind, params))) = (self.model(), self.editor_params()) else { return };
        let name = self.effect_name.read(cx).text();
        let guid = self.editor.as_ref().and_then(|e| e.guid.clone());
        let args = json!({"model": model, "kind": kind, "params": params, "name": if name.trim().is_empty() { "My effect".to_string() } else { name }, "guid": guid});
        self.call_ok("effect_save", args, cx, |this, v, cx| {
            this.editor = None;
            let guid = v["guid"].as_str().unwrap_or_default().to_string();
            this.toast(format!("Saved “{}”. Add it to the keyboard's list to use it.", v["name"].as_str().unwrap_or("")), cx);
            this.reload_effects(cx);
            this.reload_lighting(cx);
            this.preview_effect(guid, cx);
        });
    }

    pub fn set_color(&mut self, c: u32, cx: &mut Context<Self>) {
        self.hsv = crate::theme::rgb_to_hsv(c);
        self.apply_color(c, cx);
    }

    pub fn set_hsv(&mut self, hsv: (f32, f32, f32), cx: &mut Context<Self>) {
        self.hsv = hsv;
        self.apply_color(crate::theme::hsv_to_rgb(hsv.0, hsv.1, hsv.2), cx);
    }

    fn apply_color(&mut self, c: u32, cx: &mut Context<Self>) {
        self.color = c;
        let text = format!("#{c:06x}");
        self.hex_input.update(cx, |i, cx| {
            if i.text() != text {
                i.set_text(text, cx)
            }
        });
        self.mark_editor_dirty();
        cx.notify();
    }

    /// A key was clicked in the lighting views: paint it, or pick it.
    pub fn paint_key(&mut self, led: i64, cx: &mut Context<Self>) {
        let color = self.color;
        if let Some(hw) = self.hw.as_ref().filter(|h| h.paint) {
            let painting = hw.lighting.as_ref().map(|l| l.custom_mode == Some(l.state.mode)).unwrap_or(false);
            if !painting {
                return;
            }
            if self.hw_paint.get(&led) == Some(&color) {
                self.hw_paint.remove(&led);
            } else {
                self.hw_paint.insert(led, color);
            }
            cx.notify();
            return;
        }
        match self.tab {
            Tab::Lighting => {
                if let Some(ed) = self.editor.as_mut() {
                    if ed.kind == "keys" {
                        if ed.painted.get(&led) == Some(&color) {
                            ed.painted.remove(&led);
                        } else {
                            ed.painted.insert(led, color);
                        }
                        self.preview_editor(cx);
                    }
                }
            }
            Tab::Live => {
                if self.live.source == LiveSource::Paint {
                    if self.live.colors.get(&led) == Some(&color) {
                        self.live.colors.remove(&led);
                    } else {
                        self.live.colors.insert(led, color);
                    }
                    self.push_live(cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    // -----------------------------------------------------------------------------------------------
    // live mode

    fn live_settings(&self) -> Value {
        let l = &self.live;
        json!({
            "effect": if l.source == LiveSource::Effect { l.effect.clone() } else { None },
            "colors": if l.source == LiveSource::Paint {
                Some(l.colors.iter().map(|(k, v)| (k.to_string(), json!(format!("{v:06x}")))).collect::<serde_json::Map<_, _>>())
            } else { None },
            "speed": l.speed,
            "brightness": l.brightness.round(),
            "typing": l.typing,
            "typing_color": hex(l.typing_color),
            "typing_ms": 600,
            "exit": l.exit,
        })
    }

    pub fn start_live(&mut self, cx: &mut Context<Self>) {
        let Some(model) = self.model() else { return };
        let args = json!({"path": self.path(), "model": model, "settings": self.live_settings()});
        self.call("live_start", args, cx, |this, r, cx| match r {
            Ok(_) => {
                this.live.running = true;
                this.toast("Live mode is on. Closing Keyloom switches the keyboard back.", cx);
            }
            Err(e) => this.toast(format!("Couldn't start live mode: {e}"), cx),
        });
    }

    /// Send changed settings to a running live session.
    pub fn push_live(&mut self, cx: &mut Context<Self>) {
        if !self.live.running {
            return;
        }
        let Some(model) = self.model() else { return };
        let args = json!({"model": model, "settings": self.live_settings()});
        self.call("live_update", args, cx, |this, r, cx| {
            if let Err(e) = r {
                this.toast(e.to_string(), cx);
            }
        });
    }

    pub fn stop_live(&mut self, cx: &mut Context<Self>) {
        self.call("live_stop", json!({}), cx, |this, _, cx| {
            this.live.running = false;
            this.toast(format!("Live mode off; the keyboard is back on {}.", slot_label(&this.live.exit)), cx);
        });
    }

    pub fn select_live_effect(&mut self, guid: String, cx: &mut Context<Self>) {
        self.live.effect = Some(guid.clone());
        self.preview_effect(guid, cx);
        self.push_live(cx);
    }

    // -----------------------------------------------------------------------------------------------
    // macros

    pub fn reload_macros(&mut self, cx: &mut Context<Self>) {
        self.call_ok("macros", json!({}), cx, |this, v, _| {
            this.macros = serde_json::from_value(v).unwrap_or_default();
        });
    }

    pub fn edit_macro(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        let (n, t) = match &name {
            Some(n) => (
                n.clone(),
                self.macros.iter().find(|m| &m.name == n).map(|m| m.text.clone()).unwrap_or_default(),
            ),
            None => (String::new(), String::new()),
        };
        self.editing_macro = Some(name.unwrap_or_default());
        self.macro_name.update(cx, |i, cx| i.set_text(n, cx));
        self.macro_text.update(cx, |i, cx| i.set_text(t, cx));
        cx.notify();
    }

    pub fn save_macro(&mut self, cx: &mut Context<Self>) {
        let name = self.macro_name.read(cx).text();
        let text = self.macro_text.read(cx).text();
        let old = self.editing_macro.clone().filter(|o| !o.is_empty());
        self.call_ok("macro_set", json!({"name": name.trim(), "text": text, "old_name": old}), cx, |this, v, cx| {
            this.macros = serde_json::from_value(v).unwrap_or_default();
            this.editing_macro = Some(this.macro_name.read(cx).text().trim().to_string());
            this.toast("Macro saved. Re-apply the profiles that use it.", cx);
            this.reload_actions(cx);
            this.reload_profiles(cx);
        });
    }

    pub fn delete_macro(&mut self, name: String, cx: &mut Context<Self>) {
        self.call_ok("macro_delete", json!({"name": name}), cx, |this, v, cx| {
            this.macros = serde_json::from_value(v).unwrap_or_default();
            this.editing_macro = None;
            this.reload_actions(cx);
        });
    }

    // -----------------------------------------------------------------------------------------------
    // backups

    pub fn export_backup(&mut self, cx: &mut Context<Self>) {
        let dir = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_default();
        let rx = cx.prompt_for_new_path(&dir, Some("keyloom-backup.json"));
        let fallback = dir.join("keyloom-backup.json");
        cx.spawn(async move |this, cx| {
            let path = match rx.await {
                Ok(Ok(Some(p))) => Some(p),
                Ok(Ok(None)) => None,
                _ => Some(fallback),
            };
            if let Some(path) = path {
                this.update(cx, |this, cx| {
                    this.call_ok("export", json!({"file": path}), cx, |this, v, cx| {
                        this.toast(format!("Backup saved to {}", v["file"].as_str().unwrap_or("")), cx)
                    });
                })
                .ok();
            }
        })
        .detach();
    }

    pub fn import_files(&mut self, cx: &mut Context<Self>) {
        let Some(model) = self.model() else { return };
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: true,
            multiple: true,
            prompt: Some("Import".into()),
        });
        cx.spawn(async move |this, cx| {
            let paths = match rx.await {
                Ok(Ok(Some(p))) => p,
                Ok(Err(e)) => {
                    this.update(cx, |this, cx| this.toast(format!("Couldn't open a file picker: {e}"), cx)).ok();
                    return;
                }
                _ => return,
            };
            this.update(cx, |this, cx| {
                this.call_ok("import", json!({"model": model, "paths": paths}), cx, |this, v, cx| {
                    let n = v["imported"].as_array().map(|a| a.len()).unwrap_or(0);
                    this.toast(format!("Imported {n} items. Apply profiles to write them."), cx);
                    this.reload_profiles(cx);
                    this.reload_macros(cx);
                    this.reload_effects(cx);
                });
            })
            .ok();
        })
        .detach();
    }

    pub fn pick_installer(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Use installer".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(p))) = rx.await {
                if let Some(p) = p.into_iter().next() {
                    this.update(cx, |this, cx| this.run_setup(SetupKind::Official, Some(p), cx)).ok();
                }
            }
        })
        .detach();
    }
}

pub fn hex(c: u32) -> String {
    format!("0x{c:06x}")
}

pub fn parse_hex(s: &str) -> Option<u32> {
    let t = s.trim().trim_start_matches('#').trim_start_matches("0x").trim_start_matches("0X");
    u32::from_str_radix(t, 16).ok().map(|c| c & 0xffffff)
}

/// The blocking part of setup, run on a background thread.
pub fn do_setup(
    paths: &Paths,
    python: &str,
    kind: SetupKind,
    local_zip: Option<std::path::PathBuf>,
    progress: &SharedProgress,
) -> anyhow::Result<String> {
    let mut notes = vec![];
    if kind == SetupKind::Backend || !paths.opengk6x_installed() {
        let v = setup::install_opengk6x(paths, progress)?;
        notes.push(format!("OpenGK6X {v} installed"));
    }
    match kind {
        SetupKind::Backend => {}
        SetupKind::Light => {
            let n = setup::install_pixeltris_data(paths, progress)?;
            notes.push(format!("layouts for {n} keyboard models installed"));
        }
        SetupKind::Official => {
            if !paths.sevenzip_installed() {
                setup::install_7zip(paths, progress)?;
            }
            let downloaded = local_zip.is_none();
            let zip = match local_zip {
                Some(p) => p,
                None => setup::download_vendor_installer(paths, progress)?,
            };
            {
                let mut g = progress.lock().unwrap();
                g.step = "Extracting keyboard data from the installer".into();
                g.total = None;
            }
            let bridge = Bridge::start(paths, python)?;
            let r = bridge.call_timeout(
                "setup_data",
                json!({"installer": zip, "sevenzip_dir": paths.sevenzip_bin(), "dest": paths.vendor()}),
                Duration::from_secs(600),
            )?;
            bridge.shutdown();
            if downloaded {
                // only the extracted data is needed from now on
                let _ = std::fs::remove_file(&zip);
            }
            notes.push(format!("data for {} keyboard models installed", r["models"]));
        }
    }
    let mut msg = notes.join(", ");
    if let Some(first) = msg.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    Ok(if msg.is_empty() { "Done.".into() } else { format!("{msg}.") })
}
