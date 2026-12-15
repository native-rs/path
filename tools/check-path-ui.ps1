param(
    [Parameter(Mandatory)] [string] $Binary,
    [Parameter(Mandatory)] [string] $Screenshots
)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'This mouse and keyboard test is for an interactive, disposable GitHub-hosted desktop.'
}
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationTypes, UIAutomationClient
. "$PSScriptRoot/ui.ps1"
$Screenshots = [IO.Path]::GetFullPath($Screenshots)
New-Item -ItemType Directory -Force $Screenshots | Out-Null
$profile = Join-Path $env:RUNNER_TEMP ("path-ui-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory $profile | Out-Null
@'
language = "en"
theme = "light"
backdrop = "solid"
auto_update = false
catch_explorer_windows = false
run_in_background = false
dock_enabled = false
directlook_enabled = false
name_index = false
quick_setup_closed = true
'@ | Set-Content -LiteralPath (Join-Path $profile 'settings.toml') -Encoding utf8NoBOM
$script:RF = Start-Process -FilePath $Binary -ArgumentList '--settings=shell/integration' -Environment @{
    PATH_CONFIG_DIR = $profile
    RUSTYFILES_MULTI_INSTANCE = '1'
    RUSTYFILES_NO_INDEX = '1'
} -PassThru
function Pixel([int]$x, [int]$y) {
    $bmp = [Drawing.Bitmap]::new(1,1)
    $graphics = [Drawing.Graphics]::FromImage($bmp)
    try { $graphics.CopyFromScreen($x,$y,0,0,$bmp.Size); $bmp.GetPixel(0,0).ToArgb() }
    finally { $graphics.Dispose(); $bmp.Dispose() }
}
function Find-PinButton {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($script:RF.MainWindowHandle)
    $name = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, 'How to pin')
    $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $name)
}
try {
    for ($i = 0; $i -lt 100; $i++) {
        $script:RF.Refresh()
        if ($script:RF.HasExited) { throw 'Path exited during settings startup' }
        if ($script:RF.MainWindowHandle -ne [IntPtr]::Zero) { break }
        Start-Sleep -Milliseconds 150
    }
    if ($script:RF.MainWindowHandle -eq [IntPtr]::Zero) { throw 'Integration settings window did not appear' }
    Focus-RF
    $button = $null
    for ($i = 0; $i -lt 30 -and !$button; $i++) {
        $button = Find-PinButton
        if (!$button) { Start-Sleep -Milliseconds 100 }
    }
    if (!$button) { throw 'How to pin control is missing from the Integration settings accessibility tree' }
    $r = $button.Current.BoundingRectangle
    if ($r.IsEmpty -or $r.Width -lt 25) { throw 'Pin help does not have a visible hit target' }
    $x = [int]($r.Right - 6)
    $y = [int]($r.Y + $r.Height / 2)
    $win = Get-RFRect
    [void][U]::SetCursorPos($win.L + 3, $win.T + 3)
    Start-Sleep -Milliseconds 150
    $rest = Pixel $x $y
    [void][U]::SetCursorPos($x,$y)
    Start-Sleep -Milliseconds 150
    if ((Pixel $x $y) -eq $rest) { throw 'Pin help button did not visibly change on hover' }
    Shot-Screen (Join-Path $Screenshots 'path-pin-hover.png')

    [void][U]::SetCursorPos($win.L + 3, $win.T + 3)
    $focused = $false
    for ($i = 0; $i -lt 60; $i++) {
        if ([System.Windows.Automation.AutomationElement]::FocusedElement.Current.Name -eq 'How to pin') {
            $focused = $true
            break
        }
        Send-Keys '{TAB}' 40
    }
    if (!$focused) { throw 'Tab did not reach Path pin help' }
    $centerX = [int](($win.L + $win.R)/2)
    $centerY = [int](($win.T + $win.B)/2)
    $pixels = foreach ($dy in -65,-40,-10,20,45,65) { Pixel $centerX ($centerY + $dy) }
    Send-Keys '{ENTER}' 250
    $changed = $false
    for ($i = 0; $i -lt $pixels.Count; $i++) {
        if ((Pixel $centerX ($centerY + @(-65,-40,-10,20,45,65)[$i])) -ne $pixels[$i]) { $changed = $true }
    }
    if (!$changed) { throw 'Enter on Pin help did not open the guidance' }
    Shot-Screen (Join-Path $Screenshots 'path-pin-guide.png')
    Send-Keys '{ESC}'
    if ($script:RF.HasExited) { throw 'Escape closed the application instead of the guidance' }
    Write-Host 'Integration settings: visible hover, Tab, Enter and Escape passed.'
} finally { Stop-RF }
