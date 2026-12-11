param(
    [Parameter(Mandatory)] [string] $BuildDirectory,
    [string] $InnoSetup = 'ISCC.exe'
)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$settings = Join-Path $root 'installer/preview-settings.toml'
$stage = Join-Path $root ('dist/stage-' + [guid]::NewGuid().ToString('N').Substring(0,8))
$output = Join-Path $root 'dist'
$program = Get-Item -LiteralPath (Join-Path $BuildDirectory 'rustyfiles.exe')
$directLook = Get-Item -LiteralPath (Join-Path $BuildDirectory 'directlook.exe')
$dialogs = Get-Item -LiteralPath (Join-Path $BuildDirectory 'path_dialog.dll')
if ($dialogs.VersionInfo.OriginalFilename -ne 'path_dialog.dll' -or
    $dialogs.VersionInfo.ProductName -ne 'native. Path') {
    throw 'Build the adapted Path dialog library before packaging.'
}
if ($program.VersionInfo.OriginalFilename -ne 'Path.exe' -or
    $program.VersionInfo.ProductName -ne 'native. Path') {
    throw 'Build the adapted Path and DirectLook binaries before packaging.'
}
foreach ($directory in @('current','assets','licenses','data')) {
    New-Item -ItemType Directory -Path (Join-Path $stage $directory) -Force | Out-Null
}
Copy-Item -LiteralPath $program.FullName -Destination (Join-Path $stage 'current/Path.exe')
Copy-Item -LiteralPath $directLook.FullName -Destination (Join-Path $stage 'current/directlook.exe')
Copy-Item -LiteralPath $dialogs.FullName -Destination (Join-Path $stage 'current/path_dialog.dll')
Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination (Join-Path $stage 'licenses/LICENSE-upstream.txt')
Copy-Item -LiteralPath (Join-Path $root 'crates/rf-app/assets/gravity/LICENSE') -Destination (Join-Path $stage 'licenses/LICENSE-gravity.txt')
Copy-Item -LiteralPath (Join-Path $root 'crates/rf-app/assets/path.ico') -Destination (Join-Path $stage 'assets/path.ico')
Copy-Item -LiteralPath $settings -Destination (Join-Path $stage 'data/settings.toml')
New-Item -ItemType File -Path (Join-Path $stage '.portable') | Out-Null

$art = Join-Path $root 'installer/art'
$recipe = Join-Path $root 'installer/Path-Preview.iss'
& $InnoSetup "/DPreviewRoot=$stage" "/DSetupArt=$art" "/O$output" $recipe
if ($LASTEXITCODE -ne 0) { throw "Inno Setup exited with $LASTEXITCODE." }
Get-ChildItem -LiteralPath $output -Filter 'Path-Rebuilt-Preview-Setup-*.exe' -File | Get-FileHash
