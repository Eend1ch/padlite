// v1.1.0 UI controllers: Pro Stick & Gyro Tuning (Milestone 4), 3-Tier Triggers (Milestone 5),
// Starter Presets & Running Apps picker (Milestone 3), Local UDP Telemetry API (Milestone 5).
"use strict";

(() => {
  const SVG_NS = "http://www.w3.org/2000/svg";

  function svgEl(tag, attrs, parent) {
    const el = document.createElementNS(SVG_NS, tag);
    for (const [k, v] of Object.entries(attrs || {})) el.setAttribute(k, String(v));
    if (parent) parent.append(el);
    return el;
  }

  function defaultStick() {
    return {
      inner_deadzone: 0.05,
      outer_deadzone: 1.0,
      anti_deadzone: 0.0,
      shape: "radial",
      curve: { kind: "linear" },
    };
  }

  function defaultEdgeRemap() {
    return {
      back_left: { kind: "none" },
      back_right: { kind: "none" },
      fn1: { kind: "none" },
      fn2: { kind: "none" },
    };
  }

  function defaultTuning() {
    return {
      left_stick: defaultStick(),
      right_stick: defaultStick(),
      gyro: {
        mode: "off",
        activation: "hold_l2",
        sensitivity_x: 1.0,
        sensitivity_y: 1.0,
        smoothing: 0.3,
      },
      edge_remap: defaultEdgeRemap(),
    };
  }

  const EDGE_SLOTS = ["back_left", "back_right", "fn1", "fn2"];
  const EDGE_BUTTON_LIST = [
    "cross", "circle", "square", "triangle", "l1", "r1", "l3", "r3",
    "up", "down", "left", "right", "create", "options", "ps",
  ];
  let cachedKeyNames = ["Space", "Enter", "Escape", "Tab", "Shift", "Ctrl", "Alt", "R", "E", "F", "Q", "G", "C", "V", "1", "2", "3", "4"];
  if (typeof bridge.keyNames === "function") {
    bridge.keyNames().then((names) => {
      if (Array.isArray(names) && names.length > 0) {
        cachedKeyNames = names;
        refreshEdgeControls();
      }
    }).catch(() => {});
  }

  function populateEdgeKindSelect(sel, current) {
    const opts = [
      ["none", t("edge.act_none")],
      ["button", t("edge.act_button")],
      ["key", t("edge.act_key")],
      ["next_profile", t("edge.act_next_profile")],
      ["profile", t("edge.act_profile")],
    ];
    sel.replaceChildren(...opts.map(([val, label]) => {
      const o = make("option", label);
      o.value = val;
      return o;
    }));
    sel.value = current || "none";
  }

  function populateEdgeTargetSelect(slot, kind, desiredValue) {
    const sel = $(`edge-${slot}-target`);
    if (!sel) return;
    if (kind === "button") {
      sel.hidden = false;
      sel.replaceChildren(...EDGE_BUTTON_LIST.map((btn) => {
        const o = make("option", buttonTitle(btn));
        o.value = btn;
        return o;
      }));
      sel.value = EDGE_BUTTON_LIST.includes(desiredValue) ? desiredValue : "cross";
    } else if (kind === "key") {
      sel.hidden = false;
      sel.replaceChildren(...cachedKeyNames.map((k) => {
        const o = make("option", k);
        o.value = k;
        return o;
      }));
      sel.value = cachedKeyNames.includes(desiredValue) ? desiredValue : cachedKeyNames[0];
    } else if (kind === "profile") {
      sel.hidden = false;
      const profiles = (state && state.config && state.config.profiles) || [];
      if (profiles.length === 0) {
        const o = make("option", t("edge.no_profiles"));
        o.value = "";
        sel.replaceChildren(o);
      } else {
        sel.replaceChildren(...profiles.map((p) => {
          const o = make("option", p.name);
          o.value = p.name;
          return o;
        }));
        if (desiredValue && profiles.some((p) => p.name === desiredValue)) {
          sel.value = desiredValue;
        }
      }
    } else {
      sel.hidden = true;
      sel.replaceChildren();
    }
  }

  function writeEdgeRemap(remap) {
    const r = remap || defaultEdgeRemap();
    for (const slot of EDGE_SLOTS) {
      const action = r[slot] || { kind: "none" };
      const kindSel = $(`edge-${slot}-kind`);
      if (!kindSel) continue;
      populateEdgeKindSelect(kindSel, action.kind || "none");
      const val = action.kind === "button" ? action.name
        : action.kind === "key" ? action.key
        : action.kind === "profile" ? action.name
        : "";
      populateEdgeTargetSelect(slot, action.kind || "none", val);
    }
  }

  function readEdgeRemap() {
    const out = defaultEdgeRemap();
    for (const slot of EDGE_SLOTS) {
      const kindSel = $(`edge-${slot}-kind`);
      const targetSel = $(`edge-${slot}-target`);
      if (!kindSel) continue;
      const kind = kindSel.value;
      if (kind === "button") {
        out[slot] = { kind: "button", name: targetSel.value || "cross" };
      } else if (kind === "key") {
        out[slot] = { kind: "key", key: targetSel.value || "Space" };
      } else if (kind === "next_profile") {
        out[slot] = { kind: "next_profile" };
      } else if (kind === "profile" && targetSel.value) {
        out[slot] = { kind: "profile", name: targetSel.value };
      } else {
        out[slot] = { kind: "none" };
      }
    }
    return out;
  }

  function refreshEdgeControls() {
    for (const slot of EDGE_SLOTS) {
      const kindSel = $(`edge-${slot}-kind`);
      const targetSel = $(`edge-${slot}-target`);
      if (!kindSel) continue;
      const curKind = kindSel.value || "none";
      const curTarget = targetSel ? targetSel.value : "";
      populateEdgeKindSelect(kindSel, curKind);
      populateEdgeTargetSelect(slot, curKind, curTarget);
    }
  }

  function evalCurve(t, curve) {
    const x = Math.max(0, Math.min(1, t));
    if (!curve || curve.kind === "linear") return x;
    if (curve.kind === "precision") return Math.max(0, Math.min(1, 0.45 * x + 0.55 * x * x * x));
    if (curve.kind === "aggressive") return Math.max(0, Math.min(1, Math.pow(x, 0.65)));
    if (curve.kind === "custom" && Array.isArray(curve.points) && curve.points.length === 3) {
      const knots = [[0, 0], curve.points[0], curve.points[1], curve.points[2], [1, 1]];
      for (let i = 0; i < knots.length - 1; i += 1) {
        const [x0, y0] = knots[i];
        const [x1, y1] = knots[i + 1];
        if (x <= x1 || Math.abs(x1 - 1) < 1e-5) {
          const u = Math.max(0, Math.min(1, (x - x0) / Math.max(1e-5, x1 - x0)));
          return Math.max(0, Math.min(1, y0 + (y1 - y0) * u));
        }
      }
    }
    return x;
  }

  function applyStickMag(mag, stick) {
    const inner = stick.inner_deadzone;
    const outer = Math.max(inner + 0.05, stick.outer_deadzone);
    const anti = stick.anti_deadzone;
    if (mag <= inner) return 0;
    const norm = Math.max(0, Math.min(1, (mag - inner) / (outer - inner)));
    const curved = evalCurve(norm, stick.curve);
    return curved > 0 ? Math.min(1, anti + curved * (1 - anti)) : 0;
  }

  function readStick(prefix) {
    const inner = Number($(`tune-${prefix}-inner`).value) / 100;
    const outer = Number($(`tune-${prefix}-outer`).value) / 100;
    const anti = Number($(`tune-${prefix}-anti`).value) / 100;
    const shape = $(`tune-${prefix}-shape`).value;
    const kind = $(`tune-${prefix}-curve`).value;
    const curve = kind === "custom"
      ? {
          kind: "custom",
          points: [
            [0.25, Number($(`tune-${prefix}-p1`).value) / 100],
            [0.55, Number($(`tune-${prefix}-p2`).value) / 100],
            [0.80, Number($(`tune-${prefix}-p3`).value) / 100],
          ],
        }
      : { kind };
    return { inner_deadzone: inner, outer_deadzone: outer, anti_deadzone: anti, shape, curve };
  }

  function writeStick(prefix, stick) {
    const s = stick || defaultStick();
    $(`tune-${prefix}-inner`).value = String(Math.round(s.inner_deadzone * 100));
    $(`tune-${prefix}-outer`).value = String(Math.round(s.outer_deadzone * 100));
    $(`tune-${prefix}-anti`).value = String(Math.round(s.anti_deadzone * 100));
    $(`tune-${prefix}-shape`).value = s.shape || "radial";
    const kind = (s.curve && s.curve.kind) || "linear";
    $(`tune-${prefix}-curve`).value = kind;
    const pts = (s.curve && s.curve.points) || [[0.25, 0.18], [0.55, 0.50], [0.80, 0.85]];
    $(`tune-${prefix}-p1`).value = String(Math.round(pts[0][1] * 100));
    $(`tune-${prefix}-p2`).value = String(Math.round(pts[1][1] * 100));
    $(`tune-${prefix}-p3`).value = String(Math.round(pts[2][1] * 100));
  }

  const liveMags = { l: 0, r: 0 };

  function drawCurve(prefix, svgId, readoutId) {
    const svg = $(svgId);
    if (!svg) return;
    const stick = readStick(prefix);
    setText($(`tune-${prefix}-inner-out`), `${Math.round(stick.inner_deadzone * 100)}%`);
    setText($(`tune-${prefix}-outer-out`), `${Math.round(stick.outer_deadzone * 100)}%`);
    setText($(`tune-${prefix}-anti-out`), `${Math.round(stick.anti_deadzone * 100)}%`);
    $(`tune-${prefix}-custom`).hidden = stick.curve.kind !== "custom";

    const padX = 14;
    const padY = 12;
    const w = 220 - padX * 2;
    const h = 140 - padY * 2;
    const sx = (v) => padX + v * w;
    const sy = (v) => padY + (1 - v) * h;

    svg.replaceChildren();
    // Grid lines
    for (let i = 0; i <= 4; i += 1) {
      const f = i / 4;
      svgEl("line", { x1: sx(f), y1: sy(0), x2: sx(f), y2: sy(1), class: "curve-grid" }, svg);
      svgEl("line", { x1: sx(0), y1: sy(f), x2: sx(1), y2: sy(f), class: "curve-grid" }, svg);
    }
    // Inner & Outer deadzone shaded bands
    if (stick.inner_deadzone > 0) {
      svgEl("rect", {
        x: sx(0), y: sy(1), width: stick.inner_deadzone * w, height: h, class: "curve-dz",
      }, svg);
    }
    if (stick.outer_deadzone < 1) {
      svgEl("rect", {
        x: sx(stick.outer_deadzone), y: sy(1), width: (1 - stick.outer_deadzone) * w, height: h, class: "curve-dz",
      }, svg);
    }
    // Linear reference diagonal
    svgEl("line", { x1: sx(0), y1: sy(0), x2: sx(1), y2: sy(1), class: "curve-ref" }, svg);

    // Response curve path
    const pts = [];
    const steps = 40;
    for (let i = 0; i <= steps; i += 1) {
      const x = i / steps;
      const y = applyStickMag(x, stick);
      pts.push(`${i === 0 ? "M" : "L"} ${sx(x).toFixed(1)} ${sy(y).toFixed(1)}`);
    }
    svgEl("path", { d: pts.join(" "), class: "curve-line" }, svg);

    if (stick.curve.kind === "custom" && stick.curve.points) {
      const span = Math.max(0.05, stick.outer_deadzone - stick.inner_deadzone);
      for (const [px, py] of stick.curve.points) {
        const gx = stick.inner_deadzone + px * span;
        const gy = Math.min(1, stick.anti_deadzone + py * (1 - stick.anti_deadzone));
        svgEl("circle", { cx: sx(gx).toFixed(1), cy: sy(gy).toFixed(1), r: 3.5, class: "curve-pt" }, svg);
      }
    }

    const mag = liveMags[prefix] || 0;
    const out = applyStickMag(mag, stick);
    svgEl("circle", {
      cx: sx(mag).toFixed(1),
      cy: sy(out).toFixed(1),
      r: 4.5,
      class: "curve-live",
    }, svg);
    setText($(readoutId), `IN ${Math.round(mag * 100)}% → OUT ${Math.round(out * 100)}%`);
  }

  function refreshTuningGraphs() {
    drawCurve("l", "curve-svg-left", "curve-readout-left");
    drawCurve("r", "curve-svg-right", "curve-readout-right");
    setText($("tune-gyro-sx-out"), Number($("tune-gyro-sx").value).toFixed(1));
    setText($("tune-gyro-sy-out"), Number($("tune-gyro-sy").value).toFixed(1));
    setText($("tune-gyro-smooth-out"), Number($("tune-gyro-smooth").value).toFixed(2));
  }

  function readTuningForm() {
    return {
      left_stick: readStick("l"),
      right_stick: readStick("r"),
      gyro: {
        mode: $("tune-gyro-mode").value,
        activation: $("tune-gyro-activation").value,
        sensitivity_x: Number($("tune-gyro-sx").value),
        sensitivity_y: Number($("tune-gyro-sy").value),
        smoothing: Number($("tune-gyro-smooth").value),
      },
      edge_remap: readEdgeRemap(),
    };
  }

  if ($("tuning-form")) {
    const tuningForm = form($("tuning-form"), () => {
      const tuning = effective().tuning || defaultTuning();
      writeStick("l", tuning.left_stick);
      writeStick("r", tuning.right_stick);
      const g = tuning.gyro || defaultTuning().gyro;
      $("tune-gyro-mode").value = g.mode || "off";
      $("tune-gyro-activation").value = g.activation || "hold_l2";
      $("tune-gyro-sx").value = String(g.sensitivity_x ?? 1.0);
      $("tune-gyro-sy").value = String(g.sensitivity_y ?? 1.0);
      $("tune-gyro-smooth").value = String(g.smoothing ?? 0.3);
      writeEdgeRemap(tuning.edge_remap);
      refreshTuningGraphs();
    });
    for (const slot of EDGE_SLOTS) {
      const kindSel = $(`edge-${slot}-kind`);
      if (kindSel) {
        kindSel.addEventListener("change", () => {
          populateEdgeTargetSelect(slot, kindSel.value, "");
        });
      }
    }
    writeEdgeRemap(defaultEdgeRemap());
    $("tuning-form").addEventListener("input", refreshTuningGraphs);
    $("tuning-form").addEventListener("change", refreshTuningGraphs);
    $("tuning-apply").addEventListener("click", () => {
      submit(
        tuningForm,
        { type: "apply", settings: { tuning: readTuningForm() } },
        t("tuning.applied"),
      );
    });
    $("tuning-reset").addEventListener("click", () => {
      tuningForm.dirty = false;
      act({ type: "clear_settings", fields: ["tuning"] }, t("tuning.cleared"));
    });
    refreshTuningGraphs();

    inputHooks.push((input) => {
      if (section !== "tuning") return;
      const lx = (input.lx - 127.5) / 127.5;
      const ly = (input.ly - 127.5) / 127.5;
      const rx = (input.rx - 127.5) / 127.5;
      const ry = (input.ry - 127.5) / 127.5;
      liveMags.l = Math.min(1, Math.hypot(lx, ly));
      liveMags.r = Math.min(1, Math.hypot(rx, ry));
      drawCurve("l", "curve-svg-left", "curve-readout-left");
      drawCurve("r", "curve-svg-right", "curve-readout-right");
    });
  }

  // ---------- Tier 1 Smart Reload & Tier 3 Native Passthrough ----------
  if ($("smart-reload-form")) {
    const smartForm = form($("smart-reload-form"), () => {
      const sr = effective().smart_reload || { enabled: false, button: "square", duration_ms: 1500 };
      $("smart-reload-enabled").checked = Boolean(sr.enabled);
      $("smart-reload-button").value = sr.button || "square";
      $("smart-reload-duration").value = String(sr.duration_ms || 1500);
    });
    $("smart-reload-apply").addEventListener("click", () => {
      const duration_ms = Number($("smart-reload-duration").value);
      if (!Number.isInteger(duration_ms) || duration_ms < 100 || duration_ms > 10000) {
        showError(t("triggers.smart_err"));
        return;
      }
      const smart_reload = {
        enabled: $("smart-reload-enabled").checked,
        button: $("smart-reload-button").value,
        duration_ms,
      };
      submit(smartForm, { type: "apply", settings: { smart_reload } }, t("triggers.smart_saved"));
    });
  }

  if ($("native-passthrough")) {
    $("native-passthrough").addEventListener("change", (event) => {
      const on = event.target.checked;
      act(
        { type: "apply", settings: { native_passthrough: on } },
        on ? t("triggers.passthrough_on") : t("triggers.passthrough_off"),
        event.target,
      );
    });
  }

  // ---------- Milestone 3: Starter Presets & Running Apps Picker ----------
  if ($("profiles-starters")) {
    $("profiles-starters").addEventListener("click", () => {
      act({ type: "load_starter_profiles" }, t("profiles.starters_loaded"));
    });
  }

  async function loadRunningApps() {
    const select = $("profile-running");
    if (!select || typeof bridge.runningApps !== "function") return;
    try {
      const apps = await bridge.runningApps();
      select.replaceChildren(
        make("option", t("profiles.running_placeholder")),
        ...apps.map((exe) => {
          const opt = make("option", exe);
          opt.value = exe;
          return opt;
        }),
      );
    } catch {
      select.replaceChildren(make("option", t("profiles.running_placeholder")));
    }
  }

  if ($("profile-running-refresh")) {
    $("profile-running-refresh").addEventListener("click", loadRunningApps);
  }
  if ($("profile-running-add")) {
    $("profile-running-add").addEventListener("click", () => {
      const chosen = $("profile-running").value;
      if (!chosen || $("profile-running").selectedIndex <= 0) return;
      const area = $("profile-apps");
      const current = area.value.split("\n").map((s) => s.trim()).filter(Boolean);
      if (!current.some((a) => a.toLowerCase() === chosen.toLowerCase())) {
        current.push(chosen);
        area.value = current.join("\n");
        area.dispatchEvent(new Event("input", { bubbles: true }));
      }
    });
  }

  sectionHooks.push((name) => {
    if (name === "profiles") loadRunningApps();
  });

  // ---------- Tier 2: Local UDP Telemetry API ----------
  if ($("udp-form")) {
    const udpForm = form($("udp-form"), () => {
      $("udp-enabled").checked = Boolean(state.config.udp_enabled);
      $("udp-port").value = String(state.config.udp_port || 6969);
    });
    $("udp-enabled").addEventListener("change", (event) => {
      const port = Number($("udp-port").value) || 6969;
      act(
        configure({ udp_enabled: event.target.checked, udp_port: port }),
        t("settings.udp_saved"),
        event.target,
      );
    });
    $("udp-save").addEventListener("click", () => {
      const port = Number($("udp-port").value);
      if (!Number.isInteger(port) || port < 1024 || port > 65535) {
        showError(t("settings.udp_port_err"));
        return;
      }
      submit(
        udpForm,
        configure({ udp_enabled: $("udp-enabled").checked, udp_port: port }),
        t("settings.udp_saved"),
      );
    });
  }

  // ---------- Cemuhook / DSU Server (Emulators, driverless) ----------
  if ($("dsu-form")) {
    const dsuForm = form($("dsu-form"), () => {
      $("dsu-enabled").checked = Boolean(state.config.dsu_enabled);
      $("dsu-port").value = String(state.config.dsu_port || 26760);
    });
    $("dsu-enabled").addEventListener("change", (event) => {
      const port = Number($("dsu-port").value) || 26760;
      act(
        configure({ dsu_enabled: event.target.checked, dsu_port: port }),
        t("settings.dsu_saved"),
        event.target,
      );
    });
    $("dsu-save").addEventListener("click", () => {
      const port = Number($("dsu-port").value);
      if (!Number.isInteger(port) || port < 1024 || port > 65535) {
        showError(t("settings.udp_port_err"));
        return;
      }
      submit(
        dsuForm,
        configure({ dsu_enabled: $("dsu-enabled").checked, dsu_port: port }),
        t("settings.dsu_saved"),
      );
    });
  }

  // ---------- Milestone 6: Driverless USB Audio Haptics (WASAPI Loopback) ----------
  function refreshHapticsReadouts() {
    if ($("haptics-intensity") && $("haptics-intensity-out")) {
      setText($("haptics-intensity-out"), `${$("haptics-intensity").value}%`);
    }
    if ($("haptics-cutoff") && $("haptics-cutoff-out")) {
      setText($("haptics-cutoff-out"), `${$("haptics-cutoff").value} Hz`);
    }
  }

  if ($("haptics-form")) {
    const hapticsForm = form($("haptics-form"), () => {
      const cfg = effective().audio_haptics || { enabled: false, intensity: 100, cutoff_hz: 160 };
      $("haptics-enabled").checked = Boolean(cfg.enabled);
      $("haptics-intensity").value = String(cfg.intensity ?? 100);
      $("haptics-cutoff").value = String(cfg.cutoff_hz ?? 160);
      refreshHapticsReadouts();
    });
    $("haptics-form").addEventListener("input", refreshHapticsReadouts);
    $("haptics-apply").addEventListener("click", () => {
      const audio_haptics = {
        enabled: $("haptics-enabled").checked,
        intensity: Number($("haptics-intensity").value),
        cutoff_hz: Number($("haptics-cutoff").value),
      };
      submit(
        hapticsForm,
        { type: "apply", settings: { audio_haptics } },
        t("haptics.applied"),
      );
    });
    $("haptics-reset").addEventListener("click", () => {
      hapticsForm.dirty = false;
      act({ type: "clear_settings", fields: ["audio_haptics"] }, t("haptics.cleared"));
    });
    refreshHapticsReadouts();
  }

  // ---------- Windows Start Menu / Search Shortcut ----------
  async function syncStartMenuToggle() {
    const box = $("start-menu-shortcut");
    if (!box || typeof bridge.startMenuStatus !== "function") return;
    try {
      box.checked = Boolean(await bridge.startMenuStatus());
    } catch {}
  }

  if ($("start-menu-shortcut")) {
    syncStartMenuToggle();
    $("start-menu-shortcut").addEventListener("change", async (event) => {
      const box = event.target;
      const desired = box.checked;
      box.disabled = true;
      try {
        const result = await bridge.setStartMenuShortcut(desired);
        box.checked = Boolean(result);
        $("error").hidden = true;
        setText($("status"), result ? t("settings.start_menu_added") : t("settings.start_menu_removed"));
      } catch (err) {
        box.checked = !desired;
        showError(String(err.message || err));
      } finally {
        box.disabled = false;
      }
    });
  }

  // ---------- Reset All Settings & Presets ----------
  if ($("reset-all") && $("reset-all-confirm")) {
    $("reset-all").addEventListener("click", () => {
      $("reset-all-confirm").hidden = false;
      $("reset-all-no").focus();
    });
    $("reset-all-no").addEventListener("click", () => {
      $("reset-all-confirm").hidden = true;
      $("reset-all").focus();
    });
    $("reset-all-yes").addEventListener("click", () => {
      $("reset-all-confirm").hidden = true;
      try {
        localStorage.removeItem("padlite.skin");
      } catch {}
      document.documentElement.dataset.padSkin = "wire";
      for (const btn of document.querySelectorAll("[data-pad-skin-btn]")) {
        btn.setAttribute("aria-pressed", String(btn.dataset.padSkinBtn === "wire"));
      }
      forms.forEach((f) => { f.dirty = false; });
      if (typeof bridge.setCloseToTray === "function") {
        bridge.setCloseToTray(true).catch(() => {});
      }
      act({ type: "reset_all" }, t("settings.reset_all_done"));
    });
  }

  sectionHooks.push((name) => {
    if (name === "settings") syncStartMenuToggle();
    updateUnverifiedBanner();
  });

  // ---------- Milestone 7: Unverified Hardware Notice & Capability Adaptation ----------
  let unverifiedDismissed = false;
  if ($("unverified-dismiss")) {
    $("unverified-dismiss").addEventListener("click", () => {
      unverifiedDismissed = true;
      $("unverified-banner").hidden = true;
    });
  }

  function updateUnverifiedBanner() {
    const banner = $("unverified-banner");
    if (!banner || !state) return;
    const unverifiedPads = (state.pads || []).filter((p) => p.verified === false);
    const onTargetSection = section === "overview" || section === "doctor";
    banner.hidden = unverifiedDismissed || !onTargetSection || unverifiedPads.length === 0;
  }

  function updateCapabilitiesUi() {
    if (!state) return;
    const pads = state.pads || [];
    const primary = pads[0];
    const caps = (primary && primary.capabilities) || {
      adaptive_triggers: true,
      audio_haptics: true,
      lightbar: true,
      player_leds: true,
      touchpad: true,
      gyro: true,
      rumble: true,
      extra_buttons: false,
    };

    const noTriggers = Boolean(primary && !caps.adaptive_triggers);
    if ($("triggers-unsupported-note")) $("triggers-unsupported-note").hidden = !noTriggers;
    if ($("trigger-forms")) $("trigger-forms").hidden = noTriggers;
    if ($("triggers-off")) $("triggers-off").disabled = noTriggers;
    if ($("smart-reload-form")) $("smart-reload-form").hidden = noTriggers;

    const noHaptics = Boolean(primary && !caps.audio_haptics);
    if ($("haptics-form")) $("haptics-form").hidden = noHaptics;

    const noLight = Boolean(primary && !caps.lightbar);
    const noLeds = Boolean(primary && !caps.player_leds);
    if ($("light-unsupported-note")) $("light-unsupported-note").hidden = !(noLight && noLeds);
    if ($("light-form")) $("light-form").hidden = noLight;
    if ($("leds-form")) $("leds-form").hidden = noLeds;

    // DualSense Edge Paddles & Fn card: показывается при Edge или если уже заданы назначения
    if ($("edge-remap-card")) {
      const hasEdgePad = pads.some((p) => p.capabilities && p.capabilities.extra_buttons);
      const effRemap = effective().tuning && effective().tuning.edge_remap;
      const hasBindings = effRemap && EDGE_SLOTS.some((s) => effRemap[s] && effRemap[s].kind !== "none");
      $("edge-remap-card").hidden = !hasEdgePad && !hasBindings;
    }

    // Статус-бейдж Audio Haptics (USB 4-ch и Bluetooth 0x32/0x33)
    const pill = $("haptics-status-pill");
    const hint = $("haptics-hint");
    if (pill) {
      const hs = state.haptics_status || "off";
      const map = {
        off: { key: "haptics.status_off", cls: "tag" },
        active: { key: "haptics.status_active", cls: "tag good" },
        active_bt: { key: "haptics.status_active_bt", cls: "tag good" },
        usb_required: { key: "haptics.status_usb_required", cls: "tag warn" },
        full_bt_required: { key: "haptics.status_full_bt", cls: "tag warn" },
        feedback_loop_guard: { key: "haptics.status_loop_guard", cls: "tag warn" },
        no_endpoint: { key: "haptics.status_no_endpoint", cls: "tag warn" },
        unsupported: { key: "haptics.status_unsupported", cls: "tag" },
        passthrough: { key: "haptics.status_passthrough", cls: "tag" },
      };
      const entry = map[hs] || map.off;
      pill.className = entry.cls;
      setText(pill, t(entry.key));
      if (hint) {
        if (hs === "feedback_loop_guard") setText(hint, t("haptics.hint_loop_guard"));
        else if (hs === "full_bt_required") setText(hint, t("haptics.hint_full_bt"));
        else if (hs === "active_bt") setText(hint, t("haptics.hint_active_bt"));
        else if (hs === "usb_required") setText(hint, t("haptics.hint_usb_required"));
        else setText(hint, t("haptics.hint"));
      }
    }
  }

  renderHooks.push(() => {
    if (!state) return;
    const eff = effective();
    if ($("native-passthrough") && !$("native-passthrough").dataset.busy) {
      $("native-passthrough").checked = Boolean(eff.native_passthrough);
    }
    if ($("passthrough-status")) {
      setText(
        $("passthrough-status"),
        eff.native_passthrough ? t("triggers.passthrough_active_note") : t("triggers.passthrough_idle_note"),
      );
    }
    updateUnverifiedBanner();
    updateCapabilitiesUi();
  });

  i18n.onChange(() => {
    if ($("profile-running") && $("profile-running").options.length > 0) {
      setText($("profile-running").options[0], t("profiles.running_placeholder"));
    }
    refreshEdgeControls();
    updateCapabilitiesUi();
  });
})();
