Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class W3 {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint f);
  public struct RECT { public int L, T, R, B; }
}
"@
[W3]::SetProcessDPIAware() | Out-Null
$p = Get-Process stackdeck-setup -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $p) { Write-Output "no-window"; exit 1 }
$h = $p.MainWindowHandle
[W3]::ShowWindow($h, 9) | Out-Null
[W3]::SetForegroundWindow($h) | Out-Null
Start-Sleep -Milliseconds 900
$r = New-Object W3+RECT
[W3]::GetWindowRect($h, [ref]$r) | Out-Null
$w=$r.R-$r.L; $hh=$r.B-$r.T
$bmp = New-Object System.Drawing.Bitmap $w,$hh
$g=[System.Drawing.Graphics]::FromImage($bmp); $hdc=$g.GetHdc(); $ok=[W3]::PrintWindow($h,$hdc,2); $g.ReleaseHdc($hdc)
if(-not $ok){$g.CopyFromScreen($r.L,$r.T,0,0,$bmp.Size)}
$bmp.Save("D:\Github\SoftwareManager\installer-shot.png")
$g.Dispose();$bmp.Dispose()
Write-Output ("rect={0}x{1} title={2} saved={3}" -f $w,$hh,$p.MainWindowTitle,$ok)