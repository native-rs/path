param(
    [Parameter(Mandatory)] [string] $Binary,
    [Parameter(Mandatory)] [string] $Screenshots
)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Use an interactive disposable GitHub runner. This test never installs an update.'
}
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationTypes, UIAutomationClient
. "$PSScriptRoot/ui.ps1"
$Screenshots = [IO.Path]::GetFullPath($Screenshots)
New-Item -ItemType Directory -Force $Screenshots | Out-Null
$Root = Join-Path $env:RUNNER_TEMP ("path-toast-" + [guid]::NewGuid().ToString('N'))
$Folder = Join-Path $Root 'Update toast fixture'
New-Item -ItemType Directory -Force $Folder | Out-Null
function Find-ToastText([string] $Name) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($script:RF.MainWindowHandle)
    $query = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, $Name)
    $el = $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $query)
    if ($el -and !$el.Current.IsOffscreen -and !$el.Current.BoundingRectangle.IsEmpty) { return $el }
}
function Capture-Window([string] $Out, $Rect) {
    $screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bounds = [Drawing.Rectangle]::FromLTRB($Rect.L, $Rect.T, $Rect.R, $Rect.B)
    if (!$screen.Contains($bounds)) { throw "Path window not fully visible: $bounds" }
    $bmp = [Drawing.Bitmap]::new($bounds.Width, $bounds.Height)
    $g = [Drawing.Graphics]::FromImage($bmp)
    try {
        $g.CopyFromScreen($bounds.Left,$bounds.Top,0,0,$bmp.Size)
        $bmp.Save($Out, [Drawing.Imaging.ImageFormat]::Png)
        return $bmp
    } catch { $bmp.Dispose(); throw }
    finally { $g.Dispose() }
}

function Probe-Failure([string] $Scenario, [string] $Profile, [string] $Reason) {
    $out = Join-Path $Screenshots ("failure-" + $Scenario)
    @{ case=$Scenario; reason=$Reason; pid=$script:RF.Id; window=$script:RF.MainWindowTitle; source=$env:GITHUB_SHA } |
        ConvertTo-Json | Set-Content -LiteralPath "$out.json" -Encoding utf8NoBOM
    if (Test-Path -LiteralPath (Join-Path $Profile 'Path.log')) {
        Copy-Item -LiteralPath (Join-Path $Profile 'Path.log') -Destination "$out.log"
    }
    if ($script:RF.HasExited -or $script:RF.MainWindowHandle -eq [IntPtr]::Zero) { return }
    try { Shot-Screen "$out.png" } catch { Write-Warning $_ }
    try {
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($script:RF.MainWindowHandle)
        $els = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
        @($els | Select-Object -First 240 | ForEach-Object {
            @{ name=$_.Current.Name; id=$_.Current.AutomationId; type=$_.Current.ControlType.ProgrammaticName;
               bounds=$_.Current.BoundingRectangle.ToString(); offscreen=$_.Current.IsOffscreen }
        }) | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath "$out-uia.json" -Encoding utf8NoBOM
    } catch { Write-Warning $_ }
}

function Count-DominantColor($Img,$W,$R,[string] $Hex) {
    $wanted = [Drawing.ColorTranslator]::FromHtml($Hex)
    $x1=[Math]::Max(0,[int]$R.Left-$W.L+1); $x2=[Math]::Min($Img.Width-1,[int]$R.Right-$W.L-1)
    $y1=[Math]::Max(0,[int]$R.Top-$W.T+1); $y2=[Math]::Min($Img.Height-1,[int]$R.Bottom-$W.T-1)
    $match=0; $area=0
    for ($y=$y1; $y -le $y2; $y++) {
        for ($x=$x1; $x -le $x2; $x++) {
            $p = $Img.GetPixel($x,$y)
            if (([Math]::Abs([int]$p.R-[int]$wanted.R) + [Math]::Abs([int]$p.G-[int]$wanted.G) + [Math]::Abs([int]$p.B-[int]$wanted.B)) -le 15) {
                $match++
            }
            $area++
        }
    }
    if ($area -lt 50) { throw 'Empty color witness region' }
    return $match / $area
}
$report = @{
    binary_sha256 = (Get-FileHash -LiteralPath $Binary -Algorithm SHA256).Hash.ToLowerInvariant()
    source = $env:GITHUB_SHA
    product_patch = 'a9270bac674a821cebc7514817c52e21ace70a8f'
    test_exe_variant = 'Same product source; transient QA-only startup seam for existing fake updater'
    product_type = (Get-CimInstance Win32_OperatingSystem).ProductType
    os = (Get-CimInstance Win32_OperatingSystem).Caption
    entry_point = 'Path.exe main folder, built-in RUSTYFILES_FAKE_UPDATE=1, no install or real update'
    cases = @()
}
foreach ($case in @(
    @{name='light-blue'; theme='light'; accent='#2050A0'; bg='#FFFFFF'; edge='#DCDCDC'},
    @{name='light-rose'; theme='light'; accent='#B02275'; bg='#FFFFFF'; edge='#DCDCDC'},
    @{name='dark-blue'; theme='dark'; accent='#8EC5FF'; bg='#2C2C2C'; edge='#3A3A3A'}
)) {
    $view = Join-Path $Root $case.name
    New-Item -ItemType Directory $view | Out-Null
    @"
language = "en"
theme = "$($case.theme)"
accent_color = "$($case.accent)"
backdrop = "solid"
auto_update = true
catch_explorer_windows = false
run_in_background = false
dock_enabled = false
directlook_enabled = false
name_index = false
quick_setup_closed = true
restore_session = false
"@ | Set-Content -LiteralPath (Join-Path $view 'settings.toml') -Encoding utf8NoBOM
    $script:RF = Start-Process -FilePath $Binary -ArgumentList ('"' + $Folder + '"') -Environment @{
        PATH_CONFIG_DIR = $view
        RUSTYFILES_CONFIG_DIR = $view
        RUSTYFILES_MULTI_INSTANCE = '1'
        RUSTYFILES_NO_INDEX = '1'
        RUSTYFILES_NO_DOCK = '1'
        RUSTYFILES_FAKE_UPDATE = '1'
        PATH_QA_UPDATE_TOAST = '1'
    } -PassThru
    try {
        @{ case=$case.name; binary_sha256=$report.binary_sha256; pid=$script:RF.Id } | ConvertTo-Json |
            Set-Content -LiteralPath (Join-Path $Screenshots ("launch-" + $case.name + ".json")) -Encoding utf8NoBOM
        for ($i=0; $i -lt 180; $i++) {
            $script:RF.Refresh()
            if ($script:RF.HasExited) { throw 'Path exited early' }
            if ($script:RF.MainWindowHandle -ne [IntPtr]::Zero -and $script:RF.MainWindowTitle -like 'Update toast fixture*') { break }
            Start-Sleep -Milliseconds 100
        }
        if ($script:RF.MainWindowTitle -notlike 'Update toast fixture*') { throw 'The folder entry point did not open' }
        Focus-RF
        $w = Get-RFRect
        [void][U]::SetCursorPos($w.L+3,$w.T+3)
        $title = $null
        for ($i=0; $i -lt 220; $i++) {
            $title = Find-ToastText 'New version ready: Path 9.9.9'
            if ($title) { break }
            Start-Sleep -Milliseconds 100
        }
        if (!$title) { throw 'Visible Ready text not found; inspect fake-ready log marker and UIA tree' }
        $apply = Find-ToastText 'Restart'
        $later = Find-ToastText 'Later'
        if (!$apply -or !$later) { throw 'Missing toast actions' }
        Start-Sleep -Milliseconds 450
        $r = $title.Current.BoundingRectangle
        $a = $apply.Current.BoundingRectangle
        $l = $later.Current.BoundingRectangle
        if (!($r.Right -lt $a.Left -and $a.Right -lt $l.Left)) { throw 'Toast layout is broken or wrong controls were found' }
        $shot = Join-Path $Screenshots ("path-toast-" + $case.name + '.png')
        $bmp = Capture-Window $shot $w
        try {
            $fill = Count-DominantColor $bmp $w $r $case.bg
            $cta = Count-DominantColor $bmp $w $a $case.accent
            if ($fill -lt 0.30 -or $cta -lt 0.28) { throw "Toast palette is wrong: $($case.name), neutral $fill, action $cta" }
        } finally { $bmp.Dispose() }
        Click-At ([int](($l.Left+$l.Right)/2-$w.L)) ([int](($l.Top+$l.Bottom)/2-$w.T))
        if (Find-ToastText 'New version ready: Path 9.9.9') { throw 'Later did not dismiss that version' }
        $report.cases += @{theme=$case.theme; accent=$case.accent; background=$case.bg; background_pixel_fraction=$fill; accent_pixel_fraction=$cta; later_dismissed=$true}
        if (!$script:RF.CloseMainWindow() -or !$script:RF.WaitForExit(7000)) { throw 'Path did not close normally' }
    } catch {
        $why = $_
        try { Probe-Failure $case.name $view $why.Exception.Message } catch { Write-Warning $_ }
        throw $why
    } finally {
        if (!$script:RF.HasExited) { Stop-RF }
        $script:RF.Dispose()
        $script:RF = $null
    }
}
$report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $Screenshots 'toast-report.json') -Encoding utf8NoBOM
