//! Ординалы экспортов как у системной XInput 1.3/1.4 (по умолчанию) или XInput 9.1.0
//! (при включённой фиче `xinput9_1_0`). Наш файл `.def` заменяет тот, что делает rustc,
//! поэтому наружу видно только перечисленное здесь (`DllMain` @1, как у системной).
//! Проверяется `dumpbin /exports`.

use std::{env, fs, path::PathBuf};

const EXPORTS_1_X: &str = "EXPORTS
    DllMain @1
    XInputGetState @2
    XInputSetState @3
    XInputGetCapabilities @4
    XInputEnable @5
    XInputGetDSoundAudioDeviceGuids @6
    XInputGetBatteryInformation @7
    XInputGetKeystroke @8
    XInputGetAudioDeviceIds @10
    XInputGetStateEx @100 NONAME
";

const EXPORTS_9_1_0: &str = "EXPORTS
    DllMain @1
    XInputGetCapabilities @2
    XInputGetDSoundAudioDeviceGuids @3
    XInputGetState @4
    XInputSetState @5
";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_XINPUT9_1_0");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let out = env::var_os("OUT_DIR").expect("OUT_DIR задаёт cargo");
    let v9 = env::var_os("CARGO_FEATURE_XINPUT9_1_0").is_some();
    let (file, exports) = if v9 {
        ("xinput9_1_0.def", EXPORTS_9_1_0)
    } else {
        ("xinput.def", EXPORTS_1_X)
    };
    let def = PathBuf::from(out).join(file);
    fs::write(&def, exports).expect("не удалось записать .def");
    println!("cargo:rustc-cdylib-link-arg=/DEF:{}", def.display());
}
