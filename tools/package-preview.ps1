param(
    [Parameter(Mandatory)] [string] $BuildDirectory,
    [Parameter(Mandatory)] [string] $X86BuildDirectory,
    [string] $NativeSetup = 'native-setup'
)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$settings = Join-Path $root 'installer/preview-settings.toml'
$stage = Join-Path $root ('dist/stage-' + [guid]::NewGuid().ToString('N'))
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
    $program.VersionInfo.ProductVersion -ne $version -or
    $directLook.VersionInfo.OriginalFilename -ne 'directlook.exe' -or
    $directLook.VersionInfo.ProductName -ne 'native. Path') {
    throw 'Build the adapted Path and DirectLook binaries before packaging.'
}
[void](New-Item -ItemType Directory -Path $output -Force)
$stagingDirectory = New-Item -ItemType Directory -Path $stage
try {
    foreach ($directory in @('current','licenses','data')) {
        New-Item -ItemType Directory -Path (Join-Path $stage $directory) -Force | Out-Null
    }
    Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination (Join-Path $stage 'licenses/LICENSE-upstream.txt')
    Copy-Item -LiteralPath (Join-Path $root 'crates/rf-app/assets/fluent/LICENSE') -Destination (Join-Path $stage 'licenses/LICENSE-fluent-icons.txt')
    Copy-Item -LiteralPath $settings -Destination (Join-Path $stage 'data/settings.toml')
    Set-Content -LiteralPath (Join-Path $stage 'current/installed.path') -Value 'native.Path.Preview' -NoNewline -Encoding ascii
    New-Item -ItemType File -Path (Join-Path $stage '.portable') | Out-Null

    Copy-Item -LiteralPath $program.FullName, $directLook.FullName, $dialogs.FullName -Destination (Join-Path $stage 'current')
    New-Item -ItemType Directory -Path (Join-Path $stage 'current/dialog-x86') | Out-Null
    Copy-Item -LiteralPath $dialogsX86.FullName -Destination (Join-Path $stage 'current/dialog-x86')

    $manifest = Get-Content -LiteralPath (Join-Path $root 'installer/setup.json') -Raw -Encoding utf8 | ConvertFrom-Json
    $manifest.version = $version
    $recipe = Join-Path $output "setup-$([guid]::NewGuid().ToString('N')).json"
    [IO.File]::WriteAllText($recipe, ($manifest | ConvertTo-Json -Depth 4), [Text.UTF8Encoding]::new($false))
    $built = Join-Path $output "setup-$([guid]::NewGuid().ToString('N')).exe"
    try {
        & $NativeSetup pack --manifest $recipe --payload $stage --out $built | Out-Host
        if ($LASTEXITCODE -ne 0) { throw "native-setup exited with $LASTEXITCODE." }
    } finally { Remove-Item -LiteralPath $recipe -Force }

    $name = "Path-Rebuilt-Preview-Setup-$version.exe"
    $destination = Join-Path $output $name
    $digest = Get-FileHash -LiteralPath $built -Algorithm SHA256 -ErrorAction Stop
    # Serialise publication of the installer and its checksum for this version.
    $checksum = [IO.File]::Open("$destination.sha256", 'OpenOrCreate', 'ReadWrite', 'None')
    try {
        Move-Item -LiteralPath $built -Destination $destination -Force
        $bytes = [Text.Encoding]::ASCII.GetBytes("$($digest.Hash.ToLowerInvariant())  $name`n")
        $checksum.SetLength(0)
        $checksum.Write($bytes, 0, $bytes.Length)
    } finally { $checksum.Dispose() }
    $digest.Path = $destination
    $digest
} finally {
    $directory = Get-Item -LiteralPath $stage -Force -ErrorAction SilentlyContinue
    if ($directory -and $directory.FullName -eq $stagingDirectory.FullName -and
        $directory.Parent.FullName -eq (Get-Item -LiteralPath $output).FullName -and
        !($directory.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        Remove-Item -LiteralPath $directory.FullName -Recurse -Force
    }
}
