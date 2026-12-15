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


# Run the real file view, not Settings. Opening an actual directory leaves Home unselected.
function Find-SidebarItem([string] $Label) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($script:RF.MainWindowHandle)
    $scope = [System.Windows.Automation.TreeScope]::Descendants
    $name = [System.Windows.Automation.AutomationElement]::NameProperty
    $sidebar = $root.FindFirst($scope, [System.Windows.Automation.PropertyCondition]::new($name, 'Sidebar'))
    if ($sidebar) {
        $sidebar.FindFirst($scope, [System.Windows.Automation.PropertyCondition]::new($name, $Label))
    }
}
function Sample-Background([int]$x, [int]$y) {
    $bmp = [Drawing.Bitmap]::new(9,3)
    $graphics = [Drawing.Graphics]::FromImage($bmp)
    try {
        $graphics.CopyFromScreen($x - 4,$y - 1,0,0,$bmp.Size)
        $values = @(
            foreach ($px in 0..8) {
                foreach ($py in 0..2) {
                    $c = $bmp.GetPixel($px,$py)
                    [int](($c.R + $c.G + $c.B) / 3)
                }
            }
        )
        ($values | Sort-Object)[13]
    } finally { $graphics.Dispose(); $bmp.Dispose() }
}
function Test-SidebarHover([string] $Label, [string] $Theme) {
    $row = $null
    for ($i = 0; $i -lt 50 -and !$row; $i++) {
        $row = Find-SidebarItem $Label
        if (!$row) { Start-Sleep -Milliseconds 100 }
    }
    if (!$row -or !$row.Current.IsEnabled -or $row.Current.IsOffscreen) {
        throw "$Theme sidebar: the $Label row was not available onscreen and enabled"
    }
    $r = $row.Current.BoundingRectangle
    if ($r.IsEmpty -or $r.Width -lt 95 -or $r.Height -lt 15) {
        throw "$Theme sidebar: invalid $Label row bounds $r"
    }
    # Empty background, right of either short label and left of the folding chevron.
    $x = [int]($r.X + $r.Width * 0.65)
    $y = [int]($r.Y + $r.Height / 2)
    $win = Get-RFRect
    [void][U]::SetCursorPos($win.L + 3, $win.T + 3)
    Start-Sleep -Milliseconds 180
    $rest = Sample-Background $x $y
    if (($Theme -eq 'light' -and $rest -lt 160) -or ($Theme -eq 'dark' -and $rest -gt 120)) {
        throw "$Theme sidebar: unexpected background level $rest for $Label"
    }
    [void][U]::SetCursorPos($x,$y)
    $dir = if ($Theme -eq 'light') { -1 } else { 1 }
    $underPointer = $rest
    for ($i = 0; $i -lt 20; $i++) {
        Start-Sleep -Milliseconds 50
        $underPointer = Sample-Background $x $y
        if ((($underPointer - $rest) * $dir) -ge 5) { break }
    }
    if ((($underPointer - $rest) * $dir) -lt 5) {
        # The old almost-identical fill could change one channel by 1. That is not a visible pass.
        Shot-Screen (Join-Path $Screenshots "path-sidebar-$Theme-${Label}-no-hover.png")
        throw "$Theme sidebar: no visible $Label hover ($rest -> $underPointer)"
    }
    Shot-Screen (Join-Path $Screenshots "path-sidebar-$Theme-${Label}-hover.png")
    [void][U]::SetCursorPos($win.L + 3, $win.T + 3)
    $left = $underPointer
    for ($i = 0; $i -lt 20; $i++) {
        Start-Sleep -Milliseconds 50
        $left = Sample-Background $x $y
        if ([Math]::Abs($left - $rest) -le 2) { break }
    }
    if ([Math]::Abs($left - $rest) -gt 2) {
        throw "$Theme sidebar: $Label fill did not clear on mouse leave ($rest -> $underPointer -> $left)"
    }
    Write-Host "Sidebar $Label ($Theme): $rest -> $underPointer -> $left"
}
$folder = Join-Path $profile 'Sidebar hover fixture'
New-Item -ItemType Directory $folder | Out-Null
foreach ($theme in 'light','dark') {
    $viewProfile = Join-Path $profile $theme
    New-Item -ItemType Directory $viewProfile | Out-Null
    $fresh = @"
language = "en"
theme = "$theme"
backdrop = "solid"
auto_update = false
catch_explorer_windows = false
run_in_background = false
dock_enabled = false
directlook_enabled = false
name_index = false
quick_setup_closed = true
sidebar_rail = false
sidebar_tree = false
sidebar_folded = []
"@
    $fresh | Set-Content -LiteralPath (Join-Path $viewProfile 'settings.toml') -Encoding utf8NoBOM
    $script:RF = Start-Process -FilePath $Binary -ArgumentList ('"' + $folder + '"') -Environment @{
        PATH_CONFIG_DIR = $viewProfile
        RUSTYFILES_MULTI_INSTANCE = '1'
        RUSTYFILES_NO_INDEX = '1'
    } -PassThru
    try {
        for ($i = 0; $i -lt 100; $i++) {
            $script:RF.Refresh()
            if ($script:RF.HasExited) { throw "Path exited while opening sidebar fixture ($theme)" }
            if ($script:RF.MainWindowHandle -ne [IntPtr]::Zero -and
                $script:RF.MainWindowTitle -like 'Sidebar hover fixture*') { break }
            Start-Sleep -Milliseconds 150
        }
        if ($script:RF.MainWindowHandle -eq [IntPtr]::Zero -or
            $script:RF.MainWindowTitle -notlike 'Sidebar hover fixture*') {
            throw "Could not open the actual folder for the $theme sidebar smoke"
        }
        Focus-RF
        Test-SidebarHover 'Home' $theme
        Test-SidebarHover 'Pinned' $theme
        if (!$script:RF.CloseMainWindow() -or !$script:RF.WaitForExit(7000)) {
            throw "Path did not close normally after the $theme sidebar smoke"
        }
    } finally {
        if (!$script:RF.HasExited) { Stop-RF }
        $script:RF.Dispose()
        $script:RF = $null
    }
}
Write-Host 'Sidebar: visible hover and mouse-leave restore passed for Home and Pinned in light and dark.'
