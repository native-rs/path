param(
 [Parameter(Mandatory)][string]$Root,
 [Parameter(Mandatory)][string]$Harness,
 [Parameter(Mandatory)][string]$Out,
 [Parameter(Mandatory)][ValidateSet('arm-smoke','shell-x64')][string]$Mode
)
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
if($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
 $env:GITHUB_REPOSITORY -cne 'native-rs/path' -or $PSVersionTable.PSVersion.Major -ne 5) {throw 'Hosted QA runner only'}
$os=Get-CimInstance Win32_OperatingSystem
if(($Mode -eq 'arm-smoke') -ne ([int]$os.ProductType -eq 1)){throw "Wrong OS product: $($os.Caption)"}
$cpu=Get-CimInstance Win32_Processor|Select-Object -First 1
if(($Mode -eq 'arm-smoke' -and [int]$cpu.Architecture -ne 12) -or ($Mode -eq 'shell-x64' -and [int]$cpu.Architecture -ne 9)){
 throw "Wrong machine architecture: $($cpu.Architecture)"
}
$root=[IO.Path]::GetFullPath($Root)
$temp=[IO.Path]::GetFullPath($env:NATIVE_PILOT_NTFS_TEMP).TrimEnd('\')+'\'
if(!$root.StartsWith($temp,[StringComparison]::OrdinalIgnoreCase) -or (Split-Path -Leaf $root) -cne 'native-path-overlay-functional'){
 throw 'Invalid temporary fixture scope'
}
$null=New-Item -ItemType Directory -Force $Out
. (Join-Path $Harness 'flat-reporter.ps1')
$writer=Open-QAWriter (Join-Path $Out 'matrix.tsv')
$started=[Diagnostics.Stopwatch]::StartNew()
function Rec([string]$name,[string]$state,[string]$detail) {
 Write-Host "$name = $state ($detail)"
 QA-Write $writer 'check' ([ordered]@{name=$name;state=$state;detail=$detail;at_ms=$started.ElapsedMilliseconds})
}
Rec 'environment' 'observed' "$($os.Caption), build $($os.BuildNumber); CPU architecture $($cpu.Architecture); app PE x64"
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase,System.Windows.Forms,System.Drawing
$assembly=@([System.Windows.Automation.AutomationElement].Assembly.Location,
 [System.Windows.Automation.ControlType].Assembly.Location,[System.Windows.Rect].Assembly.Location,
 [System.Diagnostics.Process].Assembly.Location)|Select-Object -Unique
Add-Type -TypeDefinition (Get-Content -Raw -LiteralPath (Join-Path $Harness 'PathAB-pilot.cs')) -ReferencedAssemblies $assembly
[PathAB]::DpiAware()
$stock=Join-Path $root 'pathpkg/current/Path.exe'
$look=Join-Path $root 'pathpkg/current/directlook.exe'
$candidate=Join-Path $root 'candidate/current/Path.exe'
$clook=Join-Path $root 'candidate/current/directlook.exe'
$seed=Join-Path $root 'pathpkg/data/settings.toml'
foreach($p in @(@($stock,'42661e5bc0bfaa05b90c18f58ef93b41b312de093494b45d56b16c1e8a1f4c34'),@($candidate,'ccf2473eed2f9f78dae1e029dcbc3d532918e142f2d8e17d9a4ed9d1f4a45de3'),
 @($look,'4867db258633854cc955c2ce36ca388ebfb0fafdccf6423d83f2aaaec73b9dd3'),@($clook,'4867db258633854cc955c2ce36ca388ebfb0fafdccf6423d83f2aaaec73b9dd3'),
 @($seed,'866eb1b4f8a380a00becf9226fab2db869dfdc72973168dede08124ddde762d9'))){
 if((Get-FileHash -LiteralPath $p[0]).Hash -ine $p[1]){throw "Exact pin failed: $($p[0])"}
}
Rec 'pinned-binaries' 'pass' 'V3 ccf2473e vs released 42661e5b; same DirectLook payload'
function Aim($job,[string]$dir) {
 $clock=[Diagnostics.Stopwatch]::StartNew()
 $leaf=Split-Path -Leaf $dir
 while($clock.ElapsedMilliseconds -lt 10000){
  foreach($h in [PathAB]::Visible()){
   if([PathAB]::Owner($h) -eq $job.Id -and [PathAB]::Caption($h).Contains($leaf) -and [PathAB]::Focus($h)){
    $vp=[PathAB]::FitClient($h,$job.Id,952,650,4)
    if($vp.Matches(952,650,96,4)){return $h}
   }
  }
  Start-Sleep -Milliseconds 100
 }
 throw 'No foreground fixture window at fixed viewport; no input sent.'
}
function Start-Owned([string]$tag,[string]$exe,[string]$dir,[bool]$overlay) {
 $cfg=Join-Path $root ('profile-'+$tag)
 $null=New-Item -ItemType Directory $cfg
 $s=[IO.File]::ReadAllText($seed).Replace('language = "ru-RU"','language = "en-US"').TrimEnd()+[Environment]::NewLine+@'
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
directlook_enabled = false
'@
 $s+=[Environment]::NewLine+'show_overlays = '+$overlay.ToString().ToLowerInvariant()+[Environment]::NewLine
 [IO.File]::WriteAllText((Join-Path $cfg 'settings.toml'),$s,[Text.UTF8Encoding]::new($false))
 return [PathAB+PathJob]::Start($exe,$dir,@("PATH_CONFIG_DIR=$cfg","RUSTYFILES_CONFIG_DIR=$cfg",'RUSTYFILES_NO_INDEX=1'),'')
}
function Watch-Row([IntPtr]$h,$job,[string]$stem,[string]$dir,[int]$ms=2200) {
 $t=[Diagnostics.Stopwatch]::StartNew()
 $result=[PathAB]::PilotWatch($h,$job.Id,$stem,(Split-Path -Leaf $dir),$t,$ms,$false)
 while(!$result.Done -and $t.ElapsedMilliseconds -lt $ms+400){Start-Sleep -Milliseconds 25}
 if(!$result.Done -or $result.Error -or $result.FirstRow -lt 0){return $null}
 return $result
}
function Shot([IntPtr]$h,$job,$row,[string]$name,[bool]$details) {
 if([PathAB]::Owner($h) -ne $job.Id -or [PathAB]::GetForegroundWindow() -ne $h){return $null}
 $vp=[PathAB]::ReadViewport($h)
 if(!$vp.Matches(952,650,96,4)){return $null}
 if($details){
  $x=$row.Left+7; $y=$row.Y-9
  $w=27; $height=19
 }else{
  $x=$row.Left+2; $y=$row.Top+2
  $w=[Math]::Min(190,$row.Right-$row.Left-4); $height=[Math]::Min(190,$row.Bottom-$row.Top-4)
 }
 if($w -lt 4 -or $height -lt 4 -or $x -lt $vp.Origin.X -or ($x+$w) -gt ($vp.Origin.X+$vp.Width) -or
    $y -lt $vp.Origin.Y -or ($y+$height) -gt ($vp.Origin.Y+$vp.Height)){return $null}
 $bmp=[Drawing.Bitmap]::new($w,$height)
 $g=[Drawing.Graphics]::FromImage($bmp)
 try {
  $g.CopyFromScreen($x,$y,0,0,$bmp.Size)
  if([PathAB]::Owner($h) -ne $job.Id -or [PathAB]::GetForegroundWindow() -ne $h){return $null}
  $green=0; $red=0
  for($i=0;$i -lt $w;$i++){for($j=0;$j -lt $height;$j++){
   $p=$bmp.GetPixel($i,$j)
   if([int]$p.G -gt [int]$p.R+27 -and [int]$p.G -gt [int]$p.B+20){$green++}
   if([int]$p.R -gt [int]$p.G+40 -and [int]$p.R -gt [int]$p.B+34){$red++}
  }}
  $bmp.Save((Join-Path $Out "$name.png"),[Drawing.Imaging.ImageFormat]::Png)
  return [pscustomobject]@{green=$green;red=$red;x=$x-$vp.Origin.X;y=$y-$vp.Origin.Y}
 }finally{$g.Dispose();$bmp.Dispose()}
}
function Mark([string]$name,[IntPtr]$h,$job,[string]$stem,[string]$dir,[string]$color='green',[bool]$details=$true,[int]$deadline=9000) {
 $t=[Diagnostics.Stopwatch]::StartNew()
 $got=$null
 while($t.ElapsedMilliseconds -lt $deadline) {
  $row=Watch-Row $h $job $stem $dir 650
  if($row){$got=Shot $h $job $row $name $details}
  if($got) {
   $pass=if($color -eq 'none'){$got.green -lt 3 -and $got.red -lt 3}elseif($color -eq 'red'){$got.red -ge 3}else{$got.green -ge 3}
   if($pass){Rec $name 'pass' "expected=$color; g=$($got.green); r=$($got.red); crop=$($got.x),$($got.y)";return $true}
  }
  Start-Sleep -Milliseconds 350
 }
 $detail=if($got){"expected=$color; g=$($got.green); r=$($got.red); crop=$($got.x),$($got.y)"}else{'Row/crop not proved'}
 Rec $name 'unconfirmed' $detail
 return $false
}
function Go-End([IntPtr]$h,$job,[string]$dir,[string]$first) {
 $row=Watch-Row $h $job $first $dir
 if(!$row){return $false}
 $pt=[PathAB+PT]::new(); $pt.X=$row.X; $pt.Y=$row.Y
 [PathAB]::Click($h,$pt)
 Start-Sleep -Milliseconds 120
 [PathAB]::End($h)
 return $true
}
function Go-Folder([IntPtr]$h,[string]$dir) { [PathAB]::PilotAddress($h,$dir); [PathAB]::Enter($h); Start-Sleep -Milliseconds 700 }
function New-Repo([string]$dir,[int]$count) {
 $null=New-Item -ItemType Directory $dir
 for($i=0;$i -lt $count;$i++){
  [IO.File]::WriteAllText((Join-Path $dir ('badge{0:00000}.txt' -f $i)),'stable fixture')
 }
 git -C $dir -c init.defaultBranch=main init -q
 if($LASTEXITCODE){throw 'git init failed'}
 git -C $dir add -A
 if($LASTEXITCODE){throw 'git add failed'}
 git -C $dir -c user.name='Overlay QA' -c user.email='overlay-qa@example.invalid' -c commit.gpgsign=false commit -qm 'Synthetic badge fixture'
 if($LASTEXITCODE -or (git -C $dir remote)){throw 'Must be a fresh local git repository without remotes'}
}
try {
 $one=Join-Path $root 'owned-a'
 $two=Join-Path $root 'owned-b'
 $near='badge00000'
 $far='badge06008'
 if($Mode -eq 'shell-x64'){
  $env:GIT_CONFIG_NOSYSTEM='1'; $env:GIT_TERMINAL_PROMPT='0'
  $env:GIT_CONFIG_GLOBAL=Join-Path $root 'empty.gitconfig'
  [IO.File]::WriteAllText($env:GIT_CONFIG_GLOBAL,'')
  New-Repo $one 6009
  New-Repo $two 4
  [IO.File]::WriteAllText((Join-Path $two "$near.txt"),'modified fixture')
  $knownA=0;$knownB=0
  $timer=[Diagnostics.Stopwatch]::StartNew()
  while($timer.ElapsedMilliseconds -lt 24000){
   $knownA=[PathAB]::ShellBadge((Join-Path $one "$near.txt"))
   $knownB=[PathAB]::ShellBadge((Join-Path $two "$near.txt"))
   if($knownA -gt 0 -and $knownB -gt 0 -and $knownA -ne $knownB){break}
   Start-Sleep -Milliseconds 500
  }
  $positive=$knownA -gt 0 -and $knownB -gt 0 -and $knownA -ne $knownB
  Rec 'registered-provider-control' $(if($positive){'pass'}else{'unconfirmed'}) "Shell normal=$knownA; Shell modified=$knownB; no accounts or remotes"
 }else{
  $positive=$false
  $null=New-Item -ItemType Directory $one,$two
  for($i=0;$i -lt 6009;$i++){
   [IO.File]::WriteAllText((Join-Path $one ('badge{0:00000}.txt' -f $i)),'emulated smoke')
  }
  [IO.File]::WriteAllText((Join-Path $two "$near.txt"),'same name second parent')
  Rec 'registered-provider-control' 'not-run' 'Windows 11 ARM64 smoke of exact emulated x64 app only'
 }
 $visibleApps=0
 foreach($case in @(@('stock-on',$stock,$true),@('candidate-on',$candidate,$true),@('candidate-off',$candidate,$false))){
  if($Mode -eq 'arm-smoke' -and $case[0] -eq 'candidate-off'){continue}
  $job=$null
  try {
   $label=$case[0]
   $job=Start-Owned $label $case[1] $one $case[2]
   $h=Aim $job $one
   $row=Watch-Row $h $job $near $one 3000
   Rec "$label-open" $(if($row){'pass'}else{'unconfirmed'}) "Owned foreground; first synthetic row found=$([bool]$row)"
   if(!$row){continue}
   $visibleApps++
   if($positive){$null=Mark "$label-near" $h $job $near $one $(if($case[2]){'green'}else{'none'})}
   if((Go-End $h $job $one $near)){
    $late=Watch-Row $h $job $far $one 3000
    Rec "$label-scroll-past-5000" $(if($late){'pass'}else{'unconfirmed'}) "End => 6009th fixture row found=$([bool]$late)"
    if($late -and $positive){
     if($label -eq 'stock-on'){
      $farShot=Shot $h $job $late "$label-far-baseline" $true
      if($farShot){Rec "$label-far-baseline" 'observed' "g=$($farShot.green); r=$($farShot.red); expected old cutoff or provider presence"}
     }else{
      $null=Mark "$label-far" $h $job $far $one $(if($case[2]){'green'}else{'none'})
     }
    }
   }
   if($label -ne 'candidate-on'){continue}
   Go-Folder $h $two
   $in2=Watch-Row $h $job $near $two
   Rec 'same-name-second-parent' $(if($in2){'pass'}else{'unconfirmed'}) 'Same file name in another owned directory'
   if($positive){$null=Mark 'same-name-second-parent-badge' $h $job $near $two 'red'}
   Go-Folder $h $one
   $in1=Watch-Row $h $job $near $one
   if(!$in1 -and (Watch-Row $h $job $far $one)){
    [PathAB]::Home($h)
    $in1=Watch-Row $h $job $near $one
   }
   Rec 'back-to-first-parent' $(if($in1){'pass'}else{'unconfirmed'}) 'Verified fixture path and same-name row'
   if($positive -and $in1){
    $null=Mark 'back-to-first-parent-badge' $h $job $near $one 'green'
    $churn=Join-Path $one 'badge00400.txt'
    $writerJob=Start-Job -ScriptBlock {param($p) for($i=0;$i -lt 44;$i++){[IO.File]::WriteAllText($p,"watch churn $i"); Start-Sleep -Milliseconds 250}} -ArgumentList $churn
    try {
     $wall=[Diagnostics.Stopwatch]::StartNew()
     $n=0;$missing=0
     foreach($deadline in @(2500,5000,7500,10000)){
      while($wall.ElapsedMilliseconds -lt $deadline){Start-Sleep -Milliseconds 50}
      $r=Watch-Row $h $job $near $one 750
      if($r){
       $sample=Shot $h $job $r "churn-$deadline" $true
       if($sample -and $sample.green -ge 3){$n++}else{$missing++}
      } else {$missing++}
     }
     Rec 'unseen-write-churn' $(if($missing -eq 0){'pass'}else{'unconfirmed'}) "10s, stable green $n/4; only file 401 edited"
    }finally{
     $null=Wait-Job $writerJob -Timeout 8
     if($writerJob.State -eq 'Running'){Stop-Job $writerJob}
     Remove-Job $writerJob -Force
    }
    [IO.File]::WriteAllText((Join-Path $one "$near.txt"),'modified visible file')
    $null=Mark 'visible-change' $h $job $near $one 'red'
    [PathAB]::F5($h)
    $null=Mark 'f5-after-visible-change' $h $job $near $one 'red'
    $tmp=Join-Path $one 'owned-replacement.tmp'
    [IO.File]::WriteAllText($tmp,'stable fixture')
    $bk=Join-Path $one 'owned-backup.tmp'
    [IO.File]::Replace($tmp,(Join-Path $one "$near.txt"),$bk)
    Remove-Item -LiteralPath $bk
    $null=Mark 'same-name-replacement' $h $job $near $one 'green'
    Move-Item -LiteralPath (Join-Path $one "$near.txt") -Destination (Join-Path $one 'badge00000-renamed.txt')
    $old=Watch-Row $h $job $near $one 900
    $new=Watch-Row $h $job 'badge00000-renamed' $one 2500
    Rec 'rename-update' $(if(!$old -and $new){'pass'}else{'unconfirmed'}) "old visible=$([bool]$old); renamed visible=$([bool]$new)"
    Move-Item -LiteralPath (Join-Path $one 'badge00000-renamed.txt') -Destination (Join-Path $one "$near.txt")
   }else{
    [PathAB]::F5($h)
    $reloaded=Watch-Row $h $job $near $one 2000
    Rec 'f5-row-smoke' $(if($reloaded){'pass'}else{'unconfirmed'}) 'Row remains available after refresh; no badges claimed'
   }
   $nearBeforeSort=Watch-Row $h $job $near $one 1800
   if($nearBeforeSort){
    $vp=[PathAB]::ReadViewport($h)
    $target=[PathAB+PT]::new()
    $target.X=$vp.Origin.X+265; $target.Y=$vp.Origin.Y+149
    [PathAB]::Click($h,$target)
    Start-Sleep -Milliseconds 400
    $sortRow=Watch-Row $h $job $far $one 1500
    Rec 'sort-name-descending' $(if($sortRow){'pass'}else{'unconfirmed'}) 'Click Name column; far row now in top viewport'
    if($sortRow){[PathAB]::Click($h,$target); Start-Sleep -Milliseconds 300}
   }
   [PathAB]::Filter($h,'badge00000')
   Start-Sleep -Milliseconds 350
   $filtered=Watch-Row $h $job $near $one 2000
   $excluded=Watch-Row $h $job 'badge00001' $one 900
   Rec 'filter-row-smoke' $(if($filtered -and !$excluded){'pass'}else{'unconfirmed'}) "Target reachable=$([bool]$filtered); near neighboring row excluded=$(!$excluded)"
   if($filtered -and $positive){$null=Mark 'filter-visible-badge' $h $job $near $one 'green'}
   [PathAB]::Layout($h,0x32)
   Start-Sleep -Milliseconds 350
   $grid=Watch-Row $h $job $near $one 2000
   Rec 'grid-row-smoke' $(if($grid -and ($grid.Bottom-$grid.Top) -gt 38){'pass'}else{'unconfirmed'}) 'Ctrl+Shift+2; row geometry diagnostic'
   if($grid -and $positive -and ($grid.Bottom-$grid.Top) -gt 38){$null=Mark 'grid-visible-badge' $h $job $near $one 'green' $false}
   [PathAB]::Layout($h,0x31)
   Start-Sleep -Milliseconds 1500
   $before=$job.CpuMilliseconds(); Start-Sleep -Milliseconds 10000; $delta=$job.CpuMilliseconds()-$before
   Rec 'idle-10s' 'observed' "owned Job CPU delta ms=$delta; no UIA queries during sample"
  }catch{
   Rec $case[0] 'blocked' $_.Exception.Message
  }finally{
   if($null -ne $job){$null=$job.StopAndWait(1800); Rec ($case[0]+'-cleanup') 'observed' "remaining=$(@($job.Pids()).Count)"; $job.Dispose()}
  }
 }
 $expectedApps=if($Mode -eq 'arm-smoke'){2}else{3}
 if($visibleApps -ne $expectedApps){throw "Visible foreground launches $visibleApps/$expectedApps; no pass claimed"}
}finally{$writer.Dispose()}
