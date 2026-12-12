# Requires PowerShell 7 and an interactive Windows 11 22H2+ desktop.
param([Parameter(Mandatory)][string]$Binary)
$ErrorActionPreference = 'Stop'
if ([Environment]::OSVersion.Version.Build -lt 22621) { throw 'This check requires system backdrop support.' }

Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class PathFrameProbe {
    private delegate bool Visitor(IntPtr window, IntPtr data);
    [StructLayout(LayoutKind.Sequential)] private struct Rect { public int left, top, right, bottom; }
    [DllImport("user32.dll")] private static extern bool EnumWindows(Visitor callback, IntPtr data);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll")] private static extern bool GetWindowRect(IntPtr window, out Rect bounds);
    [DllImport("dwmapi.dll")] private static extern int DwmGetWindowAttribute(IntPtr window, int attribute, out int value, int size);

    public static IntPtr Find(int processId) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((window, data) => {
            GetWindowThreadProcessId(window, out uint pid);
            if (pid != processId || !GetWindowRect(window, out Rect bounds) || bounds.right - bounds.left < 600) return true;
            found = window;
            return false;
        }, IntPtr.Zero);
        return found;
    }
    public static int Read(IntPtr window, int attribute) {
        int hr = DwmGetWindowAttribute(window, attribute, out int value, 4);
        Marshal.ThrowExceptionForHR(hr);
        return value;
    }
}
"@

$tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
$fixture = Join-Path $tempRoot ('Path-frame-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $fixture | Out-Null
try {
    $exe = Join-Path $fixture 'Path.exe'
    Copy-Item -LiteralPath $Binary -Destination $exe
    $cases = @(
        @('solid', 'light', 'false', 1), @('solid', 'dark', 'true', 1),
        @('mica', 'dark', 'false', 2), @('micaalt', 'light', 'false', 4),
        @('acrylic', 'light', 'false', 3), @('mica', 'black', 'false', 1),
        @('glass', 'dark', 'false', 3)
    )
    foreach ($case in $cases) {
        $material, $theme, $clearType, $expected = $case
        $config = Join-Path $fixture "$material-$theme"
        New-Item -ItemType Directory -Path $config | Out-Null
        @("theme = `"$theme`"", "backdrop = `"$material`"", "solid_cleartype = $clearType",
          'quick_setup_closed = true', 'restore_session = false', 'name_index = false') |
            Set-Content -LiteralPath (Join-Path $config 'settings.toml') -Encoding utf8NoBOM
        $vars = @{RUSTYFILES_CONFIG_DIR=$config; RUSTYFILES_INSTANCE=[guid]::NewGuid().ToString('N'); RUSTYFILES_MULTI_INSTANCE='1'; RUSTYFILES_NO_INDEX='1'}
        $process = Start-Process -FilePath $exe -ArgumentList '--new-window' -Environment $vars -WindowStyle Hidden -PassThru
        try {
            $timer = [Diagnostics.Stopwatch]::StartNew()
            do {
                Start-Sleep -Milliseconds 100
                $window = [PathFrameProbe]::Find($process.Id)
            } while ($window -eq [IntPtr]::Zero -and !$process.HasExited -and $timer.Elapsed.TotalSeconds -lt 12)
            if ($window -eq [IntPtr]::Zero) { throw "No Path window for $material/$theme" }
            $expectedDark = $theme -in 'dark','black'
            do {
                Start-Sleep -Milliseconds 150
                $actual = [PathFrameProbe]::Read($window, 38)
                $dark = [PathFrameProbe]::Read($window, 20) -ne 0
            } while (($actual -ne $expected -or $dark -ne $expectedDark) -and $timer.Elapsed.TotalSeconds -lt 12)
            if ($actual -ne $expected -or $dark -ne $expectedDark) { throw "$material/$theme yielded backdrop $actual and dark mode $dark" }
            "$material/$theme (ClearType $clearType) OK"
        } finally {
            if (!$process.HasExited) { $process.Kill(); $process.WaitForExit() }
            $process.Dispose()
        }
    }
} finally {
    $resolved = (Resolve-Path -LiteralPath $fixture).Path
    if ([IO.Path]::GetDirectoryName($resolved) -eq $tempRoot.TrimEnd('\') -and [IO.Path]::GetFileName($resolved) -match '^Path-frame-[a-f0-9]{32}$') {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
