param(
    [Parameter(Mandatory)] [string] $Setup,
    [Parameter(Mandatory)] [string] $Version,
    [Parameter(Mandatory)] [string] $Screenshots
)

$ErrorActionPreference = 'Stop'
if (!$IsWindows -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_REPOSITORY -cne 'native-rs/path' -or $env:GITHUB_REF_NAME -cne 'qa/path-v3-launch-check') {
    throw 'This pilot may only run on the disposable native-rs/path Windows pilot branch.'
}
$Setup = (Resolve-Path -LiteralPath $Setup).Path
$name = "Path-Rebuilt-Preview-Setup-$Version.exe"
if ([IO.Path]::GetFileName($Setup) -cne $name -or $Version -cne '0.3.73') {
    throw 'Expected the exact unpublished full Path pilot asset and version.'
}
$digest = (Get-FileHash -LiteralPath $Setup).Hash.ToLowerInvariant()
if ((Get-Content -LiteralPath "$Setup.sha256" -Raw).Trim() -cne "$digest  $name") {
    throw 'Wrong installer or sidecar; Path and Hub require the matching full Path asset.'
}
function Assert-NativeFooter([string] $File) {
    $stream = [IO.File]::OpenRead($File)
    try {
        $tail = [byte[]]::new(8)
        $null = $stream.Seek(-8, [IO.SeekOrigin]::End)
        if ($stream.Read($tail, 0, 8) -ne 8 -or [Convert]::ToHexString($tail) -cne '4E41544956450100') {
            throw "$File lost the native package footer recognised by Hub 0.6.6."
        }
    } finally { $stream.Dispose() }
}
Assert-NativeFooter $Setup

Add-Type -AssemblyName System.Drawing, System.Windows.Forms, UIAutomationTypes, UIAutomationClient
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;

public static class PathV3Test {
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hwnd, uint msg, IntPtr wp, IntPtr lp);
    [DllImport("user32.dll")] public static extern bool EnableWindow(IntPtr hwnd, bool enabled);
    public static void KeyPress(IntPtr parent, int id, int key) {
        IntPtr h=GetDlgItem(parent,id);
        if(h==IntPtr.Zero || !PostMessageW(h,0x100,(IntPtr)key,(IntPtr)1) || !PostMessageW(h,0x101,(IntPtr)key,new IntPtr(0xC0000001L))) throw new Exception("Could not post key");
    }
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr hwnd, int id);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr SendMessageTimeout(
        IntPtr hwnd, uint msg, IntPtr wp, IntPtr lp, uint flags, uint timeout, out IntPtr result);

    public static IntPtr Message(IntPtr hwnd, int id, uint msg, IntPtr wp, IntPtr lp) {
        IntPtr result, child = GetDlgItem(hwnd, id);
        if (child == IntPtr.Zero || !IsWindowVisible(child) ||
            SendMessageTimeout(child, msg, wp, lp, 2, 4000, out result) == IntPtr.Zero)
            throw new InvalidOperationException("Missing, invisible or unresponsive native control " + id);
        return result;
    }
    public static string Text(IntPtr hwnd, int id) {
        IntPtr mem = Marshal.AllocHGlobal(4096);
        try {
            var len = Message(hwnd, id, 0x000D, (IntPtr)2048, mem).ToInt32();
            return Marshal.PtrToStringUni(mem, len);
        } finally { Marshal.FreeHGlobal(mem); }
    }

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
    public static string AppId(string path) {
        var instance = Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid("00021401-0000-0000-C000-000000000046")));
        try {
            ((IPersistFile)instance).Load(path, 0);
            var key = new Key { fmtid = new Guid("9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3"), pid = 5 };
            Variant v;
            ((Store)instance).GetValue(ref key, out v);
            try {
                if (v.pointer == IntPtr.Zero) return null;
                return v.vt switch { 8 => Marshal.PtrToStringBSTR(v.pointer), 31 => Marshal.PtrToStringUni(v.pointer), _ => null };
            } finally { PropVariantClear(ref v); }
        } finally { Marshal.FinalReleaseComObject(instance); }
    }
}
'@
[void][PathV3Test]::SetProcessDPIAware()
$null = New-Item -ItemType Directory -Force -Path $Screenshots
$work = New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP ("path-v3-" + [guid]::NewGuid().ToString('N')))
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\native.Path.Rebuilt.Preview_is1'
$link = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\native.\Path.lnk'
$baseline = Join-Path $work.FullName 'Path-0.3.72-fixture.exe'
$shell = New-Object -ComObject WScript.Shell
$hubQuiet = @('/silent', '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART',
              '/CLOSEAPPLICATIONS', '/RESTARTAPPLICATIONS', '/S')

function Wait-Until([scriptblock] $Condition, [string] $Failure, [int] $Seconds = 20) {
    $deadline = [DateTime]::UtcNow.AddSeconds($Seconds)
    do {
        if (& $Condition) { return }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $deadline)
    throw $Failure
}
function Invoke-Setup([string] $File, [string[]] $Switches) {
    # Waiting for the process only avoids blocking on a relaunched app or the cleanup helper.
    $process = Start-Process -FilePath $File -ArgumentList $Switches -PassThru
    try {
        $null = $process.Handle
        if (!$process.WaitForExit(180000)) { $process.Kill(); throw "Setup timeout: $File $Switches" }
        if ($process.ExitCode) { throw "$File $Switches exited with $($process.ExitCode)" }
    } finally { $process.Dispose() }
}

# Exact current-user folder and COM route content (keys, types and data), not writes.
function Get-RouteSnapshot {
    $rows = foreach ($view in 'Registry64', 'Registry32') {
        $base = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', $view)
        try {
            foreach ($path in @(
                'Folder\shell\open\command',
                'Folder\shell\explore\command',
                'Directory\shell\open\command',
                'Directory\shell\explore\command',
                'CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command',
                'CLSID\{DC1C5A9C-E88A-4dde-A5A1-60F82A20AEF7}\InprocServer32',
                'CLSID\{C0B4E2F3-BA21-4773-8DBA-335EC946EB8B}\InprocServer32'
            )) {
                $k = $base.OpenSubKey("Software\Classes\$path")
                try {
                    $values = if ($k) {
                        foreach ($n in ($k.GetValueNames() | Sort-Object -CaseSensitive)) {
                            [pscustomobject]@{ Name = $n; Kind = [string] $k.GetValueKind($n);
                               Value = $k.GetValue($n, $null, 'DoNotExpandEnvironmentNames') }
                        }
                    }
                    [pscustomobject]@{ View = $view; Path = $path; Exists = [bool] $k; Values = @($values) }
                } finally { if ($k) { $k.Dispose() } }
            }
        } finally { $base.Dispose() }
    }
    $rows | ConvertTo-Json -Compress -Depth 6
}

function Assert-Install([string] $Directory, [string] $Expected) {
    $exe = Join-Path $Directory 'current\Path.exe'
    $remove = Join-Path $Directory 'Uninstall.exe'
    $arp = Get-ItemProperty -LiteralPath $key
    if ($arp.DisplayVersion -cne $Expected -or $arp.DisplayName -cne 'Path' -or
        $arp.Publisher -cne 'native.' -or $arp.InstallLocation -ne $Directory -or
        $arp.DisplayIcon -ne $exe -or $arp.UninstallString -ne ('"' + $remove + '"') -or
        $arp.QuietUninstallString -ne ('"' + $remove + '" /silent')) {
        throw "$Expected ARP identity, path or uninstall command changed."
    }
    if ((Get-Item -LiteralPath $exe).VersionInfo.ProductVersion -cne $Expected -or
        (Get-Content -LiteralPath (Join-Path $Directory 'current\installed.path') -Raw) -cne 'native.Path.Preview') {
        throw "$Expected packaged executable/managed marker mismatch."
    }
    foreach ($item in 'current\directlook.exe', 'current\path_dialog.dll', 'current\dialog-x86\path_dialog.dll',
                     '.portable', 'data\settings.toml', 'Uninstall.exe') {
        if (!(Test-Path -LiteralPath (Join-Path $Directory $item) -PathType Leaf)) { throw "Missing $item" }
    }
    if (!(Test-Path -LiteralPath $link -PathType Leaf) -or $shell.CreateShortcut($link).TargetPath -ne $exe -or
        [PathV3Test]::AppId($link) -cne 'native.Path.Rebuilt.Preview') {
        throw "$Expected START shortcut path/AppUserModelID changed."
    }
    Assert-NativeFooter $remove
    if ((Get-RouteSnapshot) -cne $before) { throw "$Expected changed Windows routes without consent." }
}

function Remove-Installation([string] $Directory, [string] $QuietAlias) {
    $u = Join-Path $Directory 'Uninstall.exe'
    # Test the genuine installed uninstaller, not deletion of its directory by the harness.
    if (!(Test-Path -LiteralPath $u -PathType Leaf)) { throw "No installed uninstaller: $u" }
    Invoke-Setup $u @($QuietAlias)
    Wait-Until { !(Test-Path -LiteralPath $u) } 'The uninstaller did not clean up.' 20
    if ((Test-Path -LiteralPath $key) -or (Test-Path -LiteralPath $link) -or
        (Test-Path -LiteralPath (Join-Path $Directory 'current\Path.exe')) -or
        (Get-RouteSnapshot) -cne $before) {
        throw 'Uninstall retained the application or changed Windows routes.'
    }
}

function Capture([IntPtr] $Hwnd, [string] $Image, [int[]] $Painted = @()) {
    [void][PathV3Test]::SetForegroundWindow($Hwnd)
    Start-Sleep -Milliseconds 250
    $rect = [PathV3Test+Rect]::new()
    if (![PathV3Test]::GetWindowRect($Hwnd, [ref] $rect)) { throw 'No installer bounds' }
    $bitmap = [Drawing.Bitmap]::new(($rect.Right - $rect.Left), ($rect.Bottom - $rect.Top))
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    try {
        $graphics.CopyFromScreen($rect.Left, $rect.Top, 0, 0, $bitmap.Size)
        $bitmap.Save((Join-Path $Screenshots "$Image.png"), [Drawing.Imaging.ImageFormat]::Png)
        # A Static control can expose correct WM_GETTEXT yet paint no text (or sit
        # behind another child). Prove contrast in the actual captured label area.
        foreach ($id in $Painted) {
            $child = [PathV3Test]::GetDlgItem($Hwnd, $id)
            $box = [PathV3Test+Rect]::new()
            if ($child -eq [IntPtr]::Zero -or ![PathV3Test]::GetWindowRect($child, [ref] $box)) {
                throw "No screen rectangle for label $id."
            }
            $left = $box.Left - $rect.Left
            $right = $box.Right - $rect.Left
            $top = $box.Top - $rect.Top
            $bottom = $box.Bottom - $rect.Top
            if ($left -lt 0 -or $top -lt 0 -or $right -gt $bitmap.Width -or
                $bottom -gt $bitmap.Height -or ($right - $left) -lt 12 -or ($bottom - $top) -lt 8) {
                throw "Label $id outside usable wizard bounds."
            }
            # The rightmost interior area is blank for these left-aligned short labels.
            $bg = $bitmap.GetPixel($right - 3, $bottom - 3)
            $contrastPixels = 0
            for ($y = $top + 2; $y -lt $bottom - 2; $y += 2) {
                for ($x = $left + 2; $x -lt ([Math]::Min($right - 2, $left + 180)); $x += 2) {
                    $c = $bitmap.GetPixel($x, $y)
                    $red = [Math]::Abs([int]$c.R - [int]$bg.R)
                    $green = [Math]::Abs([int]$c.G - [int]$bg.G)
                    $blue = [Math]::Abs([int]$c.B - [int]$bg.B)
                    if ($red + $green + $blue -ge 120) { $contrastPixels++ }
                }
            }
            if ($contrastPixels -lt 8) { throw "Label $id is blank or lacks visible contrast in $Image." }
        }
    } finally { $graphics.Dispose(); $bitmap.Dispose() }
}
function Assert-WindowText([IntPtr] $Hwnd, [int] $Control, [string] $Expected) {
    $actual = [PathV3Test]::Text($Hwnd, $Control)
    if ($actual -cne $Expected) { throw "Installer control $Control displayed '$actual', expected '$Expected'." }
}
$issues = [Collections.Generic.List[string]]::new()
function Invoke-UpgradeUI([bool] $Cancel, [string] $Directory, [string] $Kind) {
    if ($Kind -like 'PathCache*') {
        # Same filename, location and arguments as preview_update::launch(). Local verified
        # fixture only: never replace the production feed or run the updater on a live account.
        $cache = Join-Path $Directory 'data/rebuilt-update'
        $null = New-Item -ItemType Directory -Force -Path $cache
        $staged = Join-Path $cache 'Path-Rebuilt-Preview-Setup.exe'
        Copy-Item -LiteralPath $Setup -Destination $staged -Force
        if ((Get-FileHash -LiteralPath $staged).Hash.ToLowerInvariant() -cne $digest) { throw 'Cached fixture bytes changed.' }
        $arg = '"/DIR=' + $Directory + '"'
        $p = Start-Process -FilePath $staged -ArgumentList @($arg, '/NORESTART') -PassThru
    } elseif ($Kind -ceq 'Interactive') {
        # No /DIR: the wizard must discover the prior custom directory via the real ARP entry.
        $p = Start-Process -FilePath $Setup -PassThru
    } else { throw 'Unknown interactive package entry point.' }
    try {
        $null = $p.Handle
        Wait-Until {
            $p.Refresh()
            if ($p.HasExited) { throw "Installer exited early: $($p.ExitCode)" }
            $p.MainWindowHandle -ne [IntPtr]::Zero
        } 'Native Path setup did not open a window.'
        $hwnd = $p.MainWindowHandle
        Capture $hwnd "$Kind-01-path-0.3.72-upgrade" @(111, 121)
        if ($p.MainWindowTitle -notlike 'native. / *Path') { throw "Unexpected title $($p.MainWindowTitle)" }
        Assert-WindowText $hwnd 1 'Обновить'
        Assert-WindowText $hwnd 111 'Обновить Path?'
        Assert-WindowText $hwnd 112 'Установленные файлы будут обновлены. Настройки сохранятся.'
        Assert-WindowText $hwnd 121 "0.3.72 → $Version"
        Assert-WindowText $hwnd 123 'native. (подпись не проверена)'
        Assert-WindowText $hwnd 126 'Локальный файл (.exe)'
        if ([PathV3Test]::Message($hwnd, 101, 0x00F0, 0, 0).ToInt32() -ne 0) {
            throw 'Open after update is not unchecked.'
        }
        Assert-WindowText $hwnd 101 'Открыть после обновления'
        $check = [PathV3Test]::GetDlgItem($hwnd,101)
        if ($Cancel) {
            $null = [PathV3Test]::Message($hwnd,101,0xF5,0,0)
            Capture $hwnd "$Kind-on" @(101)
            $null = [PathV3Test]::Message($hwnd,101,0xF5,0,0)
        }
        if ($Cancel) {
            try {
                [PathV3Test]::KeyPress($hwnd,1,9)
                Wait-Until { [PathV3Test]::Message($hwnd,101,0xF2,0,0).ToInt32() -band 8 } 'Tab did not give launch keyboard focus' 3
                [PathV3Test]::KeyPress($hwnd,101,32)
                Wait-Until { [PathV3Test]::Message($hwnd,101,0xF0,0,0).ToInt32() -eq 1 } 'Space did not set launch' 3
                Capture $hwnd "$Kind-keyboard" @(101)
                $null = [PathV3Test]::Message($hwnd,101,0x201,1,(17*65536 + 73))
                $null = [PathV3Test]::Message($hwnd,101,0x202,0,(17*65536 + 73))
                if ([PathV3Test]::Message($hwnd,101,0xF0,0,0).ToInt32() -ne 0) { throw 'Label did not clear launch' }
                [PathV3Test]::KeyPress($hwnd,101,9)
                Wait-Until { [PathV3Test]::Message($hwnd,2,0xF2,0,0).ToInt32() -band 8 } 'Cannot Tab past checkbox' 3
                Write-Host "$Kind Tab, Space, label OK"
            } catch { $issues.Add($_.Exception.Message); Write-Warning $_ }
            $null = [PathV3Test]::Message($hwnd,101,0xF1,0,0)
            try {
                $windowElement = [System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
                $nodes = $windowElement.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
                $uia = $null
                foreach ($node in $nodes) {
                    Write-Host "Win32 id=$($node.Current.AutomationId), type=$($node.Current.ControlType.Id), role=$($node.Current.ControlType.ProgrammaticName), name='$($node.Current.Name)'"
                    if ($node.Current.AutomationId -eq '101' -or $node.Current.NativeWindowHandle -eq $check.ToInt32()) { $uia = $node }
                }
                if (!$uia -or $uia.Current.ControlType.Id -ne 50002 -or $uia.Current.Name -cne 'Открыть после обновления') { throw 'Incorrect accessible checkbox name or role' }
                $toggle = $uia.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
                if ($toggle.Current.ToggleState -ne 'Off') { throw 'Unexpected UIA initial state' }
                $toggle.Toggle()
                Wait-Until { $toggle.Current.ToggleState -eq 'On' } 'UI Automation Toggle failed' 3
                Write-Host "$Kind UI Automation CheckBox, accessible name, defaults, UIA.Toggle passed."
            } catch { $issues.Add($_.Exception.Message); Write-Warning $_ }
            $null = [PathV3Test]::Message($hwnd,101,0xF1,1,0)
            Capture $hwnd "$Kind-checked" @(101)
            [void][PathV3Test]::EnableWindow($check,$false)
            Capture $hwnd "$Kind-disabled" @(101)
            [void][PathV3Test]::EnableWindow($check,$true)
        }
        if (!$Cancel -and $Kind -ceq 'PathCacheLaunch') {
            $null = [PathV3Test]::Message($hwnd,101,0xF5,0,0)
            if ([PathV3Test]::Message($hwnd,101,0xF0,0,0).ToInt32() -ne 1) { throw 'Launch not checked' }
            $null = [PathV3Test]::Message($hwnd,1,0xF5,0,0)
            if (!$p.WaitForExit(60000) -or $p.ExitCode) { throw 'Checkbox did not finish setup automatically' }
            $target = Join-Path $Directory 'current\Path.exe'
            Wait-Until { Get-Process -Name 'Path' -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $target -and $_.MainWindowHandle -ne [IntPtr]::Zero } } 'Installed Path did not open'
            Write-Host 'Opt-in opened the updated Path from the correct existing location'
            Get-Process -Name 'Path' -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $target } | Stop-Process
            return
        }
        if (!$Cancel) {
            $null = [PathV3Test]::Message($hwnd, 1, 0x00F5, 0, 0)
            Wait-Until {
                $state = [PathV3Test]::Text($hwnd, 111)
                if ($state -like 'Не удалось*') { throw "Upgrade failed: $([PathV3Test]::Text($hwnd, 112))" }
                $state -ceq 'Готово'
            } 'Native upgrade did not finish.' 180
            Capture $hwnd "$Kind-02-path-0.3.73-upgrade-complete" @(111)
        }
        $null = [PathV3Test]::Message($hwnd, 2, 0x00F5, 0, 0)
        if (!$p.WaitForExit(10000) -or $p.ExitCode) { throw 'The wizard did not close normally.' }
    } finally {
        if (!$p.HasExited) { $p.Kill() }
        $p.Dispose()
    }
}

$before = Get-RouteSnapshot
if ((Test-Path -LiteralPath $key) -or (Test-Path -LiteralPath $link)) { throw 'Existing Path on runner' }
Invoke-WebRequest -Uri 'https://github.com/native-rs/path/releases/download/v0.3.72/Path-Rebuilt-Preview-Setup-0.3.72.exe' -OutFile $baseline
if ((Get-Item -LiteralPath $baseline).Length -ne 48390577 -or (Get-FileHash -LiteralPath $baseline).Hash -ne
    'bdd295adab2d2acebcce05e1d7655b0455e60ba69df5150e0c7a6501e6990e5b') { throw 'Unexpected official 0.3.72 asset.' }
Assert-NativeFooter $baseline

$clean = Join-Path $work.FullName 'Clean Path'
$cleanDir = '"/DIR=' + $clean + '"'
Invoke-Setup $Setup @('/VERYSILENT', $cleanDir)
Assert-Install $clean $Version
Remove-Installation $clean '/S'
Write-Host 'Fresh V3 and alias removal: same installed ID, no routing side effects.'

foreach ($kind in 'PathCache', 'Interactive', 'Hub', 'PathCacheLaunch') {
    # The disposable runner only. Distinguish the two theme captures.
    $personalize = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
    if (!(Test-Path $personalize)) { New-Item -Path $personalize -Force | Out-Null }
    New-ItemProperty $personalize -Name AppsUseLightTheme -PropertyType DWord -Value ([int]($kind -ne 'Interactive')) -Force | Out-Null
    $dir = Join-Path $work.FullName "$kind legacy Path"
    $dirArg = '"/DIR=' + $dir + '"'
    $profile = Join-Path $dir 'data\settings.toml'
    Invoke-Setup $baseline @('/silent', $dirArg)
    Assert-Install $dir '0.3.72'
    Add-Content -LiteralPath $profile -Value '# V3 pilot: keep existing 0.3.72 profile exactly'
    $profileHash = (Get-FileHash -LiteralPath $profile).Hash
    if ($kind -ne 'Hub') {
        Invoke-UpgradeUI $true $dir $kind
        Assert-Install $dir '0.3.72'
        if ((Get-FileHash -LiteralPath $profile).Hash -ne $profileHash) { throw 'Cancel altered the old profile.' }
        Invoke-UpgradeUI $false $dir $kind
    } else {
        # Same exact arguments as Hub's batch installer; no forced install location.
        Invoke-Setup $Setup $hubQuiet
    }
    Assert-Install $dir $Version
    if ($kind -eq 'PathCacheLaunch') {
        # Running Path is allowed to save the profile. For every other case check exact original bytes.
        $profileHash = (Get-FileHash -LiteralPath $profile).Hash
    } elseif (Get-Process -Name 'Path' -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq (Join-Path $dir 'current\Path.exe') }) {
        throw 'Unchecked update unexpectedly launched Path'
    }
    if ((Get-FileHash -LiteralPath $profile).Hash -ne $profileHash) { throw 'Upgrade altered the old profile.' }
    if ($kind -eq 'Interactive') {
        python "$PSScriptRoot/check-launch-paths.py" (Join-Path $dir 'current\Path.exe')
        if ($LASTEXITCODE) { throw 'Installed Path forwarding/launch smoke failed.' }
    }
    Remove-Installation $dir '/silent'
    if ((Get-FileHash -LiteralPath $profile).Hash -ne $profileHash) { throw 'Uninstall altered the old profile.' }
    Write-Host "$kind 0.3.72 -> ${Version}: ARP, AUMID, location and settings preserved; app removed cleanly."
}

if ($issues.Count) { throw ($issues -join '; ') }
