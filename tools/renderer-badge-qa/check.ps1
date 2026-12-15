param(
  [Parameter(Mandatory)] [string]$Baseline,
  [Parameter(Mandatory)] [string]$Candidate,
  [Parameter(Mandatory)] [string]$CandidateSha,
  [Parameter(Mandatory)] [string]$ProbeSource,
  [Parameter(Mandatory)] [string]$Output
)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:GITHUB_REPOSITORY -cne 'native-rs/path' -or
    $env:GITHUB_REF -cne 'refs/heads/qa/path-072-renderer-badge-windows') { throw 'Requires the isolated hosted Windows QA job.' }
$baseSha = '42661e5bc0bfaa05b90c18f58ef93b41b312de093494b45d56b16c1e8a1f4c34'
$probeSha = 'f97f666ab928532d75200c9ada95d6d431b097c1f80c80cac2f9b2f93a57d9c7'
function Sha([string]$p) { (Get-FileHash -LiteralPath $p -Algorithm SHA256).Hash.ToLowerInvariant() }
if ((Sha $Baseline) -cne $baseSha -or (Sha $Candidate) -cne $CandidateSha -or $CandidateSha -ceq $baseSha -or
    (Sha $ProbeSource) -cne $probeSha) { throw 'Reference/candidate/probe bytes are not the exact declared, distinct inputs' }
foreach ($file in @($Baseline,$Candidate)) {
  $info = (Get-Item -LiteralPath $file).VersionInfo
  if ($info.OriginalFilename -cne 'Path.exe' -or $info.ProductName -cne 'native. Path' -or $info.ProductVersion -cne '0.3.72') { throw 'Unexpected Path product/version' }
}
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase,System.Windows.Forms,System.Drawing
$refs = @([System.Windows.Automation.AutomationElement].Assembly.Location,
  [System.Windows.Automation.ControlType].Assembly.Location,[System.Windows.Rect].Assembly.Location,
  [Diagnostics.Process].Assembly.Location) | Select-Object -Unique
Add-Type -TypeDefinition (Get-Content -Raw -LiteralPath $ProbeSource) -ReferencedAssemblies $refs
[PathAB]::DpiAware()
$work = Join-Path $env:RUNNER_TEMP ("badge-qa-" + [Guid]::NewGuid().ToString('N'))
$data = Join-Path $work 'badge-witness-folder'
$null = New-Item -ItemType Directory -Force $data,$Output
[IO.File]::WriteAllText((Join-Path $data 'badge-witness.txt'),'owned renderer badge fixture')
$report = [ordered]@{ test='instrumented UI lifecycle, not latency or CPU evidence'; baseline_sha256=$baseSha;
  candidate_sha256=$CandidateSha; sha_distinct=$true; condition='interactive disposable GitHub-hosted desktop'; phases=@(); pass=$false }
$phase = 'setup'
$h = [IntPtr]::Zero
$job = $null
$cfg = $null
function Clock-Proof([scriptblock]$predicate,[string]$failure) {
  $clock = [Diagnostics.Stopwatch]::StartNew()
  do {
    try { $value = & $predicate; if ($value) { return $value } }
    catch [System.Windows.Automation.ElementNotAvailableException] { }
    Start-Sleep -Milliseconds 35
  } while ($clock.ElapsedMilliseconds -lt 15000)
  throw $failure
}
function Visible-Label([string]$label) {
  if ([PathAB]::Owner($h) -ne $job.Id -or ![PathAB]::IsWindowVisible($h)) { return }
  $root = [System.Windows.Automation.AutomationElement]::FromHandle($h)
  $condition = [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty,$label)
  $matchesFound = @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants,$condition) | Where-Object {
    !$_.Current.IsOffscreen -and $_.Current.IsEnabled -and !$_.Current.BoundingRectangle.IsEmpty
  })
  if ($matchesFound.Count -eq 1) { $matchesFound[0] }
}
function Counts {
  $path = Join-Path $cfg 'Path.log'
  if (!(Test-Path -LiteralPath $path)) { throw 'The tested app never opened its own log.' }
  $markers = [regex]::Matches([IO.File]::ReadAllText($path),'BADGE_QA (start|stop|tick)')
  $out = @{start=0;stop=0;tick=0}
  foreach ($hit in $markers) { $out[$hit.Groups[1].Value]++ }
  $out
}
function Own-Folder {
  [PathAB]::GetForegroundWindow() -eq $h -and [PathAB]::Owner($h) -eq $job.Id -and
    [PathAB]::Caption($h).Contains('badge-witness-folder') -and
    [PathAB]::VisibleRowExact($h,'badge-witness.txt','badge-witness')
}
function Navigate-Folder {
  if (![PathAB]::Focus($h)) { throw 'Cannot focus the owned renderer-badge test window' }
  [PathAB]::Address($h,$data)
  [PathAB]::Enter($h)
  $null = Clock-Proof { Own-Folder } 'The owned, real Details folder did not show the fixture row'
}
function Shot([string]$name) {
  $rect = [PathAB+RECT]::new()
  if ([PathAB]::GetForegroundWindow() -ne $h -or ![PathAB]::GetWindowRect($h,[ref]$rect)) { throw 'Cannot capture the owned foreground window' }
  $bitmap = [Drawing.Bitmap]::new($rect.Right-$rect.Left,$rect.Bottom-$rect.Top)
  $gfx = [Drawing.Graphics]::FromImage($bitmap)
  try { $gfx.CopyFromScreen($rect.Left,$rect.Top,0,0,$bitmap.Size); $bitmap.Save((Join-Path $Output "$name.png"),[Drawing.Imaging.ImageFormat]::Png) }
  finally { $gfx.Dispose(); $bitmap.Dispose() }
}
function Quiet([string]$label,[bool]$folder) {
  $script:phase = $label
  $old = Counts
  Start-Sleep -Milliseconds 2600
  $new = Counts
  if ([PathAB]::GetForegroundWindow() -ne $h -or ($folder -and !(Own-Folder)) -or (Visible-Label 'QA visible renderer badge') -or
      $new.tick -ne $old.tick -or $new.start -ne $old.start) { throw 'A hidden/disabled badge was visible or its app timer ran' }
  $script:report.phases += [ordered]@{ state=$label; visible_badge=$false; start_delta=0; tick_delta=0; observation_ms_min=2600 }
}
function Click-Pref([bool]$enabled) {
  $button = Clock-Proof { Visible-Label 'QA renderer badge preference' } 'Actual Performance info switch is not onscreen and unique'
  $r = $button.Current.BoundingRectangle
  $point = [PathAB+PT]::new()
  $point.X = [int]($r.X+$r.Width/2)
  $point.Y = [int]($r.Y+$r.Height/2)
  [PathAB]::Click($h,$point)
  $value = $enabled.ToString().ToLowerInvariant()
  $null = Clock-Proof {
    [IO.File]::ReadAllText((Join-Path $cfg 'settings.toml')) -match ('(?m)^show_perf_info\s*=\s*' + $value + '\s*$')
  } "Real switch did not persist show_perf_info=$value in its private test profile"
}
function Begin-Variant([string]$name,[string]$exe,[string]$first) {
  $script:cfg = Join-Path $work $name
  $null = New-Item -ItemType Directory $cfg
  @'
language = "en"
theme = "light"
backdrop = "solid"
auto_update = false
catch_explorer_windows = false
run_in_background = false
dock_enabled = false
directlook_enabled = false
name_index = false
quick_setup_closed = true
restore_session = false
star_asked = true
starts = 1
adaptive_offered = true
default_view = "details"
default_group = "none"
preview_open = false
show_statusbar = true
show_perf_info = false
'@ | Set-Content -LiteralPath (Join-Path $cfg 'settings.toml') -Encoding ascii
  $script:job = [PathAB+PathJob]::Start($exe,$first,@("RUSTYFILES_CONFIG_DIR=$cfg","PATH_CONFIG_DIR=$cfg",
    'RUSTYFILES_MULTI_INSTANCE=1','RUSTYFILES_NO_INDEX=1','RUSTYFILES_NO_DOCK=1','RUSTYFILES_MUTE=1',
    'RUST_LOG=warn,rustyfiles::renderer_badge_qa=info'))
  $script:h = Clock-Proof {
    foreach ($w in [PathAB]::Visible()) {
      if ([PathAB]::Owner($w) -eq $job.Id -and [PathAB]::Caption($w).EndsWith(' - Path')) { return $w }
    }
  } 'No owned visible Path window'
  $process = Get-Process -Id $job.Id
  if ($process.Path -ine $exe) { throw 'Owned foreground window used unexpected image path' }
  $null = Clock-Proof { [PathAB]::Focus($h) } 'Path window did not take foreground'
  $view = [PathAB]::FitClient($h,$job.Id,900,650,2)
  if (!$view.Matches(900,650,$view.Dpi,2)) { throw 'Could not establish common 900x650 client before screenshot' }
  $view.Dpi
}
function End-Variant {
  if (![PathAB]::Close($h,$job.Id)) { throw 'Could not close the owned test workspace' }
  $null = Clock-Proof { $job.Pids().Count -eq 0 } 'Pure Path test profile did not exit after closing its only window'
  $job.Dispose(); $script:job=$null; $script:h=[IntPtr]::Zero
}
try {
  $phase = 'published-reference-details'
  $dpiRef = Begin-Variant 'published' $Baseline $data
  $null = Clock-Proof { Own-Folder } 'Official baseline could not render the same folder fixture'
  $report.phases += @{ state=$phase; dpi=$dpiRef; folder_verified=$true; timer='not instrumented' }
  End-Variant
  $phase = 'candidate-default-details'
  $dpi = Begin-Variant 'candidate' $Candidate '--settings=advanced/performance'
  if ($dpi -ne $dpiRef) { throw 'Reference and candidate DPI differ' }
  $null = Clock-Proof { Visible-Label 'QA renderer badge preference' } 'Candidate did not open the actual Performance page'
  Navigate-Folder
  Quiet 'default-disabled-details' $true
  Shot 'disabled'
  $phase = 'enable-by-ui'
  # Ctrl+, is Path's published GoSettings action. The subpage remains the last visited one.
  [System.Windows.Forms.SendKeys]::SendWait('^,')
  Click-Pref $true
  Quiet 'enabled-but-settings-hides-status-strip' $false
  $phase = 'enabled-details'
  $origin = Counts
  Navigate-Folder
  $null = Clock-Proof { Visible-Label 'QA visible renderer badge' } 'Real status-bar badge did not become visible after enabling'
  $null = Clock-Proof { (Counts).tick -ge $origin.tick + 2 } 'Positive control: no real renderer-badge timer ticks while visible'
  $now = Counts
  if ($now.start -ne $origin.start + 1 -or $now.stop -ne $origin.stop) { throw 'Visible badge did not have one owned polling task' }
  $report.phases += @{ state=$phase; visible_badge=$true; start_delta=1; tick_delta=($now.tick-$origin.tick); dpi=$dpi }
  Shot 'enabled'
  $phase = 'hide-visible-badge'
  [System.Windows.Forms.SendKeys]::SendWait('^,')
  $null = Clock-Proof { Visible-Label 'QA renderer badge preference' } 'Did not return to Settings from the active fixture'
  $null = Clock-Proof { (Counts).stop -eq $now.stop + 1 } 'Moving to a hidden status strip did not cancel its polling task'
  Quiet 'hidden-after-visible' $false
  Click-Pref $false
  Navigate-Folder
  Quiet 'disabled-again-without-restart' $true
  End-Variant
  $report.pass=$true
} catch {
  $report.failure=@{ phase=$phase; message=$_.Exception.Message }
  if ($h -ne [IntPtr]::Zero) { try { Shot 'failure' } catch {} }
  throw
} finally {
  if ($null -ne $job) { $job.Dispose() }
  $report | ConvertTo-Json -Depth 7 | Set-Content -LiteralPath (Join-Path $Output 'result.json') -Encoding utf8
}
