"""Keyloom <-> Solaar (Logitech HID++ devices). Runs with the Python of the user's own Solaar installation, so it
uses that Solaar's library and udev rules; Keyloom never bundles or patches Solaar.

    solaar_helper.py list                 -> [{ident, name, codename, kind, wpid, serial, online}]
    solaar_helper.py dump IDENT           -> {name, kind, wpid, serial, settings: [...], zones: [...], control}
    solaar_helper.py set IDENT JSON       -> applies [[setting, key or null, value], ...] like `solaar config`

Writes go through solaar.cli.config.run, the code behind `solaar config DEVICE SETTING VALUE`: a running Solaar
window gets told about the change and Solaar's saved configuration stays in step. Output: one JSON line on stdout
({"ok": true, "result": ...} or {"ok": false, "error": "..."}); anything Solaar prints goes to stderr.
"""
import argparse
import json
import os
import sys

if os.environ.get("KEYLOOM_SOLAAR_LIB"):
    sys.path.insert(0, os.environ["KEYLOOM_SOLAAR_LIB"])
_OUT = sys.stdout
sys.stdout = sys.stderr


def emit(obj):
    _OUT.write(json.dumps(obj, ensure_ascii=False) + "\n")
    _OUT.flush()


def receivers():
    from solaar.cli import _receivers_and_devices
    return list(_receivers_and_devices())


def devices(recs):
    for r in recs:
        if r.isDevice:                      # wired or Bluetooth device, talked to directly
            yield r
        else:                               # a receiver: its paired devices
            for dev in r:
                if dev is not None:
                    yield dev


def ident(dev) -> str:
    serial = (dev.serial or "").strip()
    return serial if serial and serial != "?" else (dev.codename or dev.name or "").strip()


def find(recs, name):
    from solaar.cli import _find_device
    if not recs:
        raise RuntimeError("No Logitech receiver or device found.")
    for dev in _find_device(recs, name.lower()):
        if dev.ping():
            return dev
    raise RuntimeError("The device isn't answering: switch it on or move it, then try again.")


def cmd_list(_args):
    out = []
    for dev in devices(receivers()):
        try:
            online = bool(dev.ping())
        except Exception:
            online = False
        out.append({"ident": ident(dev), "name": str(dev.name or dev.codename or "Logitech device"),
                    "codename": str(dev.codename or ""), "kind": str(dev.kind or ""),
                    "wpid": str(getattr(dev, "wpid", "") or getattr(dev, "product_id", "") or ""),
                    "serial": str(dev.serial or ""), "online": online})
    return out


# --- settings -> JSON ----------------------------------------------------------------------------------------

def _label(x) -> str:
    return str(x).replace("_", " ")


def _choices(chs):
    return [{"id": int(c), "label": _label(c)} for c in chs]


def _is_range(x):
    return hasattr(x, "min") and hasattr(x, "max") and not isinstance(x, (list, tuple))


def _zone(s, v):
    from logitech_receiver.hidpp20 import LEDEffects
    ids = []
    for f in getattr(s, "possible_fields", []) or []:
        if f.get("name") == "ID":
            ids = list(f.get("choices") or [])
    effects = []
    for e in ids:
        entry = LEDEffects.get(int(e))
        if not entry:
            continue
        effects.append({"id": int(e), "label": _label(entry[0]),
                        "params": [str(p) for p in entry[1]],
                        "defaults": {str(k): int(x) for k, x in (entry[2] if len(entry) > 2 else {}).items()},
                        "ranges": {str(k): list(x) for k, x in (entry[3] if len(entry) > 3 else {}).items()}})
    value = {}
    if v is not None:
        for k, x in vars(v).items():
            if isinstance(x, int):
                value[k] = int(x)
    return {"name": s.name, "label": _label(s.label), "effects": effects, "value": value}


def dump_setting(s):
    from logitech_receiver.settings import Kind
    d = {"name": s.name, "label": _label(s.label), "description": str(s.description or "").replace("\n", " ")}
    try:
        v = s.read(cached=False)
    except Exception as e:
        print(f"{s.name}: {e!r}")
        v = None
    d["unreadable"] = v is None
    k = s.kind
    if k == Kind.TOGGLE:
        d.update(kind="toggle", value=None if v is None else bool(v))
    elif k == Kind.CHOICE:
        d.update(kind="choice", choices=_choices(s.choices or []), value=None if v is None else int(v))
    elif k == Kind.RANGE:
        lo, hi = s.range
        d.update(kind="range", min=int(lo), max=int(hi), value=None if v is None else int(v))
    elif k == Kind.MAP_CHOICE:
        keys = []
        for key, chs in (s.choices or {}).items():
            cur = (v or {}).get(int(key))
            item = {"key": int(key), "label": _label(key), "value": None if cur is None else int(cur)}
            if _is_range(chs):
                item.update(min=int(chs.min), max=int(chs.max), choices=[])
            else:
                item["choices"] = _choices(chs)
            keys.append(item)
        d.update(kind="map", keys=keys)
    elif k == Kind.MULTIPLE_TOGGLE:
        opts = getattr(s._validator, "options", None) or []
        d.update(kind="toggles", keys=[{"key": int(o), "label": _label(o),
                                        "value": bool((v or {}).get(str(int(o)), False))} for o in opts])
    else:
        try:
            text = s.val_to_string(v) if v is not None else ""
        except Exception:
            text = str(v)
        d.update(kind="other", text=text)
    return d


def cmd_dump(args):
    dev = find(receivers(), args.ident)
    settings, zones, control = [], [], None
    for s in dev.settings or []:
        if not getattr(s, "display", True):
            continue
        if s.name.startswith(("led_zone_", "rgb_zone_")):
            try:
                zones.append(_zone(s, s.read(cached=False)))
            except Exception as e:
                print(f"{s.name}: {e!r}")
            continue
        if s.name in ("led_control", "rgb_control"):
            control = s.name
        settings.append(dump_setting(s))
    return {"ident": ident(dev), "name": str(dev.name or dev.codename), "kind": str(dev.kind or ""),
            "wpid": str(getattr(dev, "wpid", "") or ""), "serial": str(dev.serial or ""),
            "settings": settings, "zones": zones, "control": control}


# --- writes --------------------------------------------------------------------------------------------------

def _arg(s, key, value):
    """Typed JSON value -> the strings `solaar config` takes on its command line."""
    from logitech_receiver.settings import Kind
    k = s.kind
    if k == Kind.TOGGLE or k == Kind.MULTIPLE_TOGGLE:
        val = "true" if value else "false"
    elif k == Kind.CHOICE:
        val = next((str(c) for c in s.choices if int(c) == int(value)), str(value))
    elif k == Kind.MAP_CHOICE:
        chs = next((c for kk, c in s.choices.items() if int(kk) == int(key)), None)
        val = str(value) if chs is None or _is_range(chs) else next(
            (str(c) for c in chs if int(c) == int(value)), str(value))
    elif k == Kind.HETERO:                  # LED zone effect: {"ID": 1, "color": 16711680, ...}
        val = "!LEDEffectSetting {" + ", ".join(f"{n}: {int(x)}" for n, x in value.items()) + "}"
    else:
        val = str(int(value))
    return (None if key is None else str(int(key))), val


def cmd_set(args):
    from solaar.cli import _find_device
    from solaar.cli import _find_receiver
    from solaar.cli import config
    recs = receivers()
    dev = find(recs, args.ident)
    by_name = {s.name: s for s in dev.settings or []}
    for name, key, value in json.loads(args.ops):
        s = by_name.get(name)
        if s is None:
            raise RuntimeError(f"This device has no setting {name!r}.")
        k, val = _arg(s, key, value)
        ns = argparse.Namespace(device=args.ident, setting=name, value_key=val if k is None else k,
                                extra_subkey=None if k is None else val, extra2=None)
        config.run(recs, ns, _find_receiver, _find_device)
    return True


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("list")
    p = sub.add_parser("dump")
    p.add_argument("ident")
    p = sub.add_parser("set")
    p.add_argument("ident")
    p.add_argument("ops")
    args = ap.parse_args()
    try:
        emit({"ok": True, "result": {"list": cmd_list, "dump": cmd_dump, "set": cmd_set}[args.cmd](args)})
    except ImportError as e:
        emit({"ok": False, "error": f"Solaar's library couldn't be loaded ({e}). Is Solaar installed?"})
    except Exception as e:
        emit({"ok": False, "error": str(e) or e.__class__.__name__})


if __name__ == "__main__":
    main()
