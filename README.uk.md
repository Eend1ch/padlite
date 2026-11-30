# PadLite

<p align="center">
  <a href="https://github.com/Eend1ch/padlite/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/Eend1ch/padlite?color=2f6feb"></a>
  <a href="https://github.com/Eend1ch/padlite/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/Eend1ch/padlite/total?color=2f6feb"></a>
  <img alt="License MIT" src="https://img.shields.io/badge/license-MIT-green">
  <img alt="Windows 10/11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078d4">
  <img alt="Rust" src="https://img.shields.io/badge/built%20with-Rust-b7410e">
  <a href="https://github.com/Eend1ch/padlite/stargazers"><img alt="Stars" src="https://img.shields.io/github/stars/Eend1ch/padlite?style=social"></a>
</p>

**DualSense на Windows у ~9 МБ пам'яті — адаптивні тригери, аудіо-хаптика, гіроскоп і криві стиків, без драйверів ядра та без прав адміністратора.**

[English](README.md) | **Українська** | [Русский](README.ru.md)

Безкоштовна відкрита утиліта (**MIT**) для DualSense на Windows — **без драйверів ядра** та **без прав адміністратора**.  
Що перевірено на реальному геймпаді, а що потребує перевірки на залізі, див. у `docs/HARDWARE_CHECKLIST.md`.

![PadLite tour](docs/media/tour.gif)

> **Примітка:** збірка не має цифрового підпису, тому Windows SmartScreen може показати попередження під час першого запуску.

## Завантаження та швидкий старт
> **[⬇ Завантажити PadLite 1.1.1 для Windows x64 (~3.7 МБ, портативний ZIP)](https://github.com/Eend1ch/padlite/releases/latest/download/PadLite-1.1.1-win-x64.zip)**  
> *(або відкрити [усі релізи та контрольні суми SHA-256](https://github.com/Eend1ch/padlite/releases/latest))*

1. Натисніть посилання вище, щоб завантажити `PadLite-1.1.1-win-x64.zip` (портативний архів без інсталятора; увесь вихідний код відкритий у цьому репозиторії).
2. Розпакуйте у будь-яку теку (наприклад, `D:\Apps\PadLite`) і запустіть **`padlite-ui.exe`**.
3. Windows 10/11 (x64) із WebView2 Runtime (уже вбудований у сучасні версії Windows). Без драйверів і прав адміністратора.

## Чому PadLite? (порівняння з DS4Windows та DSX)
| | **PadLite v1.1.1** | **DS4Windows** | **DSX (Steam)** |
|---|---|---|---|
| **Ціна й ліцензія** | **Безкоштовно, відкритий код (MIT)** | Безкоштовно, відкритий код (GPL-3.0) | Платно, закритий код (+ платні DLC) |
| **Драйвери ядра й аудіокабелі** | **0 драйверів ядра · 0 віртуальних кабелів** (без UAC і ризику BSOD) | Потрібні **ViGEmBus + HidHide** | Потрібні **ViGEmBus / VirtualPad + VB-Cable** |
| **Пам'ять у фоні та розмір** | **~9 МБ RAM** (WebView2 повністю вивантажується в треї), **~3.7 МБ** ZIP | ~80–150 МБ (.NET runtime) | ~150–300 МБ + ~600 МБ на диску + Steam |
| **USB Audio Haptics** | **Вбудований бездрайверний WASAPI Loopback** (канали 3 і 4 + захист від петлі) | Немає з коробки | Потрібен віртуальний аудіокабель / DLC |
| **Адаптивні тригери (L2/R2)** | **3 рівні** (Smart Reload + локальний UDP API + Native Passthrough) | Базові статичні пресети | Пресети + UDP API (платний DLC) |
| **Криві стіків, гіроскоп та Edge** | **Криві в реальному часі, мертві зони, Gyro Aiming і пелюстки Edge** | Є (через драйвер ядра) | Є (платно) |
| **Контролери й режим Xbox** | **DualSense** (перевірений) + **Edge, DS4, Switch Pro, Generic HID** (експер.) через локальну XInput DLL | Системний віртуальний геймпад | Системний віртуальний геймпад |

## Можливості (версія 1.1.1)
- **Огляд і адаптивні 3-рівневі схеми**: заряд, жива перевірка кнопок, стіків, тачпада, датчиків, прицільний тест вібрації, реальна частота опитування (`Hz` / `ms`), діагностика дрейфу стіків та адаптивні векторні схеми (DualSense/Edge, DualShock 4, універсальний геймпад) у 3 темах (`Схема`, `Темний`, `Білий`).
- **3-рівневі адаптивні тригери та бездрайверний USB Audio Haptics**: пресети (включно з `Жорсткий упор`), **Tier 1 Smart Reload**, **Tier 2 локальний UDP Telemetry API (`127.0.0.1:6969`, `docs/UDP_API.md`)**, **Tier 3 Native Passthrough**, і **USB Audio Haptics** через WASAPI Loopback (ФНЧ Баттерворта 2-го порядку → канали 3 і 4 із захистом від петлі зворотного зв’язку).
- **Тюнінг стіків, прицілювання гіроскопом і DualSense Edge**: живий SVG-графік кривої відгуку (`Лінійна`, `Точна`, `Агресивна`, власна по 3 точках), радіальні/осьові мертві зони та анти-мертва зона, `Гіроскоп → Правий стік` і `Гіроскоп → Миша`, плюс ремап пелюсток (`LB`/`RB`) і кнопок `Fn1`/`Fn2` на DualSense Edge.
- **Відкриті JSON-профілі та трей без зайвої пам'яті**: 4 стартові пресети (`Default Native Passthrough`, `Competitive FPS`, `Sim Racing`, `Action / RPG`), вибір запущених ігор для автоперемикання (включно з UWP / Game Pass), підменю `Профілі` в треї, експорт/імпорт окремих JSON і повне вивантаження WebView2 при згортанні (**~9 МБ RAM у фоні**).
- **Ігри (Xbox)**: локальна проксі-DLL XInput (`xinput1_3.dll`, `xinput1_4.dll`, `xinput9_1_0.dll`) без драйверів ядра — перевірено на реальній грі **Red Dead Redemption 2 (RDR2)**.
- **Керування ПК, меню «Пуск» і діагностика**: курсор і клавіші Windows (`PS + Options`), додавання в меню «Пуск» та пошук Windows в один клік (без прав адміна), повне скидання всіх налаштувань і пресетів, пошук конфліктів і **6 офлайн-мов** (`EN`, `DE`, `RU`, `UK`, `ZH`, `ES`).

### Скріншоти
![Live input from a real DualSense](docs/media/demo.gif)

| Тюнінг стіків і гіроскопа | Тест вводу (`Hz` / `ms`, стіки, вібрація) | Тригери та USB Audio Haptics |
|---|---|---|
| ![Tuning](docs/screenshots/tuning.png) | ![Input Test](docs/screenshots/input-test.png) | ![Triggers](docs/screenshots/triggers.png) |

| DualSense Edge (пелюстки та Fn) | DualShock 4 (експериментально) | Switch Pro / Universal HID (експериментально) |
|---|---|---|
| ![DualSense Edge](docs/screenshots/edge.png) | ![DualShock 4](docs/screenshots/dualshock4.png) | ![Switch Pro](docs/screenshots/switch-pro.png) |

## Ігри (Xbox)
Для ігор, які розуміють лише Xbox-геймпад, PadLite копіює локальну проксі-DLL XInput у теку вибраної гри (розділ **«Ігри (Xbox)»**):
- **Позначки кнопок у грі залишаться Xbox** — їх малює сама гра. Якщо гра підтримує DualSense напряму, нічого тут не вмикайте: підключіть USB і за потреби вимкніть Steam Input.
- **Не вмикайте в онлайн-іграх та іграх з античітом**: PadLite блокує увімкнення при виявленні відомих античітів, але список не вичерпний.
- Працює не в усіх іграх; антивірус може попередити про нову DLL; при подвійних натисканнях вимкніть Steam Input.
- Перевірено на реальній грі: успішно працює в **Red Dead Redemption 2 (RDR2)**.

## Збірка з вихідного коду
Потрібен Rust (`stable`, MSVC) з цілями `x86_64-pc-windows-msvc` та `i686-pc-windows-msvc` (32-бітна ціль потрібна для 32-бітних ігор: `rustup target add i686-pc-windows-msvc`) і WebView2 Runtime для вікна.

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build.ps1
```

Результат (у `target\release` або `$env:CARGO_TARGET_DIR\release`):
- `padlite-ui.exe`: вікно налаштувань і тестування (закриття вікна не зупиняє фонову службу).
- `padlite-daemon.exe`: легка фонова служба зі значком у треї без вікна консолі. Налаштування: `%APPDATA%\PadLite\config.json`. Автозапуск вимкнено за замовчуванням.
- `padlite.exe`: консольна діагностика та керування (`padlite --help`, `padlite daemon status`, `padlite daemon stop`).
- `xinput\x64\` та `xinput\x86\`: `padlite_xinput.dll` (ординали XInput 1.3/1.4) та `padlite_xinput9_1_0.dll` (точні ординали XInput 9.1.0).

> **Обмеження:** `padlite-daemon` працює лише в одному сеансі Windows одночасно (при швидкому перемиканні користувачів другий екземпляр не запуститься).

### Перевірка проєкту
```powershell
powershell -ExecutionPolicy Bypass -File scripts\check.ps1
```
Запускає `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` та `node --check crates/ui/web/*.js`.

## Споживання ресурсів
Цілі: daemon до 20 МБ working set, ~0% CPU без геймпада, менше 1% одного ядра з активним геймпадом.

### Методика вимірювання
```powershell
powershell -File scripts\budget.ps1 -Seconds 60
```
Вимірює working set / private working set служби, CPU % одного ядра, а також кількість і сумарну пам'ять процесів `padlite-ui` та `msedgewebview2`.

### Виміряно (2026-11-26, Windows 10 22H2, release, 60 с, BT у простої)
| Показник | Результат |
|---|---|
| Working set | 9.06 МБ (середнє й максимум) |
| Private working set | 1.34 МБ (середнє й максимум) |
| CPU (% одного ядра) | 0.000% (0 мс за 60 с) |
| Потоки / Дескриптори | 4 / 165 |
| Процеси UI та WebView2 після закриття | 0 |

*Ще не виміряно:* активний DualSense по USB/BT, анімація підсвітки, кнопка мікрофона, потік вводу.

## Ліцензія
Увесь код і векторна графіка інтерфейсу розповсюджуються під ліцензією **MIT**. Проєкт не пов'язаний із Sony; DualSense і PlayStation — торговельні марки Sony Interactive Entertainment.

## Підтримати автора
<a href="https://ko-fi.com/V0K22BGZ58" target="_blank"><img height="36" src="https://storage.ko-fi.com/cdn/kofi3.png?v=6" alt="Buy Me a Coffee at ko-fi.com" /></a>
