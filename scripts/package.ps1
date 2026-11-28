# Упаковка портативного релиза PadLite (ZIP + SHA-256) для GitHub Releases.
# Запуск:
#   powershell -ExecutionPolicy Bypass -File scripts\package.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\package.ps1 -SkipBuild

param(
    [switch]$SkipBuild,
    [string]$OutDir
)

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$release = Join-Path $target 'release'
$dist = if ($OutDir) { $OutDir } else { Join-Path $root 'dist' }

# Версия читается из crates/ui/Cargo.toml.
$uiCargo = Get-Content (Join-Path $root 'crates\ui\Cargo.toml') -Raw
if ($uiCargo -match '(?m)^version\s*=\s*"([^"]+)"') {
    $version = $Matches[1]
} else {
    throw 'Не удалось определить версию из crates/ui/Cargo.toml'
}

if (-not $SkipBuild) {
    & (Join-Path $PSScriptRoot 'build.ps1')
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

$name = "PadLite-$version-win-x64"
$stage = Join-Path $dist $name
$zipPath = Join-Path $dist "$name.zip"
$shaPath = Join-Path $dist "$name.sha256.txt"

if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
if (Test-Path $zipPath) { Remove-Item -Force $zipPath }

New-Item -ItemType Directory -Force $stage | Out-Null
New-Item -ItemType Directory -Force (Join-Path $stage 'xinput\x64') | Out-Null
New-Item -ItemType Directory -Force (Join-Path $stage 'xinput\x86') | Out-Null

$files = @(
    @((Join-Path $release 'padlite-ui.exe'), (Join-Path $stage 'padlite-ui.exe')),
    @((Join-Path $release 'padlite-daemon.exe'), (Join-Path $stage 'padlite-daemon.exe')),
    @((Join-Path $release 'padlite.exe'), (Join-Path $stage 'padlite.exe')),
    @((Join-Path $release 'xinput\x64\padlite_xinput.dll'), (Join-Path $stage 'xinput\x64\padlite_xinput.dll')),
    @((Join-Path $release 'xinput\x64\padlite_xinput9_1_0.dll'), (Join-Path $stage 'xinput\x64\padlite_xinput9_1_0.dll')),
    @((Join-Path $release 'xinput\x86\padlite_xinput.dll'), (Join-Path $stage 'xinput\x86\padlite_xinput.dll')),
    @((Join-Path $release 'xinput\x86\padlite_xinput9_1_0.dll'), (Join-Path $stage 'xinput\x86\padlite_xinput9_1_0.dll')),
    @((Join-Path $root 'LICENSE'), (Join-Path $stage 'LICENSE')),
    @((Join-Path $root 'README.md'), (Join-Path $stage 'README.md')),
    @((Join-Path $root 'README.uk.md'), (Join-Path $stage 'README.uk.md')),
    @((Join-Path $root 'README.ru.md'), (Join-Path $stage 'README.ru.md'))
)

foreach ($pair in $files) {
    $src, $dst = $pair
    if (-not (Test-Path $src)) {
        throw "Не найден обязательный файл релиза: $src"
    }
    Copy-Item $src $dst -Force
}

Add-Type -AssemblyName System.IO.Compression.FileSystem
[System.IO.Compression.ZipFile]::CreateFromDirectory(
    $stage,
    $zipPath,
    [System.IO.Compression.CompressionLevel]::Optimal,
    $true
)

$hash = (Get-FileHash -Algorithm SHA256 $zipPath).Hash.ToLowerInvariant()
"$hash  $name.zip" | Set-Content -Encoding ascii -NoNewline $shaPath
"`n" | Add-Content -Encoding ascii -NoNewline $shaPath

# Убираем временную распакованную папку, оставляем чистые артефакты релиза.
Remove-Item -Recurse -Force $stage

$sizeMb = [math]::Round((Get-Item $zipPath).Length / 1MB, 2)
Write-Host "Готово: $zipPath ($sizeMb МБ)" -ForegroundColor Green
Write-Host "SHA256: $hash" -ForegroundColor Cyan
