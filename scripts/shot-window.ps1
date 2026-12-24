Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class W2 {
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint f);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int ht, bool repaint);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr h);
  public struct RECT { public int L, T, R, B; }
}
"@
$p = Get-Process StackDeck -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $p) { Write-Output "no-window"; exit }
$h = $p.MainWindowHandle

[W2]::ShowWindow($h, 9) | Out-Null
[W2]::BringWindowToTop($h) | Out-Null
[W2]::SetForegroundWindow($h) | Out-Null
Start-Sleep -Milliseconds 1200

$r = New-Object W2+RECT
[W2]::GetWindowRect($h, [ref]$r) | Out-Null
$w = $r.R - $r.L; $hh = $r.B - $r.T
Write-Output ("rect={0}x{1} at {2},{3}  foreground={4}" -f $w,$hh,$r.L,$r.T, ([W2]::GetForegroundWindow() -eq $h))

# 首选 PrintWindow + PW_RENDERFULLCONTENT（WebView2 需要）
$bmp = New-Object System.Drawing.Bitmap $w, $hh
$g = [System.Drawing.Graphics]::FromImage($bmp)
$hdc = $g.GetHdc()
$ok = [W2]::PrintWindow($h, $hdc, 2)
$g.ReleaseHdc($hdc)
Write-Output "printwindow=$ok"
if (-not $ok) {
  $g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size)
  Write-Output "used CopyFromScreen"
}
$bmp.Save('D:\Github\SoftwareManager\window.png')
$g.Dispose(); $bmp.Dispose()
Write-Output "saved"
