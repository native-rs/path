# Captures the main window of a process to a PNG (used for visual checks during development).
# Use -ProcessId to capture a specific Path instance when several builds are open.
[CmdletBinding(DefaultParameterSetName='ByName')]
param(
    [Parameter(ParameterSetName='ByName',Position=0)] [string]$ProcessName = "Path",
    [Parameter(Position=1)] [string]$Out = "shot.png",
    [Parameter(Position=2)] [int]$WaitMs = 0,
    [Parameter(Mandatory,ParameterSetName='ById')] [int]$ProcessId
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class W {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
"@
[W]::SetProcessDPIAware() | Out-Null
if ($WaitMs -gt 0) { Start-Sleep -Milliseconds $WaitMs }
$p = if ($PSCmdlet.ParameterSetName -eq 'ById') {
    Get-Process -Id $ProcessId -ErrorAction Stop
} else {
    $windows = @(Get-Process -Name $ProcessName -ErrorAction Stop | Where-Object { $_.MainWindowHandle -ne 0 })
    if ($windows.Count -gt 1) { throw "Several $ProcessName windows are open. Specify -ProcessId." }
    $windows | Select-Object -First 1
}
if (!$p -or $p.MainWindowHandle -eq [IntPtr]::Zero) { throw 'The target process has no main window.' }
$h = $p.MainWindowHandle
$r = New-Object W+RECT
if (![W]::GetWindowRect($h, [ref]$r)) { throw "Cannot read window bounds for process $($p.Id)." }
$w = $r.R - $r.L; $hh = $r.B - $r.T
if ($w -le 0 -or $hh -le 0) { throw "Window of process $($p.Id) has no drawable area." }
$bmp = New-Object System.Drawing.Bitmap $w, $hh
$g = [System.Drawing.Graphics]::FromImage($bmp)
$hdc = $g.GetHdc()
# PW_RENDERFULLCONTENT = 2 (needed for DirectComposition content)
try {
    try {
        if (![W]::PrintWindow($h, $hdc, 2)) { throw "PrintWindow failed for process $($p.Id)." }
    } finally { $g.ReleaseHdc($hdc) }
    $bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
} finally {
    $g.Dispose()
    $bmp.Dispose()
}
"$w x $hh -> $Out"
