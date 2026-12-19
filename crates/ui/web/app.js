// Окно PadLite. Данные от daemon вставляются только через textContent и value.
"use strict";

const bridge = window.PadLiteBridge;
const i18n = window.PadLiteI18n;
const t = i18n.t;

/** Дольше, чем daemon сам ждёт геймпад (15 с). */
const REPLY_LIMIT_MS = 20000;
/** Паузы между попытками после «Запустить»: каналу нужно время появиться. */
const START_WAITS_MS = [200, 400, 800, 1600, 3200];
/** Попытки изменить подписку на ввод и пауза между ними. */
const INPUT_ATTEMPTS = 3;
const INPUT_RETRY_MS = 500;

const BUTTON_ORDER = [
  "up", "up_right", "right", "down_right", "down", "down_left", "left", "up_left",
  "square", "cross", "circle", "triangle",
  "l1", "r1", "l2", "r2", "create", "options", "l3", "r3", "ps", "touchpad", "mic",
  "fn1", "fn2", "back_left", "back_right",
];
/** Аппаратные обозначения, которые остаются в оригинальном написании на всех языках. */
const RAW_BUTTON_NAMES = {
  l1: "L1", r1: "R1", l2: "L2", r2: "R2",
  create: "Create", options: "Options", l3: "L3", r3: "R3",
  ps: "PS", fn1: "Fn1", fn2: "Fn2",
};
const EDGE_BUTTONS = ["fn1", "fn2", "back_left", "back_right"];

function buttonTitle(name) {
  return RAW_BUTTON_NAMES[name] || t(`btn_name.${name}`);
}

const $ = (id) => document.getElementById(id);
/** Дополнения из tools.js: на каждое состояние, отчёт ввода, смену раздела и языка. */
const renderHooks = [];
const inputHooks = [];
const sectionHooks = [];

function make(tag, text, className) {
  const element = document.createElement(tag);
  if (text !== undefined) element.textContent = text;
  if (className) element.className = className;
  return element;
}

/** Без лишних изменений: экранный диктор не читает то же самое снова. */
function setText(element, text) {
  if (element.textContent !== text) element.textContent = text;
}

// ---------- связь ----------

// номер соединения; не повторяется и после перезагрузки страницы
let session = Date.now();
let connected = false;
let connecting = false;
let state = null;
let section = "overview";
let minimized = false;
/** Подписка на ввод, подтверждённая daemon; `null`: неизвестна. */
let inputActual = null;
/** Номер соединения, в котором сейчас меняется подписка. */
let inputBusy = null;
/** id запроса -> обработчик ответа. */
const waiting = new Map();
/** Ответы, пришедшие раньше, чем стал известен id. */
const early = new Map();

function showError(text) {
  setText($("error-text"), text);
  $("error").hidden = false;
  setText($("status"), "");
}

function onEvent({ session: from, message }) {
  if (from !== session) return;
  if (message === null) {
    disconnected(t("status.lost"));
    return;
  }
  if (message.type === "input") {
    onInput(message);
    return;
  }
  if (message.type === "state") {
    state = message;
    render();
  }
  if (message.id === null || message.id === undefined) {
    if (message.type === "error") showError(message.message);
    return;
  }
  const done = waiting.get(message.id);
  if (done) done(message);
  else early.set(message.id, message);
}

/** Отправляет запрос и ждёт ответ с тем же id. Неудача: Error с текстом. */
async function request(body) {
  const mine = session;
  let id;
  try {
    id = await bridge.send(mine, body);
  } catch (error) {
    throw new Error(String(error.message || error));
  }
  if (mine !== session || !connected) throw new Error(t("status.lost"));
  const reply = early.get(id) || await new Promise((resolve) => {
    const timer = setTimeout(() => finish(null), REPLY_LIMIT_MS);
    function finish(message) {
      clearTimeout(timer);
      waiting.delete(id);
      resolve(message);
    }
    waiting.set(id, finish);
  });
  early.delete(id);
  if (!reply) throw new Error(mine === session ? t("status.timeout") : t("status.lost"));
  if (reply.type === "error") throw new Error(reply.message);
  return reply;
}

/** Запрос по действию пользователя: итог виден на экране. `true`: выполнено.
 *  `done`: текст или функция, дающая его по свежему состоянию. */
async function act(body, done, control) {
  $("error").hidden = true;
  setText($("status"), t("status.working"));
  if (control) control.dataset.busy = "1";
  try {
    await request(body);
    // свежее состояние до того, как поля снова станут следовать за ним
    if (body.type !== "shutdown") await request({ type: "get_state" });
    setText($("status"), typeof done === "function" ? done() : done);
    return true;
  } catch (error) {
    showError(error.message);
    return false;
  } finally {
    if (control) delete control.dataset.busy;
    // вернуть переключатели к тому, что действует на самом деле
    render();
  }
}

function disconnected(reason) {
  // события прежнего соединения больше не нужны
  session += 1;
  connected = false;
  inputActual = null;
  state = null;
  for (const finish of [...waiting.values()]) finish(null);
  early.clear();
  resetForms();
  clearInput();
  $("online").hidden = true;
  $("nav").hidden = true;
  if ($("side-pad")) $("side-pad").hidden = true;
  $("offline").hidden = false;
  setText($("offline-text"), reason);
  setText($("status"), "");
}

/** Одна попытка. `true`: подключились. */
async function connect() {
  if (connected || connecting) return connected;
  connecting = true;
  session += 1;
  early.clear();
  try {
    await bridge.connect(session);
    connected = true;
    const input = wantsInput();
    // пока идёт первая подписка, другие не отправляются
    inputBusy = session;
    await request({ type: "subscribe", input });
    inputActual = input;
    inputBusy = null;
    $("offline").hidden = true;
    $("online").hidden = false;
    $("nav").hidden = false;
    if ($("side-pad")) $("side-pad").hidden = false;
    $("error").hidden = true;
    // раздел мог смениться, пока шло подключение
    syncInput();
  } catch (error) {
    disconnected(String(error.message || error));
  } finally {
    connecting = false;
  }
  return connected;
}

async function startDaemon() {
  $("start").disabled = true;
  $("error").hidden = true;
  setText($("offline-text"), t("offline.starting"));
  try {
    await bridge.startDaemon();
    for (const wait of START_WAITS_MS) {
      await new Promise((resolve) => setTimeout(resolve, wait));
      if (await connect()) break;
    }
  } catch (error) {
    showError(String(error.message || error));
    setText($("offline-text"), t("offline.not_running"));
  } finally {
    $("start").disabled = false;
  }
}

/** Ввод нужен в разделах «Обзор», «Тест ввода» и «Тюнинг» (живой график стиков) несвёрнутого окна. */
function wantsInput() {
  return (section === "check" || section === "overview" || section === "tuning")
    && !minimized && !document.hidden;
}

/** Приводит подписку к открытому разделу. Запросы идут строго по одному:
 *  следующий после ответа на предыдущий, поэтому их порядок не меняется. */
async function syncInput() {
  const mine = session;
  if (!connected || inputBusy === mine) return;
  inputBusy = mine;
  let failures = 0;
  while (connected && mine === session && wantsInput() !== inputActual) {
    const input = wantsInput();
    try {
      await request({ type: "subscribe", input });
      if (mine !== session) break;
      inputActual = input;
      failures = 0;
    } catch (error) {
      if (mine !== session) break;
      // дошёл ли запрос, неизвестно: отправить заново
      inputActual = null;
      failures += 1;
      if (failures >= INPUT_ATTEMPTS) {
        // следующая попытка при смене раздела или возврате в окно
        showError(error.message);
        break;
      }
      await new Promise((resolve) => setTimeout(resolve, INPUT_RETRY_MS));
    }
  }
  if (inputBusy === mine) inputBusy = null;
}

// ---------- формы: не затирать то, что редактирует пользователь ----------

const forms = [];

/** `load` заполняет поля из состояния, пока пользователь их не менял. */
function form(root, load) {
  const item = { root, load, dirty: false, version: 0 };
  const edited = () => {
    item.dirty = true;
    item.version += 1;
  };
  root.addEventListener("input", edited);
  root.addEventListener("change", edited);
  forms.push(item);
  return item;
}

function syncForm(item) {
  const focused = document.activeElement;
  const editing = item.root.contains(focused) && focused.tagName !== "BUTTON";
  if (state && !item.dirty && !editing) item.load();
}

/** Отправляет содержимое формы; правки, сделанные во время ожидания, сохраняются. */
async function submit(item, body, done) {
  const version = item.version;
  if (await act(body, done) && item.version === version) {
    item.dirty = false;
    syncForm(item);
  }
}

function resetForms() {
  forms.forEach((item) => { item.dirty = false; });
}

/** Основные настройки, поверх них настройки активного профиля. */
function effective() {
  const { settings, profiles, active_profile: active } = state.config;
  // профиль активной программы действует вместо выбранного
  const profile = profiles.find((p) => p.name === (state.auto_profile || active));
  return Object.assign({}, settings, profile ? profile.settings : {});
}

// ---------- общее состояние ----------

const writable = (pad) => pad.full || (pad.bus === "bt" && state.config.full_bluetooth);

/** Итог изменения настроек геймпада: daemon отвечает ok и тогда, когда писать
 *  пока некуда. */
function applied(done) {
  return () => {
    if (state.pads.some(writable)) return done;
    if (state.pads.length === 0) return t("status.applied_connect");
    return t("status.applied_bt");
  };
}
const busName = (bus) => (bus === "usb" ? "USB" : "Bluetooth");
function modelName(model) {
  switch (model) {
    case "dualsense": return "DualSense";
    case "dualsense-edge": return "DualSense Edge";
    case "dualshock4": return "DualShock 4";
    case "switch-pro": return "Switch Pro";
    case "generic-hid": return t("pad.generic_hid");
    default: return "DualSense";
  }
}

function batteryText(pad) {
  if (!pad.full) return t("pad.charge_compat");
  const percent = pad.battery_percent === null ? null : `${pad.battery_percent}%`;
  const statusKeys = {
    discharging: "charge.discharging",
    charging: "charge.charging",
    full: "charge.full",
    not_charging: "charge.not_charging",
    error: "charge.error",
  };
  const status = statusKeys[pad.charging] ? t(statusKeys[pad.charging]) : null;
  return [percent, status].filter(Boolean).join(", ") || t("pad.charge_unknown");
}

/** Перестраивает список, только когда изменились данные или язык, и не теряет фокус. */
function rebuild(list, data, item) {
  const key = `${i18n.getLang()}:${JSON.stringify(data)}`;
  if (list.dataset.key === key) return;
  list.dataset.key = key;
  const focus = list.contains(document.activeElement) ? document.activeElement.dataset.focus : null;
  list.replaceChildren(...data.map(item));
  if (focus) {
    const again = [...list.querySelectorAll("[data-focus]")].find((e) => e.dataset.focus === focus);
    if (again) again.focus();
  }
}

function render() {
  if (!state) return;
  const { pads, config } = state;
  $("no-pad").hidden = pads.length > 0;
  const limited = pads.filter((pad) => !pad.full);
  $("compat").hidden = limited.length === 0;
  const numbers = limited.map((pad) => `#${pad.id}`).join(", ");
  setText($("compat-text"), config.full_bluetooth
    ? t("banner.compat_pending", { pads: numbers })
    : t("banner.compat_limited", { pads: numbers }));

  rebuild($("pads"), pads, (pad) => {
    const card = make("li");
    const tags = make("p", undefined, "tags");
    tags.append(
      make("span", busName(pad.bus), "tag"),
      make("span", pad.full ? t("pad.all_features") : t("pad.compat"), pad.full ? "tag good" : "tag warn"),
    );
    if (pad.verified === false) {
      tags.append(make("span", t("exp.pill"), "tag exp"));
    }
    card.append(
      make("h3", `#${pad.id} ${modelName(pad.model)}`),
      tags,
      make("p", t("pad.charge", { text: batteryText(pad) })),
    );
    if (pad.full && pad.battery_percent !== null) {
      const low = pad.battery_percent <= 20;
      const bar = make("progress", undefined, low ? "battery low" : "battery");
      bar.max = 100;
      bar.value = pad.battery_percent;
      bar.setAttribute("aria-label", t("pad.charge_aria"));
      card.append(bar);
    }
    return card;
  });
  setText($("overview-profile"), state.auto_profile
    ? t("overview.profile_auto", { name: state.auto_profile })
    : config.active_profile || t("overview.profile_none"));
  let mic = t("overview.mic_unknown");
  if (!config.mic_button) mic = t("overview.mic_off_setting");
  else if (state.mic_muted !== null) mic = state.mic_muted ? t("overview.mic_muted") : t("overview.mic_live");
  setText($("overview-mic"), mic);

  renderSidePad(pads, config);
  renderCheck();
  forms.forEach(syncForm);
  renderNow();
  renderProfiles();
  renderSettings();
  renderHooks.forEach((hook) => hook());
}

function renderSidePad(pads, config) {
  const widget = $("side-pad");
  if (!widget) return;
  const dot = $("side-pad-dot");
  const name = $("side-pad-name");
  const charge = $("side-pad-charge");
  const meta = $("side-pad-meta");
  const track = $("side-pad-track");
  const bar = $("side-pad-bar");
  const pad = pads[0];
  if (!pad) {
    dot.className = "status-dot";
    setText(name, t("side.no_pad"));
    setText(charge, "");
    charge.className = "side-pad-charge";
    setText(meta, t("side.connect_hint"));
    track.hidden = true;
    return;
  }
  dot.className = pad.full ? "status-dot on" : "status-dot warn";
  const count = pads.length > 1 ? ` (+${pads.length - 1})` : "";
  setText(name, `${modelName(pad.model)}${count}`);
  const profile = state.auto_profile || config.active_profile;
  const mode = pad.full ? busName(pad.bus) : `${busName(pad.bus)} · ${t("side.compat_short")}`;
  setText(meta, profile ? `${mode} · ${profile}` : mode);
  if (pad.full && pad.battery_percent !== null) {
    const low = pad.battery_percent <= 20;
    setText(charge, `${pad.battery_percent}%`);
    charge.className = low ? "side-pad-charge low" : "side-pad-charge";
    track.hidden = false;
    bar.style.width = `${Math.max(0, Math.min(100, pad.battery_percent))}%`;
    bar.className = low ? "low" : "";
  } else {
    setText(charge, "");
    charge.className = "side-pad-charge";
    track.hidden = true;
  }
}

// ---------- картинки геймпада ----------

const PART_TARGETS = {
  touchpad: "light",
  players: "light",
  l2: "triggers",
  r2: "triggers",
  stick_l: "check",
  stick_r: "check",
  face: "check",
  dpad: "check",
  mic: "settings",
  ps: "settings",
};

function partLabel(part) {
  return `${t(`part.${part}.t`)}. ${t(`part.${part}.d`)}`;
}

const initialParts = Object.fromEntries(
  Object.entries(PART_TARGETS).map(([part, target]) => [part, [t(`part.${part}.t`), t(`part.${part}.d`), target]]),
);

const overviewView = PadView($("view-overview"), {
  parts: initialParts,
  onHover(part) {
    setText($("part-info"), part ? partLabel(part) : t("overview.part_hint"));
  },
  onSelect(part) {
    const target = PART_TARGETS[part];
    openSection(target);
    $(`title-${target}`).focus();
  },
});
const checkView = PadView($("view-check"));
const lightView = PadView($("view-light"));
const triggerView = PadView($("view-triggers"));

// ---------- проверка ----------

let checkPad = null;
let latestInput = null;
let latestHz = 0;
let drawPending = false;

for (const name of BUTTON_ORDER) {
  const chip = make("li", buttonTitle(name));
  chip.dataset.button = name;
  $("buttons").append(chip);
}

function updateButtonChips() {
  for (const chip of $("buttons").children) {
    setText(chip, buttonTitle(chip.dataset.button));
  }
}

function renderCheck() {
  const select = $("check-pad");
  rebuild(select, state.pads.map((p) => [p.id, p.bus]), ([id, bus]) => {
    const option = make("option", `#${id}, ${busName(bus)}`);
    option.value = id;
    return option;
  });
  const pad = state.pads.find((p) => p.id === checkPad) || state.pads[0];
  const id = pad ? pad.id : null;
  if (id !== checkPad) {
    checkPad = id;
    clearInput();
  }
  if (pad) select.value = String(pad.id);
  select.disabled = !pad;
  for (const name of EDGE_BUTTONS) {
    $("buttons").querySelector(`[data-button="${name}"]`).hidden =
      !pad || pad.model !== "dualsense-edge";
  }
  const can = Boolean(pad && writable(pad));
  $("rumble-go").disabled = !can;
  $("rumble-stop").disabled = !can;
  let why = t("check.rumble_why_none");
  if (can) why = t("check.rumble_why_ok");
  else if (pad) why = t("check.rumble_why_compat");
  setText($("rumble-why"), why);
}

function onInput(message) {
  if (message.pad !== checkPad || !wantsInput()) return;
  latestInput = message.input;
  latestHz = Number(message.hz) || 0;
  inputHooks.forEach((hook) => hook(message.input));
  // не чаще кадров экрана
  if (!drawPending) {
    drawPending = true;
    requestAnimationFrame(drawInput);
  }
}

function drawStick(name, x, y) {
  const dot = $(`stick-${name}`);
  dot.style.left = `${(x / 255) * 100}%`;
  dot.style.top = `${(y / 255) * 100}%`;
  setText($(`stick-${name}-text`), `X ${x}, Y ${y}`);
}

function drawInput() {
  drawPending = false;
  const input = latestInput;
  if (!input) return;
  // На «Обзоре» оживает только модель геймпада: остальные виджеты скрыты
  if (section === "overview") {
    overviewView.setInput(input);
    return;
  }
  $("check-wait").hidden = true;
  if ($("check-hz")) {
    if (latestHz > 0) {
      const ms = (1000 / latestHz).toFixed(1);
      setText($("check-hz"), `${latestHz} Hz · ${ms} ms`);
      $("check-hz").hidden = false;
    } else {
      $("check-hz").hidden = true;
    }
  }
  for (const chip of $("buttons").children) {
    const on = input.buttons.includes(chip.dataset.button);
    chip.classList.toggle("on", on);
  }
  const pressed = input.buttons.map((name) => buttonTitle(name)).join(", ");
  setText($("pressed"), pressed || t("common.nothing"));
  drawStick("l", input.lx, input.ly);
  drawStick("r", input.rx, input.ry);
  checkView.setInput(input);
  $("l2").value = input.l2;
  $("r2").value = input.r2;
  if ($("l2-value")) setText($("l2-value"), String(input.l2));
  if ($("r2-value")) setText($("r2-value"), String(input.r2));
  const pad = state && state.pads.find((p) => p.id === checkPad);
  const compat = Boolean(pad && !pad.full);
  const missing = compat ? t("check.compat_missing") : t("common.no_data");
  [0, 1].forEach((i) => {
    const touch = input.touch[i];
    const dot = $(`touch-${i}`);
    dot.hidden = !touch;
    if (touch) {
      dot.style.left = `${Math.min(touch[0] / 1920, 1) * 100}%`;
      dot.style.top = `${Math.min(touch[1] / 1080, 1) * 100}%`;
    }
  });
  let touches = input.touch.map((pt) => `X ${pt[0]}, Y ${pt[1]}`).join("; ");
  if (!touches) touches = compat ? missing : t("check.no_touch");
  setText($("touch-text"), touches);
  const axes = (values, digits) =>
    values ? values.map((v) => (v === null ? "?" : v.toFixed(digits))).join(" / ") : missing;
  setText($("gyro"), axes(input.gyro, 1));
  setText($("accel"), axes(input.accel, 2));
}

function clearInput() {
  latestInput = null;
  latestHz = 0;
  checkView.setInput(null);
  overviewView.setInput(null);
  $("check-wait").hidden = false;
  if ($("check-hz")) $("check-hz").hidden = true;
  for (const chip of $("buttons").children) {
    chip.classList.remove("on");
  }
  setText($("pressed"), t("common.nothing"));
  for (const name of ["l", "r"]) {
    $(`stick-${name}`).style.left = "50%";
    $(`stick-${name}`).style.top = "50%";
    setText($(`stick-${name}-text`), t("common.no_data"));
  }
  $("l2").value = 0;
  $("r2").value = 0;
  if ($("l2-value")) setText($("l2-value"), "0");
  if ($("r2-value")) setText($("r2-value"), "0");
  $("touch-0").hidden = true;
  $("touch-1").hidden = true;
  setText($("touch-text"), t("check.no_touch"));
  setText($("gyro"), t("common.no_data"));
  setText($("accel"), t("common.no_data"));
}

$("check-pad").addEventListener("change", (event) => {
  checkPad = Number(event.target.value);
  clearInput();
  render();
});

$("rumble-go").addEventListener("click", () => {
  const seconds = Math.min(Math.max(Number($("rumble-seconds").value) || 1, 0.1), 5);
  const body = {
    type: "rumble",
    left: Number($("rumble-left").value),
    right: Number($("rumble-right").value),
    ms: Math.round(seconds * 1000),
  };
  if (checkPad !== null) body.pad = checkPad;
  act(body, t("check.rumble_started"));
});
$("rumble-stop").addEventListener("click", () => {
  const body = { type: "rumble", left: 0, right: 0, ms: 0 };
  if (checkPad !== null) body.pad = checkPad;
  act(body, t("check.rumble_stopped"));
});

// ---------- подсветка ----------

const hex = (color) => "#" + color.map((c) => c.toString(16).padStart(2, "0")).join("");
const rgb = (text) => [1, 3, 5].map((at) => parseInt(text.slice(at, at + 2), 16));

function lightText(light) {
  if (!light) return t("common.not_set");
  if (light.effect === "static") return t("light.now_static", { hex: hex(light.color) });
  const sec = light.period_ms / 1000;
  return light.effect === "breathe"
    ? t("light.now_breathe", { hex: hex(light.color), sec })
    : t("light.now_rainbow", { sec });
}

function ledsText(n) {
  if (n === undefined || n === null) return t("common.not_set_pl");
  const key = `light.leds_${n}`;
  const val = t(key);
  return val !== key ? val : String(n);
}

function showLightFields() {
  const effect = $("light-effect").value;
  $("light-color-row").hidden = effect === "rainbow";
  $("light-period-row").hidden = effect === "static";
  if ($("light-hex")) setText($("light-hex"), $("light-color").value);
}

const lightForm = form($("light-form"), () => {
  const light = effective().light;
  if (light) {
    $("light-effect").value = light.effect;
    if (light.color) $("light-color").value = hex(light.color);
    if (light.period_ms !== undefined) $("light-period").value = light.period_ms / 1000;
  } else {
    $("light-effect").value = "static";
    $("light-color").value = "#0000ff";
  }
  showLightFields();
});
$("light-effect").addEventListener("change", showLightFields);
$("light-color").addEventListener("input", () => {
  if ($("light-hex")) setText($("light-hex"), $("light-color").value);
});
for (const swatch of document.querySelectorAll(".color-presets button[data-color]")) {
  swatch.addEventListener("click", () => {
    const color = swatch.dataset.color;
    $("light-color").value = color;
    if ($("light-hex")) setText($("light-hex"), color);
    $("light-color").dispatchEvent(new Event("input", { bubbles: true }));
    $("light-color").dispatchEvent(new Event("change", { bubbles: true }));
  });
}

/** Предпросмотр следует за полями формы, а не только за применёнными настройками. */
function previewLight() {
  if (!state) return;
  const settings = effective();
  let light = settings.light;
  if (lightForm.dirty) {
    const effect = $("light-effect").value;
    const seconds = Number($("light-period").value);
    light = { effect, period_ms: seconds >= 0.5 ? seconds * 1000 : 4000 };
    if (effect !== "rainbow") light.color = rgb($("light-color").value);
  }
  lightView.setLight(light);
  lightView.setPlayers(ledsForm.dirty ? Number($("leds").value) : settings.player_leds);
}

$("light-apply").addEventListener("click", () => {
  const effect = $("light-effect").value;
  const light = { effect };
  if (effect !== "rainbow") light.color = rgb($("light-color").value);
  if (effect !== "static") {
    const seconds = Number($("light-period").value);
    if (!(seconds >= 0.5 && seconds <= 60)) {
      showError(t("light.period_err"));
      return;
    }
    light.period_ms = Math.round(seconds * 1000);
  }
  submit(lightForm, { type: "apply", settings: { light } }, applied(t("light.applied")));
});
$("light-reset").addEventListener("click", () => {
  lightForm.dirty = false;
  act({ type: "clear_settings", fields: ["light"] }, applied(t("light.cleared")));
});

const ledsForm = form($("leds-form"), () => {
  const leds = effective().player_leds;
  $("leds").value = leds !== undefined ? String(leds) : "0";
});
for (const item of [lightForm, ledsForm]) {
  // после обработчиков самой формы: они помечают её изменённой
  item.root.addEventListener("input", previewLight);
  item.root.addEventListener("change", previewLight);
}
$("leds-apply").addEventListener("click", () => {
  const settings = { player_leds: Number($("leds").value) };
  submit(ledsForm, { type: "apply", settings }, applied(t("light.leds_applied")));
});
$("leds-reset").addEventListener("click", () => {
  ledsForm.dirty = false;
  act({ type: "clear_settings", fields: ["player_leds"] }, applied(t("light.leds_cleared")));
});

// ---------- триггеры ----------

const field = (key, titleKey, min, max, value) => ({ key, titleKey, min, max, value });
const strength = (key, titleKey, max = 8) => field(key, titleKey, 0, max, 4);
const frequency = field("frequency", "tfield.frequency", 0, 255, 20);
const zones = { key: "zones", titleKey: "triggers.zones_title", zones: true };

/** Режимы и их параметры; сочетания значений проверяет программа. */
const MODES = {
  off: { titleKey: "tmode.off", fields: [] },
  feedback: {
    titleKey: "tmode.feedback",
    fields: [field("position", "tfield.position", 0, 9, 3), strength("strength", "tfield.strength")],
  },
  weapon: {
    titleKey: "tmode.weapon",
    fields: [field("start", "tfield.start", 2, 7, 2), field("end", "tfield.end", 3, 8, 6),
      strength("strength", "tfield.strength")],
  },
  vibration: {
    titleKey: "tmode.vibration",
    fields: [field("position", "tfield.position", 0, 9, 1), strength("amplitude", "tfield.amplitude"), frequency],
  },
  multi_feedback: { titleKey: "tmode.multi_feedback", fields: [zones] },
  multi_vibration: { titleKey: "tmode.multi_vibration", fields: [zones, frequency] },
  bow: {
    titleKey: "tmode.bow",
    fields: [field("start", "tfield.start", 0, 7, 1), field("end", "tfield.end", 1, 8, 6),
      strength("strength", "tfield.strength"), strength("snap", "tfield.snap")],
  },
  galloping: {
    titleKey: "tmode.galloping",
    fields: [field("start", "tfield.start", 0, 8, 1), field("end", "tfield.end", 1, 9, 8),
      field("first", "tfield.first", 0, 6, 1), field("second", "tfield.second", 1, 7, 5), frequency],
  },
  machine: {
    titleKey: "tmode.machine",
    fields: [field("start", "tfield.start", 0, 8, 1), field("end", "tfield.end", 1, 9, 8),
      strength("amp_a", "tfield.amp_a", 7), strength("amp_b", "tfield.amp_b", 7), frequency,
      field("period", "tfield.period", 0, 255, 5)],
  },
};

function presetTitle(name) {
  const key = `tpreset.${name}`;
  const val = t(key);
  return val !== key ? val : name;
}

function triggerText(effect) {
  if (!effect) return t("common.not_set_m");
  return MODES[effect.mode] ? t(MODES[effect.mode].titleKey) : effect.mode;
}

function labelled(title, control) {
  const label = make("label");
  label.append(make("span", title), control);
  return label;
}

function numberInput(min, max, value) {
  const input = make("input");
  input.type = "number";
  input.min = min;
  input.max = max;
  input.step = 1;
  input.value = value;
  return input;
}

function triggerEditor(key, titleKey, applyKey) {
  const root = make("fieldset", undefined, "card-flex");
  const legend = make("legend", t(titleKey));
  const nowPrefix = make("span", t("common.now"));
  const now = make("span");
  const nowLine = make("p", undefined, "now-line");
  nowLine.append(nowPrefix, " ", now);
  const preset = make("select");
  const presetLabel = labelled(t("triggers.preset"), preset);
  const mode = make("select");
  const modeLabel = labelled(t("triggers.mode"), mode);
  for (const [value, info] of Object.entries(MODES)) {
    const option = make("option", t(info.titleKey));
    option.value = value;
    mode.append(option);
  }
  const fields = make("div");
  const graphWrap = make("div", undefined, "graph-wrap");
  const graph = make("div", undefined, "graph");
  graph.setAttribute("role", "img");
  const bars = Array.from({ length: 10 }, () => make("i"));
  graph.append(...bars);
  const axis = make("div", undefined, "graph-axis");
  axis.setAttribute("aria-hidden", "true");
  for (let i = 0; i < 10; i += 1) axis.append(make("span", String(i)));
  graphWrap.append(graph, axis);
  const note = make("p");
  note.id = `note-${key}`;
  const actions = make("div", undefined, "card-actions row");
  const apply = make("button", t(applyKey), "primary");
  apply.type = "button";
  apply.setAttribute("aria-describedby", note.id);
  const reset = make("button", t("btn.reset"), "ghost");
  reset.type = "button";
  actions.append(apply, reset);
  root.append(legend, nowLine, presetLabel, modeLabel, fields, graphWrap, note, actions);
  $("trigger-forms").append(root);

  let inputs = {};
  let drawn = 0;
  /** Эффект из состояния, показанный в полях; `null`: поля менял пользователь. */
  let shown = null;
  let savedPresets = [];

  function read() {
    const effect = { mode: mode.value };
    // пустое поле это неверное значение, а не ноль
    const value = (input) => (input.value === "" ? -1 : Number(input.value));
    for (const item of MODES[mode.value].fields) {
      const input = inputs[item.key];
      effect[item.key] = item.zones ? input.map(value) : value(input);
    }
    return effect;
  }

  async function preview() {
    const mine = ++drawn;
    let result = null;
    try {
      result = await bridge.triggerPreview(read());
    } catch {
      // значение не помещается в байт: это тоже неверный ввод
    }
    if (mine !== drawn) return;
    const valid = Boolean(result && result.valid);
    const levels = valid ? result.zones : Array(10).fill(0);
    bars.forEach((bar, i) => { bar.style.height = `${(levels[i] / 8) * 100}%`; });
    graph.setAttribute("aria-label",
      t("triggers.graph_aria", { title: t(titleKey), levels: levels.join(", ") }));
    let text = "";
    if (!valid) text = t("triggers.invalid");
    else if (!result.official) text = t("triggers.unofficial");
    setText(note, text);
    note.className = valid ? "unofficial" : "invalid";
    apply.disabled = !valid;
  }

  function show(effect) {
    mode.value = effect.mode;
    graph.classList.toggle("idle", effect.mode === "off");
    inputs = {};
    fields.replaceChildren();
    for (const item of MODES[effect.mode].fields) {
      const value = effect[item.key];
      const fieldTitle = t(item.titleKey);
      if (item.zones) {
        const group = make("div", undefined, "zones");
        group.setAttribute("role", "group");
        group.setAttribute("aria-label", fieldTitle);
        inputs[item.key] = Array.from({ length: 10 }, (_, i) => {
          const input = numberInput(0, 8, value ? value[i] : 0);
          group.append(labelled(t("triggers.zone_n", { n: i }), input));
          return input;
        });
        fields.append(make("p", fieldTitle), group);
      } else {
        inputs[item.key] = numberInput(item.min, item.max, value === undefined ? item.value : value);
        fields.append(labelled(fieldTitle, inputs[item.key]));
      }
    }
    preview();
  }

  function renderPresets() {
    const prevIdx = preset.selectedIndex;
    preset.replaceChildren(make("option", t("btn.choose")), ...savedPresets.map(({ name, effect }) => {
      const option = make("option", presetTitle(name));
      option.dataset.effect = JSON.stringify(effect);
      return option;
    }));
    if (prevIdx >= 0 && prevIdx < preset.options.length) preset.selectedIndex = prevIdx;
  }

  const item = form(root, () => {
    const effect = effective()[key];
    const text = JSON.stringify(effect || null);
    // поля перестраиваются только при изменении
    if (effect && MODES[effect.mode] && text !== shown) show(effect);
    shown = text;
  });
  mode.addEventListener("change", () => {
    shown = null;
    show({ mode: mode.value });
  });
  preset.addEventListener("change", () => {
    const chosen = preset.options[preset.selectedIndex].dataset.effect;
    if (chosen) {
      shown = null;
      show(JSON.parse(chosen));
    }
  });
  fields.addEventListener("input", () => {
    shown = null;
    preview();
  });
  apply.addEventListener("click", () => {
    submit(
      item,
      { type: "apply", settings: { [key]: read() } },
      applied(t("triggers.applied", { title: t(titleKey) })),
    );
  });
  reset.addEventListener("click", async () => {
    item.dirty = false;
    if (await act({ type: "clear_settings", fields: [key] }, applied(t("triggers.cleared", { title: t(titleKey) })))) {
      shown = null;
      show({ mode: "off" });
    }
  });

  show({ mode: "off" });
  return {
    key,
    now,
    reset,
    setPresets(presets) {
      savedPresets = presets;
      renderPresets();
    },
    relabel() {
      const currentEffect = read();
      setText(legend, t(titleKey));
      setText(nowPrefix, t("common.now"));
      setText(presetLabel.firstChild, t("triggers.preset"));
      setText(modeLabel.firstChild, t("triggers.mode"));
      for (const option of mode.options) {
        if (MODES[option.value]) setText(option, t(MODES[option.value].titleKey));
      }
      renderPresets();
      setText(apply, t(applyKey));
      setText(reset, t("btn.reset"));
      show(currentEffect);
    },
    off() {
      item.dirty = false;
      shown = null;
      show({ mode: "off" });
    },
  };
}

const triggers = [
  triggerEditor("left_trigger", "triggers.left", "triggers.apply_left"),
  triggerEditor("right_trigger", "triggers.right", "triggers.apply_right"),
];

$("triggers-off").addEventListener("click", async () => {
  const off = { mode: "off" };
  const settings = { left_trigger: off, right_trigger: off };
  if (await act({ type: "apply", settings }, applied(t("triggers.off_done")))) {
    triggers.forEach((tr) => tr.off());
  }
});

function renderNow() {
  const settings = effective();
  const baseSettings = state.config.settings || {};
  const primaryPad = state.pads[0];
  const activeCheckPad = state.pads.find((p) => p.id === checkPad) || primaryPad;
  const primaryModel = primaryPad ? primaryPad.model : "dualsense";
  setText($("light-now"), settings.light ? lightText(settings.light) : t("light.default_ps"));
  setText($("leds-now"), ledsText(settings.player_leds));
  if ($("light-reset")) $("light-reset").disabled = !baseSettings.light && !settings.light;
  if ($("leds-reset")) {
    $("leds-reset").disabled = baseSettings.player_leds === undefined && settings.player_leds === undefined;
  }
  if ($("overview-light")) {
    setText($("overview-light"), settings.light ? lightText(settings.light) : t("light.default_ps"));
  }
  triggers.forEach((tr) => {
    setText(tr.now, triggerText(settings[tr.key]));
    tr.reset.disabled = baseSettings[tr.key] === undefined && settings[tr.key] === undefined;
  });
  const on = (effect) => Boolean(effect && effect.mode !== "off");
  if ($("overview-triggers")) {
    const parts = [];
    if (on(settings.left_trigger)) parts.push(`L2: ${triggerText(settings.left_trigger)}`);
    if (on(settings.right_trigger)) parts.push(`R2: ${triggerText(settings.right_trigger)}`);
    setText($("overview-triggers"), parts.join(", ") || t("common.off_pl"));
  }
  const micLit = Boolean(state.config.mic_button && state.mic_muted);
  for (const view of [overviewView, checkView, triggerView]) {
    view.setLight(settings.light);
    view.setPlayers(settings.player_leds);
    view.setMicMuted(micLit);
  }
  lightView.setMicMuted(micLit);
  overviewView.setModel(primaryModel);
  lightView.setModel(primaryModel);
  triggerView.setModel(primaryModel);
  checkView.setModel(activeCheckPad ? activeCheckPad.model : "dualsense");
  triggerView.mark({ l2: on(settings.left_trigger), r2: on(settings.right_trigger) });
  previewLight();
}

// ---------- профили ----------

function summary(settings) {
  const parts = [];
  if (settings.native_passthrough) parts.push(t("profiles.sum_passthrough"));
  if (settings.light) parts.push(t("profiles.sum_light", { v: lightText(settings.light) }));
  if (settings.player_leds !== undefined) parts.push(t("profiles.sum_leds", { v: ledsText(settings.player_leds) }));
  if (settings.left_trigger) parts.push(t("profiles.sum_left", { v: triggerText(settings.left_trigger) }));
  if (settings.right_trigger) parts.push(t("profiles.sum_right", { v: triggerText(settings.right_trigger) }));
  if (settings.tuning) parts.push(t("profiles.sum_tuning"));
  if (settings.smart_reload && settings.smart_reload.enabled) parts.push(t("profiles.sum_smart_reload"));
  if (settings.audio_haptics && settings.audio_haptics.enabled) parts.push(t("profiles.sum_haptics"));
  return parts.join("; ") || t("profiles.summary_empty");
}

/** Профиль с таким названием: имена сравниваются без учёта регистра. */
function findProfile(name) {
  const key = name.trim().toLowerCase();
  return state && state.config.profiles.find((p) => p.name.toLowerCase() === key);
}

/** Название профиля, загруженного в форму кнопкой «Изменить». */
let editing = null;

/** Что получится при сохранении формы. */
function profileDraft() {
  const name = $("profile-name").value.trim();
  const apps = $("profile-apps").value.split("\n").map((a) => a.trim()).filter(Boolean);
  /** Будет заменён. */
  const replaced = findProfile(name);
  /** Из него можно взять настройки: заменяемый, иначе открытый «Изменить». */
  const source = replaced || (editing === null ? undefined : findProfile(editing));
  const kept = source && $("profile-keep").checked ? source : null;
  let settings = {};
  if (kept) {
    settings = kept.settings;
  } else {
    const current = effective();
    for (const box of $("profile-parts").querySelectorAll("input:checked")) {
      if (current[box.value] !== undefined) settings[box.value] = current[box.value];
    }
  }
  return { profile: { name, settings, apps }, replaced, source, kept };
}

/** Предупреждения о том, что изменится в существующих профилях. */
function profileWarning({ profile, replaced, source }) {
  const parts = [];
  if (replaced) {
    parts.push(t("profiles.warn_replace", { name: replaced.name }));
    const before = replaced.apps.join(", ");
    const after = profile.apps.join(", ");
    if (before && !after) {
      parts.push(t("profiles.warn_apps_clear", { before }));
    } else if (before && before !== after) {
      parts.push(t("profiles.warn_apps_change", { before, after }));
    }
  } else if (source && profile.name) {
    parts.push(t("profiles.warn_new_keep", { name: source.name }));
  }
  return parts.join(" ");
}

function updateProfileForm() {
  if (!state) return;
  const draft = profileDraft();
  const { source, kept, replaced, profile } = draft;
  $("profile-keep-row").hidden = !source;
  if (source) setText($("profile-keep-text"), t("profiles.keep_from", { name: source.name }));
  $("profile-parts").disabled = Boolean(kept);
  setText($("profile-save"), replaced ? t("profiles.replace_btn") : t("profiles.save_btn"));
  $("profile-save").disabled = profile.name === "";
  const from = kept
    ? t("profiles.from_profile", { name: kept.name })
    : t("profiles.from_current");
  setText($("profile-preview"), t("profiles.preview_prefix", { from, summary: summary(profile.settings) }));
  const warning = profileWarning(draft);
  setText($("profile-warning"), warning);
  $("profile-warning").hidden = warning === "";
}

/** Кнопка, которая действует только со второго нажатия. `question` может быть строкой или функцией. */
function confirmButton(button, question, run) {
  let savedTitle = null;
  let savedLabel = null;
  let armed = false;
  const reset = () => {
    if (!armed) return;
    armed = false;
    if (savedTitle !== null) button.textContent = savedTitle;
    if (savedLabel) button.setAttribute("aria-label", savedLabel);
  };
  button.addEventListener("blur", reset);
  button.addEventListener("click", () => {
    if (!armed) {
      savedTitle = button.textContent;
      savedLabel = button.getAttribute("aria-label");
      armed = true;
      button.textContent = typeof question === "function" ? question() : question;
      button.removeAttribute("aria-label");
      return;
    }
    reset();
    run();
  });
}

function profileButton(text, profile, focusKey) {
  const button = make("button", text);
  button.type = "button";
  button.setAttribute("aria-label", `${text}: ${profile.name}`);
  button.dataset.focus = `${focusKey}:${profile.name}`;
  return button;
}

/** Переносит фокус, если он пропал вместе с кнопкой `from`: ушедшего в другое
 *  место пользователя не трогает. */
function restoreFocus(from, to) {
  const now = document.activeElement;
  if (!now || now === document.body || now === from) to.focus();
}

function profileCard(profile) {
  const card = make("li", undefined, profile.active ? "active" : "");
  card.append(
    make("h3", profile.active ? `${profile.name} ${t("common.active_mark")}` : profile.name),
    make("p", summary(profile.settings)),
  );
  if (profile.apps.length) {
    card.append(make("p", t("profiles.apps_list", { apps: profile.apps.join(", ") }), "hint"));
  }
  const activate = profileButton(t("btn.activate"), profile, "activate");
  activate.addEventListener("click", () =>
    act({ type: "activate_profile", name: profile.name }, applied(t("profiles.activated"))));
  const edit = profileButton(t("btn.edit"), profile, "edit");
  edit.addEventListener("click", () => {
    $("profile-name").value = profile.name;
    $("profile-apps").value = profile.apps.join("\n");
    $("profile-keep").checked = true;
    editing = profile.name;
    updateProfileForm();
    $("profile-name").focus();
  });
  const duplicate = profileButton(t("profiles.duplicate"), profile, "duplicate");
  duplicate.addEventListener("click", () =>
    act({ type: "duplicate_profile", name: profile.name }, t("profiles.duplicated")));
  const renameBox = make("div", undefined, "rename-inline");
  renameBox.hidden = true;
  const renameInput = make("input");
  renameInput.type = "text";
  renameInput.maxLength = 40;
  renameInput.value = profile.name;
  const renameOk = make("button", t("btn.save"), "primary");
  renameOk.type = "button";
  const renameCancel = make("button", t("btn.cancel"), "ghost");
  renameCancel.type = "button";
  const submitRename = async () => {
    const next = renameInput.value.trim();
    if (!next || next === profile.name) {
      renameBox.hidden = true;
      return;
    }
    if (await act({ type: "rename_profile", old_name: profile.name, new_name: next }, t("profiles.renamed"))) {
      renameBox.hidden = true;
    }
  };
  renameOk.addEventListener("click", submitRename);
  renameInput.addEventListener("keydown", (event) => {
    if (event.key === "Enter") submitRename();
    if (event.key === "Escape") renameBox.hidden = true;
  });
  renameCancel.addEventListener("click", () => { renameBox.hidden = true; });
  renameBox.append(renameInput, renameOk, renameCancel);

  const renameBtn = profileButton(t("profiles.rename"), profile, "rename");
  renameBtn.addEventListener("click", () => {
    renameBox.hidden = !renameBox.hidden;
    if (!renameBox.hidden) {
      renameInput.value = profile.name;
      renameInput.focus();
      renameInput.select();
    }
  });
  const exportOne = profileButton(t("profiles.export_one"), profile, "export_one");
  exportOne.addEventListener("click", async () => {
    try {
      const saved = await bridge.exportProfileOne({
        name: profile.name,
        settings: profile.settings,
        apps: profile.apps,
      });
      if (saved) setText($("status"), t("profiles.exported"));
    } catch (error) {
      showError(String(error.message || error));
    }
  });
  const remove = profileButton(t("btn.delete"), profile, "delete");
  confirmButton(remove, () => t("profiles.confirm_delete", { name: profile.name }), async () => {
    const at = [...$("profiles").children].indexOf(card);
    await act({ type: "delete_profile", name: profile.name }, t("profiles.deleted"));
    // карточки больше нет: фокус соседней, без профилей полю названия
    const cards = $("profiles").children;
    const next = cards[Math.min(at, cards.length - 1)];
    restoreFocus(remove, next ? next.querySelector("button") : $("profile-name"));
  });
  const row = make("div", undefined, "row");
  row.append(activate, edit, duplicate, renameBtn, exportOne, remove);
  card.append(renameBox, row);
  return card;
}

function renderProfiles() {
  const { profiles, active_profile: active } = state.config;
  setText($("profiles-active"), t("profiles.active", { name: active || t("common.none") }));
  $("profile-none").disabled = !active;
  $("profiles-empty").hidden = profiles.length > 0;
  rebuild($("profiles"), profiles.map((p) => ({ ...p, active: p.name === active })), profileCard);
  updateProfileForm();
}

$("profile-none").addEventListener("click", async () => {
  const button = $("profile-none");
  const was = state.config.profiles.findIndex((p) => p.name === state.config.active_profile);
  const done = applied(t("profiles.deactivated"));
  if (!await act({ type: "activate_profile", name: null }, done)) return;
  // кнопка выключилась: фокус на «Активировать» отключённого профиля
  const card = $("profiles").children[was];
  restoreFocus(button, card ? card.querySelector("button") : $("title-profiles"));
});
// раньше общего обработчика формы: он показывает уже новое состояние
$("profile-name").addEventListener("input", () => {
  // очищенное название: форма больше не про прежний профиль
  if ($("profile-name").value.trim() === "") {
    editing = null;
    $("profile-keep").checked = false;
  }
});
$("profile-form").addEventListener("input", updateProfileForm);
$("profile-form").addEventListener("change", updateProfileForm);
$("profile-save").addEventListener("click", async () => {
  const { profile, replaced } = profileDraft();
  const done = replaced
    ? t("profiles.replaced", { name: replaced.name })
    : t("profiles.saved");
  await act({ type: "save_profile", profile }, done);
});

// ---------- игры ----------

let gamesBusy = false;

function gameProblemText(game) {
  if (game.problem_code) {
    const key = `games.prob_${game.problem_code}`;
    const list = (game.problem_args || []).join(", ");
    const translated = t(key, { list });
    if (translated !== key) return translated;
  }
  return game.problem;
}

function gameCard(game) {
  const card = make("li", undefined, game.enabled ? "active" : "");
  const tags = make("p", undefined, "tags");
  tags.append(make("span", game.enabled ? t("common.enabled") : t("common.disabled"), game.enabled ? "tag good" : "tag"));
  if (game.arch) tags.append(make("span", game.arch === "x64" ? t("games.arch_64") : t("games.arch_32"), "tag"));
  card.append(make("h3", game.name), tags, make("p", game.path, "hint"));
  if (game.problem) card.append(make("p", gameProblemText(game), "unofficial"));
  if (game.enabled) card.append(make("p", t("games.files", { files: game.dlls.join(", ") }), "hint"));
  const row = make("div", undefined, "row");
  const button = (text, focusKey) => {
    const element = make("button", text);
    element.type = "button";
    element.setAttribute("aria-label", `${text}: ${game.name}`);
    element.dataset.focus = `${focusKey}:${game.path}`;
    row.append(element);
    return element;
  };
  if (game.enabled) {
    button(t("btn.disable"), "disable").addEventListener("click", () =>
      gameAction(() => bridge.disableGame(game.path), t("games.disabled_done")));
  } else if (game.arch && !game.problem) {
    const on = button(t("btn.enable"), "enable");
    on.className = "primary";
    on.addEventListener("click", () =>
      gameAction(() => bridge.enableGame(game.path), t("games.enabled_done")));
  }
  const remove = button(t("btn.remove"), "remove");
  confirmButton(remove, () => t("games.confirm_remove"), async () => {
    await gameAction(() => bridge.removeGame(game.path), t("games.removed_done"));
    restoreFocus(remove, $("game-path"));
  });
  card.append(row);
  return card;
}

async function loadGames() {
  try {
    const games = await bridge.games();
    $("games-empty").hidden = games.length > 0;
    rebuild($("games"), games, gameCard);
  } catch (error) {
    showError(String(error.message || error));
  }
}

/** Действие с файлами игры: по одному, список после него перечитывается. */
async function gameAction(run, done) {
  if (gamesBusy) return false;
  gamesBusy = true;
  $("error").hidden = true;
  setText($("status"), t("status.working"));
  let ok = false;
  try {
    await run();
    ok = true;
    setText($("status"), done);
  } catch (error) {
    showError(String(error.message || error));
  }
  await loadGames();
  gamesBusy = false;
  return ok;
}

async function addGame() {
  const path = $("game-path").value.trim();
  if (!path) {
    showError(t("games.err_empty"));
    return;
  }
  if (await gameAction(() => bridge.addGame(path), t("games.added_done"))) {
    $("game-path").value = "";
  }
}

$("game-add").addEventListener("click", addGame);
$("game-path").addEventListener("keydown", (event) => {
  if (event.key === "Enter") addGame();
});
$("game-pick").addEventListener("click", async () => {
  $("game-pick").disabled = true;
  try {
    const path = await bridge.pickGame();
    if (path) {
      $("game-path").value = path;
      $("game-add").focus();
    }
  } catch (error) {
    showError(String(error.message || error));
  } finally {
    $("game-pick").disabled = false;
  }
});

// ---------- настройки ----------

/** Запрос `configure`: незаданное не меняется. */
const configure = (change) => ({
  type: "configure",
  full_bluetooth: null,
  low_battery_percent: null,
  mic_button: null,
  autostart: null,
  minimize_to_tray: null,
  udp_enabled: null,
  udp_port: null,
  dsu_enabled: null,
  dsu_port: null,
  virtual_pad: null,
  hide_pad: null,
  ...change,
});

function renderSettings() {
  const { config, pads } = state;
  const minTray = config.minimize_to_tray !== false;
  if (typeof bridge.setCloseToTray === "function") {
    bridge.setCloseToTray(minTray);
  }
  const toggles = [
    ["full-bt", config.full_bluetooth],
    ["mic", config.mic_button],
    ["minimize-to-tray", minTray],
    ["autostart", state.autostart],
  ];
  for (const [id, on] of toggles) {
    const box = $(id);
    if (!box) continue;
    const asking = id === "full-bt" && !$("full-bt-confirm").hidden;
    if (!box.dataset.busy && !asking) box.checked = on;
  }
  rebuild($("power"), pads.map((p) => ({ id: p.id, bus: p.bus })), (pad) => {
    const item = make("li");
    if (pad.bus === "usb") {
      item.textContent = t("settings.power_usb", { id: pad.id });
    } else {
      const button = make("button", t("settings.power_btn", { id: pad.id }));
      button.type = "button";
      button.dataset.focus = `power:${pad.id}`;
      button.addEventListener("click", () =>
        act({ type: "power_off", pad: pad.id }, t("settings.power_done")));
      item.append(button);
    }
    return item;
  });
  $("power-empty").hidden = pads.length > 0;
}

function setFullBluetooth(on) {
  const done = on ? t("settings.bt_on_done") : t("settings.bt_off_done");
  act(configure({ full_bluetooth: on }), done, $("full-bt"));
}

$("full-bt").addEventListener("change", (event) => {
  const asking = !$("full-bt-confirm").hidden;
  if (event.target.checked) {
    // сначала предупреждение
    $("full-bt-confirm").hidden = false;
    $("full-bt-yes").focus();
  } else if (asking) {
    $("full-bt-confirm").hidden = true;
  } else {
    setFullBluetooth(false);
  }
});
$("full-bt-yes").addEventListener("click", () => {
  $("full-bt-confirm").hidden = true;
  $("full-bt").focus();
  setFullBluetooth(true);
});
$("full-bt-no").addEventListener("click", () => {
  $("full-bt-confirm").hidden = true;
  $("full-bt").checked = false;
  $("full-bt").focus();
});
for (const [id, key] of [
  ["mic", "mic_button"],
  ["minimize-to-tray", "minimize_to_tray"],
  ["autostart", "autostart"],
]) {
  if ($(id)) {
    $(id).addEventListener("change", (event) =>
      act(configure({ [key]: event.target.checked }), t("status.saved"), event.target));
  }
}

const batteryForm = form($("battery-form"), () => {
  $("battery").value = state.config.low_battery_percent;
});
$("battery-save").addEventListener("click", () => {
  const input = $("battery");
  const percent = Number(input.value);
  if (input.value === "" || !Number.isInteger(percent) || percent < 0 || percent > 100) {
    showError(t("settings.battery_err"));
    return;
  }
  submit(batteryForm, configure({ low_battery_percent: percent }), t("settings.battery_saved"));
});

confirmButton($("shutdown"), () => t("settings.shutdown_confirm"), () =>
  act({ type: "shutdown" }, t("settings.shutdown_done")));

if ($("lang-select")) {
  $("lang-select").addEventListener("change", (event) => {
    i18n.setLang(event.target.value);
  });
}

// ---------- разделы и запуск ----------

function openSection(name) {
  section = name;
  for (const button of $("nav").children) {
    if (button.dataset.section === name) button.setAttribute("aria-current", "page");
    else button.removeAttribute("aria-current");
  }
  for (const part of document.querySelectorAll(".section")) {
    part.hidden = part.id !== `section-${name}`;
  }
  $("error").hidden = true;
  setText($("status"), "");
  clearInput();
  syncInput();
  // файлы игр могли измениться, пока раздел был закрыт
  if (name === "games") loadGames();
  sectionHooks.forEach((hook) => hook(name));
}

for (const button of $("nav").children) {
  button.addEventListener("click", () => openSection(button.dataset.section));
}
for (const button of document.querySelectorAll("[data-goto]")) {
  button.addEventListener("click", () => {
    openSection(button.dataset.goto);
    $(`title-${button.dataset.goto}`).focus();
  });
}
$("error-close").addEventListener("click", () => { $("error").hidden = true; });
$("start").addEventListener("click", startDaemon);
$("retry").addEventListener("click", () => {
  setText($("offline-text"), t("offline.connecting"));
  connect();
});
// переподключение по событию, без опроса
window.addEventListener("focus", () => { connect(); });
document.addEventListener("visibilitychange", syncInput);
window.addEventListener("focus", syncInput);

// Горячие клавиши: Alt+1..9 переключают разделы, Escape закрывает ошибку/подтверждение.
document.addEventListener("keydown", (event) => {
  if (event.key === "Escape") {
    if (!$("error").hidden) $("error").hidden = true;
    if ($("full-bt-confirm") && !$("full-bt-confirm").hidden) $("full-bt-no").click();
    if ($("import-confirm") && !$("import-confirm").hidden) $("import-no").click();
    return;
  }
  if (event.altKey && !event.ctrlKey && !event.metaKey && !event.shiftKey && connected) {
    const idx = Number(event.key) - 1;
    const buttons = $("nav").children;
    if (Number.isInteger(idx) && idx >= 0 && idx < buttons.length) {
      event.preventDefault();
      const target = buttons[idx].dataset.section;
      openSection(target);
      $(`title-${target}`).focus();
    }
  }
});

async function loadPresets() {
  try {
    const presets = await bridge.triggerPresets();
    triggers.forEach((tr) => tr.setPresets(presets));
  } catch (error) {
    showError(t("triggers.presets_err", { err: error.message || error }));
  }
}

// ---------- тема корпуса DualSense ----------

function setPadSkin(skin) {
  const next = ["wire", "dark", "white"].includes(skin) ? skin : "wire";
  document.documentElement.dataset.padSkin = next;
  for (const btn of document.querySelectorAll("[data-pad-skin-btn]")) {
    btn.setAttribute("aria-pressed", String(btn.dataset.padSkinBtn === next));
  }
  try {
    window.localStorage.setItem("padlite.padSkin", next);
  } catch {
    // в изолированном окружении localStorage может быть недоступен
  }
}

for (const btn of document.querySelectorAll("[data-pad-skin-btn]")) {
  btn.addEventListener("click", () => setPadSkin(btn.dataset.padSkinBtn));
}
try {
  setPadSkin(window.localStorage.getItem("padlite.padSkin") || "wire");
} catch {
  setPadSkin("wire");
}

// Ссылка на поддержку автора (Ko-fi)
const SUPPORT_URL = "https://ko-fi.com/V0K22BGZ58";
if ($("support-author")) {
  $("support-author").addEventListener("click", async () => {
    const url = ($("support-author").dataset.supportUrl || SUPPORT_URL).trim();
    if (!url) {
      setText($("status"), t("status.support_soon"));
      return;
    }
    try {
      if (typeof bridge.openSupport === "function") {
        await bridge.openSupport();
      } else {
        window.open(url, "_blank", "noopener,noreferrer");
      }
    } catch (error) {
      showError(String(error.message || error));
    }
  });
}

function calloutLabel(key) {
  return t(`callout.${key}`);
}

i18n.onChange(() => {
  updateButtonChips();
  overviewView.setPartLabels(partLabel);
  overviewView.setCalloutLabels(calloutLabel);
  setText($("part-info"), t("overview.part_hint"));
  triggers.forEach((tr) => tr.relabel());
  if (state) {
    render();
    if (section === "games") loadGames();
  } else {
    clearInput();
  }
});

// Применяем сохранённый/системный язык сразу при загрузке
i18n.applyDom();
updateButtonChips();
overviewView.setCalloutLabels(calloutLabel);

(async () => {
  try {
    await bridge.listen(onEvent);
    await bridge.watchMinimized((now) => {
      minimized = now;
      syncInput();
    });
  } catch (error) {
    disconnected(t("app.start_err", { err: error.message || error }));
    return;
  }
  await loadPresets();
  bridge.appVersion().then(
    (version) => {
      setText($("version"), `PadLite ${version}`);
      if ($("about-version")) setText($("about-version"), `PadLite ${version}`);
    },
    () => {}, // без номера подпись остаётся с названием
  );
  connect();
})();
