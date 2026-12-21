# WIC's own samples of JPEG XR test files, as it decodes them without any conversion, rows top to
# bottom, channels as the file has them: NAME_jxr.raw16 little-endian 16-bit (Gray16: one; Rgb48:
# R, G, B), NAME_jxr.raw 8-bit (Cmyk32: C, M, Y, K). tests/jxr.rs compares phai-image's samples
# with them, one by one. Run from this folder: powershell -NoProfile -File wic_raw.ps1
Add-Type -AssemblyName PresentationCore
foreach ($n in 'w_gray16.jxr', 'w_rgb48.jxr', 'w_cmyk.jxr') {
  $s = [System.IO.File]::OpenRead((Join-Path $PSScriptRoot $n))
  $d = [System.Windows.Media.Imaging.BitmapDecoder]::Create($s, [System.Windows.Media.Imaging.BitmapCreateOptions]::PreservePixelFormat, [System.Windows.Media.Imaging.BitmapCacheOption]::OnLoad)
  $s.Close()
  $f = $d.Frames[0]
  $stride = [int][Math]::Floor(($f.PixelWidth * $f.Format.BitsPerPixel + 7) / 8)
  $px = New-Object byte[] ($stride * $f.PixelHeight)
  $f.CopyPixels($px, $stride, 0)
  [System.IO.File]::WriteAllBytes((Join-Path $PSScriptRoot ($n.Replace('.', '_') + $(if ($f.Format.BitsPerPixel / $f.Format.Masks.Count -eq 16) { '.raw16' } else { '.raw' }))), $px)
  "{0}: {1} {2}x{3}" -f $n, $f.Format, $f.PixelWidth, $f.PixelHeight
}
