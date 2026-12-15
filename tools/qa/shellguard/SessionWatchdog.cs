using System;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

// The test runner owns this Job; neither a stuck guard nor its fixtures can keep it alive.
// A process is admitted while suspended. Failure to attach kills only that not-yet-run process.
public static class NativeSessionWatchdog {
    [StructLayout(LayoutKind.Sequential)] struct BasicLimits {
        public long ProcessTime, JobTime;
        public uint LimitFlags;
        public UIntPtr MinWS, MaxWS;
        public uint ProcessLimit;
        public UIntPtr Affinity;
        public uint PriorityClass, SchedulingClass;
    }
    [StructLayout(LayoutKind.Sequential)] struct Counters {
        public ulong ReadOps, WriteOps, OtherOps, ReadBytes, WriteBytes, OtherBytes;
    }
    [StructLayout(LayoutKind.Sequential)] struct Limits {
        public BasicLimits Basic;
        public Counters IO;
        public UIntPtr ProcessMemory, JobMemory, PeakProcessMemory, PeakJobMemory;
    }
    [StructLayout(LayoutKind.Sequential)] struct Startup {
        public uint Size;
        public IntPtr Reserved, Desktop, Title;
        public uint X, Y, Width, Height, CharsX, CharsY, Fill, Flags;
        public ushort Show, ReservedSize;
        public IntPtr Reserved2, Stdin, Stdout, Stderr;
    }
    [StructLayout(LayoutKind.Sequential)] struct Child {
        public IntPtr Process, Thread;
        public uint PID, TID;
    }
    public struct DesktopIdentity {
        public IntPtr Window;
        public uint PID;
    }
    [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)]
    static extern IntPtr CreateJobObject(IntPtr attributes, string name);
    [DllImport("kernel32.dll", SetLastError=true)]
    static extern bool SetInformationJobObject(IntPtr job, int kind, ref Limits info, uint size);
    [DllImport("kernel32.dll", SetLastError=true)]
    static extern bool AssignProcessToJobObject(IntPtr job, IntPtr process);
    [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)]
    static extern bool CreateProcess(string application, StringBuilder command, IntPtr pa, IntPtr ta,
                                    bool inherit, uint flags, IntPtr environment, string directory,
                                    ref Startup startup, out Child child);
    [DllImport("kernel32.dll", SetLastError=true)] static extern uint ResumeThread(IntPtr thread);
    [DllImport("kernel32.dll", SetLastError=true)] static extern bool TerminateProcess(IntPtr process, uint code);
    [DllImport("kernel32.dll", SetLastError=true)] static extern uint WaitForSingleObject(IntPtr handle, uint timeout);
    [DllImport("kernel32.dll", SetLastError=true)] static extern bool GetExitCodeProcess(IntPtr process, out uint code);
    [DllImport("kernel32.dll", SetLastError=true)] static extern bool CloseHandle(IntPtr handle);
    [DllImport("user32.dll")] static extern IntPtr GetShellWindow();
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);

    public static DesktopIdentity Desktop() {
        IntPtr hwnd = GetShellWindow();
        uint pid = 0;
        if (hwnd != IntPtr.Zero) GetWindowThreadProcessId(hwnd, out pid);
        return new DesktopIdentity { Window = hwnd, PID = pid };
    }
    static void CheckDesktop(DesktopIdentity expected) {
        DesktopIdentity now = Desktop();
        if (now.Window != expected.Window || now.PID != expected.PID)
            throw new InvalidOperationException("Stock Explorer desktop owner changed during the fixture run.");
    }
    static void Check(bool success, string action) {
        if (!success) throw new Win32Exception(Marshal.GetLastWin32Error(), action);
    }
    static string QuotePath(string path) {
        // All path arguments here are trusted absolute fixture paths or Windows' temp dir.
        if (!Path.IsPathRooted(path) || path.IndexOf('"') >= 0 || path.EndsWith("\\"))
            throw new ArgumentException("Expected a concrete absolute fixture path.");
        return "\"" + path + "\"";
    }

    public static long Run(string guard, string fixtureHost, string fixtureReturn, string state,
                           uint timeoutMs, DesktopIdentity stock) {
        CheckDesktop(stock);
        var cmd = new StringBuilder(QuotePath(guard) + " --test-shell " + QuotePath(fixtureHost) +
                    " --test-explorer " + QuotePath(fixtureReturn) + " --state-dir " + QuotePath(state));
        // Never allow breakaway. Any live fixture is stopped when the external supervisor exits.
        IntPtr job = CreateJobObject(IntPtr.Zero, null);
        Check(job != IntPtr.Zero, "Create fixture-only Job object");
        var child = new Child();
        bool admitted = false;
        var time = Stopwatch.StartNew();
        try {
            var limits = new Limits { Basic = new BasicLimits { LimitFlags = 0x2000 } }; // KILL_ON_JOB_CLOSE
            Check(SetInformationJobObject(job, 9, ref limits, (uint)Marshal.SizeOf(typeof(Limits))), "Set job cleanup policy");
            var startup = new Startup { Size = (uint)Marshal.SizeOf(typeof(Startup)) };
            Check(CreateProcess(guard, cmd, IntPtr.Zero, IntPtr.Zero, false, 0x08000004, IntPtr.Zero, state,
                                ref startup, out child), "Create exact guard, suspended");
            Check(AssignProcessToJobObject(job, child.Process), "Assign suspended guard to test Job");
            admitted = true;
            Check(ResumeThread(child.Thread) != 0xFFFFFFFF, "Resume tested guard");
            uint result;
            do {
                CheckDesktop(stock);
                if (time.ElapsedMilliseconds >= timeoutMs)
                    throw new TimeoutException("Guard did not complete by the independent deadline.");
                result = WaitForSingleObject(child.Process, 100);
                Check(result == 0 || result == 258, "Wait for guard");
            } while (result == 258);
            uint code;
            Check(GetExitCodeProcess(child.Process, out code), "Get guard exit status");
            if (code != 0) throw new InvalidOperationException("Guard failed with status " + code + ".");
            long elapsed = time.ElapsedMilliseconds;
            // Guard sees its fallback process is live before the fallback child can write a marker.
            string mark = Path.Combine(state, "fallback-observed.txt");
            while (!File.Exists(mark) && time.ElapsedMilliseconds - elapsed < 3000) {
                CheckDesktop(stock);
                Thread.Sleep(20);
            }
            CheckDesktop(stock);
            if (!File.Exists(mark)) throw new InvalidOperationException("Expected real fallback fixture did not run.");
            return elapsed;
        } finally {
            if (!admitted && child.Process != IntPtr.Zero) TerminateProcess(child.Process, 2);
            CloseHandle(job);
            if (child.Thread != IntPtr.Zero) CloseHandle(child.Thread);
            if (child.Process != IntPtr.Zero) CloseHandle(child.Process);
        }
    }
}
