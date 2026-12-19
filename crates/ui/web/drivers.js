// Раздел «Драйверы»: что работает сразу, а что требует установки, и сама установка.
// Общие функции (`$`, `make`, `setText`, `act`, `configure`, `t`) берутся из app.js.
"use strict";

/** Что работает без драйверов: ключ строки и раздел, где это настраивается. */
const FREE_FEATURES = [
  ["drivers.free_check", "check"],
  ["drivers.free_light", "light"],
  ["drivers.free_triggers", "triggers"],
  ["drivers.free_tuning", "tuning"],
  ["drivers.free_dsu", "settings"],
  ["drivers.free_profiles", "profiles"],
  ["drivers.free_games", "games"],
  ["drivers.free_mouse", "mouse"],
];

/** Функции с драйвером: поле настроек, состояние от daemon и ключи текстов. */
const DRIVER_FEATURES = [
  { id: "usbip", setting: "virtual_pad", status: "virtual_status", key: "vpad" },
  { id: "hidhide", setting: "hide_pad", status: "hide_status", key: "hide" },
];

/** Ответ программы по драйверам; `null`: ещё не прочитан. */
let drivers = null;
/** id драйвера, для которого открыто подтверждение. */
let askingDriver = null;
/** Идущая установка: `{id, phase, percent}`. */
let installing = null;
/** Неудача последней установки: `{id, code, detail}`. */
let installFailure = null;
/** Что сейчас нарисовано: без изменений карточки не перестраиваются. */
let driversDrawn = "";

const ICONS = {
  free: "M5 12.5l4.5 4.5L19 7.5",
  driver: "M8 8h8v8H8zM10 4v4M14 4v4M10 16v4M14 16v4M4 10h4M4 14h4M16 10h4M16 14h4",
};

/** Метка: один вид и одни слова во всех разделах. `kind`: "free" | "driver". */
function needTag(kind, text) {
  const SVG = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(SVG, "path");
  path.setAttribute("d", ICONS[kind]);
  svg.append(path);
  const tag = make("span", undefined, `tag need ${kind}`);
  tag.append(svg, make("span", text));
  return tag;
}

/** Метки, расставленные в разметке: `<span data-need="free">`. */
function drawNeedTags() {
  for (const place of document.querySelectorAll("[data-need]")) {
    const kind = place.dataset.need;
    place.replaceChildren(needTag(kind, t(`need.${kind}`)));
  }
}

const driverInfo = (id) => (drivers || []).find((d) => d.id === id);
const megabytes = (bytes) =>
  (bytes / 1e6).toLocaleString(i18n.getLang(), { maximumFractionDigits: 1 });

function actionButton(text, focusKey, run, className) {
  const button = make("button", text, className);
  button.type = "button";
  button.dataset.focus = focusKey;
  button.addEventListener("click", run);
  return button;
}

function failureText({ code, detail }) {
  const key = `drivers.err_${code}`;
  const text = t(key, { detail });
  return text === key ? t("drivers.err_failed", { detail: detail || code }) : text;
}

async function loadDrivers() {
  try {
    drivers = await bridge.driversStatus();
  } catch (error) {
    showError(String(error.message || error));
  }
  renderDrivers();
}

async function installDriver(feature) {
  if (installing) return;
  askingDriver = null;
  installFailure = null;
  installing = { id: feature.id, phase: "download", percent: 0 };
  $("error").hidden = true;
  renderDrivers();
  try {
    const reboot = await bridge.installDriver(feature.id);
    installing = null;
    await loadDrivers();
    // ради этой функции драйвер и ставили
    await act(configure({ [feature.setting]: true }),
      reboot ? t("drivers.done_reboot") : t("drivers.done"));
  } catch (error) {
    installing = null;
    installFailure = {
      id: feature.id,
      code: (error && error.code) || "failed",
      detail: (error && error.detail) || String((error && error.message) || ""),
    };
    await loadDrivers();
  }
}

function confirmPanel(feature, driver) {
  const panel = make("div", undefined, "driver-confirm");
  panel.setAttribute("role", "group");
  const title = make("strong", t("drivers.ask_title", { name: driver.name }));
  title.id = `ask-${feature.id}`;
  panel.setAttribute("aria-labelledby", title.id);

  const warnBox = make("div", undefined, "callout driver-warn");
  warnBox.append(make("div", t("drivers.warn_title"), "callout-title"));
  const recs = make("ul", undefined, "notes");
  recs.append(
    make("li", t("drivers.warn_optional")),
    make("li", t("drivers.warn_restore")),
    make("li", t(`drivers.${feature.key}_warn`)),
  );
  warnBox.append(recs);

  const stepsTitle = make("p", t("drivers.ask_steps_title"), "driver-steps-title");
  const steps = make("ol", undefined, "notes");
  steps.append(
    make("li", t("drivers.ask_download", { size: megabytes(driver.size) })),
    make("li", t("drivers.ask_check")),
    make("li", t("drivers.ask_admin", { publisher: driver.publisher })),
    make("li", t(driver.needs_reboot ? "drivers.ask_reboot" : "drivers.ask_no_reboot")),
    make("li", t("drivers.ask_remove", { name: driver.name })),
  );
  const row = make("div", undefined, "row");
  row.append(
    actionButton(t("drivers.ask_yes"), `yes:${feature.id}`, () => installDriver(feature), "primary"),
    actionButton(t("btn.cancel"), `no:${feature.id}`, () => {
      askingDriver = null;
      renderDrivers(`install:${feature.id}`);
    }),
  );
  panel.append(title, warnBox, stepsTitle, steps, row);
  return panel;
}

function progressPanel() {
  const box = make("div", undefined, "driver-progress");
  const { phase, percent } = installing;
  const label = make("p", t(`drivers.phase_${phase}`));
  label.id = "driver-phase";
  const bar = make("progress");
  bar.setAttribute("aria-labelledby", label.id);
  if (phase === "download") {
    bar.max = 100;
    bar.value = percent || 0;
  }
  box.append(label, bar);
  return box;
}

/** Метка справа от названия функции. */
function featureTag(driver) {
  if (!driver.installed) return needTag("driver", t("need.driver_name", { name: driver.name }));
  if (driver.reboot) return make("span", t("drivers.tag_reboot"), "tag warn");
  return make("span", t("drivers.tag_installed", { name: driver.name }), "tag good");
}

function statusText(feature, driver, on) {
  if (on && driver.reboot) return t("drivers.need_reboot");
  const code = state[feature.status] || "off";
  // daemon мог ещё не узнать об установке или удалении
  if (!driver.installed) return on ? t("drivers.st_no_driver") : "";
  return t(`drivers.st_${feature.key}_${code}`);
}

const GOOD_STATUS = ["active"];
const QUIET_STATUS = ["off", "waiting", "no_pad", "usb_connected", "need_full_bt", "paused", "starting"];

function driverCard(feature) {
  const driver = driverInfo(feature.id);
  const on = Boolean(state.config[feature.setting]);
  const card = make("li", undefined, "driver-card");
  card.dataset.driver = feature.id;

  const head = make("div", undefined, "driver-head");
  head.append(make("h3", t(`drivers.${feature.key}_title`)), featureTag(driver));
  card.append(head, make("p", t(`drivers.${feature.key}_desc`), "driver-desc"));

  const usable = driver.installed || on;
  const toggle = make("label", undefined, "toggle");
  const box = make("input");
  box.type = "checkbox";
  box.checked = on;
  box.disabled = !usable;
  box.dataset.focus = `toggle:${feature.id}`;
  box.addEventListener("change", () => act(
    configure({ [feature.setting]: box.checked }), t("status.saved"), box));
  toggle.append(box, make("span", t(`drivers.${feature.key}_toggle`)));
  if (!usable) toggle.classList.add("locked");
  card.append(toggle);

  const text = statusText(feature, driver, on);
  if (text) {
    const code = state[feature.status];
    const bad = driver.reboot || !driver.installed
      || !(GOOD_STATUS.includes(code) || QUIET_STATUS.includes(code));
    card.append(make("p", text, on && bad ? "unofficial driver-status" : "hint driver-status"));
  }

  const failed = installFailure && installFailure.id === feature.id;
  if (failed) {
    const message = make("p", failureText(installFailure), "invalid driver-status");
    message.setAttribute("role", "alert");
    card.append(message);
  }

  if (!driver.supported && !driver.installed) {
    card.append(make("p", t("drivers.err_arch"), "unofficial driver-status"));
    return card;
  }
  if (installing && installing.id === feature.id) {
    card.append(progressPanel());
    return card;
  }
  if (askingDriver === feature.id) {
    card.append(confirmPanel(feature, driver));
    return card;
  }

  const foot = make("div", undefined, "driver-foot");
  const row = make("div", undefined, "row");
  if (driver.installed) {
    row.append(actionButton(t("drivers.uninstall"), `uninstall:${feature.id}`, async () => {
      try {
        await bridge.uninstallDriver();
        setText($("status"), t("drivers.uninstall_hint", { name: driver.name }));
      } catch (error) {
        showError(failureText(error));
      }
    }, "ghost"));
  } else {
    const install = actionButton(t("drivers.install", { name: driver.name }),
      `install:${feature.id}`, () => {
        askingDriver = feature.id;
        installFailure = null;
        renderDrivers(`yes:${feature.id}`);
      }, "primary");
    install.disabled = Boolean(installing);
    row.append(install);
  }
  row.append(actionButton(t("drivers.page"), `page:${feature.id}`, async () => {
    try {
      await bridge.driverPage(feature.id);
    } catch (error) {
      showError(failureText(error));
    }
  }, "ghost"));
  const facts = [
    driver.installed ? driver.name : `${driver.name} ${driver.version}`,
    driver.publisher,
    driver.license,
  ];
  if (!driver.installed) facts.push(t("drivers.size", { size: megabytes(driver.size) }));
  foot.append(row, make("p", facts.join(" · "), "hint driver-facts"));
  card.append(foot, make("p", t(`drivers.${feature.key}_note`), "hint driver-note"));
  return card;
}

/** `focus`: куда перевести фокус после перерисовки; иначе он остаётся на месте. */
function renderDrivers(focus) {
  if (!state || !drivers) return;
  const key = JSON.stringify([
    i18n.getLang(), drivers, askingDriver, installing, installFailure,
    DRIVER_FEATURES.map((f) => [state.config[f.setting], state[f.status]]),
  ]);
  const list = $("driver-cards");
  if (key !== driversDrawn) {
    driversDrawn = key;
    const now = list.contains(document.activeElement) ? document.activeElement.dataset.focus : null;
    list.replaceChildren(...DRIVER_FEATURES.map(driverCard));
    const target = focus || now;
    const again = target && list.querySelector(`[data-focus="${target}"]`);
    if (again) again.focus();
  }
  const reboot = drivers.filter((d) => d.reboot).map((d) => d.name);
  $("drivers-reboot").hidden = reboot.length === 0;
  setText($("drivers-reboot-text"), t("drivers.reboot_banner", { names: reboot.join(", ") }));
}

function drawFeatureMap() {
  $("free-features").replaceChildren(...FREE_FEATURES.map(([key, target]) => {
    const item = make("li");
    const link = make("button", t(key), "feature-link");
    link.type = "button";
    link.addEventListener("click", () => {
      openSection(target);
      $(`title-${target}`).focus();
    });
    item.append(link);
    return item;
  }));
  $("driver-features").replaceChildren(...DRIVER_FEATURES.map((feature) => {
    const item = make("li");
    const link = make("button", t(`drivers.${feature.key}_title`), "feature-link");
    link.type = "button";
    link.addEventListener("click", () => {
      const card = $("driver-cards").querySelector(`[data-driver="${feature.id}"]`);
      if (!card) return;
      card.scrollIntoView({ block: "nearest" });
      const control = card.querySelector("button, input:not(:disabled)");
      if (control) control.focus();
    });
    item.append(link, make("span", t(`drivers.${feature.key}_needs`), "hint"));
    return item;
  }));
}

renderHooks.push(() => {
  if ($("games-virtual-note")) {
    $("games-virtual-note").hidden = !state.config.virtual_pad;
  }
  renderDrivers();
});

sectionHooks.push((name) => {
  if (name === "drivers") loadDrivers();
  else askingDriver = null;
});
window.addEventListener("focus", () => {
  // драйвер могли удалить или поставить в другом окне
  if (section === "drivers" && connected && !installing) loadDrivers();
});

i18n.onChange(() => {
  drawNeedTags();
  drawFeatureMap();
  renderDrivers();
});

bridge.listenDriver((progress) => {
  if (!installing || progress.id !== installing.id) return;
  installing = progress;
  const bar = document.querySelector(".driver-progress progress");
  // проценты меняются часто: карточка при этом не перестраивается
  if (bar && bar.hasAttribute("value") && progress.phase === "download") {
    bar.value = progress.percent || 0;
  } else {
    renderDrivers();
  }
}).catch(() => {}); // без событий не видно только процентов

drawNeedTags();
drawFeatureMap();
