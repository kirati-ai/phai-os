# JPEG XR test pictures (w_*.jxr), written by Windows' own JPEG XR encoder (WIC's, through WPF's
# WmpBitmapEncoder): every setting it offers - lossless and lossy at several qualities, the three
# overlap levels, 4:0:0 / 4:2:0 / 4:2:2 / 4:4:4, spatial and frequency order, tiles, alpha planar
# and interleaved, grey, black-and-white, 16 bits a sample, 5-6-5 - from the pattern and the photo
# of make_wic.py. wic_decode.ps1 then writes what WIC decodes each to. Run from this folder after
# make_wic.py: powershell -NoProfile -File make_jxr.ps1
Add-Type -AssemblyName PresentationCore
Add-Type -AssemblyName WindowsBase
$I = [System.Windows.Media.Imaging.BitmapFrame]
$PF = [System.Windows.Media.PixelFormats]

function Load($name) {
    $s = [System.IO.File]::OpenRead((Join-Path $PWD $name))
    $d = [System.Windows.Media.Imaging.BitmapDecoder]::Create($s, [System.Windows.Media.Imaging.BitmapCreateOptions]::PreservePixelFormat, [System.Windows.Media.Imaging.BitmapCacheOption]::OnLoad)
    $s.Close()
    return $d.Frames[0]
}

function As($src, $fmt) {
    return New-Object System.Windows.Media.Imaging.FormatConvertedBitmap($src, $fmt, $null, 0)
}

# Scaled up by whole pixels: a picture larger than a few macroblocks (16 x 16) and tiles
function Bigger($src, $k) {
    $t = New-Object System.Windows.Media.ScaleTransform($k, $k)
    return New-Object System.Windows.Media.Imaging.TransformedBitmap($src, $t)
}

function Save($name, $src, [hashtable]$opts) {
    $e = New-Object System.Windows.Media.Imaging.WmpBitmapEncoder
    foreach ($k in $opts.Keys) { $e.$k = $opts[$k] }
    $e.Frames.Add($I::Create($src))
    $f = [System.IO.File]::Create((Join-Path $PWD $name))
    try { $e.Save($f) } finally { $f.Close() }
    "{0}: {1} bytes" -f $name, (Get-Item $name).Length
}

$pattern = Load 'w_24bit.bmp'        # 37 x 29, sharp edges
$alpha = Load 'w_v5alpha.bmp'        # 37 x 29 with alpha
$photo = Load 'w_jpeg.tif'           # 64 x 48 photo
$big = As (Bigger $photo 3) $PF::Bgr24   # 192 x 144

$bgr = As $pattern $PF::Bgr24
Save 'w_lossless.jxr' $bgr @{ Lossless = $true }
Save 'w_q90.jxr' (As $photo $PF::Bgr24) @{ ImageQualityLevel = 0.9 }
Save 'w_q50.jxr' (As $photo $PF::Bgr24) @{ ImageQualityLevel = 0.5 }
Save 'w_q10.jxr' (As $photo $PF::Bgr24) @{ ImageQualityLevel = 0.1 }
foreach ($ol in 0, 1, 2) {
    Save "w_ol$ol.jxr" (As $photo $PF::Bgr24) @{ UseCodecOptions = $true; QualityLevel = 20; OverlapLevel = $ol }
}
foreach ($ss in 0, 1, 2, 3) {
    Save "w_ss$ss.jxr" (As $photo $PF::Bgr24) @{ UseCodecOptions = $true; QualityLevel = 10; SubsamplingLevel = $ss }
}
# 4:2:0 and 4:2:2 with both levels of overlap (the chroma's first level is its own filter)
foreach ($ss in 1, 2) {
    Save "w_ss${ss}_ol2.jxr" (As $photo $PF::Bgr24) @{ UseCodecOptions = $true; QualityLevel = 10; SubsamplingLevel = $ss; OverlapLevel = 2 }
}
Save 'w_freq.jxr' $big @{ UseCodecOptions = $true; QualityLevel = 15; FrequencyOrder = $true }
Save 'w_tiles.jxr' $big @{ UseCodecOptions = $true; QualityLevel = 15; HorizontalTileSlices = 2; VerticalTileSlices = 1 }
Save 'w_tiles_freq.jxr' $big @{ UseCodecOptions = $true; QualityLevel = 15; HorizontalTileSlices = 1; VerticalTileSlices = 2; FrequencyOrder = $true; OverlapLevel = 2 }
Save 'w_big_lossless.jxr' $big @{ Lossless = $true }
Save 'w_alpha.jxr' (As $alpha $PF::Bgra32) @{ Lossless = $true }
Save 'w_alpha_q.jxr' (As $alpha $PF::Bgra32) @{ UseCodecOptions = $true; QualityLevel = 20; AlphaQualityLevel = 40 }
Save 'w_alpha_il.jxr' (As $alpha $PF::Bgra32) @{ UseCodecOptions = $true; QualityLevel = 20; InterleavedAlpha = $true }
# spatial order (macroblock by macroblock), which the encoder does only when told: the files above
# are in frequency order (lossless ones stay so, told or not)
Save 'w_spatial.jxr' (As $photo $PF::Bgr24) @{ UseCodecOptions = $true; QualityLevel = 20; FrequencyOrder = $false }
Save 'w_spatial_tiles.jxr' $big @{ UseCodecOptions = $true; QualityLevel = 15; HorizontalTileSlices = 2; VerticalTileSlices = 2; FrequencyOrder = $false; OverlapLevel = 2 }
Save 'w_spatial_ss1.jxr' (As $photo $PF::Bgr24) @{ UseCodecOptions = $true; QualityLevel = 10; SubsamplingLevel = 1; FrequencyOrder = $false }
Save 'w_spatial_alpha_il.jxr' (As $alpha $PF::Bgra32) @{ UseCodecOptions = $true; QualityLevel = 20; InterleavedAlpha = $true; FrequencyOrder = $false }
Save 'w_pbgra.jxr' (As $alpha $PF::Pbgra32) @{ Lossless = $true }
Save 'w_bgr32.jxr' (As $pattern $PF::Bgr32) @{ ImageQualityLevel = 0.8 }
Save 'w_gray.jxr' (As $photo $PF::Gray8) @{ ImageQualityLevel = 0.7 }
Save 'w_gray_lossless.jxr' (As $pattern $PF::Gray8) @{ Lossless = $true }
Save 'w_bw.jxr' (As $pattern $PF::BlackWhite) @{ Lossless = $true }
Save 'w_rgb48.jxr' (As $photo $PF::Rgb48) @{ ImageQualityLevel = 0.9 }
Save 'w_gray16.jxr' (As $photo $PF::Gray16) @{ Lossless = $true }
Save 'w_bgr565.jxr' (As $pattern $PF::Bgr565) @{ Lossless = $true }
Save 'w_bgr555.jxr' (As $pattern $PF::Bgr555) @{ ImageQualityLevel = 0.9 }
Save 'w_rgba64.jxr' (As $alpha $PF::Rgba64) @{ ImageQualityLevel = 0.9 }
Save 'w_cmyk.jxr' (As $photo $PF::Cmyk32) @{ Lossless = $true }
# floating point (high dynamic range) from WPF; the other HDR kinds and n channels are
# make_jxr_hdr.ps1's
Save 'w_float.jxr' (As $photo $PF::Rgba128Float) @{ ImageQualityLevel = 0.9 }

# SPATIAL_XFRM_PRIMARY (tag 0xBC02, A.7.19) of w_lossless.jxr set to 1..7 in copies: turned and
# flipped as Windows shows them
$src = [System.IO.File]::ReadAllBytes((Join-Path $PSScriptRoot 'w_lossless.jxr'))
$ifd = [BitConverter]::ToUInt32($src, 4)
$count = [BitConverter]::ToUInt16($src, $ifd)
for ($e = 0; $e -lt $count; $e++) {
    $at = $ifd + 2 + 12 * $e
    if ([BitConverter]::ToUInt16($src, $at) -eq 0xBC02) {
        for ($x = 1; $x -le 7; $x++) {
            $copy = [byte[]]$src.Clone()
            $copy[$at + 8] = $x
            [System.IO.File]::WriteAllBytes((Join-Path $PSScriptRoot "w_xfrm$x.jxr"), $copy)
        }
    }
}
