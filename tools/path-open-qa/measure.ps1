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
$report=[ordered]@{
  host=(Get-CimInstance Win32_OperatingSystem).Caption; exe=(Get-FileHash $PathBin).Hash
  source=$env:GITHUB_SHA; fs='NTFS'; fixture_files=100000
  scope='cold app process per trial, warm filesystem fixture cache, actual Ctrl+L/Enter navigation'
  pace='6ms after each batch below 22000 entries; correctness/partial branch proof only'
  rows=@(); cleanup=@(); error=$null
}
$reportPath=Join-Path $Out 'results.json'
function Save { $report|ConvertTo-Json -Depth 10|Set-Content -LiteralPath $reportPath -Encoding utf8 }
function Wait-Proof([scriptblock]$Probe,[string]$Why){
  $watch=[System.Diagnostics.Stopwatch]::StartNew()
  while($watch.Elapsed.TotalSeconds -lt 15){
    try { if($value=& $Probe){ return $value } } catch [System.Windows.Automation.ElementNotAvailableException] { }
    Start-Sleep -Milliseconds 15
  }
  throw $Why
}
function Trace([string]$Cfg,[string]$Name){
  $p=Join-Path $Cfg 'Path.log'
  if(!(Test-Path -LiteralPath $p)){return}
  Get-Content -LiteralPath $p -Tail 220 -ErrorAction SilentlyContinue|Where-Object {$_ -like "*$Name*"}
}
function Pairs([string]$Line){
  $m=@{}
  foreach($p in [regex]::Matches($Line,'([a-z_]+)=([0-9a-z]+)')){ $m[$p.Groups[1].Value]=$p.Groups[2].Value }
  if($m.Count -eq 0){throw 'Missing trace pairs'}
  return $m
}
function Run-Trial([string]$lane,[int]$pair,[string]$arm,[bool]$pace,[bool]$grouped,[bool]$extra){
  Write-Host "trial $lane $pair $arm"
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
  $row=[ordered]@{series=$lane;pair=$pair;arm=$arm; paced=$pace; grouped=$grouped; stage='initial'}
  $report.rows+=,$row
  Save
  try {
    $job=[PathAB+PathJob]::Start($PathBin,$start,$vars)
    $h=Wait-Proof {[PathAB]::Visible()|Where-Object {[PathAB]::Owner($_) -eq $job.Id -and [PathAB]::Caption($_).Contains('gate-source')}|Select-Object -First 1} 'owned Path window missing'
    $null=[PathAB]::FitClient($h,$job.Id,900,650,2)
    if(![PathAB]::Focus($h)){throw 'owned Path not foreground'}
    $null=Wait-Proof { [PathAB]::VisibleRowExact($h,'source-proof.txt','source-proof') } 'owned source not accessible'
    $row.stage='navigation'
    [PathAB]::Address($h,$target)
    $cpuBefore=$job.CpuMilliseconds()
    $clock=[System.Diagnostics.Stopwatch]::StartNew()
    [PathAB]::Enter($h)
    $initial=Wait-Proof {
      if([PathAB]::Caption($h).Contains('gate-large')){
        [PathAB]::VisibleRowExact($h,'gate000000-keep.txt','gate000000-keep')
      }
    } 'actual first fixture row not accessible after navigation'
    $row.first_visible_uia_ms=$clock.Elapsed.TotalMilliseconds
    [PathAB]::Click($h,$initial)
    $null=Wait-Proof { [PathAB]::ExactRowSelected($h,'gate000000-keep.txt','gate000000-keep') } 'first candidate row not selectable'
    $row.selection_proved_ms=$clock.Elapsed.TotalMilliseconds
    $row.stage='complete'
    $line=Wait-Proof { Trace $cfg 'OPEN_QA_APPLY'|Where-Object {$_ -like '*done=true*'} | Select-Object -Last 1 } 'authoritative opening did not finish'
    $row.delivery_plus_uia_confirm_ms=$clock.Elapsed.TotalMilliseconds
    $row.group_cpu_ms=$job.CpuMilliseconds()-$cpuBefore
    $worker=Pairs ((@(Trace $cfg 'OPEN_QA_WORKER')|Select-Object -Last 1))
    $ready=Pairs $line
    if([int]$worker.rows -ne 100000 -or [int]$ready.count -ne 100000 -or [int]$ready.vis -ne 100000 -or $ready.mode -cne 'worker'){
      throw "not the same exact final worker result: $line"
    }
    $deliveries=@(Trace $cfg 'OPEN_QA_APPLY'|ForEach-Object {Pairs $_})
    $partial=@($deliveries|Where-Object {$_.done -ceq 'false' -and $_.mode -in 'sorted','merged'})
    $row.worker=$worker
    $row.final=$ready
    $row.partial_count=$partial.Count
    $row.partial_merges=@($partial|Where-Object {$_.mode -ceq 'merged'}).Count
    $row.partial_apply_total_us=[long](($partial|ForEach-Object {[long]$_.apply_us}|Measure-Object -Sum).Sum)
    $row.partial_apply_max_us=[long](($partial|ForEach-Object {[long]$_.apply_us}|Measure-Object -Maximum).Maximum)
    $row.deliveries=$deliveries
    $row.render_trace=@(Trace $cfg 'live: first rows at')
    Save
    if((!$candidate -or $grouped) -and $row.partial_merges -ne 0){throw 'wrong merge enabled in gated control'}
    if($pace -and $candidate -and !$grouped -and $row.partial_merges -lt 1){throw 'paced proof reached no eligible intermediate merge'}
    if($extra){
      $null=Wait-Proof { [PathAB]::ExactRowSelected($h,'gate000000-keep.txt','gate000000-keep') } 'final view lost in-flight selection'
      [PathAB]::Filter($h,'keep')
      $null=Wait-Proof {
        [PathAB]::VisibleRowExact($h,'gate000005-keep.txt','gate000005-keep') -and ![PathAB]::VisibleRowExact($h,'gate000001.txt','gate000001')
      } 'name filter no longer reduces selected real list'
      $null=Wait-Proof { [PathAB]::ExactRowSelected($h,'gate000000-keep.txt','gate000000-keep') } 'filter lost selected matching row'
      $row.filter_selection_ok=$true
    }
    $row.stage='done';Save
  }finally{
    if(Test-Path -LiteralPath "$cfg/Path.log"){
      Copy-Item -LiteralPath "$cfg/Path.log" -Destination (Join-Path $Out "$lane-$pair-$arm.log")
    }
    if($null -ne $job){
      $null=$job.StopAndWait(10000);$report.cleanup+=,[int](@($job.Pids()).Count);$job.Dispose()
    }
    Save
  }
}
try {
  Run-Trial 'warmup' 0 'A1' $false $false $false
  for($i=0;$i -lt 4;$i++){
    foreach($a in 'A1','A2'){ Run-Trial 'real-aa' $i $a $false $false $false }
  }
  for($i=0;$i -lt 6;$i++){
    $order=if($i%2 -eq 0){@('A','B')}else{@('B','A')}
    foreach($a in $order){Run-Trial 'real-ab' $i $a $false $false $false}
  }
  for($i=0;$i -lt 2;$i++){
    $order=if($i%2 -eq 0){@('A','B')}else{@('B','A')}
    foreach($a in $order){Run-Trial 'paced-proof' $i $a $true $false $true}
  }
  foreach($a in 'A','B'){Run-Trial 'grouped-proof' 0 $a $true $true $false}
  if(@($report.rows).Count -ne 27 -or @($report.cleanup).Count -ne 27 -or @($report.cleanup|Where-Object {$_ -ne 0}).Count){throw 'missing trial/group cleanup'}
  if(@($report.rows|ForEach-Object {$_.worker.digest}|Sort-Object -Unique).Count -ne 1){throw 'metadata or native comparator digest changed across arms'}
} catch{
  $report.error=$_.Exception.Message
  $report.stack=$_.ScriptStackTrace
  throw
} finally {Save}
