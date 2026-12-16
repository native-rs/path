param(
 [Parameter(Mandatory)][string]$Root,
 [Parameter(Mandatory)][ValidateSet('initial','actual','flat','explicit-ets')][string]$Mode
)
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
$rootFull=[System.IO.Path]::GetFullPath($Root)
$null=New-Item -ItemType Directory -Force $rootFull
$reportPath=Join-Path $rootFull "$Mode.json"
$log=Join-Path $rootFull 'Path.log'
[System.IO.File]::WriteAllLines($log,[string[]]@(
  '[2026-12-16T15:39:37.271Z INFO] live: first rows at 22 ms since navigation, 210 ms since process start',
  '[2026-12-16T15:39:37.430Z INFO] OPEN_QA_APPLY old=0 count=512 vis=512 mode=sorted done=false apply_us=620',
  '[2026-12-16T15:39:37.450Z INFO] live: first rows at 25 ms since navigation, 403 ms since process start',
  '[2026-12-16T15:39:37.850Z INFO] OPEN_QA_WORKER rows=100000 digest=deadbeef01020304 enum_us=154802 sort_us=24012',
  '[2026-12-16T15:39:37.895Z INFO] OPEN_QA_APPLY old=99900 count=100000 vis=100000 mode=worker done=true apply_us=1320'
))
$report=[ordered]@{
  host='synthetic'; exe='5322B5AF4EE2C7119260248F6DE212D8F8966859AAFFCFA0B4E384965F2B9164'
  source='b18ab8619b7a85dd20129d645c2df9161c90fc91'; replay='f064d5938c849ceaf27b49f334094dd29b557ede';fs='NTFS';fixture_files=100000
  scope='exact script-shaped output, fixture stands in for GUI';pace='6 ms test lane'
  rows=@(); cleanup=@(); error=$null
}
$row=[ordered]@{
  series='warmup';pair=0;arm='A1';paced=$false;grouped=$false;stage='send Enter and observe real Path logs'
  first_visible_uia_ms=$null;selection_proved_ms=$null;external_uia_status='not-requested';viewport=@(1024,720,96)
}
$report.rows+=,$row
function Save { $report|ConvertTo-Json -Depth 10|Set-Content -LiteralPath $reportPath -Encoding utf8 }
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
if($Mode -ne 'initial'){
 $row.stage='done';$row.delivery_log_observed_ms=410.33;$row.group_cpu_ms=280.25
 $row.worker=Pairs (@(Trace $rootFull 'OPEN_QA_WORKER')[-1])
 $row.final=Pairs (@(Trace $rootFull 'OPEN_QA_APPLY')[-1])
 $row.deliveries=@(Trace $rootFull 'OPEN_QA_APPLY'|ForEach-Object {Pairs $_})
 $row.partial_count=1;$row.partial_merges=0;$row.partial_apply_total_us=620;$row.partial_apply_max_us=620
 $row.render_trace=@(Trace $rootFull 'live: first rows at')
 $fields=@($row.render_trace[0].PSObject.Properties.Name)
 Write-Host ('GetContent properties: '+($fields -join ','))
 if($Mode -eq 'flat'){$row.render_trace=@($row.render_trace|ForEach-Object {$_.ToString()})}
 if($Mode -eq 'explicit-ets'){
  # On pwsh >=7.2 strings normally ignore ETS. Preserve their provider objects explicitly to stress comparable serialization.
  $row.render_trace=@($row.render_trace|ForEach-Object {
     [pscustomobject]@{ value=$_.ToString(); PSPath=$_.PSPath; PSParentPath=$_.PSParentPath; PSChildName=$_.PSChildName
       PSDrive=$_.PSDrive; PSProvider=$_.PSProvider; ReadCount=$_.ReadCount }
  })
 }
}
$clock=[System.Diagnostics.Stopwatch]::StartNew()
Write-Host "before exact Save mode=$Mode version=$($PSVersionTable.PSVersion)"
Save
Write-Host "after exact Save mode=$Mode ms=$($clock.Elapsed.TotalMilliseconds) bytes=$((Get-Item -LiteralPath $reportPath).Length)"
