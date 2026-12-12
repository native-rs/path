# Capture the window of the requested Path build and report its memory use.
param(
    [string]$Path = "",
    [string]$Out = "shot.png",
    [int]$WaitMs = 1500,
    [string]$Exe = "$PSScriptRoot\..\target\debug\Path.exe"
)
$args2 = @(); if ($Path) { $args2 = @("`"$Path`"") }
$sw = [Diagnostics.Stopwatch]::StartNew()
$previous = $env:RUSTYFILES_MULTI_INSTANCE
try {
    $env:RUSTYFILES_MULTI_INSTANCE = '1'
    $p = if ($args2.Count) { Start-Process $Exe -ArgumentList $args2 -PassThru -ErrorAction Stop } else { Start-Process $Exe -PassThru -ErrorAction Stop }
} finally { $env:RUSTYFILES_MULTI_INSTANCE = $previous }
try {
    while (!$p.HasExited -and $p.MainWindowHandle -eq [IntPtr]::Zero -and $sw.ElapsedMilliseconds -lt 15000) {
        Start-Sleep -Milliseconds 30
        $p.Refresh()
    }
    if ($p.HasExited -or $p.MainWindowHandle -eq [IntPtr]::Zero) { throw "Path did not open a window from $Exe." }
    "window after $($sw.ElapsedMilliseconds) ms"
    Start-Sleep -Milliseconds $WaitMs
    & powershell -NoProfile -ExecutionPolicy Bypass -File "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out $Out
    if ($LASTEXITCODE) { throw "Window capture failed for $Exe." }
    $p.Refresh()
    "WorkingSet $([math]::Round($p.WorkingSet64/1MB,1)) MB, Private $([math]::Round($p.PrivateMemorySize64/1MB,1)) MB"
} finally {
    if (!$p.HasExited) { $p.Kill(); $p.WaitForExit() }
}
