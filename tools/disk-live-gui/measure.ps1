param(
  [Parameter(Mandatory)][string]$PathBin,
  [Parameter(Mandatory)][string]$Seed,
  [Parameter(Mandatory)][string]$Out
)
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or [int](Get-CimInstance Win32_OperatingSystem).ProductType -eq 1){throw 'Use isolated Windows Server hosted runner'}
if ($PSVersionTable.PSVersion.Major -ne 5 -or [System.Threading.Thread]::CurrentThread.ApartmentState -ne 'STA'){throw 'Use Windows PowerShell STA'}
$PathBin=(Resolve-Path -LiteralPath $PathBin).Path
$Out=[System.IO.Path]::GetFullPath($Out)
$null=New-Item -ItemType Directory -Force $Out
$work=Join-Path $env:RUNNER_TEMP ('path-disk-live-'+[guid]::NewGuid().ToString('N'))
if (([System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot($work))).DriveFormat -ne 'NTFS'){throw 'Need same NTFS fixture'}
$parent=Join-Path $work 'scan-parent'
$fixture=Join-Path $parent 'drive-fixture'
$null=New-Item -ItemType Directory -Force $fixture
$flat=[byte[]]::new(31);$child=[byte[]]::new(8192)
foreach($i in 0..319){
  $sector=(New-Item -ItemType Directory (Join-Path $fixture ('0-sector-{0:D3}' -f $i))).FullName
  [System.IO.File]::WriteAllBytes((Join-Path $sector 'sector-file.bin'),$child)
}
foreach($i in 0..799){[System.IO.File]::WriteAllBytes((Join-Path $fixture ('1-root-{0:D3}.bin' -f $i)),$flat)}
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase,System.Windows.Forms,System.Drawing
$refs=@([System.Windows.Automation.AutomationElement].Assembly.Location,
  [System.Windows.Automation.ControlType].Assembly.Location,[System.Windows.Rect].Assembly.Location,
  [System.Diagnostics.Process].Assembly.Location)|Select-Object -Unique
Add-Type -TypeDefinition (Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'PathAB.cs')) -ReferencedAssemblies $refs
[PathAB]::DpiAware()
$report=[ordered]@{
  host=(Get-CimInstance Win32_OperatingSystem).Caption; exe=(Get-FileHash $PathBin).Hash
  source=$env:RF_LIVE_WIN32_SOURCE; harness=$env:GITHUB_SHA; fs='NTFS'; synthetic_hold='five seconds in the own fixture after 512 real root files; no speed claim'
  rows=@(); cleanup=@(); error=$null
}
$reportPath=Join-Path $Out 'results.json'
function Save { $report|ConvertTo-Json -Depth 10|Set-Content -LiteralPath $reportPath -Encoding utf8 }
function Wait-Proof([scriptblock]$Probe,[string]$Why){
  $watch=[System.Diagnostics.Stopwatch]::StartNew()
  while($watch.Elapsed.TotalSeconds -lt 17){
    try { if($value=& $Probe){ return $value } } catch [System.Windows.Automation.ElementNotAvailableException] { }
    Start-Sleep -Milliseconds 25
  }
  throw $Why
}
function Trace([string]$Cfg,[string]$Name){
  $p=Join-Path $Cfg 'Path.log'
  if(!(Test-Path -LiteralPath $p)){return}
  Get-Content -LiteralPath $p -Tail 160 -ErrorAction SilentlyContinue|Where-Object {$_ -like "*$Name*"}|Select-Object -Last 1
}
function Pairs([string]$Line){
  $m=@{}
  foreach($p in [regex]::Matches($Line,'([a-z_]+)=([0-9a-z]+)')){ $m[$p.Groups[1].Value]=$p.Groups[2].Value }
  if(!$m.ContainsKey('digest')){throw 'Missing disk tree digest'}
  return $m
}
function Capture-Rect([System.Windows.Rect]$R,[string]$File){
  if($R.IsEmpty -or $R.Width -lt 4 -or $R.Height -lt 4){throw 'No visible capture bounds'}
  $b=[System.Drawing.Bitmap]::new([int]$R.Width,[int]$R.Height)
  $g=[System.Drawing.Graphics]::FromImage($b)
  try {
    $g.CopyFromScreen([int]$R.Left,[int]$R.Top,0,0,$b.Size)
    $b.Save($File,[System.Drawing.Imaging.ImageFormat]::Png)
  } finally {$g.Dispose();$b.Dispose()}
}
function Client([IntPtr]$H){
  $r=[PathAB]::ReadViewport($H)
  if(!$r.Contained()){throw 'Path client is clipped'}
  return [System.Windows.Rect]::new($r.Origin.X,$r.Origin.Y,$r.Width,$r.Height)
}
function Probe-Pixels([System.Windows.Rect]$client,[System.Windows.Rect]$tile,[string]$filename){
  $b=[System.Drawing.Bitmap]::new([int]$client.Width,[int]$client.Height)
  $g=[System.Drawing.Graphics]::FromImage($b)
  try{
    $g.CopyFromScreen([int]$client.Left,[int]$client.Top,0,0,$b.Size)
    $x=[int]($tile.Left - $client.Left);$y=[int]($tile.Top - $client.Top)
    $midX=$x+[int]($tile.Width/2);$midY=$y+[int]($tile.Height/2)
    if($x -lt 8 -or $y -lt 8 -or $midX -ge $b.Width -or $midY -ge $b.Height){return}
    $outside=$b.GetPixel($x-5,$midY)
    $inside=$b.GetPixel($midX,$midY)
    $contrast=[Math]::Abs([int]$outside.R-$inside.R)+[Math]::Abs([int]$outside.G-$inside.G)+[Math]::Abs([int]$outside.B-$inside.B)
    if($contrast -lt 4){return}
    $b.Save($filename,[System.Drawing.Imaging.ImageFormat]::Png)
    return @{ contrast=$contrast; x=$x; y=$y; w=$tile.Width; h=$tile.Height; inside=$inside.ToArgb(); outside=$outside.ToArgb() }
  }finally{$g.Dispose();$b.Dispose()}
}
$partialLabel='Предварительно: только прочитанные данные'
$tileLabel='Файлы в корне'
$doneLabel='PathQA completed disk map'
$menuLabel='Показать использование диска'
$caption='Использование диска'
try{
  foreach($mode in @('base-full','live-full','base-cancel','live-cancel')){
    $isLive=$mode.StartsWith('live-')
    $isCancel=$mode.EndsWith('-cancel')
    $cfg=Join-Path $work $mode
    $null=New-Item -ItemType Directory -Force $cfg
    ((Get-Content -Raw -LiteralPath $Seed).TrimEnd().Replace('theme = "system"','theme = "light"').Replace('backdrop = "acrylic"','backdrop = "solid"'))|Set-Content -LiteralPath "$cfg/settings.toml" -Encoding ascii
    @'
restore_session = false
star_asked = true
starts = 1
adaptive_offered = true
default_view = "details"
default_group = "none"
preview_open = false
show_hidden = false
menu_show_all = true
animations = "off"
'@|Add-Content -LiteralPath "$cfg/settings.toml" -Encoding ascii
    $uid=[Guid]::NewGuid().ToString('N')
    $vars=@("PATH_CONFIG_DIR=$cfg","RUSTYFILES_CONFIG_DIR=$cfg","RUSTYFILES_INSTANCE=$uid","RUSTYFILES_LOOK_INSTANCE=$uid",
      'RUSTYFILES_MULTI_INSTANCE=1','RUSTYFILES_NO_DOCK=1','RUSTYFILES_MUTE=1','RUST_LOG=warn,rf_disk_usage_live=debug',"RF_LIVE_QA_ROOT=$fixture")
    if(!$isLive){$vars+=@('RF_LIVE_QA_CONTROL=1')}
    $job=$null; $h=[IntPtr]::Zero
    $row=[ordered]@{mode=$mode; partial_visible=$false; ready_parent=$false}
    $report.rows+=,$row
    try {
      $job=[PathAB+PathJob]::Start($PathBin,$parent,$vars)
      $h=Wait-Proof { [PathAB]::Visible()|Where-Object {[PathAB]::Owner($_) -eq $job.Id -and [PathAB]::Caption($_).Contains('scan-parent')}|Select-Object -First 1 } 'owned window missing'
      $null=[PathAB]::FitClient($h,$job.Id,900,650,2)
      if(![PathAB]::Focus($h)){throw 'owned Path not foreground'}
      $source=Wait-Proof { [PathAB]::VisibleRowExact($h,'drive-fixture','drive-fixture') } 'owned fixture folder row not accessible'
      $row.dpi=[PathAB]::GetDpiForWindow($h)
      [PathAB]::RightClick($h,$source)
      $menu=Wait-Proof {
        $front=[PathAB]::GetForegroundWindow()
        if([PathAB]::Owner($front) -eq $job.Id){
          $r=[PathAB]::FindBox($front,$menuLabel)
          if(!$r.IsEmpty){@{ hwnd=$front; rect=$r }}
        }
      } 'exact Disk Usage menu item not visible in foreground HWND owned by Path'
      $row.menu_same_hwnd=$menu.hwnd -eq $h
      $row.menu_pid=[PathAB]::Owner($menu.hwnd)
      Capture-Rect (Client $h) (Join-Path $Out "$mode-menu.png")
      $clock=[System.Diagnostics.Stopwatch]::StartNew()
      [PathAB]::Click($menu.hwnd,[PathAB]::Mid($menu.rect))
      $null=Wait-Proof { Trace $cfg 'LIVE_QA_HOLD' } 'real action did not hit owned controlled NTFS scan'
      if($isLive){
        $shot=Join-Path $Out "$mode-before-done.png"
        $proof=Wait-Proof {
          if(Trace $cfg 'LIVE_QA_RESULT'){throw 'Live frame not proven before Done'}
          $label=[PathAB]::FindBox($h,$partialLabel);$tile=[PathAB]::FindBox($h,$tileLabel)
          if(!$label.IsEmpty -and !$tile.IsEmpty -and $tile.Width -gt 100 -and $tile.Height -gt 30){
            Probe-Pixels (Client $h) $tile $shot
          }
        } 'no accessible nonempty provisional tile actually painted'
        if(Trace $cfg 'LIVE_QA_RESULT'){throw 'Backend finished before recorded provisional proof'}
        $row.partial_visible=$true
        $row.partial=[ordered]@{
          screenshot=$shot; controlled_observed_ms=$clock.Elapsed.TotalMilliseconds
          label=$partialLabel; tile=$tileLabel;pixels=$proof
          layout=(Trace $cfg 'first_layout_ms='); snapshot=(Trace $cfg 'first_snapshot_ms=')
        }
        $tile=Wait-Proof { $r=[PathAB]::FindBox($h,$tileLabel); if(!$r.IsEmpty){$r} } 'provisional tile crop no longer available'
        if(Trace $cfg 'LIVE_QA_RESULT'){throw 'Backend finished before tight provisional tile crop'}
        Capture-Rect $tile (Join-Path $Out "$mode-tile-before-done.png")
      }else{
        $label=[PathAB]::FindBox($h,$partialLabel)
        if(!$label.IsEmpty){throw 'control showed partial map'}
      }
      if($isCancel){[PathAB]::CloseTab($h)}
      $line=Wait-Proof { Trace $cfg 'LIVE_QA_RESULT' } 'disk worker did not report completed/cancelled result'
      $result=Pairs $line
      $row.result=$result
      if($isCancel) {
        if($result.cancelled -cne 'true' -or [int]$result.files -ne 512 -or [int]$result.bytes -ne 15872 -or [int]$result.skipped -ne 0){
          throw "unexpected partial cancellation $line"
        }
      } else {
        if($result.cancelled -cne 'false' -or [int]$result.entries -ne 1440 -or [int]$result.files -ne 1120 -or
           [int]$result.bytes -ne 2646240 -or [int]$result.skipped -ne 0){
          throw "unexpected full scan $line"
        }
        if($isLive -and ([int]$result.named -ne 256 -or [int]$result.name_bytes -gt 4000 -or [int]$result.published -lt 1)){
          throw "wrong live coverage/memory bound $line"
        }
        if(!$isLive -and [int]$result.published -ne 0){throw 'control published provisional map'}
        $done=Wait-Proof{
          $r=[PathAB]::FindBox($h,$doneLabel)
          $label=[PathAB]::FindBox($h,$partialLabel)
          if(!$r.IsEmpty -and $label.IsEmpty){$r}
        } 'finished map without provisional label did not appear'
        [PathAB]::Park($h)
        Start-Sleep -Milliseconds 250
        $fullPath=Join-Path $Out "$mode-final.png"
        $mapPath=Join-Path $Out "$mode-map.png"
        Capture-Rect (Client $h) $fullPath
        Capture-Rect $done $mapPath
        $row.final_map_png_sha256=(Get-FileHash $mapPath).Hash
        $row.final_window_png_sha256=(Get-FileHash $fullPath).Hash
        if([PathAB]::GetForegroundWindow() -ne $h -or ![PathAB]::Caption($h).Contains($caption)){throw 'final analysis tab did not preserve focus'}
        $row.final_focus=$true
        [PathAB]::CloseTab($h)
      }
      $null=Wait-Proof { [PathAB]::VisibleRowExact($h,'drive-fixture','drive-fixture') } 'Ctrl+W did not return to exact parent row'
      $row.ready_parent=$true
      Save
    }catch{
      if($h -ne [IntPtr]::Zero -and $null -ne $job){
        $foreground=[PathAB]::GetForegroundWindow()
        foreach($candidateH in ([PathAB]::Visible() | Where-Object {[PathAB]::Owner($_) -eq $job.Id})){
          $id=$candidateH.ToInt64()
          if($candidateH -eq $foreground){
            try { Capture-Rect (Client $candidateH) (Join-Path $Out "$mode-failure-owned-$id.png") } catch { }
            # Record the observed menu or window only, without blind fallback input.
            if($candidateH -ne $h){
              try { Capture-Rect (Client $h) (Join-Path $Out "$mode-failure-parent-with-popup.png") } catch { }
            }
          }
          try { [PathAB]::Describe($candidateH)|Set-Content -LiteralPath (Join-Path $Out "$mode-failure-uia-$id.txt") -Encoding utf8 } catch { }
        }
      }
      throw
    }finally{
      if($null -ne $job){
        $null=$job.StopAndWait(10000);$report.cleanup+=,[int](@($job.Pids()).Count);$job.Dispose()
      }
      if(Test-Path -LiteralPath "$cfg/Path.log"){
        Copy-Item -LiteralPath "$cfg/Path.log" -Destination (Join-Path $Out "$mode.log")
      }
    }
  }
  if(@($report.rows).Count -ne 4 -or @($report.cleanup).Count -ne 4 -or @($report.cleanup|Where-Object {$_ -ne 0}).Count){throw 'missing control or process cleanup'}
  $a,$b,$c,$d=$report.rows
  foreach($key in @('digest','entries','files','bytes','allocated','skipped','cancelled')){
    if($a.result[$key] -cne $b.result[$key] -or $c.result[$key] -cne $d.result[$key]){throw "exact no-live/live full/cancel parity differed for $key"}
  }
  $report.root_final_pixels_equal=($a.final_map_png_sha256 -ceq $b.final_map_png_sha256)
  $report.final_window_pixels_equal=($a.final_window_png_sha256 -ceq $b.final_window_png_sha256)
  if(!$report.root_final_pixels_equal -or !$report.final_window_pixels_equal){throw 'final map or full focus/sidebar/controls pixel comparison changed'}
}catch{
  $report.error=$_.Exception.Message
  $report.stack=$_.ScriptStackTrace
  throw
}finally{Save}
