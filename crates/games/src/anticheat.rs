//! Поиск файлов и папок известных античитов рядом с игрой. Список неполон.

use std::fs;
use std::path::Path;

const NAMES: [&str; 15] = [
    "EasyAntiCheat",
    "EasyAntiCheat_EOS",
    "easyanticheat_x64.dll",
    "easyanticheat_x86.dll",
    "start_protected_game.exe",
    "BattlEye",
    "BEService.exe",
    "BEService_x64.exe",
    "BEClient.dll",
    "BEClient_x64.dll",
    "GameGuard",
    "xigncode",
    "x3.xem",
    "AntiCheatExpert",
    "vgk.sys",
];
/// Общие папки: в них лежат разные программы, поэтому туда не поднимаемся.
const SHARED: [&str; 4] = ["common", "Program Files", "Program Files (x86)", "Games"];
const PARENTS: usize = 3;

/// Смотрит папку exe и до трёх родительских. Имена возвращаются как на диске.
pub fn anticheat(exe: &Path) -> Vec<String> {
    let exe = std::path::absolute(exe).unwrap_or_else(|_| exe.to_path_buf());
    let mut found: Vec<String> = Vec::new();
    let folders = exe.ancestors().skip(1).take(1 + PARENTS);
    for (level, dir) in folders.enumerate() {
        if level > 0 {
            let shared = dir.file_name().is_some_and(|name| {
                SHARED
                    .iter()
                    .any(|s| name.to_string_lossy().eq_ignore_ascii_case(s))
            });
            // без родителя это корень диска
            if shared || dir.parent().is_none() {
                break;
            }
        }
        // недоступная папка пропускается
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if NAMES.iter().any(|n| name.eq_ignore_ascii_case(n))
                && !found.iter().any(|f| f.eq_ignore_ascii_case(&name))
            {
                found.push(name);
            }
        }
    }
    found
}
