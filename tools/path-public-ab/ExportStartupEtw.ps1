param(
 [Parameter(Mandatory)][string]$Root,
 [Parameter(Mandatory)][string]$Out,
 [Parameter(Mandatory)][string]$Harness
)
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
if($env:RUNNER_ENVIRONMENT -ne 'github-hosted'){throw 'Only isolated hosted trace reduction'}
. (Join-Path $Harness 'flat-reporter.ps1')
$profile=Open-QAWriter (Join-Path $Out 'cpu-profile.tsv')
function AppModule($frame) {
 $val=$frame.ModuleName
 if($val -cmatch '^[A-Za-z0-9._ -]{1,60}$'){return $val.ToLowerInvariant()}
 return '-'
}
function Bucket($event,$start) {
 $t=$event.TimeStampRelativeMSec-$start
 if($t -lt 0 -or $t -gt 13500){return ''}
 if($t -lt 1000){return '0-1'}
 if($t -lt 5000){return '1-5'}
 if($t -lt 12000){return '5-12'}
 return '12-13.5'
}
function Incr([hashtable]$x,[string]$key) {
 if(!$x.ContainsKey($key)){$x[$key]=0}
 $x[$key]=1+$x[$key]
}
function EmitTop($writer,[hashtable]$hist,[string]$label,[string]$role,[string]$metric,[double]$freq) {
 $groups=$hist.GetEnumerator()|Group-Object {$_.Key.Split('|',2)[0]}
 foreach($group in $groups){
  $items=$group.Group|Sort-Object Value -Descending|Select-Object -First 24
  foreach($item in $items){
   $segments=$item.Key.Split('|',2)
   QA-Write $writer 'cpu_bin' ([ordered]@{label=$label;role=$role;kind=$metric;epoch=$segments[0];value=$segments[1];
    samples=[int]$item.Value;estimated_cpu_ms=([int]$item.Value*$freq)})
  }
 }
}
try {
 $expected='a3a371f7fc817aacc46222a46e1f2f69b8fff174955ac1f67788e9af10c894b9'
 $pkg=Join-Path $Root 'traceevent.zip'
 $dir=Join-Path $Root 'traceevent-fixture'
 $traces=Join-Path $Root 'traces'
 $valid=@()
 foreach($line in Get-Content -LiteralPath (Join-Path $Out 'startup.tsv')){
  if(!$line.StartsWith("trial"+[char]9)){continue}
  $kv=@{}
  foreach($s in $line.Split([char]9)|Select-Object -Skip 1){
   $k=$s.Split('=',2)
   $kv[$k[0]]=$k[1]
  }
  if($kv.etw -ceq 'true'){$valid+=@($kv)}
 }
 if(!$valid.Count){QA-Write $profile 'fallback' ([ordered]@{message='No ETW arms captured; use bounded startup.tsv thread entries.'});return}
 Invoke-WebRequest 'https://api.nuget.org/v3-flatcontainer/microsoft.diagnostics.tracing.traceevent/3.1.23/microsoft.diagnostics.tracing.traceevent.3.1.23.nupkg' -OutFile $pkg -TimeoutSec 35
 if((Get-FileHash -LiteralPath $pkg).Hash.ToLowerInvariant() -cne $expected){throw 'TraceEvent Microsoft package pin failed.'}
 Expand-Archive -LiteralPath $pkg -DestinationPath $dir
 $dll=Join-Path $dir 'lib\netstandard2.0'
 foreach($n in 'Microsoft.Diagnostics.FastSerialization.dll','Microsoft.Diagnostics.Tracing.TraceEvent.dll'){
  Add-Type -Path (Join-Path $dll $n)
 }
 foreach($row in $valid) {
  $label=$row.label
  if($label -cnotmatch '^(A1|A2|R1|R2)$'){throw 'Illegal trial'}
  try {
   $et=Join-Path $traces ($label+'.etl')
   $log=[Microsoft.Diagnostics.Tracing.Etlx.TraceLog]::OpenOrConvert($et)
   try {
    $span=$log.SessionDuration.TotalMilliseconds
    $main=$log.Processes.GetProcess([int]$row.main,$span)
    if($null -eq $main -or $main.Name -ine 'Path' -or $main.StartTimeRelativeMsec -le 0){throw 'Exact owned Path PID not linked to trace start'}
    $start=$main.StartTimeRelativeMsec
    $freq=$log.SampleProfileInterval.TotalMilliseconds
    QA-Write $profile 'recording' ([ordered]@{label=$label;lost=$log.EventsLost;session_ms=$span;cpu_sample_ms=$freq;path_start_ms=$start})
    foreach($role in 'main','helper'){
     $pidv=if($role -eq 'main'){[int]$row.main}else{[int]$row.helper}
     $owned=$log.Processes.GetProcess($pidv,$span)
     $wanted=if($role -eq 'main'){'Path'}else{'directlook'}
     if($null -eq $owned -or $owned.Name -ine $wanted -or $owned.StartTimeRelativeMsec -le 0){throw 'Wrong or missing helper PID'}
     $hist=@{}; $ip=@{}; $threads=@{}; $cover=@{}; $byEpoch=@{}; $rvas=@{}
     $items=$owned.EventsInProcess.FilterByTime($start,$start+13500)
     foreach($ev in $items){
      if($ev.ProcessID -ne $pidv -or $ev -isnot [Microsoft.Diagnostics.Tracing.Parsers.Kernel.SampledProfileTraceData]){continue}
      $epoch=Bucket $ev $start
      if(!$epoch){continue}
      Incr $byEpoch $epoch
      Incr $threads ($epoch+'|'+$ev.ThreadID)
      $stack=[Microsoft.Diagnostics.Tracing.Etlx.TraceLogExtensions]::CallStack($ev)
      if($null -eq $stack){continue}
      Incr $cover $epoch
      $family=[Collections.Generic.List[string]]::new()
      $prev=''
      $top=''
      $seenPath=$false
      $bestRva=''
      for($d=0;$d -lt 64 -and $null -ne $stack;$d++){
       $frame=$stack.CodeAddress
       $module=AppModule $frame
       if($d -eq 0){$top=$module}
       if($module -ne $prev -and $family.Count -lt 9){$family.Add($module);$prev=$module}
       if(!$seenPath -and $module -eq $wanted.ToLowerInvariant()){
        $seenPath=$true
        $fm=$frame.ModuleFile
        if($null -ne $fm -and $fm.ImageBase -le $frame.Address -and $fm.ImageEnd -gt $frame.Address){
         $off=$frame.Address-$fm.ImageBase
         $bestRva=('0x{0:x}' -f $off)
        }
       }
       $stack=$stack.Caller
      }
      Incr $hist ($epoch+'|'+($family -join '>'))
      Incr $ip ($epoch+'|'+$top)
      if($bestRva){Incr $rvas ($epoch+'|'+$bestRva)}
     }
     foreach($key in $byEpoch.Keys){
      $known=if($cover.ContainsKey($key)){$cover[$key]}else{0}
      QA-Write $profile 'coverage' ([ordered]@{label=$label;role=$role;epoch=$key;samples=$byEpoch[$key];stack_samples=$known;
        estimated_cpu_ms=($byEpoch[$key]*$freq)})
     }
     EmitTop $profile $hist $label $role 'stack_modules' $freq
     EmitTop $profile $ip $label $role 'leaf_module' $freq
     EmitTop $profile $threads $label $role 'thread_id' $freq
     EmitTop $profile $rvas $label $role 'first_own_rva' $freq
    }
   }finally{$log.Dispose()}
  }catch{
   # Error type only; do not retain paths, raw ETL or unrelated process names.
   QA-Write $profile 'analysis_error' ([ordered]@{label=$label;kind=$_.Exception.GetType().Name;line=$_.InvocationInfo.ScriptLineNumber})
   Write-Host "ETW report unavailable for $label at script line $($_.InvocationInfo.ScriptLineNumber); fallback retained."
  }
 }
}catch{
 QA-Write $profile 'fallback' ([ordered]@{kind=$_.Exception.GetType().Name;line=$_.InvocationInfo.ScriptLineNumber;message='No ETW reduced evidence; use scalar thread samples.'})
}finally{$profile.Dispose()}
