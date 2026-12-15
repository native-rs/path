// Read-only thread accounting for an exact process launched by the isolated fixture.
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.Globalization;
using System.Runtime.InteropServices;

public static class PathThreadProbe {
    const uint ThreadQueryLimited = 0x0800;
    [StructLayout(LayoutKind.Sequential)] struct FileTime {
        public uint Low, High;
        public long Ticks { get { return (long)(((ulong)High << 32) | Low); } }
    }
    [DllImport("kernel32.dll", SetLastError=true)] static extern IntPtr OpenThread(uint access, bool inherit, uint id);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll")] static extern uint GetProcessIdOfThread(IntPtr thread);
    [DllImport("kernel32.dll", SetLastError=true)] static extern bool GetThreadTimes(IntPtr handle, out FileTime created, out FileTime exited, out FileTime kernel, out FileTime user);
    [DllImport("kernel32.dll", SetLastError=true)] static extern bool GetProcessTimes(IntPtr handle, out FileTime created, out FileTime exited, out FileTime kernel, out FileTime user);
    [DllImport("kernel32.dll")] static extern bool QueryThreadCycleTime(IntPtr thread, out ulong cycles);
    [DllImport("kernel32.dll")] static extern int GetThreadDescription(IntPtr thread, out IntPtr name);
    [DllImport("kernel32.dll")] static extern IntPtr LocalFree(IntPtr pointer);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr handle, out uint pid);

    public sealed class Clock {
        public string CreationFileTime { get; set; }
        public long User100ns { get; set; }
        public long Kernel100ns { get; set; }
    }
    public sealed class Sample {
        public int Tid { get; set; }
        public string CreationFileTime { get; set; }
        public string Description { get; set; }
        public string Role { get; set; }
        public long User100ns { get; set; }
        public long Kernel100ns { get; set; }
        public ulong? Cycles { get; set; }
        public bool ExitedAtSample { get; set; }
    }
    public sealed class Snapshot {
        public int Pid { get; set; }
        public uint UiTid { get; set; }
        public string StartedUtc { get; set; }
        public string EndedUtc { get; set; }
        public double ProbeWallMs { get; set; }
        public int[] UnreadableTids { get; set; }
        public Sample[] Threads { get; set; }
        public Clock ProcessBefore { get; set; }
        public Clock ProcessAfter { get; set; }
    }
    static Clock ProcessClock(IntPtr handle) {
        FileTime born, exited, kernel, user;
        if(!GetProcessTimes(handle, out born, out exited, out kernel, out user))
            throw new Win32Exception(Marshal.GetLastWin32Error());
        if(exited.Ticks!=0) throw new InvalidOperationException("Owned process exited during the capture");
        return new Clock { CreationFileTime=born.Ticks.ToString(CultureInfo.InvariantCulture), User100ns=user.Ticks, Kernel100ns=kernel.Ticks };
    }
    static string Name(IntPtr thread) {
        IntPtr pointer;
        int result=GetThreadDescription(thread,out pointer);
        try { return result>=0 && pointer!=IntPtr.Zero ? Marshal.PtrToStringUni(pointer) : null; }
        finally { if(pointer!=IntPtr.Zero) LocalFree(pointer); }
    }
    static string Role(string description, uint tid, uint ui) {
        if(tid==ui) return "main_ui";
        switch(description) {
        case "rf-indexer": return "indexer";
        case "ui-watch": return "ui_watch";
        case "rf-removal": return "volume_removal";
        default: return String.IsNullOrEmpty(description) ? "unnamed" : "other_named";
        }
    }
    public static Snapshot Capture(Process owned, IntPtr window) {
        uint owner;
        uint ui=GetWindowThreadProcessId(window,out owner);
        if(ui==0 || owner!=(uint)owned.Id || owned.HasExited)
            throw new InvalidOperationException("The quiet fixture window is not owned by the live Path process");
        var snapshot=new Snapshot { Pid=owned.Id, UiTid=ui, StartedUtc=DateTime.UtcNow.ToString("o") };
        var elapsed=Stopwatch.StartNew();
        IntPtr process=owned.Handle; // caller keeps the same Process/handle for all three snapshots
        snapshot.ProcessBefore=ProcessClock(process);
        owned.Refresh();
        var threads=new List<Sample>();
        var unavailable=new List<int>();
        foreach(ProcessThread item in owned.Threads) {
            using(item) {
                int tid=item.Id;
                IntPtr thread=OpenThread(ThreadQueryLimited,false,(uint)tid);
                if(thread==IntPtr.Zero) { unavailable.Add(tid); continue; }
                try {
                    FileTime born, exited, kernel, user;
                    if(GetProcessIdOfThread(thread)!=(uint)owned.Id || !GetThreadTimes(thread,out born,out exited,out kernel,out user)) {
                        unavailable.Add(tid); continue; // never sample a reused TID from a different owner
                    }
                    string description=Name(thread);
                    ulong cycles;
                    bool haveCycles=QueryThreadCycleTime(thread,out cycles);
                    threads.Add(new Sample { Tid=tid, CreationFileTime=born.Ticks.ToString(CultureInfo.InvariantCulture),
                        Description=description, Role=Role(description,(uint)tid,ui), User100ns=user.Ticks, Kernel100ns=kernel.Ticks,
                        Cycles=haveCycles ? (ulong?)cycles : null, ExitedAtSample=exited.Ticks!=0 });
                } finally { CloseHandle(thread); }
            }
        }
        snapshot.ProcessAfter=ProcessClock(process);
        snapshot.EndedUtc=DateTime.UtcNow.ToString("o");
        snapshot.ProbeWallMs=elapsed.Elapsed.TotalMilliseconds;
        snapshot.UnreadableTids=unavailable.ToArray(); snapshot.Threads=threads.ToArray();
        if(!threads.Exists(t=>t.Tid==(int)ui && !t.ExitedAtSample))
            throw new InvalidOperationException("The Window UI thread could not be accounted for");
        return snapshot;
    }
}
