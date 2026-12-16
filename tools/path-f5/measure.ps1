param(
  [Parameter(Mandatory)][string]$PathBin,
  [Parameter(Mandatory)][string]$Seed,
  [Parameter(Mandatory)][string]$OutputDir
)
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or [int](Get-CimInstance Win32_OperatingSystem).ProductType -eq 1) { throw 'Use an isolated Windows Server hosted runner.' }
$PathBin=(Resolve-Path -LiteralPath $PathBin).Path
$hash=(Get-FileHash -LiteralPath $PathBin -Algorithm SHA256).Hash
$OutputDir=[IO.Path]::GetFullPath($OutputDir)
New-Item -ItemType Directory -Force $OutputDir | Out-Null
$out=Join-Path $OutputDir 'result.json'
if (Test-Path -LiteralPath $out) { throw 'No overwrite' }
$workspace=Join-Path $env:RUNNER_TEMP ("path-f5-" + [Guid]::NewGuid().ToString('N'))
if (([IO.DriveInfo]::new([IO.Path]::GetPathRoot($workspace))).DriveFormat -ne 'NTFS') { throw 'Need Windows NTFS' }
$sourceDir=Join-Path $workspace 'gate-source'
$large=Join-Path $workspace 'gate-large'
$exitDir=Join-Path $workspace 'gate-exit'
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase,System.Windows.Forms
$refs = @([System.Windows.Automation.AutomationElement].Assembly.Location,
  [System.Windows.Automation.ControlType].Assembly.Location,[System.Windows.Rect].Assembly.Location,
  [Diagnostics.Process].Assembly.Location) | Select-Object -Unique
Add-Type -TypeDefinition (Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'PathAB.cs')) -ReferencedAssemblies $refs
[PathAB]::DpiAware()
$report=[ordered]@{ worker_image=$hash; harness=$env:GITHUB_SHA; host=(Get-CimInstance Win32_OperatingSystem).Caption; rows=@(); cleanup=@(); error=$null }
function Save-Report { $report | ConvertTo-Json -Depth 9 | Set-Content -LiteralPath $out -Encoding utf8 }
function Wait-Proof([ScriptBlock]$Try,[string]$Why) {
  $t=[Diagnostics.Stopwatch]::StartNew()
  while($t.Elapsed.TotalSeconds -lt 18) {
    try { if ($v=& $Try) { return $v } } catch [System.Windows.Automation.ElementNotAvailableException] { }
    Start-Sleep -Milliseconds 15
  }
  throw $Why
}
function Go([IntPtr]$H,[string]$Location,[string]$Item) {
  if (![PathAB]::Focus($H)) {throw 'Owned window not foreground'}
  [PathAB]::Address($H,$Location)
  [PathAB]::Enter($H)
  $crumb=[IO.Path]::GetFileName($Location)
  Wait-Proof { [PathAB]::Caption($H).Contains($crumb) -and [PathAB]::VisibleRowExact($H,"$Item.txt",$Item) } "Navigation did not show $Item in $crumb"
}
function Get-Rows([string]$Cfg,[string]$Pattern) {
  $file=Join-Path $Cfg 'Path.log'
  if (!(Test-Path -LiteralPath $file)) { return }
  @(Get-Content -LiteralPath $file -Tail 150 -ErrorAction SilentlyContinue | Where-Object { $_ -match $Pattern })
}
function Trace([string]$Line) {
  $pairs=@{}
  foreach ($m in [regex]::Matches($Line,'([a-z_]+)=([0-9a-z]+)')) { $pairs[$m.Groups[1].Value]=$m.Groups[2].Value }
  if (!$pairs.generation) { throw "missing generation $Line" }
  $pairs
}
function Select-First([IntPtr]$H,[string]$Stem) {
  $row=Wait-Proof { [PathAB]::VisibleRowExact($H,"$Stem.txt",$Stem) } 'Selection row unavailable'
  [PathAB]::Click($H,$row)
  $null=Wait-Proof { [PathAB]::ExactRowSelected($H,"$Stem.txt",$Stem) } 'UIA did not prove the selection'
}
function Refresh-One([IntPtr]$H,[string]$Cfg,[string]$variant,[int]$n,[int]$visible,[string]$evaluation,[string]$selected) {
  $prev=@(Get-Rows $Cfg 'F5_QA_APPLIED').Count
  [PathAB]::F5($H)
  $row=Wait-Proof {
    $lines=@(Get-Rows $Cfg 'F5_QA_APPLIED')
    if ($lines.Count -gt $prev) { $lines[-1] }
  } 'F5 did not finish through the actual keyboard path'
  $ready=Trace $row
  $built=Trace (@(Get-Rows $Cfg ("F5_QA_BUILT generation=" + $ready.generation + ' '))[-1])
  if ([int]$ready.rows -ne $n -or [int]$ready.visible -ne $visible -or [int]$ready.selection -ne 1 -or
      [int]$built.rows -ne $n -or [int]$built.batches -lt 2 -or $built.single -ne $(if($variant -eq 'candidate'){'true'}else{'false'})) {
    throw "Wrong final list on F5: $row"
  }
  $null=Wait-Proof { [PathAB]::ExactRowSelected($H,"$selected.txt",$selected) } 'F5 lost the selection'
  $report.rows += [ordered]@{ arm=$variant; case=$evaluation; built=$built; ready=$ready; selection_proved=$true }
  Save-Report
}
try {
  New-Item -ItemType Directory $sourceDir,$large,$exitDir | Out-Null
  $fixtureSize=100000
  [PathAB]::MakeFiles($large,$fixtureSize)
  Set-Content -LiteralPath "$sourceDir/source-proof.txt" -Value 'source'
  Set-Content -LiteralPath "$exitDir/exit-proof.txt" -Value 'exit'
  $jobs=@('baseline','candidate','repeat','candidate','repeat','baseline','repeat','baseline','candidate','baseline','repeat','candidate')
  for ($i=0;$i -lt $jobs.Count;$i++){
    $arm=$jobs[$i]
    Write-Host "trial $i $arm"
    $cfg=Join-Path $workspace "trial-$i"
    New-Item -ItemType Directory -Path $cfg | Out-Null
    (Get-Content -LiteralPath $Seed -Raw).TrimEnd() | Set-Content -LiteralPath "$cfg/settings.toml" -Encoding ascii
    @'
restore_session = false
star_asked = true
starts = 1
adaptive_offered = true
default_view = "details"
default_group = "none"
preview_open = false
show_hidden = false
'@ | Add-Content -LiteralPath "$cfg/settings.toml" -Encoding ascii
    $run=[Guid]::NewGuid().ToString('N')
    $flag=if ($arm -eq 'candidate') {'1'} else {'0'}
    $job=$null
    try {
      $job=[PathAB+PathJob]::Start($PathBin,$sourceDir,@("RUSTYFILES_CONFIG_DIR=$cfg","PATH_CONFIG_DIR=$cfg","RUSTYFILES_INSTANCE=$run",
        "RUSTYFILES_LOOK_INSTANCE=$run","RUSTYFILES_MULTI_INSTANCE=1","RUSTYFILES_NO_DOCK=1",
        "RUSTYFILES_TRACE_LIVE=1","RUSTYFILES_MUTE=1","RUST_LOG=info","PATH_QA_F5_ONE_BUFFER=$flag"))
      $h=Wait-Proof { [PathAB]::Visible() | Where-Object { [PathAB]::Owner($_) -eq $job.Id -and [PathAB]::Caption($_).Contains('gate-source') } | Select-Object -First 1 } 'owned window missing'
      $null=[PathAB]::FitClient($h,$job.Id,900,650,2)
      if (![PathAB]::Focus($h)) { throw 'Could not focus owned Path' }
      $null=Wait-Proof { [PathAB]::VisibleRowExact($h,'source-proof.txt','source-proof') } 'source folder not ready'
      $null=Go $h $large 'gate000000-keep'
      $null=Wait-Proof { @(Get-Rows $cfg "live: listed $fixtureSize entries").Count } 'Original full navigation did not complete'
      $null=Wait-Proof { [PathAB]::VisibleRowExact($h,'gate000001.txt','gate000001') } 'Second natural-order row missing'
      Select-First $h 'gate000000-keep'
      Refresh-One $h $cfg $arm $fixtureSize $fixtureSize 'unfiltered' 'gate000000-keep'
      [PathAB]::Filter($h,'keep')
      $null=Wait-Proof {
        [PathAB]::VisibleRowExact($h,'gate000005-keep.txt','gate000005-keep') -and
          ![PathAB]::VisibleRowExact($h,'gate000001.txt','gate000001')
      } 'The live name filter did not reduce the actual grid'
      Select-First $h 'gate000000-keep'
      Refresh-One $h $cfg $arm $fixtureSize ($fixtureSize/5) 'filtered' 'gate000000-keep'
      if ($i -lt 3) {
        # Non-timed F5 followed immediately by opening another tab and navigating away.
        [PathAB]::RefreshThenTab($h)
        $null=Go $h $exitDir 'exit-proof'
        $null=Wait-Proof { [PathAB]::VisibleRowExact($h,'exit-proof.txt','exit-proof') -and
                          ![PathAB]::VisibleRowExact($h,'gate000000-keep.txt','gate000000-keep') } 'Old refresh overwrote another tab'
        [PathAB]::PreviousTab($h)
        $null=Wait-Proof { [PathAB]::Caption($h).Contains('gate-large') -and
                          [PathAB]::VisibleRowExact($h,'gate000000-keep.txt','gate000000-keep') } 'Original tab did not survive switch'
        Copy-Item -LiteralPath "$cfg/Path.log" -Destination (Join-Path $OutputDir "$arm-tab.log")
      }
    } finally {
      if ($null -ne $job) {
        $null=$job.StopAndWait(10000)
        $remaining=$job.Pids()
        $report.cleanup+=,[int](@($remaining).Count)
        $job.Dispose()
      }
      if (Test-Path -LiteralPath "$cfg/Path.log") {
        Copy-Item -LiteralPath "$cfg/Path.log" -Destination (Join-Path $OutputDir "trial-$i.log")
      }
    }
  }
  if (@($report.rows).Count -ne 24 -or @($report.cleanup).Count -ne 12 -or @($report.cleanup | Where-Object {$_ -ne 0}).Count) { throw 'incomplete controls/cleanup' }
  foreach($case in @('unfiltered','filtered')) {
    $rows=@($report.rows | Where-Object {$_.case -eq $case})
    if (@($rows.built.digest | Sort-Object -Unique).Count -ne 1) { throw "Metadata or sort order differs in $case" }
  }
} catch {
  $report.error=$_.Exception.Message
  $report.stack=$_.ScriptStackTrace
  throw
} finally {
  Save-Report
}
