#Requires -Version 7.3
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$OldPackages,
    [Parameter(Mandatory)][string]$EvidenceDir,
    [switch]$DisposableVm
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or ![Environment]::Is64BitProcess -or !$DisposableVm) {
    throw 'Only run under a disposable Windows x64 test profile, with -DisposableVm.'
}
if (Test-Path -LiteralPath $EvidenceDir) { throw 'EvidenceDir must not exist.' }
$contract = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'qa-contract.json') -Raw | ConvertFrom-Json
$arpBase = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
$programs = Join-Path $env:LOCALAPPDATA 'Programs'
$menu = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\native.'
$records = [Collections.Generic.List[object]]::new()
function Hash([string]$File) { (Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash.ToLowerInvariant() }
function Absolute([string]$P) { [IO.Path]::GetFullPath($P) }
$before = @(if (Test-Path -LiteralPath $arpBase) { Get-ChildItem -LiteralPath $arpBase | ForEach-Object PSChildName })
foreach ($app in $contract.apps) {
    $expectedRoot = Join-Path $programs $app.recipe.dir
    $old = Join-Path $OldPackages "$($app.recipe.name)-Preview-Setup-0.1.0-x64.exe"
    if ((Hash $old) -cne $app.previous_sha256) { throw "Not the official 0.1.0 exe: $old" }
    if ((Test-Path -LiteralPath $expectedRoot) -or ($before -icontains $app.recipe.arp)) {
        throw "Profile not fresh: $($app.recipe.id)"
    }
}
$base = (New-Item -ItemType Directory -Path $EvidenceDir).FullName
try {
    foreach ($app in $contract.apps) {
        $recipe = $app.recipe
        $expectedRoot = Absolute (Join-Path $programs $recipe.dir)
        $old = Join-Path $OldPackages "$($recipe.name)-Preview-Setup-0.1.0-x64.exe"
        $p = Start-Process -FilePath $old -ArgumentList '/S' -Wait -PassThru
        try {
            if ($p.ExitCode -ne 0) { throw "$old exit $($p.ExitCode)" }
        } finally { $p.Dispose() }
        $rows = @(Get-ChildItem -LiteralPath $arpBase | Where-Object { $before -inotcontains $_.PSChildName })
        if ($rows.Count -ne 1) { throw 'Legacy setup added zero or multiple ARP rows.' }
        $key = $rows[0]
        if ($key.PSChildName -cne $recipe.arp) { throw "Legacy ARP identity differs from hypothesis: $($key.PSChildName)" }
        $before += $key.PSChildName
        $r = Get-ItemProperty -LiteralPath $key.PSPath
        if (!$r.InstallLocation -or (Absolute $r.InstallLocation) -ine $expectedRoot) {
            throw 'Legacy InstallLocation differs from expected default; do not read payload.'
        }
        foreach ($dir in @($env:LOCALAPPDATA,$programs,(Join-Path $programs 'native'),
            (Join-Path $programs 'native/apps'),$expectedRoot)) {
            if ((Get-Item -LiteralPath $dir).Attributes -band [IO.FileAttributes]::ReparsePoint) {
                throw "Unexpected reparse point: $dir"
            }
        }
        $files = @(
            foreach ($name in @($recipe.exe,'native.json','Uninstall.exe','gpui-apache.txt',
                'rustyfiles.txt','THIRD_PARTY_NOTICES.md')) {
                $file = Get-Item -LiteralPath (Join-Path $expectedRoot $name)
                if ($file.PSIsContainer -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                    throw "Not a regular installed file: $name"
                }
                [ordered]@{ name = $name; length = $file.Length; sha256 = Hash $file.FullName
                    pe_product = $file.VersionInfo.ProductName; pe_version = $file.VersionInfo.ProductVersion }
            }
        )
        $linkItem = Get-Item -LiteralPath (Join-Path $menu "$($recipe.display).lnk")
        if ($linkItem.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Unexpected legacy shortcut reparse point.' }
        $link = (New-Object -ComObject 'WScript.Shell').CreateShortcut($linkItem.FullName)
        $m = Get-Content -LiteralPath (Join-Path $expectedRoot 'native.json') -Raw | ConvertFrom-Json
        $records.Add([ordered]@{
            app = $recipe.id; setup_sha256 = Hash $old; installed_files = $files; manifest = $m
            arp_key = $key.PSChildName; display = $r.DisplayName; version = $r.DisplayVersion
            display_icon = $r.DisplayIcon; install_location = $r.InstallLocation
            uninstall = $r.UninstallString; quiet_uninstall = $r.QuietUninstallString
            shortcut = $linkItem.Name; shortcut_target = $link.TargetPath; shortcut_sha256 = Hash $linkItem.FullName
        })
    }
} finally {
    [ordered]@{
        results = $records; windows_build = [Environment]::OSVersion.Version.ToString()
        legacy_release = $contract.source.previous_release
    } | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath (Join-Path $base 'legacy-baseline.json') -Encoding utf8NoBOM
}
# No cleanup, migration or candidate execution. Discard the whole test profile after collecting baseline.
