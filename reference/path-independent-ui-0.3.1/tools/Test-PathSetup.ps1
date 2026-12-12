param(
    [Parameter(Mandatory)] [string] $Repository,
    [Parameter(Mandatory)] [string] $Iscc,
    [Parameter(Mandatory)] [string] $OldBinary,
    [Parameter(Mandatory)] [string] $NewBinary,
    [Parameter(Mandatory)] [string] $Root
)

$ErrorActionPreference = 'Stop'
$repositoryPath = (Resolve-Path -LiteralPath $Repository).Path
$compiler = (Resolve-Path -LiteralPath $Iscc).Path
$old = (Resolve-Path -LiteralPath $OldBinary).Path
$new = (Resolve-Path -LiteralPath $NewBinary).Path
$oldInfo = [Diagnostics.FileVersionInfo]::GetVersionInfo($old)
$newInfo = [Diagnostics.FileVersionInfo]::GetVersionInfo($new)
$oldVersion = "$($oldInfo.FileMajorPart).$($oldInfo.FileMinorPart).$($oldInfo.FileBuildPart)"
$newVersion = "$($newInfo.FileMajorPart).$($newInfo.FileMinorPart).$($newInfo.FileBuildPart)"
if ([version]$oldVersion -ge [version]$newVersion) { throw 'Expected an older and a newer Path binary.' }
$qaRoot = (Resolve-Path -LiteralPath $Root).Path
$suffix = [guid]::NewGuid().ToString('N').Substring(0,8)
$name = "Path Setup Check $suffix"
$id = "native.Path.SetupCheck.$suffix"
$runDir = (New-Item -ItemType Directory -Path (Join-Path $qaRoot "run-$suffix")).FullName
$destination = Join-Path $runDir 'Program'
$oldDir = Join-Path $runDir 'old'
$newDir = Join-Path $runDir 'new'
$samples = Join-Path $runDir 'Samples'
New-Item -ItemType Directory -Path $oldDir,$newDir,$samples | Out-Null
Set-Content -LiteralPath (Join-Path $samples 'Заметки.txt') -Value 'Path setup fixture' -Encoding utf8NoBOM
$settings = Join-Path $destination 'path-settings.json'
$installed = Join-Path $destination 'Path.exe'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) "native.\$name.lnk"
$uninstallRoot = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
$qaKey = Join-Path $uninstallRoot "${id}_is1"

if (!(Test-Path -LiteralPath $runDir) -or
    !$destination.StartsWith($qaRoot + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase) -or
    (Test-Path -LiteralPath $shortcut) -or (Test-Path -LiteralPath $qaKey)) {
    throw 'The installation target does not have a fresh, isolated identity.'
}

Add-Type -AssemblyName System.Drawing
Add-Type -ReferencedAssemblies @([Drawing.Bitmap].Assembly.Location, [Drawing.Color].Assembly.Location) @'
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;

public static class PathSetupWindow {
    [StructLayout(LayoutKind.Sequential)] private struct Rect { public int Left, Top, Right, Bottom; }
    private delegate bool Visitor(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] private static extern bool EnumWindows(Visitor visitor, IntPtr data);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll")] private static extern bool GetWindowRect(IntPtr window, out Rect bounds);
    [DllImport("user32.dll")] private static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] private static extern bool ShowWindow(IntPtr window, int command);
    [DllImport("user32.dll")] private static extern bool PrintWindow(IntPtr window, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);

    public static IntPtr Find(int pid) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((window, data) => {
            GetWindowThreadProcessId(window, out uint owner);
            if (owner == pid && GetWindowRect(window, out Rect bounds) && (bounds.Right - bounds.Left) >= 680) {
                found = window;
                return false;
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }

    public static void MoveOffscreen(IntPtr window) {
        SetWindowPos(window, IntPtr.Zero, -1200, 0, 1120, 680, 0x14);
        ShowWindow(window, 4);
    }

    public static void Capture(IntPtr window, string output) {
        GetWindowRect(window, out var dimensions);
        var bitmap = new Bitmap(dimensions.Right - dimensions.Left, dimensions.Bottom - dimensions.Top);
        var graphics = Graphics.FromImage(bitmap);
        try {
            var hdc = graphics.GetHdc();
            try {
                if (!PrintWindow(window, hdc, 2)) throw new InvalidOperationException("PrintWindow failed.");
            } finally { graphics.ReleaseHdc(hdc); }
            bitmap.Save(output, ImageFormat.Png);
        } finally { graphics.Dispose(); bitmap.Dispose(); }
    }
}
'@

function Get-InstalledPathState {
    $appdata = [Environment]::GetFolderPath('LocalApplicationData')
    $programs = [Environment]::GetFolderPath('Programs')
    $state = [ordered]@{}
    foreach ($existing in @('Path','Path Preview')) {
        foreach ($item in @(
            (Join-Path $appdata "Programs\native $existing\Path.exe"),
            (Join-Path $appdata "native.\$existing\settings.json"),
            (Join-Path $programs "native.\$existing.lnk")
        )) {
            $state[$item] = if (Test-Path -LiteralPath $item) { (Get-FileHash -LiteralPath $item).Hash } else { $null }
        }
    }
    foreach ($registryPath in @(
        'HKCU:\Software\Classes\Directory\shell\native.Path',
        'HKCU:\Software\Classes\Folder\shell\open\command',
        'HKCU:\Software\Classes\Folder\shell\explore\command',
        'HKCU:\Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command'
    )) {
        $key = Get-Item -LiteralPath $registryPath -ErrorAction SilentlyContinue
        $state[$registryPath] = if ($key) {
            $values = [ordered]@{}
            foreach ($valueName in $key.GetValueNames()) { $values[$valueName] = $key.GetValue($valueName) }
            $values
        } else { $null }
    }
    $state | ConvertTo-Json -Compress -Depth 4
}

function Invoke-SetupProcess([string] $Executable, [string[]] $SetupParameters, [string] $Log) {
    $command = Start-Process -FilePath $Executable -ArgumentList ($SetupParameters + "/LOG=`"$Log`"") -WindowStyle Hidden -PassThru
    if (!$command.WaitForExit(60000)) {
        $command.Kill()
        throw "Setup timed out. Log is in $Log."
    }
    if ($command.ExitCode -ne 0) {
        throw "Setup returned $($command.ExitCode). Log is in $Log."
    }
}

function Start-InstalledPath([string] $CaptureName) {
    $running = Start-Process -FilePath $installed -ArgumentList @('--open-folder', "`"$samples`"") -WindowStyle Hidden -PassThru
    $until = [Diagnostics.Stopwatch]::StartNew()
    do {
        $running.Refresh()
        if ($running.HasExited) { throw "Path closed with code $($running.ExitCode)." }
        $handle = [PathSetupWindow]::Find($running.Id)
        if ($handle -ne [IntPtr]::Zero) {
            [PathSetupWindow]::MoveOffscreen($handle)
            Start-Sleep -Milliseconds 300
            [PathSetupWindow]::Capture($handle, (Join-Path $runDir $CaptureName))
            return $running
        }
        Start-Sleep -Milliseconds 50
    } while ($until.ElapsedMilliseconds -lt 10000)
    if (!$running.HasExited) { $running.Kill() }
    throw 'Installed Path did not create its main window.'
}

function Close-InstalledPath([Diagnostics.Process] $Running) {
    if (!$Running.HasExited) {
        $handle = [PathSetupWindow]::Find($Running.Id)
        if ($handle -ne [IntPtr]::Zero) {
            [void][PathSetupWindow]::PostMessage($handle, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
        }
        if (!$Running.WaitForExit(3000)) { return $false }
    }
    return $true
}

function Assert-Installation([string] $Expected, [string] $Binary) {
    $registry = Get-ItemProperty -LiteralPath $qaKey
    if ($registry.DisplayVersion -ne $Expected -or
        $registry.InstallLocation.TrimEnd('\') -ne $destination) { throw 'Incorrect installed version or path.' }
    if ((Get-FileHash -LiteralPath $installed).Hash -ne (Get-FileHash -LiteralPath $Binary).Hash) {
        throw 'Installed file does not match the packaged binary.'
    }
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
    if ($link.TargetPath -ne $installed) { throw 'Start menu shortcut does not launch the tested copy.' }
    if ((Get-Content -LiteralPath (Join-Path $destination 'installed.path') -Raw).Trim() -ne $id) {
        throw 'The test marker did not retain the isolated identity.'
    }
}

$originalState = Get-InstalledPathState
$scriptSource = Get-Content -LiteralPath (Join-Path $repositoryPath 'installer/Path.iss') -Raw
# Preview disables shell integration. An isolated setup identity makes the app use its adjacent settings.
$scriptSource = $scriptSource.Replace('"native.Path.Preview.Setup"', ('"' + $id + '"'))
$scriptSource = $scriptSource.Replace('"native.Path.Preview"', ('"' + $id + '"'))
$scriptSource = $scriptSource.Replace('"Path Preview"', ('"' + $name + '"'))
$scriptSource = $scriptSource.Replace('..\', ($repositoryPath + '\'))
$scriptSource = $scriptSource.Replace('File=art\', ('File=' + (Join-Path $repositoryPath 'installer\art') + '\'))
$testScript = Join-Path $runDir 'Path-Setup-Check.iss'
Set-Content -LiteralPath $testScript -Value $scriptSource -Encoding utf8BOM

$installArguments = @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/TASKS=""',"/DIR=`"$destination`"")
$removeArguments = @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART')
$running = $null
try {
    foreach ($versionInfo in @(@($oldVersion,$oldDir,$old), @($newVersion,$newDir,$new))) {
        $version,$binaryDir,$sourceBinary = $versionInfo
        Copy-Item -LiteralPath $sourceBinary -Destination (Join-Path $binaryDir 'Path.exe')
        & $compiler '/Qp' '/DPreviewBuild' "/DBinaryDir=$binaryDir" "/DPathVersion=$version" "/O$runDir" $testScript
        if ($LASTEXITCODE -ne 0) { throw "Could not build setup $version." }
    }
    Invoke-SetupProcess (Join-Path $runDir "$name-Setup-$oldVersion.exe") $installArguments (Join-Path $runDir 'install.log')
    Assert-Installation $oldVersion $old
    Set-Content -LiteralPath $settings -Encoding utf8NoBOM -Value '{"mica":false,"preview_on":false,"view":"grid","density":"large","show_hidden":false}'
    $expectedSettings = (Get-FileHash -LiteralPath $settings).Hash
    $running = Start-InstalledPath 'installed.png'
    "Installed $oldVersion, confirmed its shortcut and opened its window."
    if (!(Close-InstalledPath $running)) { throw 'The old copy did not close normally.' }
    $running = $null

    Invoke-SetupProcess (Join-Path $runDir "$name-Setup-$newVersion.exe") $installArguments (Join-Path $runDir 'upgrade.log')
    Assert-Installation $newVersion $new
    if ((Get-FileHash -LiteralPath $settings).Hash -ne $expectedSettings) { throw 'Upgrade changed the existing preferences.' }
    $running = Start-InstalledPath 'upgraded.png'
    if ((Get-FileHash -LiteralPath $settings).Hash -ne $expectedSettings) { throw 'The upgraded app changed the existing preferences.' }
    "Upgraded to $newVersion, matched the installed SHA-256 and retained the settings."
    if (!(Close-InstalledPath $running)) { throw 'The new copy did not close normally.' }
    $running = $null

    Invoke-SetupProcess (Join-Path $destination 'unins000.exe') $removeArguments (Join-Path $runDir 'uninstall.log')
    if ((Test-Path -LiteralPath $installed) -or (Test-Path -LiteralPath $shortcut) -or (Test-Path -LiteralPath $qaKey)) {
        throw 'Uninstall left the tested application registered.'
    }
    if ((Get-FileHash -LiteralPath $settings).Hash -ne $expectedSettings) { throw 'Uninstall changed the user settings.' }
    if ((Get-InstalledPathState) -ne $originalState) { throw 'A previously installed copy or shell setting changed.' }
    "Uninstalled the test copy and verified its settings, both existing installations and Windows folder commands."
    $runDir
} finally {
    if ($null -ne $running -and !$running.HasExited) {
        if (!(Close-InstalledPath $running)) { $running.Kill() }
    }
    $uninstaller = Join-Path $destination 'unins000.exe'
    if ((Test-Path -LiteralPath $qaKey) -and (Test-Path -LiteralPath $uninstaller)) {
        Invoke-SetupProcess $uninstaller $removeArguments (Join-Path $runDir 'cleanup.log')
    }
}
