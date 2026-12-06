# Run a GUI fixture on its own input desktop so runner setup dialogs cannot cover it.
param([Parameter(Mandatory)][string]$Binary)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ARCH -ne 'ARM64') {
    & (Join-Path $PSScriptRoot 'windows-smoke.ps1') -Binary $Binary
    return
}
Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;

public static class SmokeDesktop {
    [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)]
    struct Startup {
        public int cb; public string reserved, desktop, title;
        public int x,y,width,height,columns,rows,fill,flags;
        public short show,reservedBytes; public IntPtr reservedPtr,stdin,stdout,stderr;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct Child { public IntPtr process, thread; public uint pid, tid; }
    [DllImport("user32", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern IntPtr CreateDesktop(string name,IntPtr device,IntPtr mode,uint flags,uint access,IntPtr security);
    [DllImport("user32", SetLastError=true)] static extern IntPtr OpenInputDesktop(uint flags,bool inherit,uint access);
    [DllImport("user32", SetLastError=true)] static extern bool SwitchDesktop(IntPtr desktop);
    [DllImport("user32")] static extern bool CloseDesktop(IntPtr h);
    [DllImport("kernel32", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern bool CreateProcess(string exe,StringBuilder cmd,IntPtr ps,IntPtr ts,bool inherit,uint flags,IntPtr env,string cwd,ref Startup start,out Child child);
    [DllImport("kernel32")] static extern IntPtr GetStdHandle(int id);
    [DllImport("kernel32")] static extern uint WaitForSingleObject(IntPtr handle,uint timeout);
    [DllImport("kernel32")] static extern bool GetExitCodeProcess(IntPtr handle,out int code);
    [DllImport("kernel32")] static extern bool CloseHandle(IntPtr handle);
    public static int Run(string exe,string args) {
        var name = "CostBubbleSmoke"+Guid.NewGuid().ToString("N");
        var previous = OpenInputDesktop(0,false,0x100);
        if (previous==IntPtr.Zero) throw new Win32Exception();
        var desktop=CreateDesktop(name,IntPtr.Zero,IntPtr.Zero,0,0x01ff,IntPtr.Zero);
        try {
            if (desktop==IntPtr.Zero || !SwitchDesktop(desktop)) throw new Win32Exception();
            var start=new Startup { cb=Marshal.SizeOf(typeof(Startup)), desktop=@"winsta0\"+name,
                flags=0x100, stdin=GetStdHandle(-10), stdout=GetStdHandle(-11), stderr=GetStdHandle(-12) };
            Child child;
            if (!CreateProcess(exe,new StringBuilder("\""+exe+"\" "+args),IntPtr.Zero,IntPtr.Zero,true,0,IntPtr.Zero,null,ref start,out child)) throw new Win32Exception();
            CloseHandle(child.thread);
            try {
                WaitForSingleObject(child.process,0xffffffff);
                int code;
                if (!GetExitCodeProcess(child.process,out code)) throw new Win32Exception();
                return code;
            } finally { CloseHandle(child.process); }
        } finally {
            SwitchDesktop(previous);
            if (desktop!=IntPtr.Zero) CloseDesktop(desktop);
            CloseDesktop(previous);
        }
    }
}
'@
$exe = (Get-Process -Id $PID).Path
$test = Join-Path $PSScriptRoot 'windows-smoke.ps1'
$code = [SmokeDesktop]::Run($exe, ('-NoProfile -NonInteractive -File "'+$test+'" -Binary "'+$Binary+'"'))
if ($code) { throw "Isolated Windows desktop test exited with $code" }
