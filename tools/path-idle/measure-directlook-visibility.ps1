param(
  [Parameter(Mandatory)][string]$BaselinePath,
  [string]$CandidatePath,
  [Parameter(Mandatory)][string]$CandidateHelper,
  [Parameter(Mandatory)][ValidatePattern('^[0-9a-fA-F]{64}$')][string]$CandidateHelperSha256,
  [Parameter(Mandatory)][ValidatePattern('^[0-9a-fA-F]{40}$')][string]$CandidateHelperCommit,
  [switch]$NoTransition,
  [switch]$DetailWitness,
  [ValidatePattern('^[0-9a-fA-F]{64}$')][string]$CandidateSha256,
  [ValidatePattern('^[0-9a-fA-F]{40}$')][string]$CandidateCommit,
  [Parameter(Mandatory)][string]$ProbeSource,
  [Parameter(Mandatory)][string]$Result,
  [ValidateRange(2,6)][int]$Pairs = 2,
  [ValidateRange(10,15)][int]$IdleSeconds = 10
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
  throw 'Use only a disposable GitHub-hosted desktop.'
}
$resultPath = [IO.Path]::GetFullPath($Result)
if (Test-Path -LiteralPath $resultPath) { throw 'Refusing to overwrite an existing report' }
$phase = 'preflight'
trap {
  $failure = $_
  if (!(Test-Path -LiteralPath $resultPath)) {
    @{ stage=$phase; utc=[DateTime]::UtcNow.ToString('o'); failure=$failure.Exception.Message; stack=$failure.ScriptStackTrace } |
      ConvertTo-Json | Set-Content -LiteralPath $resultPath -Encoding UTF8
  }
  Write-Error -ErrorRecord $failure -ErrorAction Continue
  exit 1
}
$osInfo = Get-CimInstance Win32_OperatingSystem
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -and ($osInfo.ProductType -ne 1 -or [int]$osInfo.BuildNumber -lt 22000)) {
  throw 'An explicit local test must be a disposable Windows 11 client.'
}
$baseline = (Resolve-Path -LiteralPath $BaselinePath).Path
$candidate = $null
if (!$CandidatePath -or !$CandidateSha256 -or $CandidateCommit -ne 'd08be69346abf33da4c3525fe5303c529be97f1a') {
  throw 'Supply the d08be693 lazy Path executable and its approved hash.'
}
$candidate = (Resolve-Path -LiteralPath $CandidatePath).Path
$newHelper = (Resolve-Path -LiteralPath $CandidateHelper).Path
$baselineSha = '42661e5bc0bfaa05b90c18f58ef93b41b312de093494b45d56b16c1e8a1f4c34'
$companionSha = '4867db258633854cc955c2ce36ca388ebfb0fafdccf6423d83f2aaaec73b9dd3'
$seedSha = '866eb1b4f8a380a00becf9226fab2db869dfdc72973168dede08124ddde762d9'
$helper = Join-Path (Split-Path -Parent $baseline) 'directlook.exe'
$seed = Join-Path (Split-Path -Parent $baseline) 'release-settings.toml'
function SHA([string]$File) { (Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash.ToLowerInvariant() }
if ((SHA $baseline) -ne $baselineSha -or (SHA $helper) -ne $companionSha -or (SHA $seed) -ne $seedSha) {
  throw 'Baseline must be the exact verified Path 0.3.72 payload and seed; never start its Setup.'
}
if ($candidate -and ((SHA $candidate) -ne $CandidateSha256 -or (SHA $candidate) -eq $baselineSha)) {
  throw 'The separately built candidate must match its expected hash and differ from the baseline.'
}
if ($CandidateSha256 -ne 'f1672a9ff0875bfe96420e276304fd6e2f4bd955ad6b5acec212d68aedac8da5') {
  throw 'Use the exact lazy executable from run 49602902665, not a local replacement.'
}
if ((SHA $newHelper) -ne $CandidateHelperSha256 -or $CandidateHelperSha256 -eq $companionSha) {
  throw 'The new DirectLook helper must match its verified distinct digest.'
}
if ((SHA $ProbeSource) -ne '0fcebb2b288b8a46eb1fb7fa627926e9b371061cb06e27462bc32e590151f9b7') {
  throw 'Use the exact PathAB probe from 9ca8d30.'
}
foreach ($image in @($baseline,$candidate | Where-Object { $_ })) {
  $ver = (Get-Item -LiteralPath $image).VersionInfo
  if ($ver.OriginalFilename -ne 'Path.exe' -or $ver.ProductName -ne 'native. Path' -or $ver.ProductVersion -ne '0.3.72') {
    throw 'Only the same Path .72 product/version may be compared.'
  }
}

Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase,System.Windows.Forms,System.Drawing
$refs = @([System.Windows.Automation.AutomationElement].Assembly.Location,
  [System.Windows.Automation.ControlType].Assembly.Location,[System.Windows.Rect].Assembly.Location,
  [Diagnostics.Process].Assembly.Location) | Select-Object -Unique
Add-Type -TypeDefinition (Get-Content -Raw -LiteralPath $ProbeSource) -ReferencedAssemblies $refs
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class PathIdleInput {
  [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left,Top,Right,Bottom; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h,out Rect r);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);

  [DllImport("kernel32.dll")] static extern void GetSystemTimePreciseAsFileTime(out long ft);
  [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern IntPtr FindWindow(string cls,string title);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
  [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr hwnd);
  [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr hwnd,IntPtr dc);
  [DllImport("gdi32.dll")] static extern IntPtr CreateCompatibleDC(IntPtr dc);
  [DllImport("gdi32.dll")] static extern bool DeleteDC(IntPtr dc);
  [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr h);
  [DllImport("gdi32.dll")] static extern IntPtr SelectObject(IntPtr dc,IntPtr h);
  [DllImport("gdi32.dll")] static extern bool GdiFlush();
  [DllImport("gdi32.dll")] static extern bool BitBlt(IntPtr dest,int x,int y,int w,int h,IntPtr src,int a,int b,uint rop);
  [DllImport("gdi32.dll")] static extern IntPtr CreateDIBSection(IntPtr dc,ref Header info,uint usage,out IntPtr bits,IntPtr section,uint offset);
  [DllImport("winmm.dll")] static extern uint timeBeginPeriod(uint ms);
  [DllImport("winmm.dll")] static extern uint timeEndPeriod(uint ms);
  [StructLayout(LayoutKind.Sequential)] struct Header {
    public uint size; public int width,height; public ushort planes,bits;
    public uint compression,image; public int xppm,yppm; public uint used,important;
  }
  public sealed class Result {
    public IntPtr Hwnd;
    public long Epoch;
    public double InputMs,TitleMs,FoundMs,StartMs,EndMs,LastNegativeMs,MaxGapMs,ClockSkewMs;
    public int Polls,Checks,Best,Red,Green;
    public double[] Starts,Ends;
    public int[] Scores;
    public bool Timer;
  }
  // An image at 96dpi occupies x=8..647, y=0..319 inside the measured 656x328 frame.
  // Read only a 128x128 patch: two marker rows and all 32 magenta/cyan cycles.
  // At least 112/128 alternating pixels were required in the original harness.
  public static bool Detail(int[] data,Result r) {
    r.Red=r.Green=r.Best=0;
    for(int row=0; row<128; row+=127){
      for(int x=0;x<128;x++) {
        int p=data[row*128+x],red=(p>>16)&255,green=(p>>8)&255,blue=p&255;
        if(x<64 && Math.Abs(red-190)<12 && Math.Abs(green-28)<12 && Math.Abs(blue-19)<12) r.Red++;
        if(x>=64 && Math.Abs(red-11)<12 && Math.Abs(green-166)<12 && Math.Abs(blue-52)<12) r.Green++;
      }
    }
    for(int phase=0;phase<4;phase++){
      int count=0;
      for(int x=0;x<128;x++){
        int p=data[64*128+x],sign=((x+phase)%4<2)?1:-1;
        if((p&255)>=190 && sign*(((p>>16)&255)-((p>>8)&255))>=180) count++;
      }
      r.Best=Math.Max(r.Best,count);
    }
    return r.Red>=112 && r.Green>=112 && r.Best>=112;
  }
  public static Result Observe(IntPtr path,string title) {
    IntPtr dc=IntPtr.Zero,mem=IntPtr.Zero,bmp=IntPtr.Zero,old=IntPtr.Zero,bits;
    Result r=new Result();
    int[] buf=new int[128*128];
    double[] starts=new double[16000], ends=new double[16000]; int[] scores=new int[16000];
    var sw=new System.Diagnostics.Stopwatch();
    try {
      dc=GetDC(IntPtr.Zero);
      if(dc==IntPtr.Zero || (mem=CreateCompatibleDC(dc))==IntPtr.Zero) throw new Exception("No screen DC");
      Header header=new Header{size=40,width=128,height=-128,planes=1,bits=32};
      bmp=CreateDIBSection(dc,ref header,0,out bits,IntPtr.Zero,0);
      if(bmp==IntPtr.Zero || bits==IntPtr.Zero || (old=SelectObject(mem,bmp))==IntPtr.Zero || old==new IntPtr(-1)) throw new Exception("No preview DIB");
      if(FindWindow(null,title)!=IntPtr.Zero || Detail(buf,r)) throw new Exception("Invalid negative control");
      r.Timer=timeBeginPeriod(1)==0;
      long now;
      GetSystemTimePreciseAsFileTime(out now);
      if(path==IntPtr.Zero || GetForegroundWindow()!=path) throw new Exception("Path lost focus");
      double prior=0;
      GetSystemTimePreciseAsFileTime(out r.Epoch);
      sw.Start();
      keybd_event(32,0,0,UIntPtr.Zero);
      keybd_event(32,0,2,UIntPtr.Zero);
      r.InputMs=sw.Elapsed.TotalMilliseconds;
      while(sw.ElapsedMilliseconds<15000 && r.Checks<16000) {
        double tick=sw.Elapsed.TotalMilliseconds;
        r.MaxGapMs=Math.Max(r.MaxGapMs,tick-prior); prior=tick; r.Polls++;
        if(r.Hwnd==IntPtr.Zero) {
          r.Hwnd=FindWindow(null,title);
          if(r.Hwnd!=IntPtr.Zero) r.TitleMs=sw.Elapsed.TotalMilliseconds;
        }
        Rect bounds;
        if(r.Hwnd!=IntPtr.Zero && IsWindowVisible(r.Hwnd) && !IsIconic(r.Hwnd) && GetWindowRect(r.Hwnd,out bounds)
           && bounds.Right-bounds.Left==656 && bounds.Bottom-bounds.Top==328) {
          if(r.FoundMs==0) r.FoundMs=sw.Elapsed.TotalMilliseconds;
          int j=r.Checks++;
          starts[j]=r.StartMs=sw.Elapsed.TotalMilliseconds;
          if(!BitBlt(mem,0,0,128,128,dc,bounds.Left+264,bounds.Top+100,0x00CC0020) || !GdiFlush()) throw new Exception("Desktop BitBlt failed");
          ends[j]=r.EndMs=sw.Elapsed.TotalMilliseconds;
          Marshal.Copy(bits,buf,0,buf.Length);
          bool ok=Detail(buf,r); scores[j]=r.Best;
          if(ok) {
            GetSystemTimePreciseAsFileTime(out now);
            r.ClockSkewMs=(now-r.Epoch)/10000.0-sw.Elapsed.TotalMilliseconds;
            Array.Resize(ref starts,r.Checks); Array.Resize(ref ends,r.Checks); Array.Resize(ref scores,r.Checks);
            r.Starts=starts;r.Ends=ends;r.Scores=scores;
            return r;
          }
          r.LastNegativeMs=r.StartMs;
        }
        System.Threading.Thread.Sleep(1);
      }
      throw new Exception("Detail timeout; title="+r.TitleMs+" checks="+r.Checks+" stripe="+r.Best+" red="+r.Red+" green="+r.Green);
    } finally {
      if(r.Timer) timeEndPeriod(1);
      if(old!=IntPtr.Zero && old!=new IntPtr(-1)) SelectObject(mem,old);
      if(bmp!=IntPtr.Zero) DeleteObject(bmp);
      if(mem!=IntPtr.Zero) DeleteDC(mem);
      if(dc!=IntPtr.Zero) ReleaseDC(IntPtr.Zero,dc);
    }
  }

}
'@
[PathAB]::DpiAware()
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
if ($screen.Width -lt 940 -or $screen.Height -lt 696) { throw 'Need enough visible area for a 900x650 client' }
$temp = [IO.Path]::GetFullPath($(if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [IO.Path]::GetTempPath() }))
$disk = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($temp))
if ($disk.DriveFormat -ne 'NTFS' -or $disk.DriveType -ne 'Fixed') { throw 'Use a local fixed NTFS fixture volume' }
$work = Join-Path $temp ('path-idle-' + [Guid]::NewGuid().ToString('N'))
$createdWork = $false
$allJobsProvenEmpty = $true
$primaryFailure = $null
$data = Join-Path $work 'idle-fixture-10000'
$preview = Join-Path $work 'idle-preview'
$previewName = 'preview-proof.png'
$previewWidth = if ($DetailWitness) { 640 } else { 192 }
$previewHeight = if ($DetailWitness) { 320 } else { 96 }
# ImageViewer::prepare uses dimensions; the title alone does not prove decode.
# The ordinary fixture can be satisfied by a shell thumbnail. Run the separate
# detail witness at native pixel scale as well. Use U+00D7 for Windows PS 5.1.
$previewReadyTitle = '{0}{1}{2}: {3}' -f $previewWidth,([char]0x00D7),$previewHeight,$previewName
$probe = Join-Path $preview $previewName
$mode = 'Timing only. D=repeat of B for A/A. A=shipping Path warm trace, B=lazy Path cold, C=same lazy Path with first-frame handoff. Trace enabled in all four. All arms use the same instrumented helper. Short settling only, not an idle benchmark.'
$interval = $IdleSeconds
$transition = !$NoTransition.IsPresent
$arms = 'baseline','lazy','candidate','repeat'
$orders = 'baseline,lazy,candidate,repeat','repeat,lazy,candidate,baseline','candidate,baseline,repeat,lazy','candidate,lazy,repeat,baseline','baseline,repeat,candidate,lazy','lazy,baseline,candidate,repeat'
if ($Pairs -ne 6 -or !$DetailWitness) { throw 'Six four-way blocks with detail required' }
$lookSetting = 'look_transition = ' + ($transition.ToString().ToLowerInvariant())
$candidateDigest = if ($candidate) { SHA $candidate } else { $null }
$sourceCommit = if ($candidate) { if ($CandidateCommit) { $CandidateCommit } else { $env:GITHUB_SHA } } else { $null }
$log = [ordered]@{
  candidate_commit=$sourceCommit; harness_commit=$env:GITHUB_SHA; mode=$mode
  candidate_helper_commit=$CandidateHelperCommit; candidate_companion=$CandidateHelperSha256
  look_transition=$transition; detail_witness=$DetailWitness.IsPresent; harness_sha256=(SHA $PSCommandPath)
  polling='128x128 desktop DIB. Target 1 ms sleep; lower bound=0 without a preceding negative capture. Compare observed colors with observed time brackets; caption is not a pixel measurement.'
  measured_started_utc=[DateTime]::UtcNow.ToString('o')
  cpu = @(Get-CimInstance Win32_Processor | ForEach-Object Name)
  physical_bytes = (Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory
  os = @{ edition=$osInfo.Caption; build=$osInfo.BuildNumber; product_type=$osInfo.ProductType; filesystem=$disk.DriveFormat }
  baseline = $baselineSha; candidate=$candidateDigest; companion=$companionSha; seed=$seedSha; probe_sha256=(SHA $ProbeSource)
  protocol = @{ rows=10000; profile='Same shipping seed, Details, DirectLook enabled, system-wide hook off. Index confined to shared synthetic folder. Each trial has a fresh profile and private Job.'; interval_seconds=$interval; notes='Windows Job CPU includes exited descendants; PID+creation-time sampling splits Path and DirectLook CPU and memory. Short-lived unsampled processes may contribute to the residual. Warm OS cache, fresh scratch index each trial; no Explorer comparison.' }
  rows = @(); summary=@(); preview_ready_title=$previewReadyTitle
  cleanup = [ordered]@{ owned_jobs=@(); work_directory='not-created' }
}
function Persist { $log | ConvertTo-Json -Depth 14 | Set-Content -LiteralPath $resultPath -Encoding UTF8 }
Persist
function Wait-Proof([scriptblock]$Predicate,[string]$Failure) {
  $deadline = [Diagnostics.Stopwatch]::StartNew()
  do {
    try { $value = & $Predicate; if ($value) { return $value } }
    catch [System.Windows.Automation.ElementNotAvailableException] { }
    Start-Sleep -Milliseconds 20
  } while ($deadline.ElapsedMilliseconds -lt 15000)
  throw $Failure
}
function Foreground-Details([IntPtr]$H,$V,[string]$First,[string]$Second) {
  if ([PathAB]::GetForegroundWindow() -ne $H -or ![PathAB]::ReadViewport($H).Matches($V.Width,$V.Height,$V.Dpi,2)) { return $null }
  $a = [PathAB]::VisibleRow($H,$First); $b = [PathAB]::VisibleRow($H,$Second)
  if ($a -and $b -and $b.Y -gt $a.Y -and ($b.Y-$a.Y) -lt (44*$V.Dpi/96) -and [Math]::Abs($b.X-$a.X) -lt 18) { $a }
}
function Open-PreviewFixture([IntPtr]$H, [int]$Owner) {
  $script:phase = 'preview-folder-focus-and-address'
  $null = Wait-Proof { [PathAB]::Owner($H) -eq $Owner -and [PathAB]::Focus($H) } 'Owned Path window not in the foreground before preview navigation'
  [PathAB]::Address($H,$preview)
  [PathAB]::Enter($H)
  $script:phase = 'preview-folder-caption'
  $null = Wait-Proof { [PathAB]::Owner($H) -eq $Owner -and [PathAB]::Caption($H).Contains('idle-preview') } 'Owned Path window did not navigate to the isolated preview folder'
  $script:phase = 'preview-visible-png-row'
  # Shipping Path shows extensions by default. Keep accepting a hidden extension,
  # but do not use the inherited .txt-only query for this known PNG fixture.
  Wait-Proof { [PathAB]::VisibleRowExact($H,$previewName,'preview-proof') } 'Expected preview-proof.png row was not visible in the owned preview folder'
}
function Selected-PreviewRow([IntPtr]$H,[int]$Owner) {
  [PathAB]::Owner($H) -eq $Owner -and [PathAB]::Caption($H).Contains('idle-preview') -and
    [PathAB]::ExactRowSelected($H,$previewName,'preview-proof')
}
function Select-PreviewRow([IntPtr]$H,[int]$Owner,$Row) {
  $script:phase = 'select-exact-owned-png'
  if ([PathAB]::Owner($H) -ne $Owner -or ![PathAB]::Focus($H)) { throw 'Preview selection lost its owned foreground window' }
  # The known fixture has one file. A real click focuses the list, but may be ignored as a click
  # carried over from a previous directory. Do not send Space unless UIA confirms IsSelected.
  [PathAB]::Click($H,$Row)
  for ($i=0; $i -lt 12; $i++) {
    try { if (Selected-PreviewRow $H $Owner) { return 'click+UIA' } }
    catch [System.Windows.Automation.ElementNotAvailableException] { }
    Start-Sleep -Milliseconds 25
  }
  # Home is Path's published SelectFirst action when the list owns keyboard focus.
  # Never use focus alone as proof; only the real file's UIA IsSelected permits Space.
  [PathAB]::Home($H)
  $null = Wait-Proof { Selected-PreviewRow $H $Owner } 'Exact visible PNG did not report SelectionItem.IsSelected after owned click and Home'
  'click+Home+UIA'
}
function Job-Sample($Job,[string]$InstalledLook,[Diagnostics.Stopwatch]$Clock) {
  $entries = @()
  $atUtc = [DateTime]::UtcNow.ToString('o')
  foreach ($id in $Job.Pids()) {
    $proc = Get-Process -Id $id -ErrorAction SilentlyContinue
    if (!$proc) { continue }
    try {
      $role = if ($id -eq $Job.Id) { 'path' } elseif ($proc.ProcessName -ieq 'directlook') { 'directlook' } else { 'other' }
      if ($role -eq 'directlook' -and $proc.Path -ine $InstalledLook) { throw 'DirectLook outside the verified trial directory' }
      $entries += [ordered]@{ id=$id; role=$role; image=$proc.ProcessName;
        started_utc=$proc.StartTime.ToUniversalTime().ToString('o');
        cpu_ms=$proc.TotalProcessorTime.TotalMilliseconds; user_cpu_ms=$proc.UserProcessorTime.TotalMilliseconds;
        kernel_cpu_ms=$proc.PrivilegedProcessorTime.TotalMilliseconds;
        private_bytes=$proc.PrivateMemorySize64; ws_bytes=$proc.WorkingSet64 }
    } catch [System.InvalidOperationException] { }
  }
  if (@($entries | Where-Object { $_.role -eq 'path' }).Count -ne 1) { throw 'Path trial process disappeared' }
  @{ at_ms=$Clock.Elapsed.TotalMilliseconds; utc=$atUtc; total_cpu_ms=$Job.CpuMilliseconds();
    process_count=$entries.Count; directlook_count=@($entries | Where-Object { $_.role -eq 'directlook' }).Count; processes=$entries }
}
function Sum-Field($Items,[string]$Field) {
  $sum = 0.0
  foreach ($item in $Items) { $sum += [double]$item[$Field] }
  $sum
}
function Read-LookTiming([string]$Line,[int]$Owner) {
  $prefix = 'PATH_LOOK_TIMINGS_V1 '
  $offset = $Line.IndexOf($prefix,[StringComparison]::Ordinal)
  if ($offset -lt 0) { throw 'No diagnostic record' }
  $fields = [ordered]@{}
  foreach ($field in ($Line.Substring($offset+$prefix.Length).Trim() -split ' ')) {
    if ($field -cnotmatch '^([a-z_]+)=([0-9]+)$') { throw 'Malformed timing field' }
    $key = $Matches[1]
    if ($fields.Contains($key)) { throw "Duplicate stage $key" }
    $fields[$key] = [long]$Matches[2]
  }
  if ($fields.pid -ne $Owner -or $fields.unix_us -le 0) { throw 'Unexpected timing source' }
  # The worker may finish before or after open_window returns. Never serialize
  # concurrent spans or treat the UI render as a successful screen capture.
  foreach ($chain in @(
    'pre_gdi gdi logging primary before_gpui gpui_run gpui_init settings theme look_config dispatch show before_probe before_dimensions dimensions thumb_queue decode_queue prepared open_begin window_callback open_return',
    'decode_queue decode_begin decode_end frame_ready ui_deliver detail_render',
    'thumb_queue thumb_begin'
  )) {
    $previous = 0L
    foreach ($key in $chain.Split(' ')) {
      if (!$fields.Contains($key) -or $fields[$key] -lt $previous) { throw "Missing or out-of-order stage $key" }
      $previous = $fields[$key]
    }
  }
  if ($fields.Contains('thumb_end') -and $fields.thumb_end -lt $fields.thumb_begin) { throw 'Negative thumbnail time' }
  return $fields
}

function Idle-ProcessBreakdown($Samples,[DateTime]$StartedUtc) {
  $instances = [ordered]@{}
  foreach ($sample in $Samples) {
    foreach ($process in $sample.processes) {
      $key = "$($process.id)|$($process.started_utc)"
      if (!$instances.Contains($key)) {
        $startedInside = ([DateTimeOffset]::Parse($process.started_utc)).UtcDateTime -ge $StartedUtc
        $firstCpu = if ($startedInside) { 0.0 } else { $process.cpu_ms }
        $instances[$key] = [ordered]@{
          pid=$process.id; role=$process.role; image=$process.image; started_utc=$process.started_utc;
          first_seen_ms=$sample.at_ms; last_seen_ms=$sample.at_ms; started_inside_idle=$startedInside;
          baseline_cpu_ms=$firstCpu; observed_last_cpu_ms=$process.cpu_ms; idle_cpu_ms=0.0;
          peak_sampled_private_bytes=$process.private_bytes; peak_sampled_ws_bytes=$process.ws_bytes
        }
      }
      $observed = $instances[$key]
      $observed.last_seen_ms = $sample.at_ms
      $observed.observed_last_cpu_ms = $process.cpu_ms
      $observed.idle_cpu_ms = $process.cpu_ms - $observed.baseline_cpu_ms
      $observed.peak_sampled_private_bytes = [Math]::Max([long]$observed.peak_sampled_private_bytes,[long]$process.private_bytes)
      $observed.peak_sampled_ws_bytes = [Math]::Max([long]$observed.peak_sampled_ws_bytes,[long]$process.ws_bytes)
    }
  }
  $roles = [ordered]@{}
  foreach ($role in 'path','directlook','other') {
    $observed = @($instances.Values | Where-Object { $_.role -eq $role })
    $ending = @($Samples[-1].processes | Where-Object { $_.role -eq $role })
    $roles[$role] = [ordered]@{
      observed_processes=$observed.Count;
      cpu_ms=(Sum-Field $observed 'idle_cpu_ms');
      final_private_bytes=[long](Sum-Field $ending 'private_bytes');
      final_ws_bytes=[long](Sum-Field $ending 'ws_bytes')
    }
  }
  [ordered]@{ processes=@($instances.Values); roles=$roles;
    unsampled_or_clock_residual_ms=($Samples[-1].total_cpu_ms - $Samples[0].total_cpu_ms -
      ($roles.path.cpu_ms + $roles.directlook.cpu_ms + $roles.other.cpu_ms)) }
}
function Save-Preview([IntPtr]$H,[string]$Png) {
  $rect = New-Object PathIdleInput+Rect
  if (![PathIdleInput]::GetWindowRect($H,[ref]$rect)) { throw 'No bounds for proven preview capture' }
  $b = [Drawing.Bitmap]::new(($rect.Right-$rect.Left),($rect.Bottom-$rect.Top))
  $g = [Drawing.Graphics]::FromImage($b)
  try {
    $g.CopyFromScreen($rect.Left,$rect.Top,0,0,$b.Size)
    $b.Save($Png,[Drawing.Imaging.ImageFormat]::Png)
  } finally { $g.Dispose(); $b.Dispose() }
}
function Make-Preview {
  $image = [Drawing.Bitmap]::new($previewWidth,$previewHeight)
  $g = [Drawing.Graphics]::FromImage($image)
  $red = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(190,28,19))
  $green = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(11,166,52))
  try {
    $half = [int]($previewWidth / 2)
    $g.FillRectangle($red,0,0,$half,$previewHeight)
    $g.FillRectangle($green,$half,0,$half,$previewHeight)
    if ($DetailWitness) {
      # 160 cycles over the 640-pixel image. Leave red/green above and below.
      for ($x=0; $x -lt 640; $x+=4) {
        $g.FillRectangle([Drawing.Brushes]::Magenta,$x,112,2,96)
        $g.FillRectangle([Drawing.Brushes]::Cyan,($x+2),112,2,96)
      }
    }
    $image.Save($probe,[Drawing.Imaging.ImageFormat]::Png)
  } finally { $red.Dispose(); $green.Dispose(); $g.Dispose(); $image.Dispose() }
}
function Median($Values) {
  $items = @($Values | Sort-Object)
  if (!$items.Count) { return $null }
  [Math]::Round(($items[[int][Math]::Floor(($items.Count-1)/2)]+$items[[int][Math]::Floor($items.Count/2)])/2,2)
}
function Remove-OwnedScratch([string]$Root,[string]$Parent,[bool]$AllowHostedDeferral) {
  $rootFull = [IO.Path]::GetFullPath($Root)
  $parentFull = [IO.DirectoryInfo]::new($Parent).FullName.TrimEnd([char]92,[char]47)
  if (([IO.Directory]::GetParent($rootFull)).FullName.TrimEnd([char]92,[char]47) -ine $parentFull -or
      [IO.Path]::GetFileName($rootFull) -cnotmatch '^path-idle-[0-9a-f]{32}$') {
    throw 'Refusing cleanup outside the exact per-run scratch directory'
  }
  if (!(Test-Path -LiteralPath $rootFull)) { return 'already-gone' }
  # The root and each descended directory are physical, so deletion cannot traverse a junction or symlink.
  $pending = New-Object 'System.Collections.Generic.Stack[string]'
  $pending.Push($rootFull)
  while ($pending.Count -gt 0) {
    $entry = $pending.Pop()
    $attr = [IO.File]::GetAttributes($entry)
    if ($attr -band [IO.FileAttributes]::ReparsePoint) { throw 'Refusing a reparse point in test scratch' }
    if ($attr -band [IO.FileAttributes]::Directory) {
      foreach ($member in [IO.Directory]::EnumerateFileSystemEntries($entry)) { $pending.Push($member) }
    }
  }
  foreach ($pause in 0,100,200,400,700) {
    if ($pause) { Start-Sleep -Milliseconds $pause }
    if (!(Test-Path -LiteralPath $rootFull)) { return 'removed' }
    try {
      Remove-Item -LiteralPath $rootFull -Recurse -Force -ErrorAction Stop
      return 'removed'
    } catch {
      $cause = $_.Exception
      while ($null -ne $cause.InnerException) { $cause = $cause.InnerException }
      if (($cause.HResult -band 0xFFFF) -notin 5,32,33) { throw }
      if ($pause -eq 700) {
        if (!$AllowHostedDeferral) { throw }
        Write-Warning 'Owned Path Job is empty but its private scratch is still locked or denied. GitHub-hosted VM teardown will discard it.'
        return 'deferred-hosted-scratch-lock'
      }
    }
  }
}
try {
  $null = New-Item -ItemType Directory -Path $work
  $createdWork = $true
  $null = New-Item -ItemType Directory -Path $data,$preview
  for ($i=0; $i -lt 10000; $i++) {
    $name = 'gate{0:D6}.txt' -f $i
    [IO.File]::WriteAllBytes((Join-Path $data $name),[Text.Encoding]::ASCII.GetBytes($name))
  }
  Make-Preview
  $manifest = @(Get-ChildItem -LiteralPath $data -File | Sort-Object Name | ForEach-Object {
    '{0}|{1}|{2}' -f $_.Name,$_.Length,(SHA $_.FullName)
  })
  $hash = [Security.Cryptography.SHA256]::Create()
  try { $digest = [BitConverter]::ToString($hash.ComputeHash([Text.Encoding]::UTF8.GetBytes(($manifest -join [char]10)))).Replace('-','').ToLowerInvariant() }
  finally { $hash.Dispose() }
  if ($manifest.Count -ne 10000 -or $digest -ne '0980e182c89b9dd46e4157d05d237a0f7ba8bd5f58dfb29280c39b482567e4ed') {
    throw 'Fixture did not match the previous .71 benchmark byte manifest'
  }
  $log.fixture_sha256 = $digest
  $log.preview_sha256 = SHA $probe
  $expected = $null
  for ($i=0; $i -lt $Pairs; $i++) {
    $order = $orders[$i % $orders.Count] -split ','
    foreach ($variant in $order) {
      $dir = Join-Path $work "$i-$variant"
      $cfg = Join-Path $dir 'config'
      $null = New-Item -ItemType Directory -Path $cfg
      $image = Join-Path $dir 'Path.exe'
      $look = Join-Path $dir 'directlook.exe'
      $source = if ($variant -eq 'baseline') { $baseline } else { $candidate }
      Copy-Item -LiteralPath $source -Destination $image
      $useHelper = $newHelper
      $traceFlag = '1'
      $paintFlag = if ($variant -eq 'candidate') { '1' } else { '0' }
      $expectedHelper = $CandidateHelperSha256
      $expectedPath = if ($variant -eq 'baseline') { $baselineSha } else { $CandidateSha256 }
      Copy-Item -LiteralPath $useHelper -Destination $look
      if ((SHA $image) -ne $expectedPath -or (SHA $look) -ne $expectedHelper) { throw 'Trial binary copy mismatch' }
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
      $lookConfig = Join-Path $cfg 'directlook.toml'
      @('look_system_wide = false',$lookSetting) | Set-Content -LiteralPath $lookConfig -Encoding ascii
      $lookPrefsDigest = SHA $lookConfig
      $job = $null; $h = [IntPtr]::Zero
      $jobStartAttempted = $false; $trialFailure = $null
      Write-Host "Idle/first preview pair $($i+1) $variant"
      try {
        $phase = 'start-owned-path-details'
        $run = [Guid]::NewGuid().ToString('N')
        $fresh = [Diagnostics.Stopwatch]::StartNew()
        $jobStartAttempted = $true
        $job = [PathAB+PathJob]::Start($image,$data,@("RUSTYFILES_CONFIG_DIR=$cfg","PATH_CONFIG_DIR=$cfg",
          "RUSTYFILES_INSTANCE=$run","RUSTYFILES_LOOK_INSTANCE=$run","RUSTYFILES_INDEX=1",
          "PATH_LOOK_STARTUP_TRACE=$traceFlag","PATH_LOOK_FIRST_PAINT=$paintFlag","RUST_LOG=warn",
          "RUSTYFILES_INDEX_ROOTS=$data","RUSTYFILES_NO_DOCK=1","RUSTYFILES_MUTE=1"))
        $h = Wait-Proof {
          [PathAB]::Visible() | Where-Object { [PathAB]::Owner($_) -eq $job.Id -and [PathAB]::Caption($_).Contains('idle-fixture-10000') } | Select-Object -First 1
        } 'Real Path trial window did not appear at the exact fixture'
        $goalWidth = if ($expected) { $expected.Width } else { 900 }
        $goalHeight = if ($expected) { $expected.Height } else { 650 }
        $viewport = [PathAB]::FitClient($h,$job.Id,$goalWidth,$goalHeight,2)
        if (!$viewport.Contained() -or $viewport.Width -lt 840 -or $viewport.Width -gt 924 -or
            $viewport.Height -lt 600 -or $viewport.Height -gt 674) {
          throw 'Path trial client is clipped or not close to the expected 900x650 client'
        }
        if ($DetailWitness -and $viewport.Dpi -ne 96) { throw 'Detail witness requires 96 DPI, native scale' }
        if (!$expected) { $expected = $viewport }
        elseif (!$viewport.Matches($expected.Width,$expected.Height,$expected.Dpi,2)) { throw 'Candidate did not match the baseline geometry and DPI' }
        $null = Wait-Proof { [PathAB]::Focus($h) -and (Foreground-Details $h $viewport 'gate000000' 'gate000001') } 'Verified first Details rows not visible'
        $fresh.Stop()
        $idle = @()
        $idleStartedUtc = [DateTime]::UtcNow
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $phase = 'timed-idle-process-attribution'
        do {
          $idle += (Job-Sample $job $look $clock)
          if ($clock.Elapsed.TotalSeconds -ge $IdleSeconds) { break }
          Start-Sleep -Milliseconds 1000
        } while ($true)
        $hadLook = @($idle | ForEach-Object { $_.processes } | Where-Object { $_.role -eq 'directlook' }).Count -gt 0
        $idleCpu = $idle[-1].total_cpu_ms-$idle[0].total_cpu_ms
        $measured = [ordered]@{
          pair=$i+1; variant=$variant; fresh_ms=$fresh.Elapsed.TotalMilliseconds;
          path_sha256=$expectedPath; helper_sha256=$expectedHelper; config_sha256=$lookPrefsDigest; look_transition=$transition;
          scroll_ms=$null; warm_ms=$null; first_preview_pixels_ms=$null; first_preview_rendered=$false;
          directlook_during_idle=$hadLook; idle_started_utc=$idleStartedUtc.ToString('o');
          idle=$idle; idle_cpu_ms=$idleCpu;
          idle_process_breakdown=(Idle-ProcessBreakdown $idle $idleStartedUtc);
          viewport=@{ width=$viewport.Width; height=$viewport.Height; dpi=$viewport.Dpi };
          before_space=$null; after_first_pixels=$null; trace_enabled=($traceFlag -eq '1'); handoff=($paintFlag -eq '1'); startup_us=$null
        }
        $log.rows += $measured
        Persist
        if (($variant -eq 'baseline') -ne $hadLook) { throw "Wrong DirectLook launch behavior in verified idle window: $variant" }
        $phase = 'verify-details-scrolling'
        $first = Wait-Proof { Foreground-Details $h $viewport 'gate000000' 'gate000001' } 'Trial lost Details before scrolling'
        $lastVisible = 1
        for ($n=2; $n -le 96; $n++) {
          if (![PathAB]::VisibleRow($h,('gate{0:D6}' -f $n))) { break }
          $lastVisible = $n
        }
        if ($lastVisible -ge 96) { throw 'No offscreen witness near the fold' }
        [PathAB]::Click($h,$first)
        $scroll = [Diagnostics.Stopwatch]::StartNew()
        [PathAB]::PageDown($h)
        $null = Wait-Proof { [PathAB]::VisibleRow($h,('gate{0:D6}' -f ($lastVisible+1))) } 'Page Down did not reveal the previously offscreen witness'
        $scroll.Stop()
        $measured.scroll_ms = $scroll.Elapsed.TotalMilliseconds
        $null = Open-PreviewFixture $h $job.Id
        $phase = 'warm-reopen-main-fixture'
        [PathAB]::Address($h,$data)
        $warm = [Diagnostics.Stopwatch]::StartNew()
        [PathAB]::Enter($h)
        $null = Wait-Proof { [PathAB]::Caption($h).Contains('idle-fixture-10000') -and (Foreground-Details $h $viewport 'gate000000' 'gate000001') } 'Cannot reopen the verified main fixture'
        $warm.Stop()
        $measured.warm_ms = $warm.Elapsed.TotalMilliseconds
        $row = Open-PreviewFixture $h $job.Id
        $measured.preview_selection = Select-PreviewRow $h $job.Id $row
        $phase = 'owned-selected-png-before-space-snapshot'
        # Immediately before keyboard input, retain actual PID, count, creation timestamp
        # and CPU for both apps; not just what the configuration was intended to do.
        $beforeSpace = Job-Sample $job $look $clock
        $measured.before_space = $beforeSpace
        $expectedCount = if ($variant -eq 'baseline') { 1 } else { 0 }
        if ($beforeSpace.directlook_count -ne $expectedCount) {
          throw "Unexpected DirectLook process count immediately before Space: $variant"
        }
        $null = Wait-Proof { Selected-PreviewRow $h $job.Id } 'Exact PNG selection was lost before Space'
        $measured.selected_before_space = $true
        if ((SHA $lookConfig) -ne $lookPrefsDigest) { throw 'DirectLook settings changed before Space' }
        $phase = 'space-owned-directlook-pixels'
        $s = [PathIdleInput]::Observe($h,$previewReadyTitle)
        $proof = $s.Hwnd
        $requestUtc = [DateTime]::FromFileTimeUtc($s.Epoch)
        $measured.space_requested_utc = $requestUtc.ToString('o')
        $procId = [PathAB]::Owner($proof)
        if ($procId -eq $job.Id -or $procId -notin $job.Pids() -or
            (Get-Process -Id $procId).Path -ine $look -or [PathAB]::Caption($proof) -cne $previewReadyTitle) {
          throw 'Pixel proof is not the expected DirectLook window.'
        }
        $measured.presentation = [ordered]@{
          owned_hwnd_ms=$s.FoundMs; dimensions_title_ms=$s.TitleMs; stripe_match=($s.Best -ge 112)
          red_samples=$s.Red; green_samples=$s.Green; stripe_samples=$s.Best
          success_capture_start_ms=$s.StartMs; success_capture_end_ms=$s.EndMs
          prior_failed_probe_start_ms=$s.LastNegativeMs; probe_span_ms=($s.EndMs - $s.LastNegativeMs)
          max_poll_spacing_ms=$s.MaxGapMs; poll_count=$s.Polls; capture_count=$s.Checks
          input_ms=$s.InputMs; timer_1ms=$s.Timer; clock_skew_ms=$s.ClockSkewMs
          starts_ms=$s.Starts; ends_ms=$s.Ends; scores=$s.Scores
        }
        $measured.validation_finished_ms=([DateTime]::UtcNow - $requestUtc).TotalMilliseconds
        $afterSpace = Job-Sample $job $look $clock
        $shownBy = [PathAB]::Owner($proof)
        $lookOwner = @($afterSpace.processes | Where-Object { $_.id -eq $shownBy })
        $lookBefore = @($beforeSpace.processes | Where-Object { $_.role -eq 'directlook' })
        $measured.after_first_pixels = $afterSpace
        if ($lookOwner.Count -ne 1 -or $lookOwner[0].role -ne 'directlook' -or $afterSpace.directlook_count -ne 1) {
          throw 'Preview was not owned by the one expected DirectLook process'
        }
        if ($variant -eq 'baseline' -and ($lookBefore[0].id -ne $shownBy -or $lookBefore[0].started_utc -cne $lookOwner[0].started_utc)) {
          throw 'Baseline unexpectedly respawned a different helper on its first preview'
        }
        if ($variant -ne 'baseline' -and ([DateTimeOffset]::Parse($lookOwner[0].started_utc)).UtcDateTime -lt $requestUtc.AddMilliseconds(-20)) {
          throw 'Candidate helper appears to predate Space input'
        }
        $measured.preview_owner_pid = $shownBy
        $measured.preview_owner_started_utc = $lookOwner[0].started_utc
        $measured.preview_hwnd_title = [PathAB]::Caption($proof)
        $measured.first_preview_pixels_ms = $s.EndMs
        if ((SHA $lookConfig) -ne $lookPrefsDigest -or (SHA $look) -ne $expectedHelper) {
          throw 'DirectLook payload or settings changed while measuring'
        }
        $measured.first_preview_rendered = $true
        Save-Preview $proof (Join-Path (Split-Path -Parent $resultPath) "$variant-$i-first-space.png")
        Persist
        [void][PathAB]::Close($proof,[PathAB]::Owner($proof))
        $phase = 'check-trace-after-real-screen-proof'
        $traceLog = Join-Path $cfg 'Path.log'
        if ($traceFlag -eq '1') {
          $line = Wait-Proof {
            if (Test-Path -LiteralPath $traceLog) {
              Get-Content -LiteralPath $traceLog | Where-Object { $_.Contains('PATH_LOOK_TIMINGS_V1 ') } | Select-Object -Last 1
            }
          } 'No startup diagnostics on release-mode Path.log after preview close'
          $measured.startup_us = Read-LookTiming $line $shownBy
          $t = $measured.startup_us
          if (($variant -eq 'candidate') -ne $t.Contains('handoff_enabled')) { throw 'Incorrect handoff control' }
          if ($t.Contains('early_delivery') -and ($variant -ne 'candidate' -or $t.early_delivery -lt $t.window_callback -or
              $t.ui_deliver -gt $t.open_return -or $t.early_delivery -lt $t.frame_ready)) { throw 'Invalid handoff trace' }
          Persist
        } elseif ((Test-Path -LiteralPath $traceLog) -and (Select-String -LiteralPath $traceLog -SimpleMatch 'PATH_LOOK_TIMINGS_V1 ' -Quiet)) {
          throw 'Trace disabled but a startup record was found'
        }
      } catch {
        $problem = $_
        $trialFailure = $problem
        $log.failure = @{ variant=$variant; pair=$i+1; stage=$phase; message=$problem.Exception.Message; stack=$problem.ScriptStackTrace }
        try {
          if ($h -and $job -and [PathAB]::Owner($h) -eq $job.Id) {
            $log.failure.path_title = [PathAB]::Caption($h)
            if ($phase -eq 'space-owned-directlook-pixels') {
              $owned = $job.Pids()
              $log.failure.expected_preview_title = $previewReadyTitle
              $log.failure.visible_job_windows = @(
                foreach ($w in [PathAB]::Visible()) {
                  $owner = [PathAB]::Owner($w)
                  if ($owner -notin $owned) { continue }
                  $rect = New-Object PathIdleInput+Rect
                  $hasBounds = [PathIdleInput]::GetWindowRect($w,[ref]$rect)
                  [ordered]@{ owner=$owner; title=[PathAB]::Caption($w); class=[PathAB]::Class($w);
                    has_bounds=$hasBounds; width=$rect.Right-$rect.Left; height=$rect.Bottom-$rect.Top }
                }
              )
            }
            $front = [PathAB]::GetForegroundWindow()
            if ($front -and [PathAB]::Owner($front) -in $job.Pids()) {
              $log.failure.foreground_title = [PathAB]::Caption($front)
              Save-Preview $front (Join-Path (Split-Path -Parent $resultPath) "$variant-failure.png")
            }
          }
        } catch { $log.failure.capture = $_.Exception.Message }
        Persist
        throw
      } finally {
        if ($job) {
          $stop = [ordered]@{ pair=$i+1; variant=$variant; root_pid=$job.Id; verified_empty=$false }
          try {
            if ($h) { [void][PathAB]::Close($h,$job.Id) }
            $stop.signalled_job_members = @($job.StopAndWait(5000))
            $stop.verified_empty = $true
          } catch {
            $allJobsProvenEmpty = $false
            $stop.error = $_.Exception.Message
            if ($null -eq $trialFailure) { throw }
            Write-Warning 'The owned Job could not be proven empty; retaining the original benchmark failure.'
          } finally {
            $job.Dispose()
            $log.cleanup.owned_jobs += $stop
          }
        } elseif ($jobStartAttempted) {
          $allJobsProvenEmpty = $false
        }
      }
    }
  }
  foreach ($variant in $arms) {
    $rows = @($log.rows | Where-Object { $_.variant -eq $variant })
    $log.summary += @{ variant=$variant; pairs=$rows.Count; fresh_median_ms=(Median $rows.fresh_ms);
      scroll_median_ms=(Median $rows.scroll_ms); warm_median_ms=(Median $rows.warm_ms);
      first_preview_pixels_median_ms=(Median $rows.first_preview_pixels_ms); idle_cpu_median_ms=(Median $rows.idle_cpu_ms);
      idle_private_median_bytes=(Median @($rows | ForEach-Object { (Sum-Field $_.idle[-1].processes 'private_bytes') }));
      idle_ws_median_bytes=(Median @($rows | ForEach-Object { (Sum-Field $_.idle[-1].processes 'ws_bytes') }));
      path_idle_cpu_median_ms=(Median @($rows | ForEach-Object { $_.idle_process_breakdown.roles.path.cpu_ms }));
      directlook_idle_cpu_median_ms=(Median @($rows | ForEach-Object { $_.idle_process_breakdown.roles.directlook.cpu_ms }));
      path_idle_private_median_bytes=(Median @($rows | ForEach-Object { $_.idle_process_breakdown.roles.path.final_private_bytes }));
      directlook_idle_private_median_bytes=(Median @($rows | ForEach-Object { $_.idle_process_breakdown.roles.directlook.final_private_bytes }));
      other_idle_cpu_median_ms=(Median @($rows | ForEach-Object { $_.idle_process_breakdown.roles.other.cpu_ms }));
      residual_idle_cpu_median_ms=(Median @($rows | ForEach-Object { $_.idle_process_breakdown.unsampled_or_clock_residual_ms })) }
  }
  $log.measured_finished_utc = [DateTime]::UtcNow.ToString('o')
  $log.paired_deltas = @(
    for ($i=1; $i -le $Pairs; $i++) {
      $pair = @($log.rows | Where-Object { $_.pair -eq $i })
      foreach ($comparison in 'lazy,baseline','candidate,lazy','candidate,baseline','repeat,lazy') {
        $test,$reference = $comparison -split ','
        $a = $pair | Where-Object { $_.variant -eq $reference }
        $b = $pair | Where-Object { $_.variant -eq $test }
        [ordered]@{
          pair=$i; test=$test; reference=$reference; idle_cpu_ms=$b.idle_cpu_ms-$a.idle_cpu_ms
          first_preview_pixels_ms=$b.first_preview_pixels_ms-$a.first_preview_pixels_ms
          title_ms=$b.presentation.dimensions_title_ms-$a.presentation.dimensions_title_ms
          idle_ws_bytes=(Sum-Field $b.idle[-1].processes 'ws_bytes') - (Sum-Field $a.idle[-1].processes 'ws_bytes')
          idle_private_bytes=(Sum-Field $b.idle[-1].processes 'private_bytes') - (Sum-Field $a.idle[-1].processes 'private_bytes')
          observed_probe_spans_ms=@($a.presentation.probe_span_ms,$b.presentation.probe_span_ms)
        }
      }
    }
  )
  Persist
} catch {
  $primaryFailure = $_
  throw
} finally {
  if ($createdWork) {
    try {
      if (!$allJobsProvenEmpty) {
        $log.cleanup.work_directory = 'not-removed-unverified-job'
      } else {
        $hostedCleanup = $env:RUNNER_ENVIRONMENT -eq 'github-hosted' -and $env:RUNNER_TEMP -and
          ([IO.Path]::GetFullPath($env:RUNNER_TEMP).TrimEnd([char]92,[char]47) -ieq $temp.TrimEnd([char]92,[char]47))
        $log.cleanup.work_directory = Remove-OwnedScratch $work $temp $hostedCleanup
      }
      Persist
    } catch {
      $log.cleanup.work_directory = 'cleanup-failed'
      $log.cleanup.error = $_.Exception.Message
      try { Persist } catch { Write-Warning 'Could not save final cleanup evidence' }
      if ($null -eq $primaryFailure) { throw }
      Write-Warning 'Scratch cleanup also failed; retaining the original benchmark failure.'
    }
  }
}
