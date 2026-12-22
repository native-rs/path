#Requires -Version 7.3
param([Parameter(Mandatory)][string]$ArtifactDir,[Parameter(Mandatory)][string]$EvidenceDir,[Parameter(Mandatory)][ValidatePattern('^[0-9a-f]{64}$')][string]$ExpectedHash)
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_REF -cne 'refs/heads/qa/companion-013-runtime-surface' -or
    $env:GITHUB_EVENT_NAME -cne 'push' -or ![Environment]::UserInteractive) {
    throw 'Only the disposable hosted interactive QA desktop may receive input.'
}
if (@(Get-Process -Name 'Path','Hub','Shell','Peek','Find','Disk' -ErrorAction SilentlyContinue).Count) {
    throw 'The target apps are not isolated.'
}
$root = [IO.Path]::GetFullPath($env:RUNNER_TEMP)
$bin = [IO.Path]::GetFullPath($ArtifactDir)
$evidence = [IO.Path]::GetFullPath($EvidenceDir)
if (($bin -ine (Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\native\apps\disk')) -or
    ($evidence -ine (Join-Path $root 'disk-progress-evidence'))) { throw 'Unexpected test paths.' }
if ((Get-Item -LiteralPath $bin).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Binary folder is redirected.' }

foreach ($name in 'Disk') {
    $f = Get-Item -LiteralPath (Join-Path $bin "$name.exe")
    if (($f.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        ($f.VersionInfo.ProductName -cne "native. $name") -or
        ($f.VersionInfo.ProductVersion -cne '0.1.3') -or
        ((Get-FileHash -LiteralPath $f.FullName).Hash -cne $ExpectedHash.ToUpperInvariant())) { throw "Binary mismatch: $name" }
}
[void](New-Item -Path $evidence -ItemType Directory)
$fixture = (New-Item -Path (Join-Path $evidence 'synthetic') -ItemType Directory).FullName
$config = (New-Item -Path (Join-Path $fixture 'fresh-profile') -ItemType Directory).FullName
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class DiskProgressQA {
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
[void][DiskProgressQA]::SetProcessDPIAware()
$records = [Collections.Generic.List[object]]::new()
function Foreground($P,[switch]$Child) {
    $P.Refresh()
    if ($P.HasExited -or !$P.MainWindowHandle) { throw 'Expected application window not present.' }
    $h = $P.MainWindowHandle
    $active = [DiskProgressQA]::GetForegroundWindow()
    if ($Child) {
        $id = [uint32]0
        [void][DiskProgressQA]::GetWindowThreadProcessId($active,[ref]$id)
        if ($id -ne $P.Id) { throw 'Focused dialog is not owned by the test app. Input refused.' }
    } elseif ($active -ne $h) {
        [void][DiskProgressQA]::SetForegroundWindow($h)
        Start-Sleep -Milliseconds 250
        if ([DiskProgressQA]::GetForegroundWindow() -ne $h) { throw 'Test window is not foreground. Input refused.' }
    }
    return $h
}
function Geometry($P) {
    $h = Foreground $P
    $r = [DiskProgressQA+Rect]::new()
    $origin = [DiskProgressQA+Point]::new()
    if (![DiskProgressQA]::GetClientRect($h,[ref]$r) -or ![DiskProgressQA]::ClientToScreen($h,[ref]$origin)) { throw 'Cannot measure window.' }
    $dpi = [DiskProgressQA]::GetDpiForWindow($h)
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
    if (![DiskProgressQA]::SetCursorPos($atX,$atY)) { throw 'Cursor placement failed.' }
    [void](Foreground $P)
    [DiskProgressQA]::mouse_event(2,0,0,0,[IntPtr]::Zero)
    [DiskProgressQA]::mouse_event(4,0,0,0,[IntPtr]::Zero)
    Start-Sleep -Milliseconds 45
    [void][DiskProgressQA]::SetCursorPos($g.x+[int](15*$g.scale),$g.y+[int](15*$g.scale))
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
$tree=(New-Item -ItemType Directory -Path (Join-Path $fixture 'disk')).FullName
$small=(New-Item -ItemType Directory -Path (Join-Path $tree '00-small')).FullName
$big=(New-Item -ItemType Directory -Path (Join-Path $tree 'zz-big')).FullName
[IO.File]::WriteAllBytes((Join-Path $small 'реестр'),[byte[]]@(1,2))
for($n=0;$n -lt 24576;$n++){
  $d=[IO.Directory]::CreateDirectory((Join-Path $big ('d{0:D5}' -f $n)))
  [IO.File]::WriteAllBytes((Join-Path $d.FullName '1'),[byte[]]@(1))
}
function Key-Now($p,$key) {[void](Foreground $p);[Windows.Forms.SendKeys]::SendWait($key)}
function Wait-Row($p,$exact,$deadline) {
  $sw=[Diagnostics.Stopwatch]::StartNew()
  while($sw.Elapsed.TotalMilliseconds -lt $deadline) {
    [Windows.Forms.Clipboard]::SetText('qa-empty')
    if((CopyRow $p) -ceq $exact){return $sw.Elapsed.TotalMilliseconds}
    Start-Sleep -Milliseconds 30
  }
  throw 'Expected visible row was not actionable in time.'
}
$p=Start-App 'Disk' $tree
try {
  Await-Window $p
  [void](Wait-Row $p $big 90000)
  [void](Capture $p 'Disk-final-before-refresh')
  Key-Now $p '{F5}'
  $early=Wait-Row $p $small 6000
  [void](Capture $p 'Disk-after-first-copy')
  $rest=Wait-Row $p $big 90000
  [void](Capture $p 'Disk-final')
  $records.Add([ordered]@{phase='progressive-rows'; result='PASS'; first_visible_copy_ms=$early; wait_after_copy_for_final_ms=$rest; first='00-small'; final='zz-big'})
  Key-Now $p '{F5}'
  Start-Sleep -Milliseconds 40
  Key-Now $p '{ESC}'
  Start-Sleep -Milliseconds 900
  [Windows.Forms.Clipboard]::SetText('cancelled')
  if((CopyRow $p) -cne 'cancelled'){throw 'Old partial/final rows survived cancellation.'}
  [void](Capture $p 'Disk-stopped')
  Key-Now $p '{F5}'
  [void](Wait-Row $p $big 90000)
  Key-Now $p '{ESC}'
  if(!$p.WaitForExit(6000)){throw 'Closing final window failed.'}
  $records.Add([ordered]@{phase='cancel-and-refresh'; result='PASS'})
} catch {
  $records.Add([ordered]@{phase='Disk';result='FAIL';error=$_.Exception.Message;at=$_.ScriptStackTrace});throw
} finally {
  Finish $p
  [ordered]@{checked_source=$env:GITHUB_SHA;run=$env:GITHUB_RUN_ID;os=[Environment]::OSVersion.Version.ToString();checks=$records} | ConvertTo-Json -Depth 7 | Set-Content -LiteralPath (Join-Path $evidence 'disk-progress.json') -Encoding utf8NoBOM
}
