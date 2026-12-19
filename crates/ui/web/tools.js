// Разделы: диагностика стиков, диагностика конфликтов, файлы профилей, управление ПК.
// Общие функции и i18n (`t`, `i18n`, `BUTTON_ORDER`, `buttonTitle`) берутся из app.js.
"use strict";

// ---------- диагностика стиков ----------

const REST_MS = 3000;
/** Столько отсчётов хватает на любую проверку; старые отбрасываются. */
const MAX_SAMPLES = 4000;
const DRIFT_STYLE = {
  good: "tag good",
  slight: "tag warn",
  bad: "tag bad",
};
/** Идущая проверка: `{kind: "rest"|"circle", left, right, timer}`. */
let stickRun = null;

inputHooks.push((input) => {
  if (!stickRun || stickRun.left.length >= MAX_SAMPLES) return;
  stickRun.left.push([input.lx, input.ly]);
  stickRun.right.push([input.rx, input.ry]);
});

function stickButtons() {
  const kind = stickRun && stickRun.kind;
  $("stick-rest").disabled = Boolean(kind);
  $("stick-circle").disabled = kind === "rest";
  setText($("stick-circle"), kind === "circle" ? t("check.diag_circle_done") : t("check.diag_circle"));
}

function cancelStickRun() {
  if (stickRun) clearTimeout(stickRun.timer);
  stickRun = null;
  setText($("stick-progress"), "");
  stickButtons();
}

const percent = (value) => `${(value * 100).toFixed(1)}%`;

/** Многоугольник наибольших отклонений поверх идеального круга. */
function circleGraph(sectors) {
  const SVG = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("viewBox", "-1.5 -1.5 3 3");
  svg.setAttribute("class", "circle-graph");
  svg.setAttribute("aria-hidden", "true");
  const ideal = document.createElementNS(SVG, "circle");
  ideal.setAttribute("r", 1);
  ideal.setAttribute("class", "ideal");
  const shape = document.createElementNS(SVG, "polygon");
  shape.setAttribute("points", sectors.map((radius, i) => {
    const angle = ((i + 0.5) * 10 * Math.PI) / 180;
    return `${(radius * Math.cos(angle)).toFixed(3)},${(radius * Math.sin(angle)).toFixed(3)}`;
  }).join(" "));
  svg.append(ideal, shape);
  return svg;
}

async function showStickResult(run) {
  const result = $("stick-result");
  result.replaceChildren();
  for (const [titleKey, samples] of [["check.stick_l_title", run.left], ["check.stick_r_title", run.right]]) {
    const box = make("div");
    box.append(make("h3", t(titleKey)));
    if (run.kind === "rest") {
      const report = await bridge.stickRest(samples);
      if (!report) {
        box.append(make("p", t("check.diag_low_data"), "unofficial"));
      } else {
        const style = DRIFT_STYLE[report.verdict] || "tag";
        box.append(
          make("p", t(`drift.${report.verdict}`), style),
          make("p", t("check.diag_rest_stats", {
            drift: percent(report.drift),
            noise: percent(report.noise),
          }), "hint"),
        );
      }
    } else {
      const report = await bridge.stickCircle(samples);
      if (!report) {
        box.append(make("p", t("check.diag_no_edge"), "unofficial"));
      } else {
        box.append(
          circleGraph(report.sectors),
          make("p", t("check.diag_circle_stats", {
            cov: Math.round(report.coverage * 100),
            rad: percent(report.average_radius),
            err: report.error_percent.toFixed(1),
          }), "hint"),
        );
      }
    }
    result.append(box);
  }
}

async function finishStickRun() {
  const run = stickRun;
  if (!run) return;
  cancelStickRun();
  try {
    await showStickResult(run);
    setText($("stick-progress"), t("check.diag_done"));
  } catch (error) {
    showError(String(error.message || error));
  }
}

function startStickRun(kind) {
  cancelStickRun();
  stickRun = { kind, left: [], right: [], timer: null };
  $("stick-result").replaceChildren();
  if (kind === "rest") {
    setText($("stick-progress"), t("check.diag_rest_run"));
    stickRun.timer = setTimeout(finishStickRun, REST_MS);
  } else {
    setText($("stick-progress"), t("check.diag_circle_run"));
  }
  stickButtons();
}

$("stick-rest").addEventListener("click", () => startStickRun("rest"));
$("stick-circle").addEventListener("click", () => {
  if (stickRun && stickRun.kind === "circle") finishStickRun();
  else startStickRun("circle");
});

// ---------- Диагностика ----------

const lastFindings = new WeakMap();

function adviceItem(finding) {
  const item = make("li", undefined, `advice ${finding.severity}`);
  const head = make("div", undefined, "advice-head");
  const sevKey = `sev.${finding.severity}`;
  const sevText = t(sevKey) !== sevKey ? t(sevKey) : finding.severity;
  let title = finding.title;
  let advice = finding.advice;
  if (finding.code) {
    const tk = `doc.${finding.code}.t`;
    const tv = t(tk);
    if (tv !== tk) title = tv;
    if (finding.code !== "write_errors") {
      const ak = `doc.${finding.code}.a`;
      const av = t(ak);
      if (av !== ak) advice = av;
    }
  }
  head.append(
    make("span", sevText, `sev-badge ${finding.severity}`),
    make("h3", title),
  );
  item.append(head, make("p", advice));
  return item;
}

function renderFindingsList(list) {
  const findings = lastFindings.get(list);
  if (findings) list.replaceChildren(...findings.map(adviceItem));
}

async function runDoctor(list) {
  try {
    const findings = await bridge.doctor({
      daemon: Boolean(state),
      pads: state ? state.pads : [],
      fullBluetooth: Boolean(state && state.config.full_bluetooth),
      problems: state ? state.problems || [] : [],
      hiddenByUs: Boolean(state && state.hide_status === "active"),
    });
    lastFindings.set(list, findings);
    list.replaceChildren(...findings.map(adviceItem));
  } catch (error) {
    showError(String(error.message || error));
  }
}

$("doctor-run").addEventListener("click", async () => {
  if (connected) {
    try {
      await request({ type: "get_state" });
    } catch (error) {
      showError(error.message);
    }
  }
  runDoctor($("findings"));
});
$("offline-doctor").addEventListener("click", () => runDoctor($("offline-findings")));

// ---------- файлы профилей ----------

/** Профили из выбранного файла, ждущие подтверждения. */
let incoming = null;

function hideImport() {
  incoming = null;
  $("import-confirm").hidden = true;
}

$("profiles-export").addEventListener("click", async () => {
  try {
    if (await bridge.exportProfiles(state.config.profiles)) {
      setText($("status"), t("profiles.exported"));
    }
  } catch (error) {
    showError(String(error.message || error));
  }
});

$("profiles-import").addEventListener("click", async () => {
  hideImport();
  $("error").hidden = true;
  try {
    const profiles = await bridge.pickProfiles();
    if (!profiles) return;
    incoming = profiles;
    const names = profiles.map((p) => p.name);
    const replaced = names.filter((name) => findProfile(name));
    let text = t("profiles.import_preview", { names: names.join(", ") });
    if (replaced.length) text += t("profiles.import_replace", { names: replaced.join(", ") });
    setText($("import-text"), text);
    $("import-confirm").hidden = false;
    $("import-yes").focus();
  } catch (error) {
    showError(String(error.message || error));
  }
});

$("import-yes").addEventListener("click", async () => {
  const profiles = incoming;
  if (!profiles) return;
  hideImport();
  await act({ type: "import_profiles", profiles }, t("profiles.imported"));
  $("profiles-import").focus();
});
$("import-no").addEventListener("click", () => {
  hideImport();
  $("profiles-import").focus();
});

$("auto-switch").addEventListener("change", (event) =>
  act(configure({ auto_switch: event.target.checked }), t("status.saved"), event.target));

// ---------- управление ПК (мышь и клавиатура) ----------

let keyNames = [];

function mouseActions() {
  return [
    ["mouse:left", t("mact.left")],
    ["mouse:right", t("mact.right")],
    ["mouse:middle", t("mact.middle")],
    ["wheel:1", t("mact.wheel_up")],
    ["wheel:-1", t("mact.wheel_down")],
  ].concat(keyNames.map((name) => [`key:${name}`, t("mact.key", { name })]));
}

function select(options, value, title) {
  const element = make("select");
  element.setAttribute("aria-label", title);
  for (const [key, text] of options) {
    const option = make("option", text);
    option.value = key;
    element.append(option);
  }
  element.value = value;
  return element;
}

/** Кнопки, которые можно назначить: PS занята приостановкой мыши. */
const bindable = () => BUTTON_ORDER
  .filter((name) => name !== "ps")
  .map((name) => [name, buttonTitle(name)]);

const actionKey = (action) => `${action.kind}:${action.value}`;

function actionValue(text) {
  const at = text.indexOf(":");
  const kind = text.slice(0, at);
  const value = text.slice(at + 1);
  return { kind, value: kind === "wheel" ? Number(value) : value };
}

function bindingRow(binding) {
  const row = make("li", undefined, "binding");
  const remove = make("button", t("btn.remove"), "ghost");
  remove.type = "button";
  remove.addEventListener("click", () => {
    row.remove();
    // экран разошёлся с настройками: следующий показ состояния перестроит список
    delete $("mouse-bindings").dataset.key;
    $("mouse-add").focus();
    $("mouse-form").dispatchEvent(new Event("change"));
  });
  row.append(
    select(bindable(), binding.button, t("mouse.btn_aria")),
    make("span", "→", "binding-arrow"),
    select(mouseActions(), actionKey(binding.action), t("mouse.act_aria")),
    remove,
  );
  return row;
}

const NUMBERS = ["touch_speed", "gyro_speed", "gyro_deadzone", "stick_speed", "stick_deadzone"];

function fillGyroButtons() {
  const sel = $("mouse-gyro_button");
  const current = sel.value || "l2";
  sel.replaceChildren(...bindable().map(([name, title]) => {
    const option = make("option", title);
    option.value = name;
    return option;
  }));
  sel.value = current;
}
fillGyroButtons();

function syncMouseControls() {
  const touchRow = $("mouse-touch-speed-row");
  if (touchRow) touchRow.classList.toggle("muted-field", !$("mouse-touchpad").checked);
  const gyroMode = $("mouse-gyro").value;
  const gyroBtnRow = $("mouse-gyro-btn-row");
  if (gyroBtnRow) gyroBtnRow.hidden = gyroMode !== "while_held";
  const gyroParams = $("mouse-gyro-params");
  if (gyroParams) gyroParams.classList.toggle("muted-field", gyroMode === "off");
  const stickParams = $("mouse-stick-params");
  if (stickParams) stickParams.classList.toggle("muted-field", $("mouse-stick").value === "off");
}

const mouseForm = form($("mouse-form"), () => {
  const map = state.config.mouse;
  if (!map) return;
  $("mouse-enabled").checked = map.enabled;
  $("mouse-touchpad").checked = map.touchpad;
  $("mouse-gyro").value = map.gyro;
  $("mouse-gyro_button").value = map.gyro_button;
  $("mouse-stick").value = map.stick;
  for (const key of NUMBERS) $(`mouse-${key}`).value = Math.round(map[key] * 100) / 100;
  rebuild($("mouse-bindings"), map.bindings, bindingRow);
  syncMouseControls();
});

for (const id of ["mouse-touchpad", "mouse-gyro", "mouse-stick"]) {
  $(id).addEventListener("change", syncMouseControls);
}

function readMouse() {
  const map = {
    enabled: $("mouse-enabled").checked,
    touchpad: $("mouse-touchpad").checked,
    gyro: $("mouse-gyro").value,
    gyro_button: $("mouse-gyro_button").value,
    stick: $("mouse-stick").value,
    bindings: [...$("mouse-bindings").children].map((row) => {
      const [button, action] = row.querySelectorAll("select");
      return { button: button.value, action: actionValue(action.value) };
    }),
  };
  for (const key of NUMBERS) {
    const input = $(`mouse-${key}`);
    if (input.value === "" || !input.checkValidity()) {
      const title = input.dataset.titleKey ? t(input.dataset.titleKey) : key;
      throw new Error(t("mouse.num_range_err", { title, min: input.min, max: input.max }));
    }
    map[key] = Number(input.value);
  }
  return map;
}

$("mouse-add").addEventListener("click", () => {
  const row = bindingRow({ button: "cross", action: { kind: "key", value: "enter" } });
  $("mouse-bindings").append(row);
  // список изменён пользователем: следующий показ состояния перестроит его заново
  delete $("mouse-bindings").dataset.key;
  row.querySelector("select").focus();
  $("mouse-form").dispatchEvent(new Event("change"));
});
$("mouse-save").addEventListener("click", async () => {
  let mouse;
  try {
    mouse = readMouse();
  } catch (error) {
    showError(error.message);
    return;
  }
  delete $("mouse-bindings").dataset.key;
  submit(
    mouseForm,
    configure({ mouse }),
    mouse.enabled ? t("mouse.saved_on") : t("mouse.saved_off"),
  );
});

// ---------- связь с остальным окном ----------

renderHooks.push(() => {
  const { config } = state;
  if (!$("auto-switch").dataset.busy) $("auto-switch").checked = config.auto_switch;
  const auto = state.auto_profile;
  setText($("profiles-auto"), auto ? t("profiles.auto_active", { name: auto }) : "");
  $("profiles-export").disabled = config.profiles.length === 0;
  const problems = state.problems || [];
  $("problems").hidden = problems.length === 0;
  setText($("problems-text"), `${problems.join(" ")} `);
  const limited = state.pads.some((pad) => !pad.full);
  $("mouse-compat").hidden = !limited;
  if ($("mouse-paused")) {
    $("mouse-paused").hidden = !(config.mouse && config.mouse.enabled && state.mouse_paused);
  }
});

sectionHooks.push((name) => {
  if (name !== "check") cancelStickRun();
  if (name !== "profiles") hideImport();
  if (name === "doctor") runDoctor($("findings"));
});

i18n.onChange(() => {
  stickButtons();
  fillGyroButtons();
  delete $("mouse-bindings").dataset.key;
  renderFindingsList($("findings"));
  renderFindingsList($("offline-findings"));
});

(async () => {
  try {
    keyNames = await bridge.keyNames();
  } catch {
    keyNames = []; // без программы окно показывает только действия мыши
  }
  // строки, нарисованные раньше, чем пришли имена клавиш
  delete $("mouse-bindings").dataset.key;
  if (state) render();
})();
