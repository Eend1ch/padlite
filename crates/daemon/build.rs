//! Вшивает фирменную иконку `icon.ico` в ресурсы `padlite-daemon.exe`,
//! чтобы в системном трее отображался значок PadLite вместо стандартного.

fn main() {
    println!("cargo:rerun-if-changed=../ui/icons/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = tauri_winres::WindowsResource::new();
    res.set_icon_with_id("../ui/icons/icon.ico", "1");
    if let Err(error) = res.compile() {
        println!("cargo:warning=не удалось вшить иконку в padlite-daemon: {error}");
    }
}
