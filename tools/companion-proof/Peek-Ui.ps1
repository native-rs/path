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
if (($bin -ine (Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\native\apps\peek')) -or
    ($evidence -ine (Join-Path $root 'peek-encoding-evidence'))) { throw 'Unexpected test paths.' }
if ((Get-Item -LiteralPath $bin).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Binary folder is redirected.' }

foreach ($name in 'Peek') {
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
public static class PeekEncodingQA {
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
[void][PeekEncodingQA]::SetProcessDPIAware()
$records = [Collections.Generic.List[object]]::new()
function Foreground($P,[switch]$Child) {
    $P.Refresh()
    if ($P.HasExited -or !$P.MainWindowHandle) { throw 'Expected application window not present.' }
    $h = $P.MainWindowHandle
    $active = [PeekEncodingQA]::GetForegroundWindow()
    if ($Child) {
        $id = [uint32]0
        [void][PeekEncodingQA]::GetWindowThreadProcessId($active,[ref]$id)
        if ($id -ne $P.Id) { throw 'Focused dialog is not owned by the test app. Input refused.' }
    } elseif ($active -ne $h) {
        [void][PeekEncodingQA]::SetForegroundWindow($h)
        Start-Sleep -Milliseconds 250
        if ([PeekEncodingQA]::GetForegroundWindow() -ne $h) { throw 'Test window is not foreground. Input refused.' }
    }
    return $h
}
function Geometry($P) {
    $h = Foreground $P
    $r = [PeekEncodingQA+Rect]::new()
    $origin = [PeekEncodingQA+Point]::new()
    if (![PeekEncodingQA]::GetClientRect($h,[ref]$r) -or ![PeekEncodingQA]::ClientToScreen($h,[ref]$origin)) { throw 'Cannot measure window.' }
    $dpi = [PeekEncodingQA]::GetDpiForWindow($h)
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
    if (![PeekEncodingQA]::SetCursorPos($atX,$atY)) { throw 'Cursor placement failed.' }
    [void](Foreground $P)
    [PeekEncodingQA]::mouse_event(2,0,0,0,[IntPtr]::Zero)
    [PeekEncodingQA]::mouse_event(4,0,0,0,[IntPtr]::Zero)
    Start-Sleep -Milliseconds 200
    [void][PeekEncodingQA]::SetCursorPos($g.x+[int](15*$g.scale),$g.y+[int](15*$g.scale))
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
$folder=(New-Item -ItemType Directory -Path (Join-Path $fixture 'text')).FullName
$f=Join-Path $folder 'Журнал.txt'
$sample="ВЕДОМОСТЬ 3471`r`nОстатки сыра 276 кг`r`nТест открытия документа"
function Save-View([string]$name,[byte[]]$bytes) {
  [IO.File]::WriteAllBytes($f,$bytes)
  $p=Start-App 'Peek' $f
  try {
    Await-Window $p
    Start-Sleep -Milliseconds 1000
    $path=Capture $p "Peek-$name"
    $g=Geometry $p
    $bmp=[Drawing.Bitmap]::new($path)
    try{
      # Content only, excluding title, path, status, controls, shadows and mouse cursor.
      $r=[Drawing.Rectangle]::new([int](24*$g.scale),[int](112*$g.scale),$g.w-[int](48*$g.scale),[int](172*$g.scale))
      $crop=$bmp.Clone($r,$bmp.PixelFormat)
      try {$png=Join-Path $evidence "crop-$name.png";$crop.Save($png,[Drawing.Imaging.ImageFormat]::Png)}
      finally {$crop.Dispose()}
      return (Get-FileHash $png).Hash
    } finally { $bmp.Dispose() }
  } finally { Finish $p }
}
try {
  $u8=Save-View utf8 ([Text.Encoding]::UTF8.GetBytes($sample))
  $u8bom=Save-View utf8bom ([byte[]]([Text.Encoding]::UTF8.GetPreamble()+[Text.Encoding]::UTF8.GetBytes($sample)))
  $le=Save-View utf16le ([byte[]]([Text.Encoding]::Unicode.GetPreamble()+[Text.Encoding]::Unicode.GetBytes($sample)))
  $be=Save-View utf16be ([byte[]]([Text.Encoding]::BigEndianUnicode.GetPreamble()+[Text.Encoding]::BigEndianUnicode.GetBytes($sample)))
  $binary=Save-View binary ([byte[]]@(1,0,2,0,3))
  if($u8 -cne $le -or $u8 -cne $be -or $u8 -cne $u8bom){throw 'Visible text area differs between equivalent UTF-8/16 files.'}
  if($u8 -ceq $binary){throw 'No visible text signal vs unsupported binary control.'}
  $records.Add([ordered]@{phase='text-region';result='PASS';utf8=$u8;utf8bom=$u8bom;utf16le=$le;utf16be=$be;binary=$binary})
} finally {
  [ordered]@{source=$env:GITHUB_SHA;run=$env:GITHUB_RUN_ID;checks=$records} | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $evidence 'peek-text.json') -Encoding utf8NoBOM
}
