"""Record the PadLite window into docs/media/demo.gif and demo.mp4.

Usage: python scripts/record_demo.py [seconds] [fps]
Brings PadLite to front, opens Input Test, plays a countdown through the
speakers (3 low tones, then a high one = recording), and a double tone at the end.
"""
import sys, time
from pathlib import Path

import cv2
import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).parent))
from winctl import bounds, click, find_window, focus, grab, move, tone

SECONDS = float(sys.argv[1]) if len(sys.argv) > 1 else 15
FPS = int(sys.argv[2]) if len(sys.argv) > 2 else 15
OUT = Path(__file__).resolve().parent.parent / "docs" / "media"
OUT.mkdir(parents=True, exist_ok=True)

hwnd = find_window()
if not focus(hwnd):
    sys.exit("could not bring PadLite to the front: click its window once and retry")
box = bounds(hwnd)
k = (box[2] - box[0]) / 960
click(box, 70 * k, 140 * k)  # Input Test tab
move(box, 940 * k, 680 * k)  # park the cursor in a corner
print("capturing", box, f"{SECONDS}s @ {FPS}fps")
for _ in range(3):
    tone(600, 150); time.sleep(0.85)
tone(1200, 300)

frames, start = [], time.perf_counter()
for i in range(int(SECONDS * FPS)):
    frames.append(grab(box))
    delay = start + (i + 1) / FPS - time.perf_counter()
    if delay > 0:
        time.sleep(delay)
tone(900, 120); tone(900, 120)

w, h = frames[0].size
mp4 = cv2.VideoWriter(str(OUT / "demo_raw.mp4"), cv2.VideoWriter_fourcc(*"mp4v"), FPS, (w, h))
for f in frames:
    mp4.write(cv2.cvtColor(np.asarray(f), cv2.COLOR_RGB2BGR))
mp4.release()
print("raw:", OUT / "demo_raw.mp4", len(frames), "frames")
