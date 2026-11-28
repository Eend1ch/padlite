//! Системные диалоги выбора файла (без новых зависимостей).

use tauri::Window;
use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
    OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};

#[derive(Clone, Copy)]
pub enum Kind {
    Open,
    Save {
        name: &'static str,
        extension: &'static str,
    },
}

/// `filter`: пары «название\0маска\0». `None`: пользователь отменил.
pub fn choose(
    window: &Window,
    kind: Kind,
    title: &'static str,
    filter: &'static str,
) -> Result<Option<String>, String> {
    let owner = window.hwnd().map_err(|error| error.to_string())?.0 as usize;
    // диалогу нужен свой поток с однопоточным COM
    std::thread::spawn(move || show(owner, kind, title, filter))
        .join()
        .map_err(|_| "Диалог выбора файла не открылся.".to_string())
}

fn show(owner: usize, kind: Kind, title: &str, filter: &str) -> Option<String> {
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain([0]).collect() };
    let filter = wide(filter);
    let title = wide(title);
    let mut file = vec![0u16; 4096];
    let mut extension = Vec::new();
    if let Kind::Save {
        name,
        extension: ext,
    } = kind
    {
        for (to, from) in file.iter_mut().zip(name.encode_utf16()) {
            *to = from;
        }
        extension = wide(ext);
    }
    // SAFETY: все указатели в структуре живут до конца вызова, длины совпадают с буферами;
    // COM инициализируется и освобождается на этом же потоке.
    let chosen = unsafe {
        let com = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let mut dialog: OPENFILENAMEW = std::mem::zeroed();
        dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        dialog.hwndOwner = owner as _;
        dialog.lpstrFilter = filter.as_ptr();
        dialog.lpstrFile = file.as_mut_ptr();
        dialog.nMaxFile = file.len() as u32;
        dialog.lpstrTitle = title.as_ptr();
        dialog.Flags = OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
        let chosen = match kind {
            Kind::Open => {
                dialog.Flags |= OFN_FILEMUSTEXIST;
                GetOpenFileNameW(&mut dialog) != 0
            }
            Kind::Save { .. } => {
                dialog.Flags |= OFN_OVERWRITEPROMPT;
                dialog.lpstrDefExt = extension.as_ptr();
                GetSaveFileNameW(&mut dialog) != 0
            }
        };
        if com >= 0 {
            CoUninitialize();
        }
        chosen
    };
    if !chosen {
        return None;
    }
    let end = file.iter().position(|&c| c == 0)?;
    Some(String::from_utf16_lossy(&file[..end]))
}
