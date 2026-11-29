# PadLite

**English** | [Українська](README.uk.md) | [Русский](README.ru.md)

Free, open-source (**MIT**) DualSense manager for Windows — **no kernel drivers** and **no administrator privileges** required.  
See `docs/HARDWARE_CHECKLIST.md` for what has been verified on real hardware vs. what still needs hardware testing.

![PadLite Overview](docs/screenshots/overview.png)

> **Note:** Release builds are not code-signed, so Windows SmartScreen may show a warning on first launch.

## Download & Quick Start
> **[⬇ Download PadLite 1.0.1 for Windows x64 (~3.7 MB, portable ZIP)](https://github.com/Eend1ch/padlite/releases/latest/download/PadLite-1.0.1-win-x64.zip)**  
> *(or browse [all releases & SHA-256 checksums](https://github.com/Eend1ch/padlite/releases/latest))*

1. Click the link above to download `PadLite-1.0.1-win-x64.zip` (portable archive, no installer; full source code is in this repository).
2. Extract to any folder (e.g. `D:\Apps\PadLite`) and run **`padlite-ui.exe`**.
3. Windows 10/11 (x64) with WebView2 Runtime (preinstalled on modern Windows). No drivers, no admin rights.

## Why PadLite? (vs DS4Windows & DSX)
| | **PadLite** | **DS4Windows** | **DSX (Steam)** |
|---|---|---|---|
| **Price & License** | Free, open-source (**MIT**) | Free, open-source (GPL-3.0) | Paid, closed-source (+ paid DLC) |
| **Kernel Drivers & Admin** | **None** (no UAC / no BSOD risk) | Required (ViGEmBus, HidHide) | Required (virtual pad drivers) |
| **Footprint (RAM / Size)** | **~9 MB RAM** (idle daemon), **~3.7 MB** ZIP | .NET runtime, heavier background app | ~600 MB on disk, Steam client |
| **Xbox Games Mode** | Per-game local XInput proxy DLL | System-wide virtual controller | System-wide virtual controller |

## Features (v1.0.1)
- **Overview & Input Test**: battery status, live test for buttons, sticks, touchpad, gyro/accel, targeted per-controller rumble test, live polling rate (`Hz` / `ms`), and stick drift & circularity diagnostics on a procedural 3D vector DualSense view (3 themes: Blueprint, Dark, White).
- **Lighting & Adaptive Triggers**: static color, breathe and rainbow effects, 5 player LEDs, adaptive L2/R2 trigger modes & presets, plus one-click Reset to hand control back to the game/controller.
- **Profiles**: save lighting/trigger presets, switch quickly from the system tray, auto-switch by active window (including Xbox Game Pass / UWP apps), and import/export JSON files.
- **Games (Xbox Mode)**: make older Xbox-only games see DualSense via a local per-game XInput proxy DLL (`xinput1_3.dll`, `xinput1_4.dll`, and exact-ordinal `xinput9_1_0.dll`) — zero kernel drivers.
- **PC Control**: control Windows cursor and keys from touchpad, gyroscope, sticks, and buttons without drivers (quick pause: `PS + Options`, 2 s Bluetooth silence anti-stick watchdog).
- **Diagnostics**: detects common conflicts (`Steam Input`, `DS4Windows`, `DSX`, `HidHide`, Bluetooth compatibility mode, Xbox Game Bar) and suggests fixes.
- **5 Offline Languages**: English, Русский, Українська, 简体中文, Español (zero external requests, strict CSP).

### Screenshots
| Input Test (`Hz` / `ms`, Sticks, Rumble) | Lighting & Player LEDs | Adaptive Triggers |
|---|---|---|
| ![Input Test](docs/screenshots/input-test.png) | ![Lighting](docs/screenshots/lighting.png) | ![Triggers](docs/screenshots/triggers.png) |

## Games (Xbox Mode)
For games that only support Xbox controllers, PadLite copies its local XInput proxy DLL into the chosen game folder (**Games (Xbox)** tab):
- **In-game button prompts remain Xbox** — prompts are drawn by the game itself. If a game natively supports DualSense, do not enable Xbox Mode; connect via USB and disable Steam Input if needed.
- **Do not use with online games or anti-cheat**: PadLite blocks enabling when a known anti-cheat is detected, but the list is not exhaustive.
- May not work with every game; antivirus may warn about a new DLL; disable Steam Input if you see double inputs.
- Verified on real hardware in **Red Dead Redemption 2 (RDR2)**.

## Building from Source
Requires Rust (`stable`, MSVC) with `x86_64-pc-windows-msvc` and `i686-pc-windows-msvc` targets (the 32-bit target is needed for 32-bit games: `rustup target add i686-pc-windows-msvc`) and WebView2 Runtime for the UI window.

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build.ps1
```

Build outputs (in `target\release` or `$env:CARGO_TARGET_DIR\release`):
- `padlite-ui.exe`: desktop settings & diagnostics window (closing it leaves the background daemon running).
- `padlite-daemon.exe`: lightweight background service with a system tray icon and no console window. Config lives in `%APPDATA%\PadLite\config.json`. Autostart is off by default.
- `padlite.exe`: CLI diagnostics & control (`padlite --help`, `padlite daemon status`, `padlite daemon stop`).
- `xinput\x64\` and `xinput\x86\`: `padlite_xinput.dll` (XInput 1.3/1.4 ordinals) and `padlite_xinput9_1_0.dll` (exact XInput 9.1.0 ordinals).

> **Limitation:** `padlite-daemon` runs in one Windows session at a time (a second instance will not start under Fast User Switching).

### Verification
```powershell
powershell -ExecutionPolicy Bypass -File scripts\check.ps1
```
Runs `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `node --check crates/ui/web/*.js`.

## Resource Usage
Targets: daemon under 20 MB working set, ~0% CPU with no active controller, <1% of one core with an active controller.

### Measurement
```powershell
powershell -File scripts\budget.ps1 -Seconds 60
```
Measures daemon working set / private working set, CPU % of one core, and `padlite-ui` + `msedgewebview2` process count and total working set.

### Measured (2026-11-26, Windows 10 22H2, release, 60 s, idle BT)
| Metric | Result |
|---|---|
| Working set | 9.06 MB (avg & max) |
| Private working set | 1.34 MB (avg & max) |
| CPU (% of one core) | 0.000% (0 ms over 60 s) |
| Threads / Handles | 4 / 165 |
| UI & WebView2 processes after close | 0 |

*Not yet measured:* active DualSense over USB/BT, lightbar animations, mic button, active input stream.

## License
All code and vector UI graphics are licensed under **MIT**. PadLite is not affiliated with Sony; DualSense and PlayStation are trademarks of Sony Interactive Entertainment.

## Support the Author
<a href="https://ko-fi.com/V0K22BGZ58" target="_blank"><img height="36" src="https://storage.ko-fi.com/cdn/kofi3.png?v=6" alt="Buy Me a Coffee at ko-fi.com" /></a>
