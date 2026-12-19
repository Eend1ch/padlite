# PadLite

<p align="center">
  <a href="https://github.com/Eend1ch/padlite/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/Eend1ch/padlite?color=2f6feb"></a>
  <a href="https://github.com/Eend1ch/padlite/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/Eend1ch/padlite/total?color=2f6feb"></a>
  <img alt="License MIT" src="https://img.shields.io/badge/license-MIT-green">
  <img alt="Windows 10/11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078d4">
  <img alt="Rust" src="https://img.shields.io/badge/built%20with-Rust-b7410e">
  <a href="https://github.com/Eend1ch/padlite/stargazers"><img alt="Stars" src="https://img.shields.io/github/stars/Eend1ch/padlite?style=social"></a>
</p>

**Adaptive triggers, audio haptics, gyro and stick curves for DualSense on Windows. The background service needs about 9 MB of RAM, and core features need no kernel drivers or admin rights.**

**English** | [Українська](README.uk.md) | [Русский](README.ru.md)

Free, open-source (**MIT**) DualSense manager for Windows. Core features need **no kernel drivers** and **no administrator privileges**.  
See `docs/HARDWARE_CHECKLIST.md` for what has been verified on real hardware vs. what still needs hardware testing.

![PadLite tour](docs/media/tour.gif)

> **Note:** Release builds are not code-signed, so Windows SmartScreen may show a warning on first launch.

## Download & Quick Start
> **[⬇ Download PadLite 1.2.1 for Windows x64 (~4.5 MB, portable ZIP)](https://github.com/Eend1ch/padlite/releases/latest/download/PadLite-1.2.1-win-x64.zip)**  
> *(or browse [all releases & SHA-256 checksums](https://github.com/Eend1ch/padlite/releases/latest))*

1. Click the link above to download `PadLite-1.2.1-win-x64.zip` (portable archive, no installer; full source code is in this repository).
2. Extract to any folder (e.g. `D:\Apps\PadLite`) and run **`padlite-ui.exe`**.
3. Windows 10/11 (x64) with WebView2 Runtime (preinstalled on modern Windows). Core features need no drivers or admin rights.

## Why PadLite? (vs DS4Windows & DSX)
Competitor facts are taken from their public pages on 2026-11-26 (sources: [`docs/competitors.md`](docs/competitors.md)). PadLite numbers are our own measurements. If something here is wrong, please open an issue.

| | **PadLite 1.2.1** | **[DS4Windows](https://github.com/schmaldeo/DS4Windows)** | **[DSX](https://store.steampowered.com/app/1812620/DSX/)** |
|---|---|---|---|
| **Price & license** | Free, MIT | Free, GPL-3.0 (repository archived 2026-03-05) | Paid, closed source, paid DSX+ DLC |
| **Drivers / admin rights** | **None** for core features. Optional: [usbip-win2 & HidHide](#optional-drivers) for virtual wired USB DualSense over Bluetooth | ViGEmBus driver, .NET 8 | Virtual controller drivers |
| **Memory** | Measured before 1.2.0. Background service: **9 MB** idle (BT), **13 MB** with DualSense on USB. Settings window: **+~85 MB** (WebView2) while open, freed on close | No published figure | No published figure; users reported [2-4% CPU with no controller](https://steamcommunity.com/app/1812620/discussions/0/603018861670881245/) and a [memory leak](https://steamcommunity.com/app/1812620/discussions/0/4625853071149339102/) (acknowledged by the developer) |
| **Download / disk** | ~4.5 MB portable ZIP | - | ~600 MB (developer's figure) |
| **Audio haptics** | **USB & Bluetooth** via WASAPI loopback (4-ch USB / HID `0x32`/`0x33` BT), **no drivers or virtual cables** | Not listed in its README | Bluetooth audio & haptics in paid DSX+ DLC |
| **Adaptive triggers & native wireless DualSense** | Presets + UDP API + optional virtual wired USB DualSense over BT (`usbip-win2`, experimental) | Not listed in its README | Yes (paid) |
| **Emulators (DSU / Cemuhook) & Xbox mode** | Built-in driverless **DSU server** (`127.0.0.1:26760`) + per-game XInput proxy DLL without drivers | DSU + virtual Xbox (ViGEmBus) | Virtual controller |
| **Tested hardware** | DualSense over USB & BT, partially ([checklist](docs/HARDWARE_CHECKLIST.md)). Edge, DS4, Switch Pro: experimental, not tested on hardware | - | - |

## Features (v1.2.1)
- **Overview & Adaptive 3-Tier Schematics**: battery status, live test for buttons, sticks, touchpad, gyro/accel, targeted per-controller rumble test, live polling rate (`Hz` / `ms`), stick drift & circularity diagnostics, and adaptive vector schematics (DualSense/Edge, DualShock 4, Universal Gamepad) in 3 themes (`Blueprint`, `Dark`, `White`).
- **3-Tier Adaptive Triggers & Driverless Audio Haptics (USB & Bluetooth)**: static/dynamic presets (including `Rigid Wall`), **Tier 1 Smart Reload**, **Tier 2 Local UDP Telemetry API (`127.0.0.1:6969`, `docs/UDP_API.md`)**, **Tier 3 Native Passthrough**, and **Driverless Audio Haptics** via WASAPI Loopback over both **USB (4-ch 48 kHz)** and **Bluetooth (3 kHz HID `0x32`/`0x33`)** with built-in Audio Feedback Loop Guard.
- **Built-in Driverless DSU / Cemuhook Server (`127.0.0.1:26760`)**: streams buttons, sticks, touchpad, accelerometer, gyroscope, and rumble directly to emulators (Cemu, Ryujinx, Dolphin, RPCS3) with zero kernel drivers.
- **Pro Stick Tuning, Gyro Aiming & DualSense Edge Remapping**: live interactive SVG response curves (`Linear`, `Precision`, `Aggressive`, 3-point `Custom`), Radial/Axial deadzones & anti-deadzone, `Gyro → Right Stick` & `Gyro → Mouse`, plus DualSense Edge back paddles (`LB`/`RB`) and `Fn1`/`Fn2` remapping.
- **Open JSON Profiles & Tray Lifecycle**: 4 starter presets (`Default Native Passthrough`, `Competitive FPS`, `Sim Racing`, `Action / RPG`), `Select from running apps` auto-switching (including UWP / Game Pass), 1-click tray `Profiles` submenu, single-profile JSON import/export, and true WebView2 destruction in tray (**~9 MB idle RAM**).
- **Games (Xbox Mode)**: per-game local XInput proxy DLL (`xinput1_3.dll`, `xinput1_4.dll`, `xinput9_1_0.dll`), zero kernel drivers. Tried briefly in the main menu of Red Dead Redemption 2; gameplay is not verified.
- **Optional drivers**: virtual wired USB DualSense over Bluetooth (`usbip-win2`) so games with native DualSense support get adaptive triggers, lightbar, and 4-ch HD haptics wirelessly, plus optional physical BT controller hiding (`HidHide`). Labels across the app clearly distinguish driverless vs. driver-backed features. See [Optional Drivers](#optional-drivers).
- **PC Control, Start Menu Integration & Diagnostics**: touchpad/gyro/stick cursor & keys (`PS + Options` pause), one-click Start Menu & Windows Search shortcut (no admin rights), one-click factory reset of settings/presets, conflict doctor, and **6 offline languages** (`EN`, `DE`, `RU`, `UK`, `ZH`, `ES`).

### Screenshots
![Live input from a real DualSense](docs/media/demo.gif)

| Pro Stick Curves & Gyro Aiming | Input Test (`Hz` / `ms`, Sticks, Rumble) | Adaptive Triggers & Audio Haptics |
|---|---|---|
| ![Tuning](docs/screenshots/tuning.png) | ![Input Test](docs/screenshots/input-test.png) | ![Triggers](docs/screenshots/triggers.png) |

| DualSense Edge (Paddles & Fn) | DualShock 4 (Experimental) | Switch Pro / Universal HID (Experimental) |
|---|---|---|
| ![DualSense Edge](docs/screenshots/edge.png) | ![DualShock 4](docs/screenshots/dualshock4.png) | ![Switch Pro](docs/screenshots/switch-pro.png) |

## Games (Xbox Mode)
For games that only support Xbox controllers, PadLite copies its local XInput proxy DLL into the chosen game folder (**Games (Xbox)** tab):
- **In-game button prompts remain Xbox**: prompts are drawn by the game itself. If a game natively supports DualSense, do not enable Xbox Mode; connect via USB and disable Steam Input if needed.
- **Do not use with online games or anti-cheat**: PadLite blocks enabling when a known anti-cheat is detected, but the list is not exhaustive.
- May not work with every game; antivirus may warn about a new DLL; disable Steam Input if you see double inputs.
- Tried with a real DualSense in **Red Dead Redemption 2**: input worked in the main menu during a test of a few seconds. Gameplay and rumble are not verified.

## Optional Drivers
Everything else works without them. The **Drivers** page shows which features work right away and which need an install. PadLite downloads nothing until you press the button.

| Feature | Driver | Restart |
|---|---|---|
| **Virtual wired USB DualSense over Bluetooth**: games see your Bluetooth DualSense as wired USB, unlocking wireless native adaptive triggers, lightbar, and 4-ch HD haptics | [usbip-win2](https://github.com/vadimgrn/usbip-win2) 0.9.8.1 (BSD-2) | Usually not needed |
| **Hide the physical Bluetooth controller**: removes double input while the virtual wired DualSense is active | [HidHide](https://github.com/nefarius/HidHide) 1.5.230 (MIT) | Needed |

- The installer comes from the driver author's GitHub releases. Its size and SHA-256 are built into PadLite, so a modified file will not run. Only the installer gets admin rights, through the Windows prompt.
- Virtual wired DualSense over `usbip-win2` is experimental; better keep it off in online games with strict kernel anti-cheat.
- Games see the physical controller again once you turn the feature off or close PadLite. If it stays hidden after a crash, start PadLite.
- During setup HidHide adds its own update check to startup. That is done by its installer, not by PadLite.
- Uninstall the drivers from the Windows app list.
- **Not yet tested on a real DualSense**, see `docs/HARDWARE_CHECKLIST.md`.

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

The 13 MB (DualSense on USB) and +~85 MB (settings window) figures were recorded separately on 2026-12-01. None of these numbers were re-measured for 1.2.1.

*Not yet measured:* CPU with an active DualSense, lightbar animations, mic button, and the daemon with the optional Xbox controller on.

## License
All code and vector UI graphics are licensed under **MIT**. PadLite is not affiliated with Sony; DualSense and PlayStation are trademarks of Sony Interactive Entertainment.

## Support the Author
<a href="https://ko-fi.com/V0K22BGZ58" target="_blank"><img height="36" src="https://storage.ko-fi.com/cdn/kofi3.png?v=6" alt="Buy Me a Coffee at ko-fi.com" /></a>
