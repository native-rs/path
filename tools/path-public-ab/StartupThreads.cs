
using System;
using System.Runtime.InteropServices;
public static class QuietNames {
  [DllImport("kernel32.dll")] static extern IntPtr OpenThread(uint rights,bool inherit,int id);
  [DllImport("kernel32.dll")] static extern int GetThreadDescription(IntPtr thread,out IntPtr text);
  [DllImport("kernel32.dll")] static extern IntPtr LocalFree(IntPtr p);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr p);

  [DllImport("ntdll.dll")] static extern int NtQueryInformationThread(IntPtr thread,int cls,out IntPtr addr,int len,IntPtr retLen);
  public static ulong Entry(int id) {
    var thread=OpenThread(0x0040,false,id); // THREAD_QUERY_INFORMATION
    if(thread==IntPtr.Zero) return 0;
    try {
      IntPtr address;
      return NtQueryInformationThread(thread,9,out address,IntPtr.Size,IntPtr.Zero)==0 ?
             unchecked((ulong)address.ToInt64()) : 0;
    }finally{CloseHandle(thread);}
  }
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
