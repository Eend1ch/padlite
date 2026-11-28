# Конкуренты (разведка, волна 0)

Срез на 2026-11-26. Только чтение веб-страниц, ничего не скачивалось и не запускалось.
Страницы читались через пересказчик: перед публичными цитатами перепроверить цифры и даты по ссылкам.
«[А]» = заявлено автором, «[Ж]» = жалоба пользователя. Звёзды и даты — на момент среза.

## Неоднозначные названия
- **DualSense Studio**: минимум 11 репозиториев с этим именем ([поиск](https://github.com/search?q=%22DualSense+Studio%22&type=repositories)). Взят [riyanshahlawat](https://github.com/riyanshahlawat/dualsense-studio); ещё: gabrielsoares97 (MIT), marcoswferreira (GPL-3.0).
- **DualSense Bridge**: [DS5_Bridge](https://github.com/SundayMoments/DS5_Bridge), [flyingriverhorse/DualSenseBridge](https://github.com/flyingriverhorse/DualSenseBridge) (MIT, эмуляция Xbox), [xzouyalz/dualsense-bridge](https://github.com/xzouyalz/dualsense-bridge) (лицензия «Other»). В таблице первый.
- **OpenDSZ**: [OpenDualSenseZ](https://github.com/abrahamjroy/OpenDualSenseZ). Это не [DSZ (DualSense Zen)](https://github.com/MaximumFreak/dsz).

## Таблица
| Проект | Лицензия | Функции (главное) | Ресурсы и требования | Зрелость |
|---|---|---|---|---|
| [DS4Windows (schmaldeo)](https://github.com/schmaldeo/DS4Windows) | GPL-3.0 | эмуляция X360/DS4, ремап, макросы, гиро, профили | ViGEmBus, .NET 8. CPU/RAM не найдено. [Ж] [утечка](https://github.com/schmaldeo/DS4Windows/issues/15) без цифр | архив с 2026-03-05; 686 звёзд |
| [DS4Windows 5 (Pav-Osmolski)](https://github.com/Pav-Osmolski/DS4Windows) | GPL-3.0 + AGPL-3.0 | + виртуальный DualSense, аудио-хаптика, автопрофили | VIIPER, usbip-win2, HidHide (рекоменд.). CPU/RAM не найдено | активен, много issues с 10.2026; 77 звёзд |
| [DSX (Steam)](https://store.steampowered.com/app/1812620/DSX/) | платная; открытая лицензия не найдена; DLC DSX+ | триггеры, ремап, свет, эмуляция; BT-звук и хаптика в DSX+ (бета) | драйверы виртуального пада; диск 600 МБ [А]. [Ж] [2-4% CPU без пада](https://steamcommunity.com/app/1812620/discussions/0/603018861670881245/), [53 ГБ RAM](https://steamcommunity.com/app/1812620/discussions/0/4625853071149339102/) (разработчик признал утечку) | зрелый; отзывы 66% из 3364. [Старый GitHub](https://github.com/Paliverse/DualSenseX) (v1.4.9, без лицензии) заброшен |
| [DualSense Studio](https://github.com/riyanshahlawat/dualsense-studio) | MIT | BT-звук и микрофон гарнитуры, виртуальные пады до 4, свет, заряд, трей | VB-CABLE, Hi-Fi Cable, ViGEmBus, HidHide. CPU/RAM не найдено | ранний; 2 звезды |
| [OpenDSZ](https://github.com/abrahamjroy/OpenDualSenseZ) | Apache-2.0 | триггеры, телеметрия Forza, DSX UDP, тач-мышь, гиро, свет; Win/Linux/macOS | [А] «<25 МБ RAM, запуск <50 мс», методика и CPU не найдены | ранний; 12 звёзд, 6 коммитов |
| [DualPulse](https://github.com/elvisgraho/DualPulse) | MIT | BT-хаптика, звук, триггеры, виртуальные X360/DS4/DS, игровые профили, мышь | ViGEmBus, usbip-win2, HidHide. CPU/RAM не найдено | ранний; 3 звезды; без подписи |
| [DS5 Untethered](https://github.com/Midzer00/ds5-untethered) | GPL-3.0+ | виртуальный проводной DS по BT, профили, тач-мышь, гиро, ремап, до 4 падов | usbip-win2 и HidHide обязательны, .NET. [А] ~750 Гц ввода за 60 с; CPU/RAM не найдено | молодой; 61 звезда; [А] большинство функций не проверено на железе |
| [DS HapticLink](https://github.com/SURTUR-00/DS-HapticLink) | MIT | HD-хаптика, триггеры, динамик и микрофон по BT, трей, один пад | usbip-win2, 1 запрос админа, служебный помощник. CPU/RAM не найдено | ранний; 0 звёзд; [А] Edge не проверен |
| [DS5 Bridge](https://github.com/SundayMoments/DS5_Bridge) | AGPL-3.0 | донгл: хаптика, звук, микрофон, ремап, смена типа пада, Wake-on-LAN | нужна плата Pico 2 W / RP2350. CPU/RAM не найдено | активен; 441 звезда, 26 issues |
| [DSCC](https://github.com/shiftedx/dualsense-command) | Apache-2.0 | триггеры, вибрация, свет, телеметрия гонок, профили, осмотр раскладок Steam Input | драйверы в README не названы. CPU/RAM не найдено | v0.5.1 (2026-09-30, по поиску); 0 звёзд; автозапуск не проверен |
| Steam Input (часть Steam) | не проверялась | ремап и раскладки по играм (офиц. документация не проверялась) | часть Steam; CPU/RAM не найдено | массовый |
| **Найдены дополнительно** | | | | |
| [DSZ (DualSense Zen)](https://github.com/MaximumFreak/dsz) | MIT | Rust; свет, триггеры, BT-хаптика и звук, ремап, виртуальные пады, профили, DSU | без драйверов работают свет, триггеры, мышь, маппинг; usbip-win2 и HidHide опционально. [А] 1 ПК: exe ~5,4 МБ, <1% CPU в трее, ~4% с окном, ~100 МБ RAM | главный соперник: 89 звёзд, ~70 issues за недели |
| [DualSenseY-v2](https://github.com/WujekFoliarz/DualSenseY-v2) | MIT | триггеры, свет, X360/DS4, звук в хаптику, гиро, тач-мышь | ViGEmBus. [А] «лёгкая» без цифр. [Ж] [утечка](https://github.com/WujekFoliarz/DualSenseY-v2/issues/2) | 465 звёзд, обновлён 11.2026 |
| [OpenDS](https://github.com/Jac0b-Shi/OpenDS) | GPL-3.0+ | лёгкий BT в виртуальный USB DS; команды doctor, restore; один пад | usbip-win2, HidHide. CPU/RAM не найдено | 98 звёзд, активен |
| [DS5Dongle](https://github.com/awalol/DS5Dongle) | MIT | донгл на Pico 2 W: хаптика, звук, микрофон | нужна плата Pico 2 W или совместимая. CPU/RAM ПК не найдено | очень популярен: ~3,1 тыс. звёзд, 52 issues |

Старый Ryochan7/DS4Windows: страница API вернула 404; по вторичным источникам архивирован в 2024.

## 15 самых повторяющихся жалоб
Выборка качественная (issues GitHub и обсуждения Steam), порядок примерный, частоты не подсчитывались.
Ссылки steam-for-linux относятся к Linux, не к Windows. Даты ГГГГ-ММ-ДД.
DSY = DualSenseY-v2, DS4W5 = Pav-Osmolski, Dongle = DS5Dongle, Bridge = DS5_Bridge.

1. **Двойной ввод, два пада в системе**: [DSX](https://steamcommunity.com/app/1812620/discussions/0/588433456469444350/) (28-30 июля, год не указан); [Pacific Drive, DS4W](https://steamcommunity.com/app/1458140/discussions/0/827084615795662420/) 2025-05-17; [DS4W #67](https://github.com/schmaldeo/DS4Windows/issues/67) 2025-02-16; [DSZ #67](https://github.com/MaximumFreak/dsz/issues/67) 2026-11-22.
2. **Конфликт со Steam Input**: [DSX не видит пад](https://steamcommunity.com/app/1812620/discussions/0/4859966604393527231/) 2022-08-15; [DSZ #71](https://github.com/MaximumFreak/dsz/issues/71) 2026-11-26; [Linux #13217](https://github.com/ValveSoftware/steam-for-linux/issues/13217) 2026-05-16; [Linux #13546](https://github.com/ValveSoftware/steam-for-linux/issues/13546) 2026-08-25.
3. **Пад или виртуальный пад не обнаруживается**: [DSZ #48](https://github.com/MaximumFreak/dsz/issues/48) 2026-11-16; [DS4W5 #66](https://github.com/Pav-Osmolski/DS4Windows/issues/66) 2026-10-21; [DSY #53](https://github.com/WujekFoliarz/DualSenseY-v2/issues/53) 2025-09-18; [Linux #13858](https://github.com/ValveSoftware/steam-for-linux/issues/13858) 2026-11-08.
4. **Переподключение и отключения**: [Dongle #58](https://github.com/awalol/DS5Dongle/issues/58) 2026-05-10; [Dongle #235](https://github.com/awalol/DS5Dongle/issues/235) 2026-07-26; [DS4W #110](https://github.com/schmaldeo/DS4Windows/issues/110) 2026-02-16; [DS4W5 #95](https://github.com/Pav-Osmolski/DS4Windows/issues/95) 2026-10-28.
5. **Нет хаптики в отдельных играх**: [Dongle #19](https://github.com/awalol/DS5Dongle/issues/19) 2026-05-03; [Bridge #126](https://github.com/SundayMoments/DS5_Bridge/issues/126) 2026-08-17; [Bridge #18](https://github.com/SundayMoments/DS5_Bridge/issues/18) 2026-05-27; [DSZ #72](https://github.com/MaximumFreak/dsz/issues/72) 2026-11-26.
6. **Вибрация пропала, слабая, залипает или перепутана**: [Dongle #182](https://github.com/awalol/DS5Dongle/issues/182) 2026-06-17; [DSZ #43](https://github.com/MaximumFreak/dsz/issues/43) 2026-11-11; [DS4W5 #98](https://github.com/Pav-Osmolski/DS4Windows/issues/98) 2026-10-31; [DS4W #50](https://github.com/schmaldeo/DS4Windows/issues/50) 2024-11-27.
7. **Заикания звука и хаптики, растущая задержка**: [Dongle #36](https://github.com/awalol/DS5Dongle/issues/36) 2026-05-06; [Dongle #31](https://github.com/awalol/DS5Dongle/issues/31) 2026-05-05; [DSY #44](https://github.com/WujekFoliarz/DualSenseY-v2/issues/44) 2025-07-27; [DSZ #49](https://github.com/MaximumFreak/dsz/issues/49) 2026-11-17.
8. **Адаптивные триггеры: задержка, залипание, сила, шум**: [DS4W5 #123](https://github.com/Pav-Osmolski/DS4Windows/issues/123) 2026-11-10; [Dongle #176](https://github.com/awalol/DS5Dongle/issues/176) 2026-06-16; [Bridge #17](https://github.com/SundayMoments/DS5_Bridge/issues/17) 2026-05-26; [DSZ #61](https://github.com/MaximumFreak/dsz/issues/61) 2026-11-20.
9. **Лаг ввода, рывки гироскопа**: [DS4W #35](https://github.com/schmaldeo/DS4Windows/issues/35) 2024-10-13; [DSX](https://steamcommunity.com/app/1812620/discussions/0/3833171785691741543/) 2023-05-26; [Bridge #14](https://github.com/SundayMoments/DS5_Bridge/issues/14) 2026-05-23; [DS4W5 #139](https://github.com/Pav-Osmolski/DS4Windows/issues/139) 2026-11-19.
10. **CPU, память, падение FPS**: [DSX CPU](https://steamcommunity.com/app/1812620/discussions/0/603018861670881245/) 2025-01-08; [DSX RAM](https://steamcommunity.com/app/1812620/discussions/0/4625853071149339102/) (ноябрь 2024, по поиску); [DSY #2](https://github.com/WujekFoliarz/DualSenseY-v2/issues/2) 2024-11-15; [DSY #6](https://github.com/WujekFoliarz/DualSenseY-v2/issues/6) 2024-11-25; [DS4W #15](https://github.com/schmaldeo/DS4Windows/issues/15) 2024-09-19.
11. **Драйверы: BSOD, неудачная установка**: [DSX, закреплено разработчиком](https://steamcommunity.com/app/1812620/discussions/0/594035508989099241/) 2025-09-29 (часть сбоев он относит к драйверу Steam, часть — к виртуальному DS в DSX 3.2); [DS4W #85](https://github.com/schmaldeo/DS4Windows/issues/85) 2025-05-25; [DS4W5 #20](https://github.com/Pav-Osmolski/DS4Windows/issues/20) 2026-10-13.
12. **Не запускается, падает, висит**: [DSY #7](https://github.com/WujekFoliarz/DualSenseY-v2/issues/7) 2024-12-11; [DSY #22](https://github.com/WujekFoliarz/DualSenseY-v2/issues/22) 2025-02-28; [DS4W #57](https://github.com/schmaldeo/DS4Windows/issues/57) 2024-12-22; [DS4W5 #25](https://github.com/Pav-Osmolski/DS4Windows/issues/25) 2026-10-14.
13. **Подсветка, индикаторы, LED микрофона**: [DSZ #70](https://github.com/MaximumFreak/dsz/issues/70) 2026-11-25; [DSZ #50](https://github.com/MaximumFreak/dsz/issues/50) 2026-11-18 (без админа LED не гаснет); [DSY #57](https://github.com/WujekFoliarz/DualSenseY-v2/issues/57) 2025-11-06; [DS4W5 #40](https://github.com/Pav-Osmolski/DS4Windows/issues/40) 2026-10-16.
14. **Заряд: неверные значения, мало уведомлений**: [DSZ #68](https://github.com/MaximumFreak/dsz/issues/68) 2026-11-22; [DSZ #65](https://github.com/MaximumFreak/dsz/issues/65) 2026-11-22; [DS4W5 #75](https://github.com/Pav-Osmolski/DS4Windows/issues/75) 2026-10-23; [DSY #51](https://github.com/WujekFoliarz/DualSenseY-v2/issues/51) 2025-09-09.
15. **Game Bar и кнопка PS перехватывают управление**: [DSZ #63](https://github.com/MaximumFreak/dsz/issues/63) 2026-11-20; [Dongle #259](https://github.com/awalol/DS5Dongle/issues/259) 2026-09-02.

Реже: автопрофили не переключаются ([DS4W #20](https://github.com/schmaldeo/DS4Windows/issues/20) 2024-09-24); антивирус ругается ([DSY #1](https://github.com/WujekFoliarz/DualSenseY-v2/issues/1) 2024-11-14, [#70](https://github.com/WujekFoliarz/DualSenseY-v2/issues/70) 2026-02-15); не работают экранные дикторы ([DSY #3](https://github.com/WujekFoliarz/DualSenseY-v2/issues/3) 2024-11-17).

## Чего не хватает всем сразу
Вывод по просмотренным README и выборке issues. «Не найдено» не значит, что функции точно нет.
- **Проверяемые цифры ресурсов**: воспроизводимой методики или скрипта замера не найдено ни у кого. DSZ даёт замер одного ПК, OpenDSZ — цифру без методики, у остальных цифр CPU/RAM не найдено.
- **Лёгкий фон отдельно от окна**: заявленного бюджета «daemon до 20 МБ и ноль процессов UI» не найдено.
- **«Доктор» с понятным советом что нажать** (Steam Input, двойной ввод, тип подключения, Game Bar): полного не найдено. Частичное есть: `doctor` в OpenDS, диагностический пакет OpenDSZ, осмотр Steam Input в DSCC.
- **Всё полезное без драйверов и админа**: мосты и эмуляция тянут usbip-win2, ViGEmBus, HidHide. Без них часть функций уже даёт DSZ, поэтому само по себе это не уникально.
- **Подтверждённая проверка на железе** (USB/BT, DualSense/Edge, прошивки): у молодых проектов заявлены пробелы, общей публичной матрицы не найдено (DSCC ссылается на свою).
- **Доверие к сборке**: подписанных открытых сборок не найдено; DualPulse, DS HapticLink, DS5 Untethered и DSCC сами пишут об отсутствии подписи.
- **Доступность интерфейса** (экранный диктор): заявлений о поддержке не найдено.

## Выводы для проекта
- DSZ (MIT, Rust, свет и триггеры без драйверов) уже занимает похожую нишу. Отличие надо доказывать замерами, «доктором» и надёжным переподключением.
- GPL/AGPL (DS4Windows, DS5 Untethered, OpenDS, DS5 Bridge): код не копировать.
- Хаптика и звук по BT — тесная и проблемная область (волна 6), в волны 1–5 не тянуть.
