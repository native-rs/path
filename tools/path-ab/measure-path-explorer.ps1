param(
  [Parameter(Mandatory)][string]$PathExe,
  [Parameter(Mandatory)][string]$Result,
  [Parameter(Mandatory)][string]$ExpectedBinarySha256,
  [Parameter(Mandatory)][string]$ExpectedLookSha256,
  [Parameter(Mandatory)][string]$ExpectedSeedSha256,
  [Parameter(Mandatory)][string]$Seed,
  [ValidateRange(1,20)][int]$Runs = 10,
  [ValidateSet("shipping-isolated","reduced-diagnostic")][string]$Profile = "shipping-isolated"
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -and $env:PATH_AB_DISPOSABLE_VM -ne '1') {
  throw 'This benchmark is restricted to a GitHub-hosted desktop or an explicitly marked disposable VM.'
}
$os = Get-CimInstance Win32_OperatingSystem
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -and ($os.ProductType -ne 1 -or [int]$os.BuildNumber -lt 22000)) {
  throw 'An installed local test needs a disposable Windows 11 client, not the user desktop.'
}
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase,System.Drawing
$refs = @([System.Windows.Automation.AutomationElement].Assembly.Location,
  [System.Windows.Automation.ControlType].Assembly.Location,[System.Windows.Rect].Assembly.Location,[Diagnostics.Process].Assembly.Location) | Select-Object -Unique
Add-Type -TypeDefinition (Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'PathAB.cs')) -ReferencedAssemblies $refs
[PathAB]::DpiAware()
$pathBinary = (Resolve-Path -LiteralPath $PathExe).Path
$stock = $Profile -eq 'shipping-isolated'
$assets = Split-Path -Parent $pathBinary
$look = Join-Path $assets 'directlook.exe'
$seed = (Resolve-Path -LiteralPath $Seed).Path
if ($stock -and ((Get-FileHash -LiteralPath $look -Algorithm SHA256).Hash -ne $ExpectedLookSha256 -or
  (Get-FileHash -LiteralPath $seed -Algorithm SHA256).Hash -ne $ExpectedSeedSha256)) {
  throw 'Wrong released companion or settings seed'
}
$explorerBinary = Join-Path $env:windir 'explorer.exe'
if ((Get-FileHash -LiteralPath $pathBinary -Algorithm SHA256).Hash -ne $ExpectedBinarySha256) {
  throw 'Wrong Path 0.3.78 binary'
}
$resultPath = [IO.Path]::GetFullPath($Result)
$tempRoot = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [IO.Path]::GetTempPath() }
$dir = Join-Path $tempRoot ('path-ab-' + [Guid]::NewGuid().ToString('N'))
$drive = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($tempRoot))
if ($drive.DriveFormat -ne 'NTFS' -or $drive.DriveType -ne 'Fixed') { throw 'Use a local NTFS fixture volume' }
$preferredWidth = 900; $preferredHeight = 650
$viewportTolerance = 4 # physical pixels, requires exact equal monitor DPI
$shell = New-Object -ComObject Shell.Application
$windowSpan = 2500 # Scroll-method diagnostic only, never compare with 60-second idle run.
$datasets = if ($stock) { @(10000) } else { @(1000,10000) }
$expectedHashes = @{
  1000 = '082d3adb7fbbbae757308338a4f521b3f621e9ee403e909f1a7cdc8f0896f013'
  10000 = '0980e182c89b9dd46e4157d05d237a0f7ba8bd5f58dfb29280c39b482567e4ed'
}
$instance = Split-Path -Leaf $dir
$cfg = Join-Path $dir 'path-config'
$log = [ordered]@{
  started_utc = [DateTime]::UtcNow.ToString('o')
  os = @{ caption = $os.Caption; build = $os.BuildNumber; product_type = $os.ProductType; filesystem = $drive.DriveFormat }
  cpu = @(Get-CimInstance Win32_Processor | ForEach-Object Name)
  physical_bytes = (Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory
  path = @{ version = '0.3.78'; setup_sha256='a79ec1761f24dcf6ffd45fe1cec8443ea3f485e6cba9e86267785ab2ecd76a60'; directlook_sha256=$ExpectedLookSha256; settings_seed_sha256=$ExpectedSeedSha256; sha256 = (Get-FileHash -LiteralPath $pathBinary).Hash.ToLowerInvariant(); package = 'verified exact installed public setup; scratch IPC and profile; stock settings seed; no shell integrations' }
  explorer = @{ version = (Get-Item -LiteralPath $explorerBinary).VersionInfo.FileVersion; sha256 = (Get-FileHash -LiteralPath $explorerBinary).Hash.ToLowerInvariant() }
  protocol = @{ profile = 'scroll-method-only'; shipping_isolated=$stock; preferred_client_width = $preferredWidth; preferred_client_height = $preferredHeight; client_tolerance_physical_px = $viewportTolerance; mode = 'Details, text-only; single-pane Path scratch config';
    isolation = 'Shipping seed keeps background/index/DirectLook defaults; binds index to the fixture and suppresses global hotkey via named scratch instance. Reduced diagnostic disables them.';
    input = 'one filename click (gate000002), actual selection verified via Path UIA / Explorer Shell.SelectedItems; foreground Page Down from verified named selection; forward viewport motion requires moved contiguous file range';
    probe = '20 ms target polling; verification uses accessibility on both apps and Explorer exact shell location with native folder mode or visible Details headers';
    cache = 'directory fixture prepared and verified before both; no claim of cold OS cache';
    new_window = 'fresh Path process versus normal shared Explorer shell (not process-cold Explorer); includes verified client sizing and separately records sizing time';
    warm = 'same running windows Navigate to fixture again; timing starts at Enter';
    memory = 'Shipping Path tree sampled every second, summed working sets may double-count shared pages. Shared Explorer is owning shell PID, not per-window. No GPU/cache allocation accounting.';
    cpu = 'Path Job Object tree plus owner samples; Explorer owner deltas include background shared work. Navigation phases: tree where applicable, owner otherwise.';
    idle_interval_ms = $windowSpan; idle_resource_claim_allowed=$false }
  fixtures = @(); window_checks = @(); viewports = @(); samples = @(); summary = @()
}
function Persist { $log | ConvertTo-Json -Depth 9 | Set-Content -LiteralPath $resultPath -Encoding UTF8 }
function Wait-Proof([scriptblock]$Predicate,[string]$Failure,[int]$Seconds=12) {
  $end = [DateTime]::UtcNow.AddSeconds($Seconds)
  do {
    try {
      $matched = & $Predicate
      # PowerShell coerces boxed IntPtr.Zero to true. A pending probe must
      # never complete the wait with HWND 0 (unlike Boolean false or $null).
      if ($matched -is [IntPtr]) {
        if ($matched -ne [IntPtr]::Zero) { return $matched }
      } elseif ($matched) { return $matched }
    } catch [System.Windows.Automation.ElementNotAvailableException] { }
    Start-Sleep -Milliseconds 20
  } while ([DateTime]::UtcNow -lt $end)
  throw $Failure
}
function File-Manifest([string]$Folder) {
  $entries = @(Get-ChildItem -LiteralPath $Folder -File | Sort-Object Name | ForEach-Object {
      '{0}|{1}|{2}' -f $_.Name,$_.Length,(Get-FileHash -LiteralPath $_.FullName).Hash.ToLowerInvariant()
  })
  $sha = [Security.Cryptography.SHA256]::Create()
  try {
    $digest = [BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes(($entries -join [char]10)))).Replace('-','').ToLowerInvariant()
    return [pscustomobject]@{ files = $entries.Count; sha256 = $digest }
  } finally { $sha.Dispose() }
}
function Find-Explorer([IntPtr]$H,[string]$Folder) {
  if ([PathAB]::Class($H) -ne 'CabinetWClass') { return $null }
  foreach ($w in @($shell.Windows())) {
    try {
      if ([IntPtr][long]$w.HWND -ne $H) { continue }
      $location = [string]$w.LocationURL
      if (!$location.StartsWith('file:',[StringComparison]::OrdinalIgnoreCase)) { continue }
      if ([Uri]::new($location).LocalPath.TrimEnd('\') -ieq $Folder.TrimEnd('\')) { return ,$w }
    } catch [System.Runtime.InteropServices.COMException] { }
  }
  return $null
}
function Snapshot([int]$ProcessId) {
  $p = Get-Process -Id $ProcessId -ErrorAction Stop
  [pscustomobject]@{ process_id=$ProcessId; cpu_ms=$p.TotalProcessorTime.TotalMilliseconds;
    private_bytes=$p.PrivateMemorySize64; working_set_bytes=$p.WorkingSet64;
    process_started_utc=$p.StartTime.ToUniversalTime().ToString('o') }
}
function Tree-Snapshot($Job, [int]$Owner) {
  if (!$Job) {
    $s = Snapshot $Owner
    return [ordered]@{ cpu_ms=$s.cpu_ms; private_bytes=$s.private_bytes; working_set_bytes=$s.working_set_bytes; processes=@('owner') }
  }
  $private = 0L; $ws = 0L; $images = @()
  foreach ($id in $Job.Pids()) {
    $p = Get-Process -Id $id -ErrorAction SilentlyContinue
    if (!$p) { continue }
    $private += $p.PrivateMemorySize64; $ws += $p.WorkingSet64
    $name = $p.ProcessName
    if ($name -ieq 'directlook' -and $p.Path -ine $look) { throw 'Unexpected DirectLook executable in the isolated process tree' }
    $images += $name
  }
  return [ordered]@{ cpu_ms=$Job.CpuMilliseconds(); private_bytes=$private; working_set_bytes=$ws; processes=$images }
}
function Start-Target([string]$Tool, [string]$Folder) {
  $psi = New-Object Diagnostics.ProcessStartInfo
  $psi.FileName = if ($Tool -eq 'Path') {$pathBinary} else {$explorerBinary}
  $psi.UseShellExecute = $false
  $psi.Arguments = '"' + $Folder + '"'
  if ($Tool -eq 'Path') {
    $psi.EnvironmentVariables['RUSTYFILES_CONFIG_DIR'] = $cfg
    $psi.EnvironmentVariables['PATH_CONFIG_DIR'] = $cfg
    $psi.EnvironmentVariables['RUSTYFILES_MULTI_INSTANCE'] = '1'
    $psi.EnvironmentVariables['RUSTYFILES_NO_DOCK'] = '1'
    $psi.EnvironmentVariables['RUSTYFILES_NO_INDEX'] = '1'
    $psi.EnvironmentVariables['RUSTYFILES_MUTE'] = '1'
  }
  [Diagnostics.Process]::Start($psi)
}
function Find-New([string]$Tool,[string]$Folder,[IntPtr[]]$Before,[int]$ChildId) {
  $leaf = Split-Path -Leaf $Folder
  $matches = @()
  foreach ($h in [PathAB]::Visible()) {
    if ($h -eq [IntPtr]::Zero -or $h -in $Before) { continue } # Before includes hidden and minimized top-level HWNDs.
    if ($Tool -eq 'Path') {
      if ([PathAB]::Owner($h) -eq $ChildId -and [PathAB]::Caption($h).Contains($leaf)) { $matches += $h }
    } elseif ([PathAB]::Caption($h).Contains($leaf) -and (Find-Explorer $h $Folder)) { $matches += $h }
  }
  if ($matches.Count -eq 1) { return $matches[0] }
  return $null
}
function Confirm-TrialWindow([string]$Tool,[IntPtr]$H,[int]$Owner,[string]$Folder,[string]$Stage) {
  $check = [ordered]@{ phase=$Stage; hwnd=$H.ToInt64(); owner=$Owner; exact_fixture_confirmed=$false }
  $log.window_checks += $check
  if ($H -eq [IntPtr]::Zero -or $Owner -le 0) { throw 'No real HWND and owner were found for the exact fixture' }
  $null = Wait-Proof {
    if (![PathAB]::IsWindow($H) -or ![PathAB]::IsWindowVisible($H) -or [PathAB]::Owner($H) -ne $Owner) { return $false }
    if ($Tool -eq 'Explorer') { return [bool](Find-Explorer $H $Folder) }
    return [PathAB]::Caption($H).Contains((Split-Path -Leaf $Folder))
  } 'The new window did not retain the exact fixture location and owner before sizing'
  $check.exact_fixture_confirmed = $true
}
function Viewport-Record([PathAB+Viewport]$v) {
  return [ordered]@{
    width=$v.Width; height=$v.Height; dpi=$v.Dpi; client_origin=@($v.Origin.X,$v.Origin.Y);
    frame=@($v.Frame.Left,$v.Frame.Top,$v.Frame.Right,$v.Frame.Bottom);
    monitor_work_area=@($v.Work.Left,$v.Work.Top,$v.Work.Right,$v.Work.Bottom);
    visible=$v.Visible; minimized=$v.Minimized; maximized=$v.Maximized; fully_contained=$v.Contained();
    resize_attempts=$v.Attempts; resize_win32_error=$v.LastError
  }
}
function Set-TrialViewport([IntPtr]$H,[int]$Owner,[int]$Width,[int]$Height,[string]$Stage) {
  $initial = [PathAB]::ReadViewport($H)
  $timer = [Diagnostics.Stopwatch]::StartNew()
  $observed = [PathAB]::FitClient($H,$Owner,$Width,$Height,$viewportTolerance)
  $timer.Stop()
  $record = [ordered]@{ phase=$Stage; hwnd=$H.ToInt64(); owner=$Owner; goal_width=$Width; goal_height=$Height;
    before=(Viewport-Record $initial); after=(Viewport-Record $observed); fit_ms=$timer.Elapsed.TotalMilliseconds }
  $log.viewports += $record
  return $observed
}
function Explorer-Details([IntPtr]$H,$Window,[PathAB+PT]$First) {
  $mode = [PathAB]::ExplorerViewMode($Window.PSObject.BaseObject,$H)
  if ($mode -eq 4) { return 'native-folder-view' }
  if ($mode -ne 0) { return $null } # a known non-Details view must never pass
  if ([PathAB]::ExplorerDetailsColumns($H,$First) -ge 3) { return 'visible-details-columns' }
  return $null
}
function Ready([string]$Tool,[IntPtr]$H,[string]$Folder,[PathAB+Viewport]$Viewport) {
  if ([PathAB]::GetForegroundWindow() -ne $H -or ![PathAB]::HasClientSize($H,$Viewport.Width,$Viewport.Height,$Viewport.Dpi,0)) { return $null }
  if ($Tool -eq 'Explorer') {
    $w = Find-Explorer $H $Folder
    if (!$w) { return $null }
  } elseif (![PathAB]::Caption($H).Contains((Split-Path -Leaf $Folder))) { return $null }
  $first = [PathAB]::VisibleRow($H,'gate000000')
  if (!$first) { return $null }
  if ($Tool -eq 'Explorer') {
    if (!(Explorer-Details $H $w $first)) { return $null }
  } else {
    # The pinned scratch config selects Details. Verify actual compact vertical
    # rows too; a Grid or Photos first tile is not sufficient proof.
    $second = [PathAB]::VisibleRow($H,'gate000001')
    $rowLimit = 44 * [PathAB]::GetDpiForWindow($H) / 96
    if (!$second -or $second.Y -le $first.Y -or $second.Y-$first.Y -gt $rowLimit -or [Math]::Abs($second.X-$first.X) -gt 18) { return $null }
  }
  return $first
}
function Scroll-Range([IntPtr]$H,[PathAB+Viewport]$Viewport) {
  if ([PathAB]::GetForegroundWindow() -ne $H -or ![PathAB]::HasClientSize($H,$Viewport.Width,$Viewport.Height,$Viewport.Dpi,0)) { return $null }
  $rows = @([PathAB]::VisibleFixtureRows($H))
  if ($rows.Count -lt 3) { return $null }
  for ($j=1; $j -lt $rows.Count; $j++) {
    if ($rows[$j].Index -ne ($rows[$j-1].Index+1) -or $rows[$j].Point.Y -le $rows[$j-1].Point.Y) { return $null }
  }
  return [pscustomobject]@{ first=$rows[0].Index; last=$rows[-1].Index; count=$rows.Count; items=$rows }
}
function Range-Evidence($Range) {
  return [ordered]@{ first=$Range.first; last=$Range.last; visible_count=$Range.count }
}
function Scroll-Advanced($Before,$After) {
  # Require genuine movement at both viewport edges, not only an item becoming
  # selected or a partially visible end row being rounded differently.
  return ($After.first -ge ($Before.first+2) -and $After.last -ge ($Before.last+2))
}
function Exact-Selection([string]$Tool,[IntPtr]$H,[string]$Folder,[int]$Index) {
  if ([PathAB]::GetForegroundWindow() -ne $H) { return $false }
  if ($Tool -eq 'Path') { return [PathAB]::IsFileSelected($H,$Index) }
  $w=Find-Explorer $H $Folder
  if (!$w) { return $false }
  try {
    $items=$w.Document.SelectedItems()
    if (!$items -or $items.Count -ne 1) {return $false}
    return [string]$items.Item(0).Path -ieq (Join-Path $Folder ('gate{0:D6}.txt' -f $Index))
  } catch {return $false}
}
function Phase-Cpu($Job,[int]$Owner) {
  if ($Job) { return $Job.CpuMilliseconds() }; return (Snapshot $Owner).cpu_ms
}
function Close-Proven([string]$Tool,[IntPtr]$H,[int]$Owner,[string[]]$AllowedFolders) {
  if ($H -eq [IntPtr]::Zero -or ![PathAB]::IsWindow($H) -or [PathAB]::Owner($H) -ne $Owner) { return }
  if ($Tool -eq 'Explorer') {
    $ours = $false
    foreach ($f in $AllowedFolders) { if (Find-Explorer $H $f) { $ours=$true; break } }
    if (!$ours) { return }
  }
  $null = [PathAB]::Close($H,$Owner)
  $null = Wait-Proof { ![PathAB]::IsWindow($H) } 'Our identified test window did not close normally; no process was killed.'
}
try {
  $null = New-Item -ItemType Directory -Path $cfg
  $settingsPath = Join-Path $cfg 'settings.toml'
  if ($stock) {
    (Get-Content -LiteralPath $seed -Raw).TrimEnd() | Set-Content -LiteralPath $settingsPath -Encoding ASCII
  }
  @'
restore_session = false
star_asked = true
starts = 1
adaptive_offered = true
default_view = "details"
default_group = "none"
preview_open = false
'@ | Add-Content -LiteralPath $settingsPath -Encoding ASCII
  if (!$stock) {
    @'
run_in_background = false
name_index = false
directlook_enabled = false
auto_update = false
show_thumbnails = false
'@ | Add-Content -LiteralPath $settingsPath -Encoding ASCII
  }
  # The physical path is intentionally unique; manifests use relative names and bytes only.
  $anchor = Join-Path $dir 'ab-anchor'
  $null = New-Item -ItemType Directory -Path $anchor
  [IO.File]::WriteAllBytes((Join-Path $anchor 'anchor000000.txt'),[byte[]](42))
  foreach ($count in $datasets) {
    $folder = Join-Path $dir ("ab-$count")
    $null = New-Item -ItemType Directory -Path $folder
    for ($i=0; $i -lt $count; $i++) {
      $filename = 'gate{0:D6}.txt' -f $i
      [IO.File]::WriteAllBytes((Join-Path $folder $filename),[Text.Encoding]::ASCII.GetBytes($filename))
    }
    $manifest = File-Manifest $folder
    if ($manifest.files -ne $count -or $manifest.sha256 -ne $expectedHashes[$count]) { throw 'Fixture did not match the pinned byte manifest' }
    $log.fixtures += @{ files=$count; sha256=$manifest.sha256 }
    Persist

    # Calibration only: change the view of our temporary folder, never global Explorer defaults.
    $before = [PathAB]::TopLevelWindows()
    $proc = Start-Target 'Explorer' $folder
    $cal = Wait-Proof { Find-New 'Explorer' $folder $before $proc.Id } 'Cannot identify Explorer calibration window at exact folder'
    $calOwner = [PathAB]::Owner($cal)
    try {
      Confirm-TrialWindow 'Explorer' $cal $calOwner $folder 'explorer-calibration'
      $calSize = Set-TrialViewport $cal $calOwner $preferredWidth $preferredHeight 'explorer-calibration'
      # Stay near the preferred geometry. This fails instead of benchmarking an
      # arbitrarily small/large window. Both tools must then match this actual size.
      if (!$calSize.Contained() -or $calSize.Width -lt 840 -or $calSize.Width -gt 924 -or
          $calSize.Height -lt 600 -or $calSize.Height -gt 674) {
        throw ('Cannot calibrate Explorer at a fully visible client near 900x650: ' + ((Viewport-Record $calSize) | ConvertTo-Json -Compress))
      }
      $log.fixtures[-1]['viewport_target'] = Viewport-Record $calSize
      $null = Wait-Proof { [PathAB]::Focus($cal) -and (Find-Explorer $cal $folder) } 'Cannot focus the identified Explorer calibration window'
      $calRow = Wait-Proof { [PathAB]::VisibleRow($cal,'gate000000') } 'Explorer calibration did not render the first fixture file'
      $view = Find-Explorer $cal $folder
      if (!$view) { throw 'Explorer calibration window left the fixture before Details could be selected' }
      if (!(Explorer-Details $cal $view $calRow)) {
        # Microsoft's File Explorer Details shortcut, sent once to the proven
        # fixture window only. No Folder Options, registry, or other folders.
        [PathAB]::Details($cal)
      }
      $evidence = Wait-Proof {
        $visible = [PathAB]::VisibleRow($cal,'gate000000')
        $current = Find-Explorer $cal $folder
        if ($visible -and $current -and [PathAB]::GetForegroundWindow() -eq $cal -and
            [PathAB]::HasClientSize($cal,$calSize.Width,$calSize.Height,$calSize.Dpi,0)) {
          Explorer-Details $cal $current $visible
        }
      } 'Explorer Details unavailable: neither the active folder view nor visible column headers proved Details'
      $log.fixtures[-1]['explorer_details_calibration'] = $evidence
      Persist
    } finally { Close-Proven 'Explorer' $cal $calOwner @($folder) }

    for ($i=-1; $i -lt $Runs; $i++) {
      $order = if ($i % 2 -eq 0) { @('Path','Explorer') } else { @('Explorer','Path') }
      $pairViewport = $null
      foreach ($tool in $order) {
        $h = [IntPtr]::Zero; $owner = 0; $job = $null
        try {
          $before = [PathAB]::TopLevelWindows()
          $early = @{}
          if ($tool -eq 'Explorer') {
            Get-Process explorer -ErrorAction SilentlyContinue | ForEach-Object { $early[$_.Id] = Snapshot $_.Id }
          }
          $started = [DateTime]::UtcNow.ToString('o')
          Write-Host "Running $Profile / $count files / $tool / pair $($i+1)"
          $fresh = [Diagnostics.Stopwatch]::StartNew()
          if ($stock -and $tool -eq 'Path') {
            $job = [PathAB+PathJob]::Start($pathBinary,$folder,@("RUSTYFILES_CONFIG_DIR=$cfg","PATH_CONFIG_DIR=$cfg",
              "RUSTYFILES_INSTANCE=$instance","RUSTYFILES_LOOK_INSTANCE=$instance","RUSTYFILES_INDEX=1",
              "RUSTYFILES_INDEX_ROOTS=$folder","RUSTYFILES_NO_DOCK=1","RUSTYFILES_MUTE=1"))
            $proc = $job
          } else { $proc = Start-Target $tool $folder }
          $h = Wait-Proof { Find-New $tool $folder $before $proc.Id } 'Target did not open a new uniquely identified window'
          $owner = [PathAB]::Owner($h)
          Confirm-TrialWindow $tool $h $owner $folder "$tool pair $($i+1)"
          $goal = if ($pairViewport) { $pairViewport } else { $calSize }
          $view = Set-TrialViewport $h $owner $goal.Width $goal.Height "$tool pair $($i+1)"
          $null = Wait-Proof { [PathAB]::Focus($h) } 'Cannot safely make benchmark window foreground'
          # Observe again after activation (DPI/window chrome can settle asynchronously).
          $view = [PathAB]::ReadViewport($h)
          $log.viewports[-1]['after_focus'] = Viewport-Record $view
          if (!$view.Matches($calSize.Width,$calSize.Height,$calSize.Dpi,$viewportTolerance) -or
              ($pairViewport -and !$view.Matches($pairViewport.Width,$pairViewport.Height,$pairViewport.Dpi,$viewportTolerance))) {
            throw ('Unmatched or clipped trial viewport: ' + ((Viewport-Record $view) | ConvertTo-Json -Compress))
          }
          $pairViewport = $view
          $dpi = $view.Dpi
          $null = Wait-Proof { Ready $tool $h $folder $view } 'Exact first data row was not visible, focused and in matched mode'
          $fresh.Stop()
          $atReady = Snapshot $owner
          $freshCpu = if ($early.ContainsKey($owner)) { $atReady.cpu_ms-$early[$owner].cpu_ms } else { $atReady.cpu_ms }
          $freshTreeCpu=if($job){$job.CpuMilliseconds()}else{$freshCpu}
          # Measure the actual first user selection separately, before the idle interval.
          # The expected visible count is explicit; no count inferred from the number on disk.
          $initialRows=Wait-Proof { Scroll-Range $h $view } 'No consecutive visible rows from the exact Details window'
          if ($initialRows.first -ne 0 -or $initialRows.last -lt 2){throw 'Initial visible range is not the top of the sorted fixture'}
          $initialSpan=Range-Evidence $initialRows
          $selectionStatus='not-verified'; $selectionReason=$null; $selectionMs=$null; $selectionCpu=$null
          try {
            if (Exact-Selection $tool $h $folder 2){throw 'Target file was already selected before the first user click'}
            $point=[PathAB]::NameHit($h,2)
            if (!$point){throw 'No unambiguous click point over the exact filename'}
            $preSelect=Phase-Cpu $job $owner
            $selectTimer=[Diagnostics.Stopwatch]::StartNew()
            [PathAB]::Click($h,$point)
            $null=Wait-Proof {
              if ((Exact-Selection $tool $h $folder 2) -and [PathAB]::HasClientSize($h,$view.Width,$view.Height,$view.Dpi,0)){return $true}
              return $false
            } 'First filename click did not prove the actual file selection' 5
            $selectTimer.Stop()
            $selectionMs=$selectTimer.Elapsed.TotalMilliseconds
            $selectionCpu=(Phase-Cpu $job $owner)-$preSelect
            $selectionStatus='verified'
          } catch {$selectionReason=$_.Exception.Message}
          $idle = @()
          $idleClock = [Diagnostics.Stopwatch]::StartNew()
          do {
            $sample = Tree-Snapshot $job $owner
            $sample.at_ms = $idleClock.Elapsed.TotalMilliseconds
            $idle += $sample
            if ($idleClock.ElapsedMilliseconds -ge $windowSpan) { break }
            Start-Sleep -Milliseconds 1000
          } while ($true)
          $preIdle = $idle[0]; $postIdle = $idle[-1]
          if ($stock -and $tool -eq 'Path' -and !(@($idle | ForEach-Object {$_.processes}) -contains 'directlook')) {
            throw 'Stock DirectLook companion was not observed; refusing reduced-mode resource claim'
          }

          if (!([PathAB]::ReadViewport($h)).Matches($view.Width,$view.Height,$view.Dpi,0)) {
            throw 'Viewport changed during idle; the core matched timing/resource trial is invalid'
          }
          # Commit validated fresh+idle evidence before optional interactions.
          # Failed warm/scroll proof cannot erase it or fabricate a timing.
          $record = [ordered]@{
            dataset_files=$count; fixture_sha256=$manifest.sha256; tool=$tool; pair=$i+1; pair_position=([array]::IndexOf($order,$tool)+1);
            started_utc=$started; core_finished_utc=[DateTime]::UtcNow.ToString('o'); hwnd=$h.ToInt64(); dpi=$dpi;
            client_width=$view.Width; client_height=$view.Height; viewport_fit_ms=$log.viewports[-1].fit_ms;
            explorer_shared_owner_baseline=($tool -eq 'Explorer' -and $early.ContainsKey($owner));
            first_visible_stem='gate000000'; ready_range=$initialSpan; owner_started_utc=$atReady.process_started_utc; fresh_ms=$fresh.Elapsed.TotalMilliseconds; fresh_cpu_ms=$freshCpu; fresh_tree_cpu_ms=$freshTreeCpu;
            selection_status=$selectionStatus; selection_proof=if($tool -eq 'Explorer'){'Shell.SelectedItems exact path'}else{'UIA SelectionItem.IsSelected exact name'}; selection_reason=$selectionReason; first_selection_target='gate000002.txt'; first_selection_ms=$selectionMs; first_selection_cpu_ms=$selectionCpu;
            idle_cpu_ms=$postIdle.cpu_ms-$preIdle.cpu_ms; idle_private_bytes=$postIdle.private_bytes; idle_working_set_bytes=$postIdle.working_set_bytes;
            idle_observations=$idle; idle_peak_private_bytes=($idle.private_bytes | Measure-Object -Maximum).Maximum;
            idle_peak_working_set_bytes=($idle.working_set_bytes | Measure-Object -Maximum).Maximum;
            explorer_private_delta_since_before_open=if ($early.ContainsKey($owner)) {$postIdle.private_bytes-$early[$owner].private_bytes} else {$null}
            explorer_ws_delta_since_before_open=if ($early.ContainsKey($owner)) {$postIdle.working_set_bytes-$early[$owner].working_set_bytes} else {$null}
            explorer_private_before_open=if ($early.ContainsKey($owner)) {$early[$owner].private_bytes} else {$null}
            explorer_ws_before_open=if ($early.ContainsKey($owner)) {$early[$owner].working_set_bytes} else {$null}
            warm_status='pending'; warm_ms=$null; warm_cpu_ms=$null;
            scroll_status='pending'; scroll_ms=$null; scroll_cpu_ms=$null
          }
          if ($i -ge 0) { $log.samples += $record; Persist }
          if ($i -eq 0 -and [PathAB]::GetForegroundWindow() -eq $h) {
            $frame=[PathAB]::ReadViewport($h)
            $shot=[Drawing.Bitmap]::new($frame.Width,$frame.Height)
            $g=[Drawing.Graphics]::FromImage($shot)
            try{
              $g.CopyFromScreen($frame.Origin.X,$frame.Origin.Y,0,0,$shot.Size)
              $shot.Save((Join-Path ([IO.Path]::GetDirectoryName($resultPath)) "path-ab-$count-$tool.png"),[Drawing.Imaging.ImageFormat]::Png)
            }finally{$g.Dispose();$shot.Dispose()}
          }
          try {
            [PathAB]::Address($h,$anchor); [PathAB]::Enter($h)
            $null = Wait-Proof {
              if ($tool -eq 'Explorer' -and !(Find-Explorer $h $anchor)) { return $null }
              if ($tool -eq 'Path' -and ![PathAB]::Caption($h).Contains('ab-anchor')) { return $null }
              [PathAB]::VisibleRow($h,'anchor000000')
            } 'Warm navigation setup could not prove anchor folder'
            [PathAB]::Address($h,$folder)
            $preWarm = Phase-Cpu $job $owner
            $warm = [Diagnostics.Stopwatch]::StartNew()
            [PathAB]::Enter($h)
            $null = Wait-Proof { Ready $tool $h $folder $view } 'Warm navigation did not prove exact visible child'
            $warm.Stop(); $postWarm = Phase-Cpu $job $owner
            $record.warm_ms = $warm.Elapsed.TotalMilliseconds
            $record.warm_cpu_ms = $postWarm-$preWarm
            $record.warm_status = 'verified'
          } catch {
            $record.warm_status = 'not-verified'
            $record['warm_reason'] = $_.Exception.Message
          }
          if ($record.warm_status -ne 'verified') {
            $record.scroll_status = 'not-run-warm-unverified'
          } else {
            try {
              $visible = Wait-Proof { Scroll-Range $h $view } 'No consecutive Details row range from UI Automation' 4
              if ($visible.first -ne 0) { throw 'Scroll trial did not begin at the top of the exact sorted fixture' }
              $target = $visible.items[-1]
              $record['scroll_click_index'] = $target.Index
              $point=[PathAB]::NameHit($h,2)
              if (!$point){throw 'No unambiguous click point for known visible starting filename'}
              [PathAB]::Click($h,$point)
              $null=Wait-Proof {Exact-Selection $tool $h $folder 2} 'Could not verify start of keyboard selection sequence' 4
              for($j=2;$j -lt $target.Index;$j++){
                [PathAB]::Down($h)
                $next=$j+1
                $null=Wait-Proof {Exact-Selection $tool $h $folder $next} "Down failed to select expected row $next" 3
              }
              $record['scroll_preparation']='verified physical click row 2 then real Down until last fully visible row'
              $beforeScroll = Wait-Proof {
                $span = Scroll-Range $h $view
                if (!$span -or !(Exact-Selection $tool $h $folder $target.Index)) { return $null }
                return $span
              } 'Could not verify exact selection on the last visible file row' 4
              if ($beforeScroll.first -gt 1) { throw 'Keyboard preparation moved too far to validate the original scroll baseline' }
              $record['scroll_before'] = Range-Evidence $beforeScroll
              $record['scroll_foreground_before'] = ([PathAB]::GetForegroundWindow() -eq $h)
              $preScroll = Phase-Cpu $job $owner
              $scroll = [Diagnostics.Stopwatch]::StartNew()
              [PathAB]::PageDown($h)
              $afterScroll = Wait-Proof {
                $span = Scroll-Range $h $view
                if ($span) {
                  $record['scroll_last_observed'] = Range-Evidence $span
                  if (Scroll-Advanced $beforeScroll $span) { return $span }
                }
              } 'Page Down did not prove forward motion at both visible fixture-row boundaries' 4
              $scroll.Stop(); $postScroll = Phase-Cpu $job $owner
              $postViewport = [PathAB]::ReadViewport($h)
              $log.viewports[-1]['after_scroll'] = Viewport-Record $postViewport
              if (!$postViewport.Matches($view.Width,$view.Height,$view.Dpi,0) -or [PathAB]::Owner($h) -ne $owner) { throw 'Viewport or ownership changed during input; scroll timing rejected' }
              if ($tool -eq 'Explorer' -and !(Find-Explorer $h $folder)) { throw 'Explorer scroll target no longer describes the exact fixture' }
              $record['scroll_after'] = Range-Evidence $afterScroll
              $record.scroll_ms = $scroll.Elapsed.TotalMilliseconds
              $record.scroll_cpu_ms = $postScroll-$preScroll
              $record.scroll_status = 'verified'
            } catch {
              $record.scroll_status = 'not-verified'
              $record['scroll_reason'] = $_.Exception.Message
            }
          }
          $record['finished_utc'] = [DateTime]::UtcNow.ToString('o')
          if ($i -ge 0) { Persist }
          Write-Host "$tool pair $($i+1): fresh/idle verified, visible_rows=$($record.ready_range.visible_count), selected=$($record.selection_status), warm=$($record.warm_status), scroll=$($record.scroll_status)"
          if ($record.selection_status -ne 'verified') { Write-Host "  selection: $($record.selection_reason)" }
          if ($record.warm_status -ne 'verified') { Write-Host "  warm: $($record.warm_reason)" }
          if ($record.scroll_status -eq 'not-verified') { Write-Host "  scroll: $($record.scroll_reason)" }
        } finally {
          try {
            if ($h -ne [IntPtr]::Zero) { Close-Proven $tool $h $owner @($folder,$anchor) }
          } finally {
            if ($job) { $job.Dispose() }
          }
          Start-Sleep -Milliseconds 300
        }
      }
    }
    if ((File-Manifest $folder).sha256 -ne $manifest.sha256) { throw 'Read-only fixture changed during the benchmark' }
  }
  function Median([double[]]$Values) {
    $v=@($Values|Sort-Object); $m=[int][Math]::Floor($v.Count/2)
    if ($v.Count%2) { return $v[$m] }; return ($v[$m-1]+$v[$m])/2
  }
  function P95([double[]]$Values){
    $v=@($Values|Sort-Object);return $v[[int][Math]::Ceiling($v.Count*0.95)-1]
  }
  $optionalGaps=$false
  foreach ($count in $datasets) {
    $rows = @($log.samples | Where-Object {$_.dataset_files -eq $count})
    $warmPairs=@()
    $scrollPairs=@()
    $selectionPairs=@()
    foreach ($pair in 1..$Runs) {
      $both = @($rows | Where-Object {$_.pair -eq $pair})
      if ($both.Count -ne 2) { throw 'Core pair missing; refusing dataset summary' }
      if (@($both | Where-Object {$_.selection_status -eq 'verified'}).Count -eq 2) { $selectionPairs += $pair }
      if (@($both | Where-Object {$_.warm_status -eq 'verified'}).Count -eq 2) { $warmPairs += $pair }
      if (@($both | Where-Object {$_.scroll_status -eq 'verified'}).Count -eq 2) { $scrollPairs += $pair }
    }
    if ($warmPairs.Count -lt $Runs -or $scrollPairs.Count -lt $Runs -or $selectionPairs.Count -lt $Runs) { $optionalGaps=$true }
    foreach ($tool in 'Path','Explorer') {
      $r = @($rows | Where-Object {$_.tool -eq $tool})
      $wr = @($r | Where-Object {$_.pair -in $warmPairs})
      $sr = @($r | Where-Object {$_.pair -in $scrollPairs})
      $sel=@($r|Where-Object {$_.pair -in $selectionPairs})
      $log.summary += @{
        dataset_files=$count; tool=$tool; samples=$r.Count; fresh_median_ms=(Median $r.fresh_ms); fresh_p95_ms=(P95 $r.fresh_ms); fresh_tree_cpu_median_ms=(Median $r.fresh_tree_cpu_ms);
        initial_visible_min=($r|ForEach-Object {$_.ready_range.visible_count}|Measure-Object -Minimum).Minimum;
        initial_visible_max=($r|ForEach-Object {$_.ready_range.visible_count}|Measure-Object -Maximum).Maximum;
        selection_paired_samples=$sel.Count;
        first_selection_median_ms=if($sel.Count){Median $sel.first_selection_ms}else{$null};
        first_selection_p95_ms=if($sel.Count){P95 $sel.first_selection_ms}else{$null};
        first_selection_cpu_median_ms=if($sel.Count){Median $sel.first_selection_cpu_ms}else{$null};
        warm_paired_samples=$wr.Count; scroll_paired_samples=$sr.Count; idle_cpu_median_ms=(Median $r.idle_cpu_ms);
        warm_median_ms=if ($wr.Count) { Median $wr.warm_ms } else {$null};
        warm_p95_ms=if($wr.Count){P95 $wr.warm_ms}else{$null};
        warm_cpu_median_ms=if ($wr.Count) { Median $wr.warm_cpu_ms } else {$null};
        scroll_median_ms=if ($sr.Count) { Median $sr.scroll_ms } else {$null};
        scroll_p95_ms=if($sr.Count){P95 $sr.scroll_ms}else{$null};
        idle_private_median_bytes=(Median $r.idle_private_bytes); idle_working_set_median_bytes=(Median $r.idle_working_set_bytes);
        explorer_private_open_delta_median=if($tool -eq 'Explorer' -and @($r|Where-Object explorer_shared_owner_baseline).Count -eq $Runs){Median $r.explorer_private_delta_since_before_open}else{$null};
        explorer_ws_open_delta_median=if($tool -eq 'Explorer' -and @($r|Where-Object explorer_shared_owner_baseline).Count -eq $Runs){Median $r.explorer_ws_delta_since_before_open}else{$null}
      }
    }
  }
  $log.summary | ConvertTo-Json -Depth 6 | Write-Host
  $log.status=if ($optionalGaps) {'complete_with_optional_gaps'} else {'complete'}
} catch {
  $log.status='failed'
  $log.error=$_.Exception.Message
  throw
} finally {
  $log.finished_utc=[DateTime]::UtcNow.ToString('o')
  Persist
  if ($log.status -eq 'complete' -and (Test-Path -LiteralPath $dir)) { Remove-Item -LiteralPath $dir -Recurse -Force }
}
