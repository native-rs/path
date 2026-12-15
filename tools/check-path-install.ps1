param(
    [Parameter(Mandatory)] [string] $Setup,
    [Parameter(Mandatory)] [string] $Version
)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'This installer test is for a disposable GitHub-hosted Windows desktop.'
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
$dir = Join-Path $env:RUNNER_TEMP 'Path Setup Check'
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

$before = Get-FolderRoutes
$baseline = Join-Path $env:RUNNER_TEMP 'Path-0.3.70-fixture.exe'
Invoke-WebRequest -Uri 'https://github.com/native-rs/path/releases/download/v0.3.70/Path-Rebuilt-Preview-Setup-0.3.70.exe' -OutFile $baseline
if ((Get-FileHash -LiteralPath $baseline).Hash -ne 'f3855a7f0942a6b829f859b46212acd5e0189d8191708e239d225818c30784ce') {
    throw 'Unexpected Path 0.3.70 baseline installer'
}

try {
    Invoke-Wait $baseline '/silent', "`"/DIR=$dir`""
    if ((Get-ItemProperty $key).DisplayVersion -ne '0.3.70') { throw 'Baseline did not install' }
    Assert-Link 'Baseline 0.3.70'
    Add-Content -LiteralPath $settings '# CI retained settings'

    Invoke-Wait $Setup '/silent', "`"/DIR=$dir`""
    foreach ($name in 'current\Path.exe', 'current\directlook.exe', 'current\path_dialog.dll',
                     'current\dialog-x86\path_dialog.dll', 'current\installed.path', '.portable',
                     'data\settings.toml', 'Uninstall.exe') {
        if (!(Test-Path -LiteralPath (Join-Path $dir $name))) { throw "Missing $name" }
    }
    if ((Get-ItemProperty $key).DisplayVersion -ne $Version -or
        (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion -ne $Version) { throw 'Installed version mismatch' }
    if ((Get-Content -LiteralPath $settings)[-1] -ne '# CI retained settings') {
        throw 'The update replaced the settings'
    }
    Assert-Link "Updated $Version"
    Write-Host "0.3.70 -> ${Version}: upgrade preserved the Path shortcut's target, AppUserModelID and settings."

    # Folder integration is separate from taskbar pinning. Test the same program routes as the install option.
    Invoke-Wait $exe '--restore-explorer-folders'
    if ((Get-FolderRoutes) -ne $before) { throw 'Disabling folder integration did not restore the original user routes' }
    Invoke-Wait $exe '--register-path-folders'
    foreach ($route in (Get-FolderRoutes | ConvertFrom-Json)) {
        if (!$route.command -or !$route.command.StartsWith('"' + $exe + '"', [StringComparison]::OrdinalIgnoreCase)) {
            throw 'Folder opt-in did not point to the installed Path'
        }
    }
    Invoke-Wait $exe '--restore-explorer-folders'
    if ((Get-FolderRoutes) -ne $before) { throw 'Folder opt-out did not restore the original user routes' }
    python "$PSScriptRoot/check-launch-paths.py" $exe
    if ($LASTEXITCODE) { throw 'Path launch and forwarding smoke failed' }
} finally {
    # Never leave optional integration enabled on failure.
    if (Test-Path -LiteralPath $uninstall) {
        Invoke-Wait $uninstall '/silent'
        for ($i = 0; $i -lt 50 -and (Test-Path -LiteralPath $uninstall); $i++) {
            Start-Sleep -Milliseconds 200
        }
    }
}
if ((Test-Path -LiteralPath (Join-Path $dir 'current')) -or (Test-Path $key) -or
    (Test-Path -LiteralPath $link)) { throw 'Path was not removed' }
if (!(Test-Path -LiteralPath $settings)) { throw 'User settings were deleted' }
if ((Get-FolderRoutes) -ne $before) { throw 'Uninstall changed the original folder routes' }
