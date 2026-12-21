# JPEG XR test pictures of high dynamic range and n channels (w_hdr_*.jxr, w_nc*.jxr), written by
# Windows' own JPEG XR encoder through WIC itself (wic_native.cs: WPF's encoder takes none of
# half, fixed point, RGBE or n channels), from the photo of make_wic.py made brighter left to
# right (a quarter to 3.75 times white), its top rows below 0, alpha a ramp downwards. Beside
# each: NAME_jxr.raw, the samples WIC decodes it to in its own format, and NAME_jxr.rgba, what WIC
# makes of it as 8-bit RGBA. Run from this folder after make_wic.py:
# powershell -NoProfile -File make_jxr_hdr.ps1
Add-Type -AssemblyName PresentationCore
Add-Type -AssemblyName WindowsBase
Add-Type -Path (Join-Path $PSScriptRoot 'wic_native.cs')
$s = [System.IO.File]::OpenRead((Join-Path $PWD 'w_jpeg.tif'))
$d = [System.Windows.Media.Imaging.BitmapDecoder]::Create($s, 'PreservePixelFormat', 'OnLoad'); $s.Close()
$photo = $d.Frames[0]
$c = New-Object System.Windows.Media.Imaging.FormatConvertedBitmap($photo, [System.Windows.Media.PixelFormats]::Rgba128Float, $null, 0)
$w = $c.PixelWidth; $h = $c.PixelHeight
$src = New-Object float[] ($w * $h * 4); $c.CopyPixels($src, $w * 16, 0)
$hdr = [PhaiWic.Hdr]::Make($src, $w, $h)
$c8 = New-Object System.Windows.Media.Imaging.FormatConvertedBitmap($photo, [System.Windows.Media.PixelFormats]::Bgra32, $null, 0)
$bytes = New-Object byte[] ($w * $h * 4); $c8.CopyPixels($bytes, $w * 4, 0)
for ($i = 0; $i -lt $bytes.Length; $i += 4) { $b = $bytes[$i]; $bytes[$i] = $bytes[$i + 2]; $bytes[$i + 2] = $b }

# WIC's pixel formats by their GUID's last byte (Table A.6)
function One($name, $last, $pixels, $names, $values) {
  $file = Join-Path $PWD "$name.jxr"
  [PhaiWic.Wic]::Encode($file, $w, $h, $last, $pixels, $names, $values)
  $ww = 0; $hh = 0; $f = ''
  [System.IO.File]::WriteAllBytes((Join-Path $PWD "${name}_jxr.raw"), [PhaiWic.Wic]::Decode($file, -1, [ref]$ww, [ref]$hh, [ref]$f))
  $px = [PhaiWic.Wic]::Decode($file, 0x0f, [ref]$ww, [ref]$hh, [ref]$f)
  for ($i = 0; $i -lt $px.Length; $i += 4) { $b = $px[$i]; $px[$i] = $px[$i + 2]; $px[$i + 2] = $b }
  [System.IO.File]::WriteAllBytes((Join-Path $PWD "${name}_jxr.rgba"), $px)
  "{0}: {1} bytes" -f $name, (Get-Item $file).Length
}
function Hdr($name, $last, $names, $values) { One "w_hdr_$name" $last ([PhaiWic.Hdr]::Pack($hdr, $w, $h, $last)) $names $values }

$kinds = [ordered]@{ half_rgba = 0x3a; half_rgb = 0x3b; half_rgb64 = 0x42; half_gray = 0x3e;
  float_rgba = 0x19; float_prgba = 0x1a; float_rgb = 0x1b; float_gray = 0x11;
  fixed16_rgba = 0x1d; fixed16_rgb = 0x12; fixed16_rgb64 = 0x40; fixed16_gray = 0x13;
  fixed32_rgba = 0x1e; fixed32_rgb = 0x18; fixed32_rgb128 = 0x41; fixed32_gray = 0x3f; rgbe = 0x3d }
foreach ($k in $kinds.Keys) { Hdr $k $kinds[$k] @('Lossless') @($true) }
# lossy, with overlap and 4:2:0 too
Hdr 'half_q' 0x3b @('ImageQuality') @([single]0.8)
Hdr 'float_q' 0x19 @('ImageQuality', 'Overlap', 'Subsampling') @([single]0.7, [byte]2, [byte]1)
Hdr 'fixed16_q' 0x12 @('ImageQuality') @([single]0.6)
Hdr 'fixed32_q' 0x18 @('ImageQuality', 'Overlap') @([single]0.8, [byte]0)
Hdr 'rgbe_q' 0x3d @('ImageQuality') @([single]0.8)
Hdr 'float_gray_q' 0x11 @('ImageQuality') @([single]0.7)
# small ones of alpha and premultiplied light, for tests/odd.rs (every length of a file is tried)
Hdr 'float_prgba_q' 0x1a @('ImageQuality') @([single]0.6)

# n channels: 3, 4, 5, 8, and 3, 4 or 8 with alpha
$nc = [ordered]@{ nc3 = @(0x20, 3, $false); nc4 = @(0x21, 4, $false); nc5 = @(0x22, 5, $false); nc8 = @(0x25, 8, $false);
  nc3a = @(0x2e, 4, $true); nc4a = @(0x2f, 5, $true); nc8a = @(0x33, 9, $true) }
foreach ($k in $nc.Keys) { $v = $nc[$k]; One "w_$k" $v[0] ([PhaiWic.Hdr]::Channels($bytes, $w, $h, $v[1], $v[2])) @('Lossless') @($true) }
One 'w_nc3_q' 0x20 ([PhaiWic.Hdr]::Channels($bytes, $w, $h, 3, $false)) @('ImageQuality') @([single]0.7)
One 'w_nc4a_q' 0x2f ([PhaiWic.Hdr]::Channels($bytes, $w, $h, 5, $true)) @('ImageQuality') @([single]0.6)
