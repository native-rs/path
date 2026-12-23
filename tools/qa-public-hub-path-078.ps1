# Throwaway Server 2025 x64: open released Hub, scan GitHub, click Update all.
$ErrorActionPreference='Stop'
if (!$IsWindows -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_REPOSITORY -cne 'native-rs/path' -or
    $env:GITHUB_REF -cne 'refs/heads/qa/path-078-public-hub-receipt') {throw 'Disposable hosted Windows QA only'}
$native=Join-Path $env:LOCALAPPDATA 'native'
if (Test-Path $native) {throw 'Expected empty profile'}
$work=(New-Item -Type Directory -Path (Join-Path $env:RUNNER_TEMP 'path-hub-smoke')).FullName
$out=(New-Item -Type Directory 'public-hub-evidence').FullName
$arpBase='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
$pathKey="$arpBase\native.Path.Rebuilt.Preview_is1"
$hubKey="$arpBase\native.Hub_is1"
$release=Invoke-RestMethod 'https://api.github.com/repos/native-rs/path/releases/latest' -TimeoutSec 30
if ($release.draft -or $release.prerelease -or $release.tag_name -cne 'v0.3.78') {throw 'Unexpected public Latest; do not install anything.'}
$want='0.3.78'; $baseline='0.3.77'
$name="Path-Rebuilt-Preview-Setup-$want.exe"
$a=@($release.assets|Where-Object name -ceq $name)
$side=@($release.assets|Where-Object name -ceq "$name.sha256")
if ($a.Count -ne 1 -or $side.Count -ne 1 -or $a[0].digest -cnotmatch '^sha256:[0-9a-f]{64}$' -or
    $a[0].state -ne 'uploaded' -or $a[0].size -le 0 -or $a[0].size -ge 536870912) {throw 'Unverified published assets'}
$expected=$a[0].digest.Substring(7)
$sidefile=Join-Path $work "$name.sha256"
Invoke-WebRequest "https://github.com/native-rs/path/releases/download/v$want/$name.sha256" -OutFile $sidefile -TimeoutSec 90 -MaximumRetryCount 2
if ((Get-Content $sidefile -Raw).TrimEnd() -cne "$expected  $name") {throw 'Published sidecar mismatch'}
function Setup([string]$Repo,[string]$Tag,[string]$Asset,[long]$Length,[string]$Hash,[string]$Flags){
 $file=Join-Path $work $Asset
 Invoke-WebRequest "https://github.com/native-rs/$Repo/releases/download/$Tag/$Asset" -OutFile $file -TimeoutSec 120 -MaximumRetryCount 2
 if ((Get-Item $file).Length -ne $Length -or (Get-FileHash $file).Hash -ine $Hash) {throw "Wrong public baseline: $Asset"}
 $p=Start-Process $file -ArgumentList $Flags -PassThru
 try {$null=$p.Handle;if (!$p.WaitForExit(90000) -or $p.ExitCode -ne 0){throw "Setup failed: $Asset"}}finally{$p.Dispose()}
}
# Independently verify the exact bytes at the public download URL.
$publicFile=Join-Path $work $name
Invoke-WebRequest "https://github.com/native-rs/path/releases/download/v$want/$name" -OutFile $publicFile -TimeoutSec 120 -MaximumRetryCount 2
if ((Get-Item $publicFile).Length -ne $a[0].size -or (Get-FileHash $publicFile).Hash -ine $expected) {throw 'Public payload does not match the SHA sidecar and GitHub digest'}
# Parse the pinned native-setup documented footer defensively, never run it to inspect a receipt.
function Read-SdkManifest([string]$File, [bool]$Installed) {
  $bytes=[IO.File]::ReadAllBytes($File)
  if($bytes.Length -lt 53 -or $bytes[0] -ne 0x4D -or $bytes[1] -ne 0x5A -or
      [Convert]::ToHexString([byte[]]$bytes[($bytes.Length-8)..($bytes.Length-1)]) -ne '4E41544956450100'){throw 'Not a native-setup package'}
  $footer=$bytes.Length-52
  $len=[BitConverter]::ToUInt64($bytes,$footer)
  $json=[BitConverter]::ToUInt32($bytes,$footer+8)
  if ($len -gt [uint64]$footer -or $json -eq 0 -or $json -gt 4194304 -or [uint64]$json+$len -ge [uint64]$footer -or (($len -eq 0) -ne $Installed)){throw 'Invalid receipt/payload lengths'}
  $idx=$footer-[int]$len-[int]$json; $js=$footer-[int]$json
  $sha=[Security.Cryptography.SHA256]::Create()
  try {$found=[Convert]::ToHexString($sha.ComputeHash($bytes,$idx,([int]$len+[int]$json)))} finally {$sha.Dispose()}
  if ($found -cne [Convert]::ToHexString([byte[]]$bytes[($footer+12)..($footer+43)])){throw 'Native SDK footer SHA mismatch'}
  $m=[Text.Encoding]::UTF8.GetString($bytes,$js,$json)|ConvertFrom-Json
  if ($m.id -cne 'native.path' -or $m.arp -cne 'native.Path.Rebuilt.Preview_is1' -or
      $m.version -cne '0.3.78' -or $m.exe -cne 'current\Path.exe'){throw 'Wrong installer identity'}
  if ($Installed -and 'current\Path.exe' -notin $m.files){throw 'Installed receipt omits the Path payload'}
  return $m
}
$null=Read-SdkManifest $publicFile $false
Setup 'hub' 'v0.6.14' 'Hub-Setup-0.6.14-x64.exe' 7190300 'c68feae343dc6d381279f12a2d7200580669a47f94325c2743d0ca117d7014e2' '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART'
Setup 'path' 'v0.3.77' 'Path-Rebuilt-Preview-Setup-0.3.77.exe' 36571143 'b0bd72213028fad84d33053f1251c8caaa9619520529937c3760663068dc9195' '/silent'
$base=Get-ItemProperty $pathKey
$hub=Get-ItemProperty $hubKey
$exe=Join-Path $hub.InstallLocation 'Hub.exe'
$pathExe=Join-Path $base.InstallLocation 'current\Path.exe'
$before=(Get-FileHash $pathExe).Hash
if ($base.DisplayVersion -ne $baseline -or $hub.DisplayVersion -ne '0.6.14') {throw 'Unexpected installed baseline'}
$pref=Join-Path $native 'native.hub\catalog.json'
$null=New-Item -Type Directory -Force (Split-Path $pref)
'{"automatic":false,"alphabetical":false,"list":true,"theme":"light"}' | Set-Content $pref -Encoding utf8NoBOM
$start=[Environment]::GetFolderPath('Programs')
$shell=New-Object -ComObject WScript.Shell
$link=@(Get-ChildItem $start -Filter 'Hub.lnk' -File -Recurse)
if ($link.Count -ne 1 -or $shell.CreateShortcut($link[0].FullName).TargetPath -ne $exe) {throw 'Start menu registration mismatch'}
Add-Type -AssemblyName System.Drawing,System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class HubUi {
  [StructLayout(LayoutKind.Sequential)] public struct Point {public int X; public int Y;}
  [StructLayout(LayoutKind.Sequential)] public struct Rect {public int Left; public int Top; public int Right; public int Bottom;}
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hwnd,int cmd);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x,int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags,uint x,uint y,uint data,UIntPtr extra);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hwnd, out Rect r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr hwnd, ref Point p);
}
'@
[void][HubUi]::SetProcessDPIAware()

Start-Process $link[0].FullName
$end=[DateTime]::UtcNow.AddSeconds(35)
do {Start-Sleep -Milliseconds 400; $app=Get-Process Hub -ErrorAction SilentlyContinue|Where-Object {$_.Path -eq $exe -and $_.MainWindowHandle -and $_.MainWindowTitle -eq 'native. / Hub'}}until($app -or [DateTime]::UtcNow -gt $end)
if (!$app) {throw 'Released Hub did not open'}
$h=$app.MainWindowHandle
[void][HubUi]::ShowWindow($h,3); [void]$shell.AppActivate($app.Id); [void][HubUi]::SetForegroundWindow($h)
function Frame {
 $r=New-Object HubUi+Rect; $origin=New-Object HubUi+Point
 if (![HubUi]::GetClientRect($h,[ref]$r) -or ![HubUi]::ClientToScreen($h,[ref]$origin) -or
     $r.Right -ne 1024 -or $r.Bottom -ne 720 -or [HubUi]::GetForegroundWindow() -ne $h){throw 'Unrecognised Hub desktop / client; not clicking'}
 $b=[Drawing.Bitmap]::new($r.Right,$r.Bottom); $g=[Drawing.Graphics]::FromImage($b)
 try {$g.CopyFromScreen($origin.X,$origin.Y,0,0,$b.Size)} finally {$g.Dispose()}
 return $b
}
function Shot([string]$n){$b=Frame;try{$b.Save((Join-Path $out "$n.png"),[Drawing.Imaging.ImageFormat]::Png)}finally{$b.Dispose()}}
# Find the single filled primary command in the Updates heading, only after it becomes enabled;
# excludes title bar, toolbar and product rows. Do not guess on an unknown layout.
function Batch($b) {
 $ys=@()
 for ($y=86;$y -le 178;$y+=2){
    $hits=0
    for ($x=875;$x -le 985;$x+=2){$p=$b.GetPixel($x,$y);if ([Math]::Abs($p.R-46) -le 3 -and [Math]::Abs($p.G-46) -le 3 -and [Math]::Abs($p.B-48) -le 4){$hits++}}
    if ($hits -ge 29){$ys+= $y}
 }
 if ($ys.Count -lt 7 -or $ys[-1]-$ys[0] -gt 38){return $null}
 return [int](($ys[0]+$ys[-1])/2)
}
function Press([int]$x,[int]$y){
 $origin=New-Object HubUi+Point
 if ([HubUi]::GetForegroundWindow() -ne $h -or ![HubUi]::ClientToScreen($h,[ref]$origin)){throw 'Lost foreground before click'}
 [void][HubUi]::SetCursorPos($origin.X+$x,$origin.Y+$y);Start-Sleep -Milliseconds 160
 [HubUi]::mouse_event(2,0,0,0,[UIntPtr]::Zero);[HubUi]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
}
Start-Sleep -Milliseconds 800
$shell.SendKeys('^4');Start-Sleep -Milliseconds 600;Shot '00-updates';$shell.SendKeys('{F5}')
$end=[DateTime]::UtcNow.AddSeconds(140); $y0=$null
do {Start-Sleep -Milliseconds 500;$b=Frame;try{$y0=Batch $b}finally{$b.Dispose()}}until($null -ne $y0 -or [DateTime]::UtcNow -gt $end)
Shot '01-checked-public-feed'
if ($null -eq $y0){throw 'No enabled batch button; see released Hub screenshot'}
Press 938 $y0;Start-Sleep -Milliseconds 750;Shot '02-confirm'
if ([HubUi]::GetForegroundWindow() -ne $h){throw 'Cannot confirm unknown dialog'}
$shell.SendKeys('{ENTER}')
$downloads=Join-Path $native 'native.hub\updates'
$end=[DateTime]::UtcNow.AddSeconds(180);$staged=$false
do {
 Start-Sleep -Milliseconds 180
 if (!$staged -and (Test-Path $downloads)){
  $f=@(Get-ChildItem $downloads -Recurse -Filter $name -File -ErrorAction SilentlyContinue | Where-Object Length -eq $a[0].size)
  if ($f.Count -eq 1){try{$staged=(Get-FileHash $f[0].FullName -ErrorAction Stop).Hash -ieq $expected}catch{}}
 }
 $now=Get-ItemProperty $pathKey -ErrorAction SilentlyContinue
}until(($now -and $now.DisplayVersion -eq $want) -or [DateTime]::UtcNow -gt $end)
Shot '03-after-update'
if (!$now -or $now.DisplayVersion -ne $want -or $base.InstallLocation -ne $now.InstallLocation -or
    !(Test-Path $pathExe) -or (Get-FileHash $pathExe).Hash -eq $before){throw 'Path did not update in place via the released Hub'}
if (!$staged){throw 'Did not independently see the verified staged installer'}
$receipt=Read-SdkManifest (Join-Path $now.InstallLocation 'Uninstall.exe') $true
if ((Get-Item $pathExe).VersionInfo.ProductVersion -cne $want){throw 'Path PE version mismatch'}
$receipt | ConvertTo-Json -Depth 5 | Set-Content (Join-Path $out 'installed-receipt.json')
Start-Sleep -Seconds 2;$shell.SendKeys('{F5}');Start-Sleep -Seconds 45;Shot '04-check-again'
$b=Frame;try {if ($null -ne (Batch $b)){throw 'Path offered again despite the completed update'}} finally {$b.Dispose()}
Write-Host "Released Hub 0.6.14: F5, Update all, confirmation, staged public $name with correct bytes/SHA256, $baseline -> $want in the same directory, installed native-setup receipt v$($receipt.version), second check no duplicate. Windows $([Environment]::OSVersion.Version)."
@{hub='0.6.14';baseline=$baseline;updated=$now.DisplayVersion;hubVerifiedBytes=$a[0].size;sha256=$expected;receiptId=$receipt.id;receiptVersion=$receipt.version;receiptFiles=$receipt.files.Count;os=[Environment]::OSVersion.VersionString}|ConvertTo-Json|Set-Content (Join-Path $out 'result.json')
