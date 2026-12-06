# Run in a disposable desktop account with no existing Claude data or Cost Bubble preferences.
param([Parameter(Mandatory)][string]$Binary)
$ErrorActionPreference = 'Stop'
$bin = (Resolve-Path $Binary).Path
$roaming = [Environment]::GetFolderPath('ApplicationData')
$prefs = Join-Path $roaming 'io.github.anopows.cost-bubble'
$sessions = Join-Path $roaming 'Claude/claude-code-sessions'
if ((Test-Path $prefs) -or (Test-Path $sessions)) { throw 'This fixture requires a fresh Windows test account.' }
$tmp = New-Item -Type Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ("cb-smoke-"+[guid]::NewGuid()))
$records = New-Item -Type Directory -Force (Join-Path $sessions 'test/workspace')
$null = New-Item -Type Directory $prefs
@{show_all_chats=$true} | ConvertTo-Json | Set-Content "$prefs/prefs.json" -Encoding utf8NoBOM
foreach ($title in 'Windows smoke chat','Second Windows chat') {
    $id = 'local_'+[guid]::NewGuid()
    @{sessionId=$id;cliSessionId=[guid]::NewGuid().ToString();title=$title;lastActivityAt=[DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()} |
        ConvertTo-Json | Set-Content "$records/$id.json" -Encoding utf8NoBOM
}

$fixture = @'
using System;
using System.Drawing;
using System.Windows.Forms;
class Fixture {
    [STAThread] static void Main() {
        var f = new Form { Text="Windows smoke chat", ClientSize=new Size(800,540), BackColor=Color.White, StartPosition=FormStartPosition.Manual, Location=new Point(24,24) };
        f.Controls.Add(new Panel { AccessibleName="Sidebar", AccessibleRole=AccessibleRole.Grouping, Dock=DockStyle.Left, Width=184, BackColor=Color.Gainsboro });
        f.Shown += (s,e) => { f.Activate(); };
        Application.Run(f);
    }
}
'@
$fixture | Set-Content "$tmp/fixture.cs"
& "$env:WINDIR/Microsoft.NET/Framework64/v4.0.30319/csc.exe" /nologo /target:winexe "/out:$tmp/Claude.exe" /reference:System.Windows.Forms.dll /reference:System.Drawing.dll "$tmp/fixture.cs"
if ($LASTEXITCODE) { throw 'Fixture compilation failed' }
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Desktop {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left,Top,Right,Bottom; }
    [DllImport("user32")] public static extern bool SetProcessDpiAwarenessContext(IntPtr context);
    [DllImport("user32")] public static extern uint GetDpiForWindow(IntPtr h);
    [DllImport("user32", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string cls,string title);
    [DllImport("user32")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32")] public static extern bool GetWindowRect(IntPtr h,out Rect r);
    [DllImport("user32")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32")] public static extern bool SetCursorPos(int x,int y);
    [DllImport("user32")] public static extern void mouse_event(uint flags,uint x,uint y,uint data,UIntPtr extra);
    [DllImport("user32")] public static extern bool ShowWindow(IntPtr h,int cmd);
}
'@
function Wait-For($label,[scriptblock]$check) {
    for ($i=0;$i -lt 120;$i++) { if (& $check) { return }; Start-Sleep -Milliseconds 125 }
    throw "Timed out waiting for $label. Foreground HWND $([Desktop]::GetForegroundWindow())"
}
function Handle($title) { [Desktop]::FindWindow($null,$title) }
function Visible($title) { [Desktop]::IsWindowVisible((Handle $title)) }
function Bounds($h) { $r=[Desktop+Rect]::new(); $null=[Desktop]::GetWindowRect($h,[ref]$r); $r }
function Click { [Desktop]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [Desktop]::mouse_event(4,0,0,0,[UIntPtr]::Zero) }

$null=[Desktop]::SetProcessDpiAwarenessContext([IntPtr](-4))
$hostApp=Start-Process "$tmp/Claude.exe" -PassThru
try {
    Wait-For 'fixture window' { (Handle 'Windows smoke chat') -ne 0 }
    $hostWindow=Handle 'Windows smoke chat'
    $null=[Desktop]::SetForegroundWindow($hostWindow)
    $null=[Desktop]::SetCursorPos(1,1)
    $hud=Start-Process $bin -PassThru
    Wait-For 'visible HUD' { Visible 'Cost Bubble' }
    $pill=Handle 'Cost Bubble'
    $scale=[Desktop]::GetDpiForWindow($pill)/96.0
    if ([Desktop]::GetForegroundWindow() -ne $hostWindow) { throw 'HUD stole focus on show' }
    $r=Bounds $pill
    $hostBounds=Bounds $hostWindow
    if ([math]::Abs($r.Left-$hostBounds.Left-(190*$scale)) -gt 20*$scale) { throw "UIA sidebar anchoring failed at $($r.Left), host $($hostBounds.Left), scale $scale" }
    $null=[Desktop]::SetCursorPos($r.Left+60*$scale,$r.Top+12*$scale)
    Wait-For 'two expanded rows' { $b=Bounds $pill; ($b.Bottom-$b.Top) -ge 60*$scale }
    $null=[Desktop]::SetCursorPos($r.Left+19*$scale,$r.Top+36*$scale)
    Wait-For 'cost breakdown' { Visible 'Cost Bubble Detail' }
    Click
    $null=[Desktop]::SetCursorPos($r.Left+20*$scale,$r.Top+410*$scale)
    Start-Sleep -Milliseconds 800
    if (!(Visible 'Cost Bubble Detail') -or [Desktop]::GetForegroundWindow() -ne $hostWindow) { throw 'Pin or non-activating click failed' }
    Click
    Wait-For 'outside-click dismissal' { !(Visible 'Cost Bubble Detail') }
    $null=[Desktop]::ShowWindow($hostWindow,6)
    Wait-For 'HUD hidden after minimize' { !(Visible 'Cost Bubble') }
    Write-Output "PASS Windows desktop at ${scale}x: UIA sidebar, hover, pin, outside click, focus and minimize."
} finally {
    if ($hud -and !$hud.HasExited) { $hud.Kill(); $hud.WaitForExit() }
    if (!$hostApp.HasExited) { $hostApp.Kill(); $hostApp.WaitForExit() }
}
