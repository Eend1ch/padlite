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
    """Bring the window to front. Pressing Alt lifts Windows' foreground lock."""
    user32.ShowWindow(hwnd, 9)
    user32.keybd_event(0x12, 0, 0, 0)
    user32.keybd_event(0x12, 0, 2, 0)
    user32.SetForegroundWindow(hwnd)
    user32.BringWindowToTop(hwnd)
    time.sleep(0.4)
    return user32.GetForegroundWindow() == hwnd


def tone(freq=880, ms=200, volume=0.4):
    """Play a sine tone through the default audio device (not the PC speaker)."""
    import io, math, struct, wave, winsound
    rate = 44100
    n = int(rate * ms / 1000)
    buf = io.BytesIO()
    with wave.open(buf, "wb") as w:
        w.setnchannels(1); w.setsampwidth(2); w.setframerate(rate)
        w.writeframes(b"".join(struct.pack("<h", int(32767 * volume * math.sin(2 * math.pi * freq * i / rate)
                                                     * min(1, i / 400, (n - i) / 400))) for i in range(n)))
    winsound.PlaySound(buf.getvalue(), winsound.SND_MEMORY)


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
