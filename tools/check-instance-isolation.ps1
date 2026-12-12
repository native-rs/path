param(
    [Parameter(Mandatory)] [string] $LegacyBinary,
    [Parameter(Mandatory)] [string] $PathBinary
)

$ErrorActionPreference = 'Stop'
$fixture = Join-Path (Split-Path $PSScriptRoot) ('dist/ipc-test-' + [guid]::NewGuid().ToString('N').Substring(0,8))
$config = Join-Path $fixture 'config'
$legacyFolder = Join-Path $fixture 'legacy-folder'
$pathFolder = Join-Path $fixture 'path-folder'
$followUpFolder = Join-Path $fixture 'path-follow-up'
New-Item -ItemType Directory -Path $config,$legacyFolder,$pathFolder,$followUpFolder -Force | Out-Null
@'
language = "ru"
theme = "light"
backdrop = "solid"
auto_update = false
catch_explorer_windows = false
run_in_background = false
dock_enabled = false
directlook_enabled = false
name_index = false
restore_session = false
state_api = false
quick_setup_closed = true
'@ | Set-Content -LiteralPath (Join-Path $config 'settings.toml') -Encoding utf8NoBOM
$isolated = @{
    RUSTYFILES_CONFIG_DIR = $config
    RUSTYFILES_MULTI_INSTANCE = $null
    RUSTYFILES_NO_INDEX = '1'
    RUSTYFILES_INSTANCE = $null
}

function Start-FileManager($binary, $folder) {
    Start-Process -FilePath $binary -ArgumentList ('"' + $folder + '"') -Environment $isolated -PassThru
}
function Wait-ForWindow($process) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $process.Refresh()
        if ($process.HasExited) { return $false }
        if ($process.MainWindowHandle -ne 0) { return $true }
        Start-Sleep -Milliseconds 100
    } while ($timer.ElapsedMilliseconds -lt 10000)
    return $false
}

$legacy = $null
$path = $null
$followUp = $null
try {
    $legacy = Start-FileManager $LegacyBinary $legacyFolder
    if (!(Wait-ForWindow $legacy)) { throw 'The legacy test app did not open a window.' }
    $path = Start-FileManager $PathBinary $pathFolder
    if (!(Wait-ForWindow $path)) {
        $legacy.Refresh()
        throw "The Path process did not open its own window. Legacy window: $($legacy.MainWindowTitle)"
    }
    $legacy.Refresh()
    if ($legacy.MainWindowTitle -notlike 'legacy-folder*' -or
        $path.MainWindowTitle -notlike 'path-folder*') {
        throw "Unexpected windows: $($legacy.MainWindowTitle) / $($path.MainWindowTitle)"
    }
    $followUp = Start-FileManager $PathBinary $followUpFolder
    if (!$followUp.WaitForExit(6000) -or $followUp.ExitCode -ne 0) {
        throw 'A second Path launch did not forward to the running Path.'
    }
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $path.Refresh()
        if ($path.MainWindowTitle -like 'path-follow-up*') { break }
        Start-Sleep -Milliseconds 100
    } while ($timer.ElapsedMilliseconds -lt 6000)
    if ($path.MainWindowTitle -notlike 'path-follow-up*') {
        throw "The running Path did not open the forwarded folder: $($path.MainWindowTitle)"
    }
    [pscustomobject]@{ LegacyWindow=$legacy.MainWindowTitle; PathWindow=$path.MainWindowTitle }
} finally {
    foreach ($process in @($followUp,$path,$legacy)) {
        if ($process -and !$process.HasExited) {
            [void]$process.CloseMainWindow()
            if (!$process.WaitForExit(3000)) { $process.Kill() }
        }
    }
}
