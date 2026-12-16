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
$arkeBin=Join-Path $rootFull 'arke.exe'
$expected=[ordered]@{
 path='42661e5bc0bfaa05b90c18f58ef93b41b312de093494b45d56b16c1e8a1f4c34';
 directlook='4867db258633854cc955c2ce36ca388ebfb0fafdccf6423d83f2aaaec73b9dd3';
 seed='866eb1b4f8a380a00becf9226fab2db869dfdc72973168dede08124ddde762d9';
 arke='b502eac7cdc6e5ba76c9e73735e1626cf428c5a70b63474f16b0e678d7a21a98'
}
foreach($q in @(@('path',$pathBin),@('directlook',$lookBin),@('seed',$pathSeed),@('arke',$arkeBin))){
 if((Get-FileHash -LiteralPath $q[1]).Hash.ToLowerInvariant() -cne $expected[$q[0]]){throw "Not exact release bytes: $($q[0])"}
}
$null=New-Item -ItemType Directory -Force $Out
. (Join-Path $Harness 'flat-reporter.ps1')
$events=Open-QAWriter (Join-Path $Out 'pilot.tsv')
$os=Get-CimInstance Win32_OperatingSystem
QA-Write $events 'meta' ([ordered]@{os=$os.Caption; build=$os.BuildNumber; culture=[Globalization.CultureInfo]::CurrentUICulture.Name
  host=$env:ImageVersion; path=$expected.path; arke=$expected.arke; look=$expected.directlook; files=100000
  file_cache='warm'; process='new per trial'; index='disabled both'; shell='no takeover, no install'; source=$env:GITHUB_SHA})
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase,System.Windows.Forms,System.Drawing
$assembly=@([System.Windows.Automation.AutomationElement].Assembly.Location,
 [System.Windows.Automation.ControlType].Assembly.Location,[System.Windows.Rect].Assembly.Location,
 [System.Diagnostics.Process].Assembly.Location)|Select-Object -Unique
Add-Type -TypeDefinition (Get-Content -Raw -LiteralPath (Join-Path $Harness 'PathAB-pilot.cs')) -ReferencedAssemblies $assembly
[PathAB]::DpiAware()
$small=Join-Path $rootFull 'gate-source'
$large=Join-Path $rootFull 'gate-large'
$null=New-Item -ItemType Directory $small,$large
[IO.File]::WriteAllText((Join-Path $small 'source-ready.txt'),'synthetic')
[PathAB]::MakeFiles($large,100000)
$warm=0
foreach($f in [IO.Directory]::EnumerateFiles($large)){$warm++}
if($warm -ne 100000){throw 'Inconsistent shared fixture'}
Write-Host "Created and enumerated $warm shared synthetic NTFS entries."
function Phase($label,$step) {
 Write-Host "$label $step"
 QA-Write $events 'phase' ([ordered]@{label=$label;step=$step})
}
function OwnedWindow($job) {
 $clock=[Diagnostics.Stopwatch]::StartNew()
 while($clock.ElapsedMilliseconds -lt 6000){
  foreach($h in [PathAB]::Visible()){
   if([PathAB]::Owner($h) -eq $job.Id -and [PathAB]::Caption($h).Contains('gate-source')){return $h}
  }
  Start-Sleep -Milliseconds 25
 }
 return [IntPtr]::Zero
}
function Footprint($job,[string]$label,[string]$stage,$clock) {
 $cpu=$job.CpuMilliseconds()
 $private=[long]0
 $working=[long]0
 $processes=@()
 foreach($pidn in $job.Pids()){
  try{
   $proc=[Diagnostics.Process]::GetProcessById($pidn)
   try{
    if($proc.HasExited){continue}
    $name=$proc.ProcessName
    $pv=$proc.PrivateMemorySize64
    $ws=$proc.WorkingSet64
    $pc=$proc.TotalProcessorTime.TotalMilliseconds
    $private+=$pv; $working+=$ws; $processes+=@($name)
    QA-Write $events 'process' ([ordered]@{label=$label;stage=$stage;name=$name;pid=$pidn
      main=($pidn -eq $job.Id);private_bytes=$pv;working_bytes=$ws;cpu_ms=$pc})
   }finally{$proc.Dispose()}
  }catch [System.ArgumentException]{}
 }
 QA-Write $events 'footprint' ([ordered]@{label=$label;stage=$stage;elapsed_ms=$clock.Elapsed.TotalMilliseconds
  private_bytes=$private;working_bytes=$working;cpu_ms=$cpu;count=$processes.Count;Names=($processes -join ',')})
 return $cpu
}
function Snap([IntPtr]$h,[int]$owner,[string]$name) {
 if([PathAB]::Owner($h) -ne $owner -or [PathAB]::GetForegroundWindow() -ne $h){return}
 $vp=[PathAB]::ReadViewport($h)
 if(!$vp.Contained()){return}
 $bmp=[Drawing.Bitmap]::new($vp.Width,$vp.Height)
 $g=[Drawing.Graphics]::FromImage($bmp)
 try {
  $g.CopyFromScreen($vp.Origin.X,$vp.Origin.Y,0,0,$bmp.Size)
  if([PathAB]::Owner($h) -eq $owner -and [PathAB]::GetForegroundWindow() -eq $h){
   $bmp.Save((Join-Path $Out $name),[Drawing.Imaging.ImageFormat]::Png)
  }
 }finally{$g.Dispose();$bmp.Dispose()}
}
function Run-Trial([string]$app,[string]$lane,[int]$pair,[int]$ordinal) {
 $label="$lane-$pair-$ordinal-$app"
 $variant=Join-Path $rootFull $label
 $cfg=Join-Path $variant 'data'
 $null=New-Item -ItemType Directory -Force $cfg
 $exe=$pathBin
 $argsPrefix=''
 $vars=@()
 if($app -eq 'Path'){
  $s=[IO.File]::ReadAllText($pathSeed).Replace('language = "ru-RU"','language = "en-US"')
  $s=$s.TrimEnd()+[Environment]::NewLine+@'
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
animations = "off"
'@
  [IO.File]::WriteAllText((Join-Path $cfg 'settings.toml'),$s,[Text.UTF8Encoding]::new($false))
  $vars=@("PATH_CONFIG_DIR=$cfg","RUSTYFILES_CONFIG_DIR=$cfg")
  if($lane -eq 'core-only'){$vars+=@('RUSTYFILES_MULTI_INSTANCE=1')}
 }else {
  $exe=Join-Path $variant 'arke.exe'
  Copy-Item -LiteralPath $arkeBin -Destination $exe
  $settings=[ordered]@{global_search=$false;show_hidden=$false;show_extensions=$true;update_auto=$false;
   show_thumbnails=$false;default_view='details';remember_folder_views=$false;sort_by='name';sort_descending=$false;
   open_folders_in_arke=$false;win_e_opens_arke=$false;start_menu=$false;status_chip=$true}
  if($lane -eq 'core-only'){
   $argsPrefix='--no-resident'; $vars=@('ARKE_NO_SHELL_HOST=1'); $settings.keep_running=$false
  }
  [IO.File]::WriteAllText((Join-Path $cfg 'settings.json'),($settings|ConvertTo-Json -Compress),[Text.UTF8Encoding]::new($false))
  [IO.File]::WriteAllText((Join-Path $variant 'portable'),'')
 }
 $job=$null; $h=[IntPtr]::Zero
 try {
  Phase $label 'launch'
  $job=[PathAB+PathJob]::Start($exe,$small,$vars,$argsPrefix)
  $h=OwnedWindow $job
  if($h -eq [IntPtr]::Zero){throw 'No job-owned source fixture window; no input sent.'}
  if(![PathAB]::Focus($h)){throw 'Owned fixture window could not safely receive input.'}
  $vp=[PathAB]::FitClient($h,$job.Id,952,650,4)
  if(!$vp.Matches(952,650,96,4)){throw 'Viewport not matched at 96dpi; no comparable run.'}
  $before=[Diagnostics.Stopwatch]::StartNew()
  $source=[PathAB]::PilotWatch($h,$job.Id,'source-ready','gate-source',$before,1200,$false)
  while($before.ElapsedMilliseconds -lt 3200){
   if($before.ElapsedMilliseconds -ge 1200 -and $source.Done){break}
   Start-Sleep -Milliseconds 40
  }
  Phase $label 'source fixture'
  $sourceProof=$source.Done -and $source.FirstRow -ge 0
  # The source phase is fixed 3s from source observation start, even if its provider didn't respond;
  # report readiness and exclude such trials from primary UI latency comparison.
  while($before.ElapsedMilliseconds -lt 3000){Start-Sleep -Milliseconds 22}
  $null=Footprint $job $label 'source-3s' $before
  if([PathAB]::Owner($h) -ne $job.Id -or ![PathAB]::Caption($h).Contains('gate-source') -or ![PathAB]::Focus($h)){
   throw 'Lost owned source fixture before navigation.'
  }
  [PathAB]::PilotAddress($h,$large)
  $prior=$job.CpuMilliseconds()
  Phase $label 'Ctrl+L / Enter into shared target'
  $since=[Diagnostics.Stopwatch]::StartNew()
  [PathAB]::Enter($h)
  $w=[PathAB]::PilotWatch($h,$job.Id,'gate000000-keep','gate-large',$since,2850,$true)
  $click=-1.0; $missClick=$null; $targetTitle=$false
  while($since.ElapsedMilliseconds -lt 3000){
   if(!$targetTitle -and [PathAB]::Caption($h).Contains('gate-large')){$targetTitle=$true}
   if($click -lt 0 -and $null -eq $missClick -and $w.Progress -gt 0){
    if([PathAB]::Owner($h) -eq $job.Id -and [PathAB]::GetForegroundWindow() -eq $h -and $targetTitle){
     try {
      $pt=[PathAB+PT]::new();$pt.X=$w.X;$pt.Y=$w.Y
      [PathAB]::Click($h,$pt);$click=$since.Elapsed.TotalMilliseconds
     } catch { $missClick=$_.Exception.GetType().Name }
    }
   }
   Start-Sleep -Milliseconds 14
  }
  $cpu3=Footprint $job $label 'folder-3s' $since
  if(!$targetTitle){throw 'Input did not open shared target (no comparison for this trial).'}
  if($lane -eq 'normal' -and $pair -eq 0){Snap $h $job.Id "$app-100k-client.png"}
  while($since.ElapsedMilliseconds -lt 10000){Start-Sleep -Milliseconds 110}
  $cpu10=Footprint $job $label 'folder-10s' $since
  $ids=@($job.Pids())
  $allowed=if($app -eq 'Path'){@($pathBin,$lookBin)}else{@($exe)}
  $listed=@(Get-CimInstance Win32_Process -Filter "Name='Path.exe' OR Name='directlook.exe' OR Name='arke.exe'"|Where-Object {$_.ExecutablePath -and $_.ExecutablePath -in $allowed})
  foreach($x in $listed){
   if([int]$x.ProcessId -notin $ids){throw 'Known test binary escaped owned kernel Job. Reject resource result.'}
   $role=if([int]$x.ProcessId -eq $job.Id){'main'}elseif($x.Name -ieq 'directlook.exe'){'DirectLook'}elseif($x.CommandLine -like '*--shell-host*'){'shell-host'}else{'other'}
   QA-Write $events 'role' ([ordered]@{label=$label;name=$x.Name;pid=[int]$x.ProcessId;role=$role})
  }
  $copyReady=$w.Done
  $row1=$null; $rowSelected=$null; $full=$null; $fullText=$null
  if($copyReady) {
   if($w.FirstRow -ge 0){$row1=$w.FirstRow}
   if($w.SelectedRow -ge 0 -and $click -ge 0){$rowSelected=$w.SelectedRow}
   if($w.FullCount -ge 0){$full=$w.FullCount;$fullText=$w.FullText}
  }
  QA-Write $events 'trial' ([ordered]@{label=$label;app=$app;lane=$lane;pair=$pair;ordinal=$ordinal;
   source_proved=$sourceProof;target_title=$targetTitle;observer_done=$copyReady;headers=$w.Headers;iterations=$w.Iterations;
   viewport_w=$vp.Width;viewport_h=$vp.Height;dpi=[int]$vp.Dpi;
   first_visible_eligible_ms=$row1;first_selected_ms=$rowSelected;count_accessible_ms=$full;count_text=$fullText;
   click_ms=$click;click_error=$missClick;observer_error=$w.Error;cpu_enter_to_3s_ms=($cpu3-$prior);
   cpu_3s_to_10s_ms=($cpu10-$cpu3)})
  Phase $label 'complete'
 } finally {
  if($null -ne $job){
   $null=$job.StopAndWait(1800)
   QA-Write $events 'cleanup' ([ordered]@{label=$label;remaining=[int](@($job.Pids()).Count)})
   $job.Dispose()
  }
 }
}
try {
 foreach($p in @(@('normal',0,'Path','Arke'),@('normal',1,'Arke','Path'),@('repeat-path',0,'Path','Path'),@('core-only',0,'Arke','Path'))){
  for($o=0;$o -lt 2;$o++){
   try{Run-Trial $p[$o+2] $p[0] $p[1] $o}catch{
    QA-Write $events 'error' ([ordered]@{app=$p[$o+2];lane=$p[0];pair=$p[1];ordinal=$o;message=$_.Exception.Message;stack=$_.ScriptStackTrace})
    Write-Host "Excluded trial $($p[0]) / $($p[$o+2]): $($_.Exception.Message)"
   }
  }
 }
}finally{$events.Dispose()}
