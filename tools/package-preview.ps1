param(
    [Parameter(Mandatory)] [string] $BuildDirectory,
    [Parameter(Mandatory)] [string] $X86BuildDirectory,
    [string] $InnoSetup = 'ISCC.exe'
)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$settings = Join-Path $root 'installer/preview-settings.toml'
$stage = Join-Path $root ('dist/stage-' + [guid]::NewGuid().ToString('N').Substring(0,8))
$output = Join-Path $root 'dist'
$program = Get-Item -LiteralPath (Join-Path $BuildDirectory 'Path.exe')
$version = (Get-Content -LiteralPath (Join-Path $root 'installer/preview-version.txt') -Raw).Trim()
$directLook = Get-Item -LiteralPath (Join-Path $BuildDirectory 'directlook.exe')
$dialogs = Get-Item -LiteralPath (Join-Path $BuildDirectory 'path_dialog.dll')
$dialogsX86 = Get-Item -LiteralPath (Join-Path $X86BuildDirectory 'path_dialog.dll')

function Get-PeMachine([string] $File) {
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($File))
    try {
        if ($reader.ReadUInt16() -ne 0x5a4d) { throw "Invalid DOS header in $File" }
        $reader.BaseStream.Position = 0x3c
        $offset = $reader.ReadInt32()
        if ($offset -lt 0x40 -or $offset -gt $reader.BaseStream.Length - 6) { throw "Invalid PE header offset in $File" }
        $reader.BaseStream.Position = $offset
        if ($reader.ReadUInt32() -ne 0x4550) { throw "Invalid PE signature in $File" }
        $reader.ReadUInt16()
    } finally { $reader.Dispose() }
}

foreach ($library in $dialogs, $dialogsX86) {
    if ($library.VersionInfo.OriginalFilename -ne 'path_dialog.dll' -or $library.VersionInfo.ProductName -ne 'native. Path') {
        throw "Build the adapted Path dialog library: $($library.FullName)"
    }
}
if ((Get-PeMachine $dialogs.FullName) -ne 0x8664 -or (Get-PeMachine $dialogsX86.FullName) -ne 0x014c) {
    throw 'Path Setup requires one x64 dialog library and one x86 dialog library.'
}
if ($program.VersionInfo.OriginalFilename -ne 'Path.exe' -or
    $program.VersionInfo.ProductName -ne 'native. Path' -or
    $program.VersionInfo.ProductVersion -ne $version) {
    throw 'Build the adapted Path and DirectLook binaries before packaging.'
}
foreach ($directory in @('current','current/dialog-x86','assets','licenses','data')) {
    New-Item -ItemType Directory -Path (Join-Path $stage $directory) -Force | Out-Null
}
Copy-Item -LiteralPath $program.FullName -Destination (Join-Path $stage 'current/Path.exe')
Copy-Item -LiteralPath $directLook.FullName -Destination (Join-Path $stage 'current/directlook.exe')
Copy-Item -LiteralPath $dialogs.FullName -Destination (Join-Path $stage 'current/path_dialog.dll')
Copy-Item -LiteralPath $dialogsX86.FullName -Destination (Join-Path $stage 'current/dialog-x86/path_dialog.dll')
Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination (Join-Path $stage 'licenses/LICENSE-upstream.txt')
Copy-Item -LiteralPath (Join-Path $root 'crates/rf-app/assets/gravity/LICENSE') -Destination (Join-Path $stage 'licenses/LICENSE-gravity.txt')
Copy-Item -LiteralPath (Join-Path $root 'crates/rf-app/assets/path.ico') -Destination (Join-Path $stage 'assets/path.ico')
Copy-Item -LiteralPath $settings -Destination (Join-Path $stage 'data/settings.toml')
Set-Content -LiteralPath (Join-Path $stage 'current/installed.path') -Value 'native.Path.Preview' -NoNewline -Encoding ascii
New-Item -ItemType File -Path (Join-Path $stage '.portable') | Out-Null

$art = Join-Path $root 'installer/art'
$recipe = Join-Path $root 'installer/Path-Preview.iss'
& $InnoSetup "/DPreviewRoot=$stage" "/DSetupArt=$art" "/DPathVersion=$version" "/O$output" $recipe
if ($LASTEXITCODE -ne 0) { throw "Inno Setup exited with $LASTEXITCODE." }
Get-FileHash -LiteralPath (Join-Path $output "Path-Rebuilt-Preview-Setup-$version.exe")
