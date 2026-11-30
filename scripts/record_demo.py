"""Record the PadLite window into docs/media/demo.gif and demo.mp4.

Usage: python scripts/record_demo.py [seconds] [fps]
Finds the visible window whose title contains "PadLite" and captures only it.
"""
import ctypes, sys, time, winsound
from ctypes import wintypes
from pathlib import Path

import cv2
import numpy as np
from PIL import Image, ImageGrab

SECONDS = float(sys.argv[1]) if len(sys.argv) > 1 else 15
FPS = int(sys.argv[2]) if len(sys.argv) > 2 else 15
OUT = Path(__file__).resolve().parent.parent / "docs" / "media"
OUT.mkdir(parents=True, exist_ok=True)

user32 = ctypes.windll.user32
ctypes.windll.shcore.SetProcessDpiAwareness(2)


def find_window():
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def cb(hwnd, _):
        if user32.IsWindowVisible(hwnd):
            buf = ctypes.create_unicode_buffer(256)
            user32.GetWindowTextW(hwnd, buf, 256)
            if "PadLite" in buf.value:
                found.append(hwnd)
        return True

    user32.EnumWindows(cb, 0)
    return found[0] if found else None


hwnd = find_window()
if not hwnd:
    sys.exit("PadLite window not found: start padlite-ui.exe first")
user32.SetForegroundWindow(hwnd)
time.sleep(0.5)
rect = wintypes.RECT()
# DWMWA_EXTENDED_FRAME_BOUNDS = 9: bounds without the invisible resize border
ctypes.windll.dwmapi.DwmGetWindowAttribute(hwnd, 9, ctypes.byref(rect), ctypes.sizeof(rect))
box = (rect.left, rect.top, rect.right, rect.bottom)
print("capturing", box, f"{SECONDS}s @ {FPS}fps")
# countdown: three low beeps, then a high beep when recording starts
for _ in range(3):
    winsound.Beep(600, 150)
    time.sleep(0.85)
winsound.Beep(1200, 300)

frames, start = [], time.perf_counter()
for i in range(int(SECONDS * FPS)):
    frames.append(ImageGrab.grab(bbox=box, all_screens=True).convert("RGB"))
    delay = start + (i + 1) / FPS - time.perf_counter()
    if delay > 0:
        time.sleep(delay)

winsound.Beep(900, 120); winsound.Beep(900, 120)  # stop

w, h = frames[0].size
mp4 = cv2.VideoWriter(str(OUT / "demo.mp4"), cv2.VideoWriter_fourcc(*"mp4v"), FPS, (w, h))
for f in frames:
    mp4.write(cv2.cvtColor(np.asarray(f), cv2.COLOR_RGB2BGR))
mp4.release()

# GIF: 960 px wide, adaptive palette, keeps README-friendly size
scale = min(1.0, 960 / w)
small = [f.resize((int(w * scale), int(h * scale)), Image.LANCZOS) for f in frames]
pal = [s.quantize(colors=128, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE) for s in small]
pal[0].save(OUT / "demo.gif", save_all=True, append_images=pal[1:], duration=int(1000 / FPS), loop=0, optimize=True)
for name in ("demo.gif", "demo.mp4"):
    print(name, round((OUT / name).stat().st_size / 1e6, 2), "MB")
