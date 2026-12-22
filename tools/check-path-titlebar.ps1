param(
    [Parameter(Mandatory)] [string] $Binary,
    [Parameter(Mandatory)] [string] $Screenshots,
    [ValidateRange(0, 480)] [int] $ExpectedDpi = 0,
    [switch] $LegacyBaseline,
    [switch] $DisposableWindowsDesktop
)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -and !$DisposableWindowsDesktop) {
    throw 'Use an interactive, disposable Windows desktop; the test drives the real mouse and keyboard.'
}
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationTypes, UIAutomationClient
. "$PSScriptRoot/ui.ps1"
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class PathTitlebarWin {
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int L, T, R, B; }
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr window);
    [DllImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)]
    public static extern bool GetClientRect(IntPtr window, out Rect bounds);
    [DllImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)]
    public static extern bool ClientToScreen(IntPtr window, ref Point point);
}
'@
$Screenshots = [IO.Path]::GetFullPath($Screenshots)
New-Item -ItemType Directory -Force $Screenshots | Out-Null
$root = Join-Path ([IO.Path]::GetTempPath()) ('path-titlebar-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $root | Out-Null
$fixture = Join-Path $root 'Titlebar fixture'
New-Item -ItemType Directory $fixture | Out-Null

function Find-TitlebarButton([string] $Name) {
    $app = [System.Windows.Automation.AutomationElement]::FromHandle($script:RF.MainWindowHandle)
    $nameCondition = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, $Name)
    $win = Get-RFRect
    foreach ($item in $app.FindAll([System.Windows.Automation.TreeScope]::Descendants, $nameCondition)) {
        $current = $item.Current
        $r = $current.BoundingRectangle
        if ($current.ControlType -eq [System.Windows.Automation.ControlType]::Button -and
            $current.IsEnabled -and !$current.IsOffscreen -and !$r.IsEmpty -and
            $r.Top -ge ($win.T - 1) -and $r.Top -lt ($win.T + 34 * $script:Scale)) {
            $r
        }
    }
}

function Pixels([int] $X, [int] $Y, [int] $Width, [int] $Height) {
    $bmp = [Drawing.Bitmap]::new($Width, $Height)
    $g = [Drawing.Graphics]::FromImage($bmp)
    try { $g.CopyFromScreen($X, $Y, 0, 0, $bmp.Size); $bmp }
    catch { $bmp.Dispose(); throw }
    finally { $g.Dispose() }
}

# Read visible ink around a button's center. A titlebar that reports aligned hit
# boxes but paints the plus low will still fail. Median luma ignores antialias noise.
function Glyph-Row([double] $X, [double] $Y) {
    $rad = [int][Math]::Ceiling(9 * $script:Scale)
    $top = [int][Math]::Floor($Y) - $rad
    $bmp = Pixels ([int][Math]::Floor($X) - $rad) $top (2 * $rad + 1) (2 * $rad + 1)
    try {
        $samples = @(foreach ($py in 0..($bmp.Height - 1)) {
            foreach ($px in 0..($bmp.Width - 1)) {
                $c = $bmp.GetPixel($px, $py)
                [int](($c.R + $c.G + $c.B) / 3)
            }
        })
        $background = ($samples | Sort-Object)[[int][Math]::Floor($samples.Count / 2)]
        $rows = @(for ($py = 0; $py -lt $bmp.Height; $py++) {
            for ($px = 0; $px -lt $bmp.Width; $px++) {
                if ([Math]::Abs($samples[$py * $bmp.Width + $px] - $background) -ge 28) {
                    $py
                    break
                }
            }
        })
        if ($rows.Count -eq 0) { throw "No visible glyph at ($X,$Y)" }
        $top + ($rows[0] + $rows[-1]) / 2
    } finally { $bmp.Dispose() }
}

function Compare-Pixels([Drawing.Bitmap] $Before, [Drawing.Bitmap] $After) {
    $changed = 0
    for ($y = 0; $y -lt $Before.Height; $y++) {
        for ($x = 0; $x -lt $Before.Width; $x++) {
            $a = $Before.GetPixel($x, $y)
            $b = $After.GetPixel($x, $y)
            if (([Math]::Abs($a.R - $b.R) + [Math]::Abs($a.G - $b.G) + [Math]::Abs($a.B - $b.B)) -ge 54) {
                $changed++
            }
        }
    }
    $changed / ($Before.Width * $Before.Height)
}

function Click-Button([Windows.Rect] $Rect) {
    $win = Get-RFRect
    Click-At ([int]($Rect.X + $Rect.Width / 2 - $win.L)) ([int]($Rect.Y + $Rect.Height / 2 - $win.T))
}

function Wait-TabButtons([int] $Count) {
    $buttons = @()
    for ($i = 0; $i -lt 50; $i++) {
        $buttons = @(Find-TitlebarButton 'Close tab')
        if ($buttons.Count -eq $Count) { return $buttons }
        Start-Sleep -Milliseconds 100
    }
    throw "Expected $Count visible tab close buttons; saw $($buttons.Count)"
}

$states = foreach ($theme in 'light','dark') {
    foreach ($compact in $false,$true) { @{ Theme = $theme; Compact = $compact } }
}
if ($LegacyBaseline) { $states = @($states[0]) }

try {
    foreach ($state in $states) {
        $label = "$($state.Theme)-$(if ($state.Compact) {'compact'} else {'standard'})"
        $profile = Join-Path $root $label
        New-Item -ItemType Directory $profile | Out-Null
        @"
language = "en"
theme = "$($state.Theme)"
backdrop = "solid"
compact_window = $($state.Compact.ToString().ToLowerInvariant())
tab_close_buttons = true
auto_update = false
catch_explorer_windows = false
run_in_background = false
dock_enabled = false
directlook_enabled = false
name_index = false
quick_setup_closed = true
"@ | Set-Content -LiteralPath (Join-Path $profile 'settings.toml') -Encoding utf8NoBOM
        $script:RF = Start-Process -FilePath $Binary -ArgumentList ('"' + $fixture + '"') -Environment @{
            PATH_CONFIG_DIR = $profile
            RUSTYFILES_CONFIG_DIR = $profile
            RUSTYFILES_MULTI_INSTANCE = '1'
            RUSTYFILES_NO_INDEX = '1'
        } -PassThru
        try {
            for ($i = 0; $i -lt 120; $i++) {
                $script:RF.Refresh()
                if ($script:RF.HasExited) { throw 'Path exited during titlebar startup' }
                if ($script:RF.MainWindowHandle -ne [IntPtr]::Zero -and
                    $script:RF.MainWindowTitle -like 'Titlebar fixture*') { break }
                Start-Sleep -Milliseconds 150
            }
            if ($script:RF.MainWindowTitle -notlike 'Titlebar fixture*') { throw 'Path did not open the fixture folder' }
            $dpi = [PathTitlebarWin]::GetDpiForWindow($script:RF.MainWindowHandle)
            if (!$dpi -or ($ExpectedDpi -and $dpi -ne $ExpectedDpi)) {
                throw "Desktop DPI was $dpi, expected $ExpectedDpi (0 accepts the actual DPI)"
            }
            $script:Scale = $dpi / 96.0
            Focus-RF
            $win = Get-RFRect
            [void][U]::SetCursorPos($win.L + 3, $win.T + 3)
            Start-Sleep -Milliseconds 180
            # A painted window/title can precede its AccessKit provider's first
            # tree. The first UIA query activates that provider; wait for its
            # next frames without relaxing exact controls or geometry.
            for ($probe = 0; $probe -lt 50; $probe++) {
                if ($script:RF.HasExited) { throw 'Path exited while waiting for the titlebar UIA tree' }
                try {
                    $menu = @(Find-TitlebarButton 'Tab actions')
                    $plus = @(Find-TitlebarButton 'New tab')
                    if ($menu.Count -eq 1 -and $plus.Count -eq 1) { break }
                } catch [System.Windows.Automation.ElementNotAvailableException] {
                    $menu = @()
                    $plus = @()
                }
                Start-Sleep -Milliseconds 100
            }
            if ($menu.Count -ne 1 -or $plus.Count -ne 1) {
                $windowNode = [System.Windows.Automation.AutomationElement]::FromHandle($script:RF.MainWindowHandle)
                $near = @(foreach ($e in $windowNode.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)) {
                    $cur = $e.Current
                    if ($cur.Name -in 'Tab actions','New tab','Home','Close tab') {
                        "$($cur.Name): $($cur.ControlType.ProgrammaticName), $($cur.BoundingRectangle), offscreen=$($cur.IsOffscreen)"
                    }
                })
                throw "Expected exactly one visible Tab actions and New tab button; saw $($menu.Count)/$($plus.Count). Window top $($win.T); matching nodes: $near"
            }
            if ($probe -gt 0) { Write-Host "Titlebar UIA tree became ready after $probe retries." }
            $menu, $plus = $menu[0], $plus[0]
            $axis = $menu.Y + $menu.Height / 2
            $plusY = $plus.Y + $plus.Height / 2
            $p = Glyph-Row ($plus.X + $plus.Width / 2) $plusY
            $m = Glyph-Row ($menu.X + $menu.Width / 2) $axis

            if ($LegacyBaseline) {
                if (($plusY - $axis) -lt 4 * $script:Scale -or ($p - $m) -lt 4 * $script:Scale) {
                    throw "Published baseline did not reproduce the low +: hit $axis/$plusY; pixels $m/$p"
                }
                Shot-Screen (Join-Path $Screenshots "path-titlebar-negative-$dpi.png")
                Write-Host "Published baseline, $dpi DPI: + lower by $($plusY - $axis) px (hit target), $($p - $m) px (glyph)."
                continue
            }
            $homeButtons = @(Find-TitlebarButton 'Home')
            if ($homeButtons.Count -ne 1) { throw 'Expected one Home/Path button on the titlebar' }
            $homeY = $homeButtons[0].Y + $homeButtons[0].Height / 2
            $close = @(Wait-TabButtons 1)[0]
            $closeY = $close.Y + $close.Height / 2
            $c = Glyph-Row ($close.X + $close.Width / 2) $closeY
            if ([Math]::Abs($plusY - $axis) -gt 1.5 -or [Math]::Abs($closeY - $axis) -gt 1.5 -or
                [Math]::Abs($homeY - $axis) -gt 1.5) {
                throw "Titlebar hit centers not aligned: Path=$homeY, Tab actions=$axis, +=$plusY, tab close=$closeY"
            }
            if ([Math]::Abs($p - $m) -gt 2 -or [Math]::Abs($c - $m) -gt 2) {
                throw "Painted titlebar glyphs not aligned: Tab actions=$m, +=$p, tab close=$c"
            }

            # Assert the real band height/axis rather than merely moving all buttons
            # together. The library uses one 1-DIP border below its content.
            $client = [PathTitlebarWin+Rect]::new()
            $origin = [PathTitlebarWin+Point]::new()
            if (![PathTitlebarWin]::GetClientRect($script:RF.MainWindowHandle, [ref]$client) -or
                ![PathTitlebarWin]::ClientToScreen($script:RF.MainWindowHandle, [ref]$origin)) {
                throw 'Could not locate the Path client rectangle'
            }
            $band = if ($state.Compact) { 32 } else { 44 }
            if ([Math]::Abs(($axis - $origin.Y) - ($band - 1) * $script:Scale / 2) -gt 2) {
                throw "Unexpected titlebar axis $($axis - $origin.Y) for $band DIP at $dpi DPI"
            }
            # The pinned gpui-component 0.9 frame puts three 34-DIP caption buttons
            # flush right. These controls have no UIA label, hence read real glyphs.
            $right = $origin.X + $client.R
            $caption = @(foreach ($inset in 17,51,85) { Glyph-Row ($right - $inset * $script:Scale) $axis })
            foreach ($cy in $caption) {
                if ([Math]::Abs($cy - $m) -gt 2.5) { throw "Caption glyph at $cy is off the titlebar axis $m" }
            }
            Shot-Screen (Join-Path $Screenshots "path-titlebar-$label-$dpi.png")

            Click-Button $plus
            $newClose = @(Wait-TabButtons 2 | Sort-Object X)[-1]
            Click-Button $newClose
            $null = Wait-TabButtons 1

            # Verify opening the Tab actions menu changes the pixels below that
            # button, then Esc restores them. Works for either popup compositor.
            $sampleX = [int]($menu.X + 2 * $script:Scale)
            $sampleY = [int]($axis + 30 * $script:Scale)
            $w = [int](100 * $script:Scale)
            $h = [int](54 * $script:Scale)
            $rest = Pixels $sampleX $sampleY $w $h
            try {
                Click-Button $menu
                $opened = Pixels $sampleX $sampleY $w $h
                try { $openDelta = Compare-Pixels $rest $opened }
                finally { $opened.Dispose() }
                if ($openDelta -lt 0.10) { throw "Tab actions click did not reveal its menu ($openDelta changed)" }
                Shot-Screen (Join-Path $Screenshots "path-titlebar-$label-$dpi-menu.png")
                Send-Keys '{ESC}' 400
                $closed = Pixels $sampleX $sampleY $w $h
                try { $closeDelta = Compare-Pixels $rest $closed }
                finally { $closed.Dispose() }
                if ($closeDelta -gt ($openDelta / 2)) { throw "Tab actions menu stayed on screen after Esc ($closeDelta changed)" }
            } finally { $rest.Dispose() }
            Write-Host "$label, $dpi DPI: hits actions=$axis +=$plusY tab-x=$closeY; glyphs=$m/$p/$c; caption=$caption; tabs and menu passed."
        } catch {
            if (!$script:RF.HasExited -and $script:RF.MainWindowHandle -ne [IntPtr]::Zero) {
                try { Shot-Screen (Join-Path $Screenshots "path-titlebar-$label-failure.png") } catch { }
            }
            throw
        } finally {
            if (!$script:RF.HasExited) {
                if (!$script:RF.CloseMainWindow() -or !$script:RF.WaitForExit(7000)) {
                    Stop-RF
                    $script:RF.WaitForExit(7000) | Out-Null
                }
            }
            $script:RF.Dispose()
            $script:RF = $null
        }
    }
} finally {
    Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
}
