"""Scripted UI tour of PadLite, recorded to docs/media/tour.gif and tour.mp4.

Only clicks inside the PadLite window and never presses Apply, so the
controller and saved config stay unchanged. Do not touch the mouse while it runs.
Coordinates are in a 960-px-wide window frame and scaled to the real size.
"""
import sys, threading, time
from pathlib import Path

import cv2
import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).parent))
from winctl import bounds, click, down, find_window, focus, grab, move, up, wheel

FPS = 15
OUT = Path(__file__).resolve().parent.parent / "docs" / "media"
hwnd = find_window()
focus(hwnd)
box = bounds(hwnd)
k = (box[2] - box[0]) / 960

frames, stop = [], threading.Event()


def recorder():
    start, i = time.perf_counter(), 0
    while not stop.is_set():
        frames.append(grab(box))
        i += 1
        delay = start + i / FPS - time.perf_counter()
        if delay > 0:
            time.sleep(delay)


def c(x, y, wait=0.7):
    click(box, x * k, y * k)
    time.sleep(wait)


def drag(x0, y0, x1, y1, steps=25, dur=0.8):
    move(box, x0 * k, y0 * k); time.sleep(0.1); down()
    for s in range(1, steps + 1):
        t = s / steps
        move(box, (x0 + (x1 - x0) * t) * k, (y0 + (y1 - y0) * t) * k)
        time.sleep(dur / steps)
    up(); time.sleep(0.4)


def tab(y):
    c(70, y, 1.2)


c(70, 104, 0.3)  # start on Overview before recording
move(box, 600 * k, 300 * k)
threading.Thread(target=recorder, daemon=True).start()
time.sleep(1.5)

# Overview: hover controller nodes
for x, y in [(520, 300), (640, 300), (540, 350)]:
    move(box, x * k, y * k); time.sleep(0.5)

# Lighting: run through the colour swatches (preview only)
tab(177)
for x in (284, 313, 341, 370, 398, 255):
    c(x, 618, 0.6)

# Triggers: show both trigger cards
tab(213)
move(box, 580 * k, 500 * k)
wheel(-360); time.sleep(1.2)
wheel(360); time.sleep(0.6)

# Tuning: deadzones and a custom curve point, then Reset (nothing applied)
tab(249)
drag(302, 351, 380, 351)
drag(252, 425, 320, 425)
drag(671, 273, 760, 200, dur=1.0)
drag(656, 351, 720, 351)
time.sleep(0.6)
c(797, 70, 1.0)

# Input Test with live polling rate
tab(140)
time.sleep(1.5)
tab(104)
time.sleep(1.0)
stop.set(); time.sleep(0.2)

w, h = frames[0].size
mp4 = cv2.VideoWriter(str(OUT / "tour.mp4"), cv2.VideoWriter_fourcc(*"mp4v"), FPS, (w, h))
for f in frames:
    mp4.write(cv2.cvtColor(np.asarray(f), cv2.COLOR_RGB2BGR))
mp4.release()
s = min(1.0, 960 / w)
gif = [f.resize((int(w * s), int(h * s)), Image.LANCZOS)
       .quantize(colors=128, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE) for f in frames]
gif[0].save(OUT / "tour.gif", save_all=True, append_images=gif[1:], duration=int(1000 / FPS), loop=0, optimize=True)
print(len(frames), "frames")
for n in ("tour.gif", "tour.mp4"):
    print(n, round((OUT / n).stat().st_size / 1e6, 2), "MB")
