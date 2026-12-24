Add-Type -AssemblyName System.Drawing
$path = $args[0]
if (-not $path) { $path = 'D:\Github\SoftwareManager\window.png' }
$bmp = [System.Drawing.Bitmap]::FromFile($path)
$w = $bmp.Width; $h = $bmp.Height
# 采样点：左侧栏、内容底、主色、文字
$rail = 0; $paper = 0; $green = 0; $white = 0; $dark = 0; $n = 0
for ($y = 40; $y -lt $h - 10; $y += 4) {
  for ($x = 10; $x -lt $w - 10; $x += 4) {
    $c = $bmp.GetPixel($x, $y)
    $n++
    if ($x -lt 232) {
      if ($c.R -lt 45 -and $c.G -lt 55 -and $c.B -lt 50) { $rail++ }
    } else {
      if ($c.R -gt 225 -and $c.G -gt 230 -and $c.B -gt 230) { $white++ }
      elseif ($c.R -gt 220 -and $c.G -gt 225 -and $c.B -gt 225) { $paper++ }
      elseif ($c.G -gt ($c.R + 25) -and $c.G -gt 80) { $green++ }
      elseif ($c.R -lt 70 -and $c.G -lt 80 -and $c.B -lt 80) { $dark++ }
    }
  }
}
$bmp.Dispose()
Write-Output ("size={0}x{1} samples={2} leftrail_dark={3} content_white={4} paper={5} signalgreen={6} ink_dark={7}" -f $w,$h,$n,$rail,$white,$paper,$green,$dark)
