# Keyloom

A keyboard configurator for Linux with a Material Design interface, written in Rust with [GPUI](https://www.gpui.rs).
It remaps keys, sets up lighting and changes device settings for several families of keyboards (and Logitech and
Razer mice) from one app, so a whole collection of different devices can be managed in one place.

| Keyboards | Keys | Lighting |
| --- | --- | --- |
| **Skyloong / GK6X** (GK61, GK64, SK61, SK64, …) through [OpenGK6X](https://github.com/AbdulWasayWk/OpenGK6X) | Standard profile and profiles 1–3, normal and Fn layers, shortcuts, media keys, macros, presets | Built-in effect library, your own effects (solid, per-key paint, breathing, color cycle, wave, sweep), the Fn + ] effect list, live RGB from the computer |
| **Royal Kludge** and other boards supported by [Rangoli](https://github.com/rnayabed/rangoli) (USB `258a`) | Full key map, including shortcuts and media keys | Every lighting mode with brightness, speed, sleep timer, single or random colors, and per-key colors in Custom mode |
| **Redragon Antonium Pro 108** (`258a:010c`) | Every key on the normal layer, including M1–M4 | All built-in effects, each with its own color, brightness, speed and Colourful setting; Self-define per-key colors; solid / rainbow modes drawn by the computer |
| **Razer** keyboards (and other Razer devices) through the [OpenRazer](https://openrazer.github.io) driver | Not possible: Razer keyboards can't remap keys in hardware | Every effect OpenRazer offers for the model (static, breathing, spectrum, wave, reactive, starlight, wheel), brightness, and per-key colors |
| **Logitech** keyboards, mice and other HID++ devices through [Solaar](https://pwr-solaar.github.io/Solaar/) | Button and key actions, Fn swap and the other settings Solaar offers, on a Settings page (DPI, scroll wheel, backlight, …) | The device's LED effects (static, pulse, breathe, cycle, wave, …) with color, speed and brightness, on every lighting zone |
| **QMK keyboards with VIA enabled** ([caniusevia.com](https://caniusevia.com)) | Every layer, including layer keys (MO / TG / TO), media keys, mouse buttons and shortcuts | RGB Matrix, RGB Light or backlight: effect, brightness, speed and color, saved to the keyboard |

The full list of about 2,750 models is in [SUPPORTED_KEYBOARDS.md](SUPPORTED_KEYBOARDS.md). Regenerate it with
`scripts/supported_keyboards.py`.

Changes to Royal Kludge, Redragon, Razer, Logitech and QMK keyboards are written to the keyboard as soon as you make them. GK6X
profiles are edited first and written with **Apply to keyboard**.

## Requirements

- Linux with a GPU driver that supports Vulkan (GPUI renders with Vulkan).
- Python 3.11 or newer, used by the keyboard backend. No Python packages are needed.
- For Razer devices: the [OpenRazer](https://openrazer.github.io) driver. For Logitech devices:
  [Solaar](https://pwr-solaar.github.io/Solaar/). Both come from your distribution (see below).
- To build: Rust 1.85 or newer (edition 2024), plus the usual GPUI build dependencies (a C compiler, `pkg-config`,
  and the development files for `libxkbcommon`, `libxcb`, `wayland`, `fontconfig` and `freetype`).

## Building

```sh
cargo build --release
./target/release/keyloom
```

## First start

1. **Skyloong / GK6X keyboards only: download the GK6X backend.** Every other keyboard works without it. The
   "Add Skyloong / GK6X support" card on the home page downloads everything into Keyloom's own folder; nothing is
   installed system-wide. To do the same from a terminal:

   ```sh
   keyloom --setup official   # OpenGK6X + the official GK6X keyboard data (about 144 MB download)
   keyloom --setup light      # OpenGK6X + the smaller pixeltris/GK6X data set
   keyloom --setup backend    # OpenGK6X only
   ```

   The GK6X data is only needed for GK6X keyboards. The Rangoli keyboard list and the VIA keyboard definitions are
   downloaded automatically the first time such a keyboard is plugged in.

2. **Allow access to the keyboards.** Linux only lets programs open a keyboard's configuration interface with a
   udev rule. **Settings → Device access** shows the rule and a command that installs it as
   `/etc/udev/rules.d/70-keyloom.rules`. It covers GK6X (`1ea7`) and Royal Kludge / Redragon (`258a`, `0103`)
   keyboards. QMK keyboards use many different USB IDs; if one can't be opened, Keyloom's error message gives the
   exact line to add for it. Replug the keyboard after installing the rule.

   **Razer** devices are handled by the OpenRazer kernel driver instead, which Keyloom can't download for you:
   install it from your distribution (see [openrazer.github.io](https://openrazer.github.io); usually a package
   called `openrazer-driver-dkms` or `openrazer-meta`), then add yourself to the `plugdev` group
   (`sudo gpasswd -a $USER plugdev`) and log in again. The OpenRazer daemon and Polychromatic can stay installed
   alongside Keyloom.

   **Logitech** devices are handled by Solaar, which Keyloom runs from your own installation: install it from your
   distribution (the package is usually called `solaar`; on Void Linux, `Solaar`). Its package includes the udev
   rule for Logitech receivers. Keyloom makes every change the same way `solaar config` does, so the Solaar window
   can stay open and its saved settings stay in step with Keyloom's.

3. **Pick a keyboard** on the home page.

## Where things are kept

Everything lives in `~/.local/share/keyloom` (or `$KEYLOOM_HOME`). Older versions, called GK6X Studio, used
`~/.local/share/gk6x-studio`; that folder is moved to the new location on first start.

| Folder | Contents |
| --- | --- |
| `tools/OpenGK6X` | The OpenGK6X library |
| `tools/7zip` | A standalone 7-Zip, used once to unpack the official GK6X installer |
| `tools/rangoli` | Rangoli's keyboard list and key codes |
| `tools/openrazer` | OpenRazer's device definitions (matrix sizes) and Polychromatic's key maps |
| `vendor` | GK6X keyboard models and effect library |
| `via` | Cached VIA keyboard definitions |
| `hw` | Last settings written to Royal Kludge and Redragon keyboards (they can't report all of them back) |
| `bridge` | The Python backend, written out from the copy built into the app |

GK6X profiles, macros and effects can be exported and imported under **Device → Backup & import**.

## How it works

```
Keyloom (Rust, GPUI)  ──JSON lines over stdin/stdout──▶  bridge/gk6x_bridge.py (Python)
                                                           ├─ OpenGK6X                  GK6X keyboards
                                                           ├─ shim/drivers.py           Royal Kludge, Redragon, QMK/VIA, Razer, Logitech
                                                           ├─ shim/hid.py               hidraw access (no hidapi needed)
                                                           ├─ /sys/bus/hid/drivers/razer*  Razer, through OpenRazer's kernel driver
                                                           └─ shim/solaar_helper.py     Logitech, run with your Solaar installation's Python
```

- `src/`: the app. `app.rs` holds state and talks to the backend; `ui.rs`, `device_view.rs` and `hw_view.rs` are the
  pages; `controls.rs` draws keyboards, sliders and the color picker; `widgets.rs` has the Material components;
  `setup.rs` does the downloads.
- `bridge/gk6x_bridge.py`: the backend. It answers requests like `{"id": 1, "cmd": "devices", "args": {}}` with
  `{"id": 1, "ok": true, "result": …}`. It can also be run once from a shell for testing, e.g.
  `python3 bridge/gk6x_bridge.py devices`.
- `bridge/shim/drivers.py`: every non-GK6X keyboard behind one interface (`find`, `open`, `bind`, `light`,
  `paint`, and `setting` for Logitech's generic settings), so the app has a single code path for all of them.
- `bridge/shim/solaar_helper.py`: lists Logitech devices, reads their settings as JSON and applies changes through
  `solaar config`'s own code. It runs with the Python of the installed Solaar, never with Keyloom's.
- `bridge/shim/redragon_blobs.py`: reference reports and the key layout for the Redragon Antonium Pro 108, taken from
  USB captures and traces of the official Redragon software.

### Developer options

| Variable | Effect |
| --- | --- |
| `KEYLOOM_HOME` | Use another data folder |
| `KEYLOOM_DEMO=rk:258a:102,redragon` | Show demo keyboards without the hardware; nothing is written |
| `KEYLOOM_OPEN=1` / `KEYLOOM_OPEN=<driver>` | Open the first GK6X keyboard, or the first one of a driver (`rk`, `redragon`, `via`, `razer`, `logitech`), on start |
| `KEYLOOM_TAB=keys\|lighting\|live\|macros\|device\|settings` | Tab to show with `KEYLOOM_OPEN` |
| `KEYLOOM_RAZER_SYSFS=<dir>` | Look for OpenRazer devices in this folder instead of `/sys/bus/hid/drivers`, to test with a fake device tree |

## Credits

- [OpenGK6X](https://github.com/AbdulWasayWk/OpenGK6X) (GPL-3.0), which drives GK6X keyboards. It builds on
  [pixeltris/GK6X](https://github.com/pixeltris/GK6X), [node-gk6x](https://github.com/konsumer/node-gk6x) and
  [gk64-python](https://github.com/wgwoods/gk64-python).
- [Rangoli](https://github.com/rnayabed/rangoli) for the Royal Kludge protocol, keyboard layouts and key codes.
- [VIA](https://www.caniusevia.com) for the QMK keyboard definitions and protocol.
- [Solaar](https://github.com/pwr-Solaar/Solaar) (GPL-2.0) for Logitech devices, run from your own installation.
- [OpenRazer](https://github.com/openrazer/openrazer) (GPL-2.0) for the Razer driver and device definitions, and
  [Polychromatic](https://github.com/polychromatic/polychromatic) (GPL-3.0) for the Razer key maps.
- The Redragon Antonium Pro 108 support comes from the REDriver reverse-engineering project, extended with traces
  of the official Redragon software.
- [Roboto](https://fonts.google.com/specimen/Roboto), Apache License 2.0 (`assets/fonts/LICENSE-Roboto.txt`), and
  Material Design icons.

## License

No license has been chosen for Keyloom yet. The downloaded components keep their own licenses (OpenGK6X is
GPL-3.0, OpenRazer and Solaar GPL-2.0).
