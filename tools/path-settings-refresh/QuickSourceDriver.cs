// Read-only driver: owned top-level windows, Win32 keyboard/mouse input, visible UIA rows.
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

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
    static INPUT Key(ushort vk,ushort code,uint flags) {
        return new INPUT{type=1,data=new UNION{key=new KEY{vk=vk,scan=code,flags=flags}}};
    }
    static void Send(IntPtr hwnd,INPUT[] values) {
        if(GetForegroundWindow()!=hwnd) throw new InvalidOperationException("Benchmark window lost foreground; no input sent");
        if(SendInput((uint)values.Length,values,Marshal.SizeOf(typeof(INPUT)))!=values.Length)
            throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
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
        IntPtr handle;
        bool verifiedEmpty;
        public int Id { get; private set; }

        public static PathJob Start(string exe, string folder, string[] variables, string arkeArgs) {
            // Only the two official release images, checked in PowerShell before starting this disposable fixture.
            var baseName=System.IO.Path.GetFileName(exe).ToLowerInvariant();
            var root=System.IO.Path.Combine(Environment.GetEnvironmentVariable("NATIVE_PILOT_NTFS_TEMP"),"native-path-arke-pilot")+System.IO.Path.DirectorySeparatorChar;
            if(baseName!="path.exe" || !System.IO.Path.GetFullPath(exe).StartsWith(root,StringComparison.OrdinalIgnoreCase) ||
               !System.IO.Path.GetFullPath(folder).Equals(root+"gate-source",StringComparison.OrdinalIgnoreCase) ||
               !String.IsNullOrEmpty(arkeArgs))
                throw new InvalidOperationException("Invalid isolated Path fixture launch");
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
                var result=new PathJob{handle=job,Id=p.id}; job=IntPtr.Zero;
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
        }
    }


    public static void QuickHotkey(IntPtr h,int pid) {
        if(Owner(h)!=pid || GetForegroundWindow()!=h || !Caption(h).Contains("gate-source"))
            throw new InvalidOperationException("No owned Path input");
        Send(h,new[]{Key(0x12,0,0),Key(0x20,0,0),Key(0x20,0,2),Key(0x12,0,2)});
    }
    public static void ResultQuery(IntPtr h,int pid,string query) {
        if(Owner(h)!=pid || GetForegroundWindow()!=h || Class(h)=="#32768" ||
            (query!="notepad" && query!="mouse"))
            throw new InvalidOperationException("No allowed Quick Search input");
        var list=new List<INPUT>();
        foreach(char ch in query){list.Add(Key(0,ch,4));list.Add(Key(0,ch,6));}
        Send(h,list.ToArray());
    }
// Extra actions for a test-owned Quick Search popup, never keyboard input to another process.
    static void RequirePopup(IntPtr h,int pid) {
        var v=ReadViewport(h);
        if(Owner(h)!=pid || GetForegroundWindow()!=h || Class(h)=="#32768" ||
           !v.Contained() || v.Width<525 || v.Width>780 || Caption(h).Contains("gate-source"))
            throw new InvalidOperationException("Only the exact foreground Quick Search popup can receive input.");
    }
    public static void PopupKey(IntPtr h,int pid,int key) {
        RequirePopup(h,pid);
        if(key!=13 && key!=27 && key!=40 && key!=119)
            throw new InvalidOperationException("Input key not allowlisted.");
        Send(h,new[]{Key((ushort)key,0,0),Key((ushort)key,0,2)});
    }
    public static void PopupSelectText(IntPtr h,int pid) {
        RequirePopup(h,pid);
        Send(h,new[]{Key(0x11,0,0),Key(0x41,0,0),Key(0x41,0,2),Key(0x11,0,2)});
    }
    public static void PopupFocusInput(IntPtr h,int pid) {
        RequirePopup(h,pid);
        var v=ReadViewport(h);
        int x=v.Origin.X+v.Width/3, y=v.Origin.Y+Math.Min(27,v.Height/3);
        if(!SetCursorPos(x,y)||GetAncestor(WindowFromPoint(new PT { X=x, Y=y }),2)!=h||Owner(h)!=pid)
            throw new InvalidOperationException("Input focus click would leave the owned popup.");
        Send(h,new[]{new INPUT{type=0,data=new UNION{mouse=new MOUSE{flags=2}}},
                     new INPUT{type=0,data=new UNION{mouse=new MOUSE{flags=4}}}});
    }
}
