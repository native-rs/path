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
$events=Open-QAWriter (Join-Path $Out 'quiet.tsv')
$os=Get-CimInstance Win32_OperatingSystem
QA-Write $events 'meta' ([ordered]@{os=$os.Caption; build=$os.BuildNumber; culture=[Globalization.CultureInfo]::CurrentUICulture.Name
  host=$env:ImageVersion; path=$expected.path; look=$expected.directlook; files=100000
  file_cache='warm'; process='new per trial'; index='disabled both'; shell='no takeover, no install, no UIA, no OCR or screenshots during samples'; source=$env:GITHUB_SHA})
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase,System.Windows.Forms,System.Drawing
$assembly=@([System.Windows.Automation.AutomationElement].Assembly.Location,
 [System.Windows.Automation.ControlType].Assembly.Location,[System.Windows.Rect].Assembly.Location,
 [System.Diagnostics.Process].Assembly.Location)|Select-Object -Unique
Add-Type -TypeDefinition (Get-Content -Raw -LiteralPath (Join-Path $Harness 'PathAB-pilot.cs')) -ReferencedAssemblies $assembly
Add-Type -TypeDefinition (Get-Content -Raw -LiteralPath (Join-Path $Harness 'QuietNames.cs'))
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

function Sleep-To($clock,[int]$ms) {
 while($clock.ElapsedMilliseconds -lt $ms){
  $remaining=$ms-$clock.ElapsedMilliseconds
  if($remaining -le 0){break}
  Start-Sleep -Milliseconds ([Math]::Min(120,$remaining))
 }
}
function Threads($job,[string]$label,[string]$stage) {
 if($job.Id -notin @($job.Pids())){throw 'Main PID outside own job.'}
 $proc=[Diagnostics.Process]::GetProcessById($job.Id)
 try {
  foreach($th in $proc.Threads){
   try {
    try {
     $cpu=$th.TotalProcessorTime.TotalMilliseconds
     $name=[QuietNames]::Read($th.Id)
     QA-Write $events 'thread' ([ordered]@{label=$label;stage=$stage;tid=$th.Id;name=$name;cpu_ms=$cpu})
    }catch [System.InvalidOperationException]{}catch [System.ComponentModel.Win32Exception]{}
   }finally{$th.Dispose()}
  }
 }finally{$proc.Dispose()}
}
function Record($job,[string]$label,[string]$stage,$clock) {
 $null=Footprint $job $label $stage $clock
 Threads $job $label $stage
}
function Run-Quiet([string]$tag,[bool]$directlook,[bool]$multi) {
 $cfg=Join-Path $rootFull ('quiet-'+$tag)
 $null=New-Item -ItemType Directory $cfg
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
 $s+=[Environment]::NewLine+'directlook_enabled = '+$directlook.ToString().ToLowerInvariant()+[Environment]::NewLine
 [IO.File]::WriteAllText((Join-Path $cfg 'settings.toml'),$s,[Text.UTF8Encoding]::new($false))
 $vars=@("PATH_CONFIG_DIR=$cfg","RUSTYFILES_CONFIG_DIR=$cfg",'RUSTYFILES_NO_INDEX=1')
 if($multi){$vars+=@('RUSTYFILES_MULTI_INSTANCE=1')}
 QA-Write $events 'protocol' ([ordered]@{label=$tag;preview_setting=$directlook;multi_instance=$multi})
 $job=$null
 try {
  Phase $tag 'launch normal owned Path'
  $job=[PathAB+PathJob]::Start($pathBin,$small,$vars,'')
  $h=OwnedWindow $job
  if($h -eq [IntPtr]::Zero -or ![PathAB]::Focus($h)){throw 'No owned foreground fixture window.'}
  $vp=[PathAB]::FitClient($h,$job.Id,952,650,4)
  if(!$vp.Matches(952,650,96,4)){throw 'Unmatched viewport.'}
  $before=[Diagnostics.Stopwatch]::StartNew()
  Sleep-To $before 5000
  Record $job $tag 'before-5s' $before
  Sleep-To $before 12000
  Record $job $tag 'before-12s' $before
  if([PathAB]::Owner($h) -ne $job.Id -or ![PathAB]::Caption($h).Contains('gate-source') -or ![PathAB]::Focus($h)){
   throw 'Lost source fixture prior to Ctrl+L, no input sent.'
  }
  $inside=[PathAB+PT]::new()
  $inside.X=$vp.Origin.X+40
  $inside.Y=$vp.Origin.Y+55
  [PathAB]::MoveBenchCursor($h,$job.Id,$inside.X,$inside.Y)
  [PathAB]::PilotAddress($h,$large)
  Phase $tag 'Enter to shared 100k fixture (no accessibility client)'
  $since=[Diagnostics.Stopwatch]::StartNew()
  [PathAB]::Enter($h)
  Sleep-To $since 3000
  if(![PathAB]::Caption($h).Contains('gate-large')){throw 'Owned window did not open the target.'}
  Record $job $tag 'after-3s' $since
  Sleep-To $since 10000
  Record $job $tag 'after-10s' $since
  Sleep-To $since 17000
  Record $job $tag 'after-17s' $since
  Snap $h $job.Id "$tag-100k-client.png"
  $expectedLook=if($directlook -and !$multi){1}else{0}
  $look=@()
  $ids=@($job.Pids())
  foreach($x in @(Get-CimInstance Win32_Process -Filter "Name='Path.exe' OR Name='directlook.exe'"|
    Where-Object {$_.ExecutablePath -and $_.ExecutablePath -in @($pathBin,$lookBin)})) {
   if([int]$x.ProcessId -notin $ids){throw 'A known fixture binary left its evidence Job; reject accounting.'}
   if($x.Name -ieq 'directlook.exe'){$look+=@([int]$x.ProcessId)}
  }
  if($look.Count -ne $expectedLook){throw "Unexpected preview helper count $($look.Count) expected $expectedLook"}
  QA-Write $events 'trial' ([ordered]@{label=$tag;main=$job.Id;look=($look -join ',');helper_count=$look.Count;
   viewport_w=$vp.Width;viewport_h=$vp.Height;dpi=[int]$vp.Dpi})
 }finally{
  if($null -ne $job){
   $null=$job.StopAndWait(1800)
   QA-Write $events 'cleanup' ([ordered]@{label=$tag;remaining=[int](@($job.Pids()).Count)})
   $job.Dispose()
  }
 }
}
try {
 Run-Quiet 'A1' $true $false
 Run-Quiet 'D' $false $false
 Run-Quiet 'M' $true $true
 Run-Quiet 'A2' $true $false
} catch {
 QA-Write $events 'error' ([ordered]@{message=$_.Exception.Message;stack=$_.ScriptStackTrace})
 throw
} finally {$events.Dispose()}
