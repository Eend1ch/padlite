fn main() {
    // без этого изменения файлов окна не пересобирают программу
    println!("cargo:rerun-if-changed=web");
    // разрешения создаются только для этих команд
    let commands = tauri_build::AppManifest::new().commands(&[
        "connect",
        "send",
        "start_daemon",
        "trigger_preview",
        "trigger_presets",
        "is_minimized",
        "app_version",
        "open_support",
        "set_close_to_tray",
        "games_list",
        "game_add",
        "game_enable",
        "game_disable",
        "game_remove",
        "game_pick",
        "drivers_status",
        "driver_install",
        "driver_page",
        "driver_uninstall",
        "stick_rest",
        "stick_circle",
        "doctor",
        "profiles_export",
        "profile_export_one",
        "profiles_pick",
        "running_apps",
        "start_menu_status",
        "set_start_menu_shortcut",
        "key_names",
    ]);
    let attributes = tauri_build::Attributes::new().app_manifest(commands);
    if let Err(error) = tauri_build::try_build(attributes) {
        panic!("сборка padlite-ui: {error:#}");
    }
}
