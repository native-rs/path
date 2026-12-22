# Windows CI only. Open the actual packed EXE, capture its own window, then cancel.
# This intentionally tests what a person will see, in addition to the silent installer test.
param([Parameter(Mandatory)][string]$Setup, [Parameter(Mandatory)][string]$Version, [string]$OldVersion)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Disposable GitHub-hosted desktop only' }
if (-not ('PathInstallerWindow' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class PathInstallerWindow {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr hwnd,int id);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern IntPtr SendMessageTimeout(IntPtr hwnd,uint msg,IntPtr wp,IntPtr lp,uint flags,uint timeout,out IntPtr result);
    public static string Text(IntPtr hwnd,int id) { var h=GetDlgItem(hwnd,id); if(h==IntPtr.Zero)return ""; var buf=Marshal.AllocHGlobal(4096);
        try { IntPtr result; if(SendMessageTimeout(h,0x000D,(IntPtr)2048,buf,2,2000,out result)==IntPtr.Zero)return ""; return Marshal.PtrToStringUni(buf,result.ToInt32()); }
        finally { Marshal.FreeHGlobal(buf); } }
    public static int Check(IntPtr h) { IntPtr result; if(h==IntPtr.Zero||SendMessageTimeout(h,0xF0,IntPtr.Zero,IntPtr.Zero,2,2000,out result)==IntPtr.Zero)return -1; return result.ToInt32(); }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd,out Rect r);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd,IntPtr hdc,uint flags);
    public static bool Click(IntPtr hwnd) { IntPtr r; return SendMessageTimeout(hwnd,0xF5,IntPtr.Zero,IntPtr.Zero,2,2000,out r)!=IntPtr.Zero; }
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hwnd,uint msg,IntPtr w,IntPtr l);
    [StructLayout(LayoutKind.Sequential)] struct HighContrast { public uint Size, Flags; public IntPtr Scheme; }
    [DllImport("user32.dll",CharSet=CharSet.Unicode,SetLastError=true)] [return:MarshalAs(UnmanagedType.Bool)] static extern bool SystemParametersInfo(uint action,uint size,ref HighContrast value,uint flags);
    // Match canonical SDK: when contrast is unknown, defer to system frame preferences.
    public static bool UseSystemFrame() { var hc=new HighContrast(); hc.Size=(uint)Marshal.SizeOf(typeof(HighContrast)); return !SystemParametersInfo(0x42,hc.Size,ref hc,0) || (hc.Flags & 1u)!=0; }
    [DllImport("dwmapi.dll",EntryPoint="DwmGetWindowAttribute")] public static extern int FrameBounds(IntPtr hwnd,uint attr,out Rect r,uint bytes);
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X,Y; }
    [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(Point pt);
    [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr h,uint flags);
    public static bool OwnsScreenPoint(IntPtr hwnd,int x,int y) { return GetAncestor(WindowFromPoint(new Point { X=x,Y=y }),2)==hwnd; }
    [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr hwnd,uint attr,out int value,uint bytes);
}
'@
}
Add-Type -AssemblyName System.Drawing
$imgDir = Join-Path $env:RUNNER_TEMP 'path-setup-screenshots'
$null = New-Item -Path $imgDir -ItemType Directory -Force
$stage = if ($OldVersion) { 'upgrade' } else { 'fresh' }
$heading = if ($OldVersion) { 'Обновить Path?' } else { 'Установить Path?' }
$shownVersion = if ($OldVersion) { "$OldVersion → $Version" } else { $Version }
$Setup = (Resolve-Path -LiteralPath $Setup).Path
if ($env:GITHUB_REPOSITORY -cne 'native-rs/path' -or
    [IO.Path]::GetFileName($Setup) -cne "Path-Rebuilt-Preview-Setup-$Version.exe") { throw 'Expected the packaged full Path installer' }
$p = Start-Process -FilePath $Setup -PassThru
try {
    for ($i=0; $i -lt 200; $i++) {
        $p.Refresh()
        if ($p.HasExited) { throw "Setup exited before opening: $($p.ExitCode)" }
        $h = $p.MainWindowHandle
        if ($h -ne [IntPtr]::Zero -and [PathInstallerWindow]::Text($h,111) -eq $heading) { break }
        Start-Sleep -Milliseconds 100
    }
    if ($h -eq [IntPtr]::Zero -or [PathInstallerWindow]::Text($h,111) -ne $heading -or
        [PathInstallerWindow]::Text($h,121) -ne $shownVersion) { throw "Expected visible Path $stage $shownVersion, not a generic wizard" }
    $cb = [PathInstallerWindow]::GetDlgItem($h,101)
    if ($cb -eq [IntPtr]::Zero -or [PathInstallerWindow]::Check($cb) -ne 0) { throw 'Launch must be offered but unchecked' }
    $launchText = if ($OldVersion) { 'Открыть после обновления' } else { 'Открыть после установки' }
    if ([PathInstallerWindow]::Text($h,101) -cne $launchText) { throw 'Incorrect launch option label' }
    # Toggle the real check control and return to opt-out before cancel. No app is launched.
    if (![PathInstallerWindow]::Click($cb) -or [PathInstallerWindow]::Check($cb) -ne 1 -or
        ![PathInstallerWindow]::Click($cb) -or [PathInstallerWindow]::Check($cb) -ne 0) { throw 'Launch checkbox is not operable' }
    [int]$corner = -1
    $hr = [PathInstallerWindow]::DwmGetWindowAttribute($h,33,[ref]$corner,4)
    # SDK 67d01a27 native-window-chrome: the Path role is 8 DIP / DWMWCP_ROUND (2),
    # not DWMWCP_ROUNDSMALL (3). High or unknown contrast must defer to Windows.
    $systemFrame = [PathInstallerWindow]::UseSystemFrame()
    $expectedCorner = if ($systemFrame) { 0 } else { 2 }
    if ($hr -eq 0 -and $corner -eq $expectedCorner) {
        $cornerEvidence = if ($systemFrame) { 'DWM reports system preference (high/unknown contrast)' } else { 'DWM reports Path rounded preference (2)' }
    }
    elseif ($hr -eq -2147024809 -and (Get-CimInstance Win32_OperatingSystem).ProductType -ne 1) {
        $cornerEvidence = 'DWM does not expose a corner preference on this server'
    } else { throw "Unexpected DWM corner preference: hr=$hr value=$corner expected=$expectedCorner (system frame=$systemFrame)" }
    $r = New-Object PathInstallerWindow+Rect
    if (![PathInstallerWindow]::GetWindowRect($h,[ref]$r)) { throw 'No bounds for the setup window' }
    $w=$r.Right-$r.Left; $height=$r.Bottom-$r.Top
    if ($w -lt 300 -or $height -lt 160 -or $w -gt 3000 -or $height -gt 1600) { throw 'Invalid installer window dimensions' }
    # GetWindowRect includes invisible sizing margins. PrintWindow writes only in
    # parts of that rectangle, leaving unpainted black pixels in a fresh bitmap.
    # Take the actual desktop frame, not a crop guessed from a nominal 8-pixel border.
    $fr = New-Object PathInstallerWindow+Rect
    $hrBounds=[PathInstallerWindow]::FrameBounds($h,9,[ref]$fr,16)
    if ($hrBounds -ne 0) { throw "No composed DWM frame bounds: $hrBounds" }
    $fw=$fr.Right-$fr.Left; $fh=$fr.Bottom-$fr.Top
    if ($fw -lt 300 -or $fh -lt 160 -or $fw -gt $w -or $fh -gt $height) { throw "Invalid DWM/GetWindowRect bounds: ${fw}x${fh} vs ${w}x${height}" }
    $centerX=$fr.Left+[int]($fw/2); $centerY=$fr.Top+[int]($fh/2)
    if(![PathInstallerWindow]::OwnsScreenPoint($h,$centerX,$centerY)){throw 'Installer is not actually on top at capture point'}
    $bitmap=[Drawing.Bitmap]::new($fw,$fh)
    $graphics=[Drawing.Graphics]::FromImage($bitmap)
    try{
       $graphics.CopyFromScreen($fr.Left,$fr.Top,0,0,$bitmap.Size,[Drawing.CopyPixelOperation]::SourceCopy)
       $colors=[Collections.Generic.HashSet[int]]::new()
       for($y=0;$y -lt $fh;$y+=4){for($x=0;$x -lt $fw;$x+=4){$null=$colors.Add($bitmap.GetPixel($x,$y).ToArgb())}}
       if($colors.Count -lt 5){throw 'Composited installer screenshot was blank'}
       $bitmap.Save((Join-Path $imgDir "$stage-$Version.png"),[Drawing.Imaging.ImageFormat]::Png)
       $midX=[int]($fw/2);$midY=[int]($fh/2)
       $toRgb={param($x,$y) $c=$bitmap.GetPixel($x,$y); '{0:x2}{1:x2}{2:x2}' -f $c.R,$c.G,$c.B}
       $left=@(0..10|ForEach-Object {& $toRgb $_ $midY})
       $right=@(0..10|ForEach-Object {& $toRgb ($fw-1-$_) $midY})
       $bottom=@(0..10|ForEach-Object {& $toRgb $midX ($fh-1-$_)})
       $insets=@(($fr.Left-$r.Left),($fr.Top-$r.Top),($r.Right-$fr.Right),($r.Bottom-$fr.Bottom))
       Write-Host "Composited UI: window ${w}x${height}; DWM ${fw}x${fh}; insets=$($insets -join ','); center-edge RGB left=$($left -join ',') right=$($right -join ',') bottom=$($bottom -join ',')"
       # In the standard light interior, do not accept a four-pixel solid black
       # band inside the visible frame. Allow one system contrast line and never
       # impose this rule on the user's high-contrast frame.
       if(!$systemFrame){
         foreach($edge in @('left','right','bottom')){
           $colorsAtEdge=Get-Variable -Name $edge -ValueOnly
           if(($colorsAtEdge[1..4] -join ',') -ceq '000000,000000,000000,000000' -and [Convert]::ToInt32($colorsAtEdge[10].Substring(0,2),16) -gt 120){throw "Black border inside the actual composed frame: $edge"}
         }
       }
    }finally{$graphics.Dispose();$bitmap.Dispose()}
    # Close only this exact installer. Do not send mouse/keyboard events to the desktop.
    if (![PathInstallerWindow]::PostMessage($h,0x10,[IntPtr]::Zero,[IntPtr]::Zero)) { throw 'Could not cancel setup' }
    if (!$p.WaitForExit(6000) -or $p.ExitCode -ne 0) { throw 'Closing the setup unexpectedly failed' }
    Write-Host "Actual installer: $heading $shownVersion; launch unchecked, $cornerEvidence, composited $fw x $fh. Rendered Win11 corners require a Win11 desktop."
} finally {
    if (!$p.HasExited) { $p.Kill(); $p.WaitForExit() }
    $p.Dispose()
}
