param([Parameter(Mandatory)][string]$Base,[Parameter(Mandatory)][string]$Candidate,[Parameter(Mandatory)][string]$Out)
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !(Test-Path $env:RUNNER_TEMP)) { throw 'Hosted Windows QA only' }
$root=Join-Path $env:RUNNER_TEMP ('diskusage-'+[Guid]::NewGuid().ToString('N'))
if ([System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot($root)).DriveFormat -cne 'NTFS'){ throw 'Fixture must be on NTFS' }
$flat=Join-Path $root 'flat'; $nested=Join-Path $root 'nested'
$null=New-Item -ItemType Directory -Force $flat,$nested,$Out
$empty=@{}; foreach($n in 1..71){$empty[$n]=[byte[]]::new($n)}
[int]$flatN=60000; [long]$flatBytes=0
foreach($i in 0..($flatN-1)) {
  $n=1+$i%71; $flatBytes+=$n
  [System.IO.File]::WriteAllBytes((Join-Path $flat ('item-{0:D5}.bin' -f $i)), $empty[$n])
}
[int]$folders=64; [int]$each=256; [long]$nestedBytes=0
foreach($j in 0..($folders-1)) {
  $d=(New-Item -ItemType Directory (Join-Path $nested ('batch-{0:D3}' -f $j))).FullName
  foreach($i in 0..($each-1)) {
    $n=1+($i+$j*13)%71; $nestedBytes+=$n
    [System.IO.File]::WriteAllBytes((Join-Path $d ('item-{0:D3}.bin' -f $i)), $empty[$n])
  }
}
$ctx=@{
 commit=$env:GITHUB_SHA; fs='NTFS'; mode='ordinary directory walk; no MFT or admin helper'; warm=$true
 windows=(Get-CimInstance Win32_OperatingSystem).Caption
 flat_files=$flatN; flat_bytes=$flatBytes; nested_files=($each*$folders); nested_folders=$folders; nested_bytes=$nestedBytes
 base_sha256=(Get-FileHash $Base).Hash; candidate_sha256=(Get-FileHash $Candidate).Hash
}
$ctx|ConvertTo-Json|Set-Content -Encoding utf8 -Path (Join-Path $Out 'fixture.json')
function Read-Scan([string]$Exe,[string]$Dir,[int]$Delay,[string]$Mode,[string]$Label,[int]$Pair) {
  $line=& $Exe $Dir $Delay
  if($LASTEXITCODE -ne 0){throw "scanner exited $LASTEXITCODE"}
  if ($line -isnot [string] -or $line -notmatch '^wall_us='){throw 'invalid scanner report'}
  $m=[ordered]@{series=$Mode; exe=$Label; pair=$Pair; cancel_ms=$Delay}
  foreach($part in $line.Split(' ', [System.StringSplitOptions]::RemoveEmptyEntries)){
    $k,$v=$part.Split('=',2)
    if($k -in 'digest','cancelled'){$m[$k]=$v} else {$m[$k]=[long]$v}
  }
  $m|ConvertTo-Json -Compress|Add-Content -Encoding utf8 -Path (Join-Path $Out 'trials.jsonl')
  return $m
}
function Check-Full($r,[int]$Files,[int]$Dirs,[long]$Bytes){
  if($r.files -ne $Files -or $r.entries -ne ($Files+$Dirs) -or $r.bytes -ne $Bytes -or $r.skipped -ne 0 -or $r.cancelled -cne 'false'){throw 'input totals changed'}
}
$ref=Read-Scan $Base $flat 0 'warmup' 'A' 0
Check-Full $ref $flatN 0 $flatBytes
$ref2=Read-Scan $Base $nested 0 'warmup' 'A' 0
Check-Full $ref2 ($folders*$each) $folders $nestedBytes
$delay=[int][Math]::Max(15,[Math]::Min(150,[Math]::Round($ref.wall_us*0.25/1000)))
foreach($series in @(
  @{name='full-flat';path=$flat;files=$flatN;dirs=0;bytes=$flatBytes;gold=$ref;delay=0},
  @{name='full-nested';path=$nested;files=($folders*$each);dirs=$folders;bytes=$nestedBytes;gold=$ref2;delay=0},
  @{name='cancel-flat';path=$flat;files=$flatN;dirs=0;bytes=$flatBytes;gold=$ref;delay=$delay}
)){
  for($i=0;$i -lt 4;$i++){
    foreach($v in 'A1','A2'){
      $r=Read-Scan $Base $series.path $series.delay ($series.name+'-AA') $v $i
      if($series.delay -eq 0){
        Check-Full $r $series.files $series.dirs $series.bytes
        if($r.digest -cne $series.gold.digest){throw 'baseline digest drift'}
      }
    }
  }
  $count=0
  for($pair=0;$pair -lt 8;$pair++){
    $order=if($pair % 2 -eq 0){@('A','B')}else{@('B','A')}
    foreach($v in $order){
      $exe=if($v -eq 'A'){$Base}else{$Candidate}
      $r=Read-Scan $exe $series.path $series.delay ($series.name+'-AB') $v $pair
      if ($series.delay -eq 0){
        Check-Full $r $series.files $series.dirs $series.bytes
        if($r.digest -cne $series.gold.digest -or $r.allocated -ne $series.gold.allocated){throw 'A/B per-path or allocation result changed'}
      } elseif($v -eq 'B' -and $r.cancelled -ceq 'true' -and $r.entries -gt 0 -and $r.entries -lt $flatN){
        if($r.bytes -le 0 -or $r.bytes -ge $flatBytes -or $r.skipped -ne 0){throw 'invalid partial totals'}
        $count++
      }
    }
  }
  if($series.delay -gt 0 -and $count -lt 4){throw "only $count/8 in-flight candidate cancellations; timer did not hit enough large enumerations"}
}

$env:DISK_QA_LOG_TIMING='1'
foreach($v in 'A','B'){
  $exe=if($v -eq 'A'){$Base}else{$Candidate}
  & $exe $flat 0 2> (Join-Path $Out "$v-phases.log") | Set-Content -Encoding utf8 -Path (Join-Path $Out "$v-phase-run.txt")
  if($LASTEXITCODE -ne 0){throw 'phase-only scan failed'}
}
