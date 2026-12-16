param([Parameter(Mandatory)][string]$BinDir,[Parameter(Mandatory)][string]$Out)
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !(Test-Path $env:RUNNER_TEMP)) { throw 'Hosted Windows QA only' }
$BinDir=(Resolve-Path $BinDir).Path
$Out=[IO.Path]::GetFullPath($Out)
New-Item -ItemType Directory -Force $Out | Out-Null
$owned=Join-Path $env:RUNNER_TEMP ("companions-"+[Guid]::NewGuid().ToString("N"))
$root=Join-Path $owned 'fixture'
New-Item -ItemType Directory -Force $root,"$owned/local","$owned/roaming","$root/needle-folder" | Out-Null
[IO.File]::WriteAllBytes("$root/needle-folder/child.txt",[byte[]]::new(2048))
foreach($i in 0..47){
  [IO.File]::WriteAllBytes(("{0}/needle-{1:D3}.txt" -f $root,$i),[byte[]]::new($i+7))
}
$findExe=Join-Path $BinDir 'Find.exe'
$diskExe=Join-Path $BinDir 'Disk.exe'
if (Test-Path (Join-Path $BinDir 'Path.exe')) { throw 'This job must not build the old Path executable' }
$report=[ordered]@{
  commit=$env:GITHUB_SHA
  fixture=$root
  hashes=@{Find=(Get-FileHash $findExe -Algorithm SHA256).Hash; Disk=(Get-FileHash $diskExe -Algorithm SHA256).Hash}
  windows=(Get-CimInstance Win32_OperatingSystem).Caption
  checks=[ordered]@{}
}
Add-Type -AssemblyName System.Windows.Forms,System.Drawing,UIAutomationClient,UIAutomationTypes,WindowsBase
$refs=@([System.Windows.Automation.AutomationElement].Assembly.Location,[System.Windows.Automation.ControlType].Assembly.Location,
  [System.Windows.Rect].Assembly.Location,[Diagnostics.Process].Assembly.Location) | Select-Object -Unique
Add-Type -ReferencedAssemblies $refs -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Windows.Automation;
public static class CompProbe {
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr wnd);
  [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x,int y);
  [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h,int flags);
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point p);
  [DllImport("user32.dll")] static extern uint SendInput(uint count,Input[] input,int size);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h,out Rect r);
  [StructLayout(LayoutKind.Sequential)] public struct Point {public int X,Y;}
  [StructLayout(LayoutKind.Sequential)] public struct Rect {public int L,T,R,B;}
  [StructLayout(LayoutKind.Sequential)] struct Key { public ushort code,scan; public uint flags,time; public UIntPtr extra; }
  [StructLayout(LayoutKind.Sequential)] struct Mouse { public int x,y; public uint data,flags,time; public UIntPtr extra; }
  [StructLayout(LayoutKind.Explicit)] struct U { [FieldOffset(0)] public Key k; [FieldOffset(0)] public Mouse m; }
  [StructLayout(LayoutKind.Sequential)] struct Input { public uint type; public U u; }
  static Input I(ushort code,ushort scan,uint flags) {return new Input{type=1,u=new U{k=new Key{code=code,scan=scan,flags=flags}}};}
  static Input M(uint flags) {return new Input{u=new U{m=new Mouse{flags=flags}}};}
  static void Send(IntPtr w,List<Input> i) {
    if(w==IntPtr.Zero || GetForegroundWindow()!=w) throw new InvalidOperationException("Lost owned foreground");
    if(SendInput((uint)i.Count,i.ToArray(),Marshal.SizeOf(typeof(Input)))!=i.Count) throw new Exception("injection failed");
  }
  public static void Dpi(){SetProcessDPIAware();}
  public static bool Focus(IntPtr w,int pid) {uint actual; GetWindowThreadProcessId(w,out actual); if(actual!=(uint)pid || w==IntPtr.Zero)return false; SetForegroundWindow(w);return GetForegroundWindow()==w;}
  public static void Stroke(IntPtr w,ushort code,bool ctrl,bool shift) {
    var i=new List<Input>(); if(ctrl)i.Add(I(17,0,0));if(shift)i.Add(I(16,0,0));
    uint ext=code>=33&&code<=40?1u:0u;
    i.Add(I(code,0,ext)); i.Add(I(code,0,ext|2));
    if(shift)i.Add(I(16,0,2));if(ctrl)i.Add(I(17,0,2));Send(w,i);
  }
  public static void Text(IntPtr w,string text) {
    var i=new List<Input>(); foreach(char c in text){i.Add(I(0,c,4));i.Add(I(0,c,6));}Send(w,i);
  }
  static AutomationElement Find(IntPtr w,string text,bool row) {
    var root=AutomationElement.FromHandle(w);
    if(root==null)return null;
    Condition cond=new PropertyCondition(AutomationElement.NameProperty,text);
    if(row) cond=new AndCondition(cond,new OrCondition(
      new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.ListItem),
      new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.DataItem)));
    var found = root.FindFirst(TreeScope.Descendants,cond);
    if(found==null && row) found=root.FindFirst(TreeScope.Descendants,new PropertyCondition(AutomationElement.NameProperty,text));
    return found;
  }
  public static bool Has(IntPtr w,string text,bool row) {
    var e=Find(w,text,row);return e!=null && !e.Current.IsOffscreen;
  }
  public static string Describe(IntPtr w) {
    var root=AutomationElement.FromHandle(w);
    if(root==null)return "";
    var lines=new List<string>();
    foreach(AutomationElement e in root.FindAll(TreeScope.Descendants,Condition.TrueCondition)) {
      if(lines.Count>=130)break;
      try{var c=e.Current;lines.Add(c.ControlType.ProgrammaticName+" | "+c.Name+" | "+c.IsOffscreen+" | "+c.BoundingRectangle);}
      catch(ElementNotAvailableException){}
    }
    return string.Join("\n",lines.ToArray());
  }
  public static void Click(IntPtr w,string name,bool row,bool twice) {
    var e=Find(w,name,row);if(e==null)throw new Exception("missing click target "+name);
    var b=e.Current.BoundingRectangle;if(b.IsEmpty||e.Current.IsOffscreen)throw new Exception("missing click rect");
    var p=new Point{X=(int)(b.Left+b.Width/(row?3:2)),Y=(int)(b.Top+b.Height/2)};
    if(GetAncestor(WindowFromPoint(p),2)!=w || !SetCursorPos(p.X,p.Y))throw new Exception("click target blocked");
    var list=new List<Input>{M(2),M(4)};
    if(twice){list.Add(M(2));list.Add(M(4));}
    Send(w,list);
  }
}
'@
[CompProbe]::Dpi()
function Until([scriptblock]$Probe,[string]$Why){
  $clock=[Diagnostics.Stopwatch]::StartNew()
  while($clock.Elapsed.TotalSeconds -lt 12) {
    try { if ($v=& $Probe){ return $v } } catch [System.Windows.Automation.ElementNotAvailableException] { }
    Start-Sleep -Milliseconds 35
  }
  throw $Why
}
function Key([IntPtr]$H,[System.UInt16]$Code,[switch]$Ctrl,[switch]$Shift){
  [CompProbe]::Stroke($H,$Code,$Ctrl.IsPresent,$Shift.IsPresent)
  Start-Sleep -Milliseconds 110
}
function Copy-Proof([IntPtr]$H,[string]$Expected,[string]$label){
  [System.Windows.Forms.Clipboard]::SetText('companion-test')
  Key $H 67 -Ctrl -Shift
  $null=Until { [System.Windows.Forms.Clipboard]::GetText() -ceq $Expected } "Wrong clipboard for $label"
  $report.checks[$label]=$true
}
function Shot([IntPtr]$H,[string]$Name){
  $r=New-Object 'CompProbe+Rect'
  if (![CompProbe]::GetWindowRect($H,[ref]$r)) {throw 'No window screenshot bounds'}
  $b=New-Object System.Drawing.Bitmap ($r.R-$r.L),($r.B-$r.T)
  $g=[System.Drawing.Graphics]::FromImage($b)
  try {
    $g.CopyFromScreen($r.L,$r.T,0,0,$b.Size)
    $b.Save((Join-Path $Out "$Name.png"),[System.Drawing.Imaging.ImageFormat]::Png)
  } finally {$g.Dispose();$b.Dispose()}
}
$spawned=@()
$h=[IntPtr]::Zero
try {
  $env:LOCALAPPDATA=Join-Path $owned 'local'
  $env:APPDATA=Join-Path $owned 'roaming'
  $find=Start-Process -FilePath $findExe -ArgumentList ('"' + $root + '"') -PassThru
  $spawned+=,$find
  $h=Until {
    $find.Refresh()
    if($find.MainWindowHandle -ne 0 -and [CompProbe]::Focus($find.MainWindowHandle,$find.Id)) {$find.MainWindowHandle}
  } 'Find did not open an owned foreground window'
  $null=Until { [CompProbe]::Has($h,'Enter · начать поиск',$false) } 'Find did not expose its rendered ready state'
  Start-Sleep -Milliseconds 200
  Shot $h 'find-standalone-start'
  $report.checks['Find owned window opened']=$true
  [CompProbe]::Text($h,'needle')
  Key $h 13
  $null=Until { [CompProbe]::Has($h,'needle-000.txt',$true) } 'Find search via input Enter did not expose first row'
  $report.checks['Find query Enter']=$true
  $report.FindDpi=[CompProbe]::GetDpiForWindow($h)
  # Query keeps Ctrl+C and ignores Copy path.
  Key $h 65 -Ctrl
  Key $h 67 -Ctrl
  $null=Until { [System.Windows.Forms.Clipboard]::GetText() -ceq 'needle' } 'Query lost its text Ctrl+C'
  Copy-Proof $h 'companion-test' 'Find no row shortcut in text field'
  Key $h 9
  Copy-Proof $h (Join-Path $root 'needle-000.txt') 'Find Tab enters one list stop'
  Key $h 40
  Copy-Proof $h (Join-Path $root 'needle-001.txt') 'Find ArrowDown'
  Shot $h 'find-keyboard-list'
  Key $h 35
  Copy-Proof $h (Join-Path $root 'needle-folder') 'Find End selects offscreen result'
  $null=Until { [CompProbe]::Has($h,'needle-folder',$true) } 'End did not reveal the offscreen last row'
  Key $h 13
  $null=Until { [CompProbe]::Has($h,'Path недоступен. Можно скопировать путь.',$false) } 'Find Enter did not dispatch selected folder'
  $report.checks['Find Enter dispatches selected result when standalone']=$true
  Key $h 36
  $null=Until { [CompProbe]::Has($h,'needle-000.txt',$true) } 'Home did not reveal first row'
  [CompProbe]::Click($h,'needle-002.txt',$true,$false)
  Copy-Proof $h (Join-Path $root 'needle-002.txt') 'Find single-click selects row'
  Key $h 9 -Shift
  Copy-Proof $h 'companion-test' 'Find reverse Tab leaves result scope'
  [void]$find.CloseMainWindow()
  if(!$find.WaitForExit(5000)){throw 'Find did not close'}

  $disk=Start-Process -FilePath $diskExe -ArgumentList ('"' + $root + '"') -PassThru
  $spawned+=,$disk
  $h=Until {
    $disk.Refresh()
    if($disk.MainWindowHandle -ne 0 -and [CompProbe]::Focus($disk.MainWindowHandle,$disk.Id)) {$disk.MainWindowHandle}
  } 'Disk did not open an owned foreground window'
  $null=Until { [CompProbe]::Has($h,'needle-folder',$true) } 'Disk did not scan fixture'
  $report.DiskDpi=[CompProbe]::GetDpiForWindow($h)
  foreach ($i in 1..2){Key $h 9}
  Copy-Proof $h (Join-Path $root 'needle-folder') 'Disk Tab enters one list stop'
  Key $h 40
  Copy-Proof $h (Join-Path $root 'needle-047.txt') 'Disk ArrowDown'
  Key $h 38
  Shot $h 'disk-keyboard-list'
  Key $h 13
  $null=Until { [CompProbe]::Has($h,'child.txt',$true) } 'Disk Enter did not drill down the selected directory'
  Copy-Proof $h 'companion-test' 'Disk refresh resets old selected index'
  Key $h 40
  Copy-Proof $h (Join-Path $root 'needle-folder/child.txt') 'Disk next folder keyboard result'
  Key $h 27
  Copy-Proof $h 'companion-test' 'Disk Escape clears selection'
  Key $h 9 -Shift
  Key $h 39
  Key $h 13
  $null=Until { [CompProbe]::Has($h,'needle-folder',$true) } 'Disk Up not reachable from keyboard in tab sequence'
  $report.checks['Disk keyboard Up']=$true
  [CompProbe]::Click($h,'needle-folder',$true,$true)
  $null=Until { [CompProbe]::Has($h,'child.txt',$true) } 'Disk mouse double-click did not open folder'
  $report.checks['Disk mouse double-click']=$true
  Shot $h 'disk-opened-folder'
} catch {
  $report.error=$_.Exception.Message
  $report.stack=$_.ScriptStackTrace
  if ($h -ne [IntPtr]::Zero) {
    try { Shot $h 'failure' } catch {}
    try { [CompProbe]::Describe($h) | Set-Content -LiteralPath (Join-Path $Out 'failure-uia.txt') -Encoding utf8 } catch {}
  }
  throw
} finally {
  foreach ($p in $spawned) {
    if(!$p.HasExited) { [void]$p.CloseMainWindow(); if(!$p.WaitForExit(3000)) { $p.Kill(); $p.WaitForExit() } }
  }
  $report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $Out 'results.json') -Encoding utf8
}
