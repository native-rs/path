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
$target=Join-Path $root 'owned-install'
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
    host=(Get-CimInstance Win32_OperatingSystem).Caption; rows=@(); cases=@(); error=$null }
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
  if (!$p.WaitForExit(90000) -or $p.ExitCode -ne 0) { throw "Setup/uninstall failed: $exe" }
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
      [PathAB]::Click($hwnd,(Row 'gate000000-keep'))
      $null=WaitFor { [PathAB]::ExactRowSelected($hwnd,'gate000000-keep.txt','gate000000-keep') } 'selection missing'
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
      $emptyBefore=@(Select-String -LiteralPath $logFile -SimpleMatch 'live: update of 0 entries, relisted in').Count
      [PathAB]::F5($hwnd)
      $null=WaitFor { (@(Select-String -LiteralPath $logFile -SimpleMatch 'live: update of 0 entries, relisted in').Count -gt $emptyBefore) -and !(Row 'sentinel') } 'empty refresh did not complete cleanly'
      $data.cases += @{arm=$arm; block=$index; passed=@('rapid-F5','same-tab-navigation','denied-listing','restored-access','empty-folder')};Save
    } finally { if($job){$null=$job.StopAndWait(10000);$job.Dispose()}; InvokeSetup (Join-Path $target 'Uninstall.exe') @('/silent') }
  }
  if($data.rows.Count -ne 40 -or $data.cases.Count -ne 4){throw 'incomplete A/B sequence'}
} catch { $data.error=$_.Exception.Message; throw } finally { Save }
