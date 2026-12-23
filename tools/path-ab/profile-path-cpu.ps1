param(
 [Parameter(Mandatory)][string]$PathExe,
 [Parameter(Mandatory)][string]$Seed,
 [Parameter(Mandatory)][string]$ExpectedBinarySha256,
 [Parameter(Mandatory)][string]$ExpectedLookSha256,
 [Parameter(Mandatory)][string]$ExpectedSeedSha256,
 [Parameter(Mandatory)][ValidateSet('look','quick','index','click','stacks','quick-cache')][string]$Mode,
 [Parameter(Mandatory)][string]$Result
)
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
if($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
   $env:GITHUB_REPOSITORY -cne 'native-rs/path' -or
   $env:GITHUB_REF -cne 'refs/heads/qa/path-078-cpu-stacks-cache'){throw 'Disposable hosted Windows desktop only'}
$binary=(Resolve-Path $PathExe).Path
$lookExe=Join-Path (Split-Path -Parent $binary) 'directlook.exe'
if((Get-FileHash $binary).Hash -ine $ExpectedBinarySha256 -or
   (Get-FileHash $lookExe).Hash -ine $ExpectedLookSha256 -or
   (Get-FileHash $Seed).Hash -ine $ExpectedSeedSha256 -or
   (Get-Item $binary).VersionInfo.ProductVersion -cne '0.3.78'){throw 'Wrong installed product payload'}
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase
$refs=@([System.Windows.Automation.AutomationElement].Assembly.Location,[System.Windows.Automation.ControlType].Assembly.Location,[System.Windows.Rect].Assembly.Location,[Diagnostics.Process].Assembly.Location)|Select-Object -Unique
Add-Type -TypeDefinition (Get-Content -Raw (Join-Path $PSScriptRoot 'PathAB.cs')) -ReferencedAssemblies $refs
Add-Type -TypeDefinition (Get-Content -Raw (Join-Path $PSScriptRoot 'PathCpuTrace.cs'))
[PathAB]::DpiAware()
$drive=[IO.DriveInfo]::new([IO.Path]::GetPathRoot($env:RUNNER_TEMP))
if($drive.DriveFormat -ne 'NTFS' -or $drive.DriveType -ne 'Fixed'){throw 'Expected local NTFS'}
$root=(New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP ('cpu-'+$Mode+'-'+[Guid]::NewGuid().ToString('N')))).FullName
$folder=(New-Item -ItemType Directory (Join-Path $root 'ab-10000')).FullName
for($i=0;$i -lt 10000;$i++){ $name='gate{0:D6}.txt' -f $i; [IO.File]::WriteAllBytes((Join-Path $folder $name),[Text.Encoding]::ASCII.GetBytes($name)) }
function Fixture {
 $entries=@(Get-ChildItem -LiteralPath $folder -File|Sort-Object Name|ForEach-Object {'{0}|{1}|{2}' -f $_.Name,$_.Length,(Get-FileHash -LiteralPath $_.FullName).Hash.ToLowerInvariant()})
 $sha=[Security.Cryptography.SHA256]::Create()
 try{return [BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes(($entries -join [char]10)))).Replace('-','').ToLowerInvariant()}finally{$sha.Dispose()}
}
$expected='0980e182c89b9dd46e4157d05d237a0f7ba8bd5f58dfb29280c39b482567e4ed'
if((Fixture) -cne $expected){throw 'Fixture does not match prior A/B'}
$resultPath=[IO.Path]::GetFullPath($Result)
$os=Get-CimInstance Win32_OperatingSystem
$log=[ordered]@{
  status='running'; mode=$Mode; os=$os.Caption; build=$os.BuildNumber; cpu=@(Get-CimInstance Win32_Processor|ForEach-Object Name)
  setup_sha256='a79ec1761f24dcf6ffd45fe1cec8443ea3f485e6cba9e86267785ab2ecd76a60'
  path_sha256=$ExpectedBinarySha256; look_sha256=$ExpectedLookSha256; seed_sha256=$ExpectedSeedSha256
  fixture_sha256=$expected; expected_rows=10000; trials=@()
  notes='Isolated released Path; settings switches are attribution diagnostics, not proposed product defaults. Tree CPU includes exited threads; per-thread snapshots may miss short-lived threads. CPU cycle counters are separate from milliseconds. No ETW data unless explicitly captured. Click mode contrasts immediate and delayed first selection, no keyboard interactions during idle.'
}
function Persist {$log|ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $resultPath -Encoding UTF8}
function Wait-Proof([scriptblock]$p,[string]$message,[int]$seconds=8){
 $end=[DateTime]::UtcNow.AddSeconds($seconds)
 do{
   try{$v=&$p;if($v -is [IntPtr]){if($v -ne [IntPtr]::Zero){return $v}}elseif($v){return $v}}catch [System.Windows.Automation.ElementNotAvailableException]{}
   Start-Sleep -Milliseconds 20
 }while([DateTime]::UtcNow -lt $end)
 throw $message
}
function Owned-Window($job){
 $windows=@([PathAB]::Visible()|Where-Object{[PathAB]::Owner($_) -eq $job.Id -and [PathAB]::Caption($_).Contains('ab-10000')})
 if($windows.Count -eq 1){return $windows[0]}
 return [IntPtr]::Zero
}
function Ready($h,$view){
 if([PathAB]::GetForegroundWindow() -ne $h -or ![PathAB]::HasClientSize($h,$view.Width,$view.Height,$view.Dpi,0)){return $false}
 $a=[PathAB]::VisibleRow($h,'gate000000'); $b=[PathAB]::VisibleRow($h,'gate000001')
 return ($a -and $b -and $b.Y -gt $a.Y -and ($b.Y-$a.Y) -le 44*$view.Dpi/96 -and [Math]::Abs($a.X-$b.X) -le 18)
}
function Snapshot($job,$clock,[string]$when){
 $begin=$clock.Elapsed.TotalMilliseconds
 $total=$job.CpuMilliseconds()
 $procs=@([PathCpuTrace]::Sample($job.Pids(),$binary,$lookExe))
 $end=$clock.Elapsed.TotalMilliseconds
 [ordered]@{at_ms=$begin; observe_ms=$end-$begin; when=$when; tree_cpu_ms=$total; procs=$procs}
}
function Wait-Until($clock,[double]$target){
 $left=$target-$clock.Elapsed.TotalMilliseconds
 if($left -gt 0){Start-Sleep -Milliseconds ([int]$left)}
}
function Configure([string]$label,[bool]$lookOn,[bool]$quickOn,[bool]$indexOn){
 $cfg=(New-Item -ItemType Directory -Path (Join-Path $root ('cfg-'+$label))).FullName
 $path=Join-Path $cfg 'settings.toml'
 (Get-Content $Seed -Raw).TrimEnd()|Set-Content -LiteralPath $path -Encoding ASCII
 @"
restore_session = false
star_asked = true
starts = 1
adaptive_offered = true
default_view = "details"
default_group = "none"
preview_open = false
directlook_enabled = $($lookOn.ToString().ToLowerInvariant())
quick_search = $($quickOn.ToString().ToLowerInvariant())
name_index = $($indexOn.ToString().ToLowerInvariant())
"@ | Add-Content -LiteralPath $path -Encoding ASCII
 return $cfg
}
function Run-Trial([string]$label,[bool]$lookOn,[bool]$quickOn,[bool]$quickOwner,[bool]$indexOn,[int]$duration,[int]$clickAt,[bool]$measure=$true,[bool]$recordStacks=$false,[string]$reuseCfg=''){
 $job=$null; $h=[IntPtr]::Zero; $tracing=$false; $xperf=$null; $clock=[Diagnostics.Stopwatch]::StartNew();$buffer=$null
 $cfg=if($reuseCfg){(Resolve-Path $reuseCfg).Path}else{Configure $label $lookOn $quickOn $indexOn}
 $cache=Join-Path $cfg 'settings-catalogue.tsv'
 $cacheBefore=if(Test-Path $cache){(Get-FileHash $cache).Hash}else{$null}
 $instance=(Split-Path -Leaf $cfg)+'-'+[Guid]::NewGuid().ToString('N')
 $vars=@("PATH_CONFIG_DIR=$cfg","RUSTYFILES_CONFIG_DIR=$cfg","RUSTYFILES_INSTANCE=$instance","RUSTYFILES_LOOK_INSTANCE=$instance",
     'RUSTYFILES_INDEX=1',"RUSTYFILES_INDEX_ROOTS=$folder",'RUSTYFILES_NO_DOCK=1','RUSTYFILES_MUTE=1')
 if($quickOwner){$vars+= 'RUSTYFILES_QUICK_HOTKEY=1'}
 $r=[ordered]@{label=$label; directlook=$lookOn; quick_enabled=$quickOn; quick_owner=$quickOwner; index=$indexOn; duration_ready_s=$duration; click_at_s=$clickAt;
     process_started_ms=$null; ready_ms=$null; click=$null; samples=@(); cache_before_sha256=$cacheBefore; cache_after_sha256=$null; cache_after_bytes=$null; stack_status='not-requested'; status='running'}
 try {
   if($recordStacks){
     $r.stack_status='xperf unavailable; process and thread counters only'
     $tool=Get-Command xperf.exe -ErrorAction SilentlyContinue
     if($tool){$xperf=$tool.Source}
     else {
       $p=Join-Path ([Environment]::GetEnvironmentVariable('ProgramFiles(x86)')) 'Windows Kits\10\Windows Performance Toolkit\xperf.exe'
       if(Test-Path $p){$xperf=$p}
     }
     if($xperf){
       $raw=Join-Path $root "$label-raw.etl";$merged=Join-Path $root "$label-merged.etl"
       $active=(& $xperf -loggers 2>&1|Out-String)
       if($LASTEXITCODE -eq 0 -and $active -notmatch 'NT Kernel Logger'){
         $null=& $xperf -on PROC_THREAD+LOADER+PROFILE -stackwalk Profile -BufferSize 256 -MinBuffers 64 -MaxBuffers 128 -f $raw 2>&1
         if($LASTEXITCODE -eq 0){$tracing=$true;$r.stack_status='capturing sampled CPU stacks'}
         else{$r.stack_status="xperf start failed ($LASTEXITCODE)"}
       }else{$r.stack_status='kernel tracing session may already exist; do not interfere'}
     }
   }
   $clock.Restart()
   $job=[PathAB+PathJob]::Start($binary,$folder,$vars)
   $r.process_started_ms=$clock.Elapsed.TotalMilliseconds
   $h=Wait-Proof {Owned-Window $job} 'Path did not open the fixture window'
   $view=[PathAB]::FitClient($h,$job.Id,900,650,4)
   if(!$view.Matches(900,650,96,0)){throw "No exact 900x650 client at 96dpi"}
   $null=Wait-Proof {[PathAB]::Focus($h)} 'Path window not foreground'
   $null=Wait-Proof {Ready $h $view} 'First two actual fixture rows are not visible'
   $r.ready_ms=$clock.Elapsed.TotalMilliseconds
   $r['ui_tid']=[PathAB]::WindowThread($h)
   [PathAB]::SetCursorPos(4,4)|Out-Null
   $nameHit=$null
   if($clickAt -ge 0){
     if([PathAB]::IsFileSelected($h,2)){throw 'Target file was already selected'}
     $nameHit=[PathAB]::NameHit($h,2)
     if(!$nameHit){throw 'Exact filename click point unavailable'}
   }
   $buffer=[System.Collections.Generic.List[object]]::new()
   $buffer.Add((Snapshot $job $clock 'ready'))
   $milestone=$r.ready_ms+$duration*1000
   $targetClick=if($clickAt -ge 0){$r.ready_ms+1000*$clickAt}else{[double]::PositiveInfinity}
   $clicked=$false
   while($clock.Elapsed.TotalMilliseconds -lt $milestone){
     if(!$clicked -and $clock.Elapsed.TotalMilliseconds -ge $targetClick){
       $before=Snapshot $job $clock 'click-before'
       $buffer.Add($before)
       $clickClock=[Diagnostics.Stopwatch]::StartNew()
       [PathAB]::Click($h,$nameHit)
       $null=Wait-Proof {[PathAB]::IsFileSelected($h,2)} 'File was not selected after an actual click' 5
       $clickClock.Stop()
       $after=Snapshot $job $clock 'click-after'
       $buffer.Add($after)
       $r.click=[ordered]@{at_ms=$before.at_ms; observed_ms=$clickClock.Elapsed.TotalMilliseconds; exact_selected='gate000002.txt'; cpu_boundary_delta_ms=$after.tree_cpu_ms-$before.tree_cpu_ms; before_ms=$before.at_ms; after_ms=$after.at_ms}
       [PathAB]::SetCursorPos(4,4)|Out-Null
       $clicked=$true
     }
     $now=$clock.Elapsed.TotalMilliseconds
     $age=$now-$r.process_started_ms
     $readyAge=$now-$r.ready_ms
     $interval=if($readyAge -le 2500 -or ($age -ge 7200 -and $age -le 12500) -or ($clickAt -ge 0 -and [Math]::Abs($now-$targetClick) -lt 2500)){100}else{1000}
     $buffer.Add((Snapshot $job $clock 'sample'))
     Wait-Until $clock ([Math]::Min($milestone,$now+$interval))
   }
   $buffer.Add((Snapshot $job $clock 'end'))
   $r.samples=$buffer.ToArray()
   if($clickAt -ge 0 -and !$clicked){throw 'First click was not exercised'}
   if($lookOn -ne [bool](@($r.samples|ForEach-Object {$_.procs}|Where-Object image -ieq 'directlook.exe').Count)){throw 'DirectLook setting did not produce the expected owned process'}
   $quickThreads=@($r.samples|ForEach-Object{$_.procs}|ForEach-Object{$_.threads}|Where-Object name -eq 'quick-search-warm')
   $r.quick_warm_thread_seen=($quickThreads.Count -gt 0)
   if($quickOwner -and ($quickOn -ne $r.quick_warm_thread_seen)){throw 'Quick Search warm-up thread did not match explicit toggle'}
   if(!(Ready $h $view)){throw 'Fixture window lost exact viewport during the attribution trial'}
   if(Test-Path $cache){$r.cache_after_sha256=(Get-FileHash $cache).Hash;$r.cache_after_bytes=(Get-Item $cache).Length}
   if($Mode -eq 'quick-cache' -and $measure){
     if(!$r.cache_after_sha256){throw 'Cold catalogue did not persist a checked cache file'}
     if($reuseCfg -and $r.cache_after_sha256 -cne $cacheBefore){throw 'Warm restart did not retain the exact populated catalogue'}
   }
   $r.status='complete'
 } catch {$r.status='failed';$r['error']=$_.Exception.Message;throw}
 finally{
   if($buffer){$r.samples=$buffer.ToArray()}
   if($tracing){
     $null=& $xperf -d $merged 2>&1
     if($LASTEXITCODE -eq 0 -and (Test-Path $merged)){
       $ids=@($r.samples|ForEach-Object{$_.procs}|ForEach-Object{$_.pid}|Sort-Object -Unique)
       if($ids.Count){
         # Export both actual trace intervals with Microsoft public OS symbol decoding.
         # Rust release PDBs are not supplied, don't pretend they resolve.
         $env:_NT_SYMBOL_PATH="srv*$root\symbols*https://msdl.microsoft.com/download/symbols"
         $stages=@(@('startup','0s','4s'),@('quick-window','5s','15s'),@('steady','20s','58s'))
         $exported=@()
         foreach($span in $stages){
           $out=Join-Path ([IO.Path]::GetDirectoryName($resultPath)) "cpu-stacks-$label-$($span[0]).txt"
           $null=& $xperf -i $merged -o $out -symbols -a stack -pid $ids -event '.*Profile.*' -range $span[1] $span[2] -butterfly 2 2>&1
           if($LASTEXITCODE -eq 0 -and (Test-Path $out) -and (Get-Item $out).Length -gt 0){$exported+= $span[0]}
           elseif(Test-Path $out){Remove-Item -LiteralPath $out -Force}
         }
         $r.stack_status="Filtered stack reports; OS symbol decoding requested, Rust PDBs unavailable. Exported stages: $($exported -join ',')"

       }else{$r.stack_status='no owned PID sample; no stack evidence exported'}
     }else{$r.stack_status="xperf finalize failed ($LASTEXITCODE)"}
   }
   if($job){
     if($h -ne [IntPtr]::Zero -and [PathAB]::IsWindow($h) -and [PathAB]::Owner($h) -eq $job.Id){[PathAB]::Close($h,$job.Id)|Out-Null}
     $job.Dispose()
   }
   if($measure){$log.trials+= $r;Persist}
   Write-Host "$label status=$($r.status), ready=$($r.ready_ms), click=$($r.click), stack=$($r.stack_status)"
   Start-Sleep -Milliseconds 400
 }
}
try {
 Persist
 Run-Trial 'warmup' $true $true $false $true 4 -1 $false
 switch($Mode){
   'look'{
     foreach($case in @('A1','B1','B2','A2','A3','B3')){
       $on=$case.StartsWith('A')
       Run-Trial $case $on $true $false $true 76 -1
     }
   }
   'quick'{
     foreach($case in @('A1','B1','B2','A2','A3','B3')){
       $on=$case.StartsWith('A')
       Run-Trial $case $true $on $true $true 64 -1
     }
   }
   'index'{
     foreach($case in @('A1','B1','B2','A2','A3','B3')){
       $on=$case.StartsWith('A')
       Run-Trial $case $true $true $false $on 95 -1
     }
   }
   'click'{
     for($i=1;$i -le 6;$i++){
       $order=if($i%2 -eq 1){@('early','delayed')}else{@('delayed','early')}
       foreach($p in $order){
         $delay=if($p -eq 'early'){0}else{12}
         Run-Trial "$p$i" $true $true $false $true 17 $delay
       }
     }
   }
   'quick-cache'{
     for($i=1;$i -le 3;$i++){
       Run-Trial "cold$i" $true $true $true $true 24 -1
       Run-Trial "warm$i" $true $true $true $true 24 -1 $true $false (Join-Path $root "cfg-cold$i")
     }
   }
   'stacks'{
     Run-Trial 'quick-suppressed' $true $true $false $true 68 0 $true $true
     Run-Trial 'quick-owner' $true $true $true $true 68 0 $true $true
   }
 }
 if((Fixture) -cne $expected){throw 'Read-only fixture changed'}
 $log.status='complete'
} catch {$log.status='failed';$log['error']=$_.Exception.Message;throw}
finally{Persist}
