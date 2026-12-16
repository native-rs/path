param(
 [Parameter(Mandatory)][string]$Root,
 [Parameter(Mandatory)][string]$Harness,
 [Parameter(Mandatory)][string]$Out
)
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
if($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
 [int](Get-CimInstance Win32_OperatingSystem).ProductType -eq 1 -or $PSVersionTable.PSVersion.Major -ne 5){
 throw 'Only use disposable Windows Server via WinPS5 STA.'
}
$rootFull=[IO.Path]::GetFullPath($Root)
$temp=[IO.Path]::GetFullPath($env:NATIVE_PILOT_NTFS_TEMP).TrimEnd('\')+'\'
if(!$rootFull.StartsWith($temp,[StringComparison]::OrdinalIgnoreCase) -or
   (Split-Path -Leaf $rootFull) -ne 'native-path-arke-pilot'){throw 'Invalid disposable fixture root.'}
if(([IO.DriveInfo]::new([IO.Path]::GetPathRoot($rootFull))).DriveFormat -cne 'NTFS'){throw 'Need same NTFS data.'}
$pathBin=Join-Path $rootFull 'pathpkg\current\Path.exe'
$lookBin=Join-Path $rootFull 'pathpkg\current\directlook.exe'
$pathSeed=Join-Path $rootFull 'pathpkg\data\settings.toml'

$expected=[ordered]@{
 path='42661e5bc0bfaa05b90c18f58ef93b41b312de093494b45d56b16c1e8a1f4c34';
 directlook='4867db258633854cc955c2ce36ca388ebfb0fafdccf6423d83f2aaaec73b9dd3';
 seed='866eb1b4f8a380a00becf9226fab2db869dfdc72973168dede08124ddde762d9'
}
foreach($q in @(@('path',$pathBin),@('directlook',$lookBin),@('seed',$pathSeed))){
 if((Get-FileHash -LiteralPath $q[1]).Hash.ToLowerInvariant() -cne $expected[$q[0]]){throw "Not exact release bytes: $($q[0])"}
}
$null=New-Item -ItemType Directory -Force $Out
. (Join-Path $Harness 'flat-reporter.ps1')
$events=Open-QAWriter (Join-Path $Out 'startup.tsv')
$os=Get-CimInstance Win32_OperatingSystem
QA-Write $events 'meta' ([ordered]@{os=$os.Caption; build=$os.BuildNumber; culture=[Globalization.CultureInfo]::CurrentUICulture.Name
  host=$env:ImageVersion; path=$expected.path; look=$expected.directlook; files=1
  file_cache='OS cache outside experimental control'; scenario='first app profile vs repeat; only fresh processes'; process='new per trial'; index='disabled both'; shell='no takeover, no install, no UIA, no OCR or screenshots during samples'; source=$env:GITHUB_SHA})
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase,System.Windows.Forms,System.Drawing
$assembly=@([System.Windows.Automation.AutomationElement].Assembly.Location,
 [System.Windows.Automation.ControlType].Assembly.Location,[System.Windows.Rect].Assembly.Location,
 [System.Diagnostics.Process].Assembly.Location)|Select-Object -Unique
Add-Type -TypeDefinition (Get-Content -Raw -LiteralPath (Join-Path $Harness 'StartupDriver.cs')) -ReferencedAssemblies $assembly
Add-Type -TypeDefinition (Get-Content -Raw -LiteralPath (Join-Path $Harness 'StartupThreads.cs'))
[PathAB]::DpiAware()

$small=Join-Path $rootFull 'gate-source'
$null=New-Item -ItemType Directory $small
[IO.File]::WriteAllText((Join-Path $small 'source-ready.txt'),'synthetic folder; no external data')
$traceDir=Join-Path $rootFull 'traces'
$null=New-Item -ItemType Directory $traceDir
$wprCommand=Get-Command wpr.exe -ErrorAction SilentlyContinue
$script:wpr=if($null -ne $wprCommand){$wprCommand.Source}else{''}
if(!$script:wpr){
 $kit=Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Windows Kits\10\Windows Performance Toolkit\wpr.exe'
 if(Test-Path -LiteralPath $kit){$script:wpr=$kit}
}
$script:allowETW=![string]::IsNullOrWhiteSpace($script:wpr)
QA-Write $events 'collector' ([ordered]@{wpr=$script:allowETW;profile='CPU filemode';uia=$false;windows_symbols=$false;raw_etl='not uploaded'})
function Phase([string]$tag,[string]$phase) {
 Write-Host "$tag $phase"
 QA-Write $events 'phase' ([ordered]@{label=$tag;phase=$phase})
}
function NativeName([string]$name) {
 if($name -cmatch '^[A-Za-z0-9._ -]{1,80}$'){return $name}
 return ''
}
function Sample($job,[string]$tag,[int]$planned,$clock) {
 $stamp=$clock.Elapsed.TotalMilliseconds
 $total=$job.CpuMilliseconds()
 QA-Write $events 'job_sample' ([ordered]@{label=$tag;mark=$planned;at_ms=$stamp;cpu_ms=$total})
 foreach($pidn in $job.Pids()){
  try { $p=[Diagnostics.Process]::GetProcessById($pidn) }catch [System.ArgumentException]{continue}
  try {
   if($p.HasExited){continue}
   $name=NativeName $p.ProcessName
   if($name -notin 'Path','directlook'){continue}
   QA-Write $events 'proc_sample' ([ordered]@{label=$tag;mark=$planned;at_ms=$stamp;pid=$pidn
     name=$name;cpu_ms=$p.TotalProcessorTime.TotalMilliseconds;private_bytes=$p.PrivateMemorySize64})
   if($pidn -ne $job.Id){continue}
   $mod=@()
   foreach($m in $p.Modules){
    $start=[uint64]$m.BaseAddress.ToInt64()
    $mod+=@(@{s=$start;e=$start+$m.ModuleMemorySize;n=(NativeName $m.ModuleName)})
   }
   foreach($t in $p.Threads){
    try {
     $cpu=$t.TotalProcessorTime.TotalMilliseconds
     $entry=[QuietNames]::Entry($t.Id)
     $owner=@($mod|Where-Object {$entry -ge $_.s -and $entry -lt $_.e}|Select-Object -First 1)
     $n=if($owner.Count){$owner[0].n}else{''}
     $rva=if($owner.Count){'{0:x}' -f ($entry-$owner[0].s)}else{''}
     QA-Write $events 'thread' ([ordered]@{label=$tag;mark=$planned;tid=$t.Id;description=(NativeName ([QuietNames]::Read($t.Id)))
       cpu_ms=$cpu;module=$n;rva=$rva})
    }catch [InvalidOperationException]{}catch [System.ComponentModel.Win32Exception]{}finally{$t.Dispose()}
   }
  }catch [InvalidOperationException]{}catch [System.ComponentModel.Win32Exception]{}finally{$p.Dispose()}
 }
}
function FindOwned($job) {
 foreach($h in [PathAB]::Visible()){
  if([PathAB]::Owner($h) -eq $job.Id -and [PathAB]::Caption($h).Contains('gate-source')){return $h}
 }
 return [IntPtr]::Zero
}
function Wait-Until($clock,[int]$mark) {
 while($clock.ElapsedMilliseconds -lt $mark){
  $remaining=$mark-$clock.ElapsedMilliseconds
  if($remaining -le 0){break}
  Start-Sleep -Milliseconds ([Math]::Min(45,$remaining))
 }
}
function Pic([IntPtr]$h,[int]$pidn,[string]$tag) {
 $vp=[PathAB]::ReadViewport($h)
 if(!$vp.Contained() -or [PathAB]::Owner($h) -ne $pidn -or ![PathAB]::Focus($h)){return}
 $vp=[PathAB]::ReadViewport($h)
 $bmp=[Drawing.Bitmap]::new($vp.Width,$vp.Height)
 $g=[Drawing.Graphics]::FromImage($bmp)
 try {
  $g.CopyFromScreen($vp.Origin.X,$vp.Origin.Y,0,0,$bmp.Size)
  if([PathAB]::GetForegroundWindow() -eq $h -and [PathAB]::Owner($h) -eq $pidn){
   $bmp.Save((Join-Path $Out "$tag-source-window.png"),[Drawing.Imaging.ImageFormat]::Png)
  }
 }finally{$g.Dispose();$bmp.Dispose()}
}
$seed=[IO.File]::ReadAllText($pathSeed).Replace('language = "ru-RU"','language = "en-US"')
$seed=$seed.TrimEnd()+[Environment]::NewLine+@'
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
'@
foreach($profile in 'P1','P2'){
 $cfg=Join-Path $rootFull $profile
 $null=New-Item -ItemType Directory $cfg
 [IO.File]::WriteAllText((Join-Path $cfg 'settings.toml'),$seed,[Text.UTF8Encoding]::new($false))
}
$ids=@()
function Run-Start([string]$tag,[string]$profile,[bool]$fresh) {
 $cfg=Join-Path $rootFull $profile
 $trial=Join-Path $traceDir $tag
 $null=New-Item -ItemType Directory $trial
 $stderr=Join-Path $trial 'start-stderr.txt'
 $etl=Join-Path $traceDir "$tag.etl"
 $before=@(Get-ChildItem -LiteralPath $cfg -File).Count
 if($fresh -and $before -ne 1){throw 'Fresh fixture profile dirty.'}
 QA-Write $events 'profile' ([ordered]@{label=$tag;profile=$profile;fresh=$fresh;files_before=$before;settings_sha=(Get-FileHash -LiteralPath (Join-Path $cfg 'settings.toml')).Hash})
 $instance='NativePathStartup'+$tag
 $armed=$false; $recorded=$false; $job=$null; $h=[IntPtr]::Zero; $helpers=@()
 $closed=$false
 if($script:allowETW) {
  $begin=& $script:wpr -start CPU -filemode -instancename $instance 2>&1
  $status=$LASTEXITCODE
  $armed=($status -eq 0)
  if(!$armed){$script:allowETW=$false}
  QA-Write $events 'etw' ([ordered]@{label=$tag;op='start';code=$status;started=$armed})
  if(!$armed){Write-Host "WPR CPU unavailable (exit $status), bounded fallback remains."}
 }
 try {
  Phase $tag 'launch exact normal Path'
  $argsEnv=@("PATH_CONFIG_DIR=$cfg","RUSTYFILES_CONFIG_DIR=$cfg",'RUSTYFILES_NO_INDEX=1','RUSTYFILES_TRACE_START=1','RUSTYFILES_TRACE_LIVE=1')
  $start=[Diagnostics.Stopwatch]::StartNew()
  $job=[PathAB+PathJob]::Start($pathBin,$small,$argsEnv,'',$stderr)
  foreach($mark in 250,750,1500,3000,5000,8000,12000,13500){
   Wait-Until $start $mark
   Sample $job $tag $mark $start
   if($h -eq [IntPtr]::Zero){$h=FindOwned $job}
  }
  $main=[int]$job.Id
  foreach($idv in @($job.Pids())){
   if($idv -ne $main){
    try {
     $p=[Diagnostics.Process]::GetProcessById($idv)
     try{if($p.ProcessName -ieq 'directlook'){$helpers+=@($idv)}}finally{$p.Dispose()}
    }catch [System.ArgumentException]{}
   }
  }
  if($h -eq [IntPtr]::Zero -or [PathAB]::Owner($h) -ne $main){throw 'No verified Path window on synthetic source.'}
  if($helpers.Count -ne 1){throw 'Expected normal Path with one official hosted DirectLook.'}
  if($armed){
   $stop=& $script:wpr -stop $etl -instancename $instance 2>&1
   $status=$LASTEXITCODE
   $recorded=$status -eq 0 -and (Test-Path -LiteralPath $etl)
   if($recorded){$armed=$false}
   QA-Write $events 'etw' ([ordered]@{label=$tag;op='stop';code=$status;recorded=$recorded})
  }
  Pic $h $main $tag
  if([PathAB]::Close($h,$main)){
   $end=[Diagnostics.Stopwatch]::StartNew()
   while($main -in @($job.Pids()) -and $end.ElapsedMilliseconds -lt 2500){Start-Sleep -Milliseconds 45}
   $closed=($main -notin @($job.Pids()))
  }
 }finally{
  if($armed){
   $null=& $script:wpr -cancel -instancename $instance 2>&1
  }
  if($null -ne $job){
   $null=$job.StopAndWait(1800)
   QA-Write $events 'cleanup' ([ordered]@{label=$tag;remaining=[int](@($job.Pids()).Count)})
   $job.Dispose()
  }
 }
 if(Test-Path -LiteralPath $stderr){
  foreach($line in Get-Content -LiteralPath $stderr){
   $m=[regex]::Match($line,'^start: ([a-z ]{2,48}) at ([0-9]{1,8}) ms$')
   if($m.Success){
    QA-Write $events 'marker' ([ordered]@{label=$tag;name=$m.Groups[1].Value;age_ms=[int]$m.Groups[2].Value})
   }
  }
 }
 $logs=Join-Path $cfg 'Path.log'
 if(Test-Path -LiteralPath $logs) {
  $last=@(Get-Content -LiteralPath $logs -Tail 420|Where-Object {$_ -match 'live: first rows at'}|Select-Object -Last 1)
  if($last.Count){
   $m=[regex]::Match($last[0],'live: first rows at ([0-9]+) ms since navigation, ([0-9]+) ms since process start')
   if($m.Success){QA-Write $events 'first_render' ([ordered]@{label=$tag;nav_ms=[int]$m.Groups[1].Value;process_ms=[int]$m.Groups[2].Value})}
  }
 }
 $after=@(Get-ChildItem -LiteralPath $cfg -File).Count
 if(!$closed){throw 'Normal close did not persist the app profile; repeat not comparable.'}
 QA-Write $events 'trial' ([ordered]@{label=$tag;profile=$profile;main=$main;helper=[int]$helpers[0];fresh=$fresh;
  close_graceful=$closed;etw=$recorded;files_before=$before;files_after=$after;folder_items=1})
}
try {
 Run-Start 'A1' 'P1' $true
 Run-Start 'A2' 'P2' $true
 Run-Start 'R1' 'P1' $false
 Run-Start 'R2' 'P2' $false
}catch{
 QA-Write $events 'error' ([ordered]@{message=$_.Exception.Message;stack=$_.ScriptStackTrace})
 throw
}finally{$events.Dispose()}
