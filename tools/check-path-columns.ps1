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
    [StructLayout(LayoutKind.Sequential)] private struct IconInfo {
        public int IsIcon;
        public uint XHot, YHot;
        public IntPtr Mask, Color;
    }
    [StructLayout(LayoutKind.Sequential)] private struct Bitmap {
        public int Type, Width, Height, RowBytes;
        public ushort Planes, BitsPerPixel;
        public IntPtr Bits;
    }
    [DllImport("user32.dll")] private static extern IntPtr LoadImageW(IntPtr instance, IntPtr name, uint type, int width, int height, uint flags);
    [DllImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool GetCursorInfo(ref Cursor cursor);
    [DllImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool GetIconInfo(IntPtr cursor, out IconInfo info);
    [DllImport("gdi32.dll")] private static extern int GetObjectW(IntPtr bitmap, int size, out Bitmap value);
    [DllImport("gdi32.dll")] private static extern int GetBitmapBits(IntPtr bitmap, int size, [Out] byte[] bits);
    [DllImport("gdi32.dll")] private static extern int DeleteObject(IntPtr bitmap);

    // Match the exact GPUI Windows cursor loader: IMAGE_CURSOR, IDC_SIZEWE,
    // LR_DEFAULTSIZE | LR_SHARED. A different handle can still be the same
    // cursor image, so also compare the complete masked glyph and hotspot.
    private static readonly IntPtr Resize = LoadImageW(IntPtr.Zero, new IntPtr(32644), 2, 0, 0, 0x8040);
    public static Cursor ReadCursor() {
        var c = new Cursor { Size = Marshal.SizeOf<Cursor>() };
        return GetCursorInfo(ref c) ? c : default;
    }
    public static string Describe(Cursor c) =>
        $"({c.X},{c.Y}) flags={c.Flags} handle=0x{c.Handle.ToInt64():X} reference=0x{Resize.ToInt64():X}";

    // CURSOR_SUPPRESSED (0x2) is not CURSOR_SHOWING (0x1) or hidden (0).
    // Only the system's explicit suppressed status at our actual target is
    // unobservable. Other invalid/visible-wrong samples remain failures.
    public static bool IsSuppressedAt(Cursor c, int x, int y) =>
        c.Flags == 2 && c.X == x && c.Y == y;

    public static bool IsResizeCursorAt(Cursor c, int x, int y) {
        if (c.Flags != 1 || c.X != x || c.Y != y || c.Handle == IntPtr.Zero || Resize == IntPtr.Zero) return false;
        if (c.Handle == Resize) return true;
        if (!GetIconInfo(c.Handle, out var actual)) return false;
        try {
            if (!GetIconInfo(Resize, out var expected)) return false;
            try {
                return actual.XHot == expected.XHot && actual.YHot == expected.YHot &&
                    SameBitmap(actual.Mask, expected.Mask) && SameBitmap(actual.Color, expected.Color);
            } finally { Free(expected); }
        } finally { Free(actual); }
    }

    private static void Free(IconInfo info) {
        if (info.Mask != IntPtr.Zero) DeleteObject(info.Mask);
        if (info.Color != IntPtr.Zero) DeleteObject(info.Color);
    }
    private static bool SameBitmap(IntPtr a, IntPtr b) {
        if (a == IntPtr.Zero || b == IntPtr.Zero) return a == b;
        var len = Marshal.SizeOf<Bitmap>();
        if (GetObjectW(a, len, out var aa) != len || GetObjectW(b, len, out var bb) != len ||
            aa.Width != bb.Width || aa.Height != bb.Height || aa.RowBytes != bb.RowBytes ||
            aa.Planes != bb.Planes || aa.BitsPerPixel != bb.BitsPerPixel) return false;
        if (aa.RowBytes <= 0 || aa.RowBytes > 4096 || aa.Height <= 0 || aa.Height > 512) return false;
        var count = aa.RowBytes * aa.Height;
        var x = new byte[count];
        var y = new byte[count];
        if (GetBitmapBits(a, count, x) != count || GetBitmapBits(b, count, y) != count) return false;
        for (int i = 0; i < count; i++) if (x[i] != y[i]) return false;
        return true;
    }
}
'@
$Screenshots = [IO.Path]::GetFullPath($Screenshots)
New-Item -ItemType Directory -Force $Screenshots | Out-Null
$root = Join-Path ([IO.Path]::GetTempPath()) ('path-columns-' + [guid]::NewGuid().ToString('N'))
$fixture = Join-Path $root 'Columns fixture'
New-Item -ItemType Directory -Force $fixture | Out-Null
Set-Content -LiteralPath (Join-Path $fixture 'Fixture.txt') -Value 'test'

function Header([string] $Name, [switch] $WaitForFirstTree) {
    $nameCondition = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, $Name)
    # The first UIA lookup activates AccessKit; a painted folder title is not
    # a guarantee that its first accessibility tree has been delivered.
    $attempts = if ($WaitForFirstTree) { 50 } else { 1 }
    for ($probe = 0; $probe -lt $attempts; $probe++) {
        if ($script:RF.HasExited) { throw 'Path exited while querying the Details header' }
        $seen = @()
        $headerBounds = @()
        try {
            $app = [System.Windows.Automation.AutomationElement]::FromHandle($script:RF.MainWindowHandle)
            foreach ($item in $app.FindAll([System.Windows.Automation.TreeScope]::Descendants, $nameCondition)) {
                $current = $item.Current
                $r = $current.BoundingRectangle
                $seen += "$($current.ControlType.ProgrammaticName), $r, offscreen=$($current.IsOffscreen)"
                if ($current.ControlType -eq [System.Windows.Automation.ControlType]::DataItem -and
                    !$current.IsOffscreen -and !$r.IsEmpty -and $r.Width -gt 40) { $headerBounds += $r }
            }
        } catch [System.Windows.Automation.ElementNotAvailableException] {
            $seen += 'provider still updating'
        }
        if ($headerBounds.Count -eq 1) {
            if ($probe -gt 0) { Write-Host "Details UIA header '$Name' became ready after $probe retries." }
            return $headerBounds[0]
        }
        if ($probe + 1 -lt $attempts) { Start-Sleep -Milliseconds 100 }
    }
    throw "Expected one visible Details header '$Name'; got $($headerBounds.Count). Matching UIA nodes: $seen"
}
function Hover-Screen([double] $X, [double] $Y) {
    if (![U]::SetCursorPos([int]$X, [int]$Y)) { throw "Cannot position the actual pointer at ($X,$Y)" }
    Start-Sleep -Milliseconds 170
}
function Resolve-CursorEvidence([string[]] $Observations) {
    if (!$Observations.Count -or @($Observations | Where-Object { $_ -notin 'horizontal','suppressed' }).Count) {
        return 'failed'
    }
    if ($Observations -contains 'horizontal') { return 'confirmed' }
    'unverified-suppressed'
}
function Marker-Contrast([Windows.Rect] $Header) {
    # Two-DIP strip inside Size's left edge. Ignore the neutral separator at x-1,
    # and compare with blank paper before any text (header label inset = 8 DIP).
    $x = [int][Math]::Ceiling($Header.Left + $script:Scale)
    $y = [int][Math]::Ceiling($Header.Top)
    $w = [int][Math]::Ceiling(6 * $script:Scale)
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
            $name = Header 'Name' -WaitForFirstTree
            $size = Header 'Size'
            if ([Math]::Abs($name.Right - $size.Left) -gt 2 * $script:Scale) { throw 'Name and Size are not adjacent in the fixture' }
            Assert-NoMarker $size 'Idle'
            Shot-Screen (Join-Path $Screenshots "path-columns-$theme-$dpi-idle.png")

            $rx = $name.Right - 4 * $script:Scale
            $y = $name.Y + $name.Height / 2
            $cursorLog = @()
            $cursorObservations = @()
            # Prime GPUI's cache and apply WM_SETCURSOR fully inside the
            # same 8-DIP grip before measuring any cursor sample.
            Hover-Screen ($rx - $script:Scale) $y
            Hover-Screen ($rx + $script:Scale) $y
            foreach ($probe in -1,1,0,1,-1,0) {
                $atX = [int]($rx + $probe * $script:Scale)
                $atY = [int]$y
                Hover-Screen $atX $atY
                $observed = [PathColumnWin]::ReadCursor()
                $cursorLog += [PathColumnWin]::Describe($observed)
                if ([PathColumnWin]::IsResizeCursorAt($observed, $atX, $atY)) {
                    $cursorObservations += 'horizontal'
                } elseif ([PathColumnWin]::IsSuppressedAt($observed, $atX, $atY)) {
                    $cursorObservations += 'suppressed'
                } else {
                    $cursorObservations += 'invalid-or-wrong'
                }
            }
            $cursorEvidence = Resolve-CursorEvidence $cursorObservations
            Write-Host "Name divider $name; cursor probes $cursorLog; evidence=$cursorEvidence"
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
            if ($cursorEvidence -eq 'failed') {
                throw "Name resize/reorder worked, but at least one cursor sample was invalid or showed the wrong cursor: $cursorLog"
            }
            if ($cursorEvidence -eq 'unverified-suppressed') {
                if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
                    throw 'Run this test on a Windows desktop with a visible mouse pointer to verify the resize cursor.'
                }
                Write-Warning "UNVERIFIED resize cursor ($theme, $dpi DPI): Windows marked every probe CURSOR_SUPPRESSED. Width, divider and reorder actions were verified."
            }
            Write-Host "Details columns: $theme at $dpi DPI, Name width $($name.Width) -> $($newName.Width) px, reorder marker contrast $marks, drop and cleanup passed; cursor=$cursorEvidence."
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
