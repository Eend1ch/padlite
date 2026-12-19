# PadLite

<p align="center">
  <a href="https://github.com/Eend1ch/padlite/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/Eend1ch/padlite?color=2f6feb"></a>
  <a href="https://github.com/Eend1ch/padlite/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/Eend1ch/padlite/total?color=2f6feb"></a>
  <img alt="License MIT" src="https://img.shields.io/badge/license-MIT-green">
  <img alt="Windows 10/11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078d4">
  <img alt="Rust" src="https://img.shields.io/badge/built%20with-Rust-b7410e">
  <a href="https://github.com/Eend1ch/padlite/stargazers"><img alt="Stars" src="https://img.shields.io/github/stars/Eend1ch/padlite?style=social"></a>
</p>

**Адаптивные триггеры, аудио-хаптика, гироскоп и кривые стиков для DualSense на Windows. Фоновой службе хватает ~9 МБ памяти, основные функции работают без драйверов ядра и прав администратора.**

[English](README.md) | [Українська](README.uk.md) | **Русский**

Бесплатная открытая утилита (**MIT**) для DualSense на Windows. Основные функции работают **без драйверов ядра** и **без прав администратора**.  
Что проверено на реальном геймпаде, а что требует проверки на железе, см. в `docs/HARDWARE_CHECKLIST.md`.

![PadLite tour](docs/media/tour.gif)

> **Примечание:** сборка не подписана, поэтому Windows SmartScreen может предупредить при первом запуске.

## Скачать и запустить
> **[⬇ Скачать PadLite 1.2.1 для Windows x64 (~4,5 МБ, портативный ZIP)](https://github.com/Eend1ch/padlite/releases/latest/download/PadLite-1.2.1-win-x64.zip)**  
> *(или открыть [все релизы и контрольные суммы SHA-256](https://github.com/Eend1ch/padlite/releases/latest))*

1. Нажмите на ссылку выше, чтобы скачать `PadLite-1.2.1-win-x64.zip` (портативный архив без установщика; весь исходный код открыт в этом репозитории).
2. Распакуйте в любую папку (например, `D:\Apps\PadLite`) и запустите **`padlite-ui.exe`**.
3. Windows 10/11 (x64) с WebView2 Runtime (предустановлен в современных версиях Windows). Основные функции работают без драйверов и прав администратора.

## Почему PadLite? (сравнение с DS4Windows и DSX)
Данные о конкурентах взяты с их публичных страниц 2026-11-26 (источники: [`docs/competitors.md`](docs/competitors.md)). Цифры PadLite мы мерили сами. Если нашли ошибку, откройте issue.

| | **PadLite 1.2.1** | **[DS4Windows](https://github.com/schmaldeo/DS4Windows)** | **[DSX](https://store.steampowered.com/app/1812620/DSX/)** |
|---|---|---|---|
| **Цена и лицензия** | Бесплатно, MIT | Бесплатно, GPL-3.0 (репозиторий в архиве с 2026-03-05) | Платно, закрытый код, платный DLC DSX+ |
| **Драйверы и права администратора** | **Не нужны** для основных функций. По желанию: [usbip-win2 и HidHide](#необязательные-драйверы) для виртуального проводного DualSense по Bluetooth | Драйвер ViGEmBus, .NET 8 | Драйверы виртуального геймпада |
| **Память** | Замеры до 1.2.0. Фоновая служба: **9 МБ** без нагрузки (BT), **13 МБ** с DualSense по USB. Окно настроек: **+~85 МБ** (WebView2), пока открыто; освобождается при закрытии | Цифр не опубликовано | Цифр не опубликовано; пользователи сообщали о [2-4% CPU без геймпада](https://steamcommunity.com/app/1812620/discussions/0/603018861670881245/) и [утечке памяти](https://steamcommunity.com/app/1812620/discussions/0/4625853071149339102/) (разработчик признал) |
| **Размер** | ZIP ~4,5 МБ, без установки | - | ~600 МБ (данные разработчика) |
| **Аудио-хаптика** | **По USB и по Bluetooth** через WASAPI loopback (4-ch USB / HID `0x32`/`0x33` BT), **без драйверов и виртуальных кабелей** | В README не указана | По Bluetooth в платном DLC DSX+ |
| **Адаптивные триггеры и нативный DualSense по BT** | Пресеты + UDP API + опциональный виртуальный USB DualSense по BT (`usbip-win2`, эксперимент.) | В README не указаны | Есть (платно) |
| **Эмуляторы (DSU) и режим Xbox** | Встроенный бесдрайверный **DSU-сервер** (`127.0.0.1:26760`) + прокси-DLL XInput для отдельной игры без драйверов | DSU + виртуальный Xbox (ViGEmBus) | Виртуальный геймпад |
| **Проверено на железе** | DualSense по USB и BT, частично ([чек-лист](docs/HARDWARE_CHECKLIST.md)). Edge, DS4, Switch Pro: экспериментально, на железе не проверялись | - | - |

## Возможности (версия 1.2.1)
- **Обзор и адаптивные 3-уровневые схемы**: заряд, живая проверка кнопок, стиков, тачпада, датчиков, прицельный тест вибрации, реальная частота опроса (`Hz` / `ms`), диагностика дрейфа стиков и адаптивные векторные схемы (DualSense/Edge, DualShock 4, универсальный геймпад) в 3 темах (`Схема`, `Тёмный`, `Белый`).
- **3-уровневые адаптивные триггеры и бесдрайверная аудио-хаптика (USB и Bluetooth)**: пресеты (включая `Жёсткий упор`), **Tier 1 Smart Reload**, **Tier 2 локальный UDP Telemetry API (`127.0.0.1:6969`, `docs/UDP_API.md`)**, **Tier 3 Native Passthrough**, и **бесдрайверная аудио-хаптика** на базе WASAPI Loopback как по **USB (4-ch 48 кГц)**, так и по **Bluetooth (3 кГц HID `0x32`/`0x33`)** с защитой от петли обратной связи.
- **Встроенный бесдрайверный сервер DSU / Cemuhook (`127.0.0.1:26760`)**: передаёт кнопки, стики, тачпад, акселерометр, гироскоп и вибрацию напрямую в эмуляторы (Cemu, Ryujinx, Dolphin, RPCS3) без единого драйвера ядра.
- **Тюнинг стиков, прицеливание гироскопом и DualSense Edge**: живой SVG-график кривой отклика (`Линейная`, `Точная`, `Агрессивная`, своя по 3 точкам), радиальные/осевые мёртвые зоны и анти-мёртвая зона, `Гироскоп → Правый стик` и `Гироскоп → Мышь`, плюс ремап лепестков (`LB`/`RB`) и кнопок `Fn1`/`Fn2` на DualSense Edge.
- **Открытые JSON-профили и трей без лишней памяти**: 4 стартовых пресета (`Default Native Passthrough`, `Competitive FPS`, `Sim Racing`, `Action / RPG`), выбор запущенных игр для автопереключения (включая UWP / Game Pass), подменю `Профили` в трее, экспорт/импорт отдельных JSON и полная выгрузка WebView2 при закрытии окна (**~9 МБ RAM в фоне**).
- **Игры (Xbox)**: локальная прокси-DLL XInput (`xinput1_3.dll`, `xinput1_4.dll`, `xinput9_1_0.dll`) без драйверов ядра. Коротко проверено в главном меню Red Dead Redemption 2; сам игровой процесс не проверялся.
- **Необязательные драйверы**: виртуальный проводной USB DualSense по Bluetooth (`usbip-win2`) для родных триггеров, подсветки и 4-канальной HD-хаптики игр без провода, а также опциональное скрытие физического BT-геймпада (`HidHide`). Метки в интерфейсе чётко разделяют бесдрайверные функции и требующие установки. См. [раздел ниже](#необязательные-драйверы).
- **Управление ПК, меню «Пуск» и диагностика**: управление курсором и клавишами (`PS + Options`), добавление в меню «Пуск» и поиск Windows в один клик (без прав админа), полный сброс всех настроек и пресетов, поиск конфликтов и **6 офлайн-языков** (`EN`, `DE`, `RU`, `UK`, `ZH`, `ES`).

### Скриншоты
![Live input from a real DualSense](docs/media/demo.gif)

| Тюнинг стиков и гироскопа | Тест ввода (`Hz` / `ms`, стики, вибрация) | Триггеры и USB Audio Haptics |
|---|---|---|
| ![Tuning](docs/screenshots/tuning.png) | ![Input Test](docs/screenshots/input-test.png) | ![Triggers](docs/screenshots/triggers.png) |

| DualSense Edge (лепестки и Fn) | DualShock 4 (экспериментально) | Switch Pro / Universal HID (экспериментально) |
|---|---|---|
| ![DualSense Edge](docs/screenshots/edge.png) | ![DualShock 4](docs/screenshots/dualshock4.png) | ![Switch Pro](docs/screenshots/switch-pro.png) |

## Игры (Xbox)
Для игр, понимающих только Xbox-геймпад, PadLite кладёт локальную прокси-DLL XInput в папку выбранной игры (раздел **«Игры (Xbox)»**):
- **Значки в такой игре останутся Xbox**: их рисует сама игра. Если игра поддерживает DualSense напрямую, здесь ничего не включайте, подключите USB и при необходимости отключите Steam Input.
- **Не для онлайн-игр и игр с античитом**: возможна блокировка. При найденном античите включение запрещено, но список античитов неполон.
- Помогает не во всех играх; антивирус может предупредить о новой DLL; при двойных нажатиях отключите Steam Input.
- Проверено с настоящим DualSense в **Red Dead Redemption 2**: ввод работал в главном меню, тест длился несколько секунд. Игровой процесс и вибрация не проверены.

## Необязательные драйверы
Всё остальное работает без них. Раздел **«Драйверы»** показывает, какие функции доступны сразу, а какие требуют установки. Без нажатия кнопки PadLite ничего не скачивает.

| Функция | Драйвер | Перезагрузка |
|---|---|---|
| **Виртуальный проводной USB DualSense по Bluetooth**: игры видят ваш Bluetooth DualSense как проводной USB — работают родные адаптивные триггеры, подсветка и 4-канальная HD-хаптика без провода | [usbip-win2](https://github.com/vadimgrn/usbip-win2) 0.9.8.1 (BSD-2) | Обычно не нужна |
| **Спрятать физический Bluetooth-геймпад**: убирает двойной ввод, пока работает виртуальный проводной DualSense | [HidHide](https://github.com/nefarius/HidHide) 1.5.230 (MIT) | Нужна |

- Установщик скачивается с GitHub автора драйвера. Его размер и SHA-256 вшиты в PadLite, изменённый файл не запустится. Права администратора получает только установщик, через запрос Windows.
- Виртуальный проводной DualSense через `usbip-win2` — экспериментальная функция; в онлайн-играх со строгим ядерным античитом лучше отключать.
- Физический геймпад снова виден играм, когда вы выключаете функцию или закрываете PadLite. Если после сбоя он остался скрытым, запустите PadLite.
- HidHide при установке добавляет в автозапуск свою проверку обновлений. Это делает его установщик, не PadLite.
- Удаляются драйверы через список программ Windows.
- **На настоящем DualSense эти функции ещё не проверены**, см. `docs/HARDWARE_CHECKLIST.md`.

## Сборка
Нужен Rust (`stable`, MSVC) с целями `x86_64-pc-windows-msvc` и `i686-pc-windows-msvc` (вторая нужна для 32-битных игр: `rustup target add i686-pc-windows-msvc`) и WebView2 Runtime для окна.

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build.ps1
```

Результат (в `target\release` или `$env:CARGO_TARGET_DIR\release`):
- `padlite-ui.exe`: окно настроек и проверки (закрытие окна не останавливает фоновую службу).
- `padlite-daemon.exe`: фоновая программа со значком в трее без окна консоли. Настройки: `%APPDATA%\PadLite\config.json`. Автозапуск выключен по умолчанию.
- `padlite.exe`: консольная диагностика и управление (`padlite --help`, `padlite daemon status`, `padlite daemon stop`).
- `xinput\x64\` и `xinput\x86\`: `padlite_xinput.dll` (ординалы XInput 1.3/1.4) и `padlite_xinput9_1_0.dll` (точные ординалы XInput 9.1.0).

> **Ограничение:** `padlite-daemon` одновременно работает только в одном сеансе Windows (при быстром переключении пользователей второй экземпляр не запустится).

### Проверка проекта
```powershell
powershell -ExecutionPolicy Bypass -File scripts\check.ps1
```
Запускает `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` и `node --check crates/ui/web/*.js`.

## Ресурсы
Цели: daemon до 20 МБ working set, ~0% CPU без геймпада, меньше 1% одного ядра с геймпадом.

### Методика
```powershell
powershell -File scripts\budget.ps1 -Seconds 60
```
Измеряет working set / private working set службы, CPU % одного ядра, а также число и суммарную память процессов `padlite-ui` и `msedgewebview2`.

### Измерено (2026-11-26, Windows 10 22H2, release, 60 с, BT в простое)
| Показатель | Результат |
|---|---|
| Working set | 9.06 МБ (среднее и максимум) |
| Private working set | 1.34 МБ (среднее и максимум) |
| CPU (% одного ядра) | 0.000% (0 мс за 60 с) |
| Потоки / Дескрипторы | 4 / 165 |
| Процессы UI и WebView2 после закрытия | 0 |

Цифры 13 МБ (DualSense по USB) и +~85 МБ (окно настроек) записаны отдельно 2026-12-01. Для 1.2.1 замеры не повторялись.

*Не измерено:* CPU с работающим DualSense, анимация подсветки, кнопка микрофона, служба с включённым Xbox-геймпадом для всех игр.

## Лицензии
Весь код и векторная графика интерфейса: **MIT**. Проект не связан с Sony; DualSense и PlayStation являются товарными знаками Sony Interactive Entertainment.

## Поддержать автора
<a href="https://ko-fi.com/V0K22BGZ58" target="_blank"><img height="36" src="https://storage.ko-fi.com/cdn/kofi3.png?v=6" alt="Buy Me a Coffee at ko-fi.com" /></a>
