param(
  [Parameter(Mandatory)][string]$PathApp,
  [Parameter(Mandatory)][string]$PriorProbe,
  [Parameter(Mandatory)][string]$Result,
  [ValidateRange(1,3)][int]$Pairs = 1,
  [switch]$IndexDiagnostic
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$refName = if ($IndexDiagnostic) { 'refs/heads/bench/path-072-thread-idle-index' } else { 'refs/heads/bench/path-072-thread-idle' }
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:GITHUB_REPOSITORY -cne 'native-rs/path' -or
    $env:GITHUB_EVENT_NAME -cne 'push' -or $env:GITHUB_REF -cne $refName -or
    [System.Threading.Thread]::CurrentThread.GetApartmentState() -ne 'STA') {
  throw 'Only the named disposable GitHub-hosted desktop may run the Path thread diagnostic.'
}
function SHA([string]$file) { (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant() }
$baseline = (Resolve-Path -LiteralPath $PathApp).Path
$inputDir = Split-Path -Parent $baseline
$helper = Join-Path $inputDir 'directlook.exe'
$seed = Join-Path $inputDir 'release-settings.toml'
$pathHash = '42661e5bc0bfaa05b90c18f58ef93b41b312de093494b45d56b16c1e8a1f4c34'
$lookHash = '4867db258633854cc955c2ce36ca388ebfb0fafdccf6423d83f2aaaec73b9dd3'
$seedHash = '866eb1b4f8a380a00becf9226fab2db869dfdc72973168dede08124ddde762d9'
$priorHash = '490234e5d95e8f22d870e659fa130dabbeb31b34f518acba190c77d0632efc20'
if ((SHA $baseline) -cne $pathHash -or (SHA $helper) -cne $lookHash -or
    (SHA $seed) -cne $seedHash -or (SHA $PriorProbe) -cne $priorHash) { throw 'Wrong released payload or pinned fixture probe.' }
$probe = Join-Path $PSScriptRoot 'ThreadProbe.cs'
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase,System.Windows.Forms
$refs = @([System.Windows.Automation.AutomationElement].Assembly.Location,[System.Windows.Automation.ControlType].Assembly.Location,
          [System.Windows.Rect].Assembly.Location,[Diagnostics.Process].Assembly.Location) | Select-Object -Unique
Add-Type -TypeDefinition (Get-Content -Raw -LiteralPath $PriorProbe) -ReferencedAssemblies $refs
Add-Type -TypeDefinition (Get-Content -Raw -LiteralPath $probe)
[PathAB]::DpiAware()
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
$disk = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($env:RUNNER_TEMP))
if ($screen.Width -lt 940 -or $screen.Height -lt 696 -or $disk.DriveFormat -ne 'NTFS' -or $disk.DriveType -ne 'Fixed') {
  throw 'This trial needs a visible desktop and fixed local NTFS.'
}
$os = Get-CimInstance Win32_OperatingSystem
$work = Join-Path $env:RUNNER_TEMP ('path-thread-idle-' + [guid]::NewGuid().ToString('N'))
$data = Join-Path $work 'idle-fixture-10000'
$report = [ordered]@{
  base_commit='06adeaf67eafd74067c10e2618a6c7a31d00fd47'; head=$env:GITHUB_SHA
  started_utc=[DateTime]::UtcNow.ToString('o'); os=$os.Caption; build=$os.BuildNumber; product_type=$os.ProductType
  cpu=@(Get-CimInstance Win32_Processor | ForEach-Object Name); filesystem=$disk.DriveFormat
  path_sha256=$pathHash; helper_sha256=$lookHash; release_seed_sha256=$seedHash; prior_probe_sha256=$priorHash; thread_probe_sha256=(SHA $probe)
  index_diagnostic=[bool]$IndexDiagnostic; pairs=$Pairs; requested_snapshots_s=@(0,60,120); fixture_sha256=$null; trials=@(); failure=$null
  notes='Time/cycles, not wake counts. Process clock brackets each thread capture; role deltas only for matching TID and creation FILETIME; residual can include changing threads, snapshot skew and accounting granularity. No UIA probes inside the interval. Global hooks off for the sandbox, not an unrestricted stock install.'
}
function Write-Report { $report | ConvertTo-Json -Depth 14 | Set-Content -LiteralPath $Result -Encoding UTF8 }
function Ready([IntPtr]$h,$v) {
  if ([PathAB]::GetForegroundWindow() -ne $h -or ![PathAB]::ReadViewport($h).Matches($v.Width,$v.Height,$v.Dpi,2)) { return $false }
  $a = [PathAB]::VisibleRow($h,'gate000000'); $b = [PathAB]::VisibleRow($h,'gate000001')
  $null -ne $a -and $null -ne $b -and $b.Y -gt $a.Y -and ($b.Y-$a.Y) -lt (44*$v.Dpi/96) -and [Math]::Abs($b.X-$a.X) -lt 18
}
function Proc-Sample($job,$path,$look) {
  foreach ($id in $job.Pids()) {
    $p = Get-Process -Id $id -ErrorAction SilentlyContinue
    if (!$p) { continue }
    try {
      $role = if ($id -eq $job.Id) { 'path' } elseif ($p.ProcessName -ieq 'directlook') { 'directlook' } else { 'other' }
      if (($role -eq 'path' -and $p.Path -ine $path) -or ($role -eq 'directlook' -and $p.Path -ine $look)) { throw 'Unexpected executable in owned job.' }
      [ordered]@{ pid=$id; role=$role; image=$p.ProcessName; created_utc=$p.StartTime.ToUniversalTime().ToString('o');
        user_ms=$p.UserProcessorTime.TotalMilliseconds; kernel_ms=$p.PrivilegedProcessorTime.TotalMilliseconds }
    } catch [System.InvalidOperationException] { }
    finally { $p.Dispose() }
  }
}
function Thread-Delta($a,$b) {
  $initial=@{}; $ending=@{}
  foreach ($t in $a.Threads) { $initial["$($t.Tid)|$($t.CreationFileTime)"]=$t }
  foreach ($t in $b.Threads) { $ending["$($t.Tid)|$($t.CreationFileTime)"]=$t }
  if ($a.ProcessBefore.CreationFileTime -cne $b.ProcessBefore.CreationFileTime -or $a.Pid -ne $b.Pid -or $a.UiTid -ne $b.UiTid) {
    throw 'Path process or UI thread identity changed during the interval.'
  }
  $roles=[ordered]@{}
  $tracked=0L
  $stable=@(
    foreach ($row in $b.Threads) {
      $key="$($row.Tid)|$($row.CreationFileTime)"
      if (!$initial.ContainsKey($key)) { continue }
      $before=$initial[$key]
      $user=[long]$row.User100ns-[long]$before.User100ns
      $kernel=[long]$row.Kernel100ns-[long]$before.Kernel100ns
      if ($user -lt 0 -or $kernel -lt 0) { throw 'Thread time unexpectedly decreased.' }
      $cycles=$null
      if ($null -ne $row.Cycles -and $null -ne $before.Cycles) {
        $cycles=[decimal]$row.Cycles-[decimal]$before.Cycles
        if ($cycles -lt 0) { throw 'Thread cycle count unexpectedly decreased.' }
      }
      $role=$row.Role
      if (!$roles.Contains($role)) { $roles[$role]=[ordered]@{ threads=0; user_ms=0.0; kernel_ms=0.0; cpu_ms=0.0; cycles=0D; cycles_observed_threads=0 } }
      $r=$roles[$role]; $r.threads++; $r.user_ms+=$user/10000.0; $r.kernel_ms+=$kernel/10000.0; $r.cpu_ms+=($user+$kernel)/10000.0
      if ($null -ne $cycles) { $r.cycles+=$cycles; $r.cycles_observed_threads++ }
      $tracked+=$user+$kernel
      [ordered]@{ key=$key; tid=$row.Tid; role=$role; description=$row.Description; user_ms=$user/10000.0; kernel_ms=$kernel/10000.0;
        cpu_ms=($user+$kernel)/10000.0; cycles=$cycles; exited_by_end=$row.ExitedAtSample }
    }
  )
  $start=$a.ProcessBefore.User100ns+$a.ProcessBefore.Kernel100ns
  $startAfter=$a.ProcessAfter.User100ns+$a.ProcessAfter.Kernel100ns
  $end=$b.ProcessBefore.User100ns+$b.ProcessBefore.Kernel100ns
  $endAfter=$b.ProcessAfter.User100ns+$b.ProcessAfter.Kernel100ns
  $jobRoles=[ordered]@{ path=0.0; directlook=0.0; other=0.0 }
  $jobPairs=@(foreach ($entry in $b.job_processes) {
    $before=@($a.job_processes | Where-Object { $_.pid -eq $entry.pid -and $_.created_utc -ceq $entry.created_utc -and $_.role -ceq $entry.role })
    if ($before.Count -ne 1) { continue }
    $cpu=$entry.user_ms+$entry.kernel_ms-$before[0].user_ms-$before[0].kernel_ms
    if ($cpu -lt 0) { throw 'Owned process CPU unexpectedly decreased.' }
    $jobRoles[$entry.role]+=$cpu
    [ordered]@{ pid=$entry.pid; created_utc=$entry.created_utc; role=$entry.role; cpu_ms=$cpu }
  })
  $jobDelta=$b.job_cpu_ms-$a.job_cpu_ms
  [ordered]@{
    roles=$roles; ranked_threads=@($stable | Sort-Object -Property { $_.cpu_ms } -Descending)
    observed_thread_cpu_ms=$tracked/10000.0; main_process_cpu_ms=($end-$start)/10000.0
    process_cpu_ms_bracket_min=($end-$startAfter)/10000.0; process_cpu_ms_bracket_max=($endAfter-$start)/10000.0
    untracked_or_clock_residual_ms=($end-$start-$tracked)/10000.0
    job_cpu_ms=$jobDelta; job_matched_roles_cpu_ms=$jobRoles; job_matched_processes=$jobPairs
    non_main_or_clock_residual_ms=$jobDelta-(($end-$start)/10000.0)
    job_untracked_or_clock_residual_ms=$jobDelta-$jobRoles.path-$jobRoles.directlook-$jobRoles.other
    seen_only_start=@($initial.Keys | Where-Object { !$ending.ContainsKey($_) } | Sort-Object)
    seen_only_end=@($ending.Keys | Where-Object { !$initial.ContainsKey($_) } | Sort-Object)
  }
}
Write-Report
try {
  $null = New-Item -ItemType Directory -Path $work,$data
  for ($i=0; $i -lt 10000; $i++) {
    $name='gate{0:D6}.txt' -f $i
    [IO.File]::WriteAllBytes((Join-Path $data $name),[Text.Encoding]::ASCII.GetBytes($name))
  }
  $manifest=@(Get-ChildItem -LiteralPath $data -File | Sort-Object Name | ForEach-Object { '{0}|{1}|{2}' -f $_.Name,$_.Length,(SHA $_.FullName) })
  $hash=[Security.Cryptography.SHA256]::Create()
  try { $report.fixture_sha256 = [BitConverter]::ToString($hash.ComputeHash([Text.Encoding]::UTF8.GetBytes(($manifest -join [char]10)))).Replace('-','').ToLowerInvariant() }
  finally { $hash.Dispose() }
  if ($manifest.Count -ne 10000 -or $report.fixture_sha256 -cne '0980e182c89b9dd46e4157d05d237a0f7ba8bd5f58dfb29280c39b482567e4ed') { throw 'Wrong Details fixture bytes.' }
  $target = $null
  for ($i=0; $i -lt $Pairs; $i++) {
    $profiles=@('index-on')
    if ($IndexDiagnostic) { $profiles = if ($i % 2 -eq 0) { @('index-on','index-off') } else { @('index-off','index-on') } }
    foreach ($profile in $profiles) {
      $current = [ordered]@{ pair=$i+1; profile=$profile; viewport=$null; snapshots=@(); intervals=$null; status='starting' }
      $report.trials += $current
      Write-Report
      $dir = Join-Path $work "$i-$profile"
      $cfg = Join-Path $dir 'config'
      $null = New-Item -ItemType Directory -Force -Path $cfg
      $binary = Join-Path $dir 'Path.exe'; $look = Join-Path $dir 'directlook.exe'
      Copy-Item -LiteralPath $baseline -Destination $binary; Copy-Item -LiteralPath $helper -Destination $look
      if ((SHA $binary) -cne $pathHash -or (SHA $look) -cne $lookHash) { throw 'Wrong staged image before process creation.' }
      $prefs = Join-Path $cfg 'settings.toml'
      (Get-Content -LiteralPath $seed -Raw).TrimEnd() | Set-Content -LiteralPath $prefs -Encoding ascii
      @'
restore_session = false
star_asked = true
starts = 1
adaptive_offered = true
default_view = "details"
default_group = "none"
preview_open = false
'@ | Add-Content -LiteralPath $prefs -Encoding ascii
      'look_system_wide = false' | Set-Content -LiteralPath (Join-Path $cfg 'directlook.toml') -Encoding ascii
      $uniq = [Guid]::NewGuid().ToString('N')
      $vars=@("RUSTYFILES_CONFIG_DIR=$cfg","PATH_CONFIG_DIR=$cfg","RUSTYFILES_INSTANCE=$uniq","RUSTYFILES_LOOK_INSTANCE=$uniq",
        "RUSTYFILES_INDEX=1","RUSTYFILES_INDEX_ROOTS=$data",'RUSTYFILES_NO_DOCK=1','RUSTYFILES_MUTE=1')
      if ($profile -ceq 'index-off') { $vars+= 'RUSTYFILES_NO_INDEX=1' } # exact binary; diagnostic only
      $job=$null; $owned=$null; $h=[IntPtr]::Zero
      try {
        $job=[PathAB+PathJob]::Start($binary,$data,$vars)
        $owned=Get-Process -Id $job.Id
        $ready=[Diagnostics.Stopwatch]::StartNew()
        $verified=$false
        while ($ready.Elapsed.TotalSeconds -lt 15) {
          $found = @([PathAB]::Visible() | Where-Object { [PathAB]::Owner($_) -eq $job.Id -and [PathAB]::Caption($_).Contains('idle-fixture-10000') })
          if ($found.Count -eq 1) {
            $h = $found[0]
            $w = if ($target) { $target.Width } else { 900 }; $q = if ($target) { $target.Height } else { 650 }
            $v = [PathAB]::FitClient($h,$job.Id,$w,$q,2)
            if ($v.Contained() -and $v.Width -ge 840 -and $v.Width -le 924 -and $v.Height -ge 600 -and $v.Height -le 674 -and
                (!$target -or $v.Matches($w,$q,$target.Dpi,2)) -and [PathAB]::Focus($h)) {
              try { if (Ready $h $v) { $verified=$true; break } }
              catch [System.Windows.Automation.ElementNotAvailableException] { }
            }
          }
          Start-Sleep -Milliseconds 50
        }
        if (!$verified) { throw 'Could not verify owned foreground Details with the same two visible rows, viewport and DPI.' }
        if ($owned.Path -ine $binary) { throw 'Wrong owned Path image.' }
        if (!$target) { $target=$v }
        $current.viewport=@{w=$v.Width;h=$v.Height;dpi=$v.Dpi}; $current.status='measuring'
        $clock=[Diagnostics.Stopwatch]::StartNew()
        foreach ($second in 0,60,120) {
          do {
            $ms = [int][Math]::Ceiling($second*1000 - $clock.Elapsed.TotalMilliseconds)
            if ($ms -gt 0) { Start-Sleep -Milliseconds $ms }
          } while ($ms -gt 0)
          # No UI Automation or input while timing: verify only cheap Win32 window identity.
          if ([PathAB]::GetForegroundWindow() -ne $h -or [PathAB]::Owner($h) -ne $job.Id -or ![PathAB]::Caption($h).Contains('idle-fixture-10000')) {
            throw 'The verified Details window lost identity or foreground.'
          }
          $at=$clock.Elapsed.TotalMilliseconds
          if ($at-($second*1000) -gt 500) { throw "Snapshot $second was delayed by over 500ms." }
          $snap=[PathThreadProbe]::Capture($owned,$h)
          $snap | Add-Member -NotePropertyMembers @{at_ms=$at; target_s=$second; job_cpu_ms=$job.CpuMilliseconds(); job_processes=@(Proc-Sample $job $binary $look)}
          $current.snapshots+=$snap
        }
        if (!(Ready $h $v)) { throw 'Details geometry or fixture rows differed at the end.' }
        if (@($current.snapshots[2].job_processes | Where-Object role -eq 'directlook').Count -ne 1) { throw 'Shipped DirectLook companion was not present at the end.' }
        $current.intervals=@{ first_60s=(Thread-Delta $current.snapshots[0] $current.snapshots[1]);
          last_60s=(Thread-Delta $current.snapshots[1] $current.snapshots[2]); complete_120s=(Thread-Delta $current.snapshots[0] $current.snapshots[2]) }
        $current.status='verified'
      } finally {
        if ($owned) { $owned.Dispose() }
        if ($job) {
          if ($h -ne [IntPtr]::Zero) { [void][PathAB]::Close($h,$job.Id) }
          $job.Dispose()
        }
        if ($current.status -ne 'verified') { $current.status='incomplete' }
        Write-Report
      }
    }
  }
} catch {
  $report.failure=$_.Exception.Message
  throw
} finally {
  Write-Report
  if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force }
}
