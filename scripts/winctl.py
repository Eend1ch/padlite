"""Helpers to find the PadLite window, click inside it and grab it (window-relative coords)."""
import ctypes, time
from ctypes import wintypes
from PIL import ImageGrab

user32 = ctypes.windll.user32
try:
    ctypes.windll.shcore.SetProcessDpiAwareness(2)
except OSError:
    pass


def find_window():
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def cb(hwnd, _):
        if user32.IsWindowVisible(hwnd):
            buf = ctypes.create_unicode_buffer(256)
            user32.GetWindowTextW(hwnd, buf, 256)
            if buf.value == "PadLite":
                found.append(hwnd)
        return True

    user32.EnumWindows(cb, 0)
    if not found:
        raise SystemExit("PadLite window not found: start padlite-ui.exe first")
    return found[0]


def bounds(hwnd):
    r = wintypes.RECT()
    ctypes.windll.dwmapi.DwmGetWindowAttribute(hwnd, 9, ctypes.byref(r), ctypes.sizeof(r))
    return r.left, r.top, r.right, r.bottom


def focus(hwnd):
    user32.ShowWindow(hwnd, 9)
    user32.SetForegroundWindow(hwnd)
    time.sleep(0.3)


def grab(box):
    return ImageGrab.grab(bbox=box, all_screens=True).convert("RGB")


def move(box, x, y):
    user32.SetCursorPos(int(box[0] + x), int(box[1] + y))


def down():
    user32.mouse_event(0x0002, 0, 0, 0, 0)


def up():
    user32.mouse_event(0x0004, 0, 0, 0, 0)


def click(box, x, y):
    move(box, x, y); time.sleep(0.05); down(); time.sleep(0.05); up()


def wheel(amount):
    user32.mouse_event(0x0800, 0, 0, amount, 0)
