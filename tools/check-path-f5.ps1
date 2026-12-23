# Windows acceptance for the shipping Path.exe, not an instrumented build.
param([Parameter(Mandatory)][string]$BaselineSetup, [Parameter(Mandatory)][string]$CandidateSetup,
      [Parameter(Mandatory)][string]$Probe, [Parameter(Mandatory)][string]$Report)
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:GITHUB_REPOSITORY -ne 'native-rs/path') { throw 'Disposable hosted runner only' }
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase,System.Windows.Forms
$refs=@([System.Windows.Automation.AutomationElement].Assembly.Location,[System.Windows.Automation.ControlType].Assembly.Location,
        [System.Windows.Rect].Assembly.Location,[Diagnostics.Process].Assembly.Location) | Select-Object -Unique
Add-Type -TypeDefinition (Get-Content -Raw -LiteralPath $Probe) -ReferencedAssemblies $refs
[PathAB]::DpiAware()
$root=Join-Path $env:RUNNER_TEMP ("path-f5-" + [Guid]::NewGuid().ToString('N'))
$big=Join-Path $root 'gate-large'
$small=Join-Path $root 'small-folder'
$empty=Join-Path $root 'empty-folder'
$key='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\native.Path.Rebuilt.Preview_is1'
$null=New-Item -ItemType Directory -Force $big,$small,$empty
if (([IO.DriveInfo]::new([IO.Path]::GetPathRoot($big))).DriveFormat -ne 'NTFS') { throw 'NTFS fixture required' }
[PathAB]::MakeFiles($big,100000)
[IO.File]::WriteAllText((Join-Path $small 'sentinel.txt'),'ok')
# A Cyrillic file, a subfolder and a hidden file share the same directory in all arms.
$null=New-Item -ItemType Directory (Join-Path $big 'z-архив')
[IO.File]::WriteAllText((Join-Path $big 'z-ведомость.txt'),'ok')
$hidden=Join-Path $big 'z-hidden.txt'
[IO.File]::WriteAllText($hidden,'ok')
[IO.File]::SetAttributes($hidden,[IO.FileAttributes]::Hidden)
$expectedCount=100003
$data=[ordered]@{ base_sha=(Get-FileHash $BaselineSetup).Hash; candidate_sha=(Get-FileHash $CandidateSetup).Hash;
    host=(Get-CimInstance Win32_OperatingSystem).Caption; rows=@(); cases=@(); selection_setup=@(); error=$null }
function Save { $data | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $Report -Encoding UTF8 }
function WaitFor([scriptblock]$condition,[string]$failure) {
  $t=[Diagnostics.Stopwatch]::StartNew()
  while($t.Elapsed.TotalSeconds -lt 25) {
    try { $value=& $condition; if ($value) { return $value } }
    catch [System.Windows.Automation.ElementNotAvailableException] { }
    Start-Sleep -Milliseconds 25
  }
  throw $failure
}
function InvokeSetup([string]$exe,[string[]]$arguments) {
  $p=Start-Process -FilePath $exe -ArgumentList $arguments -PassThru
  if (!$p.WaitForExit(90000)) { throw "Setup/uninstall timed out: $exe" }
  if ($p.ExitCode -ne 0) { throw "Setup/uninstall failed with exit $($p.ExitCode): $exe [$arguments]" }
}
function Row([string]$name) { [PathAB]::VisibleRowExact($hwnd,$name+'.txt',$name) }
function HasLabel([string]$name) {
  $u=[System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
  $q=[System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty,$name)
  $null -ne $u.FindFirst([System.Windows.Automation.TreeScope]::Descendants,$q)
}
function HasStatusPrefix([string]$prefix) {
  $tree=[System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
  $names=$tree.FindAll([System.Windows.Automation.TreeScope]::Descendants,[System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object {$_.Current.Name}
  @($names | Where-Object { $_ -and $_.StartsWith($prefix,[StringComparison]::Ordinal) }).Count -gt 0
}
function Go([string]$dir) { [PathAB]::Address($hwnd,$dir); [PathAB]::Enter($hwnd) }
function UpdatedCount {
  if(!(Test-Path -LiteralPath $logFile)) {return 0}
  @(Select-String -LiteralPath $logFile -Pattern "live: update of $expectedCount entries, relisted in").Count
}
try {
  $index=0
  foreach ($arm in @('base','candidate','candidate','base')) {
    $index++
    # The uninstaller intentionally keeps user data. Never make one arm install into
    # the previous arm's preserved settings (or bypass the installer's ownership check).
    $target=Join-Path $root ("owned-install-"+$index)
    if ((Test-Path -LiteralPath $target) -or (Test-Path $key)) { throw 'ABBA arm did not start with a clean install root/registration' }
    $setup=if($arm -eq 'base') {$BaselineSetup} else {$CandidateSetup}
    InvokeSetup $setup @('/silent',('"/DIR={0}"' -f $target))
    $exe=(Resolve-Path -LiteralPath (Join-Path $target 'current/Path.exe')).Path
    $cfg=Join-Path $root ("profile-"+$index)
    $null=New-Item -ItemType Directory $cfg
    @('language = "en"','theme = "light"','backdrop = "solid"','auto_update = false','catch_explorer_windows = false',
      'run_in_background = false','dock_enabled = false','directlook_enabled = false','name_index = false','restore_session = false',
      'quick_setup_closed = true','star_asked = true','starts = 1','adaptive_offered = true','default_view = "details"','default_group = "none"',
      'preview_open = false','show_hidden = false') | Set-Content -LiteralPath (Join-Path $cfg 'settings.toml') -Encoding ascii
    $logFile=Join-Path $cfg 'Path.log'
    $job=$null
    try {
      $job=[PathAB+PathJob]::Start($exe,$small,@("RUSTYFILES_CONFIG_DIR=$cfg","PATH_CONFIG_DIR=$cfg",
        'RUSTYFILES_MULTI_INSTANCE=1','RUSTYFILES_NO_INDEX=1','RUSTYFILES_NO_DOCK=1','RUSTYFILES_TRACE_LIVE=1','RUSTYFILES_MUTE=1','RUST_LOG=info'))
      $hwnd=WaitFor { [PathAB]::Visible() | Where-Object { [PathAB]::Owner($_) -eq $job.Id -and [PathAB]::Caption($_).Contains('small-folder') } | Select-Object -First 1 } 'owned window missing'
      $null=[PathAB]::FitClient($hwnd,$job.Id,900,650,2)
      if (![PathAB]::Focus($hwnd)) {throw 'cannot focus Path'}
      $null=WaitFor { Row 'sentinel' } 'small sentinel missing'
      Go $big
      $null=WaitFor { (Select-String -LiteralPath $logFile -Pattern "live: listed $expectedCount entries" -Quiet) -and (Row 'gate000000-keep') } 'large directory incomplete'
      # Acquire selection before the measured operation, using the filename rather than the
      # full-row center (which can land on a different Details column during initial layout).
      $name='gate000000-keep'
      $stableNamePoint={
        if([PathAB]::GetForegroundWindow() -ne $hwnd -or ![PathAB]::Caption($hwnd).Contains('gate-large')){return}
        $tree=[System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
        $q=[System.Windows.Automation.OrCondition]::new(
          [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty,$name),
          [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty,($name+'.txt')))
        $boxes=@(foreach($rowUI in $tree.FindAll([System.Windows.Automation.TreeScope]::Descendants,$q)){
          $c=$rowUI.Current
          if(($c.ControlType -eq [System.Windows.Automation.ControlType]::ListItem -or $c.ControlType -eq [System.Windows.Automation.ControlType]::DataItem) -and
             $c.IsEnabled -and !$c.IsOffscreen -and !$c.BoundingRectangle.IsEmpty){$c.BoundingRectangle}
        })
        if ($boxes.Count -ne 1){return}
        $b=$boxes[0]
        if ($b.Width -lt 3 -or $b.Height -lt 3){return}
        $p=[PathAB+PT]::new()
        $p.X=[int][Math]::Floor($b.Left+[Math]::Min($b.Width/2,48.0*[PathAB]::GetDpiForWindow($hwnd)/96))
        $p.Y=[int][Math]::Floor($b.Top+$b.Height/2)
        return $p
      }
      $selected=$false
      for($attempt=1;$attempt -le 3 -and !$selected;$attempt++){
        $p=WaitFor {
          $first=& $stableNamePoint
          if($null -ne $first){
            Start-Sleep -Milliseconds 250
            $next=& $stableNamePoint
            if($null -ne $next -and $first.X -eq $next.X -and $first.Y -eq $next.Y){return $next}
          }
        } 'Stable visible filename not found in gate-large'
        $rec=[ordered]@{arm=$arm; block=$index; attempt=$attempt; x=$p.X; y=$p.Y; selected=$false}
        $data.selection_setup+=@($rec)
        [PathAB]::Click($hwnd,$p)
        $setupClock=[Diagnostics.Stopwatch]::StartNew()
        $delay=[Math]::Max(1500,([System.Windows.Forms.SystemInformation]::DoubleClickTime + 250))
        do {
          try {$selected=[PathAB]::ExactRowSelected($hwnd,($name+'.txt'),$name)} catch [System.Windows.Automation.ElementNotAvailableException] {$selected=$false}
          if($selected){break}
          Start-Sleep -Milliseconds 50
        } while($setupClock.ElapsedMilliseconds -lt $delay)
        $rec.selected=$selected
      }
      if(!$selected){throw "Initial selection missing in $arm, block $index; see selection_setup (no F5 sent)"}
      # There is deliberately no re-selection or retry after any F5.
      for($sample=1;$sample -le 10;$sample++){
        $old=UpdatedCount; $process=Get-Process -Id $job.Id
        $bytesBefore=$process.PrivateMemorySize64; $peak=$bytesBefore
        $cpu=$job.CpuMilliseconds(); $clock=[Diagnostics.Stopwatch]::StartNew()
        [PathAB]::F5($hwnd)
        do {
          $process.Refresh();$peak=[Math]::Max($peak,$process.PrivateMemorySize64)
          if((UpdatedCount) -gt $old) { break }
          if($clock.Elapsed.TotalSeconds -ge 20) {throw 'F5 completion missing'}
          Start-Sleep -Milliseconds 10
        } while($true)
        $wall=$clock.Elapsed.TotalMilliseconds; $delta=$job.CpuMilliseconds()-$cpu
        if(![PathAB]::ExactRowSelected($hwnd,'gate000000-keep.txt','gate000000-keep')) {throw 'F5 lost selected filename'}
        $data.rows += [ordered]@{arm=$arm; block=$index; sample=$sample; observed_ms=$wall; job_cpu_ms=$delta;
          private_before=$bytesBefore; sampled_private_peak=$peak; private_growth=($peak-$bytesBefore)}
      }
      # Back-to-back F5s must preserve selection. Immediately start another refresh and navigate on the same tab.
      $rapidBefore=UpdatedCount
      1..5 | ForEach-Object { [PathAB]::F5($hwnd) }
      $null=WaitFor { ((UpdatedCount) -gt $rapidBefore) -and [PathAB]::ExactRowSelected($hwnd,'gate000000-keep.txt','gate000000-keep') } 'rapid refresh lost selection'
      [PathAB]::F5($hwnd); Go $small
      $null=WaitFor { ([PathAB]::Caption($hwnd).Contains('small-folder')) -and (Row 'sentinel') } 'same-tab cancel lost destination'
      Start-Sleep -Milliseconds 600
      if (!(Row 'sentinel') -or (Row 'gate000000-keep')) {throw 'stale rows returned after navigation'}
      # Deny only directory enumeration in this single disposable fixture. Restore its exact ACL in finally.
      $acl=Get-Acl -LiteralPath $small
      $deny=Get-Acl -LiteralPath $small
      $me=[Security.Principal.WindowsIdentity]::GetCurrent().User
      $rule=[Security.AccessControl.FileSystemAccessRule]::new($me,[Security.AccessControl.FileSystemRights]::ListDirectory,[Security.AccessControl.AccessControlType]::Deny)
      $deny.AddAccessRule($rule)
      try {
        Set-Acl -LiteralPath $small -AclObject $deny
        $denied=$false
        try { $null=[IO.Directory]::GetFiles($small) } catch [System.UnauthorizedAccessException] { $denied=$true }
        if(!$denied){throw 'fixture did not deny listing'}
        [PathAB]::F5($hwnd)
        # v0.3.77 paints this message but doesn't expose a named UIA status. In both
        # arms require the old sentinel row to disappear without navigating elsewhere.
        $null=WaitFor { [PathAB]::Caption($hwnd).Contains('small-folder') -and !(Row 'sentinel') } 'denied F5 still showed the old row or left the folder'
        if($arm -eq 'candidate') { $null=WaitFor { HasStatusPrefix "Couldn't open folder:" } 'accessible F5 error did not appear' }
      } finally { Set-Acl -LiteralPath $small -AclObject $acl }
      [PathAB]::F5($hwnd)
      $null=WaitFor { Row 'sentinel' } 'F5 did not recover after restoring folder access'
      Go $empty
      $null=WaitFor { [PathAB]::Caption($hwnd).Contains('empty-folder') -and !(Row 'sentinel') } 'empty folder was not recognized'
      if($arm -eq 'candidate') { $null=WaitFor { HasLabel 'This folder is empty' } 'empty status not exposed' }
      # Both versions must actually complete F5 (not merely show a pre-existing blank viewport).
      # An empty listing takes Navigate's terminal trace in both builds: no retained rows to soft-swap.
      # Establish that initial navigation completed first; then demand a NEW terminal result after F5.
      $null=WaitFor { (Select-String -LiteralPath $logFile -SimpleMatch 'live: listed 0 entries in ' -Quiet) } 'initial empty enumeration was not finished'
      $emptyBefore=@(Select-String -LiteralPath $logFile -SimpleMatch 'live: listed 0 entries in ').Count
      [PathAB]::F5($hwnd)
      $null=WaitFor { (@(Select-String -LiteralPath $logFile -SimpleMatch 'live: listed 0 entries in ').Count -gt $emptyBefore) -and !(Row 'sentinel') } 'empty refresh did not complete cleanly'
      # The current folder may vanish between F5 and the watcher. Either an explicit error here
      # or going back to the known parent is valid; showing stale files or a different location isn't.
      $goneName="deleted-$index"; $gone=Join-Path $root $goneName
      $null=New-Item -ItemType Directory -Path $gone
      [IO.File]::WriteAllText((Join-Path $gone 'delete-me.txt'),'owned fixture')
      Go $gone
      $null=WaitFor { ([PathAB]::Caption($hwnd).Contains($goneName)) -and (Row 'delete-me') } 'deleted-folder fixture not loaded'
      [IO.File]::Delete((Join-Path $gone 'delete-me.txt')); [IO.Directory]::Delete($gone)
      [PathAB]::F5($hwnd)
      $null=WaitFor {
        $cap=[PathAB]::Caption($hwnd)
        $parent=($cap.Contains([IO.Path]::GetFileName($root)) -and [PathAB]::VisibleRowExact($hwnd,'small-folder','small-folder'))
        $errorHere=($cap.Contains($goneName) -and ($arm -eq 'base' -or (HasStatusPrefix "Couldn't open folder:")))
        !(Row 'delete-me') -and ($parent -or $errorHere)
      } 'deleted folder exposed stale rows, lost its parent, or had no error'
      $data.cases += @{arm=$arm; block=$index; passed=@('rapid-F5','same-tab-navigation','denied-listing','restored-access','empty-folder','deleted-folder')};Save
    } finally {
      if($job){$null=$job.StopAndWait(10000);$job.Dispose()}
      InvokeSetup (Join-Path $target 'Uninstall.exe') @('/silent')
      $null=WaitFor { !(Test-Path $key) -and !(Test-Path -LiteralPath $exe) } 'previous install registration/payload survived uninstall'
    }
  }
  if($data.rows.Count -ne 40 -or $data.cases.Count -ne 4){throw 'incomplete A/B sequence'}
  foreach($label in 'base','candidate') {
    $rows=@($data.rows | Where-Object { $_.arm -eq $label }); if($rows.Count -ne 20){throw 'incomplete benchmark arm'}
    foreach($metric in 'observed_ms','job_cpu_ms','private_before','sampled_private_peak','private_growth') {
      $sorted=@($rows | ForEach-Object { [double]$_[$metric] } | Sort-Object)
      $median=($sorted[9]+$sorted[10])/2; $p95=$sorted[18]
      Write-Host ("F5 AB {0} {1}: n=20 p50={2:F2} p95={3:F2}" -f $label,$metric,$median,$p95)
    }
  }
} catch { $data.error=$_.Exception.Message; throw } finally { Save }
