# 生成 NPUTune 应用图标（256x256 PNG 压缩的 ICO，Windows Vista+ 支持）
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$out = Join-Path $PSScriptRoot '..\app\src\main\resources\nputune.ico'
New-Item -ItemType Directory -Force -Path (Split-Path $out -Parent) | Out-Null

$size = 256
$bmp = New-Object System.Drawing.Bitmap $size, $size
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
$g.Clear([System.Drawing.Color]::Transparent)
$g.FillEllipse((New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255, 22, 88, 190))), 4, 4, 248, 248)
$g.FillEllipse((New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255, 64, 170, 255))), 168, 42, 52, 52)
$font = New-Object System.Drawing.Font('Segoe UI', 120, [System.Drawing.FontStyle]::Bold, [System.Drawing.GraphicsUnit]::Pixel)
$g.DrawString('N', $font, [System.Drawing.Brushes]::White, 66, 54)
$g.Dispose()

$png = New-Object System.IO.MemoryStream
$bmp.Save($png, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()
$bytes = $png.ToArray()

$fs = [System.IO.File]::Create($out)
$bw = New-Object System.IO.BinaryWriter $fs
$bw.Write([uint16]0)       # reserved
$bw.Write([uint16]1)       # type = icon
$bw.Write([uint16]1)       # count
$bw.Write([byte]0)         # width 256 encoded as 0
$bw.Write([byte]0)         # height 256
$bw.Write([byte]0)         # colors
$bw.Write([byte]0)         # reserved
$bw.Write([uint16]1)       # planes
$bw.Write([uint16]32)      # bit count
$bw.Write([uint32]$bytes.Length)
$bw.Write([uint32]22)      # offset
$bw.Write($bytes)
$bw.Close(); $fs.Close()
Write-Output "icon written: $out ($($bytes.Length) bytes png)"
