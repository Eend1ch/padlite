// Адаптивная 3D-чертёжная и аппаратная SVG-модель DualSense.
// Поддерживает стили корпуса (wire / dark / white), подсветку нажатий, стики,
// касания тачпада, lightbar, индикаторы игрока, индикатор микрофона и DualSense Edge.
"use strict";

window.PadView = (function () {
  const SVG = "http://www.w3.org/2000/svg";
  const WIDTH = 1000;
  const HEIGHT = 610;
  /** Лампочки под тачпадом для 0..=5 игроков. */
  const PLAYERS = [0x00, 0x04, 0x0a, 0x15, 0x1b, 0x1f];
  /** Ход подвижной шапки стика в координатах viewBox. */
  const TRAVEL = 17;

  const STICKS = { l: [378, 326], r: [622, 326] };
  const TOUCH = { x: 368, y: 112, width: 264, height: 146 };

  /** Кнопки действий (идеальный ромб вокруг x=734, y=230). */
  const FACE = {
    triangle: [734, 180, 23],
    square: [684, 230, 23],
    circle: [784, 230, 23],
    cross: [734, 280, 23],
  };

  /** Интерактивные зоны на «Обзоре»: [x, y, width, height, rx]. */
  const ZONES = {
    touchpad: [[360, 106, 280, 156, 20]],
    players: [[454, 258, 92, 18, 8]],
    l2: [[214, 94, 118, 52, 14]],
    r2: [[668, 94, 118, 52, 14]],
    stick_l: [[322, 270, 112, 112, 56]],
    stick_r: [[566, 270, 112, 112, 56]],
    face: [[650, 148, 168, 164, 26]],
    dpad: [[182, 152, 168, 156, 26]],
    ps: [[474, 300, 52, 52, 26]],
    mic: [[474, 352, 52, 36, 12]],
  };

  /** Основной 3D-силуэт корпуса DualSense (центр симметрии X = 500). */
  const SHELL_PATH = [
    "M 500 108",
    "Q 426 108 366 116",
    "C 332 120 278 124 226 142",
    "C 202 152 188 176 174 222",
    "C 150 300 132 394 138 468",
    "C 142 516 164 548 196 556",
    "C 224 562 246 538 266 492",
    "C 288 442 310 398 340 388",
    "C 356 382 372 382 396 382",
    "L 604 382",
    "C 628 382 644 382 660 388",
    "C 690 398 712 442 734 492",
    "C 754 538 776 562 804 556",
    "C 836 548 858 516 862 468",
    "C 868 394 850 300 826 222",
    "C 812 176 798 152 774 142",
    "C 722 124 668 120 634 116",
    "Q 574 108 500 108",
    "Z",
  ].join(" ");

  /** Центральная V-вставка (формирует двухцветный корпус и внутренний стык). */
  const TRIM_PATH = [
    "M 366 116",
    "Q 500 108 634 116",
    "L 618 242",
    "C 616 256 630 270 652 294",
    "C 678 322 696 368 718 432",
    "C 734 480 752 522 778 552",
    "C 760 544 744 520 734 492",
    "C 712 442 690 398 660 388",
    "C 644 382 628 382 604 382",
    "L 396 382",
    "C 372 382 356 382 340 388",
    "C 310 398 288 442 266 492",
    "C 256 520 240 544 222 552",
    "C 248 522 266 480 282 432",
    "C 304 368 322 322 348 294",
    "C 370 270 384 256 382 242",
    "Z",
  ].join(" ");

  /** Внутренние 3D-рёбра рукояток (передают закругление и объём торцов). */
  const GRIP_RIBS = [
    "M 206 554 C 228 536 244 494 264 442 C 282 396 306 346 334 306",
    "M 794 554 C 772 536 756 494 736 442 C 718 396 694 346 666 306",
    "M 152 512 C 166 534 184 544 206 544",
    "M 848 512 C 834 534 816 544 794 544",
  ];

  /** 3D-накладки плеч L1 / L2 и R1 / R2 прямо на верхних гранях корпуса. */
  const SHOULDER_SHAPES = {
    l1: {
      d: "M 232 126 C 244 106 280 98 322 103 C 327 104 330 108 329 114 L 328 119 C 288 115 256 121 228 134 Z",
      bar: [232, 98, 98, 22],
      label: [279, 114, "L1"],
    },
    l2: {
      d: "M 222 142 C 228 128 256 118 294 115 L 328 118 L 326 126 C 288 125 252 132 222 146 Z",
      bar: [222, 115, 106, 31],
      dot: [240, 130],
      label: [276, 132, "L2"],
    },
    r1: {
      d: "M 768 126 C 756 106 720 98 678 103 C 673 104 670 108 671 114 L 672 119 C 712 115 744 121 772 134 Z",
      bar: [670, 98, 98, 22],
      label: [721, 114, "R1"],
    },
    r2: {
      d: "M 778 142 C 772 128 744 118 706 115 L 672 118 L 674 126 C 712 125 748 132 778 146 Z",
      bar: [672, 115, 106, 31],
      dot: [760, 130],
      label: [724, 132, "R2"],
    },
  };

  /** Тачпад с плавной выпуклой верхней кромкой и скруглённым низом. */
  const TOUCHPAD_PATH = [
    "M 378 116",
    "Q 500 107 622 116",
    "C 629 117 632 122 630 129",
    "L 612 236",
    "C 608 250 596 258 578 258",
    "L 422 258",
    "C 404 258 392 250 388 236",
    "L 370 129",
    "C 368 122 371 117 378 116",
    "Z",
  ].join(" ");

  /** Световоды lightbar по бокам тачпада (плавный заход на нижнюю дугу). */
  const LIGHTBAR_PATHS = [
    "M 366 122 L 384 236 C 388 254 402 263 426 264",
    "M 634 122 L 616 236 C 612 254 598 263 574 264",
  ];

  /** Лепестки крестовины (центр 266, 230). */
  const DPAD_PATHS = {
    up: "M 248 176 C 248 170 253 166 259 166 L 273 166 C 279 166 284 170 284 176 L 284 202 C 284 207 281 211 276 214 L 266 221 L 256 214 C 251 211 248 207 248 202 Z",
    down: "M 248 284 C 248 290 253 294 259 294 L 273 294 C 279 294 284 290 284 284 L 284 258 C 284 253 281 249 276 246 L 266 239 L 256 246 C 251 249 248 253 248 258 Z",
    left: "M 212 212 C 206 212 202 217 202 223 L 202 237 C 202 243 206 248 212 248 L 238 248 C 243 248 247 245 250 240 L 257 230 L 250 220 C 247 215 243 212 238 212 Z",
    right: "M 320 212 C 326 212 330 217 330 223 L 330 237 C 330 243 326 248 320 248 L 294 248 C 289 248 285 245 282 240 L 275 230 L 282 220 C 285 215 289 212 294 212 Z",
  };

  /** Тонкие контурные стрелки внутри крестовины. */
  const DPAD_ARROWS = {
    up: "M 266 182 L 271 190 L 261 190 Z",
    down: "M 266 278 L 271 270 L 261 270 Z",
    left: "M 218 230 L 226 225 L 226 235 Z",
    right: "M 314 230 L 306 225 L 306 235 Z",
  };

  /** Силуэт DualShock 4 (более компактные округлые рукоятки и прямая верхняя кромка). */
  const DS4_SHELL_PATH = [
    "M 500 116",
    "L 372 116",
    "C 326 116 266 128 220 154",
    "C 192 170 176 204 166 256",
    "C 150 338 142 426 154 486",
    "C 162 526 188 548 218 546",
    "C 246 544 268 514 286 468",
    "C 304 422 322 390 356 384",
    "L 644 384",
    "C 678 390 696 422 714 468",
    "C 732 514 754 544 782 546",
    "C 812 548 838 526 846 486",
    "C 858 426 850 338 834 256",
    "C 824 204 808 170 780 154",
    "C 734 128 674 116 628 116",
    "Z",
  ].join(" ");

  const DS4_TOUCHPAD_PATH = [
    "M 378 118",
    "L 622 118",
    "C 628 118 632 122 632 128",
    "L 632 232",
    "C 632 242 624 248 614 248",
    "L 386 248",
    "C 376 248 368 242 368 232",
    "L 368 128",
    "C 368 122 372 118 378 118",
    "Z",
  ].join(" ");

  const DS4_LIGHTBAR_PATHS = [
    "M 382 122 L 618 122",
    "M 382 122 L 618 122",
  ];

  /** Универсальный эргономичный силуэт (Switch Pro / Classic Generic HID). */
  const UNIVERSAL_SHELL_PATH = [
    "M 500 112",
    "C 424 112 340 118 262 134",
    "C 214 144 186 172 172 224",
    "C 150 304 144 398 158 468",
    "C 168 516 196 544 228 542",
    "C 258 540 282 504 304 456",
    "C 324 412 346 394 388 392",
    "L 612 392",
    "C 654 394 676 412 696 456",
    "C 718 504 742 540 772 542",
    "C 804 544 832 516 842 468",
    "C 856 398 850 304 828 224",
    "C 814 172 786 144 738 134",
    "C 660 118 576 112 500 112",
    "Z",
  ].join(" ");

  /** Чертёжные выноски и подписи на «Обзоре» (локализуются через `setCalloutLabels`). */
  const CALLOUTS = [
    { key: "l1", line: "M 122 72 L 210 72 L 248 106", x: 112, y: 76, anchor: "end", lines: ["L1"] },
    { key: "l2", line: "M 122 128 L 218 128", x: 112, y: 132, anchor: "end", lines: ["L2"] },
    { key: "dpad", line: "M 122 230 L 194 230", x: 112, y: 234, anchor: "end", lines: ["D-PAD"] },
    { key: "create", line: "M 332 82 L 332 132", x: 332, y: 70, anchor: "middle", lines: ["CREATE"] },
    { key: "touchpad", line: "M 500 82 L 500 144", x: 500, y: 70, anchor: "middle", lines: ["TOUCHPAD"] },
    { key: "options", line: "M 668 82 L 668 132", x: 668, y: 70, anchor: "middle", lines: ["OPTIONS"] },
    { key: "r1", line: "M 878 72 L 790 72 L 752 106", x: 888, y: 76, anchor: "start", lines: ["R1"] },
    { key: "r2", line: "M 878 128 L 782 128", x: 888, y: 132, anchor: "start", lines: ["R2"] },
    { key: "action_buttons", line: "M 878 230 L 814 230", x: 888, y: 226, anchor: "start", lines: ["ACTION", "BUTTONS"] },
    { key: "left_stick", line: "M 378 368 L 378 486", x: 378, y: 506, anchor: "middle", lines: ["LEFT STICK"] },
    { key: "home_mic", line: "M 500 388 L 500 442", x: 500, y: 462, anchor: "middle", lines: ["HOME / MIC"] },
    { key: "right_stick", line: "M 622 368 L 622 486", x: 622, y: 506, anchor: "middle", lines: ["RIGHT STICK"] },
    { key: "edge_paddles", edgeOnly: true, line: "M 122 453 L 230 453", x: 112, y: 457, anchor: "end", lines: ["BACK PADDLES"] },
    { key: "edge_fn", edgeOnly: true, line: "M 878 393 L 642 393", x: 888, y: 397, anchor: "start", lines: ["FN BUTTONS"] },
  ];

  let serial = 0;

  function node(tag, attributes, parent) {
    const element = document.createElementNS(SVG, tag);
    for (const [name, value] of Object.entries(attributes || {})) {
      element.setAttribute(name, value);
    }
    if (parent) parent.append(element);
    return element;
  }

  const rect = (parent, [x, y, width, height, r = 12], attributes) =>
    node("rect", { x, y, width, height, rx: r, ...attributes }, parent);

  function addGradient(defs, id, coords, stops) {
    const grad = node("linearGradient", { id, ...coords }, defs);
    for (const [offset, cls] of stops) {
      node("stop", { offset, class: cls }, grad);
    }
  }

  function addRadial(defs, id, coords, stops) {
    const grad = node("radialGradient", { id, ...coords }, defs);
    for (const [offset, cls] of stops) {
      node("stop", { offset, class: cls }, grad);
    }
  }

  /** `options.parts` с обработчиками делает части модели кнопками на «Обзоре». */
  return function PadView(root, options = {}) {
    const id = `pad${++serial}`;
    const hasCallouts = Boolean(options.parts);
    // В «Обзоре» оставляем поля для чертёжных выносок; в остальных разделах — компактный кадр
    const viewBox = hasCallouts ? `0 24 ${WIDTH} ${HEIGHT - 44}` : "118 82 764 492";
    const svg = node("svg", {
      viewBox,
      class: hasCallouts ? "pad pad-overview" : "pad",
    });
    if (!options.parts) svg.setAttribute("aria-hidden", "true");

    const defs = node("defs", {}, svg);

    // Градиенты через CSS-переменные (мгновенная смена wire / dark / white без inline style)
    addGradient(defs, `${id}-shell`, { x1: "0%", y1: "0%", x2: "0%", y2: "100%" }, [
      ["0%", "stop-shell-top"],
      ["45%", "stop-shell-mid"],
      ["100%", "stop-shell-bot"],
    ]);
    addGradient(defs, `${id}-trim`, { x1: "0%", y1: "0%", x2: "0%", y2: "100%" }, [
      ["0%", "stop-trim-top"],
      ["100%", "stop-trim-bot"],
    ]);
    addGradient(defs, `${id}-touch`, { x1: "0%", y1: "0%", x2: "0%", y2: "100%" }, [
      ["0%", "stop-touch-top"],
      ["100%", "stop-touch-bot"],
    ]);
    addRadial(defs, `${id}-well`, { cx: "50%", cy: "54%", r: "54%" }, [
      ["0%", "stop-well-in"],
      ["75%", "stop-well-mid"],
      ["100%", "stop-well-out"],
    ]);
    addRadial(defs, `${id}-cap`, { cx: "45%", cy: "36%", r: "62%" }, [
      ["0%", "stop-cap-hi"],
      ["58%", "stop-cap-mid"],
      ["100%", "stop-cap-edge"],
    ]);

    // Перфорация (точечная матрица) тачпада для чертёжной эстетики
    const dotPattern = node("pattern", {
      id: `${id}-dots`, width: "9", height: "9", patternUnits: "userSpaceOnUse",
    }, defs);
    node("circle", { cx: "4.5", cy: "4.5", r: "1.1", class: "touch-dot" }, dotPattern);

    // Мягкая тень корпуса, мягкое свечение контуров и lightbar
    const drop = node("filter", { id: `${id}-shadow`, x: "-14%", y: "-10%", width: "128%", height: "130%" }, defs);
    node("feDropShadow", { dx: "0", dy: "18", stdDeviation: "16", class: "pad-drop-shadow" }, drop);

    const glow = node("filter", { id: `${id}-glow`, x: "-55%", y: "-30%", width: "210%", height: "160%" }, defs);
    node("feGaussianBlur", { stdDeviation: "7.5" }, glow);

    const lineGlow = node("filter", { id: `${id}-line-glow`, x: "-10%", y: "-10%", width: "120%", height: "120%" }, defs);
    node("feDropShadow", { dx: "0", dy: "0", stdDeviation: "3.5", class: "pad-line-glow" }, lineGlow);

    // Клип для тачпада
    const touchClip = node("clipPath", { id: `${id}-touch-clip` }, defs);
    const touchClipPath = node("path", { d: TOUCHPAD_PATH }, touchClip);

    const buttons = {};
    const fills = {};
    const shoulders = {};

    // ---------- 3D-плечи L1 / L2 / R1 / R2 ----------
    const shoulderLayer = node("g", { class: "shoulders" }, svg);
    for (const [name, shape] of Object.entries(SHOULDER_SHAPES)) {
      const group = node("g", { class: `shoulder shoulder-${name}` }, shoulderLayer);
      node("path", { d: shape.d, class: "body" }, group);
      if (name === "l2" || name === "r2") {
        fills[name] = node("path", { d: shape.d, class: "fill", opacity: "0" }, group);
        if (shape.dot) {
          node("circle", { cx: shape.dot[0], cy: shape.dot[1], r: 3.2, class: "armed-dot" }, group);
        }
      }
      // Компактная подпись видна в разделах без выносок (Проверка / Подсветка / Триггеры)
      if (!hasCallouts) {
        const t = node("text", { x: shape.label[0], y: shape.label[1] }, group);
        t.textContent = shape.label[2];
      }
      shoulders[name] = group;
      buttons[name] = group;
    }

    // ---------- 3D-корпус контроллера ----------
    const chassis = node("g", { class: "chassis", filter: `url(#${id}-shadow)` }, svg);
    const shellPathEl = node("path", { d: SHELL_PATH, fill: `url(#${id}-shell)`, class: "shell" }, chassis);
    const trimPathEl = node("path", { d: TRIM_PATH, fill: `url(#${id}-trim)`, class: "trim" }, chassis);
    // Тонкая неоновая/контурная обводка корпуса и 3D-рёбер рукояток
    const contours = node("g", { class: "contours", filter: `url(#${id}-line-glow)` }, chassis);
    const shellOutlineEl = node("path", { d: SHELL_PATH, class: "shell-outline" }, contours);
    const trimSeamEl = node("path", { d: TRIM_PATH, class: "trim-seam" }, contours);
    const gripRibEls = GRIP_RIBS.map((d) => node("path", { d, class: "grip-rib" }, contours));

    // ---------- Тачпад с точечной матрицей ----------
    const touchGroup = node("g", { class: "touchpad-group" }, svg);
    const touchSurfaceEl = node("path", { d: TOUCHPAD_PATH, fill: `url(#${id}-touch)`, class: "touchpad-surface" }, touchGroup);
    const touchDotsEl = node("path", { d: TOUCHPAD_PATH, fill: `url(#${id}-dots)`, class: "touchpad-dots" }, touchGroup);
    buttons.touchpad = node("path", { d: TOUCHPAD_PATH, class: "btn-press touchpad-press" }, touchGroup);

    // Световоды lightbar: базовая канавка + чертёжное/пользовательское свечение
    const lightSlot = node("g", { class: "lightbar-slot" }, svg);
    const lightSlotPaths = LIGHTBAR_PATHS.map((d) => node("path", { d }, lightSlot));
    const light = node("g", { class: "lightbar default-wire" }, svg);
    const lightGlowPaths = [];
    const lightCorePaths = [];
    for (const d of LIGHTBAR_PATHS) {
      lightGlowPaths.push(node("path", { d, class: "glow", filter: `url(#${id}-glow)` }, light));
      lightCorePaths.push(node("path", { d, class: "core" }, light));
    }

    // 5 индикаторов игрока под тачпадом
    const ledsGroup = node("g", { class: "player-leds-group" }, svg);
    const leds = [0, 1, 2, 3, 4].map((i) =>
      node("circle", { cx: 468 + i * 16, cy: 266, r: 2.8, class: "led" }, ledsGroup));

    // Решётка динамика (5 + 4 аккуратные точки точно по центру)
    const speaker = node("g", { class: "speaker" }, svg);
    for (let i = 0; i < 5; i++) {
      node("circle", { cx: 478 + i * 11, cy: 282, r: 2.1 }, speaker);
    }
    for (let i = 0; i < 4; i++) {
      node("circle", { cx: 483.5 + i * 11, cy: 292, r: 2.1 }, speaker);
    }

    // Кнопки Create (лево) и Options (право)
    const createGroup = node("g", { class: "pill-btn", transform: "rotate(-11 334 154)" }, svg);
    rect(createGroup, [327, 141, 14, 26, 7], { class: "pill-body" });
    buttons.create = createGroup;
    node("path", { d: "M 326 135 L 324 128 M 332 134 L 332 127 M 338 135 L 341 128", class: "micro-mark" }, svg);

    const optionsGroup = node("g", { class: "pill-btn", transform: "rotate(11 666 154)" }, svg);
    rect(optionsGroup, [659, 141, 14, 26, 7], { class: "pill-body" });
    buttons.options = optionsGroup;
    node("path", { d: "M 661 128 H 673 M 661 132 H 673 M 661 136 H 673", class: "micro-mark" }, svg);

    // Крестовина (D-pad)
    const dpadGroup = node("g", { class: "dpad" }, svg);
    node("circle", { cx: 266, cy: 230, r: 70, class: "cluster-bed" }, dpadGroup);
    for (const [dir, d] of Object.entries(DPAD_PATHS)) {
      const g = node("g", { class: "dpad-key" }, dpadGroup);
      node("path", { d, class: "dpad-body" }, g);
      node("path", { d: DPAD_ARROWS[dir], class: "dpad-arrow" }, g);
      buttons[dir] = g;
    }

    // Блок кнопок действий (△ ○ × □)
    const faceGroup = node("g", { class: "face" }, svg);
    node("circle", { cx: 734, cy: 230, r: 78, class: "cluster-bed" }, faceGroup);
    for (const [name, [cx, cy, r]] of Object.entries(FACE)) {
      const g = node("g", { class: `face-key face-${name}` }, faceGroup);
      node("circle", { cx, cy, r, class: "face-body" }, g);
      if (name === "triangle") {
        node("polygon", {
          points: `${cx},${cy - 9.5} ${cx + 9.5},${cy + 7.5} ${cx - 9.5},${cy + 7.5}`,
          class: "glyph",
        }, g);
      } else if (name === "circle") {
        node("circle", { cx, cy, r: 9.2, class: "glyph" }, g);
      } else if (name === "cross") {
        node("path", {
          d: `M ${cx - 8.2} ${cy - 8.2} L ${cx + 8.2} ${cy + 8.2} M ${cx + 8.2} ${cy - 8.2} L ${cx - 8.2} ${cy + 8.2}`,
          class: "glyph",
        }, g);
      } else if (name === "square") {
        node("rect", {
          x: cx - 8.4, y: cy - 8.4, width: 16.8, height: 16.8, rx: 1.5,
          class: "glyph",
        }, g);
      }
      buttons[name] = g;
    }

    // Центральная кнопка Home (нейтральная минималистичная иконка в круге без товарного знака)
    const psGroup = node("g", { class: "ps-btn" }, svg);
    node("circle", { cx: 500, cy: 324, r: 17, class: "ps-ring" }, psGroup);
    node("path", {
      d: "M 493.5 324.5 L 500 318.5 L 506.5 324.5 M 495.8 323 V 329.5 H 504.2 V 323",
      class: "ps-glyph",
    }, psGroup);
    buttons.ps = psGroup;

    // Кнопка микрофона (Mute) и мини-значок точно по центру
    const micWrapper = node("g", { class: "mic-wrapper" }, svg);
    const micGroup = node("g", { class: "mic-btn" }, micWrapper);
    rect(micGroup, [486, 353, 28, 8, 4], { class: "mic-body" });
    buttons.mic = micGroup;
    node("path", {
      d: "M 497.5 368 A 2.5 2.5 0 0 1 502.5 368 V 370.5 A 2.5 2.5 0 0 1 497.5 370.5 Z M 495.5 370 A 4.5 4.5 0 0 0 504.5 370 M 500 374.5 V 377",
      class: "micro-mark",
    }, micWrapper);

    // Аналоговые стики с 3D-колодцем и рифлёной накаткой
    const sticks = {};
    const stickUnits = {};
    for (const [side, [cx, cy]] of Object.entries(STICKS)) {
      const unit = node("g", { class: "stick-unit" }, svg);
      stickUnits[side] = unit;
      node("circle", { cx, cy, r: 52, fill: `url(#${id}-well)`, class: "stick-well" }, unit);
      node("circle", { cx, cy, r: 44, class: "stick-well-inner" }, unit);
      const cap = node("g", { class: "cap" }, unit);
      node("circle", { cx, cy, r: 35, fill: `url(#${id}-cap)`, class: "cap-ring" }, cap);
      // Рифлёный резиновый ободок стика (штрихи по окружности)
      node("circle", { cx, cy, r: 30, class: "cap-knurl" }, cap);
      node("circle", { cx, cy, r: 24, class: "cap-dome" }, cap);
      node("circle", { cx, cy, r: 24, class: "cap-highlight" }, cap);
      sticks[side] = cap;
      buttons[`${side}3`] = cap;
    }

    // Дополнительные кнопки DualSense Edge (показываются при model === "dualsense-edge")
    const edgeGroup = node("g", { class: "edge-controls", visibility: "hidden" }, svg);
    for (const [name, x, title] of [["fn1", 378, "Fn"], ["fn2", 622, "Fn"]]) {
      const g = node("g", { class: "edge-key" }, edgeGroup);
      rect(g, [x - 17, 386, 34, 14, 5], { class: "edge-body" });
      const t = node("text", { x, y: 396.5 }, g);
      t.textContent = title;
      buttons[name] = g;
    }
    for (const [name, x, title] of [["back_left", 252, "BL"], ["back_right", 748, "BR"]]) {
      const g = node("g", { class: "edge-key edge-back" }, edgeGroup);
      rect(g, [x - 19, 444, 38, 18, 7], { class: "edge-body" });
      const t = node("text", { x, y: 456.5 }, g);
      t.textContent = title;
      buttons[name] = g;
    }

    // Точки касаний на тачпаде
    const fingers = node("g", { "clip-path": `url(#${id}-touch-clip)` }, svg);
    const touches = [0, 1].map(() =>
      node("circle", { r: 12, class: "finger", visibility: "hidden" }, fingers));

    // Чертёжные выноски и подписи (видны на «Обзоре» во всех темах, локализуются)
    const calloutEls = [];
    function fillCalloutLines(label, item, textLines) {
      label.replaceChildren();
      textLines.forEach((line, idx) => {
        const tspan = node("tspan", { x: item.x, dy: idx === 0 ? "0" : "15" }, label);
        tspan.textContent = line;
      });
    }
    if (hasCallouts) {
      const calloutLayer = node("g", { class: "callouts", "aria-hidden": "true" }, svg);
      for (const item of CALLOUTS) {
        const group = node("g", {
          class: item.edgeOnly ? "callout-item callout-edge" : "callout-item",
          visibility: item.edgeOnly ? "hidden" : "visible",
        }, calloutLayer);
        node("path", { d: item.line, class: "callout-line" }, group);
        const label = node("text", {
          x: item.x,
          y: item.y,
          "text-anchor": item.anchor,
          class: "callout-text",
        }, group);
        fillCalloutLines(label, item, item.lines);
        calloutEls.push({ item, label, group });
      }
    }

    // Кликабельные интерактивные зоны для «Обзора»
    const zoneEls = {};
    if (options.parts) {
      for (const [part, boxes] of Object.entries(ZONES)) {
        const info = options.parts[part];
        if (!info) continue;
        const zone = node("g", {
          class: "zone", role: "button", tabindex: 0, "aria-label": `${info[0]}. ${info[1]}`,
        }, svg);
        zoneEls[part] = zone;
        boxes.forEach((box) => rect(zone, box));
        const enter = () => options.onHover(part);
        const leave = () => options.onHover(null);
        zone.addEventListener("pointerenter", enter);
        zone.addEventListener("pointerleave", leave);
        zone.addEventListener("focus", enter);
        zone.addEventListener("blur", leave);
        zone.addEventListener("click", () => options.onSelect(part));
        zone.addEventListener("keydown", (event) => {
          if (event.key !== "Enter" && event.key !== " ") return;
          event.preventDefault();
          options.onSelect(part);
        });
      }
    }
    root.replaceChildren(svg);

    function moveStick(side, x, y) {
      const dx = ((x - 127.5) / 127.5) * TRAVEL;
      const dy = ((y - 127.5) / 127.5) * TRAVEL;
      sticks[side].setAttribute("transform", `translate(${dx.toFixed(2)} ${dy.toFixed(2)})`);
      sticks[side].classList.toggle("moved", Math.hypot(dx, dy) > 2.2);
    }

    /** Подсвечивает то, что нажато; `null`: геймпад в покое. */
    function setInput(input) {
      const pressed = new Set(input ? input.buttons : []);
      // диагональ крестовины — две соседние стрелки
      for (const name of [...pressed]) {
        if (name.includes("_") && !name.startsWith("back")) {
          name.split("_").forEach((part) => pressed.add(part));
        }
      }
      for (const [name, element] of Object.entries(buttons)) {
        element.classList.toggle("on", pressed.has(name));
      }
      moveStick("l", input ? input.lx : 127.5, input ? input.ly : 127.5);
      moveStick("r", input ? input.rx : 127.5, input ? input.ry : 127.5);
      for (const name of ["l2", "r2"]) {
        const value = input ? input[name] : 0;
        fills[name].setAttribute("opacity", ((value / 255) * 0.85).toFixed(2));
      }
      touches.forEach((dot, i) => {
        const touch = input && input.touch[i];
        dot.setAttribute("visibility", touch ? "visible" : "hidden");
        if (!touch) return;
        dot.setAttribute("cx", (TOUCH.x + Math.min(touch[0] / 1920, 1) * TOUCH.width).toFixed(1));
        dot.setAttribute("cy", (TOUCH.y + Math.min(touch[1] / 1080, 1) * TOUCH.height).toFixed(1));
      });
    }

    let lightKey = "";
    /** Настройка подсветки; в режиме «Схема» без настройки остаётся мягкий чертёжный свет. */
    function setLight(setting) {
      const key = JSON.stringify(setting || null);
      if (key === lightKey) return;
      lightKey = key;
      if (!setting) {
        light.style.color = "";
        light.style.animationDuration = "";
        light.setAttribute("class", "lightbar default-wire");
        return;
      }
      const color = setting.color ? `rgb(${setting.color.join(",")})` : "#4cc9f0";
      light.style.color = color;
      light.style.animationDuration = `${(setting.period_ms || 4000) / 1000}s`;
      light.setAttribute("class", `lightbar active ${setting.effect}`);
    }

    function setPlayers(count) {
      const pattern = PLAYERS[count] || 0;
      leds.forEach((led, i) => led.classList.toggle("on", Boolean(pattern & (1 << i))));
    }

    /** Выделяет триггеры с включённым адаптивным эффектом. */
    function mark(active) {
      for (const [name, on] of Object.entries(active)) {
        shoulders[name].classList.toggle("armed", Boolean(on));
      }
    }

    /** Адаптирует 3-уровневую SVG-схему под модель: DualSense / Edge, DualShock 4, Universal (Switch Pro / HID). */
    function setModel(model) {
      const m = model || "dualsense";
      const isEdge = m === "dualsense-edge";
      const isDs4 = m === "dualshock4";
      const isUniversal = m === "switch-pro" || m === "generic-hid";
      const isDs = !isDs4 && !isUniversal;

      svg.dataset.modelTier = isDs4 ? "dualshock4" : isUniversal ? "universal" : "dualsense";

      // Силуэт корпуса и двухцветная вставка
      const shellD = isDs4 ? DS4_SHELL_PATH : isUniversal ? UNIVERSAL_SHELL_PATH : SHELL_PATH;
      shellPathEl.setAttribute("d", shellD);
      shellOutlineEl.setAttribute("d", shellD);
      trimPathEl.setAttribute("visibility", isDs ? "visible" : "hidden");
      trimSeamEl.setAttribute("visibility", isDs ? "visible" : "hidden");
      gripRibEls.forEach((el) => el.setAttribute("visibility", isDs ? "visible" : "hidden"));

      // Тачпад и lightbar
      const touchD = isDs4 ? DS4_TOUCHPAD_PATH : TOUCHPAD_PATH;
      touchClipPath.setAttribute("d", touchD);
      touchSurfaceEl.setAttribute("d", touchD);
      touchDotsEl.setAttribute("d", touchD);
      buttons.touchpad.setAttribute("d", touchD);
      touchGroup.setAttribute("visibility", isUniversal ? "hidden" : "visible");

      const lbPaths = isDs4 ? DS4_LIGHTBAR_PATHS : LIGHTBAR_PATHS;
      lightSlotPaths.forEach((el, i) => el.setAttribute("d", lbPaths[i]));
      lightGlowPaths.forEach((el, i) => el.setAttribute("d", lbPaths[i]));
      lightCorePaths.forEach((el, i) => el.setAttribute("d", lbPaths[i]));
      lightSlot.setAttribute("visibility", isUniversal ? "hidden" : "visible");
      light.setAttribute("visibility", isUniversal ? "hidden" : "visible");

      // Индикаторы игрока, динамик и микрофон DualSense
      ledsGroup.setAttribute("visibility", isDs ? "visible" : "hidden");
      speaker.setAttribute("visibility", isUniversal ? "hidden" : "visible");
      micWrapper.setAttribute("visibility", isDs ? "visible" : "hidden");

      // Асимметричная раскладка для Switch Pro / Universal Gamepad (левый стик сверху, крестовина снизу)
      if (isUniversal) {
        stickUnits.l.setAttribute("transform", "translate(-112 -96)");
        dpadGroup.setAttribute("transform", "translate(112 96)");
      } else {
        stickUnits.l.removeAttribute("transform");
        dpadGroup.removeAttribute("transform");
      }

      // Лепестки и Fn-кнопки DualSense Edge + выноски
      edgeGroup.setAttribute("visibility", isEdge ? "visible" : "hidden");
      for (const { item, group } of calloutEls) {
        if (item.edgeOnly) {
          group.setAttribute("visibility", isEdge ? "visible" : "hidden");
        } else if (item.key === "touchpad") {
          group.setAttribute("visibility", isUniversal ? "hidden" : "visible");
        }
      }
    }

    /** Подсвечивает светодиод кнопки микрофона, когда микрофон выключен. */
    function setMicMuted(muted) {
      micGroup.classList.toggle("muted", Boolean(muted));
    }

    /** Обновляет aria-label интерактивных зон (например, при смене языка). */
    function setPartLabels(getLabel) {
      for (const [part, zone] of Object.entries(zoneEls)) {
        zone.setAttribute("aria-label", getLabel(part));
      }
    }

    /** Обновляет переводы выносок на схеме (при старте и смене языка). */
    function setCalloutLabels(getLabel) {
      for (const { item, label } of calloutEls) {
        const raw = getLabel(item.key);
        const lines = raw ? String(raw).split("\n") : item.lines;
        fillCalloutLines(label, item, lines);
      }
    }

    return { setInput, setLight, setPlayers, mark, setModel, setMicMuted, setPartLabels, setCalloutLabels };
  };
})();
