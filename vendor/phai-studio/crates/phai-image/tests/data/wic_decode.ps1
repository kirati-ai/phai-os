# What Windows' own imaging (WIC, through WPF's BitmapDecoder) decodes each test picture to: the
# first frame, as straight (not premultiplied) RGBA bytes, in NAME_EXT.rgba - what Phai Studio's
# PictureBox showed before phai-image read these kinds. ICO and CUR are left to make_wic.py (see
# there). Run from this folder after make_wic.py: powershell -NoProfile -File wic_decode.ps1
Add-Type -AssemblyName PresentationCore
# make_wic.py writes these from Pillow (it says why)
$pillow = @('w_ccitt.tif', 'w_cmyk.tif', 'w_cmyk.jpg')
$names = Get-ChildItem -File | Where-Object { $_.Name -match '^w_.*\.(bmp|tif|dds|jpg|jxr)$' -and $pillow -notcontains $_.Name } | Sort-Object Name
foreach ($f in $names) {
    $out = ($f.Name -replace '\.', '_') + '.rgba'
    try {
        $s = [System.IO.File]::OpenRead($f.FullName)
        $d = [System.Windows.Media.Imaging.BitmapDecoder]::Create($s, [System.Windows.Media.Imaging.BitmapCreateOptions]::PreservePixelFormat, [System.Windows.Media.Imaging.BitmapCacheOption]::OnLoad)
        $s.Close()
        $frame = $d.Frames[0]
        $c = New-Object System.Windows.Media.Imaging.FormatConvertedBitmap($frame, [System.Windows.Media.PixelFormats]::Bgra32, $null, 0)
        $w = $c.PixelWidth; $h = $c.PixelHeight
        $px = New-Object byte[] ($w * $h * 4)
        $c.CopyPixels($px, $w * 4, 0)
        for ($i = 0; $i -lt $px.Length; $i += 4) { $b = $px[$i]; $px[$i] = $px[$i + 2]; $px[$i + 2] = $b }
        [System.IO.File]::WriteAllBytes((Join-Path $PWD $out), $px)
        "{0}: {1}x{2} {3}" -f $f.Name, $w, $h, $frame.Format
    } catch {
        "{0}: WIC cannot open it ({1})" -f $f.Name, $_.Exception.InnerException.Message
    }
}
