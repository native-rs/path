#Requires -Version 7.3
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$SourceRoot, # Exact tested Path checkout, containing preview/.
    [Parameter(Mandatory)][string]$BinDir,     # Windows x64 binaries built from SourceRoot.
    [Parameter(Mandatory)][string]$NativeSetup,
    [Parameter(Mandatory)][string]$SdkSourceRoot,
    [Parameter(Mandatory)][string]$SetupSdkSourceRoot,
    [Parameter(Mandatory)][ValidatePattern('^[0-9A-Fa-f]{64}$')][string]$NativeSetupSha256,
    [Parameter(Mandatory)][string]$OutputDir,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-f]{40}$')][string]$SourceCommit
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or ![Environment]::Is64BitProcess) { throw 'Use an isolated Windows x64 worker.' }
if (Test-Path -LiteralPath $OutputDir) { throw 'QA output directory must not exist.' }
$sha = & git -C $SourceRoot rev-parse HEAD
if ($LASTEXITCODE -ne 0 -or $sha -cne $SourceCommit) { throw 'Wrong Path commit.' }
$dirty = & git -C $SourceRoot status --porcelain --untracked-files=no
if ($LASTEXITCODE -ne 0 -or $dirty) { throw 'Tracked files are not clean.' }
$contractFile = Join-Path $PSScriptRoot 'contract.json'
$contract = Get-Content -LiteralPath $contractFile -Raw | ConvertFrom-Json
$sdkSha = & git -C $SdkSourceRoot rev-parse HEAD
if ($LASTEXITCODE -ne 0 -or $sdkSha -cne $contract.source.sdk) { throw 'Wrong SDK commit.' }
$sdkDirty = & git -C $SdkSourceRoot status --porcelain --untracked-files=no
if ($LASTEXITCODE -ne 0 -or $sdkDirty) { throw 'Tracked SDK files are not clean.' }
$setupSha = & git -C $SetupSdkSourceRoot rev-parse HEAD
if ($LASTEXITCODE -ne 0 -or $setupSha -cne $contract.source.setup_sdk) { throw 'Wrong installer SDK revision' }
$setupDirty = & git -C $SetupSdkSourceRoot status --porcelain --untracked-files=no
if ($LASTEXITCODE -ne 0 -or $setupDirty) { throw 'Installer SDK tree is dirty' }
$setup = (Get-Item -LiteralPath $NativeSetup).FullName
if ((Get-FileHash -LiteralPath $setup).Hash -ine $NativeSetupSha256) { throw 'Wrong SDK installer build.' }
$out = (New-Item -ItemType Directory -Path $OutputDir).FullName
$stageRoot = Join-Path $out 'inputs'
[void](New-Item -ItemType Directory -Path $stageRoot)

function Get-Hash([string]$File) { (Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash.ToLowerInvariant() }
function Assert-X64Exe([string]$File) {
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($File))
    try {
        if ($reader.ReadUInt16() -ne 0x5a4d) { throw "Not MZ: $File" }
        $reader.BaseStream.Position = 0x3c
        $pos = $reader.ReadUInt32()
        if ($pos -lt 0x40 -or $pos -gt $reader.BaseStream.Length - 6) { throw "Invalid PE offset: $File" }
        $reader.BaseStream.Position = $pos
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) {
            throw "Not Windows x64: $File"
        }
    } finally { $reader.Dispose() }
}
Assert-X64Exe $setup
$results = @(
    foreach ($app in $contract.apps) {
        $recipe = $app.recipe
        $preview = Join-Path $SourceRoot 'preview'
        $bin = (Get-Item -LiteralPath (Join-Path $BinDir "$($recipe.name).exe")).FullName
        Assert-X64Exe $bin
        $info = (Get-Item -LiteralPath $bin).VersionInfo
        if ($info.OriginalFilename -cne $recipe.exe -or $info.ProductName -cne "native. $($recipe.name)" -or
            $info.ProductVersion -cne $recipe.version -or $info.FileVersion -notmatch ('^' + [regex]::Escape($recipe.version) + '(\.0)?$')) {
            throw "Wrong PE identity/version: $bin"
        }
        $payload = (New-Item -ItemType Directory -Path (Join-Path $stageRoot $app.slug)).FullName
        Copy-Item -LiteralPath $bin -Destination (Join-Path $payload $recipe.exe)
        foreach ($notice in @('licenses/gpui-apache.txt','licenses/rustyfiles.txt')) {
            Copy-Item -LiteralPath (Join-Path $preview $notice) -Destination $payload
        }
        # The installed document is flat just like the original 0.1.0 payload.
        # All local links should resolve *after* installation, not only in the checkout.
        $notices = (Get-Content -LiteralPath (Join-Path $preview 'THIRD_PARTY_NOTICES.md') -Raw).
            Replace('](licenses/gpui-apache.txt)', '](gpui-apache.txt)').
            Replace('](licenses/rustyfiles.txt)', '](rustyfiles.txt)').
            Replace('](vendor/native-sdk/crates/native-ui/assets/fonts/OFL.txt)', '](inter-OFL.txt)')
        $notices += "`nAdditional notices from the exact native SDK build: [Fluent UI System Icons](fluent-icons-MIT.txt), [GPUI input attribution](gpui-input-NOTICE.txt).`n"
        $notices | Set-Content -LiteralPath (Join-Path $payload 'THIRD_PARTY_NOTICES.md') -Encoding utf8NoBOM
        foreach ($src in @{
            'crates/native-ui/assets/fonts/OFL.txt'='inter-OFL.txt';
            'crates/native-ui/icons/LICENSE'='fluent-icons-MIT.txt';
            'crates/native-ui/src/gpui_kit/INPUT-LICENSE'='gpui-input-NOTICE.txt'
        }.GetEnumerator()) {
            Copy-Item -LiteralPath (Join-Path $SdkSourceRoot $src.Key) -Destination (Join-Path $payload $src.Value)
        }
        $metadata = Get-Content -LiteralPath (Join-Path $preview "assets/$($app.slug).json") -Raw |
            ConvertFrom-Json
        if ($metadata.id -cne $recipe.id -or $metadata.name -cne $recipe.name -or
            $metadata.schema -ne 1 -or $metadata.intents.Count -ne 1 -or $metadata.intents[0] -cne $app.intent) {
            throw "Invalid component metadata: $($recipe.id)"
        }
        $metadata.version = $recipe.version
        $nativeMetadata = Join-Path $payload 'native.json'
        $metadata | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $nativeMetadata -Encoding utf8NoBOM
        $manifest = Join-Path $stageRoot "$($app.slug).setup.json"
        $recipe | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $manifest -Encoding utf8NoBOM
        # Seal with final asset basenames. Only the read-only workflow artifact is written, never Releases.
        $file = "$($recipe.name)-Preview-Setup-$($recipe.version)-x64.exe"
        $output = Join-Path $out $file
        $p = Start-Process -FilePath $setup -Wait -PassThru -ArgumentList @(
            'pack','--manifest',("`"$manifest`""),'--payload',("`"$payload`""),
            '--out',("`"$output`""),'--level','3')
        if ($p.ExitCode -ne 0 -or !(Test-Path -LiteralPath $output -PathType Leaf)) { throw "Packaging failed: $file" }
        Assert-X64Exe $output
        $digest = Get-Hash $output
        "$digest  $file" | Set-Content -LiteralPath "$output.sha256" -Encoding ascii
        [ordered]@{
            slug = $app.slug; setup = $file; sha256 = $digest
            exe_sha256 = Get-Hash $bin; info_sha256 = Get-Hash $nativeMetadata
        }
    }
)
[ordered]@{
    schema = 1; path_commit = $sha; sdk_pin = $contract.source.sdk; setup_sdk = $setupSha; runtime_source = $contract.source.runtime_source; design_pin = $contract.source.design
    setup_sha256 = $NativeSetupSha256.ToLowerInvariant(); contract_sha256 = Get-Hash $contractFile
    apps = $results
} | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $out 'proof.json') -Encoding utf8NoBOM

