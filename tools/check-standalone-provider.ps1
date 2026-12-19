param([ValidateSet('Peek','Find','Disk')][string]$Tool)
$ErrorActionPreference='Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !$IsWindows) { throw 'Disposable Windows runner required' }
$digests=@{Peek='d35b6a3d3c2e26ce9936fdea87e94523013382f8639ede0bf2bcf4f78682156a';Find='833b4f47820666200fd21941345a73dc6b52eb10df1a4c87786018669967ba6a';Disk='de3fa63f43f05ada82c4a110adc230e71adfffcb9c232efdd0c42732ce64bf38'}
$bin=(Resolve-Path 'target/debug/examples/standalone-provider-smoke.exe').Path
$id='native.'+$Tool.ToLowerInvariant()
$dir=Join-Path $env:RUNNER_TEMP 'path partner folder'
$null=New-Item $dir -ItemType Directory
$sample=Join-Path $dir 'документ с пробелами.txt'
[IO.File]::WriteAllText($sample,'Содержимое тестового файла')
$target=if ($Tool -eq 'Peek') { $sample } else { $dir }
function Wait-AdminlessExe([string]$program,[string[]]$arguments,[int]$seconds=50,[switch]$Capture) {
    $si=[Diagnostics.ProcessStartInfo]::new($program)
    $si.UseShellExecute=$false
    $si.RedirectStandardOutput=[bool]$Capture
    foreach ($a in $arguments) { [void]$si.ArgumentList.Add($a) }
    $p=[Diagnostics.Process]::Start($si)
    try {
        if (!$p.WaitForExit($seconds*1000)) { $p.Kill(); throw "Timed out after $seconds seconds: $program $arguments" }
        if ($p.ExitCode -ne 0) { throw "Exit code $($p.ExitCode): $program $arguments" }
        if ($Capture) { return $p.StandardOutput.ReadToEnd().Trim() }
    } finally { $p.Dispose() }
}
function Probe([string]$stage) {
    Write-Host "$Tool $stage starting"
    if ($stage -eq 'locate') { return Wait-AdminlessExe -program $bin -arguments @($id,$stage,$target) -Capture }
    Wait-AdminlessExe -program $bin -arguments @($id,$stage,$target)
    Write-Host "$Tool $stage OK"
}
$asset="$Tool-Preview-Setup-0.1.1-x64.exe"
$setup=Join-Path $env:RUNNER_TEMP $asset
Write-Host "Downloading official $Tool installer"
Invoke-WebRequest -TimeoutSec 45 "https://github.com/native-rs/path/releases/download/light-v0.3.6/$asset" -OutFile $setup
if ((Get-FileHash $setup).Hash -ne $digests[$Tool]) { throw 'Installer checksum mismatch' }
Probe absent
try {
    Write-Host 'Installing official setup'
    Wait-AdminlessExe -program $setup -arguments @('/silent')
    $catalogName=[string](Probe locate)
    # Extension discovery constructs Programs/native/apps; the OS returns backslashes.
    # Compare absolute normalized paths, never a process name alone (or an ACK alone).
    $exe=[IO.Path]::GetFullPath($catalogName)
    Write-Host "Provider registered path: $catalogName; normalized: $exe"
    if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw "Missing component executable at $exe" }
    $uninstall=Join-Path ([IO.Path]::GetDirectoryName($exe)) 'Uninstall.exe'
    if (!(Test-Path $uninstall -PathType Leaf)) { throw "Expected SDK uninstaller at $uninstall" }
    function OwnProcess { @(Get-Process -Name ([IO.Path]::GetFileNameWithoutExtension($exe)) -ErrorAction SilentlyContinue | Where-Object { $_.Path -and [IO.Path]::GetFullPath($_.Path) -eq $exe }) }
    if (@(OwnProcess).Count) { throw 'Silent install unexpectedly opened a window' }
    Probe off
    Probe sender-off
    if (@(OwnProcess).Count) { throw 'A disabled operation unexpectedly launched a process' }
    Probe on
    $end=(Get-Date).AddSeconds(20)
    do {
        $shown=@(OwnProcess | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1)
        if ($shown.Count) { break }
        Start-Sleep -Milliseconds 200
    } while ((Get-Date) -lt $end)
    if (!$shown.Count) {
        Get-Process -Name ([IO.Path]::GetFileNameWithoutExtension($exe)) -ErrorAction SilentlyContinue | Select-Object Id,Path,MainWindowHandle,MainWindowTitle | Format-List | Out-Host
        throw 'Acknowledgement was delivered but there is no app window'
    }
    Write-Host "Accepted the real request and displayed HWND=$($shown[0].MainWindowHandle) title=$($shown[0].MainWindowTitle)"
    foreach ($proc in @(OwnProcess)) { $null=$proc.CloseMainWindow() }
    foreach ($proc in @(OwnProcess)) { if (!$proc.WaitForExit(2500)) { $proc.Kill(); $proc.WaitForExit() } }
} finally {
    if ($uninstall -and (Test-Path $uninstall)) {
        Wait-AdminlessExe -program $uninstall -arguments @('/silent')
    }
}
Probe removed
