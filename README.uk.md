# PadLite

<p align="center">
  <a href="https://github.com/Eend1ch/padlite/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/Eend1ch/padlite?color=2f6feb"></a>
  <a href="https://github.com/Eend1ch/padlite/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/Eend1ch/padlite/total?color=2f6feb"></a>
  <img alt="License MIT" src="https://img.shields.io/badge/license-MIT-green">
  <img alt="Windows 10/11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078d4">
  <img alt="Rust" src="https://img.shields.io/badge/built%20with-Rust-b7410e">
  <a href="https://github.com/Eend1ch/padlite/stargazers"><img alt="Stars" src="https://img.shields.io/github/stars/Eend1ch/padlite?style=social"></a>
</p>

**Адаптивні тригери, аудіо-хаптика, гіроскоп і криві стиків для DualSense на Windows. Фоновій службі вистачає ~9 МБ пам'яті, основні функції працюють без драйверів ядра й прав адміністратора.**

[English](README.md) | **Українська** | [Русский](README.ru.md)

Безкоштовна відкрита утиліта (**MIT**) для DualSense на Windows. Основні функції працюють **без драйверів ядра** та **без прав адміністратора**.  
Що перевірено на реальному геймпаді, а що потребує перевірки на залізі, див. у `docs/HARDWARE_CHECKLIST.md`.

![PadLite tour](docs/media/tour.gif)

> **Примітка:** збірка не має цифрового підпису, тому Windows SmartScreen може показати попередження під час першого запуску.

## Завантаження та швидкий старт
> **[⬇ Завантажити PadLite 1.2.1 для Windows x64 (~4,5 МБ, портативний ZIP)](https://github.com/Eend1ch/padlite/releases/latest/download/PadLite-1.2.1-win-x64.zip)**  
> *(або відкрити [усі релізи та контрольні суми SHA-256](https://github.com/Eend1ch/padlite/releases/latest))*

1. Натисніть посилання вище, щоб завантажити `PadLite-1.2.1-win-x64.zip` (портативний архів без інсталятора; увесь вихідний код відкритий у цьому репозиторії).
2. Розпакуйте у будь-яку теку (наприклад, `D:\Apps\PadLite`) і запустіть **`padlite-ui.exe`**.
3. Windows 10/11 (x64) із WebView2 Runtime (уже вбудований у сучасні версії Windows). Основні функції працюють без драйверів і прав адміністратора.

## Чому PadLite? (порівняння з DS4Windows та DSX)
Дані про конкурентів узято з їхніх публічних сторінок 2026-11-26 (джерела: [`docs/competitors.md`](docs/competitors.md)). Цифри PadLite ми міряли самі. Якщо знайшли помилку, відкрийте issue.

| | **PadLite 1.2.1** | **[DS4Windows](https://github.com/schmaldeo/DS4Windows)** | **[DSX](https://store.steampowered.com/app/1812620/DSX/)** |
|---|---|---|---|
| **Ціна й ліцензія** | Безкоштовно, MIT | Безкоштовно, GPL-3.0 (репозиторій в архіві з 2026-03-05) | Платно, закритий код, платний DLC DSX+ |
| **Драйвери й права адміністратора** | **Не потрібні** для основних функцій. За бажанням: [usbip-win2 і HidHide](#необовязкові-драйвери) для віртуального дротового DualSense через Bluetooth | Драйвер ViGEmBus, .NET 8 | Драйвери віртуального геймпада |
| **Пам'ять** | Заміри до 1.2.0. Фонова служба: **9 МБ** без навантаження (BT), **13 МБ** з DualSense по USB. Вікно налаштувань: **+~85 МБ** (WebView2), поки відкрите; звільняється при закритті | Цифр не опубліковано | Цифр не опубліковано; користувачі повідомляли про [2-4% CPU без геймпада](https://steamcommunity.com/app/1812620/discussions/0/603018861670881245/) і [витік пам'яті](https://steamcommunity.com/app/1812620/discussions/0/4625853071149339102/) (розробник визнав) |
| **Розмір** | ZIP ~4,5 МБ, без встановлення | - | ~600 МБ (дані розробника) |
| **Аудіо-хаптика** | **По USB і по Bluetooth** через WASAPI loopback (4-ch USB / HID `0x32`/`0x33` BT), **без драйверів і віртуальних кабелів** | У README не вказана | По Bluetooth у платному DLC DSX+ |
| **Адаптивні тригери й нативний DualSense по BT** | Пресети + UDP API + опційний віртуальний USB DualSense по BT (`usbip-win2`, експерим.) | У README не вказані | Є (платно) |
| **Емулятори (DSU) та режим Xbox** | Вбудований бездрайверний **DSU-сервер** (`127.0.0.1:26760`) + проксі-DLL XInput для окремої гри без драйверів | DSU + віртуальний Xbox (ViGEmBus) | Віртуальний геймпад |
| **Перевірено на залізі** | DualSense по USB і BT, частково ([чек-лист](docs/HARDWARE_CHECKLIST.md)). Edge, DS4, Switch Pro: експериментально, на залізі не перевірялися | - | - |

## Можливості (версія 1.2.1)
- **Огляд і адаптивні 3-рівневі схеми**: заряд, жива перевірка кнопок, стіків, тачпада, датчиків, прицільний тест вібрації, реальна частота опитування (`Hz` / `ms`), діагностика дрейфу стіків та адаптивні векторні схеми (DualSense/Edge, DualShock 4, універсальний геймпад) у 3 темах (`Схема`, `Темний`, `Білий`).
- **3-рівневі адаптивні тригери та бездрайверна аудіо-хаптика (USB і Bluetooth)**: пресети (включно з `Жорсткий упор`), **Tier 1 Smart Reload**, **Tier 2 локальний UDP Telemetry API (`127.0.0.1:6969`, `docs/UDP_API.md`)**, **Tier 3 Native Passthrough**, і **бездрайверна аудіо-хаптика** через WASAPI Loopback як по **USB (4-ch 48 кГц)**, так і по **Bluetooth (3 кГц HID `0x32`/`0x33`)** із захистом від петлі зворотного зв’язку.
- **Вбудований бездрайверний сервер DSU / Cemuhook (`127.0.0.1:26760`)**: передає кнопки, стіки, тачпад, акселерометр, гіроскоп і вібрацію напряму в емулятори (Cemu, Ryujinx, Dolphin, RPCS3) без драйверів ядра.
- **Тюнінг стіків, прицілювання гіроскопом і DualSense Edge**: живий SVG-графік кривої відгуку (`Лінійна`, `Точна`, `Агресивна`, власна по 3 точках), радіальні/осьові мертві зони та анти-мертва зона, `Гіроскоп → Правий стік` і `Гіроскоп → Миша`, плюс ремап пелюсток (`LB`/`RB`) і кнопок `Fn1`/`Fn2` на DualSense Edge.
- **Відкриті JSON-профілі та трей без зайвої пам'яті**: 4 стартові пресети (`Default Native Passthrough`, `Competitive FPS`, `Sim Racing`, `Action / RPG`), вибір запущених ігор для автоперемикання (включно з UWP / Game Pass), підменю `Профілі` в треї, експорт/імпорт окремих JSON і повне вивантаження WebView2 при закритті вікна (**~9 МБ RAM у фоні**).
- **Ігри (Xbox)**: локальна проксі-DLL XInput (`xinput1_3.dll`, `xinput1_4.dll`, `xinput9_1_0.dll`) без драйверів ядра. Коротко перевірено в головному меню Red Dead Redemption 2; сам ігровий процес не перевірявся.
- **Необов'язкові драйвери**: віртуальний дротовий USB DualSense через Bluetooth (`usbip-win2`) для рідних тригерів, підсвітки й 4-канальної HD-хаптики ігор без дроту, а також опційне приховування фізичного BT-геймпада (`HidHide`). Мітки в інтерфейсі чітко розділяють бездрайверні функції та функції з драйверами. Див. [розділ нижче](#необовязкові-драйвери).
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
- **Позначки кнопок у грі залишаться Xbox**: їх малює сама гра. Якщо гра підтримує DualSense напряму, нічого тут не вмикайте: підключіть USB і за потреби вимкніть Steam Input.
- **Не вмикайте в онлайн-іграх та іграх з античітом**: PadLite блокує увімкнення при виявленні відомих античітів, але список не вичерпний.
- Працює не в усіх іграх; антивірус може попередити про нову DLL; при подвійних натисканнях вимкніть Steam Input.
- Перевірено зі справжнім DualSense у **Red Dead Redemption 2**: ввід працював у головному меню, тест тривав кілька секунд. Ігровий процес і вібрація не перевірені.

## Необов'язкові драйвери
Усе інше працює без них. Розділ **«Драйвери»** показує, які функції доступні одразу, а які потребують встановлення. Без натискання кнопки PadLite нічого не завантажує.

| Функція | Драйвер | Перезавантаження |
|---|---|---|
| **Віртуальний дротовий USB DualSense через Bluetooth**: ігри бачать ваш Bluetooth DualSense як дротовий USB — працюють рідні адаптивні тригери, підсвітка й 4-канальна HD-хаптика без дроту | [usbip-win2](https://github.com/vadimgrn/usbip-win2) 0.9.8.1 (BSD-2) | Зазвичай не потрібне |
| **Сховати фізичний Bluetooth-геймпад**: прибирає подвійний ввід, поки працює віртуальний дротовий DualSense | [HidHide](https://github.com/nefarius/HidHide) 1.5.230 (MIT) | Потрібне |

- Інсталятор завантажується з GitHub автора драйвера. Його розмір і SHA-256 вшиті в PadLite, змінений файл не запуститься. Права адміністратора отримує лише інсталятор, через запит Windows.
- Віртуальний дротовий DualSense через `usbip-win2` — експериментальна функція; в онлайн-іграх із суворим ядерним античитом краще вимикати.
- Ігри знову бачать фізичний геймпад, коли ви вимикаєте функцію або закриваєте PadLite. Якщо після збою він залишився прихованим, запустіть PadLite.
- HidHide під час встановлення додає в автозапуск свою перевірку оновлень. Це робить його інсталятор, не PadLite.
- Драйвери видаляються через список програм Windows.
- **На справжньому DualSense ці функції ще не перевірені**, див. `docs/HARDWARE_CHECKLIST.md`.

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

Цифри 13 МБ (DualSense по USB) і +~85 МБ (вікно налаштувань) записані окремо 2026-12-01. Для 1.2.1 заміри не повторювалися.

*Ще не виміряно:* CPU з активним DualSense, анімація підсвітки, кнопка мікрофона, служба з увімкненим Xbox-геймпадом для всіх ігор.

## Ліцензія
Увесь код і векторна графіка інтерфейсу розповсюджуються під ліцензією **MIT**. Проєкт не пов'язаний із Sony; DualSense і PlayStation є торговельними марками Sony Interactive Entertainment.

## Підтримати автора
<a href="https://ko-fi.com/V0K22BGZ58" target="_blank"><img height="36" src="https://storage.ko-fi.com/cdn/kofi3.png?v=6" alt="Buy Me a Coffee at ko-fi.com" /></a>
