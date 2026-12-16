param([string]$Root,[string]$Out,[string]$Harness)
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
$events=Open-QAWriter (Join-Path $Out 'settings-refresh.tsv')
$os=Get-CimInstance Win32_OperatingSystem
QA-Write $events 'meta' ([ordered]@{
  host=$os.Caption; windows_build=$os.BuildNumber; fixture='one static text file; no index; owned popup; dry-run action'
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

function Rows([string]$cfg){
 $f=Join-Path $cfg "Path.log"
 if(!(Test-Path -LiteralPath $f)){return}
 foreach($line in Get-Content -LiteralPath $f -Tail 260){
  if($line -notmatch 'settings-refresh-qa:'){continue}
  $m=[regex]::Match($line,'settings-refresh-qa: phase=(partial|initial|published|parked|blur|action|ignored) popup=(\d+) gen=(\d+) query=(mouse|notepad|other) settings=(\d+) target=(web|apps_notepad|settings_mouse|other_setting|other|none)$')
  if(!$m.Success){throw 'Unexpected shape in allowlisted dry-run trace.'}
  [pscustomobject]@{phase=$m.Groups[1].Value;popup=[long]$m.Groups[2].Value;gen=[long]$m.Groups[3].Value;query=$m.Groups[4].Value;settings=[int]$m.Groups[5].Value;target=$m.Groups[6].Value}
 }
}
function Wait-QAEvent([string]$cfg,[string]$phase,[string]$query,[int]$limit,[int]$min=1){
 $t=[Diagnostics.Stopwatch]::StartNew()
 while($t.ElapsedMilliseconds -lt $limit){
  $matching=@(Rows $cfg | Where-Object {($_.phase -eq $phase -or ($phase -eq 'initial_or_partial' -and $_.phase -in 'initial','partial')) -and $_.query -eq $query})
  if($matching.Count -ge $min){return $matching[-1]}
  Start-Sleep -Milliseconds 42
 }
 return $null
}
function Require($cond,[string]$why){if(!$cond){throw $why}}
function Take([IntPtr]$h,[int]$proc,[string]$file){
 Require (Picture $h $proc "$file.png") 'Owned screenshots required, no data from other windows.'
}
function Show-Search($j,[IntPtr]$main){
 Require ([PathAB]::IsWindow($main) -and [PathAB]::Owner($main) -eq $j.Id -and [PathAB]::Focus($main)) 'Owned fixture main window was not foreground.'
 [PathAB]::QuickHotkey($main,$j.Id)
 $p=Popup $j $main
 Require ($p -ne [IntPtr]::Zero) 'No real owned Alt+Space popup.'
 return $p
}
function Press([IntPtr]$p,[int]$proc,[int]$key){[PathAB]::PopupKey($p,$proc,$key)}
function Run-Case([string]$label,[string]$mode,[int]$offset,[string]$case){
 $cfg=New-Profile $label
 $vars=@("PATH_CONFIG_DIR=$cfg","RUSTYFILES_CONFIG_DIR=$cfg",'RUSTYFILES_NO_INDEX=1','RUST_LOG=info',"PATH_SETTINGS_REFRESH_QA_MODE=$mode","PATH_SETTINGS_REFRESH_QA_CASE=$case")
 $job=$null
 try {
  $l=[Diagnostics.Stopwatch]::StartNew()
  $job=[PathAB+PathJob]::Start($instrumented,$small,$vars,'')
  $main=MainWindow $job
  Require ($main -ne [IntPtr]::Zero) 'Owned fixture main window was missing.'
  $sinceMain=[Diagnostics.Stopwatch]::StartNew()
  Wait-Until $sinceMain $offset
  $age=$l.ElapsedMilliseconds
  $p=Show-Search $job $main
  $clock=[Diagnostics.Stopwatch]::StartNew()
  [PathAB]::ResultQuery($p,$job.Id,'mouse')
  if($case -eq 'ordinary'){
   foreach($ms in 900,4000){
    Wait-Until $clock $ms
    Take $p $job.Id "$label-$ms"
   }
   $rows=@(Rows $cfg)
   $partial=@($rows | Where-Object {$_.phase -eq 'partial' -and $_.query -eq 'mouse'})
   $late=@($rows | Where-Object {$_.phase -eq 'published' -and $_.query -eq 'mouse'})
   $initial=@($rows | Where-Object {$_.phase -eq 'initial' -and $_.query -eq 'mouse'})
   Require ($partial.Count+$initial.Count -eq 1) 'Exactly one initial Mouse search frame expected.'
   if($offset -lt 12000){
    Require ($partial.Count -eq 1 -and $partial[0].settings -eq 0 -and $partial[0].target -eq 'web') 'Cold A/B not discriminating: expected ordinary Mouse to start with Web.'
    if($mode -eq 'refresh'){
     Require ($late.Count -eq 1 -and $late[0].settings -gt 0 -and $late[0].gen -eq $partial[0].gen -and $late[0].target -eq 'web') 'Late Settings never visibly resolved without changing the query/selection.'
    }else{
     Require ($late.Count -eq 0) 'Baseline wrongly performed an automatic refresh.'
    }
   }else{
    Require ($initial.Count -eq 1 -and $initial[0].settings -gt 0 -and $late.Count -eq 0) 'Already-warm Mouse must not need a rerank.'
   }
  }else{
   $partial=Wait-QAEvent $cfg 'partial' 'mouse' 2500
   Require ($null -ne $partial -and $partial.target -eq 'web' -and $partial.settings -eq 0) 'Race setup requires a real partial Mouse result.'
   if($case -eq 'focus'){
    Press $p $job.Id 119 # F8 uses the opted-in real GPUI blur path.
    Require ($null -ne (Wait-QAEvent $cfg 'blur' 'mouse' 1500)) 'Focus race did not really blur input.'
    $parked=Wait-QAEvent $cfg 'parked' 'mouse' 8000
    Require ($null -ne $parked -and $parked.gen -eq $partial.gen -and $parked.popup -eq $partial.popup) 'Result was not retained during real focus loss.'
    Require ($null -eq (Wait-QAEvent $cfg 'published' 'mouse' 170)) 'Unfocused roster applied instead of deferring.'
    Take $p $job.Id "$label-parked"
    [PathAB]::PopupFocusInput($p,$job.Id)
    $late=Wait-QAEvent $cfg 'published' 'mouse' 3000
    Require ($null -ne $late -and $late.gen -eq $partial.gen -and $late.popup -eq $partial.popup -and $late.settings -gt 0 -and $late.target -eq 'web') 'Focus return did not recover matching result and selection.'
    Start-Sleep -Milliseconds 180
    Take $p $job.Id "$label-recovered"
    Press $p $job.Id 13
    $act=Wait-QAEvent $cfg 'action' 'mouse' 1800
    Require ($null -ne $act -and $act.target -eq 'web') 'First explicit Enter redirected from the highlighted Web row.'
    Press $p $job.Id 40
    Start-Sleep -Milliseconds 190
    Take $p $job.Id "$label-explicit"
    Press $p $job.Id 13
    $chosen=Wait-QAEvent $cfg 'action' 'mouse' 1600 2
    Require ($null -ne $chosen -and $chosen.target -eq 'settings_mouse' -and $chosen.gen -eq $partial.gen) 'Explicitly selected Mouse Settings had wrong dry-run identity.'
    Require (@(Rows $cfg | Where-Object {$_.phase -eq 'published' -and $_.query -eq 'mouse'}).Count -eq 1) 'Alternate focus restore must publish once.'
   }elseif($case -eq 'edit'){
    [PathAB]::PopupSelectText($p,$job.Id)
    [PathAB]::ResultQuery($p,$job.Id,'notepad')
    Press $p $job.Id 13
    Require ($null -ne (Wait-QAEvent $cfg 'ignored' 'notepad' 1400)) 'Enter in the old frame was not rejected.'
    Require ($null -ne (Wait-QAEvent $cfg 'initial_or_partial' 'notepad' 3500)) 'New query did not settle.'
    Start-Sleep -Milliseconds 2000
    Require (@(Rows $cfg | Where-Object {$_.phase -eq 'published' -and $_.query -eq 'mouse'}).Count -eq 0) 'Old query updated a different current query.'
    Require (@(Rows $cfg | Where-Object {$_.phase -eq 'action'}).Count -eq 0) 'Old Enter fired without a newly selected result.'
    Take $p $job.Id "$label-recovered"
    Press $p $job.Id 13
    $new=Wait-QAEvent $cfg 'action' 'notepad' 1700
    Require ($null -ne $new -and $new.target -eq 'apps_notepad' -and $new.gen -gt $partial.gen) 'Current new App result was not actionable in dry-run.'
   }elseif($case -eq 'close'){
    Press $p $job.Id 27
    $closing=[Diagnostics.Stopwatch]::StartNew()
    while([PathAB]::IsWindow($p) -and $closing.ElapsedMilliseconds -lt 1800){Start-Sleep -Milliseconds 37}
    Require (![PathAB]::IsWindow($p)) 'Old popup did not close.'
    $next=Show-Search $job $main
    [PathAB]::ResultQuery($next,$job.Id,'notepad')
    Start-Sleep -Milliseconds 2400
    Take $next $job.Id "$label-reopened"
    Require (@(Rows $cfg | Where-Object {$_.phase -eq 'published' -and $_.query -eq 'mouse'}).Count -eq 0) 'Closed popup or stale query sent a result to the reopened window.'
    Press $next $job.Id 13
    $new=Wait-QAEvent $cfg 'action' 'notepad' 1700
    Require ($null -ne $new -and $new.target -eq 'apps_notepad' -and $new.popup -ne $partial.popup) 'Reopened popup action target or ownership was wrong.'
   }
  }
  QA-Write $events 'pass' ([ordered]@{arm=$label;mode=$mode;scenario=$case;offset_after_main_ms=$offset;observed_from_creation_ms=$age})
 }finally{
  if($null -ne $job){
   $null=$job.StopAndWait(1800)
   QA-Write $events 'cleanup' ([ordered]@{arm=$label;remaining=[int](@($job.Pids()).Count)})
   $job.Dispose()
  }
  foreach($row in @(Rows $cfg)){
   QA-Write $events 'trace' ([ordered]@{arm=$label;phase=$row.phase;popup=$row.popup;generation=$row.gen;query=$row.query;
     settings=$row.settings;target=$row.target})
  }
 }
}

$bad=@()
try{
 foreach($offset in 0,7000,12000){
  $modes=if($offset -eq 7000){@('refresh','baseline')}else{@('baseline','refresh')}
  foreach($mode in $modes){
   $label="Mouse-$offset-$mode"
   try{Run-Case $label $mode $offset 'ordinary'}catch{
    $bad+=@($label);QA-Write $events 'fail' ([ordered]@{arm=$label;kind=$_.Exception.GetType().Name;line=$_.InvocationInfo.ScriptLineNumber;message=$_.Exception.Message})
   }
  }
 }
 foreach($case in 'focus','edit','close'){
  try{Run-Case "Race-$case" 'refresh' 0 $case}catch{
   $bad+=@("Race-$case");QA-Write $events 'fail' ([ordered]@{arm="Race-$case";kind=$_.Exception.GetType().Name;line=$_.InvocationInfo.ScriptLineNumber;message=$_.Exception.Message})
  }
 }
 if($bad.Count){throw ('Unmet gates: '+($bad -join ','))}
}finally{$events.Dispose()}
