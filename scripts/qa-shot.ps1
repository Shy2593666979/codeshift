# Mouse-free visual QA: launches the app with env-driven state, captures the window via
# PrintWindow (no SetCursorPos / mouse_event / SetForegroundWindow), then closes it.
# Uses a throw-away data dir + CODEX_HOME, so the user's real data is never touched.
param(
    [Parameter(Mandatory = $true)][string]$Name,
    [string]$Page = "codex",
    [string]$Theme = "light",
    [string]$Open = "",
    [string]$OutDir = ""
)

Add-Type -AssemblyName System.Drawing
if (-not ("QaCap" -as [type])) {
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class QaCap {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
}
"@
}
[QaCap]::SetProcessDpiAwarenessContext([IntPtr](-4)) | Out-Null

$root = Split-Path -Parent $PSScriptRoot
$qa = Join-Path $root "target\qa"
$outDir = if ($OutDir -ne "") { $OutDir } else { Join-Path $qa "shots" }
New-Item -ItemType Directory -Force -Path $qa, $outDir | Out-Null

$env:CODESWITCHER_DEMO = "1"
$env:CODESWITCHER_DATA_DIR = Join-Path $qa "data"
$env:CODEX_HOME = Join-Path $qa "codex_home"
$env:CLAUDE_CONFIG_DIR = Join-Path $qa "claude_home"
$env:OPENCODE_DATA_DIR = Join-Path $qa "opencode_home"
$env:CODESWITCHER_PAGE = $Page
$env:CODESWITCHER_THEME = $Theme
if ($Open -ne "") { $env:CODESWITCHER_OPEN = $Open } else { Remove-Item Env:\CODESWITCHER_OPEN -ErrorAction SilentlyContinue }

$proc = Start-Process -FilePath (Join-Path $root "target\debug\code-shift.exe") -PassThru
$h = [IntPtr]::Zero
for ($i = 0; $i -lt 40 -and $h -eq [IntPtr]::Zero; $i++) {
    Start-Sleep -Milliseconds 250
    $proc.Refresh()
    $h = $proc.MainWindowHandle
}
Start-Sleep -Milliseconds 2200

$r = New-Object QaCap+RECT
[QaCap]::GetWindowRect($h, [ref]$r) | Out-Null
$w = $r.Right - $r.Left; $ht = $r.Bottom - $r.Top
$bmp = New-Object System.Drawing.Bitmap($w, $ht)
$g = [System.Drawing.Graphics]::FromImage($bmp)
$hdc = $g.GetHdc()
[QaCap]::PrintWindow($h, $hdc, 2) | Out-Null
$g.ReleaseHdc($hdc); $g.Dispose()
$bmp.Save((Join-Path $outDir "$Name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()

$proc.CloseMainWindow() | Out-Null
Start-Sleep -Milliseconds 500
if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force }
Write-Output "saved $Name.png (${w}x${ht})"
