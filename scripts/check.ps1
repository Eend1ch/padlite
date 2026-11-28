# Быстрая полная проверка проекта: форматирование, clippy, тесты и синтаксис JS.
# Запуск: powershell -ExecutionPolicy Bypass -File scripts\check.ps1

$ErrorActionPreference = 'Stop'

Write-Host '==> cargo fmt --check' -ForegroundColor Cyan
cargo fmt --all -- --check
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host '==> cargo clippy --workspace --all-targets -- -D warnings' -ForegroundColor Cyan
cargo clippy --workspace --all-targets -- -D warnings
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host '==> cargo test --workspace' -ForegroundColor Cyan
cargo test --workspace
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

if (Get-Command node -ErrorAction SilentlyContinue) {
    Write-Host '==> node --check crates/ui/web/*.js' -ForegroundColor Cyan
    Get-ChildItem -Path 'crates\ui\web\*.js' | ForEach-Object {
        node --check $_.FullName
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }
}

Write-Host 'All checks passed!' -ForegroundColor Green
