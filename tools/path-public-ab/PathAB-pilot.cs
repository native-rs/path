// Read-only driver: owned top-level windows, Win32 keyboard/mouse input, visible UIA rows.
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows;
using System.Windows.Automation;

public static class PathAB {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left,Top,Right,Bottom; }
    [StructLayout(LayoutKind.Sequential)] struct MONITORINFO { public int CbSize; public RECT Monitor,Work; public int Flags; }
    public sealed class Viewport {
        public RECT Frame, Work;
        public PT Origin;
        public int Width,Height,Attempts,LastError;
        public uint Dpi;
        public bool Visible,Minimized,Maximized;
        public bool Contained() {
            return Visible&&!Minimized&&!Maximized&&Dpi>0&&Width>0&&Height>0&&
                Frame.Left>=Work.Left&&Frame.Top>=Work.Top&&Frame.Right<=Work.Right&&Frame.Bottom<=Work.Bottom;
        }
        public bool Matches(int width,int height,uint dpi,int tolerance) {
            return Contained()&&Dpi==dpi&&Math.Abs(Width-width)<=tolerance&&Math.Abs(Height-height)<=tolerance;
        }
    }
    [StructLayout(LayoutKind.Sequential)] public struct PT { public int X,Y; }
    [StructLayout(LayoutKind.Sequential)] struct MOUSE { public int dx,dy; public uint data,flags,time; public UIntPtr extra; }
    [StructLayout(LayoutKind.Sequential)] struct KEY { public ushort vk,scan; public uint flags,time; public UIntPtr extra; }
    [StructLayout(LayoutKind.Explicit)] struct UNION { [FieldOffset(0)] public MOUSE mouse; [FieldOffset(0)] public KEY key; }
    [StructLayout(LayoutKind.Sequential)] struct INPUT { public uint type; public UNION data; }
    delegate bool Callback(IntPtr hwnd,IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(Callback callback,IntPtr data);
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern bool IsIconic(IntPtr hwnd);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd,StringBuilder buffer,int len);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd,StringBuilder buffer,int len);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd,out uint pid);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd,out RECT rect);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr hwnd,out RECT rect);
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr hwnd,ref PT point);
    [DllImport("user32.dll")] static extern bool IsZoomed(IntPtr hwnd);
    [DllImport("user32.dll")] static extern bool ShowWindowAsync(IntPtr hwnd,int command);
    [DllImport("user32.dll")] static extern IntPtr MonitorFromWindow(IntPtr hwnd,uint flags);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern bool GetMonitorInfo(IntPtr monitor,ref MONITORINFO info);
    [DllImport("user32.dll",SetLastError=true)]
    static extern bool SetWindowPos(IntPtr hwnd,IntPtr insertAfter,int x,int y,int w,int h,uint flags);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll",SetLastError=true)] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x,int y);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(PT p);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h,uint flags);
    [DllImport("user32.dll",SetLastError=true)] static extern uint SendInput(uint count,INPUT[] values,int size);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr hwnd,uint msg,UIntPtr w,IntPtr l);

    public static void DpiAware() {
        if(SetThreadDpiAwarenessContext(new IntPtr(-4))==IntPtr.Zero)
            throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error(),"Could not enable per-monitor DPI coordinates for the benchmark thread");
    }
    public static IntPtr[] TopLevelWindows() {
        var result=new List<IntPtr>();
        EnumWindows((h,p)=>{ result.Add(h); return true; },IntPtr.Zero);
        return result.ToArray();
    }
    public static IntPtr[] Visible() {
        var result=new List<IntPtr>();
        EnumWindows((h,p)=>{ if(IsWindowVisible(h)&&!IsIconic(h)) result.Add(h); return true; },IntPtr.Zero);
        return result.ToArray();
    }
    public static int Owner(IntPtr hwnd) { uint pid; GetWindowThreadProcessId(hwnd,out pid); return (int)pid; }
    public static string Caption(IntPtr hwnd) { var s=new StringBuilder(512); GetWindowText(hwnd,s,s.Capacity); return s.ToString(); }
    public static string Class(IntPtr hwnd) { var s=new StringBuilder(256); GetClassName(hwnd,s,s.Capacity); return s.ToString(); }
    public static bool Focus(IntPtr hwnd) { SetForegroundWindow(hwnd); return GetForegroundWindow()==hwnd; }
    public static bool Close(IntPtr hwnd,int pid) {
        return IsWindow(hwnd)&&Owner(hwnd)==pid&&PostMessage(hwnd,0x10,UIntPtr.Zero,IntPtr.Zero);
    }
    public static Viewport ReadViewport(IntPtr hwnd) {
        var v=new Viewport();
        RECT client;
        var info=new MONITORINFO{CbSize=Marshal.SizeOf(typeof(MONITORINFO))};
        if(!GetWindowRect(hwnd,out v.Frame)||!GetClientRect(hwnd,out client)||
           !ClientToScreen(hwnd,ref v.Origin)||
           !GetMonitorInfo(MonitorFromWindow(hwnd,2),ref info)) return v;
        v.Work=info.Work;
        v.Width=client.Right-client.Left;
        v.Height=client.Bottom-client.Top;
        v.Dpi=GetDpiForWindow(hwnd);
        v.Visible=IsWindowVisible(hwnd);
        v.Minimized=IsIconic(hwnd);
        v.Maximized=IsZoomed(hwnd);
        return v;
    }
    public static Viewport FitClient(IntPtr hwnd,int pid,int width,int height,int tolerance) {
        var v=ReadViewport(hwnd);
        int error=0,attempt=0;
        bool requestedRestore=false;
        for(;attempt<12;attempt++) {
            // Callers verify newly opened HWND and exact fixture location first.
            if(!IsWindow(hwnd)||Owner(hwnd)!=pid||!v.Visible||v.Dpi==0) break;
            if(v.Minimized||v.Maximized) {
                if(!requestedRestore) {
                    ShowWindowAsync(hwnd,9); // SW_RESTORE, only this owned trial window
                    requestedRestore=true;
                }
            } else {
                int frameW=Math.Max(0,v.Frame.Right-v.Frame.Left-v.Width);
                int frameH=Math.Max(0,v.Frame.Bottom-v.Frame.Top-v.Height);
                int spareW=v.Work.Right-v.Work.Left-frameW;
                int spareH=v.Work.Bottom-v.Work.Top-frameH;
                if(spareW<1||spareH<1) break;
                int insetX=Math.Max(0,Math.Min(12,(spareW-width)/2));
                int insetY=Math.Max(0,Math.Min(12,(spareH-height)/2));
                int targetW=Math.Min(width,spareW-2*insetX);
                int targetH=Math.Min(height,spareH-2*insetY);
                if(v.Matches(targetW,targetH,v.Dpi,tolerance)) break;
                // Keep placement physical/DPI-aware and inside the actual monitor
                // work area. No activation or changes to another window or settings.
                if(!SetWindowPos(hwnd,IntPtr.Zero,v.Work.Left+insetX,v.Work.Top+insetY,
                   frameW+targetW,frameH+targetH,0x214)) error=Marshal.GetLastWin32Error();
            }
            v=ReadViewport(hwnd);
            if(v.Matches(width,height,v.Dpi,tolerance)) { attempt++; break; }
            System.Threading.Thread.Sleep(35);
            v=ReadViewport(hwnd);
        }
        v.Attempts=attempt;
        v.LastError=error;
        return v;
    }
    public static bool HasClientSize(IntPtr hwnd,int w,int h,uint dpi,int tolerance) {
        RECT r;
        return !IsZoomed(hwnd)&&!IsIconic(hwnd)&&GetDpiForWindow(hwnd)==dpi&&
            GetClientRect(hwnd,out r)&&Math.Abs((r.Right-r.Left)-w)<=tolerance&&
            Math.Abs((r.Bottom-r.Top)-h)<=tolerance;
    }
    public static PT? VisibleRow(IntPtr hwnd,string stem) {
        return VisibleRowExact(hwnd,stem,stem+".txt");
    }
    public static PT? VisibleRowExact(IntPtr hwnd,string first,string second) {
        if(!IsWindowVisible(hwnd)||IsIconic(hwnd)) return null;
        var root=AutomationElement.FromHandle(hwnd);
        if(root==null) return null;
        var name=new OrCondition(new PropertyCondition(AutomationElement.NameProperty,first),
                                 new PropertyCondition(AutomationElement.NameProperty,second));
        var type=new OrCondition(new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.ListItem),
                                 new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.DataItem));
        var elements=root.FindAll(TreeScope.Descendants,new AndCondition(name,type));
        RECT client; var origin=new PT();
        if(!GetClientRect(hwnd,out client)||!ClientToScreen(hwnd,ref origin)) return null;
        foreach(AutomationElement element in elements) {
            var c=element.Current; Rect box=c.BoundingRectangle;
            if(c.IsOffscreen||!c.IsEnabled||box.IsEmpty||box.Width<1||box.Height<1) continue;
            int x=(int)(Math.Max(box.Left,origin.X)+Math.Min(box.Right,origin.X+client.Right))/2;
            int y=(int)(box.Top+box.Height/2);
            if(x<origin.X||x>=origin.X+client.Right||y<origin.Y||y>=origin.Y+client.Bottom) continue;
            var point=new PT{X=x,Y=y};
            if(GetAncestor(WindowFromPoint(point),2)==hwnd) return point;
        }
        return null;
    }
    // Focus/visibility are not selection. Read the exact visible row's own SelectionItem provider.
    public static bool ExactRowSelected(IntPtr hwnd,string first,string second) {
        if(GetForegroundWindow()!=hwnd||!IsWindowVisible(hwnd)||IsIconic(hwnd)) return false;
        var root=AutomationElement.FromHandle(hwnd);
        if(root==null) return false;
        var name=new OrCondition(new PropertyCondition(AutomationElement.NameProperty,first),
                                 new PropertyCondition(AutomationElement.NameProperty,second));
        var type=new OrCondition(new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.ListItem),
                                 new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.DataItem));
        int visible=0, selected=0;
        foreach(AutomationElement element in root.FindAll(TreeScope.Descendants,new AndCondition(name,type))) {
            var current=element.Current;
            if(current.IsOffscreen||!current.IsEnabled||current.BoundingRectangle.IsEmpty) continue;
            visible++;
            object pattern;
            if(element.TryGetCurrentPattern(SelectionItemPattern.Pattern,out pattern)&&
               ((SelectionItemPattern)pattern).Current.IsSelected) selected++;
        }
        return visible==1&&selected==1;
    }
    public sealed class FixtureRow {
        public int Index;
        public PT Point;
        public bool SelectedOrFocused;
    }
    static class FixtureCondition { internal static readonly Condition Names=BuildFixtureNames(); }
    static Condition BuildFixtureNames() {
        // Bound discovery to the first 128 synthetic-name rows. At the pinned
        // Details viewport a Page Down at the bottom of the first page fits.
        var tests=new List<Condition>();
        for(int i=0;i<128;i++) {
            var stem="gate"+i.ToString("D6",System.Globalization.CultureInfo.InvariantCulture);
            tests.Add(new PropertyCondition(AutomationElement.NameProperty,stem));
            tests.Add(new PropertyCondition(AutomationElement.NameProperty,stem+".txt"));
        }
        var type=new OrCondition(new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.ListItem),
                                 new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.DataItem));
        return new AndCondition(type,new OrCondition(tests.ToArray()));
    }
    public static FixtureRow[] VisibleFixtureRows(IntPtr hwnd) {
        var result=new List<FixtureRow>();
        if(GetForegroundWindow()!=hwnd) return result.ToArray();
        var root=AutomationElement.FromHandle(hwnd);
        RECT client;
        var origin=new PT();
        if(root==null||!GetClientRect(hwnd,out client)||!ClientToScreen(hwnd,ref origin)) return result.ToArray();
        foreach(AutomationElement element in root.FindAll(TreeScope.Descendants,FixtureCondition.Names)) {
            var current=element.Current;
            var bounds=current.BoundingRectangle;
            if(current.IsOffscreen||!current.IsEnabled||bounds.IsEmpty||bounds.Width<1||bounds.Height<1||
               bounds.Top<origin.Y||bounds.Bottom>origin.Y+client.Bottom) continue;
            var name=current.Name;
            int index;
            if(name==null||!name.StartsWith("gate",StringComparison.Ordinal)||
               (name.Length!=10&&name.Length!=14)||!Int32.TryParse(name.Substring(4,6),out index)||index<0||index>=128) continue;
            var left=Math.Max(bounds.Left,origin.X);
            var right=Math.Min(bounds.Right,origin.X+client.Right);
            if(left>=right) continue;
            var point=new PT{X=(int)((left+right)/2),Y=(int)(bounds.Top+bounds.Height/2)};
            if(GetAncestor(WindowFromPoint(point),2)!=hwnd) continue;
            object pattern;
            var focused=current.HasKeyboardFocus||
                (element.TryGetCurrentPattern(SelectionItemPattern.Pattern,out pattern)&&((SelectionItemPattern)pattern).Current.IsSelected);
            result.Add(new FixtureRow{Index=index,Point=point,SelectedOrFocused=focused});
        }
        result.Sort((a,b)=>a.Point.Y.CompareTo(b.Point.Y));
        return result.ToArray();
    }
    // The automation Document may expose a different dispatch type (or be
    // absent) during navigation. Use the actual active browser/view instead.
    // COM slot order below follows shobjidl_core.h; only named query methods
    // and GetWindow are called.
    [ComImport,Guid("6D5140C1-7436-11CE-8034-00AA006009FA"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IShellServiceProvider {
        [PreserveSig] int QueryService(ref Guid service,ref Guid iid,[MarshalAs(UnmanagedType.Interface)] out IShellBrowser browser);
    }
    [ComImport,Guid("000214E2-0000-0000-C000-000000000046"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IShellBrowser {
        [PreserveSig] int GetWindow(out IntPtr hwnd);
        [PreserveSig] int ContextSensitiveHelp(int enterMode);
        [PreserveSig] int InsertMenusSB(IntPtr menu,IntPtr widths);
        [PreserveSig] int SetMenuSB(IntPtr menu,IntPtr oleMenu,IntPtr hwnd);
        [PreserveSig] int RemoveMenusSB(IntPtr menu);
        [PreserveSig] int SetStatusTextSB(IntPtr text);
        [PreserveSig] int EnableModelessSB(int enable);
        [PreserveSig] int TranslateAcceleratorSB(IntPtr message,ushort id);
        [PreserveSig] int BrowseObject(IntPtr pidl,uint flags);
        [PreserveSig] int GetViewStateStream(uint mode,out IntPtr stream);
        [PreserveSig] int GetControlWindow(uint id,out IntPtr hwnd);
        [PreserveSig] int SendControlMsg(uint id,uint message,UIntPtr w,IntPtr l,out IntPtr result);
        [PreserveSig] int QueryActiveShellView([MarshalAs(UnmanagedType.Interface)] out IShellView view);
    }
    [ComImport,Guid("000214E3-0000-0000-C000-000000000046"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IShellView {
        [PreserveSig] int GetWindow(out IntPtr hwnd);
    }
    [ComImport,Guid("CDE725B0-CCC9-4519-917E-325D72FAB4CE"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IFolderView {
        [PreserveSig] int GetCurrentViewMode(out uint mode);
    }
    public static uint ExplorerViewMode(object dispatch,IntPtr hwnd) {
        try {
            var service=dispatch as IShellServiceProvider;
            if(service==null) return 0;
            var top=new Guid("4C96BE40-915C-11CF-99D3-00AA004AE837"); // SID_STopLevelBrowser
            var iid=typeof(IShellBrowser).GUID;
            IShellBrowser browser;
            if(service.QueryService(ref top,ref iid,out browser)<0||browser==null) return 0;
            IShellView view;
            IntPtr child;
            if(browser.QueryActiveShellView(out view)<0||view==null||view.GetWindow(out child)<0||
               !IsWindowVisible(child)||GetAncestor(child,2)!=hwnd) return 0;
            var folder=view as IFolderView;
            uint mode;
            return folder!=null&&folder.GetCurrentViewMode(out mode)>=0 ? mode : 0;
        } catch(COMException) { return 0; }
          catch(InvalidCastException) { return 0; }
    }
    // Fallback when the native shell provider reports no mode. Not just a
    // caption, or proof that a shortcut was sent: three visible horizontally
    // aligned file headers directly above the verified first data row.
    public static int ExplorerDetailsColumns(IntPtr hwnd,PT firstRow) {
        var root=AutomationElement.FromHandle(hwnd);
        if(root==null) return 0;
        RECT client;
        var origin=new PT();
        if(!GetClientRect(hwnd,out client)||!ClientToScreen(hwnd,ref origin)) return 0;
        double scale=GetDpiForWindow(hwnd)/96.0;
        var items=root.FindAll(TreeScope.Descendants,
            new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.HeaderItem));
        var columns=new List<Rect>();
        foreach(AutomationElement item in items) {
            var c=item.Current; var r=c.BoundingRectangle;
            if(c.IsOffscreen||!c.IsEnabled||String.IsNullOrWhiteSpace(c.Name)||r.IsEmpty||
                r.Width<10*scale||r.Height<8*scale||r.Bottom>firstRow.Y||
                firstRow.Y-r.Bottom>38*scale||r.Left<origin.X||r.Top<origin.Y||
                r.Right>origin.X+client.Right) continue;
            var point=new PT{X=(int)(r.Left+r.Width/2),Y=(int)(r.Top+r.Height/2)};
            if(GetAncestor(WindowFromPoint(point),2)==hwnd) columns.Add(r);
        }
        columns.Sort((a,b)=>a.Left.CompareTo(b.Left));
        int max=0;
        for(int i=0;i<columns.Count;i++) {
            var a=columns[i];
            int count=1;
            double right=a.Right;
            for(int j=i+1;j<columns.Count;j++) {
                var b=columns[j];
                if(Math.Abs(a.Top-b.Top)>3*scale||Math.Abs(a.Bottom-b.Bottom)>3*scale||b.Left<right-2*scale) continue;
                count++; right=b.Right;
            }
            if(firstRow.X>=a.Left&&firstRow.X<right) max=Math.Max(max,count);
        }
        return max;
    }
    static INPUT Key(ushort vk,ushort code,uint flags) {
        return new INPUT{type=1,data=new UNION{key=new KEY{vk=vk,scan=code,flags=flags}}};
    }
    static void Send(IntPtr hwnd,INPUT[] values) {
        if(GetForegroundWindow()!=hwnd) throw new InvalidOperationException("Benchmark window lost foreground; no input sent");
        if(SendInput((uint)values.Length,values,Marshal.SizeOf(typeof(INPUT)))!=values.Length)
            throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
    }
    public static void Click(IntPtr hwnd,PT p) {
        if(GetAncestor(WindowFromPoint(p),2)!=hwnd||!SetCursorPos(p.X,p.Y))
            throw new InvalidOperationException("Benchmark point is covered; no input sent");
        Send(hwnd,new[]{new INPUT{data=new UNION{mouse=new MOUSE{flags=2}}},new INPUT{data=new UNION{mouse=new MOUSE{flags=4}}}});
    }
    public static void Address(IntPtr hwnd,string path) {
        var list=new List<INPUT>{Key(0x11,0,0),Key(0x4c,0,0),Key(0x4c,0,2),Key(0x11,0,2)};
        Send(hwnd,list.ToArray());
        System.Threading.Thread.Sleep(60);
        list.Clear();
        foreach(char c in path) { list.Add(Key(0,c,4)); list.Add(Key(0,c,6)); }
        Send(hwnd,list.ToArray());
    }
    public static void F5(IntPtr hwnd) { Send(hwnd,new[]{Key(0x74,0,0),Key(0x74,0,2)}); }
    public static void RefreshThenTab(IntPtr hwnd) {
        Send(hwnd,new[]{Key(0x74,0,0),Key(0x74,0,2),Key(0x11,0,0),Key(0x54,0,0),Key(0x54,0,2),Key(0x11,0,2)});
    }
    public static void PreviousTab(IntPtr hwnd) {
        Send(hwnd,new[]{Key(0x11,0,0),Key(0x10,0,0),Key(9,0,0),Key(9,0,2),Key(0x10,0,2),Key(0x11,0,2)});
    }
    public static void Filter(IntPtr hwnd,string filter) {
        Send(hwnd,new[]{Key(0x11,0,0),Key(0x10,0,0),Key(0x46,0,0),Key(0x46,0,2),Key(0x10,0,2),Key(0x11,0,2)});
        System.Threading.Thread.Sleep(120);
        var list=new List<INPUT>();
        foreach(char c in filter) { list.Add(Key(0,c,4)); list.Add(Key(0,c,6)); }
        Send(hwnd,list.ToArray());
    }
    public static void MakeFiles(string directory,int count) {
        if(count!=100000 || !System.IO.Directory.Exists(directory) || System.IO.Path.GetFileName(directory)!="gate-large")
            throw new InvalidOperationException("Bad fixture root");
        for(int i=0;i<count;i++) {
            var name="gate"+i.ToString("D6")+(i%5==0?"-keep":"")+".txt";
            System.IO.File.WriteAllBytes(System.IO.Path.Combine(directory,name),new byte[i%17]);
        }
    }
    public static void Details(IntPtr hwnd) {
        Send(hwnd,new[]{Key(0x11,0,0),Key(0x10,0,0),Key(0x36,0,0),
            Key(0x36,0,2),Key(0x10,0,2),Key(0x11,0,2)});
    }
    public static void Enter(IntPtr hwnd) { Send(hwnd,new[]{Key(0x0d,0,0),Key(0x0d,0,2)}); }
    public static void PageDown(IntPtr hwnd) { Send(hwnd,new[]{Key(0x22,0,1),Key(0x22,0,3)}); }
    [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)] struct INFO_OVERLAY {
        public IntPtr hIcon;
        public int index;
        public uint attrs;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst=260)] public string name;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst=80)] public string kind;
    }
    [DllImport("shell32.dll",CharSet=CharSet.Unicode)] static extern IntPtr SHGetFileInfo(string path,uint attrs,ref INFO_OVERLAY info,uint size,uint flags);
    [DllImport("user32.dll")] static extern bool DestroyIcon(IntPtr icon);
    public static int ShellBadge(string path) {
        var info=new INFO_OVERLAY();
        const uint flags=0x100u|0x20u|0x40u|1u; // ICON | ADDOVERLAYS | OVERLAYINDEX | SMALLICON
        var ret=SHGetFileInfo(path,0,ref info,(uint)Marshal.SizeOf(typeof(INFO_OVERLAY)),flags);
        if(info.hIcon!=IntPtr.Zero) DestroyIcon(info.hIcon);
        return ret==IntPtr.Zero ? -1 : (info.index>>24)&255;
    }
    public static void Layout(IntPtr hwnd,ushort digit) {
        Send(hwnd,new[]{Key(0x11,0,0),Key(0x10,0,0),Key(digit,0,0),Key(digit,0,2),Key(0x10,0,2),Key(0x11,0,2)});
    }
    public static void End(IntPtr hwnd) { Send(hwnd,new[]{Key(0x23,0,1),Key(0x23,0,3)}); }
    public static void Home(IntPtr hwnd) { Send(hwnd,new[]{Key(0x24,0,1),Key(0x24,0,3)}); }


    public sealed class BoundedObservation {
        // Only Done crosses threads before the caller reads the other fields.
        public volatile bool Done;
        public PT? Point;
        public bool Selected;
        public double AtMs;
        public string Error;
    }
    public static BoundedObservation ProbeRow(IntPtr hwnd,int pid,string title,string a,string b,
                                               System.Diagnostics.Stopwatch since,int maxMs,bool selected) {
        var r=new BoundedObservation();
        var th=new System.Threading.Thread(()=>{
            var end=System.Diagnostics.Stopwatch.StartNew();
            try {
                while(end.ElapsedMilliseconds<maxMs) {
                    if(Owner(hwnd)!=pid) break;
                    if(Caption(hwnd).Contains(title)) {
                        if(selected) {
                            if(ExactRowSelected(hwnd,a,b)) {
                                r.Selected=true;
                                r.AtMs=since.Elapsed.TotalMilliseconds;
                                return;
                            }
                        } else {
                            var p=VisibleRowExact(hwnd,a,b);
                            if(p.HasValue) {
                                r.Point=p;
                                r.AtMs=since.Elapsed.TotalMilliseconds;
                                return;
                            }
                        }
                    }
                    System.Threading.Thread.Sleep(24);
                }
            } catch(Exception e) { r.Error=e.GetType().Name; }
            finally { r.Done=true; }
        });
        // A provider can block COM even beyond the poll budget. This worker sends no input,
        // never controls termination, and does not keep the QA host alive.
        th.IsBackground=true;
        th.SetApartmentState(System.Threading.ApartmentState.STA);
        th.Start();
        return r;
    }
    public static void MoveBenchCursor(IntPtr hwnd,int pid,int x,int y) {
        var p=new PT{X=x,Y=y};
        if(Owner(hwnd)!=pid||GetForegroundWindow()!=hwnd||GetAncestor(WindowFromPoint(p),2)!=hwnd)
            throw new InvalidOperationException("Cursor destination is not in owned Path");
        if(!SetCursorPos(x,y)) throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
    }
    [StructLayout(LayoutKind.Sequential)] struct STARTUPINFO {
        public int cb; public IntPtr reserved,desktop,title; public int x,y,cx,cy,cols,rows,fill,flags;
        public short show,reserved2; public IntPtr reserved3,inHandle,outHandle,errHandle;
    }
    [StructLayout(LayoutKind.Sequential)] struct PROCINFO { public IntPtr process,thread; public int id,tid; }
    [StructLayout(LayoutKind.Sequential)] struct JobTimes {
        public long user,kernel,periodUser,periodKernel;
        public uint faults,total,active,terminated;
    }
    [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)]
    static extern bool CreateProcess(string app,StringBuilder cmd,IntPtr pa,IntPtr ta,bool inherit,uint flags,
        IntPtr environment,string currentDirectory,ref STARTUPINFO start,out PROCINFO pi);
    [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)] static extern IntPtr CreateJobObject(IntPtr attr,string name);
    [DllImport("kernel32.dll",SetLastError=true)] static extern bool AssignProcessToJobObject(IntPtr job,IntPtr process);
    [DllImport("kernel32.dll",SetLastError=true)] static extern bool QueryInformationJobObject(IntPtr job,int info,IntPtr data,int length,IntPtr returned);
    [DllImport("kernel32.dll",SetLastError=true)] static extern uint ResumeThread(IntPtr thread);
    [DllImport("kernel32.dll",SetLastError=true)] static extern bool TerminateJobObject(IntPtr job,uint code);
    [DllImport("kernel32.dll",SetLastError=true)] static extern bool TerminateProcess(IntPtr process,uint code);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);

    public sealed class PathJob : IDisposable {
        IntPtr handle, originalProcess;
        bool verifiedEmpty;
        public int Id { get; private set; }

        public static PathJob Start(string exe, string folder, string[] variables, string arkeArgs) {
            // Only the exact Path candidate and .72 release, hash-checked by PowerShell.
            var temp=Environment.GetEnvironmentVariable("NATIVE_PILOT_NTFS_TEMP");
            if(Environment.GetEnvironmentVariable("RUNNER_ENVIRONMENT")!="github-hosted" || String.IsNullOrEmpty(temp))
                throw new InvalidOperationException("Only hosted disposable QA");
            var root=System.IO.Path.Combine(temp,"native-path-overlay-functional");
            var fullExe=System.IO.Path.GetFullPath(exe);
            var stock=System.IO.Path.Combine(root,"pathpkg","current","Path.exe");
            var cand=System.IO.Path.Combine(root,"candidate","current","Path.exe");
            var allowedFolder=System.IO.Path.Combine(root,"owned-a");
            if((!fullExe.Equals(stock,StringComparison.OrdinalIgnoreCase) && !fullExe.Equals(cand,StringComparison.OrdinalIgnoreCase))
               || !System.IO.Path.GetFullPath(folder).Equals(allowedFolder,StringComparison.OrdinalIgnoreCase)
               || !String.IsNullOrEmpty(arkeArgs))
                throw new InvalidOperationException("Invalid exact functional Path fixture launch");
            var env=new SortedDictionary<string,string>(StringComparer.OrdinalIgnoreCase);
            // Do not hand Actions or tool credentials to either executable.
            foreach(string key in new[]{"SystemRoot","windir","SystemDrive","ComSpec","PATH","APPDATA","LOCALAPPDATA",
                "USERPROFILE","TEMP","TMP","USERNAME","USERDOMAIN","HOMEDRIVE","HOMEPATH","PROGRAMFILES","PROGRAMFILES(X86)",
                "ProgramW6432","PROGRAMDATA","PUBLIC","PROCESSOR_ARCHITECTURE","NUMBER_OF_PROCESSORS"}) {
                var value=Environment.GetEnvironmentVariable(key); if(value!=null) env[key]=value;
            }
            foreach(string e in variables) { int i=e.IndexOf('='); env[e.Substring(0,i)]=e.Substring(i+1); }
            var block=new StringBuilder(); foreach(var e in env) block.Append(e.Key).Append('=').Append(e.Value).Append('\0'); block.Append('\0');
            var ptr=Marshal.StringToHGlobalUni(block.ToString());
            IntPtr job=CreateJobObject(IntPtr.Zero,null);
            PROCINFO p=new PROCINFO();
            try {
                if(job==IntPtr.Zero) throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
                var si=new STARTUPINFO{cb=Marshal.SizeOf(typeof(STARTUPINFO))};
                var cmd=new StringBuilder("\""+exe+"\" "+(String.IsNullOrEmpty(arkeArgs)?"":arkeArgs+" ")+"\""+folder+"\"");
                if(!CreateProcess(exe,cmd,IntPtr.Zero,IntPtr.Zero,false,0x404,ptr,System.IO.Path.GetDirectoryName(exe),ref si,out p))
                    throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
                if(!AssignProcessToJobObject(job,p.process)||ResumeThread(p.thread)==0xffffffff)
                    throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
                var result=new PathJob{handle=job,originalProcess=p.process,Id=p.id}; job=IntPtr.Zero; p.process=IntPtr.Zero;
                return result;
            } finally {
                if(job!=IntPtr.Zero) {
                    if(p.process!=IntPtr.Zero) TerminateProcess(p.process,124); // Own suspended Path process only.
                    CloseHandle(job);
                }
                if(p.process!=IntPtr.Zero) CloseHandle(p.process);
                if(p.thread!=IntPtr.Zero) CloseHandle(p.thread);
                Marshal.FreeHGlobal(ptr);
            }
        }

        [DllImport("kernel32.dll",SetLastError=true)] static extern bool GetExitCodeProcess(IntPtr process,out uint code);
        public uint OriginalExitCode() {
            uint code;
            if(originalProcess==IntPtr.Zero||!GetExitCodeProcess(originalProcess,out code))
                throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
            return code;
        }
        public double CpuMilliseconds() {
            int n=Marshal.SizeOf(typeof(JobTimes)); IntPtr mem=Marshal.AllocHGlobal(n);
            try {
                if(!QueryInformationJobObject(handle,1,mem,n,IntPtr.Zero))
                    throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
                var t=(JobTimes)Marshal.PtrToStructure(mem,typeof(JobTimes));
                return (t.user+t.kernel)/10000.0;
            } finally { Marshal.FreeHGlobal(mem); }
        }
        public int[] Pids() {
            int n=8+IntPtr.Size*256; IntPtr mem=Marshal.AllocHGlobal(n);
            try {
                if(!QueryInformationJobObject(handle,3,mem,n,IntPtr.Zero))
                    throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
                int count=Marshal.ReadInt32(mem,4);
                if(count<0||count>256) throw new InvalidOperationException("Invalid Path job PID count");
                var ids=new int[count]; for(int i=0;i<count;i++) ids[i]=Marshal.ReadIntPtr(mem,8+i*IntPtr.Size).ToInt32();
                return ids;
            } finally { Marshal.FreeHGlobal(mem); }
        }
        // The anonymous kernel Job is the ownership boundary, not a process name or re-used PID.
        public int[] StopAndWait(int timeoutMs) {
            if(handle==IntPtr.Zero || timeoutMs<1 || timeoutMs>10000)
                throw new InvalidOperationException("Invalid owned job or wait bound");
            int[] prior=Pids();
            bool stopped=TerminateJobObject(handle,0);
            int stopError=stopped ? 0 : Marshal.GetLastWin32Error();
            int size=Marshal.SizeOf(typeof(JobTimes));
            IntPtr mem=Marshal.AllocHGlobal(size);
            var clock=System.Diagnostics.Stopwatch.StartNew();
            try {
                do {
                    if(!QueryInformationJobObject(handle,1,mem,size,IntPtr.Zero))
                        throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
                    var accounting=(JobTimes)Marshal.PtrToStructure(mem,typeof(JobTimes));
                    if(accounting.active==0 && Pids().Length==0) {
                        verifiedEmpty=true;
                        return prior;
                    }
                    if(!stopped) throw new System.ComponentModel.Win32Exception(stopError);
                    System.Threading.Thread.Sleep(35);
                } while(clock.ElapsedMilliseconds<timeoutMs);
                throw new TimeoutException("The private Path Job was not proven empty after bounded termination");
            } finally { Marshal.FreeHGlobal(mem); }
        }
        public void Dispose() {
            if(handle==IntPtr.Zero) return;
            if(!verifiedEmpty) TerminateJobObject(handle,0); // Fallback still touches only our anonymous job.
            CloseHandle(handle); handle=IntPtr.Zero;
            if(originalProcess!=IntPtr.Zero) CloseHandle(originalProcess);
            originalProcess=IntPtr.Zero;
        }
    }

    public static void PilotAddress(IntPtr hwnd,string path) {
        Send(hwnd,new[]{Key(0x11,0,0),Key(0x4c,0,0),Key(0x4c,0,2),Key(0x11,0,2)});
        System.Threading.Thread.Sleep(125);
        var list=new List<INPUT>{Key(0x11,0,0),Key(0x41,0,0),Key(0x41,0,2),Key(0x11,0,2)};
        foreach(char c in path) { list.Add(Key(0,c,4)); list.Add(Key(0,c,6)); }
        Send(hwnd,list.ToArray());
    }
    public sealed class PilotState {
        public volatile bool Done;
        public volatile int X,Y,Progress;
        public int Left,Top,Right,Bottom;
        public int Iterations,Headers;
        public double FirstRow=-1,SelectedRow=-1,FullCount=-1;
        public string Error;
        public string FullText;
    }
    static bool IsPilotRow(string name,string stem) {
        return name==stem || name==stem+".txt" || (name!=null &&
          (name.StartsWith(stem+", ",StringComparison.Ordinal) || name.StartsWith(stem+".txt, ",StringComparison.Ordinal)));
    }
    static bool PilotCountText(string label) {
        if(String.IsNullOrEmpty(label)) return false;
        return System.Text.RegularExpressions.Regex.IsMatch(label,@"(?<!\d)100[ ,.\u00a0\u202f]?000\s+(?:items?|elements?|элементов)(?![\p{L}])",
            System.Text.RegularExpressions.RegexOptions.IgnoreCase | System.Text.RegularExpressions.RegexOptions.CultureInvariant);
    }
    public static PilotState PilotWatch(IntPtr h,int pid,string stem,string caption,
                                       System.Diagnostics.Stopwatch since,int duration,bool full) {
        var s=new PilotState();
        var worker=new System.Threading.Thread(()=>{
            try {
                DpiAware();
                var bound=System.Diagnostics.Stopwatch.StartNew();
                while(bound.ElapsedMilliseconds<duration && Owner(h)==pid) {
                    if(GetForegroundWindow()!=h || !Caption(h).Contains(caption)) {
                        System.Threading.Thread.Sleep(16); continue;
                    }
                    var root=AutomationElement.FromHandle(h);
                    if(root==null || Owner(h)!=pid) break;
                    Condition cond=new OrCondition(new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.ListItem),
                        new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.DataItem),
                        new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.HeaderItem),
                        new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.Text),
                        new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.StatusBar));
                    var collection=root.FindAll(TreeScope.Descendants,cond);
                    if(bound.ElapsedMilliseconds>duration || collection.Count>512) break;
                    int headers=0; bool ready=false;
                    string countText=null;
                    var vp=ReadViewport(h);
                    foreach(AutomationElement row in collection){
                        var c=row.Current;
                        if(c.ProcessId!=pid || c.IsOffscreen || c.BoundingRectangle.IsEmpty) continue;
                        var r=c.BoundingRectangle;
                        int x=(int)(r.Left+r.Width/2),y=(int)(r.Top+r.Height/2);
                        if(x<vp.Origin.X || y<vp.Origin.Y || x>=vp.Origin.X+vp.Width || y>=vp.Origin.Y+vp.Height)
                            continue;
                        if(c.ControlType==ControlType.HeaderItem) {headers++;continue;}
                        if(c.ControlType==ControlType.StatusBar || c.ControlType==ControlType.Text){
                            if(full && y>=vp.Origin.Y+vp.Height-88 && PilotCountText(c.Name) &&
                               GetAncestor(WindowFromPoint(new PT{X=x,Y=y}),2)==h) countText=c.Name;
                            continue;
                        }
                        if(!c.IsEnabled || !IsPilotRow(c.Name,stem) ||
                           GetAncestor(WindowFromPoint(new PT{X=x,Y=y}),2)!=h) continue;
                        ready=true;
                        if(s.FirstRow<0){
                            s.X=x;s.Y=y;s.Left=(int)r.Left;s.Top=(int)r.Top;s.Right=(int)r.Right;s.Bottom=(int)r.Bottom;s.FirstRow=since.Elapsed.TotalMilliseconds;
                            System.Threading.Thread.MemoryBarrier();s.Progress=1;
                        }
                        object p;
                        if(s.SelectedRow<0&&row.TryGetCurrentPattern(SelectionItemPattern.Pattern,out p)&&
                           ((SelectionItemPattern)p).Current.IsSelected)
                            s.SelectedRow=since.Elapsed.TotalMilliseconds;
                    }
                    s.Headers=Math.Max(s.Headers,headers);
                    s.Iterations++;
                    if(ready&&countText!=null&&s.FullCount<0){
                        s.FullText=countText;s.FullCount=since.Elapsed.TotalMilliseconds;
                    }
                    if(!full&&ready) break;
                    if(s.SelectedRow>=0&&s.FullCount>=0) break;
                    System.Threading.Thread.Sleep(25);
                }
            } catch(Exception e) {s.Error=e.GetType().Name;}
            finally {s.Done=true;}
        });
        worker.IsBackground=true;
        worker.SetApartmentState(System.Threading.ApartmentState.STA);
        worker.Start();
        return s;
    }
}
