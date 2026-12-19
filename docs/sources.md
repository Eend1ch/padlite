# Источники

Дата обращения: 2026-11-26. Номера `[Sx]` используются в `protocol.md` (номер S9 не используется; S5b = S5).
Ничего не запущено; скачана только фотография (раздел «Изображения»). Код не переносился: из проектов под GPL, MPL и без лицензии взяты только факты о протоколе.
Страницы читались через пересказывающий инструмент или поисковую выдачу.
«Не проверена» в колонке лицензии: перед использованием кода или крейта открыть файл лицензии.

| № | Ссылка | Что взято | Лицензия |
|---|---|---|---|
| S1 | https://raw.githubusercontent.com/torvalds/linux/master/drivers/hid/hid-playstation.c | отчёты, смещения, CRC, калибровка, заряд | GPL-2.0-or-later (только факты) |
| S2 | https://raw.githubusercontent.com/libsdl-org/SDL/main/src/joystick/hidapi/SDL_hidapi_ps5.c | режимы BT, вибрация, лайтбар, частоты | zlib |
| S3 | https://raw.githubusercontent.com/nondebug/dualsense/main/dualsense-explorer.html | простой отчёт BT, смещения, выходной отчёт | не найдена в репозитории (только факты) |
| S4 | https://raw.githubusercontent.com/libsdl-org/SDL/main/include/SDL3/SDL_hints.h | расширенный режим ломает DirectInput | zlib |
| S5 | https://raw.githubusercontent.com/nowrep/dualsensectl/main/main.c | флаги, триггеры, LED, ослабление моторов, feature 0x08 | GPL-2.0-or-later (только факты) |
| S6 | https://raw.githubusercontent.com/libusb/hidapi/master/windows/hid.c | открытие, запись, тип шины, серийная строка в Windows | на выбор: GPL-3, BSD или лицензия HIDAPI |
| S7 | https://github.com/flok/pydualsense (файл https://raw.githubusercontent.com/flok/pydualsense/master/pydualsense/pydualsense.py) | вторая версия смещений (есть расхождения) | MIT |
| S8 | https://gist.github.com/Nielk1/6d54cc2c00d2201ccb8c2720ad7538db | эффекты триггеров | MIT |
| S10 | https://gist.github.com/Swyter/4a4ea4c35dbedd144d22c10a7906facc | feature 0x05 включает расширенный режим | не указана |
| S11 | источник не установлен | зависание потока после 0x05: считать неподтверждённым | нет |
| S12 | https://learn.microsoft.com/en-us/windows-hardware/drivers/hid/sending-hid-reports | WriteFile и HidD_SetOutputReport | документация Microsoft |
| S13 | https://lkml.iu.edu/hypermail/linux/kernel/2604.0/08996.html | кнопки Edge (патч; принят ли, не проверено) | GPL (только факты) |
| S14 | https://learn.microsoft.com/en-us/windows/win32/api/cfgmgr32/nf-cfgmgr32-cm_register_notification | события подключения | документация Microsoft |
| S15 | https://learn.microsoft.com/en-us/windows/win32/api/endpointvolume/nf-endpointvolume-iaudioendpointvolume-setmute | выключение микрофона | документация Microsoft |
| S16 | https://learn.microsoft.com/windows/win32/api/namedpipeapi/nf-namedpipeapi-createnamedpipew | флаги и права named pipe (страница найдена поиском, права по умолчанию перепроверить) | документация Microsoft |
| S17 | https://learn.microsoft.com/en-us/windows/win32/api/shellapi/ns-shellapi-notifyicondataw | уведомление из трея | документация Microsoft |
| S18 | https://learn.microsoft.com/en-us/windows/apps/design/shell/tiles-and-notifications/send-local-toast-desktop-cpp-wrl | toast требует регистрации AUMID | документация Microsoft |
| S19 | https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/bthioctl/ni-bthioctl-ioctl_bth_disconnect_device | IOCTL отключения | документация Microsoft |
| S19b | https://raw.githubusercontent.com/Jays2Kings/DS4Windows/jay/DS4Windows/DS4Library/DS4Device.cs | вызов IOCTL: радио, 8 байт адреса | не проверена (в файле нет заголовка; только факты) |
| S20 | https://learn.microsoft.com/windows/win32/setupapi/run-and-runonce-registry-keys | автозапуск, команда до 260 символов | документация Microsoft |
| S21 | https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwineventhook | смена активного окна, нужен цикл сообщений | документация Microsoft |
| S22 | https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput | ввод, ограничение UIPI | документация Microsoft |
| S23 | https://docs.nefarius.at/projects/ViGEm/End-of-Life/ , https://github.com/nefarius/ViGEmBus | ViGEmBus закрыт; установщик 1.22.0 | BSD-3-Clause |
| S24 | https://github.com/nefarius/HidHide | драйвер-фильтр скрытия устройств; IOCTL и поведение списков по исходникам выпуска 1.5.230 | MIT |
| S25 | https://github.com/egormanga/SAxense , https://drqp.readthedocs.io/en/latest/_sources/Dev/saxense-feasibility.md.txt | HD-вибрация по BT, VID/PID | SAxense: MPL-2.0; обзор: не проверена |
| S26 | https://www.notebookcheck.net/DualSense-PS5-controller-gains-haptics-over-Bluetooth-on-PC-closing-gap-with-Xbox.1321356.0.html | DSX эмулирует проводное подключение (платный, закрытый) | статья |
| S27 | https://docs.rs/hidapi/latest/hidapi/ | крейт hidapi 2.6.7 | MIT |
| S28 | https://docs.rs/crate/tray-icon/latest | крейт tray-icon 0.27.0, нужен цикл событий | MIT или Apache-2.0 |
| S29 | поиск 2026-11-26 (ссылки нет) | протокол профилей Edge не найден | нет |
| S30 | https://www.winehq.org/pipermail/wine-devel/2022-January/205311.html (и соседние письма ветки) | переход в расширенный режим односторонний, ломает DirectInput (про DS4/DualSense) | архив рассылки |
| S31 | https://www.winehq.org/pipermail/wine-devel/2022-July/222742.html | USB-звук: 4 канала, задние для вибрации | архив рассылки |
| S32 | https://gist.github.com/DJm00n/f5e3062d54cc675827e5578f904efe0d | вибрация через каналы 3-4 | не проверена |
| S33 | https://github.com/Alia5/VIIPER | виртуальные устройства через usbip-win2 (подписанный драйвер) | не проверена |
| S34 | https://learn.microsoft.com/en-us/windows/console/setconsolectrlhandler , https://learn.microsoft.com/en-us/windows/console/handlerroutine | Ctrl+C и закрытие консоли, срок на уборку (по памяти, страницы в волне 2 не открывались) | документация Microsoft |
| S35 | https://learn.microsoft.com/en-us/windows/win32/api/mmdeviceapi/nn-mmdeviceapi-immnotificationclient | правила колбэков: не блокироваться, отписываться вне колбэка (по памяти, страница в волне 2 не открывалась) | документация Microsoft |
| S36 | https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shell_notifyiconw , https://learn.microsoft.com/en-us/windows/win32/shutdown/wm-endsession , https://learn.microsoft.com/en-us/windows/win32/api/psapi/nf-psapi-queryworkingset | значок версии 4 и `TaskbarCreated`, завершение сеанса, замер private working set (по памяти, страницы в волне 3 не открывались) | документация Microsoft |

Не открылись или не пригодились: https://github.com/Ohjurot/DualSense-Windows (MIT),
https://controllers.fandom.com/wiki/Sony_DualSense (HTTP 402).

Лицензии по `Cargo.toml` скачанных крейтов (волна 1): `hidapi` 2.6.7 MIT; `windows-sys` 0.61.2 и `crc32fast`
MIT или Apache-2.0. Лицензии `windows`, `serde`, `tauri`, `tokio` не проверялись: проверить при добавлении.

Код `hidapi` 2.6.7 (`src/windows_native`) прочитан: перечисление и открытие не делают feature-запросов и записей;
чтение feature ждёт ответа без таймаута. Поведение самой Windows и геймпада на железе не проверено.

Волна 2: добавлены крейты `windows` и `windows-core` 0.62 (MIT или Apache-2.0 по `Cargo.toml`). Прочитан код крейта
`windows` (сигнатуры Core Audio) и `hidapi` 2.6.7 (`write`: дополнение буфера, ожидание записи до 1 с).

Волна 3: добавлены крейты `serde` и `serde_json` (MIT или Apache-2.0 по `Cargo.toml`).

Волна 4: добавлены крейты `tauri` 2.13.0 и `tauri-build` 2.8.0 (Apache-2.0 или MIT по `cargo info`). Окно,
разрешения и CSP настроены по памяти о Tauri 2, страницы документации не открывались. Значок свой
(`crates/ui/icons/make-icon.ps1`).

## Изображения
- В версии 1.0.0 растровое изображение `crates/ui/web/dualsense.webp` (ранее взятое с Wikimedia Commons под CC BY-SA 4.0, автор Chris Woodrich) удалено из дистрибутива и заменено на собственную процедурную векторную SVG-схему в `crates/ui/web/pad.js` (лицензия MIT, без товарных знаков Sony на центральной кнопке Home).
- Названия DualSense и PlayStation принадлежат Sony; проект с Sony не связан.

## XInput (волна 5А)
Прототипы, структуры и коды ошибок прокси-DLL (`crates/xinput`) записаны по памяти о `Xinput.h` из Windows SDK и
документации Microsoft, страницы не открывались. Ординалы экспортов сверены `dumpbin /exports` с системными
`xinput1_4.dll` и `xinput9_1_0.dll` (только чтение). Чужой код не копировался.

## Окна, мышь и клавиатура (волна 5)
`SetWinEventHook`, `QueryFullProcessImageNameW`, `SendInput` и коды клавиш записаны по памяти о Windows SDK и
документации Microsoft, страницы не открывались. Чужой код не копировался.

## Необязательные драйверы, DSU и виртуальный DualSense (волна 6)
- **DSU / Cemuhook**: спецификация [v1993/cemuhook-protocol](https://github.com/v1993/cemuhook-protocol) (`README.md`, версия 1001, `0x100000`–`0x100002`, `0x110001`–`0x110002`).
- **Bluetooth-хаптика `0x32`/`0x33` и дескрипторы USB DualSense**: справочный проект [SURTUR-00/DS-HapticLink](https://github.com/SURTUR-00/DS-HapticLink) (лицензия **MIT**) — форматы подпакетов `0x11`/`0x12`, реальные USB-дескрипторы Sony DualSense (`VID 0x054C, PID 0x0CE6`, UAC1 4-ch 48 кГц + HID), защита от опасных feature `0x08` и `0x0A` по Bluetooth.
- **Протокол USB/IP v1.1.1**: документация ядра Linux (`docs/usb/usbip_protocol.html`).
- **Установщики драйверов**: суммы SHA-256 и размеры сверены с официальными релизами GitHub и манифестами [winget-pkgs](https://github.com/microsoft/winget-pkgs):
  - [vadimgrn/usbip-win2](https://github.com/vadimgrn/usbip-win2) `v.0.9.8.1` (лицензия **BSD-2-Clause**, WHQL-подпись, установщик Inno Setup x64 и arm64);
  - [nefarius/HidHide](https://github.com/nefarius/HidHide) `1.5.230` (лицензия **MIT**, Advanced Installer x64).
- Устаревший ViGEmBus и крейт `vigem-client` удалены из проекта. Код HidHide не копировался, взяты только факты.
