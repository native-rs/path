// Read-only counters for the exact Path Job. No suspension or invasive sampling.
// Win32 reports 100-ns user/kernel time; retain cycles separately, do not convert cycles to ms.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Runtime.InteropServices;

public static class PathCpuTrace {
    [StructLayout(LayoutKind.Sequential)] struct FT {
        public uint low,high;
        public ulong Value { get { return ((ulong)high << 32) | low; } }
    }
    [DllImport("kernel32.dll",SetLastError=true)]
    static extern IntPtr OpenThread(uint access,bool inherit,uint tid);
    [DllImport("kernel32.dll",SetLastError=true)]
    static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll",SetLastError=true)]
    static extern bool GetThreadTimes(IntPtr handle,out FT created,out FT exited,out FT kernel,out FT user);
    [DllImport("kernel32.dll",CharSet=CharSet.Unicode,ExactSpelling=true)]
    static extern int GetThreadDescription(IntPtr handle,out IntPtr description);
    [DllImport("kernel32.dll")]
    static extern IntPtr LocalFree(IntPtr mem);
    [DllImport("kernel32.dll",SetLastError=true)]
    static extern bool QueryThreadCycleTime(IntPtr thread,out ulong cycles);

    public sealed class ThreadSample {
        public int tid;
        public string name, creation_filetime;
        public double user_ms,kernel_ms,cpu_ms;
        public ulong? cycles;
    }
    public sealed class ProcessSample {
        public int pid;
        public string image,started;
        public double cpu_ms,user_ms,kernel_ms;
        public long private_bytes,working_set_bytes;
        public int observed_threads, missed_threads;
        public ThreadSample[] threads;
    }
    public static ProcessSample[] Sample(int[] ownedPids,string pathExe,string lookExe) {
        var result=new List<ProcessSample>();
        foreach(int pid in ownedPids) {
            Process p=null;
            try {
                p=Process.GetProcessById(pid);
                string exe=p.MainModule.FileName;
                if(!exe.Equals(pathExe,StringComparison.OrdinalIgnoreCase)&&!exe.Equals(lookExe,StringComparison.OrdinalIgnoreCase))
                    throw new InvalidOperationException("Unexpected executable in benchmark Path Job: "+System.IO.Path.GetFileName(exe));
                var ps=new ProcessSample{
                    pid=pid,image=System.IO.Path.GetFileName(exe),started=p.StartTime.ToUniversalTime().ToString("o"),
                    cpu_ms=p.TotalProcessorTime.TotalMilliseconds,user_ms=p.UserProcessorTime.TotalMilliseconds,
                    kernel_ms=p.PrivilegedProcessorTime.TotalMilliseconds,private_bytes=p.PrivateMemorySize64,
                    working_set_bytes=p.WorkingSet64
                };
                var threads=new List<ThreadSample>();
                foreach(ProcessThread t in p.Threads) {
                    IntPtr h=IntPtr.Zero, name=IntPtr.Zero;
                    try {
                        h=OpenThread(0x0800,false,(uint)t.Id);
                        if(h==IntPtr.Zero) { ps.missed_threads++; continue; }
                        FT birth,exit,k,u;
                        if(!GetThreadTimes(h,out birth,out exit,out k,out u)) { ps.missed_threads++; continue; }
                        string label=null;
                        if(GetThreadDescription(h,out name)>=0&&name!=IntPtr.Zero) label=Marshal.PtrToStringUni(name);
                        ulong cycles;
                        ulong? observed=QueryThreadCycleTime(h,out cycles)?(ulong?)cycles:null;
                        threads.Add(new ThreadSample{tid=t.Id,name=String.IsNullOrEmpty(label)?"(unnamed)":label,
                            creation_filetime=birth.Value.ToString(System.Globalization.CultureInfo.InvariantCulture),
                            kernel_ms=k.Value/10000.0,user_ms=u.Value/10000.0,cpu_ms=(k.Value+u.Value)/10000.0,
                            cycles=observed});
                    } catch(System.ComponentModel.Win32Exception){ps.missed_threads++;}
                    catch(InvalidOperationException){ps.missed_threads++;}
                    finally{
                        if(name!=IntPtr.Zero) LocalFree(name);
                        if(h!=IntPtr.Zero) CloseHandle(h);
                        t.Dispose();
                    }
                }
                ps.threads=threads.ToArray(); ps.observed_threads=ps.threads.Length;
                result.Add(ps);
            } catch(ArgumentException) { /* process ended between Job snapshot and read */ }
            catch(System.ComponentModel.Win32Exception) { /* likewise; tree Job total remains exact */ }
            finally { if(p!=null) p.Dispose(); }
        }
        return result.ToArray();
    }
}