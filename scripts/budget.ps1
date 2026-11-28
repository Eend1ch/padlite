# Замер ресурсов запущенного padlite-daemon (docs/SPEC.md, 3.4). Только читает.
#   powershell -File scripts\budget.ps1 [-Seconds 30]
param(
    [ValidateRange(1, 3600)]
    [int]$Seconds = 30
)

$ErrorActionPreference = 'Stop'

$found = @(Get-Process -Name 'padlite-daemon' -ErrorAction SilentlyContinue)
if ($found.Count -ne 1) {
    Write-Output "Нужен ровно один запущенный padlite-daemon, найдено: $($found.Count)."
    exit 1
}
$daemon = $found[0]
$id = $daemon.Id

# Private working set: страницы в памяти процесса, не разделяемые с другими
# (QueryWorkingSet из Windows). Не зависит от счётчиков производительности.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class PadLiteMemory {
    [DllImport("psapi.dll", SetLastError = true)]
    static extern bool QueryWorkingSet(IntPtr process, [Out] UIntPtr[] info, int size);

    // -1: прочитать не удалось.
    public static long PrivateBytes(IntPtr process) {
        // первый элемент: число страниц, дальше по элементу на страницу
        UIntPtr[] info = new UIntPtr[1 << 18];
        if (!QueryWorkingSet(process, info, info.Length * UIntPtr.Size)) return -1;
        long pages = 0;
        for (long i = 1; i <= (long)info[0].ToUInt64(); i++) {
            // бит 8: страница разделяемая
            if ((info[i].ToUInt64() & 0x100) == 0) pages++;
        }
        return pages * Environment.SystemPageSize;
    }
}
'@

$working = New-Object System.Collections.Generic.List[double]
$private = New-Object System.Collections.Generic.List[double]
$cpuStart = $daemon.TotalProcessorTime
$clock = [System.Diagnostics.Stopwatch]::StartNew()
for ($second = 1; $second -le $Seconds; $second++) {
    $wait = $second * 1000 - $clock.ElapsedMilliseconds
    if ($wait -gt 0) { Start-Sleep -Milliseconds $wait }
    $daemon.Refresh()
    if ($daemon.HasExited) {
        Write-Output "padlite-daemon завершился во время замера."
        exit 1
    }
    $working.Add([double]$daemon.WorkingSet64)
    $value = [PadLiteMemory]::PrivateBytes($daemon.Handle)
    if ($value -ge 0) { $private.Add($value) }
}
$daemon.Refresh()
$cpu = ($daemon.TotalProcessorTime - $cpuStart).TotalMilliseconds
$elapsed = $clock.Elapsed.TotalMilliseconds

function Format-Memory($values) {
    if ($values.Count -eq 0) { return 'не измерено (Windows не дала прочитать память процесса)' }
    $stats = $values | Measure-Object -Average -Maximum
    return 'среднее {0:N2} МБ, максимум {1:N2} МБ' -f ($stats.Average / 1MB), ($stats.Maximum / 1MB)
}

# Процессы интерфейса и его WebView2. По дереву процессов искать нельзя: после
# закрытия окна WebView2 может остаться без родителя. Свои отличаются от чужих по
# командной строке: имя программы или папка данных (identifier из tauri.conf.json).
$all = @(Get-CimInstance -ClassName Win32_Process -Property ProcessId, Name, CommandLine, WorkingSetSize `
    -Filter "Name = 'padlite-ui.exe' OR Name = 'msedgewebview2.exe'")
$ui = @($all | Where-Object { $_.Name -eq 'padlite-ui.exe' })
$ours = '--webview-exe-name=padlite-ui\.exe(\s|"|$)|\\dev\.padlite\.ui\\EBWebView'
$webview = @($all | Where-Object { $_.Name -eq 'msedgewebview2.exe' -and $_.CommandLine -match $ours })
$uiMem = (($ui | Measure-Object -Property WorkingSetSize -Sum).Sum) / 1MB
$wvMem = (($webview | Measure-Object -Property WorkingSetSize -Sum).Sum) / 1MB

Write-Output ('Замер: {0:N1} с, отсчётов памяти: {1}' -f ($elapsed / 1000), $working.Count)
Write-Output ('Private working set: ' + (Format-Memory $private))
Write-Output ('Working set:         ' + (Format-Memory $working))
Write-Output ('CPU: {0:N3}% одного ядра ({1:N1} мс процессорного времени)' -f (100 * $cpu / $elapsed), $cpu)
Write-Output ('Потоков: {0}, дескрипторов: {1}' -f $daemon.Threads.Count, $daemon.HandleCount)
Write-Output ('Процессов padlite-ui: {0} ({1:N1} МБ), msedgewebview2 его окна: {2} ({3:N1} МБ)' -f $ui.Count, $uiMem, $webview.Count, $wvMem)
