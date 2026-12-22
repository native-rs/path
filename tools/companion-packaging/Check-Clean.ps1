#Requires -Version 7.3
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$CandidatePackages,
    [Parameter(Mandatory)][string]$EvidenceDir,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-f]{40}$')][string]$ExpectedSourceCommit,
    [switch]$DisposableVm
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or ![Environment]::Is64BitProcess -or !$DisposableVm) {
    throw 'Only run under a disposable Windows x64 test profile, with -DisposableVm.'
}
if (Test-Path -LiteralPath $EvidenceDir) { throw 'EvidenceDir must not exist.' }
$contractFile = Join-Path $PSScriptRoot 'contract.json'
$contract = Get-Content -LiteralPath $contractFile -Raw | ConvertFrom-Json
$proof = Get-Content -LiteralPath (Join-Path $CandidatePackages 'proof.json') -Raw | ConvertFrom-Json
$arpBase = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
$programs = Join-Path $env:LOCALAPPDATA 'Programs'
$menu = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\native.'
$native = Join-Path $env:LOCALAPPDATA 'native'
$utf8 = [Text.UTF8Encoding]::new($false)
$hostFiles = @(
    'core/settings.v1.json', 'core/app-keys.v1.json',
    'components/native.path.path', 'components/native.hub.path',
    'components/native.path.off', 'components/native.hub.off',
    'components/native.peek.off', 'components/native.find.off', 'components/native.disk.off'
)
$hostKeys = @(
    'HKCU:\Software\Classes\Directory\shell', 'HKCU:\Software\Classes\Folder\shell',
    'HKCU:\Software\Classes\Drive\shell', 'HKCU:\Software\Classes\CLSID',
    'HKCU:\Software\Microsoft\Windows NT\CurrentVersion\Winlogon',
    'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
)
$records = [Collections.Generic.List[object]]::new()

function Assert-Pass([bool]$Condition, [string]$Message) {
    if (!$Condition) { throw $Message }
}
function Hash([string]$Path) {
    (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}
function Await([scriptblock]$Predicate, [string]$Message, [int]$Seconds = 20) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        if (& $Predicate) { return }
        Start-Sleep -Milliseconds 100
    } while ($clock.Elapsed.TotalSeconds -lt $Seconds)
    throw $Message
}
function Run-Setup([string]$Exe, [string]$Flag) {
    # Never use a command line from ARP. Launch only the known program by path.
    $p = Start-Process -FilePath $Exe -ArgumentList $Flag -PassThru
    try {
        Assert-Pass ($p.WaitForExit(90000)) "Timed out: $Exe"
        Assert-Pass ($p.ExitCode -eq 0) "Exit $($p.ExitCode): $Exe"
    } finally { $p.Dispose() }
}
function Snapshot-Host {
    $out = [ordered]@{}
    foreach ($rel in $hostFiles) {
        $path = Join-Path $native $rel
        $out[$rel] = if (Test-Path -LiteralPath $path -PathType Leaf) { Hash $path } else { $null }
    }
    foreach ($root in $hostKeys) {
        if (!(Test-Path -LiteralPath $root)) { $out[$root] = $null; continue }
        $out[$root] = @(
            @((Get-Item -LiteralPath $root)) + @(Get-ChildItem -LiteralPath $root -Recurse) |
                Sort-Object Name |
                ForEach-Object {
                    $key = $_
                    foreach ($name in $key.GetValueNames() | Sort-Object) {
                        [ordered]@{ key = $key.Name; name = $name; kind = $key.GetValueKind($name).ToString()
                            value = $key.GetValue($name, $null, 'DoNotExpandEnvironmentNames') }
                    }
                }
        )
    }
    return ConvertTo-Json -InputObject $out -Depth 9 -Compress
}
function Check-StandaloneWindow([string]$Exe, [string]$Fixture, [string]$Label) {
    # Bounded launch/close smoke, not a result-content/GPU/UIA acceptance test.
    $p = Start-Process -FilePath $Exe -ArgumentList ('"' + $Fixture + '"') -PassThru
    try {
        Await { $p.Refresh(); (!$p.HasExited -and $p.MainWindowHandle -ne [IntPtr]::Zero -and $p.Responding) } "No responding standalone window: $Label"
        Assert-Pass ($p.MainWindowTitle.Length -gt 0) "No title: $Label"
        $records.Add([ordered]@{ step = 'standalone-window'; label = $Label; title = $p.MainWindowTitle })
        Assert-Pass ($p.CloseMainWindow()) "Close request not accepted: $Label"
        Assert-Pass ($p.WaitForExit(15000)) "Still running after close: $Label"
        Assert-Pass ($p.ExitCode -eq 0) "Exit $($p.ExitCode) after closing $Label"
    } finally {
        if (!$p.HasExited) { $p.Kill(); [void]$p.WaitForExit(3000) } # Only our explicitly launched test process.
        $p.Dispose()
    }
}
function Check-Install($App, $ProofApp, [bool]$Legacy, [string]$Folder, [string]$Arp, [string]$Link) {
    $recipe = $App.recipe
    $row = Get-ItemProperty -LiteralPath $Arp
    $uninstall = Join-Path $Folder 'Uninstall.exe'
    $bin = Join-Path $Folder $recipe.exe
    $nativeJson = Join-Path $Folder 'native.json'
    $expectedVersion = if ($Legacy) { '0.1.0' } else { $recipe.version }
    Assert-Pass ($row.InstallLocation.TrimEnd('\') -ieq $Folder.TrimEnd('\')) 'ARP install location mismatch'
    Assert-Pass ($row.DisplayVersion -ceq $expectedVersion) 'ARP version mismatch'
    Assert-Pass ($row.DisplayName -ceq $recipe.display) 'ARP display name mismatch'
    Assert-Pass ($row.DisplayIcon.Trim('"') -ieq $bin) 'ARP exe mismatch'
    Assert-Pass ($row.UninstallString -ieq ('"' + $uninstall + '"')) 'ARP does not identify own uninstaller'
    if ($Legacy) {
        Assert-Pass (!$row.PSObject.Properties['QuietUninstallString']) 'Expected official NSIS layout'
    } else {
        Assert-Pass ($row.QuietUninstallString -ieq ('"' + $uninstall + '" /silent')) 'Wrong SDK quiet uninstall command'
        Assert-Pass ((Hash $bin) -ceq $ProofApp.exe_sha256) 'Stale or unrelated installed binary'
        $info = (Get-Item -LiteralPath $bin).VersionInfo
        Assert-Pass ($info.OriginalFilename -ceq $recipe.exe -and $info.ProductName -ceq "native. $($recipe.name)" -and
            $info.ProductVersion -ceq $expectedVersion) 'Wrong installed PE identity/version'
        Assert-Pass ((Hash $nativeJson) -ceq $ProofApp.info_sha256) 'Stale or unrelated installed manifest'
    }
    Assert-Pass (Test-Path -LiteralPath $uninstall -PathType Leaf) 'Uninstaller is missing'
    $data = Get-Content -LiteralPath $nativeJson -Raw | ConvertFrom-Json
    Assert-Pass ($data.id -ceq $recipe.id -and $data.version -ceq $expectedVersion -and
        $data.intents.Count -eq 1 -and $data.intents[0] -ceq $App.intent) 'Wrong registration manifest'
    Assert-Pass (Test-Path -LiteralPath $Link -PathType Leaf) 'Start menu shortcut is missing'
    $shell = New-Object -ComObject 'WScript.Shell'
    Assert-Pass ($shell.CreateShortcut($Link).TargetPath -ieq $bin) 'Start menu shortcut points elsewhere'
    $matching = @(Get-ChildItem -LiteralPath $arpBase | Where-Object {
        $r = Get-ItemProperty -LiteralPath $_.PSPath
        ($r.DisplayName -imatch ('^' + [regex]::Escape($recipe.name) + '( Preview)?$')) -and
        ($r.Publisher -ieq 'native.')
    })
    Assert-Pass ($matching.Count -eq 1 -and $matching[0].PSChildName -ceq $recipe.arp) 'Duplicate ARP registration'
    return Hash $uninstall
}
function Check-Removal([string]$Folder, [string]$Exe, [string]$Arp, [string]$Link) {
    $uninstaller = Join-Path $Folder 'Uninstall.exe'
    Run-Setup $uninstaller '/silent'
    Await { !(Test-Path -LiteralPath $uninstaller) -and !(Test-Path -LiteralPath $Arp) } 'SDK uninstall did not remove the uninstaller and ARP row'
    foreach ($path in @((Join-Path $Folder $Exe), (Join-Path $Folder 'native.json'), $Link)) {
        Assert-Pass (!(Test-Path -LiteralPath $path)) "Owned item remains after uninstall: $path"
    }
}

# Check all three sealed candidate inputs and that none of the components is present before any installation.
Assert-Pass ($contract.schema -eq 1 -and $proof.schema -eq 1 -and $proof.apps.Count -eq 3) 'Invalid QA proof'
Assert-Pass ($proof.contract_sha256 -ceq (Hash $contractFile) -and $proof.sdk_pin -ceq $contract.source.sdk -and $proof.setup_sdk -ceq $contract.source.setup_sdk -and
    $proof.design_pin -ceq $contract.source.design -and $proof.path_commit -ceq $ExpectedSourceCommit) 'Candidate contract/source mismatch'
$hostProcesses = @(Get-Process -Name 'Path','Hub','Peek','Find','Disk' -ErrorAction SilentlyContinue)
Assert-Pass ($hostProcesses.Count -eq 0) 'Path, Hub or a companion is already running'
foreach ($k in @('Programs/native Path Rebuilt Preview','Programs/native/Hub',
    'Programs/native/Path Preview','native/components/native.path.path','native/components/native.hub.path')) {
    Assert-Pass (!(Test-Path -LiteralPath (Join-Path $env:LOCALAPPDATA $k))) "Profile not fresh: $k"
}
foreach ($app in $contract.apps) {
    $recipe = $app.recipe
    $folder = Join-Path $programs $recipe.dir
    $arp = Join-Path $arpBase $recipe.arp
    $link = Join-Path $menu "$($recipe.display).lnk"
    Assert-Pass (!(Test-Path -LiteralPath $folder) -and !(Test-Path -LiteralPath $arp) -and
        !(Test-Path -LiteralPath $link) -and !(Test-Path -LiteralPath (Join-Path $menu "$($recipe.name).lnk"))) "Profile already contains $($recipe.id)"
    $hit = @($proof.apps | Where-Object slug -CEQ $app.slug)
    Assert-Pass ($hit.Count -eq 1 -and $hit[0].setup -ceq "$($recipe.name)-Preview-Setup-$($recipe.version)-x64.exe") 'Bad candidate asset name'
    Assert-Pass ((Hash (Join-Path $CandidatePackages $hit[0].setup)) -ceq $hit[0].sha256) 'Candidate checksum mismatch'
}
$base = (New-Item -ItemType Directory -Path $EvidenceDir).FullName
$fixtureDir = (New-Item -ItemType Directory -Path (Join-Path $base 'Папка теста')).FullName
$fixtureFile = Join-Path $fixtureDir 'Заказ № 1.txt'
[IO.File]::WriteAllText($fixtureFile, 'Native file tools QA only.', $utf8)
$fixtureHash = Hash $fixtureFile
$hostBefore = Snapshot-Host
try {
    foreach ($app in $contract.apps) {
        $recipe = $app.recipe
        $proofApp = $proof.apps | Where-Object slug -CEQ $app.slug
        $new = Join-Path $CandidatePackages $proofApp.setup
        $folder = Join-Path $programs $recipe.dir
        $arp = Join-Path $arpBase $recipe.arp
        $link = Join-Path $menu "$($recipe.display).lnk"
        $fixture = if ($app.slug -ceq 'peek') { $fixtureFile } else { $fixtureDir }

        Run-Setup $new '/silent'
        [void](Check-Install $app $proofApp $false $folder $arp $link)
        # Read the installed PE from disk, not a zip entry, mock or pre-packaging bin.
        $pe = Get-Item -LiteralPath (Join-Path $folder $recipe.exe)
        $metadata = Get-Item -LiteralPath (Join-Path $folder 'native.json')
        $setup = Get-Item -LiteralPath $new
        $sidecar = Get-Item -LiteralPath ($new + '.sha256')
        $receipt = [ordered]@{
            step = 'installed-pe-receipt'; id = $recipe.id; version = $recipe.version
            commit = $ExpectedSourceCommit; run_id = $env:GITHUB_RUN_ID; run_attempt = $env:GITHUB_RUN_ATTEMPT
            setup = $setup.Name; setup_size = $setup.Length; setup_sha256 = Hash $setup.FullName
            sidecar = $sidecar.Name; sidecar_size = $sidecar.Length; sidecar_sha256 = Hash $sidecar.FullName
            installed_exe = $pe.Name; installed_size = $pe.Length; installed_sha256 = Hash $pe.FullName
            installed_manifest = $metadata.Name; installed_manifest_size = $metadata.Length; installed_manifest_sha256 = Hash $metadata.FullName
        }
        Assert-Pass ($receipt.installed_sha256 -ceq $proofApp.exe_sha256 -and $receipt.setup_sha256 -ceq $proofApp.sha256 -and $receipt.installed_manifest_sha256 -ceq $proofApp.info_sha256) 'Bytes changed after packaging or install'
        $records.Add($receipt)
        Write-Host ("INSTALLED_RECEIPT " + (ConvertTo-Json -InputObject $receipt -Compress))
        Assert-Pass ((Snapshot-Host) -ceq $hostBefore) "Install changed non-owned host integration for $($recipe.id)"
        Check-StandaloneWindow (Join-Path $folder $recipe.exe) $fixture "$($recipe.name): clean"
        Check-Removal $folder $recipe.exe $arp $link
        Assert-Pass ((Hash $fixtureFile) -ceq $fixtureHash) 'File being viewed/searched was modified'
        Assert-Pass ((Snapshot-Host) -ceq $hostBefore) 'Host integration or shared settings changed'
        $records.Add([ordered]@{ id = $recipe.id; step = 'clean-install-remove' })
        Write-Host "Clean select/install, exact PE, responding window, remove, preferences and fixture preserved: $($recipe.id)"

    }
    $records.Add([ordered]@{ result = 'PASS'; mode = 'Clean'; windows_build = [Environment]::OSVersion.Version.ToString() })
} catch {
    $records.Add([ordered]@{ result = 'FAIL'; message = $_.Exception.Message; detail = $_.ScriptStackTrace })
    throw
} finally {
    ConvertTo-Json -InputObject $records -Depth 6 | Set-Content -LiteralPath (Join-Path $base 'results.json') -Encoding utf8NoBOM
}

