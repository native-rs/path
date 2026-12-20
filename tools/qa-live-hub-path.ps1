param([ValidateSet('0.6.13','0.6.12')][string]$HubVersion='0.6.13')
$ExpectedPathHash = 'd3f915944980b272aca05be34d0b5159d2db07a31aeedb356dccc80c61dcfe94'
$Live = $true
$Case = 'path'
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_REPOSITORY -cne 'native-rs/path' -or
    $env:GITHUB_REF -cne 'refs/heads/qa/path-076-public-hub-update') { throw 'Disposable hosted GUI QA only.' }
# Verify the real anonymous GitHub feed before any fixture install.
$latest = Invoke-RestMethod 'https://api.github.com/repos/native-rs/path/releases/latest'
if ($latest.tag_name -cne 'v0.3.76' -or $latest.draft -or $latest.prerelease) {
    throw 'Expected a released stable Path 0.3.76 on the actual public feed.'
}
$publicExe = @($latest.assets | Where-Object name -CEQ 'Path-Rebuilt-Preview-Setup-0.3.76.exe')
if ($publicExe.Count -ne 1 -or $publicExe[0].digest -cne "sha256:$ExpectedPathHash") {
    throw 'The real stable release is missing the exact approved installer asset.'
}
# Verify the official checksum sidecar independently of the manifest.
$assetName = 'Path-Rebuilt-Preview-Setup-0.3.76.exe'
$side = @($latest.assets | Where-Object name -CEQ ($assetName + '.sha256'))
if ($side.Count -ne 1 -or $side[0].digest -cne 'sha256:78748c2d38d28e4a715471058bbdb662ba6f4a3641bfe94580be452f3fdcf9c6' -or
    $publicExe[0].size -ne 36562939 -or $publicExe[0].state -ne 'uploaded') {throw 'Expected exact full public asset pair'}
$sideFile=Join-Path $env:RUNNER_TEMP 'path-076-public.sha256'
Invoke-WebRequest -Uri ('https://github.com/native-rs/path/releases/download/v0.3.76/' + $assetName + '.sha256') -OutFile $sideFile
if ((Get-FileHash $sideFile).Hash -ine '78748c2d38d28e4a715471058bbdb662ba6f4a3641bfe94580be452f3fdcf9c6' -or (Get-Content $sideFile -Raw).Trim() -cne "$ExpectedPathHash  $assetName") {throw 'Official sidecar does not attest the approved public EXE'}
$out = (New-Item -ItemType Directory -Force 'hub-gui-evidence').FullName
$work = (New-Item -ItemType Directory (Join-Path $env:RUNNER_TEMP ('hub-gui-'+$Case))).FullName
$uninstall = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
$native = Join-Path $env:LOCALAPPDATA 'native'
if (Test-Path -LiteralPath $native) { throw 'Expected no native profile on the clean hosted runner.' }
function Run-Setup([string]$Exe,[string[]]$Options) {
    $info = [Diagnostics.ProcessStartInfo]::new($Exe)
    $info.UseShellExecute = $false
    foreach ($arg in $Options) { $info.ArgumentList.Add($arg) }
    $p=[Diagnostics.Process]::Start($info)
    try {
        if (!$p.WaitForExit(90000)) { $p.Kill(); throw "Timed out: $Exe" }
        if ($p.ExitCode -ne 0) { throw "Setup exit $($p.ExitCode): $Exe" }
    } finally { $p.Dispose() }
}

function Fetch-Verified($Url,$File,$Sha) {
    Invoke-WebRequest -Uri $Url -OutFile $File
    if ((Get-FileHash -LiteralPath $File).Hash -ine $Sha) { throw "Wrong public fixture at $Url" }
}
$expectedHub = @{
    '0.6.13' = '5314850259431162a42e3fb07b6c4b4890f0005532061ecf609fea65705f80bc'
    '0.6.12' = '6d344fdf4e2a6282259adf38635ceacb6fec0620db46bb1ebff2cefc536f5bc3'
}
$hubSetupName = "Hub-Setup-$HubVersion-x64.exe"
$hubSetup=Join-Path $work $hubSetupName
Fetch-Verified "https://github.com/native-rs/hub/releases/download/v$HubVersion/$hubSetupName" $hubSetup $expectedHub[$HubVersion]
Run-Setup $hubSetup @('/VERYSILENT','/NORESTART','/SUPPRESSMSGBOXES')
$hubKey = Get-ItemProperty -LiteralPath "$uninstall\native.Hub_is1"
$hubExe = Join-Path $hubKey.InstallLocation 'Hub.exe'
if ($hubKey.DisplayVersion -ne $HubVersion -or !(Test-Path $hubExe)) { throw "Expected shipping stable Hub $HubVersion." }
$key="$uninstall\native.Path.Rebuilt.Preview_is1"
if (Test-Path $key) { throw 'Path is already installed in clean runner' }
$prefs=Join-Path $native 'native.hub/catalog.json'
$null=New-Item -ItemType Directory -Force (Split-Path $prefs)
'{"automatic":false,"alphabetical":false,"list":true,"theme":"light"}' | Set-Content -LiteralPath $prefs -Encoding utf8NoBOM
$fixture=Join-Path $work 'Path-Rebuilt-Preview-Setup-0.3.75.exe'
Fetch-Verified 'https://github.com/native-rs/path/releases/download/v0.3.75/Path-Rebuilt-Preview-Setup-0.3.75.exe' $fixture 'cb0da5a6bae1975ab33027473b79d458fcc62f6b949147094796307c125429a3'
$routes = @(
    'Folder\shell\open\command',
    'Folder\shell\explore\command',
    'CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command'
)
function Get-FolderRoutes {
    $result = foreach ($route in $routes) {
        $reg = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Software\Classes\$route")
        try {
            [pscustomobject]@{
                command = if ($reg) { $reg.GetValue('', $null, 'DoNotExpandEnvironmentNames') }
                delegate = if ($reg) { $reg.GetValue('DelegateExecute', $null, 'DoNotExpandEnvironmentNames') }
            }
        } finally { if ($reg) { $reg.Dispose() } }
    }
    $result | ConvertTo-Json -Compress
}

# Both COM classes, in both registry views, must stay untouched without explicit opt-in.
$dialogIds = @('{DC1C5A9C-E88A-4dde-A5A1-60F82A20AEF7}', '{C0B4E2F3-BA21-4773-8DBA-335EC946EB8B}')
function Get-DialogRoutes {
    foreach ($view in 'Registry64', 'Registry32') {
        $base = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', $view)
        try {
            foreach ($id in $dialogIds) {
                $k = $base.OpenSubKey("Software\Classes\CLSID\$id\InprocServer32")
                try {
                    [pscustomobject]@{
                        view = $view
                        id = $id
                        command = if ($k) { $k.GetValue('', $null, 'DoNotExpandEnvironmentNames') }
                        threading = if ($k) { $k.GetValue('ThreadingModel') }
                    }
                } finally { if ($k) { $k.Dispose() } }
            }
        } finally { $base.Dispose() }
    }
}

$oldRoutes=Get-FolderRoutes
$oldDialogs=Get-DialogRoutes | ConvertTo-Json -Compress
Run-Setup $fixture @('/silent')
$arp=Get-ItemProperty -LiteralPath $key
$dir=$arp.InstallLocation
$exe=Join-Path $dir 'current/Path.exe'
if ($arp.DisplayVersion -cne '0.3.75' -or (Get-Item $exe).VersionInfo.ProductVersion -cne '0.3.75') { throw 'Expected installed public Path .75' }
$userSettings=Join-Path $dir 'data/settings.toml'
if (!(Test-Path $userSettings)) {throw 'Missing settings from original package'}
[IO.File]::AppendAllText($userSettings, [Environment]::NewLine+'# keep this setting file across public Hub update'+[Environment]::NewLine, [Text.UTF8Encoding]::new($false))
$settingsHash=(Get-FileHash -LiteralPath $userSettings).Hash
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
    [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr hwnd,uint attr,out int value,uint bytes);
}
'@
}
Add-Type -AssemblyName System.Drawing,System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class HubUi {
  [StructLayout(LayoutKind.Sequential)] public struct Point {public int X; public int Y;}
  [StructLayout(LayoutKind.Sequential)] public struct Rect {public int Left; public int Top; public int Right; public int Bottom;}
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern IntPtr GetShellWindow();
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd,out uint pid);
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
$start=[Environment]::GetFolderPath('Programs')
$link = @(Get-ChildItem -LiteralPath $start -Filter 'Hub.lnk' -File -Recurse)
$shell=New-Object -ComObject WScript.Shell
if ($link.Count -ne 1 -or $shell.CreateShortcut($link[0].FullName).TargetPath -ne $hubExe) { throw 'Unexpected Start menu Hub entry.' }
Start-Process -FilePath $link[0].FullName
$app=$null
$end=[DateTime]::UtcNow.AddSeconds(35)
do {
    Start-Sleep -Milliseconds 500
    $apps=@(Get-Process Hub -ErrorAction SilentlyContinue | Where-Object {
        $_.Path -eq $hubExe -and $_.MainWindowHandle -and $_.MainWindowTitle -eq 'native. / Hub' -and $_.Responding
    })
    if ($apps.Count -eq 1) { $app=$apps[0]; break }
} until([DateTime]::UtcNow -gt $end)
if (!$app) { throw 'Hub did not launch into its actual UI.' }
$hwnd=$app.MainWindowHandle
[void][HubUi]::ShowWindow($hwnd,3)
function Focus-Hub {
    [void]$shell.AppActivate($app.Id); [void][HubUi]::SetForegroundWindow($hwnd)
    Start-Sleep -Milliseconds 400
    if ([HubUi]::GetForegroundWindow() -ne $hwnd) { throw 'Hub is not in the foreground.' }
}
function Screenshot([string]$Name) {
    $r=New-Object HubUi+Rect; $origin=New-Object HubUi+Point
    if (![HubUi]::GetClientRect($hwnd,[ref]$r) -or ![HubUi]::ClientToScreen($hwnd,[ref]$origin) -or $r.Right -lt 400) {
        throw 'Hub client area is not available.'
    }
    $bitmap=[Drawing.Bitmap]::new($r.Right,$r.Bottom)
    $g=[Drawing.Graphics]::FromImage($bitmap)
    try {
        $g.CopyFromScreen($origin.X,$origin.Y,0,0,$bitmap.Size)
        $bitmap.Save((Join-Path $out "$Name.png"),[Drawing.Imaging.ImageFormat]::Png)
    } finally { $g.Dispose(); $bitmap.Dispose() }
}
function Click-Action([int]$X=908,[int]$Y=229) {
    Focus-Hub
    $rect=New-Object HubUi+Rect; $origin=New-Object HubUi+Point
    if (![HubUi]::GetClientRect($hwnd,[ref]$rect) -or ![HubUi]::ClientToScreen($hwnd,[ref]$origin) -or
        $rect.Right -ne 1024 -or $rect.Bottom -ne 720) { throw 'Cannot locate the filtered installed-app row safely.' }
    [void][HubUi]::SetCursorPos($origin.X+$X,$origin.Y+$Y)
    Start-Sleep -Milliseconds 180
    [HubUi]::mouse_event(2,0,0,0,[UIntPtr]::Zero)
    [HubUi]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
}

function Stock {
    $desktop=[HubUi]::GetShellWindow()
    [uint32]$owner=0
    [void][HubUi]::GetWindowThreadProcessId($desktop,[ref]$owner)
    if (!$owner -or (Get-Process -Id $owner).ProcessName -ne 'explorer') { throw 'Expected Explorer on hosted Windows' }
    return "$desktop/$owner"
}
function Hub-Key([string]$Key) {
    if ([HubUi]::GetForegroundWindow() -ne $hwnd) { throw 'Hub lost focus' }
    $shell.SendKeys($Key); Start-Sleep -Milliseconds 600
}
$original=Stock
try {
    Focus-Hub
    if ($Live) { Hub-Key '{F5}' }
    Hub-Key '^f'
    Hub-Key 'native.path'
    Screenshot '00-path-filter'
    if ($Live) {
        Start-Sleep -Seconds 40
        Screenshot '01-path-offered'
        Click-Action
        $downloads=Join-Path $native 'native.hub/updates'
        $end=[DateTime]::UtcNow.AddSeconds(130)
        $staged=$false
        do {
            Start-Sleep -Seconds 1
            $asset=@(Get-ChildItem -LiteralPath $downloads -Recurse -Filter 'Path-Rebuilt-Preview-Setup-0.3.76.exe' -ErrorAction SilentlyContinue)
            if ($asset.Count -eq 1) {
                try { $staged=(Get-FileHash -LiteralPath $asset[0].FullName).Hash -ieq $ExpectedPathHash } catch {}
            }
        } until($staged -or [DateTime]::UtcNow -gt $end)
        if (!$staged) { throw 'Hub did not stage the approved stable Path' }
        Start-Sleep -Seconds 1
        Screenshot '02-path-verified'
        Click-Action
        Start-Sleep -Milliseconds 700
        Screenshot '03-path-confirm'
        Hub-Key '{ENTER}'
        $end=[DateTime]::UtcNow.AddSeconds(20)
        do {
            Start-Sleep -Milliseconds 500
            $wizard=Get-Process -Name 'Path-Rebuilt-Preview-Setup-0.3.76' -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $asset[0].FullName -and $_.MainWindowHandle }
        } until ($wizard -or [DateTime]::UtcNow -gt $end)
        if (!$wizard) { throw 'No verified real Path wizard' }
        [void]$shell.AppActivate($wizard.Id)
        Start-Sleep -Milliseconds 600
        if ([HubUi]::GetForegroundWindow() -ne $wizard.MainWindowHandle) { throw 'Wrong foreground setup.' }
        Screenshot '04-wizard'
        $wh=$wizard.MainWindowHandle
        if ([PathInstallerWindow]::Text($wh,111) -cne 'Обновить Path?' -or [PathInstallerWindow]::Text($wh,121) -cne '0.3.75 → 0.3.76') {throw 'Unexpected upgrade prompt'}
        $btn=[PathInstallerWindow]::GetDlgItem($wh,1)
        if ($btn -eq [IntPtr]::Zero -or ![PathInstallerWindow]::Click($btn)) {throw 'Could not press verified upgrade button in actual interactive setup'}
        $end=[DateTime]::UtcNow.AddSeconds(50)
        do { Start-Sleep -Milliseconds 300; $v=(Get-ItemProperty $key).DisplayVersion } until ($v -ceq '0.3.76' -or [DateTime]::UtcNow -gt $end)
        if ($v -cne '0.3.76') {throw 'Install never completed the upgrade'}
        Start-Sleep -Seconds 1
        Screenshot '05-done'
        if (!$wizard.HasExited) {
            [void][PathInstallerWindow]::PostMessage($wh,0x10,[IntPtr]::Zero,[IntPtr]::Zero)
        }
        if (!$wizard.WaitForExit(10000) -or $wizard.ExitCode) {throw 'Setup did not finish normally'}
    }
    $rows=@(Get-ItemProperty "$uninstall\*" | Where-Object {$_.DisplayName -eq 'Path' -or $_.PSChildName -eq 'native.Path.Rebuilt.Preview_is1'})
    if ($rows.Count -ne 1 -or $rows[0].InstallLocation -cne $dir -or $rows[0].DisplayVersion -cne '0.3.76' -or
        (Get-Item $exe).VersionInfo.ProductVersion -cne '0.3.76' -or (Get-FileHash $userSettings).Hash -cne $settingsHash) {throw 'Path did not update in place with retained settings'}
    if ((Stock) -ne $original -or (Get-FolderRoutes) -cne $oldRoutes -or (Get-DialogRoutes | ConvertTo-Json -Compress) -cne $oldDialogs) {throw 'Stock Windows routes changed'}
    $shortcut=Join-Path $env:APPDATA 'Microsoft/Windows/Start Menu/Programs/native./Path.lnk'
    if (!(Test-Path $shortcut) -or $shell.CreateShortcut($shortcut).TargetPath -ine $exe) {throw 'Path shortcut not retained'}
    Write-Host "Public Hub $HubVersion downloaded exact $ExpectedPathHash, opened confirmed 0.3.75 -> 0.3.76 wizard, upgraded the single prior registration, retained user settings and Windows routes."
    @{hub_version=$HubVersion;tag=$latest.tag_name;asset=$ExpectedPathHash;installed=(Get-Item $exe).VersionInfo.ProductVersion;old='0.3.75';single_arp=$true;settings_preserved=$true;stock_routes_preserved=$true} | ConvertTo-Json | Set-Content (Join-Path $out 'upgraded.json')
    Focus-Hub
    Hub-Key '{F5}'
    Start-Sleep -Seconds 40
    Screenshot '06-updated-card'
    Click-Action
    $end=[DateTime]::UtcNow.AddSeconds(30)
    do {
        Start-Sleep -Milliseconds 400
        $actual=@(Get-Process -Name Path -ErrorAction SilentlyContinue | Where-Object { $_.Path -ieq $exe -and $_.MainWindowHandle -and $_.Responding })
    } until ($actual.Count -eq 1 -or [DateTime]::UtcNow -gt $end)
    if ($actual.Count -ne 1) {throw 'Updated card did not open the actual installed Path'}
    # GPUI creates an HWND before its first frame. Capture the actual Path
    # client area after paint, not the Hub area during Path boot.
    $pathApp=$actual[0]
    [void]$shell.AppActivate($pathApp.Id)
    $pathApp.Refresh()
    $pathHwnd=$pathApp.MainWindowHandle
    [void][HubUi]::SetForegroundWindow($pathHwnd)
    $deadline=[DateTime]::UtcNow.AddSeconds(12)
    $drawn=$false
    do {
        Start-Sleep -Milliseconds 450
        $r=New-Object HubUi+Rect; $origin=New-Object HubUi+Point
        if ([HubUi]::GetForegroundWindow() -ne $pathHwnd -or ![HubUi]::GetClientRect($pathHwnd,[ref]$r) -or
            ![HubUi]::ClientToScreen($pathHwnd,[ref]$origin) -or $r.Right -lt 560 -or $r.Bottom -lt 360) { continue }
        $b=[Drawing.Bitmap]::new($r.Right,$r.Bottom)
        $gfx=[Drawing.Graphics]::FromImage($b)
        try {
            $gfx.CopyFromScreen($origin.X,$origin.Y,0,0,$b.Size)
            $colors=[Collections.Generic.HashSet[int]]::new()
            for ($y=22;$y -lt $r.Bottom-18;$y+=7) {
                for ($x=18;$x -lt $r.Right-18;$x+=7) { [void]$colors.Add($b.GetPixel($x,$y).ToArgb()) }
            }
            if ($colors.Count -ge 30) {
                $b.Save((Join-Path $out '07-opened-installed-path.png'),[Drawing.Imaging.ImageFormat]::Png)
                $drawn=$true
            }
        } finally { $gfx.Dispose(); $b.Dispose() }
    } until ($drawn -or [DateTime]::UtcNow -gt $deadline)
    if (!$drawn) {throw 'Path started but its rendered foreground UI could not be verified'}
    Write-Host "Actual installed foreground Path rendered: PID $($pathApp.Id), HWND $pathHwnd."

    @{public_feed=$latest.html_url;hub_version=$HubVersion;public_installer=$ExpectedPathHash;installed_exe=(Get-FileHash $exe).Hash;from='0.3.75';to='0.3.76';settings_preserved=$true;registered_count=$rows.Count;open_path_pid=$actual[0].Id;foreground_drawn=$drawn;stock_routes_preserved=$true} |
        ConvertTo-Json | Set-Content (Join-Path $out 'proof.json')
} catch {
    Screenshot 'failure'; throw
} finally {
    if (!$app.HasExited) { [void]$app.CloseMainWindow() }
}
