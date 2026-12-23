param(
    [Parameter(Mandatory)] [string] $Setup,
    [Parameter(Mandatory)] [string] $Version,
    [ValidateSet('0.3.71','0.3.72','0.3.73','0.3.74','0.3.75','0.3.76','0.3.77')] [string] $BaselineVersion
)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'This installer test is for a disposable GitHub-hosted Windows desktop.'
}

# Isolate COM types, install roots and retained user data for each real upgrade.
if (!$BaselineVersion) {
    foreach ($old in '0.3.71', '0.3.72', '0.3.73','0.3.74','0.3.75','0.3.76','0.3.77') {
        & (Join-Path $PSHOME 'pwsh.exe') -NoProfile -File $PSCommandPath -Setup $Setup -Version $Version -BaselineVersion $old
        if ($LASTEXITCODE -ne 0) { throw "Path ${old} -> ${Version} failed ($LASTEXITCODE)." }
    }
    return
}

# Read the shortcut's own AppUserModelID, not the target's or Explorer's.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;

public static class PathShortcut {
    [StructLayout(LayoutKind.Sequential)] public struct Key { public Guid fmtid; public uint pid; }
    [StructLayout(LayoutKind.Explicit, Size = 24)] public struct Variant {
        [FieldOffset(0)] public ushort vt;
        [FieldOffset(8)] public IntPtr pointer;
    }
    [ComImport, Guid("886d8eeb-8cf2-4446-8d02-cdba1dbdcf99"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    public interface Store {
        void GetCount(out uint count);
        void GetAt(uint index, out Key key);
        void GetValue(ref Key key, out Variant value);
    }
    [DllImport("ole32.dll")] private static extern int PropVariantClear(ref Variant value);
    public static string AppId(string path, out ushort type) {
        var instance = Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid("00021401-0000-0000-C000-000000000046")));
        try {
            ((IPersistFile)instance).Load(path, 0);
            var key = new Key { fmtid = new Guid("9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3"), pid = 5 };
            Variant value;
            ((Store)instance).GetValue(ref key, out value);
            type = value.vt;
            try {
                if (value.pointer == IntPtr.Zero) return null;
                // native-setup builds its string variant from BSTR. Windows may expose
                // the stored property as BSTR (8) or as the canonical LPWSTR (31).
                return type switch {
                    8 => Marshal.PtrToStringBSTR(value.pointer),
                    31 => Marshal.PtrToStringUni(value.pointer),
                    _ => null
                };
            } finally { PropVariantClear(ref value); }
        } finally { Marshal.FinalReleaseComObject(instance); }
    }
}
'@

function Invoke-Wait([string] $File, [string[]] $Arguments) {
    $p = Start-Process -FilePath $File -ArgumentList $Arguments -PassThru
    try {
        $null = $p.Handle
        if (!$p.WaitForExit(180000)) { $p.Kill(); throw "$File did not finish" }
        if ($p.ExitCode) { throw "$File exited with $($p.ExitCode)" }
    } finally { $p.Dispose() }
}

# The same actual Windows identities as the released full installer and its shortcut.
$dir = Join-Path $env:RUNNER_TEMP "Path Setup Check $BaselineVersion"
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\native.Path.Rebuilt.Preview_is1'
$link = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\native.\Path.lnk'
$exe = Join-Path $dir 'current\Path.exe'
$uninstall = Join-Path $dir 'Uninstall.exe'
$settings = Join-Path $dir 'data\settings.toml'
$expectedId = 'native.Path.Rebuilt.Preview'
$shell = New-Object -ComObject WScript.Shell
function Assert-Link([string] $Stage) {
    if (!(Test-Path -LiteralPath $link)) { throw "${Stage}: no Path Start menu shortcut at '$link'" }
    $target = $shell.CreateShortcut($link).TargetPath
    if ($target -ne $exe) { throw "${Stage}: shortcut targets '$target', expected '$exe'" }
    [UInt16] $type = 0
    $appId = [PathShortcut]::AppId($link, [ref] $type)
    if ($appId -cne $expectedId) {
        throw "${Stage}: shortcut AppUserModelID is '$appId' (VT=$type), expected '$expectedId'"
    }
    Write-Host "${Stage}: verified Start menu shortcut -> '$target', AppUserModelID='$appId' (VT=$type)."
}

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

function Assert-DialogRoutesOn {
    $entries = @(Get-DialogRoutes)
    if ($entries.Count -ne 4) { throw 'Expected two COM classes in both registry views' }
    foreach ($entry in $entries) {
        if (!$entry.command -or [IO.Path]::GetFileName($entry.command) -ne 'path_dialog.dll' -or
            !(Test-Path -LiteralPath $entry.command -PathType Leaf) -or $entry.threading -ne 'Apartment') {
            throw "File dialog registration missing for $($entry.view) $($entry.id)"
        }
    }
}

function Remove-TestPath {
    if (Test-Path -LiteralPath $uninstall) {
        Invoke-Wait $uninstall '/silent'
        for ($i = 0; $i -lt 50 -and (Test-Path -LiteralPath $uninstall); $i++) {
            Start-Sleep -Milliseconds 200
        }
    }
}

# A different app can change just its dispatch value while the command still points
# to Path. On explicit disable or uninstall we must not erase this newer choice.
# Use only a foreign marker, not an executable or a registered COM server.
$choicePath = 'Software\Classes\Folder\shell\open\command'
$choiceMarker = '{E8A68D23-E1CA-4CE5-B94C-5B3BA4E220AB}'
function Read-Choice {
    $k = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($choicePath)
    try {
        if ($k -and $k.GetValueNames() -contains 'DelegateExecute') {
            return [pscustomobject]@{
                Kind = $k.GetValueKind('DelegateExecute')
                Value = $k.GetValue('DelegateExecute', $null, 'DoNotExpandEnvironmentNames')
            }
        }
    } finally { if ($k) { $k.Dispose() } }
}
function Set-TestChoice {
    $k = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($choicePath, $true)
    if (!$k) { throw 'Path did not register the folder command for this test' }
    try {
        $k.SetValue('DelegateExecute', $choiceMarker, [Microsoft.Win32.RegistryValueKind]::ExpandString)
    } finally { $k.Dispose() }
}
function Assert-TestChoice([string]$stage) {
    $v = Read-Choice
    if (!$v -or $v.Kind -ne [Microsoft.Win32.RegistryValueKind]::ExpandString -or $v.Value -cne $choiceMarker) {
        throw "$stage lost or changed a newer owner's folder delegate"
    }
    Write-Host "$stage preserved the newer owner's exact value and registry type."
}
function Clear-TestChoice($original) {
    $v = Read-Choice
    if (!$v -or $v.Value -cne $choiceMarker) { return }
    $k = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($choicePath, $true)
    try {
        if ($null -ne $original) { $k.SetValue('DelegateExecute', $original.Value, $original.Kind) }
        else { $k.DeleteValue('DelegateExecute', $false) }
    } finally { $k.Dispose() }
}

function Get-InstallSnapshot {
    $files = [ordered]@{}
    foreach ($file in @(Get-ChildItem -LiteralPath $dir -File -Recurse -Force | Sort-Object FullName)) {
        $files[[IO.Path]::GetRelativePath($dir,$file.FullName)] = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
    }
    $values = [ordered]@{}
    $rk = Get-Item -LiteralPath $key
    foreach ($entry in @($rk.GetValueNames() | Sort-Object)) { $values[$entry] = $rk.GetValue($entry) }
    [ordered]@{ files=$files; registry=$values; shortcut=(Get-FileHash -LiteralPath $link).Hash; folder_routes=(Get-FolderRoutes); dialogs=(Get-DialogRoutes | ConvertTo-Json -Compress) } | ConvertTo-Json -Depth 8 -Compress
}

function Assert-RollbackOnLockedUninstaller {
    $prior = Get-InstallSnapshot
    $held = [IO.File]::Open($uninstall,[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::Read)
    try {
        $p = Start-Process -FilePath $Setup -ArgumentList '/silent' -PassThru
        try {
            $null = $p.Handle
            if (!$p.WaitForExit(180000)) { $p.Kill(); throw 'Locked candidate timed out' }
            if ($p.ExitCode -eq 0) { throw 'Upgrade succeeded despite locked Uninstall.exe' }
            $rejectedExit = $p.ExitCode
        } finally { $p.Dispose() }
    } finally { $held.Dispose() }
    if ((Get-InstallSnapshot) -cne $prior) { throw 'Rejected upgrade altered the installed tree, settings, ARP, shortcut or route choices' }
    if ((Get-Item -LiteralPath $exe).VersionInfo.ProductVersion -cne $BaselineVersion) { throw 'Path.exe advanced despite failed upgrade' }
    Write-Host "Locked removal tool: setup exited $rejectedExit; payload hashes, registry, shortcut, folder/dialog choices and Path $BaselineVersion unchanged. Retrying exact same installer."
}

# Exercise the candidate from the precise on-disk executable and arguments used by
# preview_update::launch(). No live release/feed is altered. Click its real update
# button; do not silently substitute the Hub's /silent flow for Path's own flow.
function Invoke-CachedUpdate([string] $Cached, [string] $ExpectedHeading) {
    $p = Start-Process -FilePath $Cached -ArgumentList "`"/DIR=$dir`"",'/NORESTART' -PassThru
    try {
        $h = [IntPtr]::Zero
        for ($i=0; $i -lt 200; $i++) {
            $p.Refresh()
            if ($p.HasExited) { throw 'Cached installer exited before displaying the update' }
            $h = $p.MainWindowHandle
            if ($h -ne [IntPtr]::Zero -and [PathInstallerWindow]::Text($h,111) -ceq 'Обновить Path?') { break }
            Start-Sleep -Milliseconds 100
        }
        if ([PathInstallerWindow]::Text($h,121) -cne "$BaselineVersion → $Version" -or
            ![PathInstallerWindow]::Click([PathInstallerWindow]::GetDlgItem($h,1))) { throw 'Incorrect update window or action' }
        for ($i=0; $i -lt 1800; $i++) {
            if ($p.HasExited) { throw 'Cached installer exited before reporting its result' }
            $title = [PathInstallerWindow]::Text($h,111)
            if ($title -in 'Готово','Не удалось обновить') { break }
            Start-Sleep -Milliseconds 100
        }
        $detail = [PathInstallerWindow]::Text($h,112)
        if ($title -cne $ExpectedHeading) { throw "Cached setup: expected '$ExpectedHeading', got '$title': $detail" }
        if ($title -ceq 'Не удалось обновить' -and ($detail -notlike '*резервные данные*' -or
            $detail -notlike '*.native-update-work*')) { throw "Unexplained recovery rejection: $detail" }
        if (![PathInstallerWindow]::Click([PathInstallerWindow]::GetDlgItem($h,2)) -or
            !$p.WaitForExit(6000)) { throw 'Could not close the cached setup result' }
    } finally {
        if (!$p.HasExited) { $p.Kill(); $p.WaitForExit() }
        $p.Dispose()
    }
}

function Assert-WorkspaceRetryFromInstalledPath {
    $stage = Join-Path $dir '.native-update-work'
    $guard = Join-Path $dir '.native-update-owner-v2'
    $park = Join-Path $dir '.native-update-preserved-v2'
    foreach ($private in $stage,$guard,$park) {
        if (Test-Path -LiteralPath $private) { throw "Unexpected test precondition: $private" }
    }
    $cache = Join-Path $dir 'data/rebuilt-update/Path-Rebuilt-Preview-Setup.exe'
    $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($cache))
    [IO.File]::Copy($Setup,$cache,$false)
    if ((Get-FileHash -LiteralPath $cache).Hash -cne (Get-FileHash -LiteralPath $Setup).Hash) { throw 'Candidate copy mismatch' }

    $previous = Join-Path $stage 'previous'
    $null = [IO.Directory]::CreateDirectory($previous)
    $keep = Join-Path $previous 'untouched.bin'
    [IO.File]::WriteAllBytes($keep,[byte[]]@(1,7,3))
    $prior = Get-InstallSnapshot
    Invoke-CachedUpdate $cache 'Не удалось обновить'
    if ((Get-InstallSnapshot) -cne $prior -or (Test-Path -LiteralPath $guard) -or
        (Test-Path -LiteralPath $park)) { throw 'Rejected recovery altered installed or backed-up data' }
    # Remove *only* test data we planted. Fail if anything else appeared.
    [IO.File]::Delete($keep); [IO.Directory]::Delete($previous); [IO.Directory]::Delete($stage)

    $incoming = Join-Path $stage 'incoming'
    $null = [IO.Directory]::CreateDirectory($incoming)
    [IO.File]::WriteAllBytes((Join-Path $incoming 'interrupted.bin'),[byte[]]@(5,2,9))
    [IO.File]::WriteAllBytes((Join-Path $stage 'safe-to-park-v2'),[Text.Encoding]::UTF8.GetBytes("native-setup/v2: no pending rollback`n"))
    Invoke-CachedUpdate $cache 'Готово'
    $dirs = @(Get-ChildItem -LiteralPath $park -Directory -Force)
    if ($dirs.Count -ne 1 -or (Test-Path -LiteralPath $stage) -or (Test-Path -LiteralPath $guard)) { throw 'Retry did not finish cleanly' }
    $saved = Join-Path $dirs[0].FullName 'work/incoming/interrupted.bin'
    if (([IO.File]::ReadAllBytes($saved) -join ',') -cne '5,2,9') { throw 'Discarded the interrupted input' }
    Write-Host "Path $BaselineVersion cached setup button: ambiguous rollback refused byte-for-byte; interrupted download retained; retry finished."
}

$before = Get-FolderRoutes
$originalChoice = Read-Choice
$dialogsBefore = Get-DialogRoutes | ConvertTo-Json -Compress
if ((Test-Path -LiteralPath $dir) -or (Test-Path $key) -or (Test-Path -LiteralPath $link) -or
    ((Get-DialogRoutes | Where-Object { $_.command }).Count -gt 0)) {
    throw 'Expected an unused installation directory, no Path registration, and stock file dialogs'
}
$known = @{
    '0.3.71' = 'e2cc293a1d19fb71b0a9265a306454028a1331c354077e10dcdc50b5fd8e3a7c'
    '0.3.72' = 'bdd295adab2d2acebcce05e1d7655b0455e60ba69df5150e0c7a6501e6990e5b'
    '0.3.73' = '7d43118df2eee814a4b2ec330c0e2e70a16efa4e64d85fd4f74e8629e08702cd'
    '0.3.74' = 'ee6b4bf0a7d7782fc8f4ac8e26862b1339980ef85b0ddadebccd25c56d78a120'
    '0.3.75' = 'cb0da5a6bae1975ab33027473b79d458fcc62f6b949147094796307c125429a3'
    '0.3.76' = 'd3f915944980b272aca05be34d0b5159d2db07a31aeedb356dccc80c61dcfe94'
    '0.3.77' = 'b0bd72213028fad84d33053f1251c8caaa9619520529937c3760663068dc9195'
}
$baseline = Join-Path $env:RUNNER_TEMP "Path-$BaselineVersion-fixture.exe"
Invoke-WebRequest -Uri "https://github.com/native-rs/path/releases/download/v$BaselineVersion/Path-Rebuilt-Preview-Setup-$BaselineVersion.exe" -OutFile $baseline
if ((Get-FileHash -LiteralPath $baseline).Hash -ne $known[$BaselineVersion]) {
    throw "Unexpected Path $BaselineVersion baseline installer"
}

# Install the candidate before ever running an older installer or opting into any integration.
# Check immediately: restoring routes before observing them would mask a regression.
try {
    if ($BaselineVersion -in '0.3.72','0.3.73','0.3.74','0.3.75','0.3.76','0.3.77') {
        & "$PSScriptRoot/check-path-setup-window.ps1" -Setup $Setup -Version $Version
        if (Test-Path $key) { throw 'Cancel on fresh setup created an installation' }
    }
    Invoke-Wait $Setup '/silent', "`"/DIR=$dir`""
    if ((Get-ItemProperty $key).DisplayVersion -ne $Version) { throw 'Fresh candidate did not install' }
    Assert-Link "Fresh $Version"
    if ((Get-FolderRoutes) -ne $before -or (Get-DialogRoutes | ConvertTo-Json -Compress) -ne $dialogsBefore) {
        throw 'Fresh setup changed folder or Open/Save dialog routing without consent'
    }
    Write-Host "Fresh $Version leaves folder routes and both Windows COM dialog views unchanged."
    # Same two entry points as the Settings switch; no native Shell is installed.
    Invoke-Wait $exe '--register-path-folders'
    Set-TestChoice
    try {
        Invoke-Wait $exe '--restore-explorer-folders'
        Assert-TestChoice 'Explicit folder opt-out'
    } finally { Clear-TestChoice $originalChoice }
    if ((Get-FolderRoutes) -ne $before) { throw 'Explicit opt-out left Path registered for folders' }
    Invoke-Wait $exe '--register-path-folders'
    Invoke-Wait $exe '--register-path-dialogs'
    Assert-DialogRoutesOn
    foreach ($route in (Get-FolderRoutes | ConvertFrom-Json)) {
        if (!$route.command -or !$route.command.StartsWith('"' + $exe + '"', [StringComparison]::OrdinalIgnoreCase)) {
            throw 'Folder opt-in did not point to the installed Path'
        }
    }
} finally { Remove-TestPath }
if ((Test-Path $key) -or (Test-Path -LiteralPath $link) -or (Test-Path -LiteralPath $exe) -or
    (Get-FolderRoutes) -ne $before -or (Get-DialogRoutes | ConvertTo-Json -Compress) -ne $dialogsBefore) {
    throw 'Uninstall did not give folder opening and file dialogs back to Windows after explicit opt-in'
}

try {
    Invoke-Wait $baseline '/silent', "`"/DIR=$dir`""
    if ((Get-ItemProperty $key).DisplayVersion -ne $BaselineVersion) { throw 'Baseline did not install' }
    Assert-Link "Baseline $BaselineVersion"
    Add-Content -LiteralPath $settings '# CI retained settings'

    # Intentionally keep two different user choices across the upgrade, regardless of old setup defaults.
    Invoke-Wait $exe '--restore-explorer-folders'
    Invoke-Wait $exe '--register-path-dialogs'
    Assert-DialogRoutesOn
    $dialogsConfigured = Get-DialogRoutes | ConvertTo-Json -Compress
    if ((Get-FolderRoutes) -ne $before) { throw 'Baseline did not retain the chosen Windows folder handler' }

    if ($BaselineVersion -in '0.3.71','0.3.73','0.3.74','0.3.75','0.3.76','0.3.77') {
        # Exercise a previously opted-in standalone Path upgrade; the newer owner intervenes
        # before the upgrade, not just before removal. The .72 case still covers stock routes.
        Invoke-Wait $exe '--register-path-folders'
        Set-TestChoice
    }
    $folderChoiceAtUpgrade = Get-FolderRoutes
    $settingsHash = (Get-FileHash -LiteralPath $settings -Algorithm SHA256).Hash
    if ($BaselineVersion -in '0.3.72','0.3.73','0.3.74','0.3.75','0.3.76','0.3.77') {
        & "$PSScriptRoot/check-path-setup-window.ps1" -Setup $Setup -Version $Version -OldVersion $BaselineVersion
        if ((Get-ItemProperty $key).DisplayVersion -ne $BaselineVersion) { throw 'Cancel did not retain the old version' }
        Assert-RollbackOnLockedUninstaller
    }
    if ($BaselineVersion -eq '0.3.75') { Assert-WorkspaceRetryFromInstalledPath }
    else {
        # Hub knows the setup asset, not the user's custom install directory.
        Invoke-Wait $Setup '/silent'
    }
    if ((Get-ItemProperty $key).InstallLocation -ne $dir) { throw 'Upgrade moved the existing installation' }
    $arp = @(Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*' |
        Where-Object { $_.DisplayName -eq 'Path' -or $_.PSChildName -eq 'native.Path.Rebuilt.Preview_is1' })
    if ($arp.Count -ne 1 -or $arp[0].PSChildName -ne 'native.Path.Rebuilt.Preview_is1') { throw 'Expected a single Path install registration' }
    if (Test-Path -LiteralPath (Join-Path $env:LOCALAPPDATA 'Programs\native Path Rebuilt Preview\current\Path.exe')) { throw 'Upgrade created a second copy in the default directory' }
    foreach ($name in 'current\Path.exe', 'current\directlook.exe', 'current\path_dialog.dll',
                     'current\dialog-x86\path_dialog.dll', 'current\installed.path', '.portable',
                     'data\settings.toml', 'Uninstall.exe') {
        if (!(Test-Path -LiteralPath (Join-Path $dir $name))) { throw "Missing $name" }
    }
    if ((Get-ItemProperty $key).DisplayVersion -ne $Version -or
        (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion -ne $Version) { throw 'Installed version mismatch' }
    if ((Get-FileHash -LiteralPath $settings -Algorithm SHA256).Hash -ne $settingsHash -or
        (Get-Content -LiteralPath $settings)[-1] -ne '# CI retained settings') {
        throw 'The update replaced the settings'
    }
    Assert-Link "Updated $Version"
    if ((Get-FolderRoutes) -ne $folderChoiceAtUpgrade -or (Get-DialogRoutes | ConvertTo-Json -Compress) -ne $dialogsConfigured) {
        throw 'Upgrade changed the user choice for folder or file dialog routing'
    }
    if ($BaselineVersion -in '0.3.71','0.3.73','0.3.74','0.3.75','0.3.76','0.3.77') { Assert-TestChoice 'In-place upgrade' }
    Write-Host "$BaselineVersion -> ${Version}: preserved shortcut, settings, chosen folder routes and enabled Open/Save dialog integration."
    python "$PSScriptRoot/check-launch-paths.py" $exe
    if ($LASTEXITCODE) { throw 'Path launch and forwarding smoke failed' }
} finally { Remove-TestPath }
if ($BaselineVersion -in '0.3.71','0.3.73','0.3.74','0.3.75','0.3.76','0.3.77') {
    try { Assert-TestChoice 'Installed uninstaller' } finally { Clear-TestChoice $originalChoice }
}
if ((Test-Path -LiteralPath (Join-Path $dir 'current')) -or (Test-Path $key) -or
    (Test-Path -LiteralPath $link)) { throw 'Path was not removed' }
if (!(Test-Path -LiteralPath $settings)) { throw 'User settings were deleted' }
if ((Get-FolderRoutes) -ne $before -or (Get-DialogRoutes | ConvertTo-Json -Compress) -ne $dialogsBefore) {
    throw 'Uninstall changed the original folder routes or file dialog registration'
}
