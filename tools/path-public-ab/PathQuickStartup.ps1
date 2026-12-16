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
$events=Open-QAWriter (Join-Path $Out 'quick-startup.tsv')
$os=Get-CimInstance Win32_OperatingSystem
QA-Write $events 'meta' ([ordered]@{os=$os.Caption; build=$os.BuildNumber; culture=[Globalization.CultureInfo]::CurrentUICulture.Name
  host=$env:ImageVersion; path=$expected.path; look=$expected.directlook; files=1
  file_cache='OS cache outside experimental control'; scenario='normal process, fresh isolated profile, only quick_search varies'; process='new per trial'; index='disabled both'; shell='no takeover, no install, no UIA/ETW/threads; DirectLook enabled in all arms'; source=$env:GITHUB_SHA})
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase,System.Windows.Forms,System.Drawing
$assembly=@([System.Windows.Automation.AutomationElement].Assembly.Location,
 [System.Windows.Automation.ControlType].Assembly.Location,[System.Windows.Rect].Assembly.Location,
 [System.Diagnostics.Process].Assembly.Location)|Select-Object -Unique
Add-Type -TypeDefinition (Get-Content -Raw -LiteralPath (Join-Path $Harness 'PathAB-pilot.cs')) -ReferencedAssemblies $assembly
[PathAB]::DpiAware()
$small=Join-Path $rootFull 'gate-source'
$null=New-Item -ItemType Directory $small
[IO.File]::WriteAllText((Join-Path $small 'source-ready.txt'),'synthetic')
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


function Wait-Until($clock,[int]$ms) {
 while($clock.ElapsedMilliseconds -lt $ms){
  $remaining=$ms-$clock.ElapsedMilliseconds
  if($remaining -le 0){break}
  Start-Sleep -Milliseconds ([Math]::Min(85,$remaining))
 }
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
directlook_enabled = true
'@
if($seed -match '(?m)^quick_search\s*='){throw 'Release seed duplicates quick_search key'}
$marknames=@{1500='1500';5000='5000';8000='8000';12000='12000';16000='16000'}
function Run-QuickAblation([string]$tag,[bool]$quick) {
 $cfg=Join-Path $rootFull ('quick-startup-'+$tag)
 if(Test-Path -LiteralPath $cfg){throw 'Fresh trial profile is dirty'}
 $null=New-Item -ItemType Directory $cfg
 $bit=$quick.ToString().ToLowerInvariant()
 $settings=Join-Path $cfg 'settings.toml'
 $s=$seed+[Environment]::NewLine+"quick_search = $bit"+[Environment]::NewLine
 [IO.File]::WriteAllText($settings,$s,[Text.UTF8Encoding]::new($false))
 $common=[Text.RegularExpressions.Regex]::Replace($s,'(?m)^quick_search = (true|false)$','quick_search = VARIANT')
 $sha=[Security.Cryptography.SHA256]::Create()
 try {$commonHash=[BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($common))).Replace('-','')}
 finally {$sha.Dispose()}
 QA-Write $events 'trial_start' ([ordered]@{label=$tag;quick_search=$quick;settings_hash=(Get-FileHash -LiteralPath $settings).Hash;
   common_settings_hash=$commonHash;profile_files_before=@(Get-ChildItem -LiteralPath $cfg -File).Count})
 $vars=@("PATH_CONFIG_DIR=$cfg","RUSTYFILES_CONFIG_DIR=$cfg",'RUSTYFILES_NO_INDEX=1')
 $job=$null
 try {
  Phase $tag "normal owned Path startup quick_search=$bit"
  $clock=[Diagnostics.Stopwatch]::StartNew()
  $job=[PathAB+PathJob]::Start($pathBin,$small,$vars,'')
  foreach($mark in 1500,5000,8000,12000,16000){
   Wait-Until $clock $mark
   if($job.Id -notin @($job.Pids())){throw 'Path exited before fixed sample'}
   $null=Footprint $job $tag $marknames[$mark] $clock
  }
  $main=[int]$job.Id
  $hw=[IntPtr]::Zero
  foreach($h in [PathAB]::Visible()){
   if([PathAB]::Owner($h) -eq $main -and [PathAB]::Caption($h).Contains('gate-source')){$hw=$h;break}
  }
  if($hw -eq [IntPtr]::Zero){throw 'Owned Path source fixture window absent.'}
  if(![PathAB]::Focus($hw)){throw 'Mouse/keyboard unused, owned screenshot needs foreground.'}
  $vp=[PathAB]::FitClient($hw,$main,952,650,4)
  if(!$vp.Matches(952,650,96,4)){throw 'Cannot corroborate source fixture at equal viewport.'}
  Snap $hw $main "$tag-source-fixture.png"
  $ids=@($job.Pids()); $look=@()
  foreach($x in @(Get-CimInstance Win32_Process -Filter "Name='Path.exe' OR Name='directlook.exe'"|
    Where-Object {$_.ExecutablePath -and $_.ExecutablePath -in @($pathBin,$lookBin)})){
   if([int]$x.ProcessId -notin $ids){throw 'Known test binary outside its job.'}
   if($x.Name -ieq 'directlook.exe'){$look+=@([int]$x.ProcessId)}
  }
  if($look.Count -ne 1){throw 'Need same official DirectLook active in all arms'}
  QA-Write $events 'trial' ([ordered]@{label=$tag;quick_search=$quick;main=$main;helper=[int]$look[0];same_settings=$commonHash
   width=$vp.Width;height=$vp.Height;dpi=[int]$vp.Dpi})
 } finally {
  if($null -ne $job){
   $null=$job.StopAndWait(1800)
   QA-Write $events 'cleanup' ([ordered]@{label=$tag;remaining=[int](@($job.Pids()).Count)})
   $job.Dispose()
  }
 }
}
try {
 Run-QuickAblation 'A1' $true
 Run-QuickAblation 'B1' $false
 Run-QuickAblation 'B2' $false
 Run-QuickAblation 'A2' $true
}catch{
 QA-Write $events 'error' ([ordered]@{message=$_.Exception.Message;stack=$_.ScriptStackTrace})
 throw
} finally {$events.Dispose()}
