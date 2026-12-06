"""Non-GK6X keyboards for Keyloom: Redragon (SinoWealth 258A:010C), Royal Kludge (Rangoli data), QMK/VIA,
Razer (OpenRazer kernel driver) and Logitech (Solaar).

Every driver answers the same calls, so the app has one code path for all of them:

    find()                 -> [device dict]           (devices this driver recognizes; `driver` names it)
    open(path)             -> hw description          (layout, key layers, actions, lighting modes + state)
    bind(path, slot, key, binding) -> profile dict     (writes the key to the keyboard right away)
    light(path, settings)  -> lighting state          (mode / brightness / speed / color, written right away)
    paint(path, colors)    -> None                     (per-key colors {led: "rrggbb"}, where supported)

Key layers come back shaped like OpenGK6X profiles ({"slot", "keys": {key name: {"cap", "label", "binding"}}}) and
the layout like OpenGK6X key lists (pixels, 1 key unit = 60 px), so the app's keyboard view draws them as is.
"""
import base64
import io
import json
import os
import tarfile
import threading
import time
import urllib.request
from pathlib import Path

import hid

U = 60.0                                   # pixels per key unit in the layouts we hand out
DATA = Path(os.environ.get("KEYLOOM_HOME") or os.environ.get("GK6X_STUDIO_HOME") or Path.home() / ".local/share/keyloom")
UA = {"User-Agent": "keyloom"}


class Fail(Exception):
    """An error meant for the user."""


def _state_file(name: str) -> Path:
    d = DATA / "hw"
    d.mkdir(parents=True, exist_ok=True)
    return d / name


def _load_state(name: str, default: dict) -> dict:
    try:
        return {**default, **json.loads(_state_file(name).read_text())}
    except (OSError, ValueError):
        return dict(default)


def _save_state(name: str, state: dict):
    _state_file(name).write_text(json.dumps(state))


def _fetch(url: str, timeout: float = 30) -> bytes:
    with urllib.request.urlopen(urllib.request.Request(url, headers=UA), timeout=timeout) as r:
        return r.read()


# --- HID usage names (keyboard page) -------------------------------------------------------------------------

HID_NAMES: dict[int, str] = {}
for i, c in enumerate("ABCDEFGHIJKLMNOPQRSTUVWXYZ"):
    HID_NAMES[0x04 + i] = c
for i, c in enumerate("1234567890"):
    HID_NAMES[0x1E + i] = c
HID_NAMES.update({
    0x28: "Enter", 0x29: "Esc", 0x2A: "Backspace", 0x2B: "Tab", 0x2C: "Space", 0x2D: "-", 0x2E: "=", 0x2F: "[",
    0x30: "]", 0x31: "\\", 0x32: "#", 0x33: ";", 0x34: "'", 0x35: "`", 0x36: ",", 0x37: ".", 0x38: "/",
    0x39: "Caps Lock", 0x46: "Print Screen", 0x47: "Scroll Lock", 0x48: "Pause", 0x49: "Insert", 0x4A: "Home",
    0x4B: "Page Up", 0x4C: "Delete", 0x4D: "End", 0x4E: "Page Down", 0x4F: "Right", 0x50: "Left", 0x51: "Down",
    0x52: "Up", 0x53: "Num Lock", 0x54: "Num /", 0x55: "Num *", 0x56: "Num -", 0x57: "Num +", 0x58: "Num Enter",
    0x63: "Num .", 0x64: "ISO \\", 0x65: "Menu", 0x66: "Power", 0x67: "Num =",
    0xE0: "Left Ctrl", 0xE1: "Left Shift", 0xE2: "Left Alt", 0xE3: "Left Win",
    0xE4: "Right Ctrl", 0xE5: "Right Shift", 0xE6: "Right Alt", 0xE7: "Right Win",
})
for i in range(12):
    HID_NAMES[0x3A + i] = f"F{i + 1}"
    HID_NAMES[0x68 + i] = f"F{i + 13}"
for i in range(9):
    HID_NAMES[0x59 + i] = f"Num {i + 1}"
HID_NAMES[0x62] = "Num 0"
HID_BY_NAME = {v.lower().replace(" ", ""): k for k, v in HID_NAMES.items()}
HID_BY_NAME.update({"escape": 0x29, "return": 0x28, "del": 0x4C, "ins": 0x49, "pgup": 0x4B, "pgdn": 0x4E,
                    "space": 0x2C, "minus": 0x2D, "equal": 0x2E, "comma": 0x36, "period": 0x37, "slash": 0x38,
                    "backslash": 0x31, "semicolon": 0x33, "quote": 0x34, "grave": 0x35, "capslock": 0x39,
                    "printscreen": 0x46, "prtsc": 0x46, "menu": 0x65, "app": 0x65})
MOD_BITS = {"ctrl": 0x01, "lctrl": 0x01, "control": 0x01, "shift": 0x02, "lshift": 0x02, "alt": 0x04,
            "lalt": 0x04, "win": 0x08, "gui": 0x08, "super": 0x08, "meta": 0x08, "cmd": 0x08, "lwin": 0x08,
            "rctrl": 0x10, "rshift": 0x20, "ralt": 0x40, "altgr": 0x40, "rwin": 0x80, "rgui": 0x80}
MOD_NAMES = [(0x01, "Ctrl"), (0x02, "Shift"), (0x04, "Alt"), (0x08, "Win"),
             (0x10, "RCtrl"), (0x20, "RShift"), (0x40, "RAlt"), (0x80, "RWin")]


def hid_category(code: int) -> str:
    if 0x04 <= code <= 0x1D:
        return "Letters"
    if 0x1E <= code <= 0x27:
        return "Numbers"
    if 0x3A <= code <= 0x45 or 0x68 <= code <= 0x73:
        return "Function keys"
    if 0x53 <= code <= 0x63 or code == 0x67:
        return "Numpad"
    if 0xE0 <= code <= 0xE7:
        return "Modifiers"
    if 0x46 <= code <= 0x52:
        return "Navigation"
    return "Symbols & editing"


def parse_combo(text: str) -> tuple[int, int]:
    """'ctrl+shift+t' -> (mod bits, HID usage)."""
    parts = [x.strip().lower().replace(" ", "") for x in text.replace("-", "+").split("+") if x.strip()]
    if not parts:
        raise Fail("Type a shortcut like ctrl+shift+t.")
    mods = 0
    for m in parts[:-1]:
        if m not in MOD_BITS:
            raise Fail(f"Unknown modifier “{m}” (use ctrl, shift, alt, win; r-prefixed for the right ones).")
        mods |= MOD_BITS[m]
    key = parts[-1]
    if key in MOD_BITS and not parts[:-1]:
        bit = MOD_BITS[key]
        return 0, 0xE0 + bit.bit_length() - 1
    code = HID_BY_NAME.get(key)
    if code is None:
        raise Fail(f"Unknown key “{parts[-1]}”.")
    return mods, code


def combo_label(mods: int, code: int) -> str:
    names = [n for bit, n in MOD_NAMES if mods & bit]
    return "+".join(names + [HID_NAMES.get(code, f"0x{code:02x}")])


_ABBR = {"Control": "Ctrl", "Backspace": "Bksp", "Caps Lock": "Caps", "Page Up": "PgUp", "Page Down": "PgDn",
         "Print Screen": "PrtSc", "Scroll Lock": "ScrLk", "Num Lock": "NumLk", "Insert": "Ins", "Delete": "Del",
         "Escape": "Esc", "Super": "Win", "Multimedia ": "", "Volume Up": "Vol+", "Volume Down": "Vol-",
         "Play / Pause": "Play", "Previous": "Prev", "Calculator": "Calc"}


def short(label: str) -> str:
    """A key-cap sized version of a label: 'Left Control' -> 'Ctrl', 'Right Shift' -> 'RShift'."""
    s = label
    for a, b in _ABBR.items():
        s = s.replace(a, b)
    for a, b in (("Volume up", "Vol+"), ("Volume down", "Vol-"), ("Play / pause", "Play"), ("Next track", "Next"),
                 ("Previous track", "Prev"), ("Media player", "Media")):
        s = s.replace(a, b)
    if "+" in s and len(s) > 6:                       # Ctrl+Shift+T -> C+S+T
        *mods, key = s.split("+")
        s = "+".join([m.lstrip("R")[0] for m in mods if m] + [key])
    if s.startswith("Left "):
        s = s[5:]
    elif s.startswith("Right ") and len(s) > 6:
        rest = s[6:]
        s = rest if rest in ("Left", "Right", "Up", "Down") else "R" + rest
    return s.strip()


def _key(name, show, index, x, y, w, h, led=None):
    return {"name": name, "show": show, "logic": index, "led": index if led is None else led,
            "x": x, "y": y, "w": w, "h": h, "shape": None, "knob": None, "knob_role": None}


def _keyboard_model(name: str, keys: list) -> dict:
    return {"model": 0, "model_name": name, "layout": "", "layouts": [], "keys": keys, "knobs": [], "screen": None,
            "fn_layer": False, "profile_lighting": False, "live_mode": False, "wireless_standard_only": False,
            "live_leds": 0}


def _profile(slot: str, name: str, keys: dict) -> dict:
    return {"slot": slot, "exists": True, "name": name, "status": None, "status_text": "", "keys": keys,
            "fn_keys": {}, "changed": sum(1 for b in keys.values() if b.get("changed"))}


def _hex(c) -> str:
    return f"{c[0]:02x}{c[1]:02x}{c[2]:02x}"


def _rgb(h: str) -> tuple[int, int, int]:
    h = (h or "ffffff").strip().lower().lstrip("#")
    if h.startswith("0x"):
        h = h[2:]
    h = h.rjust(6, "0")[-6:]
    return int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16)


def _sysfs_info(path: str) -> dict | None:
    for d in hid.enumerate():
        if d["path"] == path or d["path"] == path.encode():
            return d
    return None


# =============================================================================================================
# Redragon Antonium Pro 108 (258A:010C) — from the REDriver reverse engineering
# =============================================================================================================

class Redragon:
    VID, PID, IFACE = 0x258A, 0x010C, 1
    LEN = 520
    # The effect list and per-effect options of the official app (Dev/kb/KB.ini, LedOptN: hw id, speed, light,
    # direction, random, color; effects 6, 14 and 18 are masked out by its LedMask).
    EFFECTS = [(0x01, "Fixed on"), (0x02, "Respire"), (0x03, "Rainbow"), (0x04, "Flash away"), (0x05, "Raindrops"),
               (0x07, "Ripples shining"), (0x08, "Stars twinkle"), (0x09, "Shadow disappear"),
               (0x0A, "Retro snake"), (0x0B, "Neon stream"), (0x0C, "Reaction"), (0x0D, "Sine wave"),
               (0x0F, "Rotating windmill"), (0x10, "Colorful waterfall"), (0x11, "Blossoming"),
               (0x15, "Self-define"), (0x00, "Off")]
    NO_COLOR = {0x00, 0x03, 0x0F, 0x10, 0x11, 0x15}
    NO_SPEED = {0x00, 0x01, 0x15}
    NO_BRIGHT = {0x00, 0x15}
    # Saving in the official app (traced under Wine with ~/claude-vm-tools) sends, on interface 1, report 6:
    #   06 0a  the effect table: a 21-byte record per effect, effect N's color (R,G,B) at 29 + 21*(N-1)
    #   06 84  request the 136-byte config page, read back with GET_REPORT
    #   06 04  the page written back: [18] = active effect; per effect N: [64+2N] = brightness 0-4,
    #          [65+2N] = speed 0-4 << 4 | 7 if "Colourful" (multi-color; the keyboard then ignores the color)
    TABLE_SUB = 0x0A
    REC0, REC = 29, 21
    PAGE_EFFECT, PAGE_FX = 18, 64
    PAGE_SELFDEF = 17                       # 1 while Self-define is on, 0 otherwise (else it overrides every effect)
    # host-driven modes (the per-frame push): kept alive by a thread while the app runs
    LIVE = [(0x101, "Solid color (host)"), (0x102, "Rainbow cycle (host)"), (0x103, "Off (host)")]
    # Key table (06 03, traced under Wine): 4 pages = layers (0 = normal, 1 = FN1, 2 = FN2, 3 = Tap), each with
    # 4 bytes per key at 8 + 4*LED index: 00 00 00 hid = key, 00 mods 00 hid = shortcut, 02 00 hi lo = media
    # (consumer page), 00 00 00 00 = disabled. The four keys above the numpad (M1-M4) are LEDs 102/108/114/120.
    MACRO_LEDS = {102: "M1", 108: "M2", 114: "M3", 120: "M4"}
    # Self-define (06 06): three 126-byte planes R at 8, G at 134, B at 260, indexed by LED; then effect 0x15.
    SELF_DEFINE, PLANE = 0x15, 126
    # firmware functions found in the default key table
    RAW = [("raw:0d000000", "Fn"), ("raw:0f000800", "Lock PC (Win+L)"), ("raw:07000800", "Show desktop (Win+D)")]
    CONSUMER = [("media:00e9", "Volume up", 0xE9), ("media:00ea", "Volume down", 0xEA), ("media:00e2", "Mute", 0xE2),
                ("media:00cd", "Play / pause", 0xCD), ("media:00b5", "Next track", 0xB5),
                ("media:00b6", "Previous track", 0xB6), ("media:00b7", "Stop", 0xB7),
                ("media:0192", "Calculator", 0x192), ("media:018a", "Mail", 0x18A),
                ("media:0196", "Browser", 0x196), ("media:0223", "Browser home", 0x223),
                ("media:0183", "Media player", 0x183)]

    def __init__(self):
        from redragon_blobs import BLOBS, KEYS
        self.blobs = {k: base64.b64decode(v) for k, v in BLOBS.items()}
        self.keys = KEYS                             # [name, x1, y1, x2, y2, led]
        self.live_thread = None
        self.live_stop = threading.Event()

    def find(self):
        out = []
        for d in hid.enumerate(self.VID, self.PID):
            if d["interface_number"] == self.IFACE:
                out.append({"path": d["path"].decode() if isinstance(d["path"], bytes) else d["path"],
                            "link": "USB", "wired": True, "product": "Redragon Antonium Pro 108", "ok": True,
                            "model_id": None, "model_name": "Redragon Antonium Pro 108", "supported": True,
                            "driver": "redragon"})
        return out

    def _dev(self, path):
        dev = hid.device()
        try:
            dev.open_path(path)
        except OSError as e:
            raise Fail(f"Can't open the keyboard ({e}). Install the udev rule (Settings → Device access).") from e
        return dev

    def _send(self, path, data: bytes):
        assert len(data) == self.LEN
        if path.startswith("demo:"):
            return
        dev = self._dev(path)
        try:
            dev.send_feature_report(data)
        finally:
            dev.close()

    def _state(self):
        return _load_state("redragon-010c.json", {"mode": 0x03, "color": "ff0000", "brightness": 4, "speed": 3,
                                                  "random": False, "keys": {}, "colors": {}, "fx": {}})

    def _key_id(self, led):
        return self.MACRO_LEDS.get(led, f"L{led}")

    def _layout(self):
        """The real key positions, from the official app's keyboard picture (pitch ~32.5 px per key)."""
        pitch, gap = 32.5, 9.0
        scale = U / pitch
        x0 = min(k[1] for k in self.keys) - gap / 2
        y0 = min(k[2] for k in self.keys) - gap / 2
        out = []
        for name, x1, y1, x2, y2, led in self.keys:
            show = self.MACRO_LEDS.get(led) or {"?": "", "Num0": "Num 0"}.get(name, name)
            out.append(_key(self._key_id(led), show, led, (x1 - gap / 2 - x0) * scale, (y1 - gap / 2 - y0) * scale,
                            (x2 - x1 + gap) * scale - 4, (y2 - y1 + gap) * scale - 4))
        return out

    @staticmethod
    def _decode(slot: bytes) -> str:
        if slot == bytes(4):
            return "none"
        if slot[0] == 0 and slot[2] == 0:
            if slot[3] == 0 and slot[1] and slot[1] & (slot[1] - 1) == 0:   # a modifier key on its own
                return f"key:{0xE0 + slot[1].bit_length() - 1:02x}"
            return f"combo:{slot[1]:02x}:{slot[3]:02x}" if slot[1] else f"key:{slot[3]:02x}"
        if slot[0] == 2 and slot[1] == 0:
            return f"media:{slot[2]:02x}{slot[3]:02x}"
        return "raw:" + slot.hex()

    def _defaults(self):
        page = self.blobs["keymap_page0"]
        return {self._key_id(k[5]): self._decode(page[8 + 4 * k[5]:12 + 4 * k[5]]) for k in self.keys}

    def _profile(self, st):
        names = {self._key_id(k[5]): k[0] for k in self.keys}
        keys = {}
        for kid, default in self._defaults().items():
            b = st["keys"].get(kid, default)
            lab = self._label(b, names.get(kid, ""))
            cap = {"raw:0f000800": "Lock", "raw:07000800": "Desktop"}.get(b) or short(lab)
            keys[kid] = {"cap": cap, "label": lab, "binding": b, "changed": b != default}
        return _profile("0", "Normal layer", keys)

    def _label(self, b, name=""):
        if b == "none":
            return "Disabled"
        for n, label, _ in self.CONSUMER:
            if n == b:
                return label
        if b.startswith("media:"):
            return f"Media {b[6:]}"
        if b.startswith("key:"):
            return HID_NAMES.get(int(b[4:], 16), b)
        if b.startswith("combo:"):
            _, m, k = b.split(":")
            return combo_label(int(m, 16), int(k, 16))
        for n, label in self.RAW:
            if n == b:
                return label
        return name if name not in ("", "?") else b[4:]

    def _encode(self, b) -> bytes:
        if b in (None, "none"):
            return bytes(4)
        if b.startswith("media:"):
            code = int(b[6:], 16)
            return bytes([0x02, 0x00, code >> 8, code & 0xFF])
        if b.startswith("key:"):
            code = int(b[4:], 16)
            if 0xE0 <= code <= 0xE7:                  # modifiers are stored as a modifier with no key
                return bytes([0, 1 << (code - 0xE0), 0, 0])
            return bytes([0, 0, 0, code])
        if b.startswith("combo:"):
            _, m, k = b.split(":")
            return bytes([0, int(m, 16), 0, int(k, 16)])
        if b.startswith("raw:"):
            return bytes.fromhex(b[4:])
        raise Fail(f"Can't put {b} on this keyboard.")

    def _actions(self):
        acts = [{"name": n, "label": l, "category": "Media & apps"} for n, l, _ in self.CONSUMER]
        acts += [{"name": f"key:{c:02x}", "label": n, "category": hid_category(c)} for c, n in sorted(HID_NAMES.items())]
        acts += [{"name": n, "label": l, "category": "Keyboard functions"} for n, l in self.RAW]
        acts.append({"name": "none", "label": "Disabled", "category": "Other"})
        return {"actions": acts, "knob_actions": [], "macros": []}

    def _lighting(self, st):
        modes = [{"id": i, "label": l, "color": i not in self.NO_COLOR, "speed": i not in self.NO_SPEED,
                  "brightness": i not in self.NO_BRIGHT} for i, l in self.EFFECTS]
        modes += [{"id": i, "label": l, "color": i == 0x101, "speed": i == 0x102, "brightness": False}
                  for i, l in self.LIVE]
        return {"modes": modes, "brightness_max": 4, "speed_max": 4, "speed_min": 0, "has_random": True,
                "has_sleep": False, "state": self._mode_state(st), "custom_mode": self.SELF_DEFINE,
                "paint_colors": self._paint(st)}

    def _paint(self, st):
        if "paint" in st:
            return st["paint"]
        sd = self.blobs["selfdef_baseline"]          # the app's default: Esc, WASD and arrows red
        out = {}
        for led in range(self.PLANE):
            c = (sd[8 + led], sd[8 + self.PLANE + led], sd[8 + 2 * self.PLANE + led])
            if any(c):
                out[str(led)] = _hex(c)
        return out

    def _selfdef_report(self, st) -> bytes:
        rep = bytearray(self.blobs["selfdef_baseline"])
        rep[8:8 + 3 * self.PLANE] = bytes(3 * self.PLANE)
        for led, col in self._paint(st).items():
            led = int(led)
            if 0 <= led < self.PLANE:
                r, g, b = _rgb(col)
                rep[8 + led], rep[8 + self.PLANE + led], rep[8 + 2 * self.PLANE + led] = r, g, b
        return bytes(rep)

    def _mode_state(self, st):
        mode = int(st["mode"])
        fx = st["fx"].get(str(mode), {})
        return {"mode": mode, "brightness": fx.get("brightness", 4), "speed": fx.get("speed", st.get("speed", 3)),
                "color": _hex(_rgb(st["colors"].get(str(mode), st["color"]))), "random": fx.get("random", False), "sleep": 0}

    def _read_page(self, dev) -> bytes | None:
        dev.send_feature_report(self.blobs["fixed_on_pagereq_baseline"])
        try:
            page = bytes(dev.get_feature_report(0x06, self.LEN))
        except OSError:
            return None
        return page if len(page) >= 136 and page[1] == 0x84 else None

    def _sync_from_page(self, st, page):
        """Take the active effect and every effect's brightness / speed / colourful from the keyboard."""
        if page[self.PAGE_EFFECT] in {i for i, _ in self.EFFECTS} and int(st["mode"]) < 0x100:
            st["mode"] = page[self.PAGE_EFFECT]
        for eid, _ in self.EFFECTS:
            if eid == 0:
                continue
            b, sp = page[self.PAGE_FX + 2 * eid], page[self.PAGE_FX + 2 * eid + 1]
            if b <= 4 and (sp >> 4) <= 4:
                st["fx"][str(eid)] = {"brightness": b, "speed": sp >> 4, "random": bool(sp & 0x0F)}

    def open(self, path):
        st = self._state()
        if not path.startswith("demo:"):
            try:                                     # read-only: page request + GET, no table write
                dev = self._dev(path)
                try:
                    page = self._read_page(dev)
                finally:
                    dev.close()
                if page:
                    self._sync_from_page(st, page)
                    _save_state("redragon-010c.json", st)
            except (OSError, Fail):
                pass
        return {"driver": "redragon", "driver_label": "Redragon (REDriver)",
                "keyboard": _keyboard_model("Redragon Antonium Pro 108", self._layout()),
                "slots": [{"id": "0", "label": "Normal layer"}], "profiles": [self._profile(st)],
                "actions": self._actions(), "lighting": self._lighting(st), "paint": True,
                "keys_note": "Every key can be remapped, including the four macro keys M1–M4 above the numpad. "
                             "Changes are written right away; the Fn layer keeps the keyboard's defaults.",
                "lighting_note": "Built-in effects are stored in the keyboard, each with its own color, brightness and "
                                 "speed. “Random colors” is the official app's Colourful option. Self-define is "
                                 "your own color per key. The “(host)” modes are drawn by this app and stop when "
                                 "it closes."}

    def bind(self, path, slot, key, binding):
        ids = {self._key_id(k[5]): k[5] for k in self.keys}
        if key not in ids:
            raise Fail("Unknown key.")
        if binding and binding.startswith("combo-text:"):
            m, k = parse_combo(binding[len("combo-text:"):])
            binding = f"combo:{m:02x}:{k:02x}" if m else f"key:{k:02x}"
        st = self._state()
        if binding is None:
            st["keys"].pop(key, None)                 # back to the default
        else:
            self._encode(binding)                     # validate before saving
            st["keys"][key] = binding
        page0 = bytearray(self.blobs["keymap_page0"])
        for kid, b in st["keys"].items():
            if kid in ids:
                led = ids[kid]
                page0[8 + 4 * led:12 + 4 * led] = self._encode(b)
        if not path.startswith("demo:"):
            dev = self._dev(path)
            try:                                      # page 0 = the normal layer (the app sends changed pages only)
                dev.send_feature_report(bytes(page0))
            finally:
                dev.close()
        _save_state("redragon-010c.json", st)
        return self._profile(st)

    def _apply(self, st, s):
        """Apply a settings change to the saved state; returns the effect's options dict."""
        mode = int(st["mode"])
        fx = st["fx"].setdefault(str(mode), {"brightness": 4, "speed": 3, "random": False})
        if s.get("color"):
            st["colors"][str(mode)] = st["color"] = _hex(_rgb(s["color"]))
        for k in ("brightness", "speed"):
            if s.get(k) is not None:
                fx[k] = max(0, min(4, int(s[k])))
        if s.get("random") is not None:
            fx["random"] = bool(s["random"])
        if mode >= 0x100 and s.get("speed") is not None:
            st["speed"] = int(s["speed"])
        return fx

    def light(self, path, s):
        st = self._state()
        if s.get("mode") is not None:
            st["mode"] = int(s["mode"])
        mode = int(st["mode"])
        self._stop_live()
        if mode >= 0x100 or path.startswith("demo:"):
            self._apply(st, s)
            if mode >= 0x100:
                self._start_live(path, mode, _rgb(st["colors"].get(str(mode), st["color"])), int(st.get("speed", 3)))
        else:
            if s.get("color"):
                st["colors"][str(mode)] = _hex(_rgb(s["color"]))
            table = bytearray(self.blobs["fixed_on_trigger_baseline"])
            for eid, col in st["colors"].items():
                eid = int(eid)
                if 1 <= eid <= 20:
                    off = self.REC0 + self.REC * (eid - 1)
                    table[off:off + 3] = bytes(_rgb(col))
            dev = self._dev(path)
            try:
                dev.send_feature_report(self._selfdef_report(st) if mode == self.SELF_DEFINE else bytes(table))
                page = self._read_page(dev)
                if page is not None:                 # the keyboard's own per-effect values come first
                    self._sync_from_page(st, page)
                    st["mode"] = mode
                else:                                # couldn't read: the captured page is the next best thing
                    page = self.blobs["effect_commit_baseline"]
                fx = self._apply(st, s)
                out = bytearray(page[:self.LEN]) + bytes(max(0, self.LEN - len(page)))
                out[1] = 0x04
                out[self.PAGE_EFFECT] = mode
                out[self.PAGE_SELFDEF] = 1 if mode == self.SELF_DEFINE else 0
                if mode and mode != self.SELF_DEFINE:
                    out[self.PAGE_FX + 2 * mode] = fx["brightness"]
                    out[self.PAGE_FX + 2 * mode + 1] = (fx["speed"] << 4) | (7 if fx["random"] else 0)
                dev.send_feature_report(bytes(out))
            finally:
                dev.close()
        _save_state("redragon-010c.json", st)
        return self._mode_state(st)

    def _frame(self, path, rgb_list):
        pkt = bytearray([0x06, 0x08, 0x00, 0x00, 0x01, 0x00, 0x7A, 0x01])
        for c in rgb_list[:170]:
            pkt += bytes(c)
        pkt += bytes(self.LEN - len(pkt))
        self._send(path, bytes(pkt))

    def _start_live(self, path, mode, color, speed):
        import colorsys
        self.live_stop = threading.Event()
        stop = self.live_stop

        def run():
            t = 0.0
            while not stop.is_set():
                if mode == 0x101:
                    c = color
                elif mode == 0x103:
                    c = (0, 0, 0)
                else:
                    r, g, b = colorsys.hsv_to_rgb((t * (0.02 + 0.03 * speed)) % 1.0, 1, 1)
                    c = (int(r * 255), int(g * 255), int(b * 255))
                try:
                    self._frame(path, [c] * 170)
                except (OSError, Fail):
                    return
                t += 0.05
                stop.wait(0.05 if mode == 0x102 else 1.0)    # the keyboard falls back after a few idle seconds

        self.live_thread = threading.Thread(target=run, daemon=True)
        self.live_thread.start()

    def _stop_live(self):
        self.live_stop.set()
        if self.live_thread:
            self.live_thread.join(timeout=1)
            self.live_thread = None

    def paint(self, path, colors):
        st = self._state()
        st["paint"] = {str(k): _hex(_rgb(v)) for k, v in colors.items()}
        _save_state("redragon-010c.json", st)
        self.light(path, {"mode": self.SELF_DEFINE})

    def stop(self):
        self._stop_live()


# =============================================================================================================
# Royal Kludge and other SinoWealth boards supported by Rangoli (https://github.com/rnayabed/rangoli)
# =============================================================================================================

class RK:
    LEN = 65
    RGB_MODES = ["NeonStream", "RipplesShining", "RotatingWindmill", "SineWave", "RainbowRoulette", "StarsTwinkle",
                 "LayerUponLayer", "RichAndHonored", "MarqueeEffect", "RotatingStorm", "SerpentineHorseRace",
                 "RetroSnake", "DiagonalTransformation", "Custom", "Ambilight", "Streamer", "Steady", "Breathing",
                 "Neon", "ShadowDisappear", "FlashAway"]
    MODES = ["Steady", "Custom", "Breathing", "PressAndDestroy", "NeonStream", "Streamer", "Ambilight",
             "DripplingRipples", "BrilliantPoint", "FlashAway", "ShadowDisappear", "RipplesShining", "RichAndHonored",
             "MarqueeEffect", "RotatingStorm", "SerpentineHorseRace", "StarsTwinkle", "RetroSnake",
             "DiagonalTransformation", "SineWave"]

    def __init__(self):
        self.root = DATA / "tools/rangoli"
        self._codes = None
        self._lock = threading.Lock()

    # data ---------------------------------------------------------------------------------------------------
    def ensure_data(self):
        with self._lock:
            if (self.root / "keyboards").is_dir() and (self.root / "keycode.h").is_file():
                return
            blob = _fetch("https://codeload.github.com/rnayabed/rangoli/tar.gz/HEAD", timeout=120)
            tmp = self.root.with_suffix(".part")
            import shutil
            shutil.rmtree(tmp, ignore_errors=True)
            tmp.mkdir(parents=True)
            with tarfile.open(fileobj=io.BytesIO(blob)) as tf:
                for m in tf.getmembers():
                    parts = m.name.split("/", 1)
                    if len(parts) < 2 or not m.isfile():
                        continue
                    rel = parts[1]
                    if rel.startswith("keyboards/") and "/configs/" in rel or rel == "keyboards/hid-col.json":
                        dest = tmp / rel
                    elif rel == "src/keycode.h":
                        dest = tmp / "keycode.h"
                    else:
                        continue
                    dest.parent.mkdir(parents=True, exist_ok=True)
                    dest.write_bytes(tf.extractfile(m).read())
            shutil.rmtree(self.root, ignore_errors=True)
            tmp.rename(self.root)

    def codes(self):
        """keycode.h: {Key_X: (value, label)}"""
        if self._codes is None:
            import re
            text = (self.root / "keycode.h").read_text()
            vals = {m.group(1): int(m.group(2), 0) for m in re.finditer(r"\b(\w+)\s*=\s*(-?0x[0-9a-fA-F]+|-?\d+)\s*,", text)}
            labels = {m.group(1): m.group(2) for m in re.finditer(r"\{\s*(\w+)\s*,\s*u\"((?:[^\"\\]|\\.)*)\"_s\s*\}", text)}
            self._codes = {k: (v, labels.get(k, k.replace("_", " "))) for k, v in vals.items()}
        return self._codes

    def config(self, vid, pid):
        f = self.root / f"keyboards/{vid:x}/configs/{pid:x}.json"
        if not f.is_file():
            return None
        b = f.read_bytes()
        try:
            return json.loads(b.decode("utf-8-sig"))
        except UnicodeDecodeError:  # a few Rangoli configs aren't UTF-8 (c6.json is GBK)
            return json.loads(b.decode("gbk", "replace"))

    def find(self):
        out = []
        cands = [d for d in hid.enumerate() if d["usage_page"] == 0x0001 and d["usage"] == 0x0080
                 and d["vendor_id"] in (0x258A, 0x0103) and not (d["vendor_id"], d["product_id"]) == (0x258A, 0x010C)]
        if not cands:
            return out
        try:
            self.ensure_data()
        except Exception as e:                       # offline: say so on the card instead of hiding the keyboard
            for d in cands:
                out.append({"path": _p(d), "link": "USB", "wired": True, "product": d.get("product_string") or "",
                            "ok": False, "driver": "rk", "model_id": None,
                            "error": f"Couldn't download the Rangoli keyboard list: {e}"})
            return out
        for d in cands:
            cfg = self.config(d["vendor_id"], d["product_id"])
            if not cfg:
                continue
            out.append({"path": _p(d), "link": "USB", "wired": True, "product": cfg.get("name", ""), "ok": True,
                        "model_id": None, "model_name": cfg.get("name"), "supported": True, "driver": "rk",
                        "usb_id": f"{d['vendor_id']:04x}:{d['product_id']:04x}"})
        return out

    def _ids(self, path):
        if path.startswith("demo:"):                  # demo:rk:258a:0102
            _, _, v, p = path.split(":")
            return int(v, 16), int(p, 16)
        d = _sysfs_info(path)
        if not d:
            raise Fail("The keyboard isn't connected any more.")
        return d["vendor_id"], d["product_id"]

    def _st_name(self, vid, pid):
        return f"rk-{vid:04x}-{pid:04x}.json"

    def _state(self, vid, pid, rgb):
        return _load_state(self._st_name(vid, pid), {"mode": self._mode_bit("Steady" if True else "", rgb),
                                                      "brightness": 5, "speed": 3, "sleep": 5, "color": "ffffff",
                                                      "random": False, "keys": {}, "paint": {}})

    def _mode_bit(self, name, rgb):
        lst = self.RGB_MODES if rgb else self.MODES
        return lst.index(name) + 1

    def _label(self, code):
        for k, (v, lab) in self.codes().items():
            if v == code:
                return lab
        mods = (code >> 16) & 0xFF
        if code < 0x01000000 and (code & 0xFF) == 0:
            return combo_label(mods, (code >> 8) & 0xFF)
        return f"0x{code:x}"

    def _cap(self, label):
        return short(label)

    def _layer(self, cfg, st):
        codes = self.codes()
        keys = {}
        for k in cfg["keys"]:
            name = f"k{k['bIndex']}"
            default = codes.get(k["keyCode"], (0, k["keyCode"]))[0]
            cur = st["keys"].get(name)
            val = default if cur is None else cur
            lab = self._label(val)
            keys[name] = {"cap": self._cap(lab), "label": lab, "binding": f"rk:{val:x}", "changed": val != default}
        return _profile("0", "Key map", keys)

    def open(self, path):
        vid, pid = self._ids(path)
        cfg = self.config(vid, pid)
        if not cfg:
            raise Fail("No Rangoli layout for this keyboard.")
        rgb = bool(cfg.get("rgb", True))
        st = self._state(vid, pid, rgb)
        codes = self.codes()
        ox, oy = cfg["top"]
        # Rangoli's boxes outline the key tops on a product photo: find the key pitch (distance between
        # neighbours in a row) and grow every box by the gap, so caps come out the size of real keys.
        ws = sorted(k["bottom"][0] - k["top"][0] for k in cfg["keys"])
        unit_w = ws[len(ws) // 4] if ws else 32
        steps = []
        rows: dict[int, list] = {}
        for k in cfg["keys"]:
            rows.setdefault(round(k["top"][1] / 8), []).append(k["top"][0])
        for xs_row in rows.values():
            xs_row.sort()
            steps += [b - a for a, b in zip(xs_row, xs_row[1:]) if unit_w * 0.9 < b - a < unit_w * 1.8]
        steps.sort()
        pitch = steps[len(steps) // 2] if steps else unit_w * 1.15
        gap = max(pitch - unit_w, 0)
        scale = U / pitch
        keys = []
        for k in cfg["keys"]:
            (x0, y0), (x1, y1) = k["top"], k["bottom"]
            lab = short(codes.get(k["keyCode"], (0, k["keyCode"].replace("Key_", "")))[1])
            keys.append(_key(f"k{k['bIndex']}", lab, k["bIndex"], (x0 - ox - gap / 2) * scale,
                             (y0 - oy - gap / 2) * scale, (x1 - x0 + gap) * scale - 4, (y1 - y0 + gap) * scale - 4))
        acts = []
        for name, (val, lab) in codes.items():
            if val <= 0 or name.startswith("Key_Left_Shift_Split"):
                continue
            cat = ("Media" if name.startswith("Multimedia") else "Shortcuts" if name.startswith("Shortcut")
                   else "Mouse" if name.startswith("Mouse") else
                   hid_category((val >> 8) & 0xFF) if val < 0x010000 else "Modifiers")
            acts.append({"name": f"rk:{val:x}", "label": lab, "category": cat})
        acts.append({"name": "rk:0", "label": "Disabled", "category": "Other"})
        lighting = None
        if cfg.get("lightEnabled", True):
            names = self.RGB_MODES if rgb else self.MODES
            pretty = {"RichAndHonored": "Rich and honored", "DripplingRipples": "Drippling ripples"}
            modes = sorted(({"id": i + 1, "label": pretty.get(n, "".join(" " + c.lower() if c.isupper() else c
                                                                        for c in n).strip().capitalize()),
                             "color": n not in ("Custom",), "speed": n not in ("Steady", "Custom"),
                             "brightness": True} for i, n in enumerate(names)), key=lambda m: m["label"])
            lighting = {"modes": modes, "brightness_max": 5, "speed_max": 5, "has_random": rgb, "has_sleep": True,
                        "state": {k: st[k] for k in ("mode", "brightness", "speed", "color", "random", "sleep")},
                        "custom_mode": names.index("Custom") + 1, "paint_colors": st["paint"]}
        return {"driver": "rk", "driver_label": "Royal Kludge (Rangoli data)",
                "keyboard": _keyboard_model(cfg.get("name", "RK keyboard"), keys),
                "slots": [{"id": "0", "label": "Key map"}] if cfg.get("keyMapEnabled", True) else [],
                "profiles": [self._layer(cfg, st)] if cfg.get("keyMapEnabled", True) else [],
                "actions": {"actions": acts, "knob_actions": [], "macros": []},
                "lighting": lighting, "paint": bool(lighting) and rgb,
                "keys_note": "Changes are written to the keyboard right away (the whole key map is sent).",
                "lighting_note": "Pick Custom to paint keys one by one: click keys with a color selected, "
                                 "then press Write colors."}

    def _send(self, path, bufs):
        if path.startswith("demo:"):
            return
        dev = hid.device()
        try:
            dev.open_path(path)
        except OSError as e:
            raise Fail(f"Can't open the keyboard ({e}). Install the udev rule (Settings → Device access).") from e
        try:
            for b in bufs:
                dev.send_feature_report(bytes(b))
                time.sleep(0.005)
        finally:
            dev.close()

    def _light_buf(self, st):
        b = bytearray(self.LEN)
        b[0:5] = bytes([0x0A, 0x01, 0x01, 0x02, 0x29])
        b[5] = int(st["mode"])
        b[7] = int(st["speed"])
        b[8] = int(st["brightness"])
        if not st["random"]:
            b[9:12] = bytes(_rgb(st["color"]))
        b[12] = 1 if st["random"] else 0
        b[13] = int(st["sleep"])
        return b

    def _paint_bufs(self, st):
        full = bytearray(7 * self.LEN)
        for led, col in st["paint"].items():
            i = int(led) * 3
            full[i:i + 3] = bytes(_rgb(col))
        out, pos = [], 0
        for i in range(7):
            b = bytearray(self.LEN)
            b[0:3] = bytes([0x0A, 7, i + 1])
            start = 3
            if i == 0:
                b[3:6] = bytes([0x03, 0x7E, 0x01])
                start = 6
            n = self.LEN - start
            b[start:] = full[pos:pos + n]
            pos += n
            out.append(b)
        return out

    def _map_bufs(self, cfg, st):
        codes = self.codes()
        full = bytearray(9 * self.LEN)
        for k in cfg["keys"]:
            v = st["keys"].get(f"k{k['bIndex']}")
            if v is None:
                v = codes.get(k["keyCode"], (0, ""))[0]
            i = k["bIndex"] * 4
            full[i:i + 4] = (v & 0xFFFFFFFF).to_bytes(4, "big")
        out, pos = [], 0
        for i in range(9):
            b = bytearray(self.LEN)
            b[0:3] = bytes([0x0A, 9, i + 1])
            start = 3
            if i == 0:
                b[3:5] = bytes([0x01, 0xF8])
                start = 5
            n = self.LEN - start
            b[start:] = full[pos:pos + n]
            pos += n
            out.append(b)
        return out

    def _custom_bit(self, cfg):
        return self._mode_bit("Custom", bool(cfg.get("rgb", True)))

    def bind(self, path, slot, key, binding):
        vid, pid = self._ids(path)
        cfg = self.config(vid, pid)
        st = self._state(vid, pid, bool(cfg.get("rgb", True)))
        if binding is None:
            st["keys"].pop(key, None)
        elif binding.startswith("combo-text:"):
            m, k = parse_combo(binding[len("combo-text:"):])
            st["keys"][key] = (m << 16) | (k << 8)
        elif binding.startswith("rk:"):
            st["keys"][key] = int(binding[3:], 16)
        else:
            raise Fail(f"Unknown action {binding}")
        bufs = [self._light_buf(st)]
        if int(st["mode"]) == self._custom_bit(cfg):
            bufs += self._paint_bufs(st)
        self._send(path, bufs + self._map_bufs(cfg, st))
        _save_state(self._st_name(vid, pid), st)
        return self._layer(cfg, st)

    def light(self, path, s):
        vid, pid = self._ids(path)
        cfg = self.config(vid, pid)
        st = self._state(vid, pid, bool(cfg.get("rgb", True)))
        for k in ("mode", "brightness", "speed", "color", "random", "sleep"):
            if k in s and s[k] is not None:
                st[k] = s[k]
        bufs = [self._light_buf(st)]
        if int(st["mode"]) == self._custom_bit(cfg):
            bufs += self._paint_bufs(st)
        self._send(path, bufs)
        _save_state(self._st_name(vid, pid), st)
        return {k: st[k] for k in ("mode", "brightness", "speed", "color", "random", "sleep")}

    def paint(self, path, colors):
        vid, pid = self._ids(path)
        cfg = self.config(vid, pid)
        st = self._state(vid, pid, bool(cfg.get("rgb", True)))
        st["paint"] = {str(k): v for k, v in colors.items()}
        st["mode"] = self._custom_bit(cfg)
        self._send(path, [self._light_buf(st)] + self._paint_bufs(st))
        _save_state(self._st_name(vid, pid), st)

    def stop(self):
        pass


def _p(d):
    return d["path"].decode() if isinstance(d["path"], bytes) else d["path"]


# =============================================================================================================
# QMK keyboards with VIA support (raw HID usage page 0xFF60), layouts from usevia.app
# =============================================================================================================

class VIA:
    LEN = 32
    RGB_MATRIX = ["None", "Solid color", "Alphas mods", "Gradient up/down", "Gradient left/right", "Breathing",
                  "Band saturation", "Band value", "Band pinwheel saturation", "Band pinwheel value",
                  "Band spiral saturation", "Band spiral value", "Cycle all", "Cycle left/right", "Cycle up/down",
                  "Rainbow moving chevron", "Cycle out/in", "Cycle out/in dual", "Cycle pinwheel", "Cycle spiral",
                  "Dual beacon", "Rainbow beacon", "Rainbow pinwheels", "Raindrops", "Jellybean raindrops",
                  "Hue breathing", "Hue pendulum", "Hue wave", "Typing heatmap", "Digital rain",
                  "Reactive simple", "Reactive", "Reactive wide", "Reactive multiwide", "Reactive cross",
                  "Reactive multicross", "Reactive nexus", "Reactive multinexus", "Splash", "Multisplash",
                  "Solid splash", "Solid multisplash"]
    RGBLIGHT = (["All off", "Solid color"] + [f"Breathing {i}" for i in range(1, 5)]
                + [f"Rainbow mood {i}" for i in range(1, 4)] + [f"Rainbow swirl {i}" for i in range(1, 7)]
                + [f"Snake {i}" for i in range(1, 7)] + [f"Knight {i}" for i in range(1, 4)] + ["Christmas"]
                + [f"Gradient {i}" for i in range(1, 11)] + ["RGB test", "Alternating"])
    MEDIA = [(0xA8, "Mute"), (0xA9, "Volume up"), (0xAA, "Volume down"), (0xAB, "Next track"),
             (0xAC, "Previous track"), (0xAD, "Stop"), (0xAE, "Play / pause"), (0xAF, "Media select"),
             (0xB0, "Eject"), (0xB1, "Mail"), (0xB2, "Calculator"), (0xB3, "My computer"), (0xB4, "Browser search"),
             (0xB5, "Browser home"), (0xB6, "Browser back"), (0xB7, "Browser forward"), (0xB8, "Browser stop"),
             (0xB9, "Browser refresh"), (0xBA, "Bookmarks"), (0xBB, "Brightness up"), (0xBC, "Brightness down")]

    def __init__(self):
        self.cache = DATA / "via"
        self._defs: dict[int, dict | None] = {}
        self._supported = None
        self._info: dict[str, dict] = {}

    # transport --------------------------------------------------------------------------------------------
    def _xfer(self, dev, payload: list[int]) -> bytes:
        msg = bytes(payload) + bytes(self.LEN - len(payload))
        dev.write(b"\x00" + msg)
        deadline = time.monotonic() + 1.0
        while time.monotonic() < deadline:
            r = bytes(dev.read(self.LEN, 200))
            if r and r[0] == payload[0]:
                return r
        raise Fail("The keyboard didn't answer (is VIA enabled in its firmware?).")

    def _open(self, path):
        dev = hid.device()
        try:
            dev.open_path(path)
        except OSError as e:
            d = _sysfs_info(path) or {"vendor_id": 0, "product_id": 0}
            raise Fail(f"Can't open the keyboard ({e}). Allow it with a udev rule, e.g. in "
                       f"/etc/udev/rules.d/70-keyloom.rules:\n"
                       f'SUBSYSTEM=="hidraw", ATTRS{{idVendor}}=="{d["vendor_id"]:04x}", '
                       f'ATTRS{{idProduct}}=="{d["product_id"]:04x}", TAG+="uaccess"\nthen replug the keyboard.') from e
        return dev

    # definitions --------------------------------------------------------------------------------------------
    def supported(self):
        if self._supported is None:
            f = self.cache / "supported_kbs.json"
            try:
                if not f.is_file() or time.time() - f.stat().st_mtime > 7 * 86400:
                    self.cache.mkdir(parents=True, exist_ok=True)
                    f.write_bytes(_fetch("https://usevia.app/definitions/supported_kbs.json"))
                d = json.loads(f.read_text())["vendorProductIds"]
                self._supported = {"v3": set(d.get("v3", [])), "v2": set(d.get("v2", []))}
            except Exception:
                self._supported = {"v3": set(), "v2": set()}
        return self._supported

    def definition(self, vid, pid):
        vp = (vid << 16) | pid
        if vp in self._defs:
            return self._defs[vp]
        d = None
        for ver in ("v3", "v2"):
            f = self.cache / ver / f"{vp}.json"
            if f.is_file():
                d = json.loads(f.read_text())
                break
            if vp in self.supported()[ver]:
                try:
                    blob = _fetch(f"https://usevia.app/definitions/{ver}/{vp}.json")
                    f.parent.mkdir(parents=True, exist_ok=True)
                    f.write_bytes(blob)
                    d = json.loads(blob)
                    break
                except Exception:
                    pass
        self._defs[vp] = d
        return d

    def find(self):
        out = []
        for d in hid.enumerate():
            if d["usage_page"] != 0xFF60 or d["usage"] != 0x61:
                continue
            path = _p(d)
            entry = {"path": path, "link": "USB", "wired": True, "product": d.get("product_string") or "",
                     "model_id": None, "driver": "via", "usb_id": f"{d['vendor_id']:04x}:{d['product_id']:04x}"}
            defn = self.definition(d["vendor_id"], d["product_id"])
            if defn is None:
                entry.update(ok=False, model_name=f"QMK keyboard {entry['usb_id']}",
                             error="VIA doesn't have a layout for this keyboard (or it couldn't be downloaded).")
            else:
                entry.update(ok=True, supported=True, model_name=defn.get("name") or "QMK keyboard")
            out.append(entry)
        return out

    def _defn(self, path):
        d = _sysfs_info(path)
        if not d:
            raise Fail("The keyboard isn't connected any more.")
        defn = self.definition(d["vendor_id"], d["product_id"])
        if not defn:
            raise Fail("No VIA definition for this keyboard.")
        return defn

    @staticmethod
    def _layout_keys(defn):
        lay = defn["layouts"]
        keys = [k for k in lay["keys"] if not k.get("d")]
        for group, choices in (lay.get("optionKeys") or {}).items():
            keys += [k for k in choices.get("0", []) if not k.get("d")]
        return keys

    def _lighting_kind(self, defn):
        menus = defn.get("menus") or []
        names = [m if isinstance(m, str) else "" for m in menus]
        for n, ch in (("qmk_rgb_matrix", 3), ("qmk_rgblight", 2), ("qmk_backlight", 1), ("qmk_led_matrix", 5)):
            if n in names:
                return n, ch
        light = defn.get("lighting")
        if isinstance(light, str) and light != "none":
            return light, {"qmk_rgb_matrix": 3, "qmk_rgblight": 2, "qmk_backlight": 1,
                           "qmk_backlight_rgblight": 2}.get(light, 0)
        if isinstance(light, dict):
            ext = light.get("extends", "")
            return ext, {"qmk_rgblight": 2, "qmk_backlight": 1, "qmk_backlight_rgblight": 2}.get(ext, 0)
        return None, 0

    # keycodes -------------------------------------------------------------------------------------------------
    def _kc(self, proto):
        new = proto >= 12
        return {"MO": 0x5220 if new else 0x5100, "TG": 0x5260 if new else 0x5300, "TO": 0x5200 if new else 0x5010,
                "BOOT": 0x7C00 if new else 0x5C00}

    def _label(self, code, proto):
        kc = self._kc(proto)
        if code == 0:
            return "None"
        if code == 1:
            return "▽"
        if code < 0x100:
            if code in HID_NAMES:
                return HID_NAMES[code]
            for c, n in self.MEDIA:
                if c == code:
                    return n
            if 0xD1 <= code <= 0xD5:
                return f"Mouse {code - 0xD0}"
            return f"0x{code:02x}"
        if code < 0x2000:
            mods = (code >> 8) & 0x1F
            bits = (mods & 0xF) << (4 if mods & 0x10 else 0)
            return combo_label(bits, code & 0xFF)
        for name in ("MO", "TG", "TO"):
            if kc[name] <= code < kc[name] + 0x20:
                return f"{name}({code - kc[name]})"
        if code == kc["BOOT"]:
            return "Bootloader"
        return f"0x{code:04x}"

    def _cap(self, label):
        return short(label)

    def _actions(self, proto, layers):
        kc = self._kc(proto)
        acts = [{"name": f"qmk:{c:x}", "label": n, "category": hid_category(c)} for c, n in sorted(HID_NAMES.items())]
        acts += [{"name": f"qmk:{c:x}", "label": n, "category": "Media"} for c, n in self.MEDIA]
        acts += [{"name": f"qmk:{0xD0 + i:x}", "label": f"Mouse button {i}", "category": "Mouse"} for i in range(1, 6)]
        for i in range(layers):
            acts.append({"name": f"qmk:{kc['MO'] + i:x}", "label": f"Hold for layer {i} (MO {i})", "category": "Layers"})
            acts.append({"name": f"qmk:{kc['TG'] + i:x}", "label": f"Toggle layer {i} (TG {i})", "category": "Layers"})
            acts.append({"name": f"qmk:{kc['TO'] + i:x}", "label": f"Switch to layer {i} (TO {i})", "category": "Layers"})
        acts += [{"name": "qmk:1", "label": "Transparent (use the layer below)", "category": "Other"},
                 {"name": "qmk:0", "label": "Disabled", "category": "Other"},
                 {"name": f"qmk:{kc['BOOT']:x}", "label": "Bootloader (flash mode)", "category": "Other"}]
        return acts

    # calls ---------------------------------------------------------------------------------------------------
    def _read_all(self, dev, defn):
        proto = int.from_bytes(self._xfer(dev, [0x01])[1:3], "big")
        layers = self._xfer(dev, [0x11])[1] or 1
        rows, cols = defn["matrix"]["rows"], defn["matrix"]["cols"]
        size = layers * rows * cols * 2
        buf = bytearray()
        while len(buf) < size:
            n = min(28, size - len(buf))
            r = self._xfer(dev, [0x12, len(buf) >> 8, len(buf) & 0xFF, n])
            buf += r[4:4 + n]
        km = [[[int.from_bytes(buf[((l * rows + r) * cols + c) * 2:((l * rows + r) * cols + c) * 2 + 2], "big")
                for c in range(cols)] for r in range(rows)] for l in range(layers)]
        return proto, layers, km

    def _layers(self, defn, proto, km):
        keys = self._layout_keys(defn)
        out = []
        for l, layer in enumerate(km):
            b = {}
            for k in keys:
                code = layer[k["row"]][k["col"]]
                lab = self._label(code, proto)
                b[f"r{k['row']}c{k['col']}"] = {"cap": self._cap(lab), "label": lab, "binding": f"qmk:{code:x}",
                                                "changed": False}
            out.append(_profile(str(l), f"Layer {l}", b))
        return out

    def _light_get(self, dev, proto, kind, ch):
        st = {"mode": 0, "brightness": 0, "speed": 0, "color": "ffffff", "random": False, "sleep": 0}
        if not ch:
            return st

        def get(vid):
            if proto >= 12:
                return self._xfer(dev, [0x08, ch, vid])[3:5]
            legacy = {1: {1: 0x09, 2: 0x0A}, 2: {1: 0x80, 2: 0x81, 3: 0x82, 4: 0x83}}.get(ch, {})
            if vid not in legacy:
                return b"\x00\x00"
            return self._xfer(dev, [0x08, legacy[vid]])[2:4]
        try:
            st["brightness"] = get(1)[0]
            st["mode"] = get(2)[0]
            if ch != 1:
                st["speed"] = get(3)[0]
                h, s = get(4)
                import colorsys
                r, g, b = colorsys.hsv_to_rgb(h / 255, s / 255, 1)
                st["color"] = _hex((int(r * 255), int(g * 255), int(b * 255)))
        except Fail:
            pass
        return st

    def open(self, path):
        defn = self._defn(path)
        dev = self._open(path)
        try:
            proto, layers, km = self._read_all(dev, defn)
            kind, ch = self._lighting_kind(defn)
            light_state = self._light_get(dev, proto, kind, ch)
        finally:
            dev.close()
        self._info[path] = {"proto": proto, "kind": kind, "ch": ch}
        keys = []
        for k in self._layout_keys(defn):
            name = f"r{k['row']}c{k['col']}"
            lab = self._label(km[0][k["row"]][k["col"]], proto)
            keys.append(_key(name, lab, k["row"] * 32 + k["col"], k["x"] * U, k["y"] * U,
                             k.get("w", 1) * U - 4, k.get("h", 1) * U - 4))
        lighting = None
        if ch:
            if ch == 1:
                modes = [{"id": 0, "label": "Steady", "color": False, "speed": False, "brightness": True},
                         {"id": 1, "label": "Breathing", "color": False, "speed": False, "brightness": True}]
            else:
                names = self.RGB_MATRIX if ch == 3 else self.RGBLIGHT if ch == 2 else ["Off", "Solid"]
                modes = [{"id": i, "label": n, "color": True, "speed": i > 1, "brightness": True}
                         for i, n in enumerate(names)]
            lighting = {"modes": modes, "brightness_max": 255, "speed_max": 255 if ch != 1 else 0,
                        "has_random": False, "has_sleep": False, "state": light_state}
        return {"driver": "via", "driver_label": f"QMK / VIA (protocol {proto})",
                "keyboard": _keyboard_model(defn.get("name", "QMK keyboard"), keys),
                "slots": [{"id": str(i), "label": f"Layer {i}"} for i in range(layers)],
                "profiles": self._layers(defn, proto, km),
                "actions": {"actions": self._actions(proto, layers), "knob_actions": [], "macros": []},
                "lighting": lighting, "paint": False,
                "keys_note": "Changes are written to the keyboard's EEPROM right away, like in VIA.",
                "lighting_note": "Effects available depend on the firmware; ones it wasn't built with are skipped "
                                 "by the keyboard."}

    def bind(self, path, slot, key, binding):
        defn = self._defn(path)
        layer = int(slot)
        r, c = (int(x) for x in key[1:].split("c"))
        info = self._info.get(path) or {"proto": 12}
        if binding is None:
            code = 0
        elif binding.startswith("combo-text:"):
            m, k = parse_combo(binding[len("combo-text:"):])
            right = m & 0xF0
            mods = ((m >> 4) | 0x10) if right and not (m & 0x0F) else (m & 0x0F)
            code = (mods << 8) | k
        elif binding.startswith("qmk:"):
            code = int(binding[4:], 16)
        else:
            raise Fail(f"Unknown action {binding}")
        dev = self._open(path)
        try:
            self._xfer(dev, [0x05, layer, r, c, code >> 8, code & 0xFF])
            proto, layers, km = self._read_all(dev, defn)
        finally:
            dev.close()
        return self._layers(defn, proto, km)[layer]

    def light(self, path, s):
        info = self._info.get(path)
        if not info or not info["ch"]:
            raise Fail("This keyboard has no lighting VIA can control.")
        proto, ch = info["proto"], info["ch"]
        dev = self._open(path)
        try:
            def put(vid, *vals):
                if proto >= 12:
                    self._xfer(dev, [0x07, ch, vid, *vals])
                else:
                    legacy = {1: {1: 0x09, 2: 0x0A}, 2: {1: 0x80, 2: 0x81, 3: 0x82, 4: 0x83}}.get(ch, {})
                    if vid in legacy:
                        self._xfer(dev, [0x07, legacy[vid], *vals])
            if s.get("mode") is not None:
                put(2, int(s["mode"]))
            if s.get("brightness") is not None:
                put(1, int(s["brightness"]))
            if s.get("speed") is not None and ch != 1:
                put(3, int(s["speed"]))
            if s.get("color") and ch != 1:
                import colorsys
                r, g, b = _rgb(s["color"])
                h, sat, _ = colorsys.rgb_to_hsv(r / 255, g / 255, b / 255)
                put(4, int(h * 255), int(sat * 255))
            if proto >= 12:
                self._xfer(dev, [0x09, ch])
            else:
                self._xfer(dev, [0x09])
            return self._light_get(dev, proto, info["kind"], ch)
        finally:
            dev.close()

    def paint(self, path, colors):
        raise Fail("VIA can't set per-key colors.")

    def stop(self):
        pass


# =============================================================================================================
# Razer, through the OpenRazer kernel driver (github.com/openrazer/openrazer)
# =============================================================================================================
# OpenRazer's kernel modules (razerkbd, razermouse, razeraccessory, razerkraken) expose every device as a folder
# in /sys/bus/hid/drivers/<module>/<0003:1532:PID.N>/ with one file per supported effect: writing bytes to
# matrix_effect_static sets that effect, matrix_custom_frame takes per-LED colors, and so on. Only the effects a
# device supports get a file, so we offer exactly those. Matrix sizes come from the OpenRazer daemon's hardware
# definitions and key positions from Polychromatic's device maps (both downloaded, read as data, never run).
# Razer keyboards can't be remapped in hardware, so this is lighting only.

# Linux (evdev) key codes -> (label, x, w, h) on a full-size ANSI board, in key units; y comes from the LED row
_EVDEV_GEO = {}
for _row in [
    [(1, "Esc", 0)] + [(59 + i, f"F{i + 1}", 2 + i) for i in range(4)] + [(63 + i, f"F{i + 5}", 6.5 + i) for i in range(4)]
    + [(67, "F9", 11), (68, "F10", 12), (87, "F11", 13), (88, "F12", 14), (99, "PrtSc", 15.25), (70, "ScrLk", 16.25),
       (119, "Pause", 17.25)],
    [(41, "`", 0)] + [(2 + i, "1234567890"[i], 1 + i) for i in range(10)]
    + [(12, "-", 11), (13, "=", 12), (14, "Bksp", 13, 2), (110, "Ins", 15.25), (102, "Home", 16.25), (104, "PgUp", 17.25),
       (69, "Num", 18.5), (98, "/", 19.5), (55, "*", 20.5), (74, "-", 21.5)],
    [(15, "Tab", 0, 1.5)] + [(16 + i, "QWERTYUIOP"[i], 1.5 + i) for i in range(10)]
    + [(26, "[", 11.5), (27, "]", 12.5), (43, "\\", 13.5, 1.5), (111, "Del", 15.25), (107, "End", 16.25),
       (109, "PgDn", 17.25), (71, "7", 18.5), (72, "8", 19.5), (73, "9", 20.5), (78, "+", 21.5, 1, 2)],
    [(58, "Caps", 0, 1.75)] + [(30 + i, "ASDFGHJKL"[i], 1.75 + i) for i in range(9)]
    + [(39, ";", 10.75), (40, "'", 11.75), (28, "Enter", 12.75, 2.25), (75, "4", 18.5), (76, "5", 19.5), (77, "6", 20.5)],
    [(42, "Shift", 0, 2.25)] + [(44 + i, "ZXCVBNM"[i], 2.25 + i) for i in range(7)]
    + [(51, ",", 9.25), (52, ".", 10.25), (53, "/", 11.25), (54, "Shift", 12.25, 2.75), (103, "↑", 16.25),
       (79, "1", 18.5), (80, "2", 19.5), (81, "3", 20.5), (96, "Ent", 21.5, 1, 2)],
    [(29, "Ctrl", 0, 1.25), (125, "Win", 1.25, 1.25), (56, "Alt", 2.5, 1.25), (57, "Space", 3.75, 6.25),
     (100, "Alt", 10, 1.25), (126, "Win", 11.25, 1.25), (127, "Menu", 12.5, 1.25), (97, "Ctrl", 13.75, 1.25),
     (105, "←", 15.25), (108, "↓", 16.25), (106, "→", 17.25), (82, "0", 18.5, 2), (83, ".", 20.5)],
]:
    for _k in _row:
        _EVDEV_GEO[_k[0]] = (_k[1], _k[2], _k[3] if len(_k) > 3 else 1, _k[4] if len(_k) > 4 else 1)
_EVDEV_GEO[86] = ("\\", 1.25, 1, 1)                  # ISO key next to left Shift
for _i in range(5):                                  # M1–M5 macro column (F13–F17) left of the main block
    _EVDEV_GEO[183 + _i] = (f"M{_i + 1}", -1.25, 1, 1)
_EVDEV_EXTRA = {113: "Mute", 114: "Vol−", 115: "Vol+", 163: "Next", 164: "Play", 165: "Prev", 166: "Stop",
                142: "Sleep", "FN": "Fn", "LOGO": "Logo"}


class Razer:
    MODULES = ("razerkbd", "razermouse", "razeraccessory", "razerkraken")
    HW_FILES = ("device_base", "keyboards", "mouse", "mouse_mat", "accessory", "headsets", "core", "monitor")
    # Default device maps by matrix size, for keyboards Polychromatic has no map of its own (Razer reuses these)
    DEFAULT_MAPS = {(6, 22): "cynosa_v2_en_US.json", (6, 18): "huntsman_te_en_US.json",
                    (5, 15): "huntsman_mini_en_US.json", (8, 22): "huntsman_v2_analog_en_GB.json"}
    # Mistakes in Polychromatic's maps: {file: {code: [col, row] or None to drop}}
    MAP_FIXES = {"blackwidow_m_keys.json": {"59": [3, 0], "57": [7, 5]},   # Space was filed under F1's code
                 "blackwidow_elite.json": {"114": None, "111": [15, 2]}}  # and Delete under Volume down
    OFF, STATIC, BREATH, SPECTRUM, WAVE_R, WAVE_L, REACTIVE, STARLIGHT, WHEEL_R, WHEEL_L, CUSTOM = range(11)

    def __init__(self):
        self.root = DATA / "tools/openrazer"
        self._defs = None
        self._lock = threading.Lock()

    @staticmethod
    def sysfs() -> Path:
        return Path(os.environ.get("KEYLOOM_RAZER_SYSFS") or "/sys/bus/hid/drivers")

    # data ---------------------------------------------------------------------------------------------------
    def ensure_data(self):
        with self._lock:
            hw, maps = self.root / "hardware", self.root / "devicemaps"
            if (hw / "keyboards.py").is_file() and (maps / "maps.json").is_file():
                return
            base = "https://raw.githubusercontent.com/openrazer/openrazer/HEAD/daemon/openrazer_daemon/hardware"
            files = {f"hardware/{n}.py": f"{base}/{n}.py" for n in self.HW_FILES}
            poly = "https://raw.githubusercontent.com/polychromatic/polychromatic/HEAD/data/devicemaps"
            index = _fetch(f"{poly}/maps.json")
            files.update({f"devicemaps/{s}": f"{poly}/{s}" for s in sorted({
                m["scancode"] for m in json.loads(index).values() if m.get("scancode")})})
            tmp = self.root.with_suffix(".part")
            import shutil
            shutil.rmtree(tmp, ignore_errors=True)
            for rel, url in files.items():
                (tmp / rel).parent.mkdir(parents=True, exist_ok=True)
                (tmp / rel).write_bytes(_fetch(url))
            (tmp / "devicemaps/maps.json").write_bytes(index)
            shutil.rmtree(self.root, ignore_errors=True)
            tmp.rename(self.root)

    def defs(self) -> dict:
        """{pid: {"dims": [rows, cols] | None, "wave": (dirs), "kind": "keyboard" | …}} from the daemon's classes."""
        if self._defs is not None:
            return self._defs
        import ast
        classes = {}
        for f in sorted((self.root / "hardware").glob("*.py")):
            try:
                tree = ast.parse(f.read_text())
            except (OSError, SyntaxError):
                continue
            for node in tree.body:
                if not isinstance(node, ast.ClassDef):
                    continue
                attrs = {}
                for st in node.body:
                    if isinstance(st, ast.Assign) and len(st.targets) == 1 and isinstance(st.targets[0], ast.Name):
                        try:
                            attrs[st.targets[0].id] = ast.literal_eval(st.value)
                        except ValueError:
                            pass
                classes[node.name] = ([b.id for b in node.bases if isinstance(b, ast.Name)], attrs, f.stem)

        def get(name, attr, depth=0):
            if name not in classes or depth > 20:
                return None
            bases, attrs, _ = classes[name]
            if attr in attrs:
                return attrs[attr]
            for b in bases:
                v = get(b, attr, depth + 1)
                if v is not None:
                    return v
            return None

        out = {}
        for name, (_, attrs, stem) in classes.items():
            pids = attrs.get("USB_PID")
            if pids is None:
                continue
            for pid in pids if isinstance(pids, (list, tuple)) else [pids]:
                dims = get(name, "MATRIX_DIMS") if get(name, "HAS_MATRIX") else None
                out[int(pid)] = {"dims": list(dims) if dims and dims[0] > 0 and dims[1] > 0 else None,
                                 "wave": tuple(get(name, "WAVE_DIRS") or (1, 2)), "kind": {
                                     "keyboards": "keyboard", "mouse": "mouse", "mouse_mat": "mouse mat",
                                     "headsets": "headset"}.get(stem, "accessory")}
        self._defs = out
        return out

    def _devmap(self, name: str, dims, kind) -> dict | None:
        """Polychromatic's {evdev code: [col, row]} for this device, or a standard one for its matrix size."""
        d = self.root / "devicemaps"
        try:
            maps = json.loads((d / "maps.json").read_text())
        except (OSError, ValueError):
            return None
        want = name.lower().replace("razer ", "").strip()
        pick = None
        for title, m in maps.items():
            base = title.lower().split(" (")[0].replace("razer ", "").strip()
            if base == want and m.get("scancode") and [m.get("rows"), m.get("cols")] == dims:
                pick = m["scancode"]
                break
        exact = pick is not None
        if pick is None and kind == "keyboard":
            pick = self.DEFAULT_MAPS.get(tuple(dims))
        try:
            m = json.loads((d / pick).read_text()) if pick else None
        except (OSError, ValueError):
            return None
        for code, pos in self.MAP_FIXES.get(pick, {}).items() if m else ():
            if pos is None:
                m.pop(code, None)
            else:
                m[code] = pos
        if m and not exact:              # a stand-in map: keep the standard keys, not that model's extras
            m = {k: v for k, v in m.items() if k == "FN" or k.isdigit() and int(k) in _EVDEV_GEO and int(k) < 128}
        return m

    # devices ------------------------------------------------------------------------------------------------
    def _dirs(self):
        import re
        for mod in self.MODULES:
            base = self.sysfs() / mod
            if not base.is_dir():
                continue
            for d in sorted(base.iterdir()):
                m = re.fullmatch(r"[0-9A-Fa-f]{4}:1532:([0-9A-Fa-f]{4})\.[0-9A-Fa-f]+", d.name)
                if m and any(d.glob("matrix_effect_*")):
                    yield d, int(m.group(1), 16)

    @staticmethod
    def _read(d: Path, name: str, default: str = "") -> str:
        try:
            return (d / name).read_text(errors="replace").strip()
        except OSError:
            return default

    def find(self):
        out, seen = [], set()
        for d, pid in self._dirs():
            seen.add(pid)
            name = self._read(d, "device_type") or f"Razer device {pid:04x}"
            dev = {"path": f"razer:{d.parent.name}/{d.name}", "link": "USB", "wired": True, "product": name,
                   "model_id": None, "model_name": name, "supported": True, "driver": "razer",
                   "usb_id": f"1532:{pid:04x}", "ok": True}
            effects = list(d.glob("matrix_effect_*"))
            if not all(os.access(f, os.W_OK) for f in effects):
                dev.update(ok=False, error="OpenRazer is installed, but its device files aren't writable by you. "
                                           "Add yourself to the plugdev group (sudo gpasswd -a $USER plugdev), "
                                           "then log out and back in.")
            out.append(dev)
        # Razer keyboards with no OpenRazer driver bound: say what to install instead of hiding them
        if not any((self.sysfs() / m).is_dir() for m in self.MODULES):
            pids = sorted({d["product_id"] for d in hid.enumerate() if d["vendor_id"] == 0x1532} - seen)
            if pids:
                try:
                    self.ensure_data()
                    kinds = {p: v["kind"] for p, v in self.defs().items()}
                except Exception:
                    kinds = {}
                for pid in pids:
                    if kinds.get(pid, "keyboard") not in ("keyboard", "mouse"):
                        continue
                    out.append({"path": f"razer:missing:{pid:04x}", "link": "USB", "wired": True,
                                "product": "Razer device", "model_id": None, "model_name": f"Razer {kinds.get(pid, 'keyboard')}",
                                "driver": "razer", "usb_id": f"1532:{pid:04x}", "ok": False,
                                "error": "Install the OpenRazer driver (openrazer-driver-dkms, or "
                                         "openrazer-meta on most distributions; see openrazer.github.io) "
                                         "and replug the keyboard."})
        return out

    def _dev(self, path: str) -> tuple[Path, int]:
        if not path.startswith("razer:") or path.startswith("razer:missing:"):
            raise Fail("Install the OpenRazer driver first.")
        d = self.sysfs() / path[len("razer:"):]
        if not d.is_dir():
            raise Fail("The device isn't connected any more (unplugged?).")
        return d, int(d.name.split(":")[2].split(".")[0], 16)

    def _info(self, d: Path, pid: int):
        try:
            self.ensure_data()
            info = self.defs().get(pid) or {}
        except Exception:
            info = {}
        return info.get("dims"), tuple(info.get("wave") or (1, 2)), info.get("kind", "keyboard")

    def _state(self, pid):
        return _load_state(f"razer-{pid:04x}.json", {"mode": self.SPECTRUM, "brightness": 100, "speed": 2,
                                                     "color": "00ff00", "random": False, "sleep": 0, "paint": {}})

    def _layout(self, name, dims, kind):
        rows, cols = dims
        keys = []
        m = self._devmap(name, dims, kind)
        if m:
            entries = []
            for code, (col, row) in m.items():
                c = int(code) if str(code).isdigit() else code
                if row < rows and col < cols:
                    entries.append((c not in _EVDEV_GEO, c, row, col))
            entries.sort(key=lambda e: (e[0], e[3], str(e[1])))   # keys we can place first, then the extras
            codes = {e[1] for e in entries}
            iso = 86 in codes
            frow = any(e[1] == 59 and e[2] == 0 for e in entries)
            used, placed = set(), []

            def free(x, w, row):
                return all(p[6] != row or x + w <= p[1] + 0.01 or p[1] + p[2] <= x + 0.01 for p in placed)

            for _, c, row, col in entries:
                if (row, col) in used:
                    continue                                  # Fn-layer media codes etc. share an LED with a key
                geo = _EVDEV_GEO.get(c)
                if c == "FN":                                 # Razer puts Fn where the right Win key would be
                    slot = [k for k in (126, 127) if k not in codes]
                    geo = ("Fn",) + _EVDEV_GEO[slot[0]][1:] if slot else None
                elif c == "LOGO":                             # the logo LED: a cell above the keyboard
                    used.add((row, col))
                    placed.append(("Logo", 10, 1, 1, col, row, -1.25))
                    continue
                if geo and iso:
                    geo = {42: ("Shift", 0, 1.25, 1), 43: ("#", 12.75, 1, 1), 28: ("Enter", 13.75, 1.25, 1)}.get(c, geo)
                if geo is None:                               # media / volume keys: above or beside their LED column
                    label = _EVDEV_EXTRA.get(c, str(c))
                    xs = sorted(p[1] for p in placed if p[4] == col and p[2] == 1)
                    left = [p for p in placed if p[6] == row and p[4] < col]
                    cands = ([xs[len(xs) // 2]] if xs else []) + \
                            ([max(left, key=lambda p: p[4])[1] + max(left, key=lambda p: p[4])[2]] if left else [])
                    x = next((x for x in cands if free(x, 1, row)), None)
                    if x is None:
                        continue                              # nowhere sensible to draw it
                    geo = (label, x, 1, 1)
                label, x, w, h = geo
                used.add((row, col))
                placed.append((label, x, w, h, col, row, row))
            for label, x, w, h, col, row, y in placed:          # y: drawn row (LED row, or above the board)
                y += 0.25 if frow and y > 0 else 0
                keys.append(_key(f"r{row}c{col}", label, row * cols + col, x * U, y * U, w * U - 4, h * U - 4))
        else:                                                 # no map: the LED grid as it is
            for r in range(rows):
                for c in range(cols):
                    keys.append(_key(f"r{r}c{c}", "", r * cols + c, c * U, r * U, U - 4, U - 4))
        if keys:                                              # start at 0,0 (60% boards have no F-row etc.)
            x0, y0 = min(k["x"] for k in keys), min(k["y"] for k in keys)
            for k in keys:
                k["x"] -= x0
                k["y"] -= y0
        return keys

    def _modes(self, d: Path, can_paint):
        has = lambda e: (d / f"matrix_effect_{e}").exists()
        modes = []
        add = lambda i, label, color=False, speed=False, random=False: modes.append(
            {"id": i, "label": label, "color": color, "speed": speed, "brightness": i != self.OFF, "random": random})
        if has("none"):
            add(self.OFF, "Off")
        if has("static"):
            add(self.STATIC, "Static", color=True)
        if has("breath"):
            add(self.BREATH, "Breathing", color=True, random=True)
        if has("spectrum"):
            add(self.SPECTRUM, "Spectrum cycling")
        if has("wave"):
            add(self.WAVE_R, "Wave →")
            add(self.WAVE_L, "Wave ←")
        if has("reactive"):
            add(self.REACTIVE, "Reactive", color=True, speed=True)
        if has("starlight"):
            add(self.STARLIGHT, "Starlight", color=True, speed=True, random=True)
        if has("wheel"):
            add(self.WHEEL_R, "Wheel ↻")
            add(self.WHEEL_L, "Wheel ↺")
        if can_paint:
            add(self.CUSTOM, "Custom (per key)")
        return modes

    def open(self, path):
        d, pid = self._dev(path)
        name = self._read(d, "device_type") or f"Razer device {pid:04x}"
        dims, _, kind = self._info(d, pid)
        can_paint = bool(dims) and (d / "matrix_custom_frame").exists() and (d / "matrix_effect_custom").exists()
        keys = self._layout(name, dims, kind) if dims else []
        st = self._state(pid)
        b = self._read(d, "matrix_brightness")
        if b.isdigit():
            st["brightness"] = round(int(b) * 100 / 255)
        modes = self._modes(d, can_paint)
        lighting = {"modes": modes, "brightness_max": 100 if (d / "matrix_brightness").exists() else 0,
                    "speed_max": 3, "speed_min": 1, "has_random": True, "has_sleep": False,
                    "state": {k: st[k] for k in ("mode", "brightness", "speed", "color", "random", "sleep")},
                    "custom_mode": self.CUSTOM if can_paint else None, "paint_colors": st["paint"]} if modes else None
        firmware = self._read(d, "firmware_version")
        return {"driver": "razer", "driver_label": "Razer (OpenRazer driver)" + (f", firmware {firmware}" if firmware else ""),
                "keyboard": _keyboard_model(name, keys),
                "slots": [], "profiles": [], "actions": {"actions": [], "knob_actions": [], "macros": []},
                "lighting": lighting, "paint": can_paint,
                "keys_note": "Razer keyboards can't remap keys in hardware.",
                "lighting_note": "Pick Custom (per key) to paint keys one by one: click keys with a color selected, "
                                 "then press Write colors." if can_paint else ""}

    def _write(self, d: Path, name: str, data: bytes):
        try:
            with open(d / name, "wb", buffering=0) as f:     # one write() call: the driver parses it as one command
                f.write(data)
        except PermissionError as e:
            raise Fail("Can't write to OpenRazer's device files: add yourself to the plugdev group "
                       "(sudo gpasswd -a $USER plugdev), then log out and back in.") from e
        except OSError as e:
            raise Fail(f"The device rejected {name} ({e.strerror or e}).") from e

    def _frame(self, st, dims) -> bytes:
        rows, cols = dims
        out = bytearray()
        for r in range(rows):
            out += bytes([r, 0, cols - 1])
            for c in range(cols):
                out += bytes(_rgb(st["paint"].get(str(r * cols + c), "000000")))
        return bytes(out)

    def _apply(self, d, pid, st):
        mode, rgb = int(st["mode"]), bytes(_rgb(st["color"]))
        rate = 4 - max(1, min(3, int(st["speed"])))               # the driver's 1 is fastest / shortest
        if mode == self.OFF:
            self._write(d, "matrix_effect_none", b"1")
        elif mode == self.STATIC:
            self._write(d, "matrix_effect_static", rgb)
        elif mode == self.BREATH:
            self._write(d, "matrix_effect_breath", b"1" if st["random"] else rgb)
        elif mode == self.SPECTRUM:
            self._write(d, "matrix_effect_spectrum", b"1")
        elif mode in (self.WAVE_R, self.WAVE_L):              # (right, left): (1, 2) on most, (0, 1) on some
            wave = self._info(d, pid)[1]
            self._write(d, "matrix_effect_wave", str(wave[0] if mode == self.WAVE_R else wave[-1]).encode())
        elif mode == self.REACTIVE:
            self._write(d, "matrix_effect_reactive", bytes([rate]) + rgb)
        elif mode == self.STARLIGHT:
            self._write(d, "matrix_effect_starlight", bytes([rate]) + (b"" if st["random"] else rgb))
        elif mode in (self.WHEEL_R, self.WHEEL_L):
            self._write(d, "matrix_effect_wheel", b"1" if mode == self.WHEEL_R else b"2")
        elif mode == self.CUSTOM:
            dims = self._info(d, pid)[0]
            if not dims:
                raise Fail("Keyloom doesn't know this device's LED matrix size.")
            self._write(d, "matrix_custom_frame", self._frame(st, dims))
            self._write(d, "matrix_effect_custom", b"1")
        if mode != self.OFF and (d / "matrix_brightness").exists():
            self._write(d, "matrix_brightness", str(round(int(st["brightness"]) * 255 / 100)).encode())

    def bind(self, path, slot, key, binding):
        raise Fail("Razer keyboards can't remap keys in hardware.")

    def light(self, path, s):
        d, pid = self._dev(path)
        st = self._state(pid)
        for k in ("mode", "brightness", "speed", "color", "random"):
            if k in s and s[k] is not None:
                st[k] = s[k]
        self._apply(d, pid, st)
        _save_state(f"razer-{pid:04x}.json", st)
        return {k: st[k] for k in ("mode", "brightness", "speed", "color", "random", "sleep")}

    def paint(self, path, colors):
        d, pid = self._dev(path)
        st = self._state(pid)
        st["paint"] = {str(k): v for k, v in colors.items()}
        st["mode"] = self.CUSTOM
        self._apply(d, pid, st)
        _save_state(f"razer-{pid:04x}.json", st)

    def stop(self):
        pass


# =============================================================================================================
# Logitech, through Solaar (pwr-solaar.github.io/Solaar)
# =============================================================================================================
# Solaar speaks Logitech's HID++ protocol for receivers (Unifying, Bolt, Lightspeed), Bluetooth and wired devices.
# Its library needs pyudev, PyYAML and more, so it isn't something we can download and run: the user installs
# Solaar from their distribution, and solaar_helper.py runs with that installation's Python. Settings (DPI, scroll
# wheel, Fn swap, backlight, key diversion, ...) are shown generically; LED zone effects become the Lighting tab.

class Logitech:
    HELPER = Path(__file__).resolve().parent / "solaar_helper.py"
    SPEED_STEPS = 10

    def __init__(self):
        self._dumps: dict[str, dict] = {}
        self._list: tuple[tuple, float, list] | None = None   # (sysfs key, time, devices)
        self._lock = threading.Lock()

    # Solaar -------------------------------------------------------------------------------------------------
    @staticmethod
    def solaar():
        """(python, lib dir or None) of the installed Solaar, or None."""
        import shutil
        exe = shutil.which("solaar")
        if not exe:
            return None
        try:
            first = Path(exe).read_text(errors="replace").splitlines()[0]
        except (OSError, IndexError):
            first = ""
        py = None
        if first.startswith("#!"):
            parts = first[2:].split()
            if parts and parts[0].endswith("/env") and len(parts) > 1:
                py = shutil.which(parts[1])
            elif parts:
                py = parts[0]
        py = py or shutil.which("python3")
        root = Path(os.path.realpath(exe)).parent.parent         # what bin/solaar's init_paths() looks at
        lib = next((str(d) for d in (root / "lib", root / "share/solaar/lib") if (d / "solaar/__init__.py").is_file()),
                   None)
        return py, lib

    def _run(self, *args, timeout=40):
        import subprocess
        s = self.solaar()
        if s is None:
            raise Fail("Solaar isn't installed. Install it from your distribution (the package is usually called "
                       "solaar), then press Refresh.")
        py, lib = s
        env = dict(os.environ)
        if lib:
            env["KEYLOOM_SOLAAR_LIB"] = lib
        try:
            r = subprocess.run([py, str(self.HELPER), *args], capture_output=True, text=True, timeout=timeout, env=env)
        except subprocess.TimeoutExpired as e:
            raise Fail("Solaar didn't answer in time (is the device asleep?).") from e
        line = next((ln for ln in reversed(r.stdout.splitlines()) if ln.startswith("{")), None)
        if line is None:
            err = (r.stderr.strip().splitlines() or ["no output"])[-1]
            raise Fail(f"Solaar failed: {err}")
        reply = json.loads(line)
        if not reply.get("ok"):
            raise Fail(reply.get("error") or "Solaar failed.")
        return reply["result"]

    # devices ------------------------------------------------------------------------------------------------
    @staticmethod
    def _sysfs():
        """Logitech HID devices the kernel sees: [(name, driver, pid)]. Cheap, used to decide when to ask Solaar."""
        import re
        out = []
        for d in sorted(Path("/sys/bus/hid/devices").glob("*:046D:*")):
            m = re.fullmatch(r"[0-9A-F]{4}:046D:([0-9A-F]{4})\.[0-9A-F]+", d.name)
            if not m:
                continue
            try:
                uevent = (d / "uevent").read_text()
            except OSError:
                continue
            name = next((ln[9:] for ln in uevent.splitlines() if ln.startswith("HID_NAME=")), "").strip()
            drv = os.path.basename(os.path.realpath(d / "driver")) if (d / "driver").exists() else ""
            out.append((name, drv, m.group(1).lower()))
        return out

    def find(self):
        seen = self._sysfs()
        hidpp = [x for x in seen if x[1] in ("logitech-hidpp-device", "logitech-djreceiver", "logitech-djdevice")]
        if not seen:
            return []
        if self.solaar() is None:
            names = sorted({n for n, drv, _ in hidpp if drv != "logitech-djreceiver"} or
                           ({"Logitech receiver"} if hidpp else set()))
            return [{"path": f"logitech:missing:{i}", "link": "USB", "wired": True, "product": n, "model_id": None,
                     "model_name": n if n.startswith("Logitech") else f"Logitech {n}", "driver": "logitech",
                     "usb_id": None, "ok": False,
                     "error": "Install Solaar from your distribution (usually the package solaar) to configure "
                              "Logitech devices, then press Refresh."} for i, n in enumerate(names)]
        key = tuple(seen)
        with self._lock:
            if self._list and self._list[0] == key and time.time() - self._list[1] < 60:
                found = self._list[2]
            else:
                found = self._run("list", timeout=30)
                self._list = (key, time.time(), found)
        out = []
        for d in found:
            name = d["name"] if d["name"].lower().startswith("logitech") else f"Logitech {d['name']}"
            dev = {"path": f"logitech:{d['ident']}", "link": "USB", "wired": True, "product": name,
                   "model_id": None, "model_name": name, "supported": True, "driver": "logitech",
                   "usb_id": f"046d:{d['wpid'].lower()}" if d.get("wpid") else None, "ok": bool(d["online"])}
            if not d["online"]:
                dev["error"] = "Not answering: switch it on or move it to wake it up, then press Refresh."
            out.append(dev)
        return out

    def _ident(self, path):
        if not path.startswith("logitech:") or path.startswith("logitech:missing:"):
            raise Fail("Install Solaar first.")
        return path[len("logitech:"):]

    # lighting -----------------------------------------------------------------------------------------------
    def _effects(self, dump):
        """Effects every zone offers, in the first zone's order: {id: effect}."""
        zones = dump.get("zones") or []
        if not zones:
            return {}
        first = {e["id"]: e for e in zones[0]["effects"]}
        return {i: e for i, e in first.items() if all(any(x["id"] == i for x in z["effects"]) for z in zones[1:])} \
            or first

    def _st_name(self, ident):
        import re
        return f"logitech-{re.sub(r'[^A-Za-z0-9_-]', '_', ident)}.json"

    def _state(self, ident, dump):
        z = (dump.get("zones") or [{}])[0].get("value") or {}
        effects = self._effects(dump)
        st = _load_state(self._st_name(ident), {
            "mode": z.get("ID", next(iter(effects), 0)), "brightness": z.get("intensity", 100) or 100,
            "speed": 5, "color": f"{z.get('color', 0xffffff):06x}", "random": False, "sleep": 0})
        if "ID" in z:                       # the device knows best what it's showing now
            st["mode"] = z["ID"]
            if "color" in z:
                st["color"] = f"{z['color']:06x}"
        return st

    def _effect_value(self, eff, st):
        """Keyloom's mode / color / speed / brightness -> one zone's LED effect value."""
        p, defaults, ranges = eff["params"], eff.get("defaults", {}), eff.get("ranges", {})
        s = max(1, min(self.SPEED_STEPS, int(st["speed"])))
        v = {"ID": eff["id"]}
        for name in p:
            if name == "color":
                v["color"] = int(st["color"].lstrip("#"), 16) & 0xFFFFFF
            elif name == "speed":
                v["speed"] = round(s * 255 / self.SPEED_STEPS)
            elif name == "period":                      # shorter period = faster
                lo, hi = ranges.get("period") or (1000, 20000)
                lo, hi = (max(lo, 1000), min(hi, 10000)) if hi > 1000 else (lo, hi)
                v["period"] = round(hi - (s - 1) * (hi - lo) / (self.SPEED_STEPS - 1))
            elif name == "intensity":
                v["intensity"] = max(1, min(100, int(st["brightness"])))
            elif name == "saturation":
                v["saturation"] = 255
            else:                                       # ramp, form, direction: the effect's own defaults
                v[name] = defaults.get(name, 0)
        return v

    def _lighting(self, ident, dump):
        effects = self._effects(dump)
        if not effects:
            return None
        st = self._state(ident, dump)
        modes = [{"id": i, "label": e["label"], "color": "color" in e["params"],
                  "speed": "speed" in e["params"] or "period" in e["params"],
                  "brightness": "intensity" in e["params"], "random": False} for i, e in effects.items()]
        return {"modes": modes, "brightness_max": 100, "speed_max": self.SPEED_STEPS, "speed_min": 1,
                "has_random": False, "has_sleep": False,
                "state": {k: st[k] for k in ("mode", "brightness", "speed", "color", "random", "sleep")},
                "custom_mode": None, "paint_colors": {}}

    # calls --------------------------------------------------------------------------------------------------
    def open(self, path):
        ident = self._ident(path)
        dump = self._run("dump", ident)
        self._dumps[ident] = dump
        zones = len(dump.get("zones") or [])
        name = dump["name"] if dump["name"].lower().startswith("logitech") else f"Logitech {dump['name']}"
        return {"driver": "logitech", "driver_label": "Logitech (Solaar)", "keyboard": _keyboard_model(name, []),
                "slots": [], "profiles": [], "actions": {"actions": [], "knob_actions": [], "macros": []},
                "lighting": self._lighting(ident, dump), "paint": False, "settings": dump["settings"],
                "keys_note": "", "lighting_note": (f"Effects go to all {zones} lighting zones. " if zones > 1 else "")
                + "Keyloom turns on Solaar's LED control to set them."}

    def bind(self, path, slot, key, binding):
        raise Fail("Change Logitech key and button settings on the Settings tab.")

    def light(self, path, s):
        ident = self._ident(path)
        dump = self._dumps.get(ident) or self._run("dump", ident)
        st = self._state(ident, dump)
        for k in ("mode", "brightness", "speed", "color"):
            if k in s and s[k] is not None:
                st[k] = s[k]
        ops = []
        ctrl = dump.get("control")
        if ctrl and not next((x.get("value") for x in dump["settings"] if x["name"] == ctrl), False):
            ops.append([ctrl, None, True])                 # Solaar ignores zone effects while LED control is off
            for x in dump["settings"]:
                if x["name"] == ctrl:
                    x["value"] = True
        for z in dump.get("zones") or []:
            eff = next((e for e in z["effects"] if e["id"] == int(st["mode"])), None)
            if eff:
                z["value"] = self._effect_value(eff, st)
                ops.append([z["name"], None, z["value"]])
        if ops:
            self._run("set", ident, json.dumps(ops))
        _save_state(self._st_name(ident), st)
        return {k: st[k] for k in ("mode", "brightness", "speed", "color", "random", "sleep")}

    def paint(self, path, colors):
        raise Fail("Per-key colors aren't supported for Logitech devices yet.")

    def setting(self, path, name, key, value):
        ident = self._ident(path)
        self._run("set", ident, json.dumps([[name, key, value]]))
        dump = self._dumps.get(ident)
        for x in (dump or {}).get("settings", []):
            if x["name"] == name:
                if key is None:
                    x["value"] = value
                else:
                    for k in x.get("keys", []):
                        if k["key"] == key:
                            k["value"] = value
        return True

    def stop(self):
        pass


DRIVERS = {"redragon": Redragon(), "rk": RK(), "via": VIA(), "razer": Razer(), "logitech": Logitech()}
_BY_PATH: dict[str, str] = {}


def _demo() -> list[dict]:
    """KEYLOOM_DEMO="rk:258a:0102,redragon": show these keyboards without hardware (writes go nowhere)."""
    out = []
    for item in filter(None, os.environ.get("KEYLOOM_DEMO", "").split(",")):
        if item.startswith("rk:"):
            rk = DRIVERS["rk"]
            rk.ensure_data()
            _, v, p = item.split(":")
            cfg = rk.config(int(v, 16), int(p, 16)) or {}
            out.append({"path": f"demo:{item}", "link": "USB", "wired": True, "product": "", "ok": True,
                        "model_id": None, "model_name": f"{cfg.get('name', 'RK')} (demo)", "supported": True,
                        "driver": "rk", "usb_id": f"{v}:{p}"})
        elif item == "redragon":
            out.append({"path": "demo:redragon", "link": "USB", "wired": True, "product": "", "ok": True,
                        "model_id": None, "model_name": "Redragon Antonium Pro 108 (demo)", "supported": True,
                        "driver": "redragon", "usb_id": "258a:010c"})
    return out


def find_all() -> list[dict]:
    out = _demo()
    for d in out:
        _BY_PATH[d["path"]] = d["driver"]
    for name, drv in DRIVERS.items():
        try:
            found = drv.find()
        except Exception as e:                       # one broken driver mustn't hide the other keyboards
            import sys
            print(f"driver {name}: {e!r}", file=sys.stderr)
            continue
        for d in found:
            _BY_PATH[d["path"]] = name
        out += found
    return out


def driver_for(path: str):
    name = _BY_PATH.get(path)
    if name is None:
        find_all()
        name = _BY_PATH.get(path)
    if name is None:
        raise Fail("The keyboard isn't connected any more (unplugged?).")
    return DRIVERS[name]


def stop_all():
    for d in DRIVERS.values():
        try:
            d.stop()
        except Exception:
            pass
