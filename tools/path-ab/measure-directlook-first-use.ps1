param(
 [Parameter(Mandatory)][string]$PathExe,[Parameter(Mandatory)][string]$Seed,
 [Parameter(Mandatory)][string]$ExpectedBinarySha256,[Parameter(Mandatory)][string]$ExpectedLookSha256,
 [Parameter(Mandatory)][string]$ExpectedSeedSha256,[Parameter(Mandatory)][string]$Result
)
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
if($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:GITHUB_REPOSITORY -cne 'native-rs/path' -or
   $env:GITHUB_REF -cne 'refs/heads/qa/path-078-directlook-first-use'){throw 'Disposable hosted Windows desktop only'}
$binary=(Resolve-Path $PathExe).Path
$lookExe=Join-Path (Split-Path -Parent $binary) 'directlook.exe'
if((Get-FileHash $binary).Hash -ine $ExpectedBinarySha256 -or (Get-FileHash $lookExe).Hash -ine $ExpectedLookSha256 -or
   (Get-FileHash $Seed).Hash -ine $ExpectedSeedSha256){throw 'Wrong installed release payload'}
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase,System.Drawing
$refs=@([System.Windows.Automation.AutomationElement].Assembly.Location,[System.Windows.Automation.ControlType].Assembly.Location,[System.Windows.Rect].Assembly.Location,[Diagnostics.Process].Assembly.Location)|Select-Object -Unique
Add-Type -TypeDefinition (Get-Content -Raw (Join-Path $PSScriptRoot 'PathAB.cs')) -ReferencedAssemblies $refs
Add-Type -TypeDefinition (Get-Content -Raw (Join-Path $PSScriptRoot 'PathCpuTrace.cs'))
Add-Type -TypeDefinition (Get-Content -Raw (Join-Path $PSScriptRoot 'PreviewContentProof.cs')) -ReferencedAssemblies @([Drawing.Bitmap].Assembly.Location)
[PathAB]::DpiAware()
$root=(New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP ('preview-'+[Guid]::NewGuid().ToString('N')))).FullName
$folder=(New-Item -ItemType Directory (Join-Path $root 'ab-preview')).FullName
[IO.File]::WriteAllText((Join-Path $folder 'gate000000.txt'),'fixture anchor')
[IO.File]::WriteAllText((Join-Path $folder 'gate000001.txt'),'fixture anchor 2')
$file=Join-Path $folder 'gate000002.png'
[PreviewContentProof]::Fixture($file)
$fixture=(Get-FileHash $file).Hash
$os=Get-CimInstance Win32_OperatingSystem
$resultPath=[IO.Path]::GetFullPath($Result)
$log=[ordered]@{status='running';os=$os.Caption;build=$os.BuildNumber;cpu=@(Get-CimInstance Win32_Processor|ForEach-Object Name);
  path_sha256=$ExpectedBinarySha256;directlook_sha256=$ExpectedLookSha256;image_sha256=$fixture
  mode='Actual .78 Path-only DirectLook; both warmed initially. Cold branch gracefully quits only the named owned helper; lower-bound restart cost with OS file cache already warm. Each actual Path Space must display four known fixture quadrants and close/reopen normally.';samples=@()}
function Persist{$log|ConvertTo-Json -Depth 9|Set-Content -LiteralPath $resultPath -Encoding UTF8}
function Wait-Proof([scriptblock]$p,[string]$why,[int]$seconds=8){
 $end=[DateTime]::UtcNow.AddSeconds($seconds)
 do {try{$v=&$p;if($v -is [IntPtr]){if($v -ne [IntPtr]::Zero){return $v}}elseif($v){return $v}}catch [System.Windows.Automation.ElementNotAvailableException]{}
   Start-Sleep -Milliseconds 12
 }while([DateTime]::UtcNow -lt $end)
 throw $why
}
function Tree($job){@([PathCpuTrace]::Sample($job.Pids(),$binary,$lookExe))}
function Helper($job){@(Tree $job | Where-Object image -ieq 'directlook.exe')}
function PreviewWindow($job){
 $ids=@($job.Pids()|Where-Object {$_ -ne $job.Id})
 foreach($h in [PathAB]::Visible()){
   if([PathAB]::Owner($h) -in $ids -and [PathAB]::Caption($h).Contains('gate000002.png')){return $h}
 }
 return [IntPtr]::Zero
}
function ReadyPreview($job){
 $h=PreviewWindow $job
 if($h -eq [IntPtr]::Zero){return $null}
 $colors=[PreviewContentProof]::Check($h)
 if(!$colors){return $null}
 return [pscustomobject]@{hwnd=$h;pid=[PathAB]::Owner($h);quadrants=@($colors)}
}
function OpenPreview($job,$h){
 if(!(Wait-Proof {[PathAB]::Focus($h)} 'Path not foreground') -or ![PathAB]::IsFileSelected($h,2)){throw 'Exact PNG selection lost before Space'}
 $before=$job.CpuMilliseconds();$timer=[Diagnostics.Stopwatch]::StartNew()
 [PathAB]::Space($h)
 $proof=Wait-Proof {ReadyPreview $job} 'DirectLook never showed the actual four image quadrants' 10
 $timer.Stop()
 return [pscustomobject]@{observed_ms=$timer.Elapsed.TotalMilliseconds;cpu_ms=$job.CpuMilliseconds()-$before;hwnd=$proof.hwnd;pid=$proof.pid;colors=$proof.quadrants}
}
function ClosePreview($job,$h){
 $null=Wait-Proof {[PathAB]::Focus($h)} 'Preview not foreground before Escape'
 [PathAB]::Escape($h)
 $null=Wait-Proof {!(PreviewWindow $job).ToInt64()} 'Escape did not close the identified preview'
}
function Trial([string]$label,[bool]$cold,[bool]$measure){
 $job=$null
 $cfg=(New-Item -ItemType Directory (Join-Path $root ('cfg-'+$label))).FullName
 (Get-Content $Seed -Raw).TrimEnd()|Set-Content (Join-Path $cfg 'settings.toml') -Encoding ASCII
 @'
restore_session = false
star_asked = true
starts = 1
adaptive_offered = true
default_view = "details"
default_group = "none"
preview_open = false
directlook_enabled = true
quick_search = false
name_index = false
'@|Add-Content (Join-Path $cfg 'settings.toml') -Encoding ASCII
 @'
look_system_wide = false
look_topmost_settled = true
look_topmost = false
'@|Set-Content (Join-Path $cfg 'directlook.toml') -Encoding ASCII
 $instance='preview-'+[Guid]::NewGuid().ToString('N')
 $vars=@("PATH_CONFIG_DIR=$cfg","RUSTYFILES_CONFIG_DIR=$cfg","RUSTYFILES_INSTANCE=$instance","RUSTYFILES_LOOK_INSTANCE=$instance",
     'RUSTYFILES_NO_INDEX=1','RUSTYFILES_NO_DOCK=1','RUSTYFILES_MUTE=1')
 $r=[ordered]@{label=$label;cold_restart=$cold;status='running'}
 try {
   $job=[PathAB+PathJob]::Start($binary,$folder,$vars)
   $h=Wait-Proof { [PathAB]::Visible()|Where-Object{[PathAB]::Owner($_) -eq $job.Id -and [PathAB]::Caption($_).Contains('ab-preview')}|Select-Object -First 1 } 'Exact Path preview-fixture window missing'
   $v=[PathAB]::FitClient($h,$job.Id,900,650,4)
   if(!$v.Matches(900,650,96,0)){throw 'Unmatched normal Path viewport'}
   $null=Wait-Proof {[PathAB]::Focus($h) -and [PathAB]::VisibleRow($h,'gate000000')} 'Path first visible row not proved'
   $p=Wait-Proof {[PathAB]::NameHit($h,2)} 'PNG filename not hittable in Path'
   [PathAB]::Click($h,$p)
   $null=Wait-Proof {[PathAB]::IsFileSelected($h,2)} 'Exact PNG click selection failed'
   Start-Sleep -Seconds 3
   $helper=@(Helper $job)
   if($helper.Count -ne 1 -or (PreviewWindow $job).ToInt64() -ne 0){throw 'Expected one warmed background DirectLook, no visible preview'}
   $r.initial_helper_pid=$helper[0].pid
   if($cold){
     $info=New-Object Diagnostics.ProcessStartInfo
     $info.FileName=$lookExe
     $info.UseShellExecute=$false
     $info.Arguments='--msg "'+[char]1+'dl:quit"'
     foreach($var in $vars){$parts=$var.Split('=',2);$info.EnvironmentVariables[$parts[0]]=$parts[1]}
     $sender=[Diagnostics.Process]::Start($info)
     try{if(!$sender.WaitForExit(6000) -or $sender.ExitCode){throw 'Own named DirectLook IPC Quit not delivered'}}finally{$sender.Dispose()}
     $null=Wait-Proof {@(Helper $job).Count -eq 0} 'Owned background helper did not exit after its native Quit message'
   }
   Start-Sleep -Milliseconds 800
   $n=@(Helper $job).Count
   if(($cold -and $n -ne 0) -or (!$cold -and $n -ne 1)){throw 'Warm/cold condition not proven at actual Space'}
   $tree=@(Tree $job)
   $r.before_private_mib=($tree.private_bytes|Measure-Object -Sum).Sum/1MB
   $r.before_working_set_mib=($tree.working_set_bytes|Measure-Object -Sum).Sum/1MB
   $one=OpenPreview $job $h
   if($cold -and $one.pid -eq $r.initial_helper_pid){throw 'Cold preview reused the previous helper PID'}
   if(!$cold -and $one.pid -ne $r.initial_helper_pid){throw 'Warm preview did not reuse the background helper'}
   $r.first=$one
   ClosePreview $job $one.hwnd
   $null=Wait-Proof {[PathAB]::Focus($h) -and [PathAB]::IsFileSelected($h,2)} 'Path selection lost after closing preview'
   $two=OpenPreview $job $h
   $r.reopened=$two
   ClosePreview $job $two.hwnd
   $r.status='complete'
 } catch {$r.status='failed';$r['error']=$_.Exception.Message;throw}
 finally{
   if($job){$job.Dispose()}
   if($measure){$log.samples+=$r;Persist}
   Write-Host "$label $($r.status)"
   Start-Sleep -Milliseconds 350
 }
}
try {
 Persist
 Trial 'warmup' $false $false
 for($i=1;$i -le 6;$i++){
   $order=if($i%2 -eq 1){@('warm','cold')}else{@('cold','warm')}
   foreach($p in $order){Trial "$p$i" ($p -eq 'cold') $true}
 }
 if((Get-FileHash $file).Hash -cne $fixture){throw 'Read-only image fixture changed'}
 $log.status='complete'
} catch {$log.status='failed';$log['error']=$_.Exception.Message;throw}
finally{Persist}
