# Windows desktop smoke for the exact local QA installers, through released Path.
param(
    [Parameter(Mandatory)][string]$Binary,
    [Parameter(Mandatory)][string]$CandidatePackages,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-f]{40}$')][string]$SourceCommit
)
$CompanionVersion='0.1.3'
$ErrorActionPreference='Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !$IsWindows) { throw 'Disposable Windows runner only' }
Add-Type -AssemblyName System.Windows.Forms,System.Drawing,UIAutomationClient,UIAutomationTypes
. "$PSScriptRoot/../ui.ps1"
$case=Join-Path $env:RUNNER_TEMP ("native-path-local-qa-"+$CompanionVersion)
$sampleDir=Join-Path $case 'handoff fixture'
$file=Join-Path $sampleDir 'standalone preview.txt'
$shots=Join-Path $env:RUNNER_TEMP ('path-local-handoff-ui/'+$CompanionVersion)
New-Item $sampleDir,$shots -ItemType Directory -Force | Out-Null
[IO.File]::WriteAllText($file,'Path preview, without an external program')
# Two harmless text files with different categories and enough weight for two large painted tiles.
[IO.File]::WriteAllText((Join-Path $sampleDir 'sizes.csv'),("1,2" + [char]10) * 4096)
[IO.File]::WriteAllText((Join-Path $sampleDir 'sizes.rs'),("//x" + [char]10) * 4096)
$apps=Join-Path $env:LOCALAPPDATA 'Programs\native\apps'
$flags=Join-Path $env:LOCALAPPDATA 'native\components'
$products=@('Peek','Find','Disk')
$proof=Get-Content (Join-Path $CandidatePackages 'proof.json') -Raw | ConvertFrom-Json
if ($proof.path_commit -cne $SourceCommit -or $proof.apps.Count -ne 3) {throw 'Expected three candidates from this commit'}
$queries=@{Peek='Preview file';Find='Search folder';Disk='Analyze folder sizes'}
$groups=@{Peek='File preview';Find='Search';Disk='Disk usage — handoff fixture'}
$owned=@{}
$classes=@{}
Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class CompanionWindow {
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr handle);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr handle, StringBuilder b, int len);
  public static string ClassOf(IntPtr handle) { var s = new StringBuilder(256); return GetClassName(handle,s,s.Capacity) != 0 ? s.ToString() : ""; }
}
'@
function PathOf($tool){Join-Path $apps ($tool.ToLowerInvariant()+'\'+$tool+'.exe')}
function FlagOf($tool){Join-Path $flags ('native.'+$tool.ToLowerInvariant()+'.off')}
function Running($tool) {
    $expected=[IO.Path]::GetFullPath((PathOf $tool))
    @(Get-Process -Name $tool -ErrorAction SilentlyContinue | Where-Object { $_.Path -and [IO.Path]::GetFullPath($_.Path) -eq $expected })
}
function EndExternal($tool) {
    foreach($p in @(Running $tool)) {
        [void]$p.CloseMainWindow()
        if (!$p.WaitForExit(3000)) { $p.Kill(); $p.WaitForExit() }
    }
}
function Wizard($program) {
    $p=Start-Process $program -ArgumentList '/silent' -PassThru
    try { if (!$p.WaitForExit(60000) -or $p.ExitCode -ne 0) { throw "Setup failed: $program" } }
    finally { $p.Dispose() }
}
function CaptureWindow($p,$name) {
    # Crop the actual observed window; preserve the application under keyboard test.
    $remember=$script:RF
    try { $script:RF=$p; Shot-Screen (Join-Path $shots ($name+'.png')) }
    finally { $script:RF=$remember }
}
function DirectBaseline($tool) {
    $target = if ($tool -eq 'Peek') { $file } else { $sampleDir }
    $p=Start-Process (PathOf $tool) -ArgumentList ('"'+$target+'"') -PassThru
    try {
        $clock=[Diagnostics.Stopwatch]::StartNew()
        do { $p.Refresh(); if($p.HasExited) { throw "$tool direct exit before visible UI" }
             if ($p.MainWindowHandle -ne 0 -and $p.Responding -and [CompanionWindow]::IsWindowVisible($p.MainWindowHandle)) {break}
             Start-Sleep -Milliseconds 180 } while($clock.Elapsed.TotalSeconds -lt 20)
        $h=$p.MainWindowHandle
        if($p.SessionId -ne (Get-Process -Id $PID).SessionId -or !$h -or !$p.Responding -or ![CompanionWindow]::IsWindowVisible($h)){ throw "$tool direct: missing visible same-session window" }
        $classes[$tool]=[CompanionWindow]::ClassOf($h)
        if(!$classes[$tool]) {throw 'No reference window class'}
        Start-Sleep -Milliseconds 800
        if([CompanionWindow]::GetForegroundWindow() -ne $h){throw "$tool direct: not foreground"}
        CaptureWindow $p ("direct-"+$tool)
        Write-Host "$tool direct: PID=$($p.Id) session=$($p.SessionId) class=$($classes[$tool]) title=$($p.MainWindowTitle) foreground=$([CompanionWindow]::GetForegroundWindow() -eq $h)"
    } finally { EndExternal $tool; $p.Dispose() }
}
function UiGroup($name) {
    $a=[System.Windows.Automation.AutomationElement]
    $root=$a::FromHandle($script:RF.MainWindowHandle)
    foreach($group in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,[System.Windows.Automation.PropertyCondition]::new($a::NameProperty,$name))) {
        if ($group.Current.ControlType -eq [System.Windows.Automation.ControlType]::Group -and !$group.Current.IsOffscreen) { return $group }
    }
    return $null
}
function Assert-PaintedDiskTiles($mode) {
    $clock=[Diagnostics.Stopwatch]::StartNew()
    $path=Join-Path $shots ("disk-map-painted-"+$mode+".png")
    $code=$sheet=$samples=0
    do {
        $group=UiGroup $groups['Disk']
        if ($null -eq $group) { throw 'Results group disappeared before map paint' }
        if ([CompanionWindow]::GetForegroundWindow() -ne $script:RF.MainWindowHandle) { throw 'Map proof requires foreground Path' }
        $b=$group.Current.BoundingRectangle
        $wr=Get-RFRect
        $desk=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds
        $left=[Math]::Max($wr.L,$desk.Left)
        $top=[Math]::Max($wr.T,$desk.Top)
        Shot-Screen $path
        $bmp=[System.Drawing.Bitmap]::new($path)
        try {
            # Restrict to the map to the right of the file list and exclude header/footer.
            $loX=[int][Math]::Max(0,$b.X + $b.Width * 0.57 - $left)
            $hiX=[int][Math]::Min($bmp.Width - 1,$b.Right - $left - 10)
            $loY=[int][Math]::Max(0,$b.Y + $b.Height * 0.17 - $top)
            $hiY=[int][Math]::Min($bmp.Height - 1,$b.Bottom - $top - 35)
            $code=$sheet=$samples=0
            for($y=$loY;$y -lt $hiY;$y+=6){for($x=$loX;$x -lt $hiX;$x+=6){
                $c=$bmp.GetPixel($x,$y); $samples++
                # Palette Code (cyan) and Spreadsheet (green), allowing alpha/background composition.
                if (([int]$c.G - $c.R) -gt 48 -and ([int]$c.B - $c.G) -gt 8) {$code++}
                if (([int]$c.G - $c.R) -gt 62 -and ([int]$c.G - $c.B) -gt 42) {$sheet++}
            }}
        } finally { $bmp.Dispose() }
        if ($samples -ge 120 -and $code -gt ($samples * .08) -and $sheet -gt ($samples * .08)) {
            Write-Host "Painted built-in disk map ($mode): $code code, $sheet spreadsheet of $samples sampled tiles-area pixels; foreground Path=$($script:RF.Id)."
            return
        }
        Start-Sleep -Milliseconds 160
    } while($clock.Elapsed.TotalSeconds -lt 8)
    throw "Disk map content was not visibly painted: $code cyan, $sheet green / $samples samples"
}
function Act($tool,$mode) {
    $profile=Join-Path $case "$mode-$tool"
    New-Item $profile -ItemType Directory -Force | Out-Null
    'language = "en"','theme = "light"','auto_update = false','catch_explorer_windows = false','run_in_background = false','dock_enabled = false','directlook_enabled = false','name_index = false','quick_setup_closed = true' | Set-Content (Join-Path $profile 'settings.toml') -Encoding utf8NoBOM
    $script:RF=Start-Process $Binary -ArgumentList ('"--select='+ $file +'"') -Environment @{PATH_CONFIG_DIR=$profile;RUSTYFILES_CONFIG_DIR=$profile;RUSTYFILES_MULTI_INSTANCE='1';RUSTYFILES_NO_INDEX='1'} -PassThru
    try {
        $clock=[Diagnostics.Stopwatch]::StartNew()
        do { $script:RF.Refresh(); if($script:RF.HasExited){throw 'Path exited'}; if($script:RF.MainWindowHandle -ne 0){break}; Start-Sleep -Milliseconds 150 } while($clock.Elapsed.TotalSeconds -lt 25)
        if (!$script:RF.MainWindowHandle) { throw 'Missing Path HWND' }
        Start-Sleep -Milliseconds 600
        Focus-RF
        if ([CompanionWindow]::GetForegroundWindow() -ne $script:RF.MainWindowHandle) { throw 'Path is not the foreground window; not sending keys' }
        Send-Keys '^+p' 300
        Send-Keys $queries[$tool] 220
        Send-Keys '{ENTER}' 100
        $clock.Restart()
        $ok=$false
        do {
            if($mode -eq 'enabled') {
                $seen=@(Running $tool | Where-Object {$_.SessionId -eq $script:RF.SessionId -and $_.MainWindowHandle -ne 0 -and $_.Responding -and [CompanionWindow]::IsWindowVisible($_.MainWindowHandle) -and [CompanionWindow]::ClassOf($_.MainWindowHandle) -eq $classes[$tool]})
                $ok=($seen.Count -eq 1 -and [CompanionWindow]::GetForegroundWindow() -eq $seen[0].MainWindowHandle)
            } else { $ok=$null -ne (UiGroup $groups[$tool]) }
            if ($ok) { break }; Start-Sleep -Milliseconds 200
        } while($clock.Elapsed.TotalSeconds -lt 20)
        if ($mode -eq 'enabled' -and $ok) { Start-Sleep -Milliseconds 800; CaptureWindow $seen[0] ("routed-"+$tool) } else { Shot-Screen (Join-Path $shots "$mode-$tool.png") }
        if (!$ok) { throw "$tool/${mode}: no expected window or visible built-in view from keyboard command" }
        if ($mode -eq 'enabled') {
            Write-Host "$tool enabled: real provider PID=$($seen[0].Id) HWND=$($seen[0].MainWindowHandle), Path PID=$($script:RF.Id), class=$($classes[$tool]), session=$($seen[0].SessionId), title=$($seen[0].MainWindowTitle), foreground=$([CompanionWindow]::GetForegroundWindow() -eq $seen[0].MainWindowHandle)"
        } else {
            if (@(Running $tool).Count) {throw "Started a provider in local mode: $tool/$mode"}
            if ($tool -eq 'Disk') { Assert-PaintedDiskTiles $mode }
            if ($tool -eq 'Peek') {
                Send-Keys '{ESC}' 300
                if ($script:RF.HasExited -or (UiGroup $groups[$tool])) { throw 'Escape did not dismiss only the local preview' }
            }
            Write-Host "$tool/$mode displayed '$($groups[$tool])' inside Path, zero external processes"
        }
    } finally { EndExternal $tool; Stop-RF }
}
foreach($t in $products) {
    if ((Test-Path (PathOf $t)) -or (Test-Path (FlagOf $t))) {throw "Expected clean desktop: $t"}
}
try {
    foreach($t in $products){Act $t 'absent'}
    foreach($t in $products){
        $entry=@($proof.apps | Where-Object { $_.slug -ceq $t.ToLowerInvariant() })
        if($entry.Count -ne 1 -or $entry[0].setup -cne "$t-Preview-Setup-$CompanionVersion-x64.exe") {throw "Unexpected candidate identity: $t"}
        $setup=Join-Path $CandidatePackages $entry[0].setup
        if ((Get-FileHash -LiteralPath $setup).Hash -ine $entry[0].sha256) {throw "Candidate installer digest mismatch: $t"}
        Wizard $setup
        $owned[$t]=Join-Path ([IO.Path]::GetDirectoryName((PathOf $t))) 'Uninstall.exe'
        if(!(Test-Path (PathOf $t)) -or !(Test-Path $owned[$t])){throw "Provider installation incomplete: $t"}
        if ((Get-FileHash -LiteralPath (PathOf $t)).Hash -ine $entry[0].exe_sha256) {throw "Installed executable differs from candidate: $t"}
        DirectBaseline $t
        Act $t 'enabled'
        New-Item $flags -ItemType Directory -Force | Out-Null
        New-Item (FlagOf $t) -ItemType File | Out-Null
        try { Act $t 'disabled' } finally { Remove-Item -LiteralPath (FlagOf $t) }
        Act $t 'enabled'
        Write-Host "$t re-enabled: real standalone foreground provider reacquired"
    }
} finally { foreach($t in $owned.Keys){ EndExternal $t; Wizard $owned[$t] } }
