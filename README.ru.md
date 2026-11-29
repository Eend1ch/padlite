# PadLite

[English](README.md) | [Українська](README.uk.md) | **Русский**

Бесплатная открытая утилита (**MIT**) для DualSense на Windows — **без драйверов ядра** и **без прав администратора**.  
Что проверено на реальном геймпаде, а что требует проверки на железе, см. в `docs/HARDWARE_CHECKLIST.md`.

![PadLite Overview](docs/screenshots/overview.png)

> **Примечание:** сборка не подписана, поэтому Windows SmartScreen может предупредить при первом запуске.

## Скачать и запустить
> **[⬇ Скачать PadLite 1.0.1 для Windows x64 (~3.7 МБ, портативный ZIP)](https://github.com/Eend1ch/padlite/releases/latest/download/PadLite-1.0.1-win-x64.zip)**  
> *(или открыть [все релизы и контрольные суммы SHA-256](https://github.com/Eend1ch/padlite/releases/latest))*

1. Нажмите на ссылку выше, чтобы скачать `PadLite-1.0.1-win-x64.zip` (портативный архив без установщика; весь исходный код открыт в этом репозитории).
2. Распакуйте в любую папку (например, `D:\Apps\PadLite`) и запустите **`padlite-ui.exe`**.
3. Windows 10/11 (x64) с WebView2 Runtime (предустановлен в современных версиях Windows). Без драйверов и прав администратора.

## Почему PadLite? (сравнение с DS4Windows и DSX)
| | **PadLite** | **DS4Windows** | **DSX (Steam)** |
|---|---|---|---|
| **Цена и лицензия** | Бесплатно, открытый код (**MIT**) | Бесплатно, открытый код (GPL-3.0) | Платно, закрытый код (+ платный DLC) |
| **Драйверы ядра и админ** | **Не нужны** (без UAC и риска BSOD) | Нужны (ViGEmBus, HidHide) | Нужны (драйверы виртуального пада) |
| **Память и размер** | **~9 МБ RAM** в фоне, **~3.7 МБ** ZIP | .NET runtime, тяжелее в фоне | ~600 МБ на диске, привязка к Steam |
| **Режим игр (Xbox)** | Локальная прокси-DLL XInput на игру | Системный виртуальный геймпад | Системный виртуальный геймпад |

## Возможности (версия 1.0.1)
- **Обзор и Тест ввода**: заряд, живая проверка кнопок, стиков, тачпада, датчиков, прицельный тест вибрации, реальная частота опроса (`Hz` / `ms`) и диагностика дрейфа стиков на векторной 3D-схеме DualSense (3 темы корпуса: Схема, Тёмный, Белый).
- **Подсветка и Адаптивные триггеры**: цвет, эффекты «дыхание» / «радуга», 5 индикаторов игрока, адаптивные триггеры L2/R2 и сброс настроек к поведению игры/геймпада.
- **Профили**: автопереключение по активной программе (включая UWP / Xbox Game Pass), быстрый выбор профиля из трея, импорт и экспорт JSON.
- **Игры (Xbox)**: DualSense как Xbox-геймпад в старых играх через локальную XInput DLL (`xinput1_3.dll`, `xinput1_4.dll` и `xinput9_1_0.dll` с точными ординалами) без драйверов ядра.
- **Управление ПК**: курсор и клавиши Windows с тачпада, гироскопа, стика и кнопок (пауза `PS + Options`, защита от залипания клавиш за 2 с тишины Bluetooth).
- **Диагностика**: поиск конфликтов (`Steam Input`, `DS4Windows`, `DSX`, `HidHide`, режим Bluetooth, Xbox Game Bar).
- **5 офлайн-языков интерфейса**: English, Русский, Українська, 简体中文, Español (без внешних ресурсов, строгий CSP).

### Скриншоты
| Тест ввода (`Hz` / `ms`, стики, вибрация) | Подсветка и индикаторы | Адаптивные триггеры |
|---|---|---|
| ![Input Test](docs/screenshots/input-test.png) | ![Lighting](docs/screenshots/lighting.png) | ![Triggers](docs/screenshots/triggers.png) |

## Игры (Xbox)
Для игр, понимающих только Xbox-геймпад, PadLite кладёт локальную прокси-DLL XInput в папку выбранной игры (раздел **«Игры (Xbox)»**):
- **Значки в такой игре останутся Xbox**: их рисует сама игра. Если игра поддерживает DualSense напрямую, здесь ничего не включайте — подключите USB и при необходимости отключите Steam Input.
- **Не для онлайн-игр и игр с античитом**: возможна блокировка. При найденном античите включение запрещено, но список античитов неполон.
- Помогает не во всех играх; антивирус может предупредить о новой DLL; при двойных нажатиях отключите Steam Input.
- Проверено на реальной игре: успешно работает в **Red Dead Redemption 2 (RDR2)**.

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

*Не измерено:* работающий геймпад (USB/BT), анимация подсветки, кнопка микрофона, активный поток ввода.

## Лицензии
Весь код и векторная графика интерфейса: **MIT**. Проект не связан с Sony; DualSense и PlayStation — товарные знаки Sony Interactive Entertainment.

## Поддержать автора
<a href="https://ko-fi.com/V0K22BGZ58" target="_blank"><img height="36" src="https://storage.ko-fi.com/cdn/kofi3.png?v=6" alt="Buy Me a Coffee at ko-fi.com" /></a>
