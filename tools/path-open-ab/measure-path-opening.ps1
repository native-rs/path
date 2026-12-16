param([Parameter(Mandatory)][string]$PathBin,[Parameter(Mandatory)][string]$Out,[switch]$ReplayOnly)
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    [int](Get-CimInstance Win32_OperatingSystem).ProductType -eq 1 -or
    $PSVersionTable.PSVersion.Major -ne 5 -or
    [System.Threading.Thread]::CurrentThread.ApartmentState -ne 'STA') {throw 'Use Windows PowerShell STA on the isolated hosted Windows Server'}
$PathBin=(Resolve-Path -LiteralPath $PathBin).Path
$null=New-Item -ItemType Directory -Force $Out
$work=Join-Path $env:RUNNER_TEMP ('bounded-path-'+[guid]::NewGuid().ToString('N'))
if (([System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot($work))).DriveFormat -cne 'NTFS'){throw 'Require an NTFS test directory'}
$start=Join-Path $work 'gate-source'; $target=Join-Path $work 'gate-large'
$null=New-Item -ItemType Directory -Force $start,$target
[System.IO.File]::WriteAllText((Join-Path $start 'source-proof-keep.txt'),'matching source sentry')
[System.IO.File]::WriteAllText((Join-Path $start 'source-unfiltered.txt'),'nonmatching source sentry')
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase,System.Windows.Forms
$refs=@([System.Windows.Automation.AutomationElement].Assembly.Location,
  [System.Windows.Automation.ControlType].Assembly.Location,[System.Windows.Rect].Assembly.Location,
  [System.Diagnostics.Process].Assembly.Location)|Select-Object -Unique
Add-Type -TypeDefinition (Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'PathAB.cs')) -ReferencedAssemblies $refs
Add-Type -Path (Join-Path $PSScriptRoot 'OpeningObserver.cs')
[PathAB]::DpiAware()
[PathAB]::MakeFiles($target,100000)
$events=Join-Path $Out 'opening.jsonl'
function Emit([string]$kind,$data){
  $payload=[ordered]@{kind=$kind;data=$data}
  Add-Content -LiteralPath $events -Value (ConvertTo-Json -Compress -Depth 7 -InputObject $payload) -Encoding UTF8
}
function Wait-Proof([scriptblock]$Probe,[string]$Why,[int]$maxMs=11000){
  $clock=[Diagnostics.Stopwatch]::StartNew()
  while($clock.ElapsedMilliseconds -lt $maxMs){
    try { if($value=& $Probe){ return $value } } catch [System.Windows.Automation.ElementNotAvailableException] { }
    Start-Sleep -Milliseconds 15
  }
  throw $Why
}
function Trace([string]$Cfg,[string]$Pattern) {
  $p=Join-Path $Cfg 'Path.log'
  if(Test-Path -LiteralPath $p){Get-Content -LiteralPath $p -Tail 640 -ErrorAction SilentlyContinue|Where-Object {$_ -like "*$Pattern*"}}
}
function WaitOwnedRow($h,[string]$name,[string]$stem){
  $value=Wait-Proof { [PathAB]::VisibleRowExact($h,$name,$stem) } ("owned fixture row not observed: "+$name)
  return $value
}
$digests=@{}
$viewports=@{}
function Trial([string]$lane,[int]$pair,[string]$arm,[bool]$pace,[bool]$grouped,[bool]$interact){
  $cfg=Join-Path $work ("$lane-$pair-$arm")
  $null=New-Item -ItemType Directory -Force $cfg
  @'
restore_session = false
run_in_background = false
auto_update = false
addons_auto_update = false
star_asked = true
starts = 1
adaptive_offered = true
default_view = "details"
default_sort = "Name"
default_sort_desc = false
preview_open = false
show_hidden = false
search_index = false
name_index = false
directlook_enabled = false
animations = "off"
'@|Set-Content -LiteralPath "$cfg/settings.toml" -Encoding ASCII
  if($grouped){'default_group = "name"'|Add-Content -LiteralPath "$cfg/settings.toml" -Encoding ASCII}
  else{'default_group = "none"'|Add-Content -LiteralPath "$cfg/settings.toml" -Encoding ASCII}
  $uid=[Guid]::NewGuid().ToString('N')
  $isB=($arm -ceq 'B')
  $vars=@("PATH_CONFIG_DIR=$cfg","RUSTYFILES_CONFIG_DIR=$cfg","RUSTYFILES_INSTANCE=$uid","RUSTYFILES_LOOK_INSTANCE=$uid",
    'RUSTYFILES_MULTI_INSTANCE=1','RUSTYFILES_NO_DOCK=1','RUSTYFILES_MUTE=1','RUSTYFILES_TRACE_LIVE=1','RUST_LOG=info',"PATH_OPEN_QA_ROOT=$target",
    "PATH_OPEN_AB_PREFIX=$([int]$isB)","PATH_OPEN_AB_PACE=$([int]$pace)","PATH_OPEN_AB_VERIFY=$([int]$pace)")
  $job=$null; $observer=$null; $h=[IntPtr]::Zero
  $script:cleanupSafe=$false
  $selected=$false; $watchOk=$false; $backOk=$false; $f5Ok=$false; $digest=$null; $visibleMs=$null
  $stage='launch'
  $trial=("$lane/$pair/$arm")
  Write-Host "trial $trial"
  try {
    $job=[PathAB+PathJob]::Start($PathBin,$start,$vars)
    $h=Wait-Proof { [PathAB]::Visible()|Where-Object {[PathAB]::Owner($_) -eq $job.Id -and [PathAB]::Caption($_).Contains('gate-source')}|Select-Object -First 1 } 'owned Path window missing'
    $vp=[PathAB]::FitClient($h,$job.Id,900,650,2)
    if($vp.Width -lt 898 -or $vp.Width -gt 902 -or $vp.Height -lt 648 -or $vp.Height -gt 652){throw 'unequal viewport'}
    $viewports[("$($vp.Width)x$($vp.Height)@$($vp.Dpi)")]=1
    if(![PathAB]::Focus($h)){throw 'owned Path not foreground'}
    $null=Wait-Proof {Trace $cfg 'live: first rows at'|Select-Object -Last 1 } 'source folder did not render'
    if($interact){
      $null=WaitOwnedRow $h 'source-proof-keep.txt' 'source-proof-keep'
      $null=WaitOwnedRow $h 'source-unfiltered.txt' 'source-unfiltered'
      Emit 'milestone' ([ordered]@{trial=$trial;stage='both source sentries visible before navigating'})
    }
    $stage='navigation'
    [PathAB]::Address($h,$target)
    $before=$job.CpuMilliseconds()
    if(!$pace){$observer=[OpeningObserver]::Start($h,$job.Id)}
    $clock=[Diagnostics.Stopwatch]::StartNew()
    [PathAB]::Enter($h)
    # This first-row observer runs independently of the model completion wait. Its timestamp is not used as final-ready.
    $rowProbe=[PathAB]::ProbeRow($h,$job.Id,'gate-large','gate000000-keep.txt','gate000000-keep',$clock,850,$false)
    if($interact){
      $stage='selection while listing'
      $null=Wait-Proof { $rowProbe.Done -and $null -ne $rowProbe.Point } 'paced first row absent' 1900
      if(@(Trace $cfg 'OPEN_STREAM_APPLY'|Where-Object {$_ -like '*done=true*'}).Count -gt 0){throw 'selection was not tested during listing'}
      [PathAB]::Click($h,$rowProbe.Point)
      $selProbe=[PathAB]::ProbeRow($h,$job.Id,'gate-large','gate000000-keep.txt','gate000000-keep',$clock,700,$true)
      $selected=Wait-Proof {$selProbe.Done -and $selProbe.Selected} 'real row not selected while listing' 1100
      if(@(Trace $cfg 'OPEN_STREAM_APPLY'|Where-Object {$_ -like '*done=true*'}).Count -gt 0){throw 'selection was not confirmed before final'}
      Emit 'milestone' ([ordered]@{trial=$trial;stage='first matching row really selected before final'})
      [PathAB]::Filter($h,'keep')
      if(@(Trace $cfg 'OPEN_STREAM_APPLY'|Where-Object {$_ -like '*done=true*'}).Count -gt 0){throw 'filter edit happened after terminal batch'}
    }
    $stage='terminal draw'
    $final=Wait-Proof {Trace $cfg 'OPEN_STREAM_APPLY'|Where-Object {$_ -like '*done=true*'}|Select-Object -Last 1} 'terminal model update missing'
    $end=$clock.Elapsed.TotalMilliseconds
    $responsiveness=$null
    if($null -ne $observer){$responsiveness=$observer.StopAndRead()}
    $cpu=$job.CpuMilliseconds()-$before
    $null=Wait-Proof {Trace $cfg 'OPEN_STREAM_FIRST'|Select-Object -Last 1} 'no target detail row constructed'
    if($rowProbe.Done -and $null -ne $rowProbe.Point){$visibleMs=$rowProbe.AtMs}
    $name="$lane-$pair-$arm"
    $raw=Join-Path $Out "$name-trace.log"
    @(Trace $cfg 'OPEN_STREAM_')|Set-Content -LiteralPath $raw -Encoding UTF8
    $expected=if($interact){20000}else{100000}
    $metricsOut=& python (Join-Path $PSScriptRoot 'summary.py') $raw --expect 100000 --expected-visible $expected
    if($LASTEXITCODE -ne 0){throw 'Opening trace was not comparable'}
    $metrics=($metricsOut -join "`n")|ConvertFrom-Json
    $expectedMode=if($isB -and !$grouped){'active=true'}else{'active=false'}
    $mode=Trace $cfg 'OPEN_STREAM_MODE'|Select-Object -Last 1
    if(!$mode -or $mode -notlike "*$expectedMode*"){throw 'wrong A/B arm or unsupported group entered candidate path'}
    if(!$isB -or $grouped){
      if(@(Trace $cfg 'OPEN_STREAM_APPLY'|Where-Object {$_ -like '*prefix=true*'}).Count -gt 0){throw 'baseline/fallback consumed a candidate packet'}
    }elseif($final -notlike '*prefix=true*'){throw 'candidate terminal packet was not used'}
    if($pace -and $isB -and !$grouped -and !$interact){
      if(@(Trace $cfg 'OPEN_STREAM_APPLY'|Where-Object {$_ -like '*done=false*mode=worker*prefix=true*'}).Count -lt 1){throw 'no ordered intermediate publication proved'}
    }
    if($pace){
      $line=Wait-Proof {Trace $cfg 'OPEN_STREAM_DIGEST'|Select-Object -Last 1} 'visibility/order digest missing'
      $match=[regex]::Match($line,'order=([0-9a-f]{16})')
      if(!$match.Success){throw 'invalid order digest'}
      $digest=$match.Groups[1].Value
      $key=("$lane/$pair"); if($digests.ContainsKey($key) -and $digests[$key] -cne $digest){throw 'A/B changed exact final file identity/order'}
      $digests[$key]=$digest
      Emit 'milestone' ([ordered]@{trial=$trial;stage='authoritative final order and counts';count=$metrics.entries;visible=$metrics.visible;order_digest=$digest;expected_arm=$expectedMode})
    }
    if($interact){
      $stage='watch, F5 and Back'
      $null=Wait-Proof { [PathAB]::ExactRowSelected($h,'gate000000-keep.txt','gate000000-keep') -and
          [PathAB]::VisibleRowExact($h,'gate000005-keep.txt','gate000005-keep') -and
          ![PathAB]::VisibleRowExact($h,'gate000001.txt','gate000001') } 'final view lost selection or filter'
      $watchName='gate000000-watch-keep.txt'
      $watchFile=Join-Path $target $watchName
      if(Test-Path -LiteralPath $watchFile){throw 'watch fixture path already exists'}
      try{
        [System.IO.File]::WriteAllText($watchFile,'synthetic sentry')
        $null=WaitOwnedRow $h $watchName 'gate000000-watch-keep'
        $watchOk=$true
        Emit 'milestone' ([ordered]@{trial=$trial;stage='created file really visible via watcher'})
        $refreshBefore=@(Trace $cfg 'live: update of').Count
        [PathAB]::F5($h)
        $null=Wait-Proof {@(Trace $cfg 'live: update of').Count -gt $refreshBefore} 'F5 completion missing'
        $null=Wait-Proof {[PathAB]::ExactRowSelected($h,'gate000000-keep.txt','gate000000-keep')} 'F5 lost selected file'
        $f5Ok=$true
        Emit 'milestone' ([ordered]@{trial=$trial;stage='F5 completed and real row remained selected'})
      } finally {
        if(Test-Path -LiteralPath $watchFile){Remove-Item -LiteralPath $watchFile -ErrorAction Stop}
      }
      $stage='Back key from real list: folder title'
      # Move focus from the filter edit to the real list without closing the filter.
      $point=WaitOwnedRow $h 'gate000000-keep.txt' 'gate000000-keep'
      [PathAB]::Click($h,$point)
      [PathAB]::Back($h)
      $null=Wait-Proof { [PathAB]::Caption($h).Contains('gate-source') } 'Alt+Left did not restore the previous folder title'
      Emit 'milestone' ([ordered]@{trial=$trial;stage='Back restored the previous folder title'})
      $stage='Back filter retained: matching row only'
      $null=WaitOwnedRow $h 'source-proof-keep.txt' 'source-proof-keep'
      if([PathAB]::VisibleRowExact($h,'source-unfiltered.txt','source-unfiltered')){
        throw 'Back returned to the folder but unexpectedly cleared its existing filter' }
      Emit 'milestone' ([ordered]@{trial=$trial;stage='Back retained filter: matching source row visible and nonmatch absent'})
      $stage='close retained filter'
      [PathAB]::ToggleFilter($h)
      $null=WaitOwnedRow $h 'source-unfiltered.txt' 'source-unfiltered'
      $null=WaitOwnedRow $h 'source-proof-keep.txt' 'source-proof-keep'
      Emit 'milestone' ([ordered]@{trial=$trial;stage='explicit filter close made both source rows visible'})
      $backOk=$true
    }
    # Flatten the scalar evidence (do not serialize UIA/COM objects or IntPtrs).
    $health=$null
    if($null -ne $responsiveness){
      $health=[ordered]@{ samples=$responsiveness.WindowServiceSamples.Count; censored=$responsiveness.CensoredSamples
        invalid=$responsiveness.InvalidSamples; error=$responsiveness.Error; p95_window_service_ms=$responsiveness.P95WindowServiceMs
        p95_lower_bound=$responsiveness.P95IsLowerBound; memory_samples=$responsiveness.MemorySamples
        max_private_bytes=$responsiveness.MaxSampledPrivateBytes; max_working_set_bytes=$responsiveness.MaxSampledWorkingSetBytes
        process_peak_working_set_bytes=$responsiveness.ProcessPeakWorkingSetBytes; app_cpu_ms=$responsiveness.ProcessCpuMs }
    }
    Emit 'trial' ([ordered]@{series=$lane;pair=$pair;arm=$arm; paced=$pace; grouped=$grouped; interaction=$interact
      apply=$metrics; final_log_observed_ms=$end; first_uia_observed_ms=$visibleMs; group_cpu_ms=$cpu; rapid_ui=$health
      burst_order_digest=$digest; selected_before_final=$selected; watcher=$watchOk; f5=$f5Ok; back=$backOk })
  }catch{
    Emit 'error' ([ordered]@{trial=$trial;stage=$stage;message=$_.Exception.Message})
    throw
  }finally{
    # Preserve the last numeric trace even when the expected milestone timed out.
    $lastTrace=@(Trace $cfg 'OPEN_STREAM_')
    if($lastTrace.Count -gt 0){$lastTrace|Set-Content -LiteralPath (Join-Path $Out "$lane-$pair-$arm-trace.log") -Encoding UTF8}
    if($null -ne $observer){$observer.Dispose()}
    if($null -ne $job){
      if($h -ne [IntPtr]::Zero -and [PathAB]::Owner($h) -eq $job.Id){$null=[PathAB]::Close($h,$job.Id)}
      # The existing helper owns a fresh anonymous kernel job; no other processes are touched.
      $cleanupClock=[Diagnostics.Stopwatch]::StartNew()
      while($cleanupClock.ElapsedMilliseconds -lt 1100 -and @($job.Pids()).Count -gt 0){Start-Sleep -Milliseconds 40}
      $neededOwnedStop=@($job.Pids()).Count -gt 0
      $null=$job.StopAndWait(2500)
      $remaining=@($job.Pids()).Count
      $job.Dispose()
      Emit 'cleanup' ([ordered]@{trial=$trial;remaining=$remaining;owned_job_cleanup=$neededOwnedStop})
      if($remaining -ne 0){throw 'Owned fixture job survived its bounded cleanup'}
    }
    $script:cleanupSafe=$true
  }
}
Emit 'meta' ([ordered]@{ host=(Get-CimInstance Win32_OperatingSystem).Caption; exe=(Get-FileHash -LiteralPath $PathBin -Algorithm SHA256).Hash
    controller_source=$env:GITHUB_SHA; binary_source=$env:PATH_AB_BINARY_SOURCE; fixture='100000 synthetic files on NTFS; fresh process and profile; warm repeat cache';
    proof='12ms per 512 only in correctness lanes; numeric performance measured only in unpaced AA/AB' })
if($ReplayOnly){
  $failures=0
  foreach($lane in 'interact-proof','grouped-proof'){
    foreach($a in 'A','B'){
      try {
        $grouped=($lane -eq 'grouped-proof')
        Trial $lane 0 $a $true $grouped (!$grouped)
      } catch {
        if(!$script:cleanupSafe){
          Emit 'cleanup_blocked' ([ordered]@{trial="$lane/0/$a";message=$_.Exception.Message})
          throw
        }
        $failures++
        Write-Warning "Replay lane $lane/$a failed; independent safe lanes will still be run."
      }
    }
  }
  Emit 'summary' ([ordered]@{cases=4; failures=$failures; matching_viewports=$viewports.Count; correctness_digests=$digests.Count; lane='correctness-only, same preserved binaries'})
  if($failures -ne 0 -or $viewports.Count -ne 1 -or $digests.Count -ne 2){throw 'Replay is not fully proven; see separate fails and stage evidence in opening.jsonl'}
  exit 0
}
Trial 'warmup' 0 'A' $false $false $false
foreach($i in 0..2){foreach($a in 'A1','A2'){Trial 'aa' $i $a $false $false $false}}
foreach($i in 0..5){
  $arms=if($i%2 -eq 0){@('A','B')}else{@('B','A')}
  foreach($a in $arms){Trial 'ab' $i $a $false $false $false}
}
foreach($a in 'A','B'){Trial 'ordered-proof' 0 $a $true $false $false}
foreach($a in 'A','B'){Trial 'interact-proof' 0 $a $true $false $true}
foreach($a in 'A','B'){Trial 'grouped-proof' 0 $a $true $true $false}
if($viewports.Count -ne 1){throw 'mismatched viewport/DPI'}
Emit 'summary' ([ordered]@{cases=25; matching_viewports=$viewports.Count; correctness_digests=$digests.Count})
