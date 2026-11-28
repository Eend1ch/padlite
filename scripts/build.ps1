# Сборка release и прокси-DLL XInput обеих разрядностей (docs/SPEC.md, волна 5А).
#   powershell -ExecutionPolicy Bypass -File scripts\build.ps1
# Результат: target\release и target\release\xinput\x64|x86\padlite_xinput.dll.
# Запущенные из target\release программы PadLite перед сборкой нужно закрыть.

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }

function Invoke-Cargo {
    & cargo @args
    if ($LASTEXITCODE -ne 0) { throw "cargo $args : ошибка $LASTEXITCODE" }
}

$oldFlags = $env:RUSTFLAGS
Push-Location $root
try {
    Invoke-Cargo build --release

    # DLL грузится в чужую игру: библиотека C вшивается, чтобы не требовать VCRUNTIME140.dll.
    $env:RUSTFLAGS = '-C target-feature=+crt-static'
    foreach ($arch in @(@('x64', 'x86_64-pc-windows-msvc'), @('x86', 'i686-pc-windows-msvc'))) {
        $folder, $triple = $arch
        $to = Join-Path $target "release\xinput\$folder"
        New-Item -ItemType Directory -Force $to | Out-Null

        Invoke-Cargo build --release -p padlite-xinput --target $triple
        Copy-Item (Join-Path $target "$triple\release\padlite_xinput.dll") (Join-Path $to 'padlite_xinput.dll') -Force
        Write-Output "Готово: $to\padlite_xinput.dll"

        # Вариант с точными ординалами системной xinput9_1_0.dll (@2..@5).
        Invoke-Cargo build --release -p padlite-xinput --target $triple --features xinput9_1_0
        Copy-Item (Join-Path $target "$triple\release\padlite_xinput.dll") (Join-Path $to 'padlite_xinput9_1_0.dll') -Force
        Write-Output "Готово: $to\padlite_xinput9_1_0.dll"
    }
}
finally {
    $env:RUSTFLAGS = $oldFlags
    Pop-Location
}
