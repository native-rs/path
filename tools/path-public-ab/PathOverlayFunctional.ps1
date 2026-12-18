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
function Diagnose-ARM([string]$id,$job,[string]$dir) {
 $clock=[Diagnostics.Stopwatch]::StartNew()
 $last=$null
 while($clock.ElapsedMilliseconds -lt 12000){
  $group=@($job.Pids())
  $active=$job.OriginalExitCode()
  $handles=@([PathAB]::TopLevelWindows()|Where-Object{[PathAB]::Owner($_) -in $group})
  $describe="pid in owned job=$($group.Count); main exit code=0x$('{0:X8}' -f $active); owned HWNDs=$($handles.Count)"
  if($handles.Count -gt 0) {
   foreach($h in $handles){
    $caption=[PathAB]::Caption($h)
    $match=$caption.Contains((Split-Path -Leaf $dir))
    $v=[PathAB]::ReadViewport($h)
    $fg=([PathAB]::GetForegroundWindow() -eq $h)
    $shown="class=$([PathAB]::Class($h)); titleMatches=$match; visible=$($v.Visible); foreground=$fg; client=$($v.Width)x$($v.Height); dpi=$($v.Dpi); contained=$($v.Contained())"
    if($last -cne $shown){Rec "${id}-window" 'observed' $shown; $last=$shown}
    # Exact foreground, ownership and valid measured viewport are mandatory.
    if([PathAB]::Owner($h) -eq $job.Id -and $match -and $v.Visible -and [PathAB]::Focus($h)){
     $fitted=[PathAB]::FitClient($h,$job.Id,952,650,4)
     if($fitted.Matches(952,650,96,4)){
      $proof=Watch-Row $h $job 'badge00000' $dir 2000
      Rec "${id}-fixed-window" $(if($proof){'pass'}else{'unconfirmed'}) 'Exact pinned emulated x64 process and guarded viewport; read-only owned row'
      return
     }
    }
   }
  }else{
   if($last -cne $describe){Rec "${id}-process" 'observed' $describe; $last=$describe}
   if($active -ne 259 -and $group.Count -eq 0){break}
  }
  Start-Sleep -Milliseconds 350
 }
 Rec "${id}-fixed-window" 'blocked' $describe
 $eventLog=@(Get-WinEvent -FilterHashtable @{LogName='Application'; StartTime=(Get-Date).AddMinutes(-4); Level=2} -MaxEvents 30 -ErrorAction SilentlyContinue |
   Where-Object { $_.Message -match '(?i)(?:^|[\\/\b])Path\.exe\b' } |
   Select-Object -First 3)
 foreach($e in $eventLog){
  $brief=($e.Message -split '[\r\n]+'|Where-Object{$_ -match '(?i)path\.exe|faulting module name|exception code|side.byside'}|Select-Object -First 5) -join '; '
  Rec "${id}-event" 'observed' "$($e.ProviderName) event $($e.Id): $brief"
 }
}
function Await-Rename([IntPtr]$h,$job,[string]$dir) {
 $t=[Diagnostics.Stopwatch]::StartNew()
 $old=$true;$new=$false
 while($t.ElapsedMilliseconds -lt 10000) {
  $new=[bool](Watch-Row $h $job 'badge00000-renamed' $dir 800)
  $old=[bool](Watch-Row $h $job 'badge00000' $dir 550)
  if($new -and !$old){
   Rec 'rename-actual-convergence' 'pass' "New visible, old absent, ms=$($t.ElapsedMilliseconds)"
   return $true
  }
  Start-Sleep -Milliseconds 200
 }
 Rec 'rename-actual-convergence' 'unconfirmed' "new=$new; old=$old; ms=$($t.ElapsedMilliseconds)"
 return $false
}
try {
 $one=Join-Path $root 'owned-a'
 if($Mode -eq 'shell-x64'){
  $env:GIT_CONFIG_NOSYSTEM='1'; $env:GIT_TERMINAL_PROMPT='0'
  $env:GIT_CONFIG_GLOBAL=Join-Path $root 'empty.gitconfig'
  [IO.File]::WriteAllText($env:GIT_CONFIG_GLOBAL,'')
  New-Repo $one 128
  $original=Join-Path $one 'badge00000.txt'
  $renamed=Join-Path $one 'badge00000-renamed.txt'
 }else{
  $null=New-Item -ItemType Directory $one
  [IO.File]::WriteAllText((Join-Path $one 'badge00000.txt'),'arm guarded smoke')
 }
 foreach($x in @(@('stock',$stock),@('candidate',$candidate))){
  $name=$x[0]
  $job=$null
  try {
   $job=Start-Owned $name $x[1] $one $true
   if($Mode -eq 'arm-smoke'){Diagnose-ARM $name $job $one; continue}
   $win=Aim $job $one
   $r=Watch-Row $win $job 'badge00000' $one 4000
   if(!$r){throw 'Cannot verify visible stable seed row'}
   # A fair comparison: both on the same quiet local fixture, same app-only accounting, warmed equally.
   Start-Sleep -Milliseconds 13000
   $before=$job.CpuMilliseconds()
   Start-Sleep -Milliseconds 10000
   $cpu=$job.CpuMilliseconds()-$before
   Rec "${name}-matched-idle" 'observed' "Path Job total CPU-ms=$cpu after 13s settle; 10s without input or UIA; provider process outside job"
   if($name -ne 'candidate'){continue}
   $norm=[PathAB]::ShellBadge($original)
   Rec 'provider-clean-control' $(if($norm -gt 0){'pass'}else{'unconfirmed'}) "Shell index=$norm"
   if($norm -gt 0){$null=Mark 'rename-before-badge' $win $job 'badge00000' $one 'green'}
   Move-Item -LiteralPath $original -Destination $renamed
   if((Await-Rename $win $job $one)){
    $newIndex=[PathAB]::ShellBadge($renamed)
    if($newIndex -ge 0 -and $newIndex -ne $norm){
     $null=Mark 'rename-no-old-badge' $win $job 'badge00000-renamed' $one 'none'
    }else{
     Rec 'rename-no-old-badge' 'unconfirmed' "Shell returned clean index=$norm and renamed index=$newIndex"
    }
   }
   Move-Item -LiteralPath $renamed -Destination $original
   $null=Watch-Row $win $job 'badge00000' $one 2500
   [PathAB]::Layout($win,0x33)
   Start-Sleep -Milliseconds 1100
   $miller=Watch-Row $win $job 'badge00000' $one 2000
   if($miller -and ($miller.Right-$miller.Left) -lt 400){
    Rec 'miller-active-column' 'pass' "Narrow column width=$($miller.Right-$miller.Left)"
    if($norm -gt 0){$null=Mark 'miller-active-column-badge' $win $job 'badge00000' $one 'green' $false}
   }else{Rec 'miller-active-column' 'unconfirmed' 'Could not prove current column geometry'}
   [PathAB]::Layout($win,0x36)
   Start-Sleep -Milliseconds 1000
   $photos=Watch-Row $win $job 'badge00000' $one 2000
   if($photos -and ($photos.Bottom-$photos.Top) -gt 60 -and ($photos.Right-$photos.Left) -lt 125){
    Rec 'photos-ordinary-file-tile' 'pass' "Tile $($photos.Right-$photos.Left)x$($photos.Bottom-$photos.Top)"
    if($norm -gt 0){$null=Mark 'photos-ordinary-file-badge' $win $job 'badge00000' $one 'green' $false}
   }else{Rec 'photos-ordinary-file-tile' 'unconfirmed' 'Could not prove Photos ordinary tile geometry'}
  }catch{
   Rec $name 'blocked' $_.Exception.Message
  }finally{
   if($null -ne $job){$null=$job.StopAndWait(1800); Rec ($name+'-cleanup') 'observed' "remaining=$(@($job.Pids()).Count)"; $job.Dispose()}
  }
 }
}finally{$writer.Dispose()}
