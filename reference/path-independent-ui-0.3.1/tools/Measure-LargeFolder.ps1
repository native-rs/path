param(
    [Parameter(Mandatory)] [string] $Executable,
    [Parameter(Mandatory)] [string] $Fixture,
    [Parameter(Mandatory)] [string] $OutputFile,
    [ValidateRange(1,1000)] [int] $Iterations = 24,
    [ValidateRange(1,10000000)] [int] $ExpectedFileCount = 100000,
    [string] $Revision,
    [string] $BuildProfile = 'release',
    [switch] $PrepareFixture,
    [switch] $CheckTabSwitch
)

$ErrorActionPreference = 'Stop'
$executablePath = (Resolve-Path -LiteralPath $Executable).Path
if ($PrepareFixture) { New-Item -ItemType Directory -Force -Path $Fixture | Out-Null }
$fixturePath = (Resolve-Path -LiteralPath $Fixture).Path
$large = Join-Path $fixturePath '100000'
$empty = Join-Path $fixturePath 'Empty'

Add-Type -AssemblyName System.Drawing
Add-Type -ReferencedAssemblies @([Drawing.Bitmap].Assembly.Location, [Drawing.Color].Assembly.Location) @'
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Globalization;
using System.IO;
using System.Runtime.InteropServices;

public sealed class PathListProbe : IDisposable
{
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    private delegate bool Visitor(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] private static extern bool EnumWindows(Visitor visitor, IntPtr data);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect bounds);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int command);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")] private static extern IntPtr SendMessage(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")] private static extern bool PrintWindow(IntPtr window, IntPtr hdc, uint flags);

    private readonly IntPtr window;
    private readonly Bitmap bitmap;
    private readonly Graphics graphics;
    private readonly double scale;

    public PathListProbe(IntPtr window, uint dpi)
    {
        this.window = window;
        this.scale = dpi / 96.0;
        GetWindowRect(window, out var dimensions);
        bitmap = new Bitmap(dimensions.Right - dimensions.Left, dimensions.Bottom - dimensions.Top);
        graphics = Graphics.FromImage(bitmap);
    }

    public static IntPtr Find(int pid)
    {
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

    public static void PrepareFixture(string directory, int count)
    {
        string[] extensions = { "txt", "md", "csv", "toml", "json" };
        Directory.CreateDirectory(directory);
        for (int i = 0; i < count; i++) {
            string name = "Document-" + i.ToString("D6", CultureInfo.InvariantCulture) + "." + extensions[i % extensions.Length];
            string path = Path.Combine(directory, name);
            if (File.Exists(path)) continue;
            using (var stream = new FileStream(path, FileMode.CreateNew, FileAccess.Write, FileShare.Read))
                stream.WriteByte(65);
        }
    }

    private int Px(int dip) => (int)Math.Round(dip * scale);

    public void Click(int x, int y)
    {
        IntPtr at = (IntPtr)((Px(y) << 16) | Px(x));
        SendMessage(window, 0x200, IntPtr.Zero, at);
        SendMessage(window, 0x201, (IntPtr)1, at);
        SendMessage(window, 0x202, IntPtr.Zero, at);
    }

    public void PostClick(int x, int y)
    {
        IntPtr at = (IntPtr)((Px(y) << 16) | Px(x));
        PostMessage(window, 0x200, IntPtr.Zero, at);
        PostMessage(window, 0x201, (IntPtr)1, at);
        PostMessage(window, 0x202, IntPtr.Zero, at);
    }

    public void Key(int key, int scan)
    {
        PostMessage(window, 0x100, (IntPtr)key, (IntPtr)(1 | (scan << 16)));
        PostMessage(window, 0x101, (IntPtr)key, (IntPtr)(0xc0000001L | (scan << 16)));
    }

    public void Type(string text)
    {
        foreach (char character in text)
            PostMessage(window, 0x102, (IntPtr)character, (IntPtr)1);
    }

    public void Sample()
    {
        var hdc = graphics.GetHdc();
        try {
            if (!PrintWindow(window, hdc, 2)) throw new InvalidOperationException("PrintWindow failed.");
        } finally {
            graphics.ReleaseHdc(hdc);
        }
    }

    public bool FirstRowHasText()
    {
        Color background = bitmap.GetPixel(Px(550), Px(183));
        int contrast = 0;
        for (int y = 172; y < 193; y += 2)
            for (int x = 278; x < 385; x += 2)
                if (Difference(background, bitmap.GetPixel(Px(x), Px(y))) > 45 && ++contrast > 12)
                    return true;
        return false;
    }

    public int FirstRowFill() => bitmap.GetPixel(Px(550), Px(183)).R;
    public int FirstTabFill() => bitmap.GetPixel(Px(179), Px(22)).R;

    private static int Difference(Color a, Color b) =>
        Math.Abs(a.R - b.R) + Math.Abs(a.G - b.G) + Math.Abs(a.B - b.B);

    public void Save(string path) => bitmap.Save(path, ImageFormat.Png);

    public void Dispose()
    {
        graphics.Dispose();
        bitmap.Dispose();
    }
}
'@

if ($PrepareFixture) {
    [void][IO.Directory]::CreateDirectory($empty)
    [PathListProbe]::PrepareFixture($large, $ExpectedFileCount)
}
$fileCount = [IO.Directory]::GetFiles($large).Length
if ($fileCount -ne $ExpectedFileCount -or [IO.Directory]::GetFileSystemEntries($empty).Length -ne 0) {
    throw "Expected a fixture with $ExpectedFileCount files and a separate empty directory."
}
$run = Join-Path $fixturePath ('run-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $run | Out-Null
$binary = Join-Path $run 'Path.exe'
Copy-Item -LiteralPath $executablePath -Destination $binary
Set-Content -LiteralPath (Join-Path $run 'path-settings.json') -Value '{"mica":false,"preview_on":false,"view":"details"}' -Encoding utf8NoBOM

function Wait-Row([bool] $Visible, [Diagnostics.Stopwatch] $Watch) {
    do {
        $probe.Sample()
        if ($probe.FirstRowHasText() -eq $Visible) {
            return $Watch.Elapsed.TotalMilliseconds
        }
        Start-Sleep -Milliseconds 5
    } while ($Watch.ElapsedMilliseconds -lt 10000)
    $probe.Save((Join-Path $run 'row-unexpected.png'))
    throw "File row visibility did not reach '$Visible' within 10 seconds. Capture is in $run."
}

function Set-Address([string] $From, [string] $To) {
    $probe.Click(830, 64)
    Start-Sleep -Milliseconds 180
    foreach ($character in $From.ToCharArray()) { $probe.Key(0x08, 0x0e) }
    $probe.Type($To)
}

function Measure-TabSwitch([string] $Target) {
    # The first tab stays on Empty while the second starts listing the target.
    $probe.Sample()
    $before = $probe.FirstTabFill()
    $probe.Save((Join-Path $run 'tab-before.png'))
    Set-Address $empty $Target
    $probe.Key(0x0d, 0x1c)
    $dispatch = [Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Milliseconds 12
    $probe.PostClick(117, 24)
    do {
        $probe.Sample()
        if ([Math]::Abs($before - $probe.FirstTabFill()) -ge 5 -and !$probe.FirstRowHasText()) {
            return [Math]::Round($dispatch.Elapsed.TotalMilliseconds, 2)
        }
        Start-Sleep -Milliseconds 5
    } while ($dispatch.ElapsedMilliseconds -lt 10000)
    $probe.Save((Join-Path $run 'tab-unexpected.png'))
    throw "Empty tab could not be activated after navigation began. Captures are in $run."
}

$launch = [Diagnostics.Stopwatch]::StartNew()
$process = Start-Process -FilePath $binary -ArgumentList @('--open-folder', ('"' + $empty + '"')) -WindowStyle Hidden -PassThru
$window = [IntPtr]::Zero
$probe = $null
try {
    do {
        if ($process.HasExited) { throw "Path exited with status $($process.ExitCode)." }
        $window = [PathListProbe]::Find($process.Id)
        if ($window -ne [IntPtr]::Zero) { break }
        Start-Sleep -Milliseconds 5
    } while ($launch.ElapsedMilliseconds -lt 10000)
    if ($window -eq [IntPtr]::Zero) { throw 'Path window was not found.' }
    $startup = $launch.Elapsed.TotalMilliseconds
    $dpi = [PathListProbe]::GetDpiForWindow($window)
    $width = [int](1120 * $dpi / 96)
    $height = [int](680 * $dpi / 96)
    [void][PathListProbe]::SetWindowPos($window, [IntPtr]::Zero, -$width-50, 0, $width, $height, 0x14)
    [void][PathListProbe]::ShowWindow($window, 4)
    Start-Sleep -Milliseconds 350
    $probe = [PathListProbe]::new($window, $dpi)
    $probe.Sample()
    if ($probe.FirstRowHasText()) { throw 'The benchmark did not start in the empty folder.' }
    $probe.Save((Join-Path $run 'empty.png'))

    # Create one pair of history entries, then use Back and Forward for repeatable navigation.
    Set-Address $empty $large
    Start-Sleep -Milliseconds 100
    $probe.Sample()
    $probe.Save((Join-Path $run 'address.png'))
    $probe.Key(0x0d, 0x1c)
    [void](Wait-Row $true ([Diagnostics.Stopwatch]::StartNew()))
    Start-Sleep -Milliseconds 2800
    $probe.Sample()
    $probe.Save((Join-Path $run 'complete.png'))

    $data = for ($sample = 1; $sample -le $Iterations; $sample++) {
        $probe.Click(35, 64)
        [void](Wait-Row $false ([Diagnostics.Stopwatch]::StartNew()))
        $navigation = [Diagnostics.Stopwatch]::StartNew()
        $probe.Click(76, 64)
        $firstRow = Wait-Row $true $navigation
        $before = $probe.FirstRowFill()
        $selection = [Diagnostics.Stopwatch]::StartNew()
        $probe.Key(0x28, 0x50)
        do {
            $probe.Sample()
            $selected = [Math]::Abs($before - $probe.FirstRowFill()) -ge 5
            if ($selected) { break }
            Start-Sleep -Milliseconds 5
        } while ($selection.ElapsedMilliseconds -lt 2000)
        if (!$selected) { throw "First row could not be selected in sample $sample." }
        $selectMs = $selection.Elapsed.TotalMilliseconds
        if ($sample -eq 1) { $probe.Save((Join-Path $run 'selected.png')) }
        [pscustomobject]@{
            sample = $sample
            firstRowMs = [Math]::Round($firstRow, 2)
            keyboardSelectionMs = [Math]::Round($selectMs, 2)
        }
        Start-Sleep -Milliseconds 1000
    }
    $times = @($data.firstRowMs | Sort-Object)
    $middle = [int][Math]::Floor($times.Count / 2)
    $median = if ($times.Count % 2 -eq 0) { ($times[$middle - 1] + $times[$middle]) / 2 } else { $times[$middle] }
    $disk = Get-Partition -DriveLetter ([IO.Path]::GetPathRoot($fixturePath)[0]) | Get-Disk
    $volume = Get-Volume -DriveLetter ([IO.Path]::GetPathRoot($fixturePath)[0])
    $os = Get-CimInstance Win32_OperatingSystem
    $cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
    $result = [ordered]@{
        recordedAt = (Get-Date).ToString('o')
        revision = $Revision
        buildProfile = $BuildProfile
        executableSha256 = (Get-FileHash -LiteralPath $binary).Hash
        fileCount = $fileCount
        fileContents = 'One byte per file, numbered synthetic names with alternating extensions'
        cache = 'Directory enumeration before the run; one unmeasured visit; one-second settling time after every visit'
        method = 'Back to an empty folder, Forward click to the first file-name pixels, then Down to a selection fill'
        viewportDip = @(1120,680)
        dpi = $dpi
        cpu = $cpu.Name.Trim()
        operatingSystem = "$($os.Caption) $($os.BuildNumber)"
        disk = "$($disk.FriendlyName) ($($disk.BusType))"
        fileSystem = $volume.FileSystem
        initialWindowHandleMs = [Math]::Round($startup, 2)
        observations = @($data)
        medianMs = [Math]::Round($median, 2)
        p95Ms = $times[[Math]::Ceiling($times.Count * 0.95) - 1]
        maxMs = $times[-1]
    }
    if ($CheckTabSwitch) {
        $probe.Click(35, 64)
        [void](Wait-Row $false ([Diagnostics.Stopwatch]::StartNew()))
        $probe.Click(244, 24)
        Start-Sleep -Milliseconds 250
        $switchLarge = Measure-TabSwitch $large
        $probe.Save((Join-Path $run 'tab-switch-large.png'))

        [void][PathListProbe]::PostMessage($window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
        if (!$process.WaitForExit(2000)) { $process.Kill(); $process.WaitForExit() }
        $probe.Dispose()
        $probe = $null
        $process = Start-Process -FilePath $binary -ArgumentList @('--open-folder', ('"' + $empty + '"')) -WindowStyle Hidden -PassThru
        $wait = [Diagnostics.Stopwatch]::StartNew()
        do {
            $window = [PathListProbe]::Find($process.Id)
            if ($window -ne [IntPtr]::Zero) { break }
            Start-Sleep -Milliseconds 10
        } while ($wait.ElapsedMilliseconds -lt 10000)
        if ($window -eq [IntPtr]::Zero) { throw 'Path window for the UNC check was not found.' }
        [void][PathListProbe]::SetWindowPos($window, [IntPtr]::Zero, -$width-50, 0, $width, $height, 0x14)
        [void][PathListProbe]::ShowWindow($window, 4)
        Start-Sleep -Milliseconds 250
        $probe = [PathListProbe]::new($window, $dpi)
        $probe.Click(244, 24)
        Start-Sleep -Milliseconds 250
        $missingShare = '\\127.0.0.1\PathBench-Missing-' + [guid]::NewGuid().ToString('N').Substring(0,8)
        $switchUnc = Measure-TabSwitch $missingShare
        $probe.Save((Join-Path $run 'tab-switch-unc.png'))
        $probe.Click(270, 24)
        Start-Sleep -Milliseconds 300
        $probe.Sample()
        $probe.Save((Join-Path $run 'unc.png'))
        $result.tabSwitch = [ordered]@{
            largeFolderMs = $switchLarge
            unavailableLoopbackShareMs = $switchUnc
            unavailableLoopbackShare = $missingShare
            method = 'Posted Enter in a second tab, waited 12 ms, then clicked the original Empty tab and observed its active fill'
        }
    }
    $result | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $OutputFile -Encoding utf8NoBOM
    [pscustomobject]@{
        file = $OutputFile
        sampleCount = $data.Count
        medianMs = $result.medianMs
        p95Ms = $result.p95Ms
        maxMs = $result.maxMs
        captures = $run
    } | Format-List
} finally {
    if ($null -ne $probe) { $probe.Dispose() }
    if (!$process.HasExited) {
        if ($window -ne [IntPtr]::Zero) {
            [void][PathListProbe]::PostMessage($window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
        }
        if (!$process.WaitForExit(2000)) { $process.Kill() }
    }
}
