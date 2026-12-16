param([string]$Root,[string]$Out,[string]$Harness,[ValidateSet('measure','ux')][string]$Lane='measure')
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
if($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
 [int](Get-CimInstance Win32_OperatingSystem).ProductType -eq 1 -or $PSVersionTable.PSVersion.Major -ne 5){
 throw 'Only disposable Windows Server WinPS5 STA.'
}
$rootFull=[IO.Path]::GetFullPath($Root)
$temp=[IO.Path]::GetFullPath($env:NATIVE_PILOT_NTFS_TEMP).TrimEnd('\')+'\'
if(!$rootFull.StartsWith($temp,[StringComparison]::OrdinalIgnoreCase) -or
   (Split-Path -Leaf $rootFull) -ne 'native-path-arke-pilot'){throw 'Invalid disposable fixture root.'}
if(([IO.DriveInfo]::new([IO.Path]::GetPathRoot($rootFull))).DriveFormat -cne 'NTFS'){throw 'NTFS only.'}
$official=Join-Path $rootFull 'pathpkg\current\Path.exe'
$look=Join-Path $rootFull 'pathpkg\current\directlook.exe'
$qaLook=Join-Path $rootFull 'qa-build\directlook.exe'
$instrumented=Join-Path $rootFull 'qa-build\Path.exe'
$seedPath=Join-Path $rootFull 'pathpkg\data\settings.toml'
function SHA([string]$path){(Get-FileHash -LiteralPath $path).Hash.ToLowerInvariant()}
$lookHash='4867db258633854cc955c2ce36ca388ebfb0fafdccf6423d83f2aaaec73b9dd3'
$releaseHash='42661e5bc0bfaa05b90c18f58ef93b41b312de093494b45d56b16c1e8a1f4c34'
if((SHA $official) -cne $releaseHash -or (SHA $look) -cne $lookHash -or (SHA $qaLook) -cne $lookHash -or
 (SHA $seedPath) -cne '866eb1b4f8a380a00becf9226fab2db869dfdc72973168dede08124ddde762d9' -or
 (SHA $instrumented) -cne $env:QA_PATH_HASH){throw 'Exact inputs not pinned.'}
$null=New-Item -ItemType Directory -Force $Out
. (Join-Path $Harness 'flat-reporter.ps1')
$events=Open-QAWriter (Join-Path $Out ('settings-memo-'+$Lane+'.tsv'))
$os=Get-CimInstance Win32_OperatingSystem
QA-Write $events 'meta' ([ordered]@{
  host=$os.Caption; windows_build=$os.BuildNumber; fixture='one static text file; no index'
  branch=$env:GITHUB_SHA;base='06adeaf67eafd74067c10e2618a6c7a31d00fd47'; qa_sha=$env:QA_PATH_HASH
  release_sha=$releaseHash;directlook_sha=$lookHash;no_uia=$true;no_install=$true
})
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition (Get-Content -Raw -LiteralPath (Join-Path $Harness 'QuickSourceDriver.cs'))
[PathAB]::DpiAware()
$small=Join-Path $rootFull 'gate-source'
if(!(Test-Path -LiteralPath $small)){
 $null=New-Item -ItemType Directory $small
 [IO.File]::WriteAllText((Join-Path $small 'source-ready.txt'),'synthetic')
}
$seed=[IO.File]::ReadAllText($seedPath).Replace('language = "ru-RU"','language = "en-US"').TrimEnd()+[Environment]::NewLine+@'
restore_session = false
star_asked = true
starts = 1
adaptive_offered = true
default_view = "details"
default_group = "none"
preview_open = false
show_hidden = false
show_statusbar = true
name_index = false
run_in_background = false
animations = "off"
directlook_enabled = true
quick_search = true
quick_search_bookmarks = false
'@
function New-Profile([string]$n) {
 $path=Join-Path $rootFull ('profile-'+$n)
 if(Test-Path -LiteralPath $path){throw 'Expected fresh synthetic app profile.'}
 $null=New-Item -ItemType Directory $path
 [IO.File]::WriteAllText((Join-Path $path 'settings.toml'),$seed,[Text.UTF8Encoding]::new($false))
 return $path
}
function Wait-Until($clock,[int]$ms) {
 while($clock.ElapsedMilliseconds -lt $ms){
  $remaining=$ms-$clock.ElapsedMilliseconds
  if($remaining -le 0){break}
  Start-Sleep -Milliseconds ([Math]::Min(85,$remaining))
 }
}
function MainWindow($j) {
 $t=[Diagnostics.Stopwatch]::StartNew()
 while($t.ElapsedMilliseconds -lt 9000){
  foreach($h in [PathAB]::Visible()){
   if([PathAB]::Owner($h) -eq $j.Id -and [PathAB]::Caption($h).Contains('gate-source')){return $h}
  }
  Start-Sleep -Milliseconds 30
 }
 return [IntPtr]::Zero
}
function Popup($j,[IntPtr]$main) {
 $t=[Diagnostics.Stopwatch]::StartNew()
 while($t.ElapsedMilliseconds -lt 1300) {
  $h=[PathAB]::GetForegroundWindow()
  if($h -ne $main -and [PathAB]::Owner($h) -eq $j.Id -and [PathAB]::Class($h) -cne '#32768'){
   $vp=[PathAB]::ReadViewport($h)
   if($vp.Width -ge 525 -and $vp.Width -le 780 -and $vp.Height -ge 32 -and $vp.Contained()){return $h}
  }
  Start-Sleep -Milliseconds 45
 }
 return [IntPtr]::Zero
}
function Picture([IntPtr]$h,[int]$pidn,[string]$name) {
 if([PathAB]::Owner($h) -ne $pidn -or [PathAB]::GetForegroundWindow() -ne $h){return $false}
 $vp=[PathAB]::ReadViewport($h)
 if(!$vp.Contained()){return $false}
 $bmp=[Drawing.Bitmap]::new($vp.Width,$vp.Height)
 $g=[Drawing.Graphics]::FromImage($bmp)
 try {
  $g.CopyFromScreen($vp.Origin.X,$vp.Origin.Y,0,0,$bmp.Size)
  if([PathAB]::Owner($h) -eq $pidn -and [PathAB]::GetForegroundWindow() -eq $h){
   $bmp.Save((Join-Path $Out $name),[Drawing.Imaging.ImageFormat]::Png)
   return $true
  }
  return $false
 }finally{$g.Dispose();$bmp.Dispose()}
}
function Pids($job,[string]$label,[int]$mark,$clock){
 $stamp=$clock.Elapsed.TotalMilliseconds
 QA-Write $events 'cpu_job' ([ordered]@{arm=$label;mark_ms=$mark;observed_ms=$stamp;cpu_ms=$job.CpuMilliseconds()})
 foreach($v in @($job.Pids())){
  try {$p=[Diagnostics.Process]::GetProcessById($v)}catch [ArgumentException]{continue}
  try {
   if(!$p.HasExited -and $p.ProcessName -in 'Path','directlook'){
    QA-Write $events 'cpu_process' ([ordered]@{arm=$label;mark_ms=$mark;pid=$v;kind=$p.ProcessName
     cpu_ms=$p.TotalProcessorTime.TotalMilliseconds;private_bytes=$p.PrivateMemorySize64})
   }
  }catch [InvalidOperationException]{}catch [System.ComponentModel.Win32Exception]{}finally{$p.Dispose()}
 }
}

function Trace($cfg,[string]$label) {
 $file=Join-Path $cfg 'Path.log'
 $n=0
 if(Test-Path -LiteralPath $file){
  foreach($line in Get-Content -LiteralPath $file -Tail 700){
   if($line -match 'settings-memo-qa:'){
    $g=[regex]::Match($line,'settings-memo-qa: mode=(baseline|memo) raw=(\d+) calls=(\d+) successes=(\d+) rows=(\d+)$')
    if(!$g.Success){throw 'Unexpected shape in catalogue trace.'}
    QA-Write $events 'catalogue' ([ordered]@{arm=$label;mode=$g.Groups[1].Value;raw=[long]$g.Groups[2].Value;
     calls=[long]$g.Groups[3].Value;successes=[long]$g.Groups[4].Value;rows=[long]$g.Groups[5].Value})
   }
   if($line -notmatch 'quick-source:'){continue}
   $m=[regex]::Match($line,'quick-source: source=(apps_folder|settings_catalogue) outcome=(listed|error|no_sources|cache_hit|rebuilt) rows=(\d+) process_start_ms=(\d+) wall_us=(\d+) thread_cpu_us=(-1|\d+)$')
   if(!$m.Success){throw 'Unexpected shape in Quick Search source trace.'}
   $n++
   QA-Write $events 'source' ([ordered]@{arm=$label;source=$m.Groups[1].Value;outcome=$m.Groups[2].Value;
     rows=[long]$m.Groups[3].Value;time_from_creation_ms=[long]$m.Groups[4].Value;
     wall_us=[long]$m.Groups[5].Value;thread_cpu_us=[long]$m.Groups[6].Value})
  }
 }
 return $n
}
function Run-Trace([string]$label,[string]$cfg,[string]$mode,[bool]$fresh) {
 $pre=Test-Path -LiteralPath (Join-Path $cfg 'settings-catalogue.tsv')
 if($fresh -and $pre){throw 'Unexpected persistent settings catalog'}
 # Leave the profile and cache intact, but rotate its owned diagnostic log to avoid counting the previous process.
 $priorLog=Join-Path $cfg 'Path.log'
 if(Test-Path -LiteralPath $priorLog){Rename-Item -LiteralPath $priorLog -NewName ('prior-'+$label+'.log')}
 $vars=@("PATH_CONFIG_DIR=$cfg","RUSTYFILES_CONFIG_DIR=$cfg",'RUSTYFILES_NO_INDEX=1','RUST_LOG=info')
 $vars+=@('RUSTYFILES_TRACE_QUICK_SOURCES=1',"PATH_SETTINGS_MEMO_QA_MODE=$mode")
 $job=$null; $closed=$false
 try {
  Write-Host "trace $label fresh=$fresh mode=$mode"
  $age=[Diagnostics.Stopwatch]::StartNew()
  $job=[PathAB+PathJob]::Start($instrumented,$small,$vars,'')
  $h=MainWindow $job
  if($h -eq [IntPtr]::Zero){throw 'Owned fixture window missing.'}
  foreach($mark in 1500,5000,8000,12000,16000,20000){
   Wait-Until $age $mark
   Pids $job $label $mark $age
  }
  if($fresh){$null=[PathAB]::Focus($h);$null=Picture $h $job.Id "$label-source-window.png"}
  if([PathAB]::Close($h,$job.Id)){
   $end=[Diagnostics.Stopwatch]::StartNew()
   while($job.Id -in @($job.Pids()) -and $end.ElapsedMilliseconds -lt 2800){Start-Sleep -Milliseconds 35}
   $closed=($job.Id -notin @($job.Pids()))
  }
 }finally{
  if($null -ne $job){
   $null=$job.StopAndWait(1800)
   QA-Write $events 'cleanup' ([ordered]@{arm=$label;remaining=[int](@($job.Pids()).Count)})
   $job.Dispose()
  }
 }
 $traceCount=Trace $cfg $label
 $cat=Join-Path $cfg 'settings-catalogue.tsv'
 $post=Test-Path -LiteralPath $cat
 $fingerprint=if($post){SHA $cat}else{$null}
 $bytes=if($post){(Get-Item -LiteralPath $cat).Length}else{$null}
 QA-Write $events 'trace_trial' ([ordered]@{arm=$label;fresh_profile=$fresh;variant=$mode;cache_before=$pre;cache_after=$post;
  trace_rows=$traceCount;cache_sha256=$fingerprint;cache_bytes=$bytes;closed_gracefully=$closed})
 if(!$closed){throw 'Unproven persist state; do not pretend repeat profile.'}
}
function Run-UX([string]$label,[string]$q,[int]$after,[string]$mode) {
 $cfg=New-Profile $label
 $vars=@("PATH_CONFIG_DIR=$cfg","RUSTYFILES_CONFIG_DIR=$cfg",'RUSTYFILES_NO_INDEX=1',"PATH_SETTINGS_MEMO_QA_MODE=$mode")
 $job=$null
 try {
  Write-Host "quick popup $label variant $mode planned $after ms since owned main"
  $age=[Diagnostics.Stopwatch]::StartNew()
  $job=[PathAB+PathJob]::Start($instrumented,$small,$vars,'')
  $from=MainWindow $job
  if($from -eq [IntPtr]::Zero -or ![PathAB]::Focus($from)){throw 'Only an owned foreground window may receive input.'}
  $ready=[Diagnostics.Stopwatch]::StartNew()
  Wait-Until $ready $after
  if([PathAB]::Owner($from) -ne $job.Id -or ![PathAB]::Focus($from)){throw 'Lost owned foreground before input.'}
  $inputAge=$age.Elapsed.TotalMilliseconds
  $sent=[Diagnostics.Stopwatch]::StartNew()
  [PathAB]::QuickHotkey($from,$job.Id)
  $pop=Popup $job $from
  if($pop -eq [IntPtr]::Zero){
   QA-Write $events 'ux' ([ordered]@{arm=$label;query=$q;planned_after_main_ms=$after;mode=$mode;input_age_ms=$inputAge;owner_popup=$false})
   return
  }
  $popupMs=$sent.Elapsed.TotalMilliseconds
  $queryClock=[Diagnostics.Stopwatch]::StartNew()
  [PathAB]::ResultQuery($pop,$job.Id,$q)
  foreach($m in 900,4000){
   Wait-Until $queryClock $m
   $t0=$queryClock.Elapsed.TotalMilliseconds
   $captured=Picture $pop $job.Id "$label-$m.png"
   QA-Write $events 'capture' ([ordered]@{arm=$label;query=$q;requested_ms=$m;observed_start_ms=$t0;observed_done_ms=$queryClock.Elapsed.TotalMilliseconds;
    owned=$captured})
  }
  QA-Write $events 'ux' ([ordered]@{arm=$label;query=$q;planned_after_main_ms=$after;mode=$mode;input_age_ms=$inputAge;owner_popup=$true;popup_observed_ms=$popupMs})
 }finally{
  if($null -ne $job){
   $null=$job.StopAndWait(1800)
   QA-Write $events 'cleanup' ([ordered]@{arm=$label;remaining=[int](@($job.Pids()).Count)})
   $job.Dispose()
  }
 }
}

try {
 if($Lane -eq 'measure'){
  Run-Trace 'WarmOS' (New-Profile 'warmup') 'baseline' $true
  Run-Trace 'AA1' (New-Profile 'aa1') 'baseline' $true
  Run-Trace 'AA2' (New-Profile 'aa2') 'baseline' $true
  $a1=New-Profile 'a1';$b1=New-Profile 'b1'
  Run-Trace 'A1' $a1 'baseline' $true
  Run-Trace 'B1' $b1 'memo' $true
  $a2=New-Profile 'a2';$b2=New-Profile 'b2'
  Run-Trace 'B2' $b2 'memo' $true
  Run-Trace 'A2' $a2 'baseline' $true
  Run-Trace 'RA1' $a1 'baseline' $false
  Run-Trace 'RB1' $b1 'memo' $false
 }else{
  foreach($offset in 0,7000,12000){
   $order=if($offset -eq 7000){@('memo','baseline')}else{@('baseline','memo')}
   foreach($q in 'notepad','mouse'){
    foreach($mode in $order){
     $label="UX-$offset-$q-$mode"
     try {Run-UX $label $q $offset $mode}catch{
      QA-Write $events 'ux_skip' ([ordered]@{arm=$label;kind=$_.Exception.GetType().Name;line=$_.InvocationInfo.ScriptLineNumber})
     }
    }
   }
  }
 }
}catch{
 QA-Write $events 'error' ([ordered]@{kind=$_.Exception.GetType().Name;line=$_.InvocationInfo.ScriptLineNumber;stack=$_.ScriptStackTrace})
 throw
} finally {$events.Dispose()}
