// Единственное место, где окно обращается к Tauri. Для проверки вида в обычном
// браузере можно задать window.PadLiteBridge до этого файла или подменить сам файл.
"use strict";

window.PadLiteBridge = window.PadLiteBridge || (function () {
  const tauri = window.__TAURI__;
  if (!tauri) {
    const absent = () =>
      Promise.reject({ no_daemon: true, message: "Окно открыто без программы PadLite." });
    return {
      listen: () => Promise.resolve(),
      watchMinimized: () => Promise.resolve(),
      connect: absent,
      send: absent,
      startDaemon: absent,
      triggerPreview: absent,
      triggerPresets: () => Promise.resolve([]),
      appVersion: absent,
      openSupport: () => {
        window.open("https://ko-fi.com/V0K22BGZ58", "_blank", "noopener,noreferrer");
        return Promise.resolve();
      },
      games: absent,
      pickGame: absent,
      addGame: absent,
      enableGame: absent,
      disableGame: absent,
      removeGame: absent,
      stickRest: absent,
      stickCircle: absent,
      doctor: absent,
      exportProfiles: absent,
      exportProfileOne: absent,
      pickProfiles: absent,
      runningApps: () => Promise.resolve([]),
      startMenuStatus: () => Promise.resolve(false),
      setStartMenuShortcut: (enabled) => Promise.resolve(Boolean(enabled)),
      setCloseToTray: () => Promise.resolve(),
      keyNames: () => Promise.resolve([]),
      listenDriver: () => Promise.resolve(),
      driversStatus: absent,
      installDriver: absent,
      driverPage: absent,
      uninstallDriver: absent,
    };
  }
  const invoke = tauri.core.invoke;
  return {
    // handler получает {session, message}; message === null: соединение закрыто
    listen: (handler) => tauri.event.listen("daemon", (event) => handler(event.payload)),
    // handler(true|false): сейчас и при каждом сворачивании и разворачивании
    watchMinimized: async (handler) => {
      let seen = false;
      await tauri.event.listen("minimized", (event) => {
        seen = true;
        handler(event.payload);
      });
      const now = await invoke("is_minimized");
      // событие новее ответа на запрос
      if (!seen) handler(now);
    },
    // ошибка: {no_daemon, message}
    connect: (session) => invoke("connect", { session }),
    // результат: id запроса; ошибка: строка
    send: (session, body) => invoke("send", { session, body }),
    startDaemon: () => invoke("start_daemon"),
    // результат: {valid, official, zones}
    triggerPreview: (effect) => invoke("trigger_preview", { effect }),
    // результат: [{name, effect}]
    triggerPresets: () => invoke("trigger_presets"),
    appVersion: () => invoke("app_version"),
    openSupport: () => invoke("open_support"),
    // результат: [{path, name, arch, enabled, problem, dlls}]
    games: () => invoke("games_list"),
    // результат: путь или null
    pickGame: () => invoke("game_pick"),
    addGame: (path) => invoke("game_add", { path }),
    enableGame: (path) => invoke("game_enable", { path }),
    disableGame: (path) => invoke("game_disable", { path }),
    removeGame: (path) => invoke("game_remove", { path }),
    stickRest: (samples) => invoke("stick_rest", { samples }),
    stickCircle: (samples) => invoke("stick_circle", { samples }),
    // результат: [{severity, title, advice}]
    doctor: (facts) => invoke("doctor", facts),
    // результат: false, если пользователь отменил
    exportProfiles: (profiles) => invoke("profiles_export", { profiles }),
    exportProfileOne: (profile) => invoke("profile_export_one", { profile }),
    // результат: профили или null
    pickProfiles: () => invoke("profiles_pick"),
    runningApps: () => invoke("running_apps"),
    startMenuStatus: () => invoke("start_menu_status"),
    setStartMenuShortcut: (enabled) => invoke("set_start_menu_shortcut", { enabled }),
    setCloseToTray: (enabled) => invoke("set_close_to_tray", { enabled }),
    keyNames: () => invoke("key_names"),
    // handler получает {id, phase: "download"|"verify"|"install"|"waiting", percent}
    listenDriver: (handler) => tauri.event.listen("driver", (event) => handler(event.payload)),
    // результат: [{id, name, version, publisher, license, size, installed, reboot, ...}]
    driversStatus: () => invoke("drivers_status"),
    // результат: true, если нужна перезагрузка; ошибка: {code, detail}
    installDriver: (id) => invoke("driver_install", { id }),
    driverPage: (id) => invoke("driver_page", { id }),
    // открывает список программ Windows
    uninstallDriver: () => invoke("driver_uninstall"),
  };
})();
