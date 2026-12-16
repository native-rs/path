// QA-only, read-only observer for the already-owned, disposable Path window.
// WM_NULL / SendMessageTimeout measures message service latency, not compositor frames.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;

public sealed class OpeningObserver : IDisposable
{
    private const int TimeoutMs = 40;
    private const int IntervalMs = 16;
    private const int MemoryIntervalMs = 64;
    private static readonly IntPtr Broadcast = new IntPtr(0xffff);
    private readonly Process process;
    private readonly IntPtr hwnd;
    private readonly EventWaitHandle stop = new ManualResetEvent(false);
    private readonly Thread worker;
    private readonly Stopwatch clock = Stopwatch.StartNew();
    private readonly Result evidence = new Result();
    private long nextMemoryMs;

    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);

    [DllImport("user32.dll", SetLastError = true)]
    private static extern IntPtr SendMessageTimeoutW(IntPtr hwnd, uint message, UIntPtr wparam, IntPtr lparam,
        uint flags, uint timeout, out UIntPtr result);

    public sealed class Sample
    {
        public double AtMs {get;set;}
        public double ElapsedMs {get;set;}
        public bool Censored {get;set;}
    }

    public sealed class Result
    {
        public List<Sample> WindowServiceSamples {get;private set;}
        public int InvalidSamples {get;set;}
        public int CensoredSamples {get;set;}
        public int MemorySamples {get;set;}
        public long MaxSampledPrivateBytes {get;set;}
        public long MaxSampledWorkingSetBytes {get;set;}
        public long ProcessPeakWorkingSetBytes {get;set;}
        public double? ProcessCpuMs {get;set;}
        public double? P95WindowServiceMs {get;set;}
        public bool P95IsLowerBound {get;set;}
        public string Error {get;set;}
        public Result() {WindowServiceSamples = new List<Sample>();}
    }

    private OpeningObserver(IntPtr owned, int pid)
    {
        if (!String.Equals(Environment.GetEnvironmentVariable("RUNNER_ENVIRONMENT"), "github-hosted",
                           StringComparison.Ordinal) || Environment.OSVersion.Platform != PlatformID.Win32NT)
            throw new InvalidOperationException("Run the observer only on the owned Windows hosted fixture.");
        if (owned == IntPtr.Zero || owned == Broadcast || pid <= 0)
            throw new ArgumentOutOfRangeException("owned");
        hwnd = owned;
        process = Process.GetProcessById(pid);
        if (!Owned())
        {
            process.Dispose(); stop.Dispose();
            throw new InvalidOperationException("HWND is no longer owned by the exact fixture process.");
        }
        worker = new Thread(Measure) { IsBackground = true, Name = "Path QA read-only observer" };
        worker.Start();
    }

    public static OpeningObserver Start(IntPtr exactFixtureWindow, int exactFixturePid)
    { return new OpeningObserver(exactFixtureWindow, exactFixturePid); }

    private bool Owned()
    {
        uint pid;
        return !process.HasExited && GetWindowThreadProcessId(hwnd, out pid) != 0 && pid == process.Id;
    }

    private void Memory()
    {
        process.Refresh();
        evidence.MemorySamples++;
        evidence.MaxSampledPrivateBytes = Math.Max(evidence.MaxSampledPrivateBytes, process.PrivateMemorySize64);
        evidence.MaxSampledWorkingSetBytes = Math.Max(evidence.MaxSampledWorkingSetBytes, process.WorkingSet64);
        evidence.ProcessPeakWorkingSetBytes = Math.Max(evidence.ProcessPeakWorkingSetBytes, process.PeakWorkingSet64);
    }

    private void Measure()
    {
        try
        {
            if (!Owned()) return;
            var cpuAtStart = process.TotalProcessorTime;
            while (!stop.WaitOne(0) && Owned())
            {
                if (clock.ElapsedMilliseconds >= nextMemoryMs)
                {
                    Memory();
                    nextMemoryMs = clock.ElapsedMilliseconds + MemoryIntervalMs;
                }
                var at = clock.Elapsed.TotalMilliseconds;
                UIntPtr ignored;
                // WM_NULL, SMTO_BLOCK|SMTO_ERRORONEXIT. Never broadcast or deliver input/action messages.
                var ok = SendMessageTimeoutW(hwnd, 0, UIntPtr.Zero, IntPtr.Zero, 0x21, TimeoutMs, out ignored) != IntPtr.Zero;
                var error = ok ? 0 : Marshal.GetLastWin32Error();
                var duration = clock.Elapsed.TotalMilliseconds - at;
                if (!Owned()) break;
                var timeout = !ok && (error == 1460 || (error == 0 && duration >= TimeoutMs - 1));
                if (ok || timeout)
                {
                    if (timeout) evidence.CensoredSamples++;
                    evidence.WindowServiceSamples.Add(new Sample { AtMs = at,
                        ElapsedMs = timeout ? Math.Min(duration, TimeoutMs) : duration, Censored = timeout });
                }
                else evidence.InvalidSamples++;
                stop.WaitOne(Math.Max(0, IntervalMs - (int)Math.Ceiling(duration)));
            }
            if (Owned())
            {
                Memory();
                evidence.ProcessCpuMs = (process.TotalProcessorTime - cpuAtStart).TotalMilliseconds;
            }
        }
        catch (Exception ex) { evidence.Error = ex.GetType().Name; }
    }

    // Stop immediately after the final model/visible milestone, before closing Path.
    public Result StopAndRead()
    {
        stop.Set();
        if (!worker.Join(400)) throw new TimeoutException("Read-only Path observer did not finish in time.");
        var samples = new List<Sample>(evidence.WindowServiceSamples);
        // Right-censored observations cannot be used to claim a numeric improvement below a timeout.
        samples.Sort(delegate(Sample a, Sample b) { return a.ElapsedMs.CompareTo(b.ElapsedMs); });
        if (samples.Count != 0)
        {
            var rank = samples[(int)Math.Ceiling(samples.Count * .95) - 1];
            evidence.P95WindowServiceMs = rank.ElapsedMs;
            evidence.P95IsLowerBound = samples.Exists(s => s.Censored && s.ElapsedMs <= rank.ElapsedMs);
        }
        return evidence;
    }

    public void Dispose()
    {
        stop.Set();
        if (!worker.Join(400)) throw new TimeoutException("Read-only Path observer did not stop in time.");
        stop.Dispose();
        process.Dispose();
    }
}
