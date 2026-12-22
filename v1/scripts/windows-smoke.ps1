# Run in a disposable desktop account with no existing Claude data or Cost Bubble preferences.
param([Parameter(Mandatory)][string]$Binary)
$ErrorActionPreference = 'Stop'
$bin = (Resolve-Path $Binary).Path
$roaming = [Environment]::GetFolderPath('ApplicationData')
$prefs = Join-Path $roaming 'io.github.anopows.cost-bubble'
$sessions = Join-Path $roaming 'Claude/claude-code-sessions'
if ((Test-Path $prefs) -or (Test-Path $sessions)) { throw 'This fixture requires a fresh Windows test account.' }
$fixtureDir = Join-Path ([IO.Path]::GetTempPath()) ("cb-smoke-"+[guid]::NewGuid())
[void][IO.Directory]::CreateDirectory($fixtureDir)
$fixtureSource = Join-Path $fixtureDir 'fixture.cs'
$fixtureExe = Join-Path $fixtureDir 'Claude.exe'
$receipt = Join-Path $fixtureDir 'opened-uri.txt'
$env:CLAUDE_CONFIG_DIR = Join-Path $fixtureDir 'claude-config'
$project = New-Item -Type Directory -Force "$env:CLAUDE_CONFIG_DIR/projects/smoke"
$secondRoute = $null
$records = New-Item -Type Directory -Force (Join-Path $sessions 'test/workspace')
$null = New-Item -Type Directory $prefs
@{show_all_chats=$true} | ConvertTo-Json | Set-Content "$prefs/prefs.json" -Encoding utf8NoBOM
foreach ($title in 'Windows smoke chat','Second Windows chat') {
    $id = 'local_'+[guid]::NewGuid()
    $cliId = [guid]::NewGuid().ToString()
    if ($title -eq 'Second Windows chat') { $secondRoute = $id }
    @{type='assistant';requestId=[guid]::NewGuid().ToString();timestamp=[DateTimeOffset]::UtcNow.ToString('o');message=@{model='claude-opus-5-5';usage=@{input_tokens=10000;output_tokens=200;cache_read_input_tokens=80000;context_window_size=200000}}} |
        ConvertTo-Json -Depth 5 -Compress | Set-Content "$project/$cliId.jsonl" -Encoding utf8NoBOM
    @{sessionId=$id;cliSessionId=$cliId;title=$title;lastActivityAt=[DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()} |
        ConvertTo-Json | Set-Content "$records/$id.json" -Encoding utf8NoBOM
}

$fixture = @'
using System;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Media;
class Fixture {
    [STAThread] static void Main(string[] args) {
        if (args.Length == 1) {
            // Let the polling test see the receipt only after the writer releases its handle.
            var receipt = System.IO.Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "opened-uri.txt");
            System.IO.File.WriteAllText(receipt + ".tmp", args[0]);
            System.IO.File.Move(receipt + ".tmp", receipt);
            return;
        }
        var f = new Window { Title="Windows smoke chat",Width=820,Height=560,Left=24,Top=24,Background=Brushes.White };
        var layout=new DockPanel();
        var sidebar=new GroupBox { Width=184, Content=new Button { Content="Chats" }, Background=Brushes.Gainsboro };
        AutomationProperties.SetName(sidebar,"Sidebar");
        DockPanel.SetDock(sidebar,Dock.Left);
        layout.Children.Add(sidebar);
        layout.Children.Add(new TextBlock { Text="Windows smoke chat" });
        f.Content=layout;
        new Application().Run(f);
    }
}
'@
[IO.File]::WriteAllText($fixtureSource, $fixture)
$framework = Join-Path $env:WINDIR 'Microsoft.NET/Framework64/v4.0.30319'
$refs = ('WindowsBase','PresentationCore','PresentationFramework') | ForEach-Object { '/reference:'+(Join-Path $framework "WPF/$_.dll") }
& (Join-Path $framework 'csc.exe') /nologo /target:winexe /reference:System.Xaml.dll "/out:$fixtureExe" @refs $fixtureSource
if ($LASTEXITCODE) { throw 'Fixture compilation failed' }
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Desktop {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left,Top,Right,Bottom; }
    [DllImport("user32")] public static extern bool SetProcessDpiAwarenessContext(IntPtr context);
    [DllImport("user32")] public static extern uint GetDpiForWindow(IntPtr h);
    [DllImport("user32", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string cls,string title);
    [DllImport("user32")] public static extern bool IsHungAppWindow(IntPtr h);
    [DllImport("user32")] public static extern bool IsIconic(IntPtr h);
    [DllImport("user32")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32")] public static extern bool GetWindowRect(IntPtr h,out Rect r);
    [DllImport("user32")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32")] public static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
    [DllImport("user32", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h,System.Text.StringBuilder text,int limit);
    [DllImport("user32")] public static extern bool SetForegroundWindow(IntPtr h);
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X,Y; }
    [DllImport("user32")] public static extern IntPtr WindowFromPoint(Point p);
    [DllImport("user32")] public static extern IntPtr GetAncestor(IntPtr h,uint flags);
    [DllImport("user32")] public static extern bool SetWindowPos(IntPtr h,IntPtr after,int x,int y,int w,int height,uint flags);
    [DllImport("user32")] public static extern bool SetCursorPos(int x,int y);
    [DllImport("user32")] public static extern void mouse_event(uint flags,uint x,uint y,uint data,UIntPtr extra);
    [DllImport("user32")] public static extern bool ShowWindow(IntPtr h,int cmd);
}
'@
function Wait-For($label,[scriptblock]$check) {
    for ($i=0;$i -lt 120;$i++) { if (& $check) { return }; Start-Sleep -Milliseconds 125 }
    $front = [Desktop]::GetForegroundWindow()
    $procId = [uint32]0
    [void][Desktop]::GetWindowThreadProcessId($front,[ref]$procId)
    $caption = [Text.StringBuilder]::new(256)
    [void][Desktop]::GetWindowText($front,$caption,256)
    Write-Host "Foreground process $procId ($((Get-Process -Id $procId -ErrorAction Ignore).ProcessName)), caption [$caption]"
    Write-Host "HUD HWND $(Handle 'Cost Bubble'), hung $([Desktop]::IsHungAppWindow((Handle 'Cost Bubble'))), fixture HWND $(Handle 'Windows smoke chat'), minimized $([Desktop]::IsIconic((Handle 'Windows smoke chat')))"
    Get-Process -Name Claude,cost-bubble -ErrorAction SilentlyContinue | Format-Table Id,MainWindowHandle,MainWindowTitle | Out-Host
    throw "Timed out waiting for $label. Foreground HWND $([Desktop]::GetForegroundWindow())"
}
function Handle($title) { [Desktop]::FindWindow([NullString]::Value,$title) }
function Visible($title) { [Desktop]::IsWindowVisible((Handle $title)) }
function Bounds($h) { $r=[Desktop+Rect]::new(); $null=[Desktop]::GetWindowRect($h,[ref]$r); $r }
function Click { [Desktop]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [Desktop]::mouse_event(4,0,0,0,[UIntPtr]::Zero) }

$null=[Desktop]::SetProcessDpiAwarenessContext([IntPtr](-4))
$protocol = 'HKCU:/Software/Classes/claude'
if (Test-Path 'Registry::HKEY_CLASSES_ROOT/claude') { throw 'An existing Claude URI registration is present.' }
$null = New-Item -Force "$protocol/shell/open/command"
Set-Item "$protocol" -Value 'URL:Smoke Claude Protocol'
$null = New-ItemProperty $protocol -Name 'URL Protocol' -Value ''
Set-Item "$protocol/shell/open/command" -Value ('"'+$fixtureExe+'" "%1"')
$hostApp=Start-Process $fixtureExe -PassThru
try {
    Wait-For 'fixture window' { (Handle 'Windows smoke chat') -ne 0 }
    $hostWindow=Handle 'Windows smoke chat'
    $null=[Desktop]::SetForegroundWindow($hostWindow)
    $null=[Desktop]::SetCursorPos(1,1)
    $hud=Start-Process $bin -PassThru
    # Bring the provider forward after starting the tray application, as on a user's desktop.
    Wait-For 'HUD window creation' { (Handle 'Cost Bubble') -ne [IntPtr]::Zero }
    # Windows can refuse programmatic foreground requests from the runner process.
    # Give the fixture a real click, exclusively inside its own client area.
    $fixtureBounds = Bounds $hostWindow
    $point = [Desktop+Point]::new()
    $point.X = $fixtureBounds.Left + 45
    $point.Y = $fixtureBounds.Top + 220
    $null=[Desktop]::SetWindowPos($hostWindow,[IntPtr](-1),0,0,0,0,0x13)
    try {
        Wait-For 'fixture under pointer' { [Desktop]::GetAncestor([Desktop]::WindowFromPoint($point),2) -eq $hostWindow }
        $null=[Desktop]::SetCursorPos($point.X,$point.Y)
        Click
        Wait-For 'provider foreground' { [Desktop]::GetForegroundWindow() -eq $hostWindow }
    } finally {
        $null=[Desktop]::SetWindowPos($hostWindow,[IntPtr](-2),0,0,0,0,0x13)
    }
    Wait-For 'visible HUD' { Visible 'Cost Bubble' }
    $pill=Handle 'Cost Bubble'
    $scale=[Desktop]::GetDpiForWindow($pill)/96.0
    if ([Desktop]::GetForegroundWindow() -ne $hostWindow) { throw 'HUD stole focus on show' }
    $r=Bounds $pill
    $hostBounds=Bounds $hostWindow
    Wait-For 'UI Automation sidebar alignment' { $current=Bounds $pill; [Math]::Abs($current.Left-$hostBounds.Left-(190*$scale)) -le 20*$scale }
    $r=Bounds $pill
    $null=[Desktop]::SetCursorPos($r.Left+60*$scale,$r.Top+18*$scale)
    Wait-For 'Pocket hover' { $b=Bounds $pill; ($b.Bottom-$b.Top) -ge 105*$scale }
    $r=Bounds $pill
    # A native popup uses the system menu window class. Dismiss it on the fixture
    # after several refresh ticks, then check the same button can reopen it.
    function OptionsVisible {
        $menu = [Desktop]::FindWindow('#32768', [NullString]::Value)
        $ownerPid = [uint32]0
        [void][Desktop]::GetWindowThreadProcessId($menu, [ref]$ownerPid)
        return $ownerPid -eq $hud.Id -and [Desktop]::IsWindowVisible($menu)
    }
    foreach ($attempt in 1..2) {
        $null=[Desktop]::SetCursorPos($r.Left+284*$scale,$r.Top+57*$scale)
        Click
        Wait-For 'native options menu' { OptionsVisible }
        Start-Sleep -Milliseconds 400
        $null=[Desktop]::SetCursorPos($point.X,$point.Y)
        Click
        Wait-For 'options dismissal' { !(OptionsVisible) }
        $null=[Desktop]::SetCursorPos($r.Left+60*$scale,$r.Top+18*$scale)
        Wait-For 'hover after menu' { $b=Bounds $pill; ($b.Bottom-$b.Top) -ge 105*$scale }
    }
    $null=[Desktop]::SetCursorPos($r.Left+54*$scale,$r.Top+13*$scale)
    Start-Sleep -Milliseconds 600
    Click
    Wait-For 'Pocket overview' { $b=Bounds $pill; ($b.Bottom-$b.Top) -ge 140*$scale }
    if (Visible 'Cost Bubble Detail') { throw 'Legacy detail window should stay hidden' }
    if ($env:RUNNER_TEMP) {
        Add-Type -AssemblyName System.Drawing
        $r = Bounds $pill
        $image = [Drawing.Bitmap]::new($r.Right-$r.Left,$r.Bottom-$r.Top)
        $g = [Drawing.Graphics]::FromImage($image)
        try {
            $g.CopyFromScreen($r.Left,$r.Top,0,0,$image.Size)
            $image.Save((Join-Path $env:RUNNER_TEMP 'windows-hud.png'),[Drawing.Imaging.ImageFormat]::Png)
        } finally { $g.Dispose(); $image.Dispose() }
    }
    $null=[Desktop]::SetCursorPos($point.X,$point.Y)
    if ([Desktop]::GetAncestor([Desktop]::WindowFromPoint($point),2) -ne $hostWindow) { throw 'Outside click did not target the provider' }
    Start-Sleep -Milliseconds 800
    $b=Bounds $pill
    if ((($b.Bottom-$b.Top) -lt (140*$scale)) -or [Desktop]::GetForegroundWindow() -ne $hostWindow) { throw 'Click-open breakdown or non-activating click failed' }
    Click
    Wait-For 'outside-click dismissal' { $b=Bounds $pill; ($b.Bottom-$b.Top) -lt 60*$scale }
    $r=Bounds $pill
    $null=[Desktop]::SetCursorPos($r.Left+60*$scale,$r.Top+18*$scale)
    Wait-For 'rows after dismissal' { $b=Bounds $pill; ($b.Bottom-$b.Top) -ge 105*$scale }
    # Check foreground loss both before and after shell activation.
    $null=[Desktop]::SetCursorPos(1,1)
    $null=[Desktop]::ShowWindow($hostWindow,6)
    Wait-For 'HUD hiding before chat navigation' { !(Visible 'Cost Bubble') }
    $null=[Desktop]::ShowWindow($hostWindow,9)
    $null=[Desktop]::SetForegroundWindow($hostWindow)
    Wait-For 'restored HUD' { Visible 'Cost Bubble' }
    $r=Bounds $pill
    $null=[Desktop]::SetCursorPos($r.Left+60*$scale,$r.Top+18*$scale)
    Wait-For 'restored rows' { $b=Bounds $pill; ($b.Bottom-$b.Top) -ge 105*$scale }
    $r=Bounds $pill
    $null=[Desktop]::SetCursorPos($r.Left+68*$scale,$r.Top+28*$scale)
    Click
    Wait-For 'recent thread picker' { $b=Bounds $pill; ($b.Bottom-$b.Top) -ge 165*$scale -and ($b.Bottom-$b.Top) -lt 250*$scale }
    $null=[Desktop]::SetCursorPos($r.Left+315*$scale,$r.Top+164*$scale)
    Click
    Wait-For 'second chat deep link' { (Test-Path $receipt) -and ([IO.File]::ReadAllText($receipt) -eq "claude://claude.ai/epitaxy/$secondRoute") }
    $null=[Desktop]::ShowWindow($hostWindow,6)
    Wait-For 'HUD hidden after minimize' { !(Visible 'Cost Bubble') }
    Write-Output "PASS Windows desktop at ${scale}x: UIA sidebar, hover, pin, outside click, focus, registered chat link and minimize."
} finally {
    if ($hud -and !$hud.HasExited) { $hud.Kill(); $hud.WaitForExit() }
    Remove-Item -LiteralPath $protocol -Recurse
    if (!$hostApp.HasExited) { $hostApp.Kill(); $hostApp.WaitForExit() }
}
