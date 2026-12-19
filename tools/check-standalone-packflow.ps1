param([ValidateSet('Pack','Flow')][string]$Tool)
$ErrorActionPreference='Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !$IsWindows) { throw 'Disposable Windows runner required' }
$digests=@{Pack='e528a38ea638c616c8686befec27c2b64707552396ebd7527ea4acd3c60ba184';Flow='26a117b3eeb58a3dd127cf6a71c604ddec3807d03cd4b787c139745ce37abe5f'}
$bin=(Resolve-Path 'target/debug/examples/standalone-packflow-smoke.exe').Path
$id='native.'+$Tool.ToLowerInvariant()
$dir=Join-Path $env:RUNNER_TEMP 'path partner folder'
$null=New-Item $dir -ItemType Directory
$sample=Join-Path $dir 'документ с пробелами.txt'
[IO.File]::WriteAllText($sample,'Содержимое тестового файла')
$target=$sample
if ($Tool -eq 'Pack') {
    $target=Join-Path $dir 'проверка с пробелами.zip'
    Compress-Archive -LiteralPath $sample -DestinationPath $target
}
function Probe([string]$stage) {
    $result=& $bin $id $stage $target
    if ($LASTEXITCODE -ne 0) { throw "$Tool $stage failed: $LASTEXITCODE" }
    if ($stage -eq 'locate') { return $result }
    Write-Host "$Tool $stage OK"
}
$version=if ($Tool -eq 'Pack') { '0.3.3' } else { '0.3.5' }
$asset="$Tool-Preview-Setup-$version-x64.exe"
$setup=Join-Path $env:RUNNER_TEMP $asset
Invoke-WebRequest "https://github.com/native-rs/$($Tool.ToLowerInvariant())/releases/download/v$version/$asset" -OutFile $setup
if ((Get-FileHash $setup).Hash -ne $digests[$Tool]) { throw 'Installer checksum mismatch' }
Probe absent
try {
    if ((Start-Process $setup '/silent' -Wait -PassThru).ExitCode -ne 0) { throw 'Install failed' }
    $exe=Probe locate
    if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw "Missing component executable at $exe" }
    $uninstall=Join-Path ([IO.Path]::GetDirectoryName($exe)) 'Uninstall.exe'
    if (!(Test-Path $uninstall -PathType Leaf)) { throw "Expected SDK uninstaller at $uninstall" }
    function OwnProcess { @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) }
    if (@(OwnProcess).Count) { throw 'Silent install unexpectedly opened a window' }
    Probe off
    Probe sender-off
    if (@(OwnProcess).Count) { throw 'A disabled operation unexpectedly launched a process' }
    Probe on
    $end=(Get-Date).AddSeconds($(if ($Tool -eq 'Pack') {20} else {2}))
    do {
        $shown=@(OwnProcess | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1)
        if ($shown.Count) { break }
        Start-Sleep -Milliseconds 200
    } while ((Get-Date) -lt $end)
    if ($Tool -eq 'Pack' -and !$shown.Count) { throw 'Pack accepted the archive but there is no app window' }
    if ($shown.Count) { Write-Host "Real provider HWND=$($shown[0].MainWindowHandle) title=$($shown[0].MainWindowTitle)" } else { Write-Host 'No persistent Flow UI after the completed transfer; actual bytes and operation status verified.' }
    foreach ($proc in @(OwnProcess)) { $null=$proc.CloseMainWindow() }
    foreach ($proc in @(OwnProcess)) { if (!$proc.WaitForExit(2500)) { $proc.Kill(); $proc.WaitForExit() } }
} finally {
    if ($uninstall -and (Test-Path $uninstall)) {
        if ((Start-Process $uninstall '/silent' -Wait -PassThru).ExitCode -ne 0) { throw 'Uninstall failed' }
    }
}
Probe removed
