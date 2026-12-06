"""A small, dependency-free stand-in for python-hidapi's `hid` module on Linux, talking to /dev/hidraw* directly.

Keyloom puts this module first on OpenGK6X's import path, so the backend needs nothing beyond Python's
standard library (no pip, no libusb, no compiled extension). It covers what OpenGK6X uses:

    hid.enumerate(vid, pid) -> [{"path", "vendor_id", "product_id", "usage_page", "usage", "interface_number",
                                  "product_string", "manufacturer_string", "serial_number"}]
    d = hid.device(); d.open_path(path); d.write(buf); d.read(n, timeout_ms); d.close()

Writes follow hidapi's convention: the first byte is the report ID (0 for devices without numbered reports);
the kernel's hidraw driver strips a zero report ID before it reaches the device.
"""
import errno
import fcntl
import os
import select
from pathlib import Path

SYS_HIDRAW = Path("/sys/class/hidraw")

__all__ = ["enumerate", "device", "HIDException"]


class HIDException(OSError):
    pass


def _uevent(path: Path) -> dict:
    out = {}
    try:
        for line in path.read_text(errors="replace").splitlines():
            if "=" in line:
                k, v = line.split("=", 1)
                out[k] = v
    except OSError:
        pass
    return out


def _first_usage(descriptor: bytes) -> tuple[int, int]:
    """(usage page, usage) of the first top-level collection in a HID report descriptor."""
    page, usage, i = 0, 0, 0
    while i < len(descriptor):
        prefix = descriptor[i]
        if prefix == 0xFE:                                   # long item: skip it
            if i + 1 >= len(descriptor):
                break
            i += 3 + descriptor[i + 1]
            continue
        size = (0, 1, 2, 4)[prefix & 0x03]
        value = int.from_bytes(descriptor[i + 1:i + 1 + size], "little")
        tag_type = prefix & 0xFC
        if tag_type == 0x04 and not page:                    # Usage Page (global)
            page = value
        elif tag_type == 0x08 and not usage:                 # Usage (local)
            usage = value & 0xFFFF if size == 4 else value
            if size == 4:
                page = page or value >> 16
        elif tag_type == 0xA0:                               # Collection: the first one decides
            break
        i += 1 + size
    return page, usage


def _usb_attr(dev_dir: Path, name: str) -> str:
    """A sysfs attribute of the USB device above an hidraw node (manufacturer, product, serial)."""
    p = dev_dir.resolve()
    for _ in range(6):
        p = p.parent
        f = p / name
        if f.is_file() and (p / "idVendor").is_file():
            try:
                return f.read_text(errors="replace").strip()
            except OSError:
                return ""
    return ""


def _interface_number(dev_dir: Path) -> int:
    p = dev_dir.resolve()
    for _ in range(6):
        p = p.parent
        f = p / "bInterfaceNumber"
        if f.is_file():
            try:
                return int(f.read_text().strip(), 16)
            except (OSError, ValueError):
                return -1
    return -1


def enumerate(vendor_id: int = 0, product_id: int = 0) -> list[dict]:
    out = []
    if not SYS_HIDRAW.is_dir():
        return out
    for node in sorted(SYS_HIDRAW.iterdir(), key=lambda p: int(p.name[6:]) if p.name[6:].isdigit() else 0):
        dev_dir = node / "device"
        ev = _uevent(dev_dir / "uevent")
        try:
            bus, vid, pid = (int(x, 16) for x in ev.get("HID_ID", "0:0:0").split(":"))
        except ValueError:
            continue
        if (vendor_id and vid != vendor_id) or (product_id and pid != product_id):
            continue
        try:
            descriptor = (dev_dir / "report_descriptor").read_bytes()
        except OSError:
            descriptor = b""
        page, usage = _first_usage(descriptor)
        out.append({
            "path": f"/dev/{node.name}".encode(),
            "vendor_id": vid,
            "product_id": pid,
            "serial_number": ev.get("HID_UNIQ", ""),
            "release_number": 0,
            "manufacturer_string": _usb_attr(dev_dir, "manufacturer"),
            "product_string": _usb_attr(dev_dir, "product") or ev.get("HID_NAME", ""),
            "usage_page": page,
            "usage": usage,
            "interface_number": _interface_number(dev_dir),
            "bus_type": bus,
        })
    return out


def _ioc(direction: int, nr: int, size: int) -> int:
    """_IOC(direction, 'H', nr, size): HIDIOCSFEATURE is nr 6, HIDIOCGFEATURE nr 7, both read|write (3)."""
    return (direction << 30) | (size << 16) | (ord('H') << 8) | nr


class device:
    def __init__(self):
        self._fd = None
        self._nonblocking = False

    def open_path(self, path):
        if isinstance(path, bytes):
            path = path.decode()
        try:
            self._fd = os.open(path, os.O_RDWR | os.O_CLOEXEC)
        except OSError as e:
            raise HIDException(e.errno, f"open failed: {e.strerror}", path) from None

    def open(self, vendor_id=0, product_id=0, serial_number=None):
        for info in enumerate(vendor_id, product_id):
            if serial_number is None or info["serial_number"] == serial_number:
                return self.open_path(info["path"])
        raise HIDException(errno.ENOENT, "device not found")

    def _check(self):
        if self._fd is None:
            raise HIDException(errno.EBADF, "device not open")

    def set_nonblocking(self, value):
        self._nonblocking = bool(value)
        return 0

    def write(self, data) -> int:
        self._check()
        return os.write(self._fd, bytes(data))

    def read(self, max_length: int, timeout_ms: int = 0) -> list[int]:
        """Read one report. timeout_ms > 0 waits at most that long; 0 blocks (like hidapi) unless nonblocking."""
        self._check()
        if self._nonblocking:
            wait = 0
        elif timeout_ms and timeout_ms > 0:
            wait = timeout_ms / 1000
        else:
            wait = None
        ready, _, _ = select.select([self._fd], [], [], wait)
        if not ready:
            return []
        try:
            return list(os.read(self._fd, max_length))
        except BlockingIOError:
            return []

    def send_feature_report(self, data) -> int:
        """data[0] is the report id (0 if the device has none), like hidapi."""
        self._check()
        buf = bytearray(data)
        fcntl.ioctl(self._fd, _ioc(3, 0x06, len(buf)), buf)
        return len(buf)

    def get_feature_report(self, report_id: int, length: int) -> list[int]:
        self._check()
        buf = bytearray(length)
        buf[0] = report_id
        n = fcntl.ioctl(self._fd, _ioc(3, 0x07, length), buf)
        return list(buf[: n if isinstance(n, int) and n > 0 else length])

    def get_product_string(self):
        return ""

    def get_manufacturer_string(self):
        return ""

    def close(self):
        if self._fd is not None:
            try:
                os.close(self._fd)
            finally:
                self._fd = None

    def __del__(self):
        self.close()
