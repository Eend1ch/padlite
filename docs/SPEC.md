# Спецификация PadLite (волна 0)

Основа: `START.md`, `docs/protocol.md` (дальше «P §n»), `docs/competitors.md`. Железом ничего не проверено.
Перед каждой волной задачи и интерфейсы здесь уточняются.

## Общие правила
- Проверка: **А** автотест (`cargo test`), **Р** ручной пункт в `docs/HARDWARE_CHECKLIST.md`, **А+Р** оба.
- Функция с «Р» считается проверенной только после отметки в чек-листе. До этого: «реализовано, на железе не проверено».
- Драйверы и права администратора в волнах 1-5 не нужны.
- До первых реальных дампов автотесты идут на синтетических отчётах по P §3-5 (`fixtures/synthetic/`). Реальные дампы: `fixtures/real/`.

## Режимы Bluetooth (P §2)
| Режим | Что делает | Что доступно по BT |
|---|---|---|
| **Совместимость** (по умолчанию) | только читает простой отчёт `0x01`; не читает feature, не пишет | кнопки, стики, триггеры |
| **Полный** (включает пользователь) | переводит геймпад в `0x31` | всё остальное: заряд, датчики, тачпад, подсветка, вибрация, триггеры |

- Решение 2026-11-26: «совместимость» по умолчанию, подтверждено на железе: после `watch --full` `joy.cpl` перестал реагировать. Комментарий в заголовке SDL (`SDL_hints.h`, [S4]) перепроверен: расширенные отчёты ломают DirectInput и отключаются только выключением геймпада; в самой SDL они по умолчанию включены.
- Перед включением полного режима: предупреждение «DirectInput в других программах может перестать работать до выключения геймпада».
- Режим мог включить Steam или игра: фактический режим определяется по ID приходящего отчёта и показывается пользователю.
- Недоступная в текущем режиме функция показывает причину, а не пустое значение. По USB ограничений нет.

## Волна 1: чтение
| ID | Функция | Готово, когда | Проверка | Драйвер | Риск |
|---|---|---|---|---|---|
| 1.1 | Обнаружение DualSense и Edge, USB и BT | `padlite list` показывает модель и тип подключения для PID `0CE6`, `0DF2` | А (разбор VID/PID, шины) + Р | нет | Средний; Edge без устройства не проверить |
| 1.2 | Переподключение: сон, обрыв, USB↔BT | после обрыва геймпад возвращается без перезапуска; один геймпад по USB и BT не двоится | А (автомат состояний) + Р | нет | Высокий: серийная строка по BT может быть пустой |
| 1.3 | Заряд и зарядка, без скачков | процент (шаг 10) и статус; значение не прыгает между соседними ступенями; неизвестный код даёт «неизвестно» | А + Р | нет | Средний: расхождение источников |
| 1.4 | Кнопки, стики, триггеры (вкл. Fn и задние Edge) | все поля разобраны из USB `0x01`, BT `0x01` и `0x31`; битый CRC отклоняется | А + Р | нет | Низкий; Edge: средний |
| 1.5 | Гироскоп и акселерометр с калибровкой | неподвижный геймпад: гироскоп около 0, сумма ускорений около 1 g; защита от деления на 0 | А + Р | нет | Средний: порядок датчиков под вопросом |
| 1.6 | Тачпад, 2 касания | координаты и признак касания | А + Р | нет | Низкий; высота 1070/1080 |
| 1.7 | `padlite dump` | пишет сырые отчёты с временем; не сохраняет feature `0x09/0x80/0x81`, путь и серийную строку; CRC пересчитан после замен; тест ищет MAC в результате | А + Р (вы просматриваете файл перед коммитом) | нет | Средний: идентификаторы во входных отчётах не исключены |

### Интерфейсы волны 1 (уточнено 2026-11-26)
Крейты волны: `crates/core` (пакет `padlite-core`, зависимость только `crc32fast`), `crates/device` (пакет `padlite-device`: hidapi с `windows-native`, `windows-sys`; общий для CLI и daemon), `crates/cli` (пакет `padlite-cli`, бинарник `padlite`). Всё ниже в `padlite_core`, чистые функции и типы, паник нет на любых входных данных. Тестами покрывается только `core`; `device` и `cli` проверяются вручную.

Все типы экспортируются из корня крейта. Данные-типы: `Debug, Clone, PartialEq` (перечисления и `Mac`, `PadId` ещё `Copy, Eq`).

```rust
pub const VENDOR_ID: u16 = 0x054C;
pub enum Model { DualSense, DualSenseEdge }
pub fn identify(vid: u16, pid: u16) -> Option<Model>;
pub enum Bus { Usb, Bluetooth }

// вход
pub fn parse_input(report: &[u8], bus: Bus) -> Result<InputState, ParseError>;
pub enum ParseError { Empty, UnknownReportId(u8), TooShort { expected: usize, got: usize }, BadCrc }
pub enum ReportKind { Usb, BtSimple, BtFull }
pub struct InputState {
    pub kind: ReportKind,
    pub left_stick: Stick, pub right_stick: Stick,   // Stick { x: u8, y: u8 }
    pub l2: u8, pub r2: u8,
    pub buttons: Buttons,
    pub sensors: Option<RawSensors>,   // RawSensors { gyro: [i16; 3], accel: [i16; 3], timestamp: u32 }
    pub touch: Option<[Touch; 2]>,     // Touch { active: bool, id: u8, x: u16, y: u16 }
    pub battery: Option<Battery>,
}
pub enum Dpad { None, Up, UpRight, Right, DownRight, Down, DownLeft, Left, UpLeft } // значения 8..15 -> None
pub struct Buttons { pub dpad: Dpad, /* дальше bool */ square, cross, circle, triangle, l1, r1, l2, r2,
    create, options, l3, r3, ps, touchpad, mic, fn1, fn2, back_left, back_right }

// заряд, из status[0] (P §3)
pub struct Battery { pub status: ChargeStatus, pub percent: Option<u8> }
pub enum ChargeStatus { Discharging, Charging, Full, NotCharging, Error, Unknown }
pub fn parse_battery(status0: u8) -> Battery;
pub struct BatteryFilter; // Default
impl BatteryFilter { pub fn update(&mut self, b: Battery, now: Duration) -> Battery; }

// калибровка, feature 0x05
pub struct Calibration; // Default = запасные коэффициенты
impl Calibration {
    pub fn from_feature(report: &[u8], bus: Bus) -> Result<Calibration, ParseError>;
    pub fn apply(&self, raw: &RawSensors) -> Motion; // Motion { gyro_dps: [f32; 3], accel_g: [f32; 3] }
}

// идентификатор геймпада: только в памяти, Debug и вывод не показывают значение
pub struct Mac(/* [u8; 6], порядок как при печати */);
impl Mac {
    pub fn new(bytes: [u8; 6]) -> Option<Mac>;                 // все нули -> None
    pub fn from_serial(s: &str) -> Option<Mac>;                // 12 hex, допускаются ':' и '-'
    pub fn from_pairing_report(r: &[u8]) -> Option<Mac>;       // r[0]=0x09, MAC = r[1..7] в обратном порядке
}

// переподключение
pub struct Connection { pub key: String, pub model: Model, pub bus: Bus, pub mac: Option<Mac> }
pub struct PadId(pub u32);
pub struct Pad { pub id: PadId, pub active: Connection, pub standby: Vec<Connection> }
pub enum Change { Connected(PadId), Switched { id: PadId, bus: Bus }, Disconnected(PadId) }
pub struct Registry; // Default
impl Registry {
    pub fn add(&mut self, c: Connection) -> Option<Change>;
    pub fn remove(&mut self, key: &str) -> Option<Change>;
    pub fn pads(&self) -> Vec<Pad>;  // только подключённые, по возрастанию id
}

// дамп
pub fn dump_header(bus: Bus, model: Model) -> String; // "# padlite-dump v1 bus=usb|bt model=dualsense|dualsense-edge"
pub fn dump_line(elapsed: Duration, report: &[u8], bus: Bus, secrets: &[Mac]) -> Option<String>; // без '\n'
```

Правила разбора (`parse_input`, смещения P §3):
- USB: только `0x01`, длина ≥ 64. BT: `0x01` длина ≥ 10 (простой, даже если дополнен до 78) и `0x31` длина ≥ 78. Лишние байты в конце игнорируются.
- BT `0x31`: CRC32 от `0xA1` + байты `0..74`, LE в `74..78`; не сошлась: `BadCrc`.
- В простом отчёте `sensors`, `touch`, `battery`, `mic` и кнопки Edge отсутствуют (`None`/`false`). Биты Edge в полном отчёте разбираются всегда, показываются только для Edge.

Заряд: L = младшие 4 бита, S = старшие. S=0 разряд, 1 зарядка: процент `min(L*10+5, 100)` при L ≤ 10, иначе `None`. S=2: `Full`, 100. S=0xA, 0xB: `NotCharging`, `None`. S=0xF: `Error`, `None`. Прочие: `Unknown`, `None`.

`BatteryFilter`: первое значение принимается сразу. Сразу принимаются: смена статуса, появление или пропажа процента, скачок на 2 ступени и больше (разница процентов > 10). Соседняя ступень (разница ≤ 10) принимается, только если держится без перерывов ≥ 30 с (`now` монотонное, от вызывающего); возврат к старому или другое значение сбрасывает отсчёт.

Калибровка: длина ≥ 41 и `[0]=0x05`, иначе ошибка (`TooShort`, `UnknownReportId`, `Empty`). По BT CRC32 от `0xA3` + байты `0..37`, LE в `37..41`; по USB не проверяется. Смещения i16 LE: bias гироскопа pitch, yaw, roll: 1, 3, 5; plus/minus: 7/9, 11/13, 15/17; speed plus/minus: 19, 21; акселерометр X, Y, Z plus/minus: 23/25, 27/29, 31/33. Порядок осей в `RawSensors` и `Motion`: pitch, yaw, roll и X, Y, Z.
- `gyro_dps = raw * (speed_plus + speed_minus) / (|plus - bias| + |minus - bias|)`; bias из raw не вычитается.
- `accel_g = (raw - (plus - range/2)) * 2 / range`, где `range = plus - minus`.
- Запасные: `gyro_dps = raw / 16`, `accel_g = raw / 8192`. Берутся для оси, если: делитель 0; масштаб отличается от запасного больше чем на 50% (или отрицательный); для гироскопа |bias| > 1024; для акселерометра |plus - range/2| > 1024.

`Registry`: соединения с одинаковым `Some(mac)` это один `Pad`; `mac = None` всегда отдельный. Активным выбирается USB, иначе BT. `add`: новый pad: `Connected`; сменилось активное: `Switched`; иначе `None`. Повторный `add` с известным `key`: `None`, ничего не меняет. `remove`: последнее соединение: `Disconnected`; убрано активное и есть запасное: `Switched`; запасное или неизвестный `key`: `None`. Геймпад с известным MAC после отключения получает прежний `PadId`; id не переиспользуются другими.

Дамп:
- `dump_line` пишет только отчёты с ID `0x01`, `0x31` (вход) и `0x05` (калибровка); любые другие и пустые: `None`.
- Формат: `<микросекунды> <ID, 2 hex> <длина> <все байты hex без пробелов>`, hex строчный, поля через один пробел.
- Каждое вхождение каждого `secrets` (6 байт в прямом и обратном порядке; ASCII из 12 hex любым регистром, с ':' , '-' или без) заменяется нулями той же длины (`0x00`).
- Если были замены и это BT `0x31` (≥ 78) или BT `0x05` (≥ 41), CRC пересчитывается. Без замен байты не меняются.

`device` и `cli`:
- Подключения и отключения по событию Windows (`CM_Register_Notification`), без опроса по таймеру; чтение блокирующее.
- MAC: по USB из feature `0x09`, по BT из серийной строки. Не печатается и не сохраняется.
- BT без `--full`: никаких feature-запросов и записей. Калибровка `0x05` читается по USB, по BT только если уже идут отчёты `0x31` или задан `--full` (с предупреждением из «Режимы Bluetooth»).
- Команды: `padlite list`; `padlite watch [--full]`; `padlite dump <файл> [--seconds N] [--full]` (по умолчанию 10 с, существующий файл не перезаписывается).
- Ошибки открытия и чтения выводятся понятным текстом, без паники.
- Если подключённый геймпад не открылся или чтение оборвалось, а события Windows не будет (например, другая программа его освободила), `watch` повторяет попытку через 1, 2, 4, 8, 16 с и дальше раз в 30 с. Таймер существует, только пока есть такой геймпад.
- Если MAC не определён, `dump` не пишет файл и объясняет причину; записать без вычистки можно только с `--allow-unscrubbed` (с предупреждением не публиковать файл).

## Волна 2: управление
| ID | Функция | Готово, когда | Проверка | Драйвер | Риск |
|---|---|---|---|---|---|
| 2.1 | Сборка выходного отчёта, CRC | байты USB и BT совпадают с эталоном; выставлены только флаги заполненных полей | А + Р | нет | Высокий: длина USB 48/63, байт `[1]` по BT |
| 2.2 | Цвет подсветки и эффекты (дыхание, радуга) | цвет меняется; таймер работает только при включённом эффекте; при выходе сброс | А + Р | нет | Средний: сброс лайтбара по BT |
| 2.3 | Индикаторы игрока | 5 вариантов и «выкл» | А + Р | нет | Низкий |
| 2.4 | Вибрация и тест | левый и правый мотор отдельно; авто-остановка через ≤5 с и при выходе | А + Р | нет | Средний: порог прошивки 0x0215/0x0224 |
| 2.5 | Профили адаптивных триггеров, предпросмотр | режимы Off, Feedback, Weapon, Vibration, многозонные; значения вне диапазона отклонены; `0xFC..0xFE` не отправляются; неофициальные режимы помечены | А + Р | нет | Средний: игры перезаписывают эффект |
| 2.6 | Кнопка микрофона | нажатие переключает микрофон Windows по умолчанию; изменение из Windows меняет индикатор | А (логика, подмена аудио API) + Р | нет | Средний: прошивка может сама глушить свой микрофон |

В волне 2 всё управляется из CLI; кнопка микрофона работает, пока запущена `padlite watch`.

### Интерфейсы волны 2 (уточнено 2026-11-26)
Всё в `padlite_core` (чистые функции и типы, без паник; корень крейта; зависимости прежние). `Debug, Clone, PartialEq` у всех типов, у перечислений без данных ещё `Copy, Eq`; `OutputCommand` и `Rumble` ещё `Default`.

```rust
pub struct OutputCommand {
    pub rumble: Option<Rumble>,               // Rumble { left: u8, right: u8 }
    pub rumble_mode: RumbleMode,              // Default = Legacy
    pub right_trigger: Option<TriggerEffect>,
    pub left_trigger: Option<TriggerEffect>,
    pub mic_led: Option<MicLed>,              // Off=0, On=1, Pulse=2
    pub lightbar: Option<[u8; 3]>,
    pub player_leds: Option<u8>,              // 5 бит, старшие отбрасываются
    pub lightbar_reset: Option<LightbarReset>,// Setup, ReleaseLeds
}
pub enum RumbleMode { Legacy, V2 }
pub fn build_output(cmd: &OutputCommand, bus: Bus, seq: u8) -> Result<Vec<u8>, TriggerError>;
pub fn reset_command(mode: RumbleMode) -> OutputCommand; // моторы 0, оба триггера Off, mic_led Off, player_leds 0, lightbar_reset ReleaseLeds, lightbar None
pub fn rumble_mode(model: Model, firmware: Option<&[u8]>) -> RumbleMode;
pub fn player_pattern(n: u8) -> Option<u8>;   // 0..=5 -> 0x00,0x04,0x0A,0x15,0x1B,0x1F; иначе None
pub const MAX_RUMBLE: Duration;                // 5 с
pub fn rumble_duration(requested: Duration) -> Duration; // не больше MAX_RUMBLE

pub enum TriggerEffect {
    Off,
    Feedback { position: u8, strength: u8 },
    Weapon { start: u8, end: u8, strength: u8 },
    Vibration { position: u8, amplitude: u8, frequency: u8 },
    MultiFeedback { zones: [u8; 10] },
    MultiVibration { zones: [u8; 10], frequency: u8 },
    Bow { start: u8, end: u8, strength: u8, snap: u8 },
    Galloping { start: u8, end: u8, first: u8, second: u8, frequency: u8 },
    Machine { start: u8, end: u8, amp_a: u8, amp_b: u8, frequency: u8, period: u8 },
}
pub struct TriggerError;                       // значение вне диапазона
impl TriggerEffect {
    pub fn encode(&self) -> Result<[u8; 11], TriggerError>;
    pub fn is_official(&self) -> bool;         // false: Bow, Galloping, Machine
    pub fn preview(&self) -> [u8; 10];         // сила по зонам 0..=8, для графика
    pub fn preset(name: &str) -> Option<TriggerEffect>;
}
pub const TRIGGER_PRESETS: &[&str];            // "off","soft","hard","weapon","vibration","slope","bow","gallop","machine"

pub enum LightEffect { Static([u8; 3]), Breathe { color: [u8; 3], period: Duration }, Rainbow { period: Duration } }
impl LightEffect {
    pub fn is_animated(&self) -> bool;         // false только у Static
    pub fn color_at(&self, elapsed: Duration) -> [u8; 3];
}
pub fn parse_color(s: &str) -> Option<[u8; 3]>; // "rrggbb" или "#rrggbb", любой регистр

pub fn write_allowed(bus: Bus, full_requested: bool, full_seen: bool) -> bool; // USB всегда; BT: любой из двух

pub struct MicButton;                          // Default
impl MicButton { pub fn update(&mut self, down: bool) -> bool; } // true на фронте нажатия; кнопка, зажатая уже в первом вызове, фронтом не считается
pub trait MicEndpoint { type Error; fn is_muted(&self) -> Result<bool, Self::Error>; fn set_muted(&mut self, muted: bool) -> Result<(), Self::Error>; }
pub fn toggle_mic<M: MicEndpoint>(mic: &mut M) -> Result<bool, M::Error>; // новое состояние; при ошибке чтения ничего не пишет
pub fn mic_led(muted: Option<bool>) -> MicLed; // Some(true) -> On, иначе Off
```

Выходной отчёт (P §4):
- USB: 48 байт, `[0]=0x02`, блок 47 байт с `[1]` (до длины, объявленной устройством, дополняет hidapi). BT: 78 байт, `[0]=0x31`, `[1]=(seq & 0x0F) << 4`, `[2]=0x10`, блок с `[3]`, CRC32 от `0xA2` + `0..74`, LE в `74..78`. Всё незаполненное нули.
- Смещения в блоке: flag0=0, flag1=1, правый мотор=2, левый=3, mic LED=8, правый триггер 10..21, левый 21..32, flag2=38, lightbar_setup=41, индикаторы=43, RGB 44..47.
- Флаги только для заполненных полей. rumble: Legacy `flag0 |= 0x03`; V2 `flag0 |= 0x02`, `flag2 |= 0x04`; значения без масштаба. Правый триггер `flag0 0x04`, левый `0x08`. mic_led `flag1 0x01`, lightbar `flag1 0x04`, player_leds `flag1 0x10`. `Setup`: `flag2 0x02`, байт 41 = `0x02`. `ReleaseLeds`: `flag1 0x08`.
- `rumble_mode`: Edge: V2. Иначе V2, только если `firmware` это отчёт `0x20` длиной ≥ 46 и u16 LE в байтах 44..46 ≥ `0x0224`; в остальных случаях Legacy.
- CLI: если отчёт `0x20` прочитать не удалось (ошибка или нет ответа), берётся V2 с сообщением; `--rumble v1` возвращает старый режим. На железе по USB ответ на `0x20` не пришёл (2026-11-26), причина не выяснена.

Триггеры (P §5; незаполненные байты нули). Сначала проверка диапазонов (вне диапазона: `TriggerError`), затем нулевая сила/амплитуда/частота даёт Off (`[0x05, 0...]`).
- Feedback: position 0..=9, strength 0..=8. `0x21`, p1..p2 маска зон `position..=9` (u16 LE), p3..p6 u32 LE: `(strength-1) << 3i` для каждой активной зоны i.
- Weapon: start 2..=7, end start+1..=8, strength 0..=8. `0x25`, p1..p2 `(1<<start)|(1<<end)`, p3 = strength-1.
- Vibration: position 0..=9, amplitude 0..=8, frequency любая. `0x26`, p1..p6 как Feedback с amplitude, p9 = frequency.
- Multi*: каждая зона 0..=8; зона 0 неактивна (ни бита, ни силы); все нули: Off. p0 и упаковка как у Feedback / Vibration.
- Bow: start 0..=7, end start+1..=8, strength и snap 0..=8; strength 0 или snap 0: Off. `0x22`, зоны как Weapon, p3 = `(strength-1) | (snap-1) << 3`.
- Galloping: start 0..=8, end start+1..=9, first 0..=6, second first+1..=7, frequency (0 это Off). `0x23`, зоны как Weapon, p3 = `second | first << 3`, p4 = frequency.
- Machine: start 0..=8, end start+1..=9, amp_a и amp_b 0..=7 (оба 0: Off), frequency (0: Off), period любой. `0x27`, зоны как Weapon, p3 = `amp_a | amp_b << 3`, p4 = frequency, p5 = period.
- `preview`: Off все 0; Feedback и Vibration: сила в зонах position..=9 (Vibration с frequency 0: нули); Multi*: сами зоны; Weapon и Bow: strength в зонах `start..=end`; Galloping: 8 в зонах start и end; Machine: max(amp_a, amp_b) в `start..=end`. Недопустимый или дающий Off эффект: нули.
- `preset`: каждое имя из `TRIGGER_PRESETS` даёт допустимый эффект (`off` это Off, прочие не кодируются в Off); `weapon`, `vibration`, `bow`, `gallop`, `machine` соответствующего варианта, `soft` и `hard` Feedback (soft слабее), `slope` MultiFeedback.

Подсветка: `Breathe`: цвет × `(1 - cos(2π·t/period)) / 2` (в начале чёрный, на половине периода полный). `Rainbow`: насыщенный тон `360°·t/period` (0 красный, треть периода зелёный, две трети синий). Допуск округления ±2 в обоих эффектах (`Breathe` и `Rainbow`). Период меньше 500 мс считается равным 500 мс.

`device` и `cli`:
- Запись только через `WriteFile` (hidapi `write`), отдельным дескриптором от чтения. По BT без `--full` ничего не пишется, пока не увидены отчёты `0x31` (прослушать до 1 с); отказ объясняется текстом. С `--full` предупреждение.
- Команды (действуют на все геймпады по активному соединению): `padlite light <rrggbb>`; `padlite light breathe <rrggbb> | rainbow [--period С] [--seconds С]`; `padlite players <0..5>`; `padlite rumble [--left N] [--right N] [--seconds С]` (по умолчанию 128/128, 1 с, не больше 5 с) `[--rumble v1|v2]`; `padlite trigger <left|right|both> <пресет | режим и числа> [--seconds С]`; `padlite reset`. У всех `--full` и `--lightbar-reset setup|leds` (по BT перед первым цветом, по умолчанию setup).
- `light <цвет>` и `players` пишут и выходят, состояние остаётся. Эффекты, вибрация и триггеры держатся до `--seconds` или Ctrl+C и сбрасываются при любом выходе, включая Ctrl+C, закрытие консоли и ошибку (`SetConsoleCtrlHandler`). Таймер кадров (не чаще 30/с) только при анимированном эффекте.
- При выходе сбрасывается только то, что включала команда: подсветка (`ReleaseLeds`), моторы или выбранные триггеры; цвет и индикаторы, заданные раньше, не трогаются. `reset_command` целиком отправляет `padlite reset`. Принудительное завершение процесса (диспетчер задач) сброса не даёт.
- Отключение, смена USB↔BT или ошибка записи во время эффекта: геймпад выбывает, эффект заново не включается. До конца срока (или Ctrl+C) команда ждёт событий подключения и отправляет сброс тому же геймпаду (по MAC, без MAC по тому же интерфейсу) через новый дескриптор записи. По BT только если `write_allowed` (`--full` или идут отчёты `0x31`), иначе ни feature-запросов, ни записи. Если сброс так и не отправлен, команда завершается ошибкой. Срок отсчитывается с отправки эффекта; задержка вывода в консоль остановку не откладывает.
- Режимы `trigger` с числами: `feedback`, `weapon`, `vibration`, `multi-feedback`, `multi-vibration` (10 зон и частота), `bow`, `gallop`, `machine`; порядок чисел как у полей `TriggerEffect`. Без чисел слово это имя пресета.
- `trigger` рисует график `preview` и помечает неофициальные режимы.
- Микрофон: `padlite watch` по умолчанию (отключается `--no-mic`; если открывается pipe daemon, `watch` микрофоном и индикатором не управляет и сообщает об этом, проверка при запуске и при каждом нажатии): фронт кнопки переключает mute устройства записи по умолчанию (Core Audio, `IAudioEndpointVolume`, свой GUID контекста), индикатор следует за состоянием Windows (`IAudioEndpointVolumeCallback`, `IMMNotificationClient`, без опроса). Индикатор пишется только если `write_allowed`. Нет микрофона в системе: сообщение, остальное работает.
- Core Audio работает в отдельном потоке. При выходе `watch` гасит индикатор, который зажёг сам.

## Волна 3: фон
| ID | Функция | Готово, когда | Проверка | Драйвер | Риск |
|---|---|---|---|---|---|
| 3.1 | Daemon, событийный | один экземпляр; без таймеров опроса в простое; чистое завершение | А + Р | нет | Средний |
| 3.2 | Трей | значок, заряд в подсказке, меню: открыть, выход | Р | нет | Низкий |
| 3.3 | Named pipe | доступ только текущему входу в систему; удалённые клиенты отклонены; мусор в канале не роняет daemon | А (протокол, мусор, занятое имя) + Р (DACL и удалённые клиенты автотестом не проверяются) | нет | Средний: права по умолчанию слишком широкие |
| 3.4 | Бюджет ресурсов, `scripts/budget.ps1` | ≤20 МБ, ~0% CPU без геймпада, <1% ядра с ним; методика и фактические цифры в README | Р (скрипт) | нет | Высокий: 250-1000 отчётов/с |
| 3.5 | Уведомление о низком заряде | порог настраивается; одно уведомление на разряд | А + Р | нет | Низкий; в режиме совместимости BT недоступно |
| 3.6 | Выключить геймпад по BT | команда выключает геймпад без админа, иначе честная ошибка и совет держать PS | Р | нет | Высокий: может не получиться; по USB нельзя |
| 3.7 | Автозапуск (по желанию) | выключен по умолчанию; только `HKCU\...\Run` | А (запись в тестовый ключ) + Р | нет | Низкий |

### Интерфейсы волны 3 (уточнено 2026-11-26)
`padlite_core` получает зависимости `serde` (derive) и `serde_json`. Всё из корня крейта, без паник. Типы: `Debug, Clone, PartialEq`; `TriggerEffect` дополнительно `Serialize, Deserialize` с `#[serde(tag = "mode", rename_all = "snake_case")]` (`{"mode":"feedback","position":4,"strength":8}`, `{"mode":"off"}`, `multi_feedback` с `zones`). Все структуры ниже `Serialize, Deserialize`, имена полей и вариантов snake_case.

```rust
pub const PIPE_NAME: &str = r"\\.\pipe\padlite";
pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_LINE: usize = 65536;

#[serde(tag = "effect")]
pub enum LightSetting { Static { color: [u8; 3] }, Breathe { color: [u8; 3], period_ms: u32 }, Rainbow { period_ms: u32 } }
impl LightSetting { pub fn effect(&self) -> LightEffect; }
// Default: все None. Отсутствующее поле JSON это None; None не сериализуется (это про Settings).
pub struct Settings { pub light: Option<LightSetting>, pub player_leds: Option<u8>, pub left_trigger: Option<TriggerEffect>, pub right_trigger: Option<TriggerEffect> }
impl Settings {
    pub fn validate(&self) -> Result<(), String>;       // player_leds 0..=5, триггеры кодируются
    pub fn merge(&mut self, patch: &Settings);          // Some из patch заменяет
}
// Default: false, 20, true, пустые. Отсутствующие поля берут значения по умолчанию, неизвестные игнорируются.
pub struct Config { pub full_bluetooth: bool, pub low_battery_percent: u8, pub mic_button: bool, pub settings: Settings }
impl Config { pub fn from_json(s: &str) -> Result<Config, String>; pub fn to_json(&self) -> String; } // from_json: процент > 100 или неверные settings это ошибка

pub struct Request { pub v: u32, pub id: u64, #[serde(flatten)] pub body: RequestBody }
#[serde(tag = "type")]
pub enum RequestBody {
    GetState,
    Subscribe { #[serde(default)] input: bool },
    Apply { settings: Settings },
    Rumble { left: u8, right: u8, ms: u32 },
    Configure { full_bluetooth: Option<bool>, low_battery_percent: Option<u8>, mic_button: Option<bool>, autostart: Option<bool> },
    PowerOff { pad: u32 },
    Shutdown,
}
pub enum ProtocolError { TooLong, BadJson, BadVersion { id: u64 } }
pub fn parse_request(line: &str) -> Result<Request, ProtocolError>; // длина > request_line_limit: TooLong; v != 1 (при читаемых v и id): BadVersion; прочее: BadJson

#[serde(tag = "type")]
pub enum ServerMessage {
    State { v: u32, id: Option<u64>, pads: Vec<PadState>, config: Config, autostart: bool, mic_muted: Option<bool> },
    Input { v: u32, pad: u32, input: InputView },
    Ok { v: u32, id: u64 },
    Error { v: u32, id: Option<u64>, code: String, message: String },
}
impl ServerMessage { pub fn to_line(&self) -> String; } // JSON в одну строку без '\n'; None в полях ServerMessage допустимо как null
pub struct PadState { pub id: u32, pub model: String, pub bus: String, pub full: bool, pub battery_percent: Option<u8>, pub charging: String }
// model "dualsense"|"dualsense-edge"; bus "usb"|"bt"; charging "discharging"|"charging"|"full"|"not_charging"|"error"|"unknown"; full: доступны все функции (USB или отчёты 0x31)
pub struct InputView { pub lx: u8, pub ly: u8, pub rx: u8, pub ry: u8, pub l2: u8, pub r2: u8, pub buttons: Vec<String>, pub gyro: Option<[f32; 3]>, pub accel: Option<[f32; 3]>, pub touch: Vec<[u16; 2]> }
impl InputView { pub fn new(state: &InputState, calibration: &Calibration) -> InputView; }
// buttons: имена полей Buttons в порядке объявления, крестовина "up","up_right",... первой; touch только активные касания

pub struct LowBattery;  // Default
impl LowBattery { pub fn update(&mut self, pad: PadId, battery: &Battery, threshold: u8) -> bool; }
// true один раз за разряд: Discharging и percent <= threshold; взводится снова при Charging/Full (даже при percent None) или percent > threshold + 10; иначе percent None ничего не меняет; threshold 0 выключает
pub struct Throttle; impl Throttle { pub fn new(interval: Duration) -> Throttle; pub fn ready(&mut self, now: Duration) -> bool; } // первый true, далее не чаще interval
pub fn autostart_command(exe: &str) -> Option<String>; // "\"путь\""; None: пусто, есть '"', длина результата > 260 символов (считаются символы, не байты)
pub fn bt_power_off_report() -> [u8; 47]; // [0]=0x08, [1]=0x02, CRC32 от 0x53 + 0..43, LE в 43..47, остальное нули
```
`crates/daemon`: пакет `padlite-daemon`, библиотека `padlite_daemon` и бинарник `padlite-daemon` (без окна консоли в release).

```rust
pub mod autostart {
    pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    pub fn read(subkey: &str, name: &str) -> std::io::Result<Option<String>>;           // только HKCU; нет ключа или значения: None
    pub fn write(subkey: &str, name: &str, command: Option<&str>) -> std::io::Result<()>; // None удаляет значение; удаление отсутствующего не ошибка
}
pub mod pipe {
    pub type Handler = std::sync::Arc<dyn Fn(Request) -> ServerMessage + Send + Sync>;
    pub struct PipeServer; // Drop отключает клиентов, останавливает сервер и освобождает имя
    impl PipeServer {
        pub fn start(name: &str, handler: Handler) -> std::io::Result<PipeServer>; // имя занято: Err
        pub fn publish(&self, message: &ServerMessage);  // подписчикам; Input только с input = true; не блокирует
        pub fn has_input_subscribers(&self) -> bool;
    }
}
```
- Pipe: строки JSON с `\n`, на каждый запрос один ответ в порядке запросов. `Subscribe`: ответ даёт handler, после него клиент получает `publish`. Неразборчивая строка: `Error` с `code` `"bad_json"`, `"bad_version"` (с `id`) или `"too_long"`; после `too_long` соединение закрывается. Мусор и не-UTF-8 не роняют сервер. Не меньше 4 клиентов одновременно; медленный клиент не блокирует остальных (очередь ограничена). DACL только logon SID, `PIPE_REJECT_REMOTE_CLIENTS`, `FILE_FLAG_FIRST_PIPE_INSTANCE`; overlapped I/O.
- Имя pipe общее на весь компьютер, а один экземпляр считается на сеанс (`Local\`). Поэтому одновременно daemon работает только в одном сеансе Windows. Во втором сеансе daemon не запускается (код 2) и объясняет причину окном; при автозапуске окна нет. `padlite daemon ...` из другого сеанса сообщает, что нет доступа.
- Режим Bluetooth следует ID приходящих отчётов. После `0x31` снова пошли `0x01` (новая сессия): заряд сбрасывается, без `full_bluetooth` запись и feature запрещены; с ним калибровка запрашивается снова (это включает полный режим). При возврате `0x31` и в новой сессии настройки и индикатор записываются заново. То же в `watch` (`--full` вместо `full_bluetooth`). Включение `full_bluetooth` запрашивает калибровку у всех BT-соединений без отчётов `0x31`.
- Остановка моторов: если читаемого соединения нет (ошибка чтения), она отправляется тому же интерфейсу через новый дескриптор сразу, в срок авто-стопа и при выходе; по BT только при `full_bluetooth`. Без `full_bluetooth` по BT она ждёт, пока тот же интерфейс снова пришлёт `0x31`. Без MAC заново открытый интерфейс наследует неотправленную остановку.
- Daemon: один экземпляр; всё по событиям, таймеры только для анимации, вибрации (авто-стоп ≤ 5 с), повторов открытия. Настройки `%APPDATA%\PadLite\config.json` (повреждённый файл: настройки по умолчанию, файл сохраняется как `.bad`). Подключившемуся геймпаду применяются `settings`, если `write_allowed` (`full_bluetooth` вместо `--full`); при `false` по BT ни feature, ни записи. Кнопка микрофона при `mic_button`. При выходе (меню, `Shutdown`, завершение сеанса) моторы и триггеры выключаются, подсветка освобождается, только если daemon что-то писал.
- Трей (`Shell_NotifyIconW`): подсказка с зарядом; меню «Открыть» (запускает `padlite-ui.exe` рядом, если есть), «Запускать вместе с Windows», «Выход»; значок восстанавливается после перезапуска Проводника. Уведомление о низком заряде: `NIF_INFO` с `NIIF_RESPECT_QUIET_TIME`.
- Автозапуск: значение `PadLite` в `RUN_KEY` (`"путь" --autostart`, не длиннее 260 символов), только по действию пользователя.
- Выключение по BT: feature `0x08`, только если `write_allowed` (иначе сразу IOCTL: он режим не меняет); если геймпад не отключился, `IOCTL_BTH_DISCONNECT_DEVICE`; при остановке daemon незавершённый запрос получает `unavailable`; без админа; при неудаче `Error` `code = "power_off_failed"` с советом держать PS; по USB `"power_off_usb"`.
- CLI: `padlite daemon status|stop|power-off <номер>` ходит в pipe (для проверки без окна).
- Коды `Error` от daemon (кроме разбора строки): `unavailable`, `no_pad`, `bad_value`, `write_failed`, `save_failed`, `autostart_failed`, `busy`, `power_off_usb`, `power_off_failed`.
- Второй экземпляр завершается с кодом 2. Перед долгими запросами к геймпаду (открытие, калибровка, версия прошивки, выключение) идущая вибрация останавливается, чтобы не превысить 5 с. Выключение по BT ждёт отключения по 2 с после каждого способа.
- `scripts/budget.ps1 [-Seconds 30]`: у запущенного `padlite-daemon` средний и максимальный private working set и working set, CPU в % одного ядра; число процессов `padlite-ui` и их дочерних `msedgewebview2`.

## Волна 4: интерфейс (Tauri)
| ID | Функция | Готово, когда | Проверка | Драйвер | Риск |
|---|---|---|---|---|---|
| 4.1 | Окно: состояние, подсветка, триггеры, профили, настройки, режим BT | всё из волн 1-3 доступно из окна | А (команды pipe) + Р | нет | Средний |
| 4.2 | Живой визуализатор | данные идут только при открытом окне, ≤60 раз/с | А (прореживание) + Р | нет | Низкий |
| 4.3 | Тёмная тема, пустые состояния и ошибки | экраны: нет daemon, нет геймпада, режим совместимости, ошибка записи | Р | нет | Низкий |
| 4.4 | Закрытие окна | после закрытия нет процессов UI, включая WebView2 | Р (`budget.ps1`) | нет | Средний |
| 4.5 | Доступность (экранный диктор, клавиатура) | у элементов есть имена; всё доступно с клавиатуры | Р (Экранный диктор) | нет | Низкий |

### Интерфейсы волны 4 (уточнено 2026-11-26)
`padlite_core` (дополнения; существующие тесты, создающие `Config` или `ServerMessage::State` полями, при необходимости обновляет tester):
```rust
pub struct Profile { pub name: String, pub settings: Settings, pub apps: Vec<String> } // apps: имена exe, используются в волне 5; отсутствующие поля: пустые
impl Profile { pub fn validate(&self) -> Result<(), String>; } // имя после trim 1..=40 символов, без управляющих; settings.validate(); apps не больше 20, каждое: непустое имя файла до 100 символов без '\\' и '/'
pub const MAX_PROFILES: usize = 32;
// Config получает: pub profiles: Vec<Profile> (по умолчанию пусто), pub active_profile: Option<String> (None)
impl Config {
    pub fn save_profile(&mut self, p: Profile) -> Result<(), String>;   // имя trim; то же имя (без учёта регистра) заменяется на месте; иначе в конец; свыше MAX_PROFILES: ошибка
    pub fn delete_profile(&mut self, name: &str) -> bool;               // без учёта регистра; был активным: active_profile = None
    pub fn activate_profile(&mut self, name: Option<&str>) -> Result<(), String>; // Some: должен существовать, active_profile = его имя; None: сброс
    pub fn effective_settings(&self) -> Settings;                      // settings, поверх них (merge) settings активного профиля
}
```
`from_json` отклоняет неверный профиль и повтор имён; `active_profile` без такого профиля становится `None`. `RequestBody` получает `SaveProfile { profile: Profile }`, `DeleteProfile { name: String }`, `ActivateProfile { name: Option<String> }`. Daemon применяет `effective_settings`; `Apply` по-прежнему меняет базовые `settings` и сбрасывает `active_profile`. Изменение настроек, снимающее эффект (профиль без триггеров после профиля с ними), выключает снятое (триггеры Off, подсветка освобождается). Ввод подписчикам не чаще 60 раз/с на геймпад (`Throttle`) и только пока есть подписчик на ввод. Любое изменение состояния публикуется подписчикам как `State` с `id = null`.

`crates/client`: пакет `padlite-client` (core + windows-sys), используется окном.
```rust
pub enum ClientEvent { Message(ServerMessage), Closed }
pub struct Client; // Drop закрывает соединение и завершает поток чтения
impl Client {
    pub fn connect(name: &str, on_event: impl Fn(ClientEvent) + Send + 'static) -> std::io::Result<Client>; // нет сервера: Err сразу
    pub fn send(&self, body: RequestBody) -> std::io::Result<u64>; // id по возрастанию с 1; можно из любого потока, чтение не мешает записи
}
```
`Closed` приходит один раз при обрыве сервером (после собственного Drop не обязателен). Неразборчивые строки пропускаются; строка длиннее `MAX_LINE * 4` обрывает соединение (для `state` предел `MAX_PROFILES_LINE`).

`crates/ui`: пакет `padlite-ui`, Tauri 2, статические HTML/CSS/JS в `crates/ui/web` без npm и внешних ресурсов, строгий CSP.
- Разделы: «Обзор» (модель, подключение, заряд), «Проверка» (живой визуализатор: кнопки, стики, триггеры, тачпад, гироскоп; тест вибрации), «Подсветка» (цвет, эффекты, индикаторы), «Триггеры» (режимы и параметры, график, пометка неофициальных), «Профили», «Настройки» (полный режим BT с предупреждением, порог заряда, микрофон, автозапуск, выключить геймпад, выход из фоновой программы).
- Подписка на ввод только пока открыт раздел «Проверка».
- Пустые состояния с понятным действием: нет daemon (кнопка «Запустить», запускает `padlite-daemon.exe` рядом), нет геймпада, режим совместимости (недоступное объяснено), ошибка команды.
- Тёмная тема. Все элементы с подписями, управление с клавиатуры, видимый фокус.
- Закрытие окна завершает процесс UI и его WebView2. Daemon продолжает работать.

## Волна 5А: игры с управлением Xbox (XInput), добавлена 2026-11-28 по просьбе пользователя
Для игр, понимающих только Xbox-геймпад: PadLite кладёт свою DLL XInput в папку выбранной игры, и она получает
DualSense как Xbox-геймпад. Без драйверов и прав администратора, только по действию пользователя.
**Значки в такой игре остаются Xbox**: их рисует игра, программа их не меняет и этого не обещает.

| ID | Функция | Готово, когда | Проверка | Драйвер | Риск |
|---|---|---|---|---|---|
| 5А.1 | Преобразование ввода и вибрации | кнопки, стики, триггеры и вибрация переведены в формат XInput | А | нет | Низкий |
| 5А.2 | Прокси-DLL, 32 и 64 бита | игра получает DualSense как геймпад 0..3; без DualSense вызовы идут в системную XInput | Р | нет | Высокий: не все игры; двойной ввод |
| 5А.3 | Включение для игры | разрядность и имена DLL по exe; чужие файлы не затираются; выключение удаляет только свои | А + Р | нет | Средний |
| 5А.4 | Защита от банов | при найденном античите включение запрещено, без обхода | А + Р | нет | Высокий: список неполон |
| 5А.5 | Раздел «Игры» в окне | список игр, добавить, включить, выключить, убрать; честные пояснения | Р | нет | Низкий |

### Интерфейсы волны 5А
`padlite_core` (корень крейта, чистые функции, без паник; `Debug, Clone, Copy, PartialEq, Eq`, `XGamepad` ещё `Default`):
```rust
pub struct XGamepad { pub buttons: u16, pub left_trigger: u8, pub right_trigger: u8,
                      pub lx: i16, pub ly: i16, pub rx: i16, pub ry: i16 }
pub fn to_xinput(state: &InputState, guide: bool) -> XGamepad;
pub fn xinput_rumble(low: u16, high: u16) -> Rumble; // left = low >> 8, right = high >> 8
```
- Биты: крестовина up 0x0001, down 0x0002, left 0x0004, right 0x0008 (диагональ: два бита); options 0x0010 (Start);
  create 0x0020 (Back); l3 0x0040; r3 0x0080; l1 0x0100; r1 0x0200; ps 0x0400 (Guide, только при `guide`);
  cross 0x1000 (A); circle 0x2000 (B); square 0x4000 (X); triangle 0x8000 (Y). Остальные кнопки не передаются.
- Триггеры: значения `l2`, `r2` как есть. Стики: `x = v*257 - 32768`; ось Y перевёрнута: `y = 32767 - v*257`.

Новый крейт `crates/games` (пакет `padlite-games`, только `std`, без Windows API; паник нет на любых данных):
```rust
pub enum Arch { X86, X64 }
pub enum XInputDll { V1_1, V1_2, V1_3, V1_4, V9_1_0 }   // порядок объявления = порядок сортировки
impl XInputDll { pub const ALL: [XInputDll; 5]; pub fn file_name(self) -> &'static str; } // "xinput1_3.dll", "xinput9_1_0.dll"
pub struct ExeInfo { pub arch: Arch, pub imports: Vec<XInputDll> } // без повторов, по возрастанию
pub enum PeError { NotPe, UnsupportedArch(u16), Truncated }
pub fn inspect_exe(bytes: &[u8]) -> Result<ExeInfo, PeError>;
pub fn dll_names(info: &ExeInfo) -> Vec<XInputDll>;     // imports; если пусто: [V1_3, V1_4, V9_1_0]
pub const MARKER: &[u8] = b"PadLite-XInput-Proxy-v1";
pub fn is_ours(bytes: &[u8]) -> bool;                    // содержит MARKER
pub fn anticheat(exe: &Path) -> Vec<String>;             // найденные имена, без повторов
pub struct Sources { pub x86: PathBuf, pub x64: PathBuf }
pub struct GameCheck { pub arch: Arch, pub dlls: Vec<XInputDll>, pub enabled: bool,
                       pub anticheat: Vec<String>, pub foreign: Vec<String> }
pub enum GameError { NotExe, Pe(PeError), SystemFolder, AntiCheat(Vec<String>), Foreign(Vec<String>),
                     SourceMissing, Io(String) }      // Display: понятный русский текст с советом
pub fn check(exe: &Path, windows_dir: &Path) -> Result<GameCheck, GameError>;
pub fn enable(exe: &Path, sources: &Sources, windows_dir: &Path) -> Result<GameCheck, GameError>;
pub fn disable(exe: &Path) -> Result<Vec<String>, GameError>;   // имена удалённых файлов
pub const MAX_GAMES: usize = 100;
pub struct GameList { pub games: Vec<PathBuf> }          // Default пустой
impl GameList {
    pub fn load(file: &Path) -> Result<GameList, String>; // нет файла: пустой; повреждён: Err
    pub fn save(&self, file: &Path) -> std::io::Result<()>; // создаёт папку; запись через временный файл
    pub fn add(&mut self, exe: PathBuf) -> bool;         // false: уже есть (без учёта регистра) или список полон
    pub fn remove(&mut self, exe: &Path) -> bool;        // без учёта регистра
}
```
- `inspect_exe`: `MZ`, смещение u32 в 0x3C на `PE\0\0`; machine 0x014C = X86, 0x8664 = X64, иначе `UnsupportedArch`.
  Нет `MZ` или `PE`: `NotPe`; структура выходит за конец файла: `Truncated`. Имена DLL берутся из таблицы импорта
  (data directory 1) и отложенного импорта (13), RVA переводятся по таблице секций; magic 0x10B (directories с
  optional+96) или 0x20B (с optional+112). Сравнение имён без учёта регистра. Отсутствующая таблица: пустой список.
  Повреждённый RVA внутри таблиц: `Truncated`. Все обходы ограничены размером файла (без бесконечных циклов).
- `anticheat`: смотрит имена (без учёта регистра) прямо в папке exe и до 3 родительских. К родителю не поднимается,
  если он корень диска или называется `common`, `Program Files`, `Program Files (x86)`, `Games`. Имена:
  `EasyAntiCheat`, `EasyAntiCheat_EOS`, `easyanticheat_x64.dll`, `easyanticheat_x86.dll`, `start_protected_game.exe`,
  `BattlEye`, `BEService.exe`, `BEService_x64.exe`, `BEClient.dll`, `BEClient_x64.dll`, `GameGuard`, `xigncode`,
  `x3.xem`, `AntiCheatExpert`, `vgk.sys`. Возвращаются имена как на диске.
- `check`: файл должен существовать и иметь расширение `.exe` (`NotExe`); внутри `windows_dir` (без учёта регистра):
  `SystemFolder`; читается не больше 512 МБ. `foreign`: файлы с именами из `XInputDll::ALL` в папке exe без маркера.
  `enabled`: есть хотя бы один свой файл. `dlls` = `dll_names`.
- `enable`: сначала все проверки, потом запись. Античит: `AntiCheat`. Чужой файл под любым именем из `dlls`:
  `Foreign` (чужие под другими именами не мешают). Нет файла источника нужной разрядности или в нём нет маркера:
  `SourceMissing`. Копирует источник под каждым именем из `dlls`, свои прежние перезаписывает. Ошибка записи: `Io`,
  а созданные этим вызовом файлы удаляются.
- `disable`: удаляет из папки exe только файлы с именами из `ALL`, содержащие маркер. Самого exe может уже не быть.

Новый крейт `crates/xinput` (пакет `padlite-xinput`, `cdylib`, библиотека `padlite_xinput`; core + device):
- Экспорты с обычными ординалами XInput 1.3: `XInputGetState` @2, `XInputSetState` @3, `XInputGetCapabilities` @4,
  `XInputEnable` @5, `XInputGetDSoundAudioDeviceGuids` @6, `XInputGetBatteryInformation` @7,
  `XInputGetKeystroke` @8, `XInputGetAudioDeviceIds` @10, `XInputGetStateEx` @100 без имени (с Guide).
- В DLL вшит `MARKER` (не должен выбрасываться компоновщиком). Паника не выходит за границу FFI. Нулевые указатели и
  номер > 3: код ошибки, а не падение. В `DllMain` не создаются потоки и не открываются устройства.
- Поток устройства запускается при первом вызове; модуль закрепляется в памяти; первый вызов ждёт первый поиск
  не дольше 500 мс. Всё по событиям, без опроса. Игровой поток не ждёт ввода-вывода.
- DualSense занимают номера 0..n-1 по порядку подключения; номер i >= n передаётся системной XInput
  (`System32\xinput1_4.dll`, иначе `xinput9_1_0.dll`, по полному пути) с номером i - n.
- DLL не делает feature-запросов по Bluetooth и не включает полный режим. Вибрация: только если `write_allowed(bus,
  false, full_seen)`; пишется отдельным потоком при изменении; выключается при `XInputEnable(false)`, при отсутствии
  вызовов XInput 5 с и, насколько возможно, при выгрузке процесса.
- `XInputEnable(false)`: состояние нейтральное, вибрация 0. `dwPacketNumber` растёт при изменении состояния.
- Сборка: `scripts/build.ps1` собирает всё в release и DLL под `x86_64-` и `i686-pc-windows-msvc`, копирует их в
  `target\release\xinput\x64\padlite_xinput.dll` и `...\x86\...`.

`crates/ui`, раздел «Игры»:
- Команды окна: выбрать exe системным диалогом (`GetOpenFileNameW`, без новых зависимостей), добавить путём,
  список с `check` каждой игры, включить, выключить, убрать из списка (с выключением). Список:
  `%APPDATA%\PadLite\games.json`. DLL берутся из `xinput\x64|x86` рядом с окном.
- Пояснения всегда на виду: значки останутся Xbox; игры с поддержкой DualSense включать не нужно (так значки PS
  показывает сама игра); при двойном вводе выключить Steam Input; античит и онлайн-игры: не использовать; помогает
  не во всех играх; антивирус может предупредить; после включения перезапустить игру.

Уточнения после проверки (2026-11-28), заменяют противоречащее выше:
- .NET: PE32 с machine 0x014C, CLR-заголовком (directory 14), флагом ILONLY (1) и без 32BITREQUIRED (2) это `X64`
  (на 64-битной Windows такой exe работает в 64 битах).
- `enable` отказывает (`GameError::Io` или новый вариант с понятным текстом), если под нужным именем лежит своя DLL
  другой разрядности или в папке есть exe другой разрядности, импортирующий одно из этих имён.
- `padlite_games::installed(exe) -> Vec<String>`: свои DLL в папке exe, даже если сам exe пропал или не читается.
  Окно показывает по нему «включено» и кнопку «Выключить». «Убрать» отказывает с причиной, если диск игры недоступен.
- Запись DLL: временный файл в той же папке и переименование; при ошибке прежние файлы остаются целыми.
- При смене номеров геймпадов вибрация выключается у всех, чей номер изменился. Долгий запрос прошивки не задерживает
  остановку моторов и обработку отключений.
- `XInputGetKeystroke` с номером 255 (`XUSER_INDEX_ANY`) передаётся системной XInput; если там нет событий и клавиш,
  а DualSense подключён: `ERROR_EMPTY`.

## Волна 5: удобство
| ID | Функция | Готово, когда | Проверка | Драйвер | Риск |
|---|---|---|---|---|---|
| 5.1 | Профили под игры | смена активного окна переключает профиль по имени exe; иначе профиль по умолчанию | А (выбор) + Р | нет | Средний: процессы с повышенными правами |
| 5.2 | Диагностика стиков | дрейф в покое и круг; пояснение, что в игры поправка не идёт; калибровка в геймпад не пишется | А + Р | нет | Низкий |
| 5.3 | «Доктор» | проверки: тип подключения и режим BT, ошибки открытия/записи, двойной ввод, процессы Steam/DS4Windows/DSX, HidHide, Game Bar и кнопка PS; у каждой «что нажать» | А (правила) + Р | нет | Высокий: только подсказки; Game Bar не исследован |
| 5.4 | Импорт и экспорт профилей | круг экспорт-импорт без потерь; версия схемы; плохой файл отклонён с причиной | А | нет | Низкий |
| 5.5 | Мышь и клавиатура: тачпад, гироскоп, кнопки | настраиваемое сопоставление, мёртвая зона; быстрое отключение; клавиши отпускаются при обрыве | А (логика) + Р | нет | Средний: UIPI, античиты, дубли от Steam; игра всё равно видит геймпад |

### Интерфейсы волны 5 (уточнено 2026-11-28)
Всё ниже в `padlite_core`: чистые функции и типы, из корня крейта, без паник; `Debug, Clone, PartialEq`, перечисления
без данных ещё `Copy, Eq`. Всё, что идёт по pipe или в config: `Serialize, Deserialize`, snake_case. Существующие тесты,
создающие `Config`, `ServerMessage::State` или `Configure` полями, при необходимости обновляет tester.

**5.1 Профили под игры**
```rust
// Config получает: pub auto_switch: bool (по умолчанию true), pub mouse: MouseMap (см. 5.5)
impl Config {
    pub fn profile_for_app(&self, exe: &str) -> Option<&str>;  // первый по порядку профиль с таким именем в apps, без учёта регистра; пустая строка: None
    pub fn settings_for(&self, auto: Option<&str>) -> Settings; // settings + профиль auto (если такой есть), иначе + активный; effective_settings() == settings_for(None)
    pub fn needs_foreground(&self) -> bool;                    // auto_switch и хотя бы у одного профиля есть apps
}
pub fn file_name_of(path: &str) -> &str;                       // часть после последнего '\\' или '/'
```
`ServerMessage::State` получает `auto_profile: Option<String>` и `problems: Vec<String>` (`#[serde(default)]` для обоих).
`Configure` получает `auto_switch: Option<bool>` и `mouse: Option<MouseMap>` (`#[serde(default)]`).
Daemon: пока `needs_foreground()`, следит за активным окном по событию (`SetWinEventHook`, `EVENT_SYSTEM_FOREGROUND`,
без опроса); имя exe через `QueryFullProcessImageNameW` с `PROCESS_QUERY_LIMITED_INFORMATION`; не удалось: `None`.
Применяет `settings_for(auto)`; снятые эффекты выключает, как при смене профиля. Авто-профиль не сохраняется и не
меняет `active_profile`. `problems`: до 10 понятных строк о текущих ошибках открытия и записи (без путей и серийных
номеров); ошибка пропадает из списка после успеха или отключения.

**5.2 Диагностика стиков**
```rust
pub struct RestReport { pub samples: usize, pub offset: [f32; 2], pub drift: f32, pub noise: f32, pub verdict: Drift }
pub enum Drift { Good, Slight, Bad }
pub fn rest_report(samples: &[[u8; 2]]) -> Option<RestReport>;   // меньше 30 отсчётов: None
pub struct CircleReport { pub coverage: f32, pub average_radius: f32, pub error_percent: f32, pub sectors: Vec<f32> }
pub fn circle_report(samples: &[[u8; 2]]) -> Option<CircleReport>; // нет ни одного отсчёта с радиусом >= 0.7: None
```
- Ось: `n = (v - 127.5) / 127.5` (от -1 до 1). `offset` = среднее по осям; `drift` = длина `offset`;
  `noise` = наибольшее расстояние отсчёта от `offset`. Вердикт по `drift`: < 0.05 `Good`, < 0.12 `Slight`, иначе `Bad`.
- Круг: 36 секторов по 10 градусов, сектор 0 начинается с угла `atan2(y, x) = 0`, углы 0..360. `sectors[i]` =
  наибольший радиус среди отсчётов сектора с радиусом >= 0.7, иначе 0. `coverage` = доля заполненных секторов (0..1);
  `average_radius` по заполненным; `error_percent` = среднее `|r - 1| * 100` по заполненным.
- Окно: «В покое» (3 с, не трогать стики) и «Круг» (вращать по краю, кнопка «Готово»); пояснение, что поправка в игры
  не идёт и в геймпад ничего не пишется.

**5.3 «Доктор»**
```rust
pub struct DoctorFacts { pub daemon: bool, pub pads: Vec<PadState>, pub full_bluetooth: bool,
                         pub problems: Vec<String>, pub processes: Vec<String>, pub hidhide: bool }
pub enum Severity { Ok, Info, Warning, Problem }   // порядок объявления = возрастание
pub struct Finding { pub code: String, pub severity: Severity, pub title: String, pub advice: String }
pub fn diagnose(facts: &DoctorFacts) -> Vec<Finding>;  // по убыванию severity, при равной в порядке таблицы
```
| code | когда | severity |
|---|---|---|
| `no_daemon` | `!daemon` | Problem |
| `no_pad` | daemon и `pads` пуст | Problem |
| `write_errors` | `problems` не пуст (тексты входят в advice) | Problem |
| `bt_compat` | есть pad с `bus == "bt"` и `!full` | Warning |
| `ds4windows` | процесс `ds4windows.exe` | Warning |
| `dsx` | `dsx.exe` или `dualsensex.exe` | Warning |
| `steam` | `steam.exe` | Info (двойной ввод, Steam Input может перезаписывать эффекты) |
| `hidhide` | `hidhide` | Warning |
| `game_bar` | `gamebar.exe` или `gamebarftserver.exe` | Info |
| `low_battery` | pad с `charging == "discharging"` и процентом <= 15 | Info |
| `all_good` | ни одного Warning и Problem | Ok |

Имена процессов без учёта регистра. У каждой находки непустые `title` и `advice` по-русски с тем, что нажать.
`diagnose` при `!daemon` не выдаёт `no_pad`, `bt_compat`, `write_errors`, `low_battery`.
Окно: список процессов (`CreateToolhelp32Snapshot`), служба HidHide (чтение
`HKLM\SYSTEM\CurrentControlSet\Services\HidHide`); ничего не меняет и никуда не отправляет.

**5.4 Импорт и экспорт профилей**
```rust
pub const PROFILE_FILE_FORMAT: &str = "padlite-profiles";
pub const PROFILE_FILE_VERSION: u32 = 1;
pub fn export_profiles(profiles: &[Profile]) -> String;  // {"format":..., "version":1, "profiles":[...]}
pub fn import_profiles(text: &str) -> Result<Vec<Profile>, String>; // причина по-русски
impl Config { pub fn import_profiles(&mut self, profiles: Vec<Profile>) -> Result<(), String>; }
```
- `import_profiles` (функция): допускается BOM; не объект, другой `format`, `version` не 1, пустой список, больше
  `MAX_PROFILES`, неверный профиль, повтор имён без учёта регистра: ошибка. Имена обрезаются (trim).
- `Config::import_profiles`: всё или ничего; одноимённые заменяются, новые в конец; превышение лимита: ошибка без
  изменений. Новый запрос `ImportProfiles { profiles: Vec<Profile> }`.
- Все профили идут одной строкой, поэтому `MAX_PROFILES_LINE = MAX_LINE * 8` действует для `state` и для
  `import_profiles`. `request_line_limit(начало строки)` даёт большой предел только запросу, начинающемуся как
  `{"v":1,"id":N,"type":"import_profiles",` (порядок полей `to_line`); остальным, как раньше, `MAX_LINE`.
- Окно: «Экспорт…» и «Импорт…» системными диалогами; файл не больше 1 МБ; перед импортом показывает, что заменится.

**5.5 Мышь и клавиатура**
```rust
#[serde(default)]
pub struct MouseMap { pub enabled: bool,            // false
    pub touchpad: bool,                             // true
    pub touch_speed: f32,                           // 1.0, 0.1..=5.0
    pub gyro: GyroMode,                             // Off
    pub gyro_button: String,                        // "l2"
    pub gyro_speed: f32,                            // 1.0, 0.1..=5.0
    pub gyro_deadzone: f32,                         // 2.0 град/с, 0..=30
    pub stick: StickMouse,                          // Off
    pub stick_speed: f32,                           // 1.0, 0.1..=5.0
    pub stick_deadzone: f32,                        // 0.15, 0..=0.9
    pub bindings: Vec<Binding> }                    // по умолчанию: touchpad -> left, r1 -> left, l1 -> right
pub enum GyroMode { Off, Always, WhileHeld }
pub enum StickMouse { Off, Left, Right }
pub struct Binding { pub button: String, pub action: Action }
#[serde(tag = "kind", content = "value")]
pub enum Action { Mouse(MouseButton), Wheel(i8), Key(String) }  // MouseButton: Left, Right, Middle
pub fn key_code(name: &str) -> Option<u16>;       // Windows VK
pub const KEY_NAMES: &[&str];
pub enum OutEvent { Move { dx: i32, dy: i32 }, Button { button: MouseButton, down: bool }, Wheel(i32), Key { vk: u16, down: bool } }
impl MouseMap { pub fn validate(&self) -> Result<(), String>; }
pub struct Mapper;   // Default
impl Mapper {
    pub fn update(&mut self, map: &MouseMap, input: &InputView, dt: Duration) -> Vec<OutEvent>;
    pub fn release_all(&mut self) -> Vec<OutEvent>;   // отпускает всё нажатое, забывает касания и дробные остатки
    pub fn active(&self) -> bool;                     // false после переключения комбинацией
}
```
- `KEY_NAMES`: "a".."z", "0".."9", "f1".."f12", "enter", "escape", "space", "tab", "backspace", "delete", "up",
  "down", "left", "right", "home", "end", "page_up", "page_down", "shift", "ctrl", "alt", "win", "volume_up",
  "volume_down", "volume_mute", "media_play", "media_next", "media_prev". `key_code` для них (регистр не важен).
- `validate`: диапазоны (NaN отклоняется), `button` и `gyro_button` это имена кнопок из `InputView.buttons`, не больше
  40 привязок, `Wheel` это -1 или 1, имя клавиши из списка. `Config::from_json` отклоняет неверный `mouse`.
- `update` при `!map.enabled`: то же, что `release_all`, и `active` снова true.
- Комбинация PS + Options (обе нажаты, срабатывает один раз на фронте второй) приостанавливает и возобновляет; при
  приостановке всё отпускается. Пока PS нажата, привязки на `ps` и `options` не срабатывают.
- Кнопки: фронт нажатия даёт down, отпускание up; `Wheel(n)` даёт `Wheel(n * 120)` только на фронте. Две привязки на
  одну клавишу или кнопку мыши: down при первой нажатой, up когда отпущены все. Смена `bindings` не оставляет
  залипших (отпускается то, чего больше не держит ни одна привязка).
- Тачпад (первое касание): смещение между соседними вызовами `* touch_speed * 0.6`; первое касание и смена пальца
  движения не дают. `InputView` без номера касания: скачок больше 400 единиц по любой оси считается новым пальцем.
- Гироскоп (`gyro[pitch, yaw, roll]`, град/с): модуль (pitch, yaw) ниже `gyro_deadzone`: ноль; `dx = -yaw * dt *
  gyro_speed * 12`, `dy = -pitch * dt * gyro_speed * 12`. `WhileHeld`: только пока нажата `gyro_button`.
- Стик: отклонение `n = (v - 127.5) / 127.5`; длина меньше `stick_deadzone`: ноль, иначе длина переводится из
  `deadzone..1` в `0..1` (не больше 1), `dx = nx_scaled * 900 * stick_speed * dt`.
- Все источники складываются; дробные остатки накапливаются; `Move` только если dx или dy не ноль. `dt` ограничен 0.05 с.
- Daemon: паузу снимают выключение мыши, сохранение настроек мыши (`Configure` с `mouse`) и смена управляющего
  соединения (в том числе переподключение). Непринятые Windows отпускания повторяются с отчётами, по смене окна и,
  пока они есть, по таймеру 250 мс (и без геймпада).
- Daemon: при `mouse.enabled` разбирает все отчёты первого геймпада (не прореживая до 60/с) и шлёт `SendInput`
  одним вызовом на отчёт; `release_all` при отключении, ошибке чтения, смене активного соединения, выключении и выходе.
  Без `enabled` лишней работы нет. По BT без полного режима тачпад и гироскоп недоступны, это написано в окне.
  Окна с правами администратора мышь не принимает; игра по-прежнему видит геймпад: это написано в окне.

## Волна 6: бесдрайверные расширения (DSU, BT-хаптика) и необязательные драйверы (v1.2.1)
Основные функции, сервер DSU (`127.0.0.1:26760`) и аудио-хаптика по USB/Bluetooth работают без драйверов ядра и прав администратора.
В раздел «Драйверы» вынесено только то, что без драйвера ядра невозможно (виртуальный проводной USB DualSense по Bluetooth и скрытие физического Bluetooth-устройства). Ничего не скачивается и не ставится без явного подтверждения пользователя и прочтения предупреждения.

| ID | Функция | Готово, когда | Проверка | Драйвер | Риск |
|---|---|---|---|---|---|
| 6.1 | Сервер DSU / Cemuhook | эмуляторы получают кнопки, стики, тачпад, гироскоп, акселерометр и вибрацию по UDP `127.0.0.1:26760` | А (UDP E2E) + Р | **нет** | Низкий |
| 6.2 | Аудио-хаптика по Bluetooth | системный звук Windows (WASAPI Loopback) стримится на вибромоторы DualSense по BT (отчёты `0x33`/`0x32`, откат `0x39`) в полном режиме BT | А (DSP) + Р | **нет** | Низкий |
| 6.3 | Виртуальный проводной USB DualSense по Bluetooth | игра без кабеля видит USB DualSense (`054C:0CE6`), включая родные триггеры, хаптику и 4-кан. 48 кГц UAC1-аудио → BT `0x33`/`0x32` | А (TCP USB/IP E2E) + Р | **usbip-win2 0.9.8.1** (BSD-2) | Высокий: экспериментально; античиты |
| 6.4 | Скрытие физического Bluetooth-геймпада | игра видит только виртуальный USB DualSense; после выключения, выхода и сбоя списки HidHide восстанавливаются | А (списки) + Р | **HidHide 1.5.230** (MIT) | Высокий: общие списки для системы |
| 6.5 | Установка из окна с предупреждением | размер и SHA-256 сверены до запуска; показаны рекомендации (точка восстановления, закрыть игры, античиты); отказ в UAC ничего не меняет | А + Р | - | Средний |

### Интерфейсы волны 6
- `Config`: `dsu_enabled` (`false`), `dsu_port` (`26760`), `virtual_pad` (`false`), `hide_pad` (`false`); те же поля в `configure`.
  `state`: `virtual_status` (`off`, `no_pad`, `paused`, `starting`, `active`, `no_driver`, `error`) и `hide_status` (`off`, `waiting`, `active`, `no_driver`, `busy`, `inverse`, `foreign`, `denied`, `error`).
- `padlite_core::DRIVERS`: URL, размер и SHA-256 для `usbip-win2 0.9.8.1` (x64 + arm64, Inno Setup) и `HidHide 1.5.230` (x64). Обновить версию можно только вместе с хешем.
- Сервер DSU (`core/src/dsu.rs`, `daemon/src/dsu.rs`): протокол v1001, `0x100000`..`0x100002`, `0x110001`..`0x110002`, CRC32, прямое обновление из потока чтения HID и возврат вибрации на реальный геймпад.
- Виртуальный проводной USB DualSense (`core/src/usbip.rs`, `core/src/dualsense_usb.rs`, `daemon/src/vds5.rs`): локальный TCP-сервер USB/IP (`127.0.0.1`), подключение через `usbip.exe` (без окна консоли), полные дескрипторы Sony DualSense `054C:0CE6` (UAC1 4-кан. 48 кГц + HID), трансляция BT `0x31` ↔ USB `0x01`/`0x02`, блокировка опасных feature-отчётов `0x08`/`0x0A`, `IsoPacer` для изохронного аудио и перенаправление каналов 3–4 (HD-хаптика игры) в BT `0x33`/`0x32`.
- Защита от самозахвата: `vds5.rs` передаёт `virtual_keys`, чтобы `daemon` не открывал собственный виртуальный USB DualSense как второй геймпад.
- Модуль обновления HidHide при тихой установке показывает окно, если у пользователя нет раздела автозапуска в реестре.
  Окно PadLite создаёт этот раздел заранее, а если установщик всё равно ждёт, предупреждает пользователя.
- Нативный режим ставит `virtual_pad` и `hide_pad` на паузу: игра получает DualSense напрямую.
- Скрывается только физический Bluetooth-геймпад, чей виртуальный USB-двойник уже активен. До изменения списков HidHide daemon пишет в
  `%APPDATA%\PadLite\hidden_pads.json`, что добавит; при запуске и выходе убирает ровно это. Чужие записи не меняются.
- Если HidHide выключен, а в его списке есть чужие устройства, PadLite его не включает (`foreign`). Если после скрытия
  геймпад недоступен самому daemon, скрытие отменяется (`denied`).
- Удаление: через «Приложения и возможности» Windows (`usbip-win2`, `Nefarius HidHide`). Драйверами могут пользоваться другие программы.

## Из разведки
- Включено: «доктор» (5.3), переподключение (1.2), верный заряд (1.3), замер ресурсов (3.4), доступность (4.5).
- Подпись сборок: **не делаем** (платный сертификат). В README честно написать, что сборка не подписана.

## Что нельзя сделать или проверить
- Функции волны 6 без драйверов ядра невозможны, поэтому они необязательны и по умолчанию выключены.
- Значки PlayStation в игре, знающей только Xbox, включить нельзя (только мод конкретной игры; не делаем).
- По BT заряд, датчики, тачпад и эффекты без риска для DirectInput: способа не найдено.
- Edge: известны только 4 доп. кнопки; встроенные профили Edge не делаем; без Edge поддержка не проверяется.
- Выключить геймпад по USB нельзя; по BT без админа не подтверждено.
- Запретить другим программам перезаписывать эффекты без драйвера нельзя.
- «Доктор» не может надёжно узнать, включён ли Steam Input для игры.
- Мышь с геймпада не действует в окнах с правами администратора.
- Всё с пометкой «Р» проверяет только человек с геймпадом.

## Модули и интерфейсы
| Крейт | Отвечает за | Не делает |
|---|---|---|
| `crates/core` | разбор входных и сборка выходных отчётов, CRC, калибровка, заряд, триггеры, настройки, типы сообщений pipe; профили и правила «доктора» в волне 5 | не открывает устройства, не зовёт Windows API |
| `crates/device` | HID (hidapi), события подключения, повторы, микрофон, выключение по BT; общий для CLI и daemon | не рисует окно, не знает про pipe |
| `crates/daemon` | фоновый процесс: настройки, трей, уведомления, pipe, автозапуск | не рисует окно |
| `crates/cli` | `list`, `watch`, `dump`, `light`, `players`, `rumble`, `trigger`, `reset` (сам открывает HID), `daemon ...` (через pipe) | не меняет настройки daemon |
| `crates/games` (5А) | разбор exe, античиты, установка DLL в папку игры, список игр | не знает про HID |
| `crates/xinput` (5А) | прокси-DLL XInput внутри игры (core + device) | не пишет настройки, не зависит от daemon |
| `crates/ui` (волна 4) | окно Tauri, клиент pipe | не открывает HID |

- Pipe: `\\.\pipe\padlite`, строки JSON с полями `v`, `id`, `type`. Запросы: `get_state`, `subscribe`, `apply`, `rumble`, `configure`, `power_off`, `shutdown`; ответы и рассылка: `state`, `input`, `ok`, `error`. Точные типы: «Интерфейсы волны 3».
