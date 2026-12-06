#!/usr/bin/env python3
"""Keyloom backend: a JSON-lines server on stdin/stdout that drives GK6X keyboards through OpenGK6X.

Keyloom (the Rust/GPUI app) downloads OpenGK6X into its tools folder and starts this script with

    python3 -I gk6x_bridge.py            env: GK6X_OPENGK6X_DIR = the OpenGK6X checkout
                                              GK6X_VENDOR_DIR   = where the keyboard model data lives

Requests, one JSON object per line:   {"id": 7, "cmd": "devices", "args": {...}}
Replies, one per request:             {"id": 7, "ok": true, "result": ...} or {"id": 7, "ok": false, "error": "..."}
Events (no id):                       {"event": "progress", "req": 7, "done": 12, "total": 40}
                                      {"event": "live", "running": false, "error": "..."}

Closing stdin ends the server; live mode is stopped first so the keyboard goes back to a stored profile.
"""
import json
import os
import sys
import threading
import time
import traceback
from pathlib import Path

HERE = Path(__file__).resolve().parent
OPENGK6X_DIR = Path(os.environ.get("GK6X_OPENGK6X_DIR", HERE.parent / "OpenGK6X"))
VENDOR_DIR = os.environ.get("GK6X_VENDOR_DIR")
if VENDOR_DIR:
    os.environ["OPENGK6X_VENDOR_DIR"] = VENDOR_DIR            # read by opengk6x.vendordata at import

sys.path.insert(0, str(OPENGK6X_DIR))
sys.path.insert(0, str(HERE / "shim"))                        # our pure-Python `hid` (hidraw) comes first

# Only protocol lines go to the real stdout; anything a library prints goes to stderr.
_OUT = sys.stdout
sys.stdout = sys.stderr
_OUT_LOCK = threading.Lock()


def emit(obj: dict):
    line = json.dumps(obj, ensure_ascii=False, separators=(",", ":"))
    with _OUT_LOCK:
        _OUT.write(line + "\n")
        _OUT.flush()


# OpenGK6X is only needed for GK6X keyboards: without it, the other drivers (drivers.py) still work.
try:
    from opengk6x import bindings as b                             # noqa: E402
    from opengk6x import device                                    # noqa: E402
    from opengk6x import effects as fx                             # noqa: E402
    from opengk6x import live as lv                                # noqa: E402
    from opengk6x import protocol as p                             # noqa: E402
    from opengk6x import session, transfer                         # noqa: E402
    from opengk6x import vendordata                                # noqa: E402
    from opengk6x.layouts import (KNOB_ACTIONS, LAYOUTS, default_layout, display_keys,  # noqa: E402
                                  knobs, screen_area)
    from opengk6x.macros import REPEAT_MODES, Macro, parse_text, to_text  # noqa: E402
    from opengk6x.profile import js_parse_int                      # noqa: E402
    from opengk6x.store import SLOT_MODES, STANDARD, Profile, Store, presets  # noqa: E402
    GK6X_MISSING = None
except ImportError as _e:
    GK6X_MISSING = _e
import drivers                                                  # noqa: E402  (Redragon, RK, QMK/VIA, Razer, Logitech)


class Fail(Exception):
    """An error meant for the user (shown as is)."""


# The official app waits between stored-data chunks: 1 ms on firmware ids 83xxxxxx/84xxxxxx, 10 ms on
# everything else (profile.js getTimeoutFromDevice). Writing lighting data faster leaves the keyboard with a
# half-written effect list, so Fn+-/= stop cycling. Live RGB frames (1A, 16, 17...) keep full speed.
_SLOW_OPS = {0x21, 0x22, 0x24, 0x25, 0x26, 0x27, 0x31}
_FWID_CACHE: dict[str, int] = {}


def _chunk_delay(kb) -> float:
    path = kb.found.path.decode()
    fw = _FWID_CACHE.get(path)
    if fw is None:
        try:
            fw = p.parse_firmware(kb.request(p.info_request(p.INFO_FIRMWARE))).id
        except Exception:
            fw = 0
        _FWID_CACHE[path] = fw
    return 0.001 if f"{fw:08x}"[:2] in ("83", "84") else 0.010


def _timed_write(self, packets, progress=None):
    replies = []
    delay = None
    for i, pkt in enumerate(packets):
        replies.append(self.request(pkt, match_sub=False, check_crc=False))
        if pkt and pkt[0] in _SLOW_OPS:
            if delay is None:
                delay = _chunk_delay(self)
            time.sleep(delay)
        else:
            time.sleep(0.001)
        if progress:
            progress(i + 1, len(packets))
    return replies


if GK6X_MISSING is None:
    device.Keyboard.write = _timed_write
    DeviceError = device.DeviceError
else:
    class DeviceError(Exception):
        pass

# commands that work without OpenGK6X (every keyboard that isn't a GK6X)
NO_GK6X_COMMANDS = {"devices", "env", "hw_open", "hw_bind", "hw_light", "hw_paint", "hw_setting"}


def vendor() -> "vendordata.VendorData":
    try:
        return vendordata.VendorData()
    except vendordata.VendorDataMissing as e:
        raise Fail("Keyboard data isn't installed yet. Open Settings → Keyboard data and download it.") from e


def vendor_or_none():
    if GK6X_MISSING is not None:
        return None
    try:
        return vendordata.VendorData()
    except vendordata.VendorDataMissing:
        return None


STORE = Store() if GK6X_MISSING is None else None


# --- devices -------------------------------------------------------------------------------------

def _found(path: str) -> "device.Found":
    for f in device.find():
        if f.path.decode() == path:
            return f
    raise Fail("The keyboard isn't connected any more (unplugged?). Go back and pick it again.")


class Open:
    """Open a keyboard by hidraw path (stops live mode on it first: two users of one device mix up replies)."""

    def __init__(self, path: str):
        LIVE.stop_if(path)
        self.kb = device.Keyboard(_found(path))

    def __enter__(self):
        return self.kb

    def __exit__(self, *exc):
        self.kb.close()


_INFO_CACHE: dict[str, dict] = {}


def model_name(v, model_id: int) -> str | None:
    if v is None:
        return None
    try:
        models = vendordata._read_json(v.root / "device/modellist.json")
    except (OSError, ValueError):
        return None
    for m in models:
        if int(m.get("ModelID", -1)) == model_id:
            return (m.get("Name") or "").strip() or None
    return None


def cmd_devices(a):
    v = vendor_or_none()
    out = []
    for f in device.find() if GK6X_MISSING is None else []:
        path = f.path.decode()
        d = {"path": path, "link": f.link, "wired": f.pid == p.PID_WIRED, "product": f.product.strip()}
        try:
            if LIVE.running_on(path) and path in _INFO_CACHE:
                info = _INFO_CACHE[path]
            else:
                with device.Keyboard(f) as kb:
                    info = kb.info()
                _INFO_CACHE[path] = info
            model = info["model_id"]
            d.update(ok=True, model_id=model, firmware_id=f"0x{info['firmware_id']:08x}",
                     firmware_version=str(info["firmware_version"]), matrix=list(info["matrix"]),
                     model_name=model_name(v, model),
                     supported=bool(v and (v.root / "device" / str(model)).is_dir()))
        except device.DeviceError as e:
            msg = str(e)
            if f.pid == p.PID_DONGLE:
                msg = "The 2.4 GHz receiver doesn't answer configuration requests; connect the keyboard's USB cable."
            elif "Permission denied" in msg or "open failed" in msg:
                msg = ("No permission to open the keyboard's configuration interface. Install the udev rule "
                       "(Settings → Device access) and replug the keyboard.")
            d.update(ok=False, error=msg)
        except OSError as e:
            d.update(ok=False, error=f"Can't talk to the keyboard: {e}")
        d["driver"] = "gk6x"
        out.append(d)
    return out + drivers.find_all()


# --- other vendors (drivers.py): one generic set of commands ---------------------------------------------

def cmd_hw_open(a):
    return drivers.driver_for(a["path"]).open(a["path"])


def cmd_hw_bind(a):
    return drivers.driver_for(a["path"]).bind(a["path"], str(a.get("slot", "0")), a["key"], a.get("binding"))


def cmd_hw_light(a):
    return drivers.driver_for(a["path"]).light(a["path"], a.get("settings") or {})


def cmd_hw_setting(a):
    """Change one device setting (Logitech via Solaar): {path, name, key (or null), value}."""
    drv = drivers.driver_for(a["path"])
    if not hasattr(drv, "setting"):
        raise Fail("This keyboard has no device settings.")
    return drv.setting(a["path"], a["name"], a.get("key"), a.get("value"))


def cmd_hw_paint(a):
    drivers.driver_for(a["path"]).paint(a["path"], a.get("colors") or {})
    return {"ok": True}


def _model_of(a) -> int:
    if "model" in a and a["model"] is not None:
        return int(a["model"])
    with Open(a["path"]) as kb:
        return kb.model_id()


def _key_json(k: dict) -> dict:
    pos = k["Position"]
    return {"name": k["KeyName"], "show": k.get("Show") or k["KeyName"], "logic": k["LogicCode"],
            "led": k["LocationCode"], "x": pos["Left"], "y": pos["Top"], "w": pos["Width"], "h": pos["Height"],
            "shape": k.get("Shape"), "knob": k.get("Knob"), "knob_role": k.get("KnobRole")}


def cmd_keyboard(a):
    """Everything the editor needs about one model: keys (with positions), knobs, screen, features."""
    v = vendor()
    model = int(a["model"])
    layout_name = STORE.layout(model)
    layout = LAYOUTS.get(layout_name, LAYOUTS["full"])
    keymap = v.keymap(model)
    keys = display_keys(keymap, layout_name)
    cfg = v.model_config(model)
    return {
        "model": model,
        "model_name": model_name(v, model),
        "layout": layout_name,
        "layouts": [{"id": k, "label": l.label} for k, l in LAYOUTS.items()],
        "keys": [_key_json(k) for k in keys],
        "knobs": [{"name": kn.name, **kn.parts()} for kn in knobs(keymap, layout_name)],
        "screen": screen_area(keymap, layout_name),
        "fn_layer": bool(cfg.get("IsFnKeySet", True)),
        "profile_lighting": bool(cfg.get("hasModeLe")),
        "live_mode": bool(cfg.get("hasOnlineMode", True)),
        "wireless_standard_only": layout.wireless_standard_only,
        "led_count": fx.LED_COUNT,
        "live_leds": p.LIVE_LEDS,
    }


def cmd_set_layout(a):
    model = int(a["model"])
    if a["layout"] not in LAYOUTS:
        raise Fail(f"unknown layout {a['layout']}")
    STORE.set_layout(model, a["layout"])
    return cmd_keyboard({"model": model})


def cmd_mode(a):
    slot = str(a["slot"])
    mode = p.MODE_STANDARD if slot == STANDARD else SLOT_MODES[slot]
    with Open(a["path"]) as kb:
        kb.set_mode(mode)
    return {"slot": slot}


# --- profiles / keys -------------------------------------------------------------------------------

def _binding_value(binding) -> int | None:
    if binding is None:
        return None
    if isinstance(binding, dict):
        return b.MACRO
    return b.parse(binding)


def _describe(binding, value):
    if isinstance(binding, dict):
        how = {"times": f"{binding.get('count', 1)}×", "while_held": "while held", "toggle": "toggle"}
        return {"cap": "Macro", "label": f"Macro “{binding['macro']}” ({how.get(binding.get('repeat', 'times'))})",
                "binding": f"macro:{binding['macro']}", "macro": binding}
    if value is None:
        return {"cap": "", "label": "Not set", "binding": None}
    return {"cap": b.cap_label(value), "label": b.label(value), "binding": b.name(value)}


def _profile_json(v, model: int, slot: str, matrix) -> dict:
    profiles = STORE.profiles(model)
    prof = profiles[slot]
    base = v.base_profile(model)
    keys = display_keys(v.keymap(model), STORE.layout(model))
    layers = {}
    for layer, changes in (("KeySet", prof.keys if prof else {}), ("FnKeySet", prof.fn_keys if prof else {})):
        defaults = {int(e["Index"]): js_parse_int(e.get("DriverValue"), 16) for e in base.get(layer) or []}
        out = {}
        for k in keys:
            name = k["KeyName"]
            if name in changes:
                binding = changes[name]
                d = _describe(binding, _binding_value(binding))
                d["changed"] = True
            else:
                val = defaults.get(k["LogicCode"])
                d = _describe(None, val & 0xFFFFFFFF if val is not None else None)
                d["changed"] = False
            out[name] = d
        layers[layer] = out
    try:
        status = session.status(STORE, v, model, slot, prof, tuple(matrix)) if matrix else None
    except Exception as e:            # e.g. a macro that was deleted
        status = "error"
        print(f"status of profile {slot}: {e}", file=sys.stderr)
    return {"slot": slot, "exists": prof is not None, "name": (prof.name if prof else "") or
            ("Standard" if slot == STANDARD else f"Profile {slot}"),
            "status": status, "status_text": session.STATUS_TEXT.get(status, "Can't compile this profile"),
            "keys": layers["KeySet"], "fn_keys": layers["FnKeySet"],
            "changed": len(prof.keys) + len(prof.fn_keys) if prof else 0}


def cmd_profiles(a):
    v = vendor()
    model = int(a["model"])
    return [_profile_json(v, model, s, a.get("matrix")) for s in SLOT_MODES]


def cmd_profile(a):
    return _profile_json(vendor(), int(a["model"]), str(a["slot"]), a.get("matrix"))


def _editable(model: int, slot: str) -> dict:
    profiles = STORE.profiles(model)
    if profiles[slot] is None:
        profiles[slot] = Profile(name=f"Profile {slot}")
    return profiles


def cmd_bind(a):
    """Change (or with binding = null, reset) one key in a stored profile. Nothing is written to the keyboard."""
    model, slot, key, fn = int(a["model"]), str(a["slot"]), a["key"], bool(a.get("fn"))
    binding = a.get("binding")
    if binding is not None and isinstance(binding, str) and binding.lower().startswith("macro:"):
        name = binding[6:]
        if name not in STORE.macros():
            raise Fail(f"No macro called “{name}”.")
        binding = {"macro": name, "repeat": a.get("repeat", "times"), "count": int(a.get("count", 1))}
    if slot == STANDARD and (fn or isinstance(binding, dict)):
        raise Fail("The Standard profile takes plain key changes only: the keyboard refuses Fn-layer changes and "
                   "macros there. Use profile 1–3 for those.")
    if binding is not None and not isinstance(binding, dict):
        try:
            binding = b.name(b.parse(binding))
        except ValueError as e:
            raise Fail(str(e)) from e
    profiles = _editable(model, slot)
    layer = profiles[slot].fn_keys if fn else profiles[slot].keys
    if binding is None:
        layer.pop(key, None)
    else:
        layer[key] = binding
    STORE.save_profiles(model, profiles)
    return _profile_json(vendor(), model, slot, a.get("matrix"))


def cmd_profile_reset(a):
    model, slot = int(a["model"]), str(a["slot"])
    profiles = STORE.profiles(model)
    old = profiles[slot]
    profiles[slot] = Profile(name=old.name if old else ("Standard" if slot == STANDARD else f"Profile {slot}"),
                             applied=old.applied if old else None)
    STORE.save_profiles(model, profiles)
    return _profile_json(vendor(), model, slot, a.get("matrix"))


def cmd_profile_rename(a):
    model, slot = int(a["model"]), str(a["slot"])
    profiles = _editable(model, slot)
    profiles[slot].name = str(a["name"])[:40]
    STORE.save_profiles(model, profiles)
    return _profile_json(vendor(), model, slot, a.get("matrix"))


def cmd_presets(a):
    return [{"title": t, "name": pr.name} for t, pr in presets(vendor(), int(a["model"])).items()]


def cmd_load_preset(a):
    model, slot = int(a["model"]), str(a["slot"])
    found = presets(vendor(), model).get(a["title"])
    if found is None:
        raise Fail("That preset isn't available for this keyboard.")
    profiles = _editable(model, slot)
    profiles[slot].keys = dict(found.keys)
    profiles[slot].fn_keys = {} if slot == STANDARD else dict(found.fn_keys)
    STORE.save_profiles(model, profiles)
    return _profile_json(vendor(), model, slot, a.get("matrix"))


def _progress(req):
    last = [0.0]

    def report(done, total):
        now = time.monotonic()
        if done == total or now - last[0] > 0.05:
            last[0] = now
            emit({"event": "progress", "req": req, "done": done, "total": total})
    return report


def cmd_apply(a, req=None):
    """Write a stored profile to the keyboard (it switches to that profile)."""
    v = vendor()
    slot = str(a["slot"])
    with Open(a["path"]) as kb:
        model = kb.model_id()
        profiles = STORE.profiles(model)
        if profiles[slot] is None:
            profiles[slot] = Profile(name=f"Profile {slot}")
        r = session.write_profile(kb, STORE, v, model, slot, profiles, _progress(req))
    return {"packets": r.packets, "seconds": round(r.seconds, 2), "unexpected": r.unexpected, "log": str(r.log)}


def cmd_actions(a):
    """What a key can do, grouped; the model's layout may hide categories its firmware ignores."""
    model = a.get("model")
    unsupported = LAYOUTS.get(STORE.layout(int(model)), LAYOUTS["full"]).unsupported if model else frozenset()
    out = [{"name": x.name, "label": x.label, "category": x.category} for x in b.catalog()
           if x.category not in unsupported]
    return {"actions": out, "knob_actions": [{"name": n, "label": l} for n, l in KNOB_ACTIONS],
            "macros": sorted(STORE.macros())}


def cmd_parse_binding(a):
    try:
        value = b.parse(a["text"])
    except ValueError as e:
        raise Fail(str(e)) from e
    return _describe(None, value)


# --- macros ------------------------------------------------------------------------------------------

def cmd_macros(a):
    return [{"name": m.name, "text": to_text(m.steps), "steps": len(m.steps)} for m in STORE.macros().values()]


def cmd_macro_set(a):
    name = str(a["name"]).strip()
    if not name:
        raise Fail("Give the macro a name.")
    try:
        steps = parse_text(a["text"])
    except ValueError as e:
        raise Fail(str(e)) from e
    macros = STORE.macros()
    if a.get("old_name") and a["old_name"] != name:
        macros.pop(a["old_name"], None)
    macros[name] = Macro(name, steps)
    STORE.save_macros(macros)
    return cmd_macros({})


def cmd_macro_delete(a):
    macros = STORE.macros()
    macros.pop(a["name"], None)
    STORE.save_macros(macros)
    return cmd_macros({})


# --- lighting -----------------------------------------------------------------------------------

def _effect(v, guid: str) -> dict | None:
    mine = STORE.effects()
    if guid in mine:
        return mine[guid]
    text = v.effect(guid) if v else None
    return json.loads(text) if text else None


def cmd_effects(a):
    v = vendor_or_none()
    model = int(a["model"])
    mine = [{"guid": g, "name": e.get("Name") or "Untitled", "source": "mine",
             "kind": (e.get("OpenGK6X") or {}).get("kind"), "params": e.get("OpenGK6X")}
            for g, e in STORE.effects().items()]
    library = []
    if v is not None:
        try:
            library = [{"guid": e["GUID"], "name": e["Name"] or "Untitled", "source": "library"}
                       for e in v.effect_library(model)]
        except (vendordata.VendorDataMissing, OSError, ValueError):
            library = []
    return mine + library


def cmd_preview(a):
    """Frames of an effect as the official app plays them (one per 50 ms tick): [[led, "rrggbb"], ...] each."""
    v = vendor_or_none()
    if a.get("kind"):                                  # an effect being edited, not saved yet
        if v is None:
            raise Fail("Keyboard data isn't installed yet.")
        model = int(a["model"])
        keys = display_keys(v.keymap(model), STORE.layout(model))
        try:
            effect = fx.make(a["kind"], a.get("params") or {}, keys, "preview")
        except (ValueError, KeyError, TypeError) as e:
            raise Fail(f"Can't preview that effect: {e}") from e
    else:
        effect = a.get("effect") or _effect(v, a["guid"])
    if effect is None:
        raise Fail("That effect can't be found.")
    player = fx.Player(effect)
    frames = []
    for _ in range(max(1, min(400, int(a.get("ticks", 120))))):
        frame = player.step()
        frames.append([[led, f"{r:02x}{g:02x}{bb:02x}"] for led, (r, g, bb) in frame.items() if (r or g or bb)])
    return {"tick_ms": fx.TICK_MS, "frames": frames}


def cmd_effect_kinds(a):
    return {"kinds": fx.KINDS, "directions": fx.DIRECTIONS}


def cmd_effect_save(a):
    """Make (or remake, with guid) one of our effects: solid, keys, breathing, cycle, wave, sweep."""
    v = vendor()
    model = int(a["model"])
    keys = display_keys(v.keymap(model), STORE.layout(model))
    try:
        effect = fx.make(a["kind"], a.get("params") or {}, keys, a.get("name") or "My effect", a.get("guid"))
    except (ValueError, KeyError) as e:
        raise Fail(f"Can't make that effect: {e}") from e
    STORE.save_effect(effect)
    return {"guid": effect["GUID"], "name": effect["Name"]}


def cmd_effect_delete(a):
    STORE.delete_effect(a["guid"])
    model = a.get("model")
    if model is not None:
        data = STORE.lighting(int(model))
        if a["guid"] in data["custom"]:
            data["custom"] = [g for g in data["custom"] if g != a["guid"]]
            STORE.save_lighting(int(model), data)
    return True


def cmd_lighting(a):
    v = vendor_or_none()
    model = int(a["model"])
    data = STORE.lighting(model)
    names = {e["guid"]: e["name"] for e in cmd_effects({"model": model})}
    status = None
    if a.get("matrix") and v is not None:
        try:
            status = session.custom_status(STORE, v, model, tuple(a["matrix"]))
        except Exception as e:
            print(f"custom status: {e}", file=sys.stderr)
    return {"custom": [{"guid": g, "name": names.get(g, "Missing effect")} for g in data["custom"]],
            "status": status, "slots": fx.CUSTOM_SLOTS,
            "status_text": {session.UNKNOWN: "Not written by Keyloom yet: the keyboard keeps its own list",
                            session.APPLIED: "On the keyboard",
                            session.CHANGED: "Changed since it was written"}.get(status, "")}


def cmd_lighting_set(a):
    model = int(a["model"])
    guids = [g for g in a.get("guids", []) if g][:fx.CUSTOM_SLOTS]
    data = STORE.lighting(model)
    data["custom"] = guids
    STORE.save_lighting(model, data)
    return cmd_lighting(a)


def cmd_lighting_apply(a, req=None):
    v = vendor()
    with Open(a["path"]) as kb:
        model = kb.model_id()
        guids = STORE.lighting(model)["custom"]
        if not guids:
            raise Fail("Add at least one effect to the list first.")
        r = session.write_custom(kb, STORE, v, model, guids, _progress(req))
    return {"packets": r.packets, "seconds": round(r.seconds, 2), "count": len(guids)}


# --- live mode (the PC drives the LEDs) ---------------------------------------------------------------

class LiveRunner:
    """Online mode in a thread: renders an effect (and typing effects) at ~20 fps until stopped."""

    def __init__(self):
        self.thread = None
        self.stop_flag = threading.Event()
        self.path = None
        self.lock = threading.Lock()
        self.renderer = None
        self.static = None              # {led: (r, g, b)} for "paint" mode
        self.settings = {}
        self.error = None

    def running_on(self, path) -> bool:
        return self.thread is not None and self.thread.is_alive() and self.path == path

    def running(self) -> bool:
        return self.thread is not None and self.thread.is_alive()

    def stop_if(self, path):
        if self.running_on(path):
            self.stop()

    def stop(self):
        if self.thread is None:
            return
        self.stop_flag.set()
        self.thread.join(timeout=5)
        self.thread = None

    def configure(self, v, model: int, s: dict):
        keys = display_keys(v.keymap(model), STORE.layout(model))
        cfg = lv.LiveConfig()
        cfg.speed = float(s.get("speed", 1.0))
        cfg.brightness = int(s.get("brightness", 100))
        cfg.typing = {"kind": s.get("typing", "off"), "color": s.get("typing_color", "0xffffff"),
                      "duration": int(s.get("typing_ms", 600))}
        cfg.exit = str(s.get("exit", "standard"))
        effect = None
        static = None
        if s.get("colors") is not None:                  # paint: fixed per-LED colors
            static = {int(led): fx.rgb_of(col if str(col).startswith("0x") else "0x" + str(col))
                      for led, col in s["colors"].items()}
        elif s.get("effect"):
            effect = s["effect"] if isinstance(s["effect"], dict) else _effect(v, s["effect"])
            if effect is None:
                raise Fail("That effect can't be found.")
        renderer = lv.Renderer(keys, effect, cfg)
        with self.lock:
            self.renderer, self.static, self.settings = renderer, static, dict(s)

    def start(self, path: str, model: int, s: dict):
        v = vendor()
        if not vendor().model_config(model).get("hasOnlineMode", True):
            raise Fail("This keyboard model has no live (PC-driven) lighting mode.")
        self.stop()
        self.configure(v, model, s)
        found = _found(path)
        self.stop_flag = threading.Event()
        self.path = path
        self.error = None
        base = v.base_profile(model)
        ready = threading.Event()

        def run():
            from opengk6x.online import Online
            try:
                with device.Keyboard(found) as kb:
                    live = Online(kb, base)
                    mode_changed = []
                    live.on_mode = lambda m: mode_changed.append(m) if m != p.MODE_ONLINE else None

                    def on_keys(down, _up):
                        with self.lock:
                            for i in down:
                                self.renderer.press(i)
                    live.on_keys = on_keys
                    live.start()
                    ready.set()
                    try:
                        while not self.stop_flag.is_set() and not mode_changed:
                            t = time.monotonic()
                            with self.lock:
                                if self.static is not None:
                                    scale = max(0, min(100, int(self.settings.get("brightness", 100)))) / 100
                                    base_frame = {led: tuple(round(c * scale) for c in rgb)
                                                  for led, rgb in self.static.items()}
                                    frame = self.renderer.frame()
                                    frame = {led: tuple(max(x, y) for x, y in zip(base_frame.get(led, (0, 0, 0)), rgb))
                                             for led, rgb in frame.items()} | \
                                        {led: rgb for led, rgb in base_frame.items() if led not in frame}
                                else:
                                    frame = self.renderer.frame()
                            live.show(frame)
                            self.stop_flag.wait(max(0.0, 0.05 - (time.monotonic() - t)))
                    finally:
                        if mode_changed:
                            live.active = False
                            self.error = "The keyboard switched profile, so live mode ended."
                        else:
                            exit_mode = lv.EXIT_MODES.get(str(self.settings.get("exit", "standard")),
                                                          p.MODE_STANDARD)
                            live.stop(exit_mode)
            except Exception as e:                       # report, then end
                self.error = str(e) or e.__class__.__name__
                traceback.print_exc()
            finally:
                ready.set()
                emit({"event": "live", "running": False, "path": path, "error": self.error})

        self.thread = threading.Thread(target=run, name="live", daemon=True)
        self.thread.start()
        ready.wait(5)
        if not self.thread.is_alive():
            raise Fail(self.error or "Live mode didn't start.")
        emit({"event": "live", "running": True, "path": path})


LIVE = LiveRunner()


def cmd_live_start(a):
    LIVE.start(a["path"], int(a["model"]), a.get("settings") or {})
    return {"running": True}


def cmd_live_update(a):
    if not LIVE.running():
        raise Fail("Live mode isn't running.")
    LIVE.configure(vendor(), int(a["model"]), a.get("settings") or {})
    return {"running": True}


def cmd_live_stop(a):
    LIVE.stop()
    return {"running": False}


def cmd_live_status(a):
    return {"running": LIVE.running(), "path": LIVE.path if LIVE.running() else None, "error": LIVE.error}


# --- setup / backups ----------------------------------------------------------------------------------------

def cmd_env(a):
    v = vendor_or_none()
    models = 0
    library = 0
    if v is not None:
        try:
            models = len(vendordata._read_json(v.root / "device/modellist.json"))
        except (OSError, ValueError):
            pass
        le = v.root / "res/data/le"
        library = len(list(le.glob("*.le"))) if le.is_dir() else 0
    return {"python": sys.version.split()[0], "opengk6x": str(OPENGK6X_DIR),
            "vendor_dir": str(v.root) if v else None, "models": models, "library_effects": library,
            "config_dir": str(STORE.root) if STORE else None, "gk6x": GK6X_MISSING is None}


def cmd_setup_data(a):
    """Extract the model data and effect library from the official installer (.zip/.exe) with 7-Zip."""
    from opengk6x.vendorsetup import install
    if a.get("sevenzip_dir"):
        os.environ["PATH"] = str(a["sevenzip_dir"]) + os.pathsep + os.environ.get("PATH", "")
    dest = Path(a.get("dest") or VENDOR_DIR or vendordata.SEARCH[1])
    try:
        r = install(Path(a["installer"]), dest)
    except (ValueError, RuntimeError) as e:
        raise Fail(str(e)) from e
    except Exception as e:
        raise Fail(f"Extracting the keyboard data failed: {e}") from e
    return {"files": r["files"], "models": r["models"], "dir": str(r["dir"])}


def cmd_export(a):
    transfer.write_backup(STORE, Path(a["file"]))
    return {"file": a["file"]}


def cmd_import(a):
    model = int(a["model"])
    paths = [Path(x) for x in a["paths"]]
    if len(paths) == 1 and transfer.is_backup(paths[0]):
        imported = transfer.read_backup(paths[0], model)
    else:
        imported = transfer.read_official(paths, model, vendor())
    lines = transfer.merge(STORE, model, imported)
    return {"imported": lines, "notes": imported.notes}


COMMANDS = {name[4:]: fn for name, fn in globals().items() if name.startswith("cmd_")}
WITH_PROGRESS = {"apply", "lighting_apply"}


def handle(msg: dict):
    req = msg.get("id")
    cmd = msg.get("cmd")
    fn = COMMANDS.get(cmd)
    if fn is None:
        return {"id": req, "ok": False, "error": f"unknown command {cmd!r}"}
    if GK6X_MISSING is not None and cmd not in NO_GK6X_COMMANDS:
        return {"id": req, "ok": False, "error": "GK6X keyboards need the OpenGK6X backend: download it on the home page."}
    try:
        args = msg.get("args") or {}
        result = fn(args, req) if cmd in WITH_PROGRESS else fn(args)
        return {"id": req, "ok": True, "result": result}
    except (Fail, drivers.Fail) as e:
        return {"id": req, "ok": False, "error": str(e)}
    except DeviceError as e:
        return {"id": req, "ok": False, "error": f"Keyboard: {e}"}
    except Exception as e:
        traceback.print_exc()
        return {"id": req, "ok": False, "error": f"{e.__class__.__name__}: {e}"}


def main():
    # One-shot mode for scripts and tests: gk6x_bridge.py CMD '{"json": "args"}'
    if len(sys.argv) > 1:
        reply = handle({"id": 0, "cmd": sys.argv[1], "args": json.loads(sys.argv[2]) if len(sys.argv) > 2 else {}})
        LIVE.stop()
        drivers.stop_all()
        emit(reply)
        return 0 if reply["ok"] else 1
    emit({"event": "ready", "version": 1})
    try:
        for line in sys.stdin:
            line = line.strip()
            if not line:
                continue
            try:
                msg = json.loads(line)
            except ValueError:
                emit({"id": None, "ok": False, "error": "bad JSON"})
                continue
            emit(handle(msg))
    finally:
        LIVE.stop()                  # puts the keyboard back on a stored profile
        drivers.stop_all()
    return 0


if __name__ == "__main__":
    sys.exit(main())
