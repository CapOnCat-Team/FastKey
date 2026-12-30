# Run in Windows PowerShell. Starts only a disposable offline test profile.
param([string]$Firefox = "$env:ProgramFiles\Mozilla Firefox\firefox.exe")
$ErrorActionPreference = 'Stop'
if (Get-Process -Name FastKey -ErrorAction SilentlyContinue) {throw 'Close FastKey before the test'}
$root = (Resolve-Path "$PSScriptRoot\..").Path
$work = Join-Path $root ("target\firefox-test-" + [Guid]::NewGuid().ToString('N'))
$profile = New-Item -ItemType Directory -Path "$work\profile" -Force
$tag = 'FK' + [Guid]::NewGuid().ToString('N').Substring(0,10)
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public class FixtureApi {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr w);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr w, out uint pid);
    [DllImport("user32.dll")] public static extern IntPtr GetKeyboardLayout(uint t);
    [DllImport("user32.dll")] public static extern int GetKeyboardLayoutList(int n, [Out] IntPtr[] layouts);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr w, uint msg, IntPtr wp, IntPtr lp);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string cls,string name);
    [DllImport("user32.dll")] public static extern void keybd_event(byte k,byte scan,uint flags,UIntPtr extra);
}
'@
@'
user_pref("browser.shell.checkDefaultBrowser",false);
user_pref("browser.startup.homepage_override.mstone","ignore");
user_pref("browser.aboutwelcome.enabled",false);
user_pref("browser.startup.firstrunSkipsHomepage",true);
user_pref("browser.newtabpage.enabled",false);
user_pref("datareporting.policy.dataSubmissionEnabled",false);
user_pref("datareporting.policy.dataSubmissionPolicyBypassNotification",true);
user_pref("datareporting.healthreport.uploadEnabled",false);
user_pref("toolkit.telemetry.enabled",false);
user_pref("browser.tabs.warnOnClose",false);
'@ | Set-Content -Encoding ascii -LiteralPath "$profile\user.js"
@"
<!doctype html><meta charset="utf-8"><title>$tag</title>
<style>body{margin:8%;font:24px Segoe UI}input,textarea,div{display:block;width:90%;font:32px Segoe UI;padding:10px;border:1px solid grey;margin-bottom:16px;white-space:pre-wrap}</style>
<p>FastKey - Firefox</p>
<input id="a" spellcheck="false" autofocus>
<textarea id="b" spellcheck="false">ghbtn</textarea>
<div id="c" contenteditable spellcheck="false">ghbtn</div>
<input id="d" type="password" value="ghbtn">
<script>
let spaceTime=0;
addEventListener('keydown',e=>{ if(e.key===' ' && !spaceTime)spaceTime=performance.now(); });
function report(){
 const e=document.activeElement;
 if(!e.id) {document.title='$tag-inactive'; return;}
 const t=(e.value===undefined?e.textContent:e.value).replace(/\u00a0/g,' ');
 const label=t==='ghbtn'?'raw':t==='ghbtn '?'space':t==='\u043f\u0440\u0438\u0432\u0435\u0442 '?'fixed-'+Math.round(performance.now()-spaceTime):t==='GHBTN'?'upper':'other-'+t.length;
 document.title='$tag-'+e.id+'-'+label;
}
function ready(){
 spaceTime=0;
 const e=document.activeElement;
 if(e.isContentEditable) getSelection().collapse(e,e.childNodes.length);
 else if(e.setSelectionRange)e.setSelectionRange(5,5);
 report();
}
addEventListener('focusin',()=>setTimeout(ready,0));
addEventListener('input',report);
addEventListener('load',()=>setTimeout(()=>{document.querySelector('input').focus(); ready()},300));
</script>
"@ | Set-Content -Encoding utf8 -LiteralPath "$work\check.html"
function Get-FixtureLayout {
    [uint32]$owner=0
    $thread=[FixtureApi]::GetWindowThreadProcessId($window,[ref]$owner)
    if($owner -ne $browser.Id){throw 'Unexpected window owner'}
    return ([FixtureApi]::GetKeyboardLayout($thread).ToInt64() -band 0x3ff)
}
function Send-FixtureKey([byte]$key,[string]$state) {
    $browser.Refresh()
    if ([FixtureApi]::GetForegroundWindow() -ne $window -or !$browser.MainWindowTitle.StartsWith("$tag-$state")) {
        throw "Test field has lost focus or changed, expected $state"
    }
    [FixtureApi]::keybd_event($key,0,0,[UIntPtr]::Zero)
    [FixtureApi]::keybd_event($key,0,2,[UIntPtr]::Zero)
}
function Wait-FixtureState([string]$state) {
    $timer=[Diagnostics.Stopwatch]::StartNew()
    do {
        $browser.Refresh()
        if ($browser.MainWindowTitle.StartsWith("$tag-$state")) { return $timer.ElapsedMilliseconds }
        Start-Sleep -Milliseconds 5
    } while ($timer.ElapsedMilliseconds -lt 1500)
    if ($browser.MainWindowTitle.StartsWith($tag)) { Write-Host $browser.MainWindowTitle }
    throw "Timeout waiting for $state"
}
$start=New-Object Diagnostics.ProcessStartInfo
$start.FileName="$root\target\release\fastkey.exe"
$start.UseShellExecute=$false
$start.EnvironmentVariables['LOCALAPPDATA']=$work
$app=[Diagnostics.Process]::Start($start)
try {
    $launcher=[Diagnostics.Process]::Start($Firefox,("-no-remote -offline -profile ""$profile"" " + ([uri]"$work\check.html").AbsoluteUri))
    foreach ($attempt in 1..160) {
        Start-Sleep -Milliseconds 100
        $browser=Get-Process firefox -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowTitle.StartsWith($tag) } | Select-Object -First 1
        if ($browser) {break}
    }
    if (!$browser) {throw 'Isolated Firefox page did not open'}
    $window=$browser.MainWindowHandle
    $null=[FixtureApi]::SetForegroundWindow($window)
    Start-Sleep -Milliseconds 1300
    $failures=0
    foreach($id in 'a','b','c','d'){
        $null=Wait-FixtureState "$id-"
        Start-Sleep -Milliseconds 200
        if ([FixtureApi]::GetForegroundWindow() -ne $window){throw 'Firefox lost focus'}
        $list=New-Object 'IntPtr[]' 64
        $null=[FixtureApi]::GetKeyboardLayoutList(64,$list)
        $en=$list | Where-Object { ($_.ToInt64() -band 0x3ff) -eq 9 } | Select-Object -First 1
        $null=[FixtureApi]::PostMessage($window,80,[IntPtr]::Zero,$en)
        Start-Sleep -Milliseconds 250
        if ((Get-FixtureLayout) -ne 9){throw 'English layout unavailable'}
        if ($id -eq 'a') {
            foreach ($key in 71,72,66,84,78) {
                Send-FixtureKey $key "a-"
                Start-Sleep -Milliseconds 52
            }
        }
        $null=Wait-FixtureState "$id-raw"
        Write-Host "Testing field $id"
        Send-FixtureKey 32 "$id-raw"
        try {
            if ($id -ne 'd'){
                $elapsed=Wait-FixtureState "$id-fixed"
                Start-Sleep -Milliseconds 125
                $wave=[FixtureApi]::FindWindow('STATIC','FastKey.Wave')
                $shine=[FixtureApi]::FindWindow('STATIC','FastKey.Shine')
                $browser.Refresh()
                $domTime=[regex]::Match($browser.MainWindowTitle,'fixed-(\d+)').Groups[1].Value
                Write-Host "Space to input event $domTime ms, window title $elapsed ms, layout $(Get-FixtureLayout), wave $($wave -ne [IntPtr]::Zero) fallback $($shine -ne [IntPtr]::Zero)"
                if ((Get-FixtureLayout) -ne 25){$failures++}
                Send-FixtureKey 8 "$id-fixed"
                Start-Sleep -Milliseconds 100
                Send-FixtureKey 8 "$id-"
                $elapsed=Wait-FixtureState "$id-raw"
                Start-Sleep -Milliseconds 130
                Write-Host "Double Backspace to original $elapsed ms, layout $(Get-FixtureLayout)"
                if ((Get-FixtureLayout) -ne 9){$failures++}
            } else {
                Start-Sleep -Milliseconds 420
                $null=Wait-FixtureState "$id-space"
            }
        } catch { $failures++; Write-Host $_; if($browser.MainWindowTitle.StartsWith($tag)) {Write-Host $browser.MainWindowTitle} }
        if ($id -ne 'd') {Send-FixtureKey 9 "$id-"; Start-Sleep -Milliseconds 220}
    }
    if ($failures){throw "$failures Firefox checks failed"}
} finally {
    if($browser -and !$browser.HasExited) {
        $browser.Refresh()
        if ($browser.MainWindowTitle.StartsWith($tag)) {
            $null=$browser.CloseMainWindow()
            $null=$browser.WaitForExit(6000)
        }
    }
    $tray=[FixtureApi]::FindWindow('FastKey.NotificationWindow','FastKey')
    [uint32]$owner=0
    $null=[FixtureApi]::GetWindowThreadProcessId($tray,[ref]$owner)
    if ($owner -eq $app.Id){
        $null=[FixtureApi]::PostMessage($tray,16,[IntPtr]::Zero,[IntPtr]::Zero)
        $null=$app.WaitForExit(3000)
    }
    $base=(Resolve-Path -LiteralPath "$root\target").Path
    $testPath=(Resolve-Path -LiteralPath $work).Path
    if ($browser -and $browser.HasExited -and $app.HasExited -and (Split-Path $testPath) -eq $base -and (Split-Path $testPath -Leaf) -match '^firefox-test-[0-9a-f]{32}$' -and !(Get-ChildItem -LiteralPath $testPath -Recurse -Attributes ReparsePoint -Force)) {
        Remove-Item -LiteralPath $testPath -Recurse -Force
    }
}
