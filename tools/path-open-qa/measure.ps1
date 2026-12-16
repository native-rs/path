param(
  [Parameter(Mandatory)][string]$PathBin,
  [Parameter(Mandatory)][string]$Seed,
  [Parameter(Mandatory)][string]$Out
)
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or [int](Get-CimInstance Win32_OperatingSystem).ProductType -eq 1){throw 'Use isolated Windows Server hosted runner'}
if ($PSVersionTable.PSVersion.Major -ne 5 -or [System.Threading.Thread]::CurrentThread.ApartmentState -ne 'STA'){throw 'Use Windows PowerShell STA'}
$PathBin=(Resolve-Path -LiteralPath $PathBin).Path
$Out=[System.IO.Path]::GetFullPath($Out)
$null=New-Item -ItemType Directory -Force $Out
$work=Join-Path $env:RUNNER_TEMP ('path-open-order-'+[guid]::NewGuid().ToString('N'))
if (([System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot($work))).DriveFormat -cne 'NTFS'){throw 'Need same NTFS fixture'}
$start=Join-Path $work 'gate-source'; $target=Join-Path $work 'gate-large'
$null=New-Item -ItemType Directory -Force $start,$target
[System.IO.File]::WriteAllText((Join-Path $start 'source-proof.txt'),'ready')
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase,System.Windows.Forms
$refs=@([System.Windows.Automation.AutomationElement].Assembly.Location,
  [System.Windows.Automation.ControlType].Assembly.Location,[System.Windows.Rect].Assembly.Location,
  [System.Diagnostics.Process].Assembly.Location)|Select-Object -Unique
Add-Type -TypeDefinition (Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'PathAB.cs')) -ReferencedAssemblies $refs
[PathAB]::DpiAware()
[PathAB]::MakeFiles($target,100000)
. (Join-Path $PSScriptRoot 'flat-reporter.ps1')
$events=Open-QAWriter (Join-Path $Out 'opening-evidence.tsv')
$report=[ordered]@{rows=@(); cleanup=@()}
QA-Write $events 'meta' ([ordered]@{
  host=(Get-CimInstance Win32_OperatingSystem).Caption; exe=(Get-FileHash $PathBin).Hash
  source=$env:QA_EXE_SOURCE; replay=$env:GITHUB_SHA; fs='NTFS'; fixture_files=100000
  warm_filesystem=$true; cold_process=$true; paced_proof_sleep_ms=6
})
function Wait-Proof([scriptblock]$Probe,[string]$Why,[int]$maxMs=9000){
  $watch=[System.Diagnostics.Stopwatch]::StartNew()
  while($watch.ElapsedMilliseconds -lt $maxMs){
    try { if($value=& $Probe){ return $value } } catch [System.Windows.Automation.ElementNotAvailableException] { }
    Start-Sleep -Milliseconds 15
  }
  throw $Why
}
function Trace([string]$Cfg,[string]$Name){
  $p=Join-Path $Cfg 'Path.log'
  if(!(Test-Path -LiteralPath $p)){return}
  Get-Content -LiteralPath $p -Tail 220 -ErrorAction SilentlyContinue|Where-Object {$_ -like "*$Name*"}|ForEach-Object {$_.ToString()}
}
function Pairs([string]$Line){
  $m=@{}
  foreach($p in [regex]::Matches($Line,'([a-z_]+)=([0-9a-z]+)')){ $m[$p.Groups[1].Value]=$p.Groups[2].Value }
  if($m.Count -eq 0){throw 'Missing trace pairs'}
  return $m
}
function Mark($row,[string]$stage){
  $row.stage=$stage
  Write-Host ("phase "+$row.series+" "+$row.pair+" "+$row.arm+" "+$stage)
  QA-Write $events 'phase' ([ordered]@{series=$row.series;pair=$row.pair;arm=$row.arm;stage=$stage})
}
function Run-Trial([string]$lane,[int]$pair,[string]$arm,[bool]$pace,[bool]$grouped,[bool]$interaction){
  $candidate=$arm -ceq 'B'
  $cfg=Join-Path $work ("$lane-$pair-$arm")
  $null=New-Item -ItemType Directory -Force $cfg
  (Get-Content -Raw -LiteralPath $Seed).TrimEnd()|Set-Content -LiteralPath "$cfg/settings.toml" -Encoding ascii
  @'
restore_session = false
star_asked = true
starts = 1
adaptive_offered = true
default_view = "details"
preview_open = false
show_hidden = false
name_index = false
animations = "off"
'@|Add-Content -LiteralPath "$cfg/settings.toml" -Encoding ascii
  if($grouped){'default_group = "name"'|Add-Content -LiteralPath "$cfg/settings.toml" -Encoding ascii}
  else{'default_group = "none"'|Add-Content -LiteralPath "$cfg/settings.toml" -Encoding ascii}
  $uid=[Guid]::NewGuid().ToString('N')
  $vars=@("PATH_CONFIG_DIR=$cfg","RUSTYFILES_CONFIG_DIR=$cfg","RUSTYFILES_INSTANCE=$uid","RUSTYFILES_LOOK_INSTANCE=$uid",
    'RUSTYFILES_MULTI_INSTANCE=1','RUSTYFILES_NO_DOCK=1','RUSTYFILES_MUTE=1','RUSTYFILES_TRACE_LIVE=1','RUST_LOG=info',"PATH_OPEN_QA_ROOT=$target")
  if(!$candidate){$vars+=@('PATH_OPEN_QA_BASE=1')}
  if($pace){$vars+=@('PATH_OPEN_QA_PACE=1')}
  $job=$null; $h=[IntPtr]::Zero
  $row=[ordered]@{
    series=$lane;pair=$pair;arm=$arm; paced=$pace; grouped=$grouped; stage='initial'
    first_visible_uia_ms=$null; selection_proved_ms=$null; external_uia_status='not-requested'
  }
  $report.rows+=,$row
  try {
    Mark $row 'launch process'
    $job=[PathAB+PathJob]::Start($PathBin,$start,$vars)
    Mark $row 'wait own HWND and caption'
    $h=Wait-Proof {
      [PathAB]::Visible()|Where-Object {[PathAB]::Owner($_) -eq $job.Id -and [PathAB]::Caption($_).Contains('gate-source')}|Select-Object -First 1
    } 'owned Path window missing'
    Mark $row 'wait source render marker (not UIA)'
    $null=Wait-Proof { Trace $cfg 'live: first rows at' | Select-Object -Last 1 } 'owned source not drawn'
    $vp=[PathAB]::ReadViewport($h)
    $row.viewport=@($vp.Width,$vp.Height,$vp.Dpi)
    if(![PathAB]::Focus($h)){throw 'owned Path not foreground'}
    Mark $row 'send Ctrl+L Address'
    [PathAB]::Address($h,$target)
    $cpuBefore=$job.CpuMilliseconds()
    Mark $row 'send Enter and observe real Path logs'
    $clock=[System.Diagnostics.Stopwatch]::StartNew()
    [PathAB]::Enter($h)
    # Optional external verification is detached; no process-owned clicks from this reader
    # and no UIA calls are allowed on the thread waiting for authoritative application logs.
    $row.external_uia_status='pending-sampled'
    $firstProbe=[PathAB]::ProbeRow($h,$job.Id,'gate-large','gate000000-keep.txt','gate000000-keep',$clock,850,$false)
    $selectionProbe=$null
    $done=$null
    while($clock.Elapsed.TotalMilliseconds -lt 11000) {
      if($null -eq $row.first_visible_uia_ms -and $firstProbe.Done -and $firstProbe.Point -ne $null) {
        $row.first_visible_uia_ms=$firstProbe.AtMs
        $row.external_uia_status='first row observed'
        if($interaction -and [PathAB]::GetForegroundWindow() -eq $h -and [PathAB]::Caption($h).Contains('gate-large')){
          [PathAB]::Click($h,$firstProbe.Point)
          $selectionProbe=[PathAB]::ProbeRow($h,$job.Id,'gate-large','gate000000-keep.txt','gate000000-keep',$clock,650,$true)
        }
      }
      if($null -ne $selectionProbe -and $selectionProbe.Done -and $selectionProbe.Selected){
        $row.selection_proved_ms=$selectionProbe.AtMs
      }
      $done=Trace $cfg 'OPEN_QA_APPLY' | Where-Object {$_ -like '*done=true*'} | Select-Object -Last 1
      if($done){break}
      Start-Sleep -Milliseconds 18
    }
    if(!$done){throw 'real target authoritative complete marker missing'}
    $row.delivery_log_observed_ms=$clock.Elapsed.TotalMilliseconds
    $row.group_cpu_ms=$job.CpuMilliseconds()-$cpuBefore
    if([PathAB]::Caption($h) -notlike '*gate-large*'){throw 'target directory not in the actual active Path window'}
    if($null -eq $row.first_visible_uia_ms){
      $row.external_uia_status=if($firstProbe.Done){'not observed within budget'}else{'provider still blocked at Done; no external claim'}
    }
    if($null -ne $firstProbe.Error){$row.external_uia_error=$firstProbe.Error}
    $worker=Pairs ((@(Trace $cfg 'OPEN_QA_WORKER')|Select-Object -Last 1))
    $ready=Pairs $done
    if([int]$worker.rows -ne 100000 -or [int]$ready.count -ne 100000 -or [int]$ready.vis -ne 100000 -or $ready.mode -cne 'worker'){
      throw "not the same exact final worker result: $done"
    }
    $deliveries=@(Trace $cfg 'OPEN_QA_APPLY'|ForEach-Object {Pairs $_})
    $partial=@($deliveries|Where-Object {$_.done -ceq 'false' -and $_.mode -in 'sorted','merged'})
    $row.worker=$worker
    $row.final=$ready
    $row.partial_count=$partial.Count
    $row.partial_merges=@($partial|Where-Object {$_.mode -ceq 'merged'}).Count
    $row.partial_apply_total_us=0
    $row.partial_apply_max_us=0
    if($partial.Count -gt 0){
      $m=$partial|ForEach-Object {[long]$_.apply_us}|Measure-Object -Sum -Maximum
      $row.partial_apply_total_us=[long]$m.Sum
      $row.partial_apply_max_us=[long]$m.Maximum
    }
    QA-Write $events 'worker' ([ordered]@{
      series=$lane;pair=$pair;arm=$arm;count=[long]$worker.rows;digest=$worker.digest
      enum_us=[long]$worker.enum_us;sort_us=[long]$worker.sort_us
    })
    foreach($d in $deliveries){
      QA-Write $events 'delivery' ([ordered]@{
        series=$lane;pair=$pair;arm=$arm;old=[long]$d.old;count=[long]$d.count;visible=[long]$d.vis
        mode=$d.mode;done=($d.done -ceq 'true');apply_us=[long]$d.apply_us
      })
    }
    foreach($line in @(Trace $cfg 'live: first rows at')){
      $m=[regex]::Match($line,'first rows at ([0-9]+) ms since navigation, ([0-9]+) ms since process start')
      if($m.Success){
        QA-Write $events 'render' ([ordered]@{
          series=$lane;pair=$pair;arm=$arm;navigation_ms=[long]$m.Groups[1].Value;process_ms=[long]$m.Groups[2].Value
        })
      }
    }
    QA-Write $events 'trial' ([ordered]@{
      series=$lane;pair=$pair;arm=$arm;paced=$pace;grouped=$grouped
      viewport_width=[int]$row.viewport[0];viewport_height=[int]$row.viewport[1];dpi=[int]$row.viewport[2]
      count=[long]$ready.count;visible=[long]$ready.vis;mode=$ready.mode;digest=$worker.digest
      delivery_log_observed_ms=$row.delivery_log_observed_ms;group_cpu_ms=$row.group_cpu_ms
      first_visible_uia_ms=$row.first_visible_uia_ms;selection_proved_ms=$row.selection_proved_ms
      external_uia_status=$row.external_uia_status;external_uia_error=$row['external_uia_error']
      partial_count=$row.partial_count;partial_merges=$row.partial_merges
      partial_apply_total_us=$row.partial_apply_total_us;partial_apply_max_us=$row.partial_apply_max_us
    })
    Mark $row 'done'
    if((!$candidate -or $grouped) -and $row.partial_merges -ne 0){throw 'wrong merge enabled in gated control'}
    if($pace -and $candidate -and !$grouped -and $row.partial_merges -lt 1){throw 'paced proof reached no eligible intermediate merge'}
  }finally{
    if(Test-Path -LiteralPath "$cfg/Path.log"){
      Copy-Item -LiteralPath "$cfg/Path.log" -Destination (Join-Path $Out "$lane-$pair-$arm.log")
    }
    if($null -ne $job){
      Write-Host ("phase "+$row.series+" "+$row.pair+" "+$row.arm+" close owned job")
      $null=$job.StopAndWait(1500)
      $remaining=[int](@($job.Pids()).Count)
      $report.cleanup+=,$remaining
      QA-Write $events 'cleanup' ([ordered]@{series=$lane;pair=$pair;arm=$arm;remaining=$remaining})
      $job.Dispose()
    }
  }
}
try {
  Run-Trial 'warmup' 0 'A1' $false $false $false
  for($i=0;$i -lt 3;$i++){
    foreach($a in 'A1','A2'){ Run-Trial 'real-aa' $i $a $false $false $false }
  }
  for($i=0;$i -lt 4;$i++){
    $order=if($i%2 -eq 0){@('A','B')}else{@('B','A')}
    foreach($a in $order){Run-Trial 'real-ab' $i $a $false $false $false}
  }
  for($i=0;$i -lt 2;$i++){
    $order=if($i%2 -eq 0){@('A','B')}else{@('B','A')}
    foreach($a in $order){Run-Trial 'paced-proof' $i $a $true $false $true}
  }
  foreach($a in 'A','B'){Run-Trial 'grouped-proof' 0 $a $true $true $false}
  if(@($report.rows).Count -ne 21 -or @($report.cleanup).Count -ne 21 -or @($report.cleanup|Where-Object {$_ -ne 0}).Count){throw 'missing trial/group cleanup'}
  if(@($report.rows|ForEach-Object {$_.worker.digest}|Sort-Object -Unique).Count -ne 1){throw 'metadata or native comparator digest changed across arms'}
} catch{
  QA-Write $events 'error' ([ordered]@{message=$_.Exception.Message;stack=$_.ScriptStackTrace})
  throw
} finally {$events.Dispose()}
