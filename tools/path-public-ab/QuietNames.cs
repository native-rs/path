
using System;
using System.Runtime.InteropServices;
public static class QuietNames {
  [DllImport("kernel32.dll")] static extern IntPtr OpenThread(uint rights,bool inherit,int id);
  [DllImport("kernel32.dll")] static extern int GetThreadDescription(IntPtr thread,out IntPtr text);
  [DllImport("kernel32.dll")] static extern IntPtr LocalFree(IntPtr p);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr p);
  public static string Read(int id) {
    var thread=OpenThread(0x0800,false,id); // THREAD_QUERY_LIMITED_INFORMATION
    if(thread==IntPtr.Zero) return "";
    IntPtr result=IntPtr.Zero;
    try {
      return GetThreadDescription(thread,out result)==0&&result!=IntPtr.Zero ?
             Marshal.PtrToStringUni(result) : "";
    } finally { if(result!=IntPtr.Zero) LocalFree(result);CloseHandle(thread); }
  }
}
