param(
    [Parameter(Mandatory)] [string] $Binary,
    [Parameter(Mandatory)] [string] $Screenshots,
    [ValidateRange(0, 480)] [int] $ExpectedDpi = 0,
    [switch] $DisposableWindowsDesktop
)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -and !$DisposableWindowsDesktop) {
    throw 'Use an interactive, disposable Windows desktop.'
}
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationTypes, UIAutomationClient
. "$PSScriptRoot/ui.ps1"
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class PathColumnWin {
    [StructLayout(LayoutKind.Sequential)] public struct Cursor {
        public int Size, Flags; public IntPtr Handle; public int X, Y;
    }
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern IntPtr LoadCursorW(IntPtr instance, IntPtr name);
    [DllImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)]
    public static extern bool GetCursorInfo(ref Cursor cursor);
    public static bool IsResizeCursor() {
        var c = new Cursor { Size = Marshal.SizeOf<Cursor>() };
        return GetCursorInfo(ref c) && c.Handle != IntPtr.Zero &&
            c.Handle == LoadCursorW(IntPtr.Zero, new IntPtr(32644)); // IDC_SIZEWE
    }
}
'@
$Screenshots = [IO.Path]::GetFullPath($Screenshots)
New-Item -ItemType Directory -Force $Screenshots | Out-Null
$root = Join-Path ([IO.Path]::GetTempPath()) ('path-columns-' + [guid]::NewGuid().ToString('N'))
$fixture = Join-Path $root 'Columns fixture'
New-Item -ItemType Directory -Force $fixture | Out-Null
Set-Content -LiteralPath (Join-Path $fixture 'Fixture.txt') -Value 'test'

function Header([string] $Name) {
    $app = [System.Windows.Automation.AutomationElement]::FromHandle($script:RF.MainWindowHandle)
    $nameCondition = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, $Name)
    foreach ($item in $app.FindAll([System.Windows.Automation.TreeScope]::Descendants, $nameCondition)) {
        $current = $item.Current
        $r = $current.BoundingRectangle
        if ($current.ControlType -eq [System.Windows.Automation.ControlType]::DataItem -and
            !$current.IsOffscreen -and !$r.IsEmpty -and $r.Width -gt 40) { return $r }
    }
    throw "Details header '$Name' was not accessible"
}
function Hover-Screen([double] $X, [double] $Y) {
    [void][U]::SetCursorPos([int]$X, [int]$Y)
    Start-Sleep -Milliseconds 170
}
function Marker-Contrast([Windows.Rect] $Header) {
    # Two-DIP strip inside Size's left edge. Ignore the neutral separator at x-1,
    # and compare with blank paper inside the same (right-aligned) header.
    $x = [int][Math]::Ceiling($Header.Left + $script:Scale)
    $y = [int][Math]::Ceiling($Header.Top)
    $w = [int][Math]::Ceiling(9 * $script:Scale)
    $h = [int][Math]::Floor($Header.Height)
    $bmp = [Drawing.Bitmap]::new($w,$h)
    $g = [Drawing.Graphics]::FromImage($bmp)
    try {
        $g.CopyFromScreen($x,$y,0,0,$bmp.Size)
        $contrast = foreach ($p in 0.10,0.50,0.90) {
            $row = [int][Math]::Floor($h * $p)
            $bg = $bmp.GetPixel($w - 1,$row)
            $max = 0
            for ($n = 0; $n -le [int][Math]::Ceiling(3 * $script:Scale); $n++) {
                $c = $bmp.GetPixel($n,$row)
                $d = ([Math]::Abs($bg.R-$c.R) + [Math]::Abs($bg.G-$c.G) + [Math]::Abs($bg.B-$c.B)) / 3
                if ($d -gt $max) { $max = $d }
            }
            $max
        }
        $contrast
    } finally { $g.Dispose(); $bmp.Dispose() }
}
function Assert-NoMarker([Windows.Rect] $Header, [string] $Stage) {
    $contrast = @(Marker-Contrast $Header)
    if (($contrast | Measure-Object -Maximum).Maximum -gt 24) {
        throw "${Stage}: stray marker next to Name ($contrast)"
    }
}

try {
    foreach ($theme in 'light','dark') {
        $profile = Join-Path $root $theme
        New-Item -ItemType Directory $profile | Out-Null
        @"
language = "en"
theme = "$theme"
backdrop = "solid"
accent_color = "#F7630C"
default_view = "details"
adaptive_offered = true
sidebar_open = false
preview_open = false
auto_update = false
catch_explorer_windows = false
run_in_background = false
dock_enabled = false
directlook_enabled = false
name_index = false
quick_setup_closed = true
[columns]
name_width = 240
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
                if ($script:RF.HasExited) { throw 'Path exited during Details startup' }
                if ($script:RF.MainWindowHandle -ne [IntPtr]::Zero -and
                    $script:RF.MainWindowTitle -like 'Columns fixture*') { break }
                Start-Sleep -Milliseconds 150
            }
            if ($script:RF.MainWindowTitle -notlike 'Columns fixture*') { throw 'Path did not open the fixture folder' }
            $dpi = [PathColumnWin]::GetDpiForWindow($script:RF.MainWindowHandle)
            if (!$dpi -or ($ExpectedDpi -and $dpi -ne $ExpectedDpi)) {
                throw "Desktop DPI was $dpi, expected $ExpectedDpi (0 accepts the actual DPI)"
            }
            $script:Scale = $dpi / 96.0
            Focus-RF
            $win = Get-RFRect
            Hover-Screen ($win.L + 3) ($win.T + 3)
            $name = Header 'Name'
            $size = Header 'Size'
            if ([Math]::Abs($name.Right - $size.Left) -gt 2 * $script:Scale) { throw 'Name and Size are not adjacent in the fixture' }
            Assert-NoMarker $size 'Idle'
            Shot-Screen (Join-Path $Screenshots "path-columns-$theme-$dpi-idle.png")

            $rx = $name.Right - 4 * $script:Scale
            $y = $name.Y + $name.Height / 2
            Hover-Screen $rx $y
            if (![PathColumnWin]::IsResizeCursor()) { throw 'Name divider no longer advertises horizontal resize' }
            Assert-NoMarker (Header 'Size') 'Resize hover'
            [U]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero)
            try {
                Hover-Screen ($rx + 12 * $script:Scale) $y
                Hover-Screen ($rx + 34 * $script:Scale) $y
                $grown = Header 'Name'
                if (($grown.Width - $name.Width) -lt 17 * $script:Scale) { throw 'Name column did not grow during drag' }
                Assert-NoMarker (Header 'Size') 'Resize drag'
                Shot-Screen (Join-Path $Screenshots "path-columns-$theme-$dpi-resize.png")
            } finally { [U]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero) }
            Hover-Screen ($win.L + 3) ($win.T + 3)
            $newName = Header 'Name'
            if (($newName.Width - $name.Width) -lt 17 * $script:Scale) { throw 'Name width was not retained after releasing the divider' }
            $size = Header 'Size'
            Assert-NoMarker $size 'After resize'

            $date = Header 'Date modified'
            $sx = $date.X + [Math]::Min(26 * $script:Scale, $date.Width * 0.4)
            $targetX = $size.X + $size.Width / 2
            Hover-Screen $sx $y
            [U]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero)
            try {
                Hover-Screen ($sx - 13 * $script:Scale) $y
                Hover-Screen $targetX $y
                $marks = @(Marker-Contrast (Header 'Size'))
                if ($marks[1] -lt 45 -or $marks[0] -gt 24 -or $marks[2] -gt 24) {
                    throw "Column reorder should show one short straight marker, not a curled border ($marks)"
                }
                Shot-Screen (Join-Path $Screenshots "path-columns-$theme-$dpi-reorder.png")
            } finally { [U]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero) }
            Hover-Screen ($win.L + 3) ($win.T + 3)
            if ((Header 'Date modified').Left -ge (Header 'Size').Left) { throw 'Dropping a column on Size did not reorder it' }
            Assert-NoMarker (Header 'Date modified') 'After reorder'
            Write-Host "Details columns: $theme at $dpi DPI, straight inactive divider, real resize and distinct reorder passed."
        } catch {
            if (!$script:RF.HasExited -and $script:RF.MainWindowHandle -ne [IntPtr]::Zero) {
                try { Shot-Screen (Join-Path $Screenshots "path-columns-$theme-failure.png") } catch { }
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
