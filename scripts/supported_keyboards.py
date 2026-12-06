#!/usr/bin/env python3
"""Build SUPPORTED_KEYBOARDS.md: every keyboard Keyloom's drivers know, from the same data the drivers use.

  GK6X / Skyloong   vendor model list (Keyloom's data folder, else pixeltris/GK6X on GitHub)
  Royal Kludge      Rangoli keyboard configs (Keyloom's data folder, else rnayabed/rangoli on GitHub)
  Redragon          the models built into bridge/shim/drivers.py
  QMK / VIA         the-via/keyboards definitions, limited to the ones usevia.app publishes (supported_kbs.json)
  Razer             the OpenRazer daemon's hardware definitions (openrazer/openrazer on GitHub)
  Logitech          the devices Solaar names in its descriptor table (pwr-Solaar/Solaar on GitHub)

Usage: scripts/supported_keyboards.py [-o FILE]    (default: SUPPORTED_KEYBOARDS.md in the repo root)
"""
import argparse
import datetime
import io
import json
import os
import re
import sys
import tarfile
import urllib.request
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
DATA = Path(os.environ.get("KEYLOOM_HOME") or Path.home() / ".local/share/keyloom")
UA = {"User-Agent": "keyloom"}


def fetch(url: str) -> bytes:
    print(f"  downloading {url}", file=sys.stderr)
    with urllib.request.urlopen(urllib.request.Request(url, headers=UA), timeout=120) as r:
        return r.read()


def tar_members(url: str, keep):
    """(path inside the repo, bytes) for every file of a GitHub tarball that keep(path) accepts."""
    with tarfile.open(fileobj=io.BytesIO(fetch(url)), mode="r:gz") as t:
        for m in t:
            if m.isfile():
                path = m.name.split("/", 1)[-1]
                if keep(path):
                    yield path, t.extractfile(m).read()


def loads(b) -> dict | list:
    if isinstance(b, bytes):
        try:
            b = b.decode("utf-8-sig")
        except UnicodeDecodeError:  # a few vendor files are GBK (Rangoli's c6.json)
            b = b.decode("gbk", "replace")
    return json.loads(b)


def to_int(v) -> int:
    return int(v, 0) if isinstance(v, str) else int(v)


# --- GK6X ---------------------------------------------------------------------------------------------------
def gk6x():
    f = DATA / "vendor/device/modellist.json"
    if f.is_file():
        models, src = loads(f.read_bytes()), "official GK6X data in Keyloom's data folder"
    else:
        models = loads(fetch("https://raw.githubusercontent.com/pixeltris/GK6X/master/Build/Data/device/modellist.json"))
        src = "pixeltris/GK6X"
    rows = {}
    for m in models:
        name = (m.get("Name") or "").strip()
        if name:
            rows[(name.lower(), m.get("ModelID"))] = (name, str(m.get("ModelID", "")), m.get("FWID", ""))
    return sorted(rows.values(), key=lambda r: r[0].lower()), src


# --- Royal Kludge -------------------------------------------------------------------------------------------
def rk():
    local = DATA / "tools/rangoli/keyboards"
    if local.is_dir():
        files = [(str(p.relative_to(local)), p.read_bytes()) for p in local.glob("*/configs/*.json")]
        src = "Rangoli data in Keyloom's data folder"
    else:
        files = list(tar_members("https://codeload.github.com/rnayabed/rangoli/tar.gz/HEAD",
                                 lambda p: re.fullmatch(r"keyboards/[0-9a-f]+/configs/[^/]+\.json", p)))
        files = [(p.split("/", 1)[1], b) for p, b in files]
        src = "rnayabed/rangoli"
    rows = []
    for path, blob in files:
        vid = path.split("/")[0]
        try:
            c = loads(blob)
        except ValueError:
            continue
        pid = str(c.get("pid") or Path(path).stem)
        yes = lambda k: "yes" if c.get(k, True) else "no"
        rows.append((c.get("name") or f"RK {pid}", f"{int(vid, 16):04x}:{int(pid, 16):04x}",
                     yes("keyMapEnabled"), yes("lightEnabled"), "yes" if c.get("rgb") else "no"))
    return sorted(rows, key=lambda r: r[0].lower()), src


# --- Redragon -----------------------------------------------------------------------------------------------
def redragon():
    text = (REPO / "bridge/shim/drivers.py").read_text()
    cls = re.search(r"^class Redragon\b.*?(?=^class )", text, re.S | re.M).group(0)
    ids = re.findall(r"\(0x([0-9A-Fa-f]{4}),\s*0x([0-9A-Fa-f]{4})\)", cls)
    names = sorted(set(re.findall(r'"model_name":\s*"([^"]+)"', cls)))
    usb = ", ".join(sorted({f"{v.lower()}:{p.lower()}" for v, p in ids})) or "258a:010c"
    return [(n, usb) for n in names], "bridge/shim/drivers.py"


# --- QMK / VIA ----------------------------------------------------------------------------------------------
def via():
    published = loads(fetch("https://usevia.app/definitions/supported_kbs.json"))["vendorProductIds"]
    published = {v: set(published.get(v, [])) for v in ("v3", "v2")}
    found = {}
    for path, blob in tar_members("https://codeload.github.com/the-via/keyboards/tar.gz/HEAD",
                                  lambda p: p.endswith(".json") and p.split("/")[0] in ("v3", "src")):
        ver = "v3" if path.startswith("v3/") else "v2"
        try:
            d = loads(blob)
            vid, pid = to_int(d["vendorId"]), to_int(d["productId"])
        except (ValueError, KeyError, TypeError, AttributeError):
            continue
        vp = (vid << 16) | pid
        if vp not in published[ver] or (vp in found and found[vp][3] == "v3"):
            continue
        maker = path.split("/")[1] if path.count("/") >= 2 else ""
        name = d.get("name") if isinstance(d.get("name"), str) and d["name"].strip() else Path(path).stem
        found[vp] = (name.strip(), f"{vid:04x}:{pid:04x}", maker, ver)
    return sorted(found.values(), key=lambda r: (r[0].lower(), r[1])), "the-via/keyboards + usevia.app"


# --- Razer (OpenRazer) ----------------------------------------------------------------------------------------
RAZER_FILES = {"keyboards": "Keyboard", "mouse": "Mouse", "mouse_mat": "Mouse mat", "accessory": "Accessory",
               "headsets": "Headset", "core": "Accessory", "monitor": "Monitor", "device_base": ""}


def razer():
    import ast
    base = "https://raw.githubusercontent.com/openrazer/openrazer/HEAD/daemon/openrazer_daemon/hardware"
    classes = {}
    for stem in RAZER_FILES:
        local = DATA / f"tools/openrazer/hardware/{stem}.py"
        src = local.read_bytes() if local.is_file() else fetch(f"{base}/{stem}.py")
        for node in ast.parse(src).body:
            if isinstance(node, ast.ClassDef):
                attrs = {}
                for st in node.body:
                    if isinstance(st, ast.Assign) and len(st.targets) == 1 and isinstance(st.targets[0], ast.Name):
                        try:
                            attrs[st.targets[0].id] = ast.literal_eval(st.value)
                        except ValueError:
                            pass
                classes[node.name] = ([b.id for b in node.bases if isinstance(b, ast.Name)], attrs, stem,
                                      ast.get_docstring(node) or "")

    def get(name, attr, depth=0):
        if name not in classes or depth > 20:
            return None
        bases, attrs, _, _ = classes[name]
        if attr in attrs:
            return attrs[attr]
        return next((v for b in bases if (v := get(b, attr, depth + 1)) is not None), None)

    rows = {}
    for name, (_, attrs, stem, doc) in classes.items():
        pids = attrs.get("USB_PID")
        methods = set(get(name, "METHODS") or [])
        # Keyloom drives the main lighting zone (matrix_effect_*): skip devices that only have logo/scroll zones
        if pids is None or not methods & {"set_static_effect", "set_spectrum_effect", "set_custom_effect"}:
            continue
        m = re.search(r"Class for the (.+?)\s*$", doc.splitlines()[0] if doc else "")
        title = m.group(1).strip().rstrip(".") if m else re.sub(r"(?<!^)(?=[A-Z])", " ", name).strip()
        title = title if title.lower().startswith("razer") else f"Razer {title}"
        dims = get(name, "MATRIX_DIMS") if get(name, "HAS_MATRIX") else None
        per_key = "yes" if dims and dims[0] * dims[1] > 1 and "set_custom_effect" in methods else "no"
        for pid in pids if isinstance(pids, (list, tuple)) else [pids]:
            usb = f"{int(get(name, 'USB_VID') or 0x1532):04x}:{int(pid):04x}"
            rows[usb] = (title, usb, RAZER_FILES[stem] or "Other", per_key)
    return sorted(rows.values(), key=lambda r: (r[2] != "Keyboard", r[0].lower())), "openrazer/openrazer"


# --- Logitech (Solaar) ----------------------------------------------------------------------------------------
def logitech():
    import ast
    src = fetch("https://raw.githubusercontent.com/pwr-Solaar/Solaar/HEAD/lib/logitech_receiver/descriptors.py")
    rows = {}
    for node in ast.walk(ast.parse(src)):
        if not (isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id == "_D" and node.args):
            continue
        try:
            name = ast.literal_eval(node.args[0])
        except ValueError:
            continue
        if not isinstance(name, str):
            continue
        kw = {}
        for k in node.keywords:
            try:
                kw[k.arg] = ast.literal_eval(k.value)
            except ValueError:
                if isinstance(k.value, ast.Attribute):      # kind=DEVICE_KIND.headset
                    kw[k.arg] = k.value.attr
        kind = kw.get("kind") or next((k for word, k in [("Mouse", "mouse"), ("Keyboard", "keyboard"),
                                                         ("Number Pad", "numpad"), ("Touchpad", "touchpad"),
                                                         ("Trackball", "trackball")] if word in name), "")
        wpid = kw.get("wpid") or ""
        wpid = ", ".join(wpid) if isinstance(wpid, tuple) else wpid
        usb = f"046d:{kw['usbid']:04x}" if isinstance(kw.get("usbid"), int) else ""
        bt = f"046d:{kw['btid']:04x}" if isinstance(kw.get("btid"), int) else ""
        title = name if name.lower().startswith("logitech") else f"Logitech {name}"
        rows[(title, wpid, usb)] = (title, str(kind).replace("_", " ").capitalize(), wpid.lower(), usb, bt)
    return sorted(rows.values(), key=lambda r: (r[1] != "Keyboard", r[0].lower())), "pwr-Solaar/Solaar"


# --- output -------------------------------------------------------------------------------------------------
def table(head, rows):
    esc = lambda s: str(s).replace("|", "\\|")
    out = ["| " + " | ".join(head) + " |", "|" + " --- |" * len(head)]
    out += ["| " + " | ".join(esc(c) for c in r) + " |" for r in rows]
    return "\n".join(out)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("-o", "--output", default=str(REPO / "SUPPORTED_KEYBOARDS.md"))
    out = Path(ap.parse_args().output)

    sections = []
    for title, fn, head, intro in [
        ("Skyloong / GK6X", gk6x, ("Keyboard", "Model ID", "Firmware ID"),
         "Driven by OpenGK6X (USB `1ea7:0907`). Many of these are sold under other brands (Epomaker, Womier, …)."),
        ("Royal Kludge", rk, ("Keyboard", "USB ID", "Key remap", "Lighting", "RGB"),
         "Driven by the Rangoli protocol. \"no\" means Rangoli has the layout but that feature is turned off for it."),
        ("Redragon", redragon, ("Keyboard", "USB ID"),
         "Keys on the normal layer, every built-in effect, Self-define per-key colors."),
        ("Razer", razer, ("Device", "USB ID", "Type", "Per-key colors"),
         "Driven by the OpenRazer kernel driver, which you install from your distribution "
         "(openrazer.github.io). Lighting only: Razer keyboards can't remap keys in hardware. Mice, mats and other "
         "devices are listed too, since the same driver handles their main lighting zone. Keyloom's Razer support "
         "follows OpenRazer's driver interface but hasn't been tried on a real Razer device yet."),
        ("Logitech", logitech, ("Device", "Type", "Receiver ID", "USB ID", "Bluetooth ID"),
         "Driven by Solaar, which you install from your distribution (pwr-solaar.github.io/Solaar). Solaar handles "
         "nearly every Logitech device that speaks HID++: anything paired to a Unifying, Bolt or Lightspeed "
         "receiver, and many wired and Bluetooth devices. These are the ones its device table names; others usually "
         "work too. What can be changed (DPI, lighting, Fn keys, buttons...) depends on the device."),
        ("QMK / VIA", via, ("Keyboard", "USB ID", "Folder", "VIA"),
         "QMK keyboards whose firmware has VIA enabled and whose definition is published by VIA. "
         "QMK keyboards without VIA can't be configured from a computer at runtime, so they aren't listed."),
    ]:
        print(f"{title}…", file=sys.stderr)
        try:
            rows, src = fn()
        except Exception as e:  # one missing source shouldn't lose the rest
            print(f"  failed: {e}", file=sys.stderr)
            rows, src = [], f"unavailable ({e})"
        print(f"  {len(rows)} models", file=sys.stderr)
        noun = "device" if title in ("Razer", "Logitech") else "keyboard"
        sections.append((title, rows, f"{intro}\n\nSource: {src}. {len(rows)} {noun}{"" if len(rows) == 1 else "s"}.\n\n{table(head, rows)}"))

    total = sum(len(r) for _, r, _ in sections)
    summary = table(("Driver", "Models"), [(t, len(r)) for t, r, _ in sections] + [("**Total**", f"**{total}**")])
    md = (f"# Supported keyboards\n\nGenerated by `scripts/supported_keyboards.py` on {datetime.date.today()}. "
          "Keyboards in these lists use the same protocol as the ones Keyloom was tested on, but most of them "
          "haven't been tested individually.\n\n" + summary + "\n\n"
          + "\n\n".join(f"## {t}\n\n{body}" for t, _, body in sections) + "\n")
    out.write_text(md)
    print(f"wrote {out} ({total} models)", file=sys.stderr)


if __name__ == "__main__":
    main()
