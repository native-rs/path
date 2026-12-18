#Requires -Version 7.3
param([Parameter(Mandatory)][string]$ArtifactDir,[Parameter(Mandatory)][string]$EvidenceDir)
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_REF -cne 'refs/heads/qa/companions-sdk1-7a365d5' -or
    $env:GITHUB_EVENT_NAME -cne 'push' -or ![Environment]::UserInteractive) {
    throw 'Only the disposable hosted interactive QA desktop may receive input.'
}
if (@(Get-Process -Name 'Path','Hub','Peek','Find','Disk' -ErrorAction SilentlyContinue).Count) {
    throw 'The target apps are not isolated.'
}
$root = [IO.Path]::GetFullPath($env:RUNNER_TEMP)
$bin = [IO.Path]::GetFullPath($ArtifactDir)
$evidence = [IO.Path]::GetFullPath($EvidenceDir)
if (($bin -ine (Join-Path $root 'native-sdk1-7a365d5-replay-bin')) -or
    ($evidence -ine (Join-Path $root 'native-sdk1-7a365d5-replay-evidence'))) { throw 'Unexpected test paths.' }
if ((Get-Item -LiteralPath $bin).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Binary folder is redirected.' }
$hashes = Get-Content -LiteralPath (Join-Path $bin 'checksums.json') -Raw | ConvertFrom-Json
foreach ($name in 'Find') {
    $f = Get-Item -LiteralPath (Join-Path $bin "$name.exe")
    if (($f.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        ($f.VersionInfo.ProductName -cne "native. $name") -or
        ($f.VersionInfo.ProductVersion -cne '0.1.1') -or
        ($hashes.Find -cne '509984D039C2843B853433D47B8FEE15EE85E4C2B15B113623F3B02F20738559') -or
        ((Get-FileHash -LiteralPath $f.FullName).Hash -cne $hashes.$name)) { throw "Binary mismatch: $name" }
}
[void](New-Item -Path $evidence -ItemType Directory)
$fixture = (New-Item -Path (Join-Path $evidence 'synthetic') -ItemType Directory).FullName
$config = (New-Item -Path (Join-Path $fixture 'fresh-profile') -ItemType Directory).FullName
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class NativeQA7a {
 [StructLayout(LayoutKind.Sequential)] public struct Point { public int X,Y; }
 [StructLayout(LayoutKind.Sequential)] public struct Rect { public int L,T,R,B; }
 [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
 [DllImport("user32.dll")] public static extern UInt32 GetDpiForWindow(IntPtr hwnd);
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
 [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hwnd, out Rect rect);
 [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr hwnd, ref Point point);
 [DllImport("user32.dll")] public static extern UInt32 GetWindowThreadProcessId(IntPtr hwnd, out UInt32 pid);
 [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr hwnd, UInt32 flags);
 [DllImport("user32.dll")] public static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")] public static extern void mouse_event(uint flags,uint x,uint y,uint data,IntPtr extra);
}
'@
[void][NativeQA7a]::SetProcessDPIAware()
$records = [Collections.Generic.List[object]]::new()
function Foreground($P,[switch]$Child) {
    $P.Refresh()
    if ($P.HasExited -or !$P.MainWindowHandle) { throw 'Expected application window not present.' }
    $h = $P.MainWindowHandle
    $active = [NativeQA7a]::GetForegroundWindow()
    if ($Child) {
        $id = [uint32]0
        [void][NativeQA7a]::GetWindowThreadProcessId($active,[ref]$id)
        if ($id -ne $P.Id) { throw 'Focused dialog is not owned by the test app. Input refused.' }
    } elseif ($active -ne $h) {
        [void][NativeQA7a]::SetForegroundWindow($h)
        Start-Sleep -Milliseconds 250
        if ([NativeQA7a]::GetForegroundWindow() -ne $h) { throw 'Test window is not foreground. Input refused.' }
    }
    return $h
}
function Geometry($P) {
    $h = Foreground $P
    $r = [NativeQA7a+Rect]::new()
    $origin = [NativeQA7a+Point]::new()
    if (![NativeQA7a]::GetClientRect($h,[ref]$r) -or ![NativeQA7a]::ClientToScreen($h,[ref]$origin)) { throw 'Cannot measure window.' }
    $dpi = [NativeQA7a]::GetDpiForWindow($h)
    if (!$dpi) { throw 'Unknown window DPI.' }
    $fit = [System.Windows.Forms.Screen]::FromHandle($h).Bounds
    if ($r.R -le 0 -or $r.B -le 0 -or !$fit.Contains($origin.X,$origin.Y) -or
        !$fit.Contains($origin.X+$r.R-1,$origin.Y+$r.B-1)) { throw 'Window screenshot does not fit on screen.' }
    [pscustomobject]@{ x=$origin.X; y=$origin.Y; w=$r.R; h=$r.B; dpi=$dpi; scale=($dpi/96.0) }
}
function Capture($P,[string]$Label) {
    $g = Geometry $P
    $bmp = [Drawing.Bitmap]::new($g.w,$g.h)
    $ctx = [Drawing.Graphics]::FromImage($bmp)
    $file = Join-Path $evidence "$Label.png"
    try {
        $ctx.CopyFromScreen($g.x,$g.y,0,0,$bmp.Size)
        $bmp.Save($file,[Drawing.Imaging.ImageFormat]::Png)
        $records.Add([ordered]@{ phase=$Label; pid=$P.Id; w=$g.w; h=$g.h; dpi=$g.dpi; png=(Get-Item -LiteralPath $file).Name })
    } finally { $ctx.Dispose(); $bmp.Dispose() }
    return $file
}
function Keys($P,[string]$Text,[switch]$Child) {
    [void](Foreground $P -Child:$Child)
    [Windows.Forms.SendKeys]::SendWait($Text)
    Start-Sleep -Milliseconds 350
}
function CopyRow($P) {
    $g = Geometry $P
    # Path line 12+8, frame 40, address 48, first row 32; position near the end of row.
    $atX = $g.x + $g.w - [int](75*$g.scale)
    $atY = $g.y + [int](124*$g.scale)
    if (![NativeQA7a]::SetCursorPos($atX,$atY)) { throw 'Cursor placement failed.' }
    [void](Foreground $P)
    [NativeQA7a]::mouse_event(2,0,0,0,[IntPtr]::Zero)
    [NativeQA7a]::mouse_event(4,0,0,0,[IntPtr]::Zero)
    Start-Sleep -Milliseconds 200
    [void][NativeQA7a]::SetCursorPos($g.x+[int](15*$g.scale),$g.y+[int](15*$g.scale))
    return [Windows.Forms.Clipboard]::GetText()
}
function Await-Window($P) {
    for ($i=0; $i -lt 100; $i++) {
        $P.Refresh()
        if ($P.HasExited) { throw "Window process exited $($P.ExitCode)." }
        if ($P.MainWindowHandle -ne [IntPtr]::Zero -and $P.Responding) { return }
        Start-Sleep -Milliseconds 140
    }
    throw 'Timed out before responding HWND.'
}
function Start-App([string]$Name,[string]$FixturePath) {
    if (!$FixturePath.StartsWith($fixture+[IO.Path]::DirectorySeparatorChar,[StringComparison]::OrdinalIgnoreCase)) { throw 'Non-test fixture path.' }
    return Start-Process -FilePath (Join-Path $bin "$Name.exe") -PassThru -ArgumentList ('"'+$FixturePath+'"') -Environment @{LOCALAPPDATA=$config;APPDATA=$config}
}
function Finish($P) {
    if (!$P.HasExited) {
        [void]$P.CloseMainWindow()
        if (!$P.WaitForExit(6000)) { $P.Kill(); [void]$P.WaitForExit(3000) }
    }
    $P.Dispose()
}
$findFolder = (New-Item -Path (Join-Path $fixture 'find') -ItemType Directory).FullName
$one = Join-Path $findFolder 'tokenalpha.txt'
$two = Join-Path $findFolder 'tokenbeta.txt'
[IO.File]::WriteAllText($one,'first result')
[IO.File]::WriteAllText($two,'second result')
function Focus-Query($P) {
    $g = Geometry $P
    [void][NativeQA7a]::SetCursorPos($g.x+[int](300*$g.scale),$g.y+[int](64*$g.scale))
    [void](Foreground $P)
    [NativeQA7a]::mouse_event(2,0,0,0,[IntPtr]::Zero)
    [NativeQA7a]::mouse_event(4,0,0,0,[IntPtr]::Zero)
    Start-Sleep -Milliseconds 250
}
function Focus-Ink([string]$File, $G) {
    $bmp = [Drawing.Bitmap]::new($File)
    try { return $bmp.GetPixel([int](300*$G.scale), [int](48*$G.scale)).R }
    finally { $bmp.Dispose() }
}
$p = Start-App 'Find' $findFolder
try {
    Await-Window $p
    Start-Sleep -Milliseconds 800
    Keys $p 'tokenalpha'
    Keys $p '{ENTER}'
    [void](Capture $p 'Find-first-query')
    [Windows.Forms.Clipboard]::SetText('sentinel-find')
    if ((CopyRow $p) -cne $one) { throw 'First query did not copy the original matching path.' }
    Focus-Query $p
    Keys $p '^a'
    Keys $p 'tokenbeta'
    $edited = Capture $p 'Find-edited'
    $g = Geometry $p
    $inkEdited = Focus-Ink $edited $g
    if ($inkEdited -gt 100) { throw "Editing field focus not visible; edge pixel: $inkEdited." }
    [Windows.Forms.Clipboard]::SetText('sentinel-edited')
    if ((CopyRow $p) -cne 'sentinel-edited') { throw 'Old result was still actionable.' }
    $after = Capture $p 'Find-after-empty-probe'
    $inkAfter = Focus-Ink $after $g
    Focus-Query $p
    $beforeEnter = Capture $p 'Find-refocused-before-enter'
    $inkRefocused = Focus-Ink $beforeEnter $g
    $records.Add([ordered]@{ phase='focus-oracle'; editing=$inkEdited; after_empty_probe=$inkAfter; refocused=$inkRefocused })
    if ($inkRefocused -gt 100 -or [Math]::Abs([int]$inkEdited-[int]$inkRefocused) -gt 12) {
        throw "Find input refocus not proved before Enter; edge pixel: $inkRefocused."
    }
    Keys $p '{ENTER}'
    $matched = $false
    for ($attempt=0; $attempt -lt 12 -and !$matched; $attempt++) {
        $matched = (CopyRow $p) -ceq $two
        if (!$matched) { Start-Sleep -Milliseconds 200 }
    }
    [void](Capture $p 'Find-second-query')
    if (!$matched) { throw 'With verified editor focus, Enter did not return the expected new path.' }
    Keys $p '{ESC}'
    if (!$p.WaitForExit(6000)) { throw 'Esc did not close the standalone app.' }
    $records.Add([ordered]@{ phase='Find'; result='PASS' })
} catch {
    $records.Add([ordered]@{ phase='Find'; result='FAIL'; error=$_.Exception.Message; at=$_.ScriptStackTrace })
    throw
} finally {
    Finish $p
    [ordered]@{
        checked_source='7a365d5ad72e2fc135bed79558aee6ca6ac938ae'
        artifact_build=50241916701
        windows=[Environment]::OSVersion.Version.ToString()
        checks=$records
    } | ConvertTo-Json -Depth 7 | Set-Content -LiteralPath (Join-Path $evidence 'find-replay.json') -Encoding utf8NoBOM
}
