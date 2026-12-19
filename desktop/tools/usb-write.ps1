# Writes a Phai ISO onto a USB stick as it is (Rufus's DD mode) and reads every byte back to compare.
# Run as administrator (Windows asks). EVERYTHING ON THE STICK IS ERASED.
#
#   powershell -ExecutionPolicy Bypass -File desktop\tools\usb-write.ps1 -Iso FILE -Serial SERIAL [-Log FILE]
#
# The stick is named by its serial number (Get-Disk | fl Number,FriendlyName,SerialNumber), never by its
# disk number, which changes when another is plugged in. Refused: a disk that is not USB, one Windows
# starts from, two with the same serial number, one smaller than the ISO.
param([Parameter(Mandatory)][string]$Iso, [Parameter(Mandatory)][string]$Serial, [string]$Log = "$env:TEMP\phai-usb.log")
$ErrorActionPreference = 'Stop'
function Say($t) { Write-Host $t; Add-Content -Path $Log -Value $t -Encoding UTF8 }
Set-Content -Path $Log -Value "start $(Get-Date -Format s)" -Encoding UTF8
try {
    $size = (Get-Item -LiteralPath $Iso).Length
    if ($size -eq 0 -or $size % 512) { throw "$Iso is not a whole disk image" }
    $found = @(Get-Disk | Where-Object { $_.BusType -eq 'USB' -and $_.SerialNumber.Trim() -eq $Serial.Trim() })
    if ($found.Count -ne 1) { throw "$($found.Count) USB disks with serial number $Serial" }
    $disk = $found[0]
    if ($disk.IsBoot -or $disk.IsSystem) { throw 'Windows starts from that disk' }
    if ($disk.Size -lt $size) { throw 'the stick is smaller than the ISO' }
    Say "stick: disk $($disk.Number) $($disk.FriendlyName) $($disk.Size) bytes; ISO: $size bytes"
    # its partitions taken off, so Windows holds none of them while the image is written
    if ($disk.PartitionStyle -ne 'RAW') { Clear-Disk -Number $disk.Number -RemoveData -RemoveOEM -Confirm:$false }
    $path = "\\.\PhysicalDrive$($disk.Number)"
    $buf = New-Object byte[] (4MB)
    $in = [IO.File]::OpenRead($Iso)
    $want = [Security.Cryptography.SHA256]::Create()
    $out = New-Object IO.FileStream $path, 'Open', 'ReadWrite', 'ReadWrite', 4096, ([IO.FileOptions]::WriteThrough)
    $done = 0; $next = 10
    while (($n = $in.Read($buf, 0, $buf.Length)) -gt 0) {
        $out.Write($buf, 0, $n)
        [void]$want.TransformBlock($buf, 0, $n, $null, 0)
        $done += $n
        if ($done * 100 / $size -ge $next) { Say "written $next%"; $next += 10 }
    }
    $out.Flush($true); $out.Close(); $in.Close()
    [void]$want.TransformFinalBlock($buf, 0, 0)
    # read back from the stick itself (no Windows cache: raw disks are read unbuffered)
    $got = [Security.Cryptography.SHA256]::Create()
    $in = New-Object IO.FileStream $path, 'Open', 'Read', 'ReadWrite'
    $left = $size
    while ($left -gt 0) {
        $n = $in.Read($buf, 0, $buf.Length)
        if ($n -le 0) { throw "the stick ended $left bytes early" }
        $use = [int][Math]::Min($n, $left)
        [void]$got.TransformBlock($buf, 0, $use, $null, 0)
        $left -= $use
    }
    $in.Close(); [void]$got.TransformFinalBlock($buf, 0, 0)
    $hex = { ($args[0].Hash | ForEach-Object { $_.ToString('x2') }) -join '' }
    $a = & $hex $want; $b = & $hex $got
    if ($a -ne $b) { throw "the stick differs from the ISO: $b, wanted $a" }
    Say "OK sha256 $b"
} catch { Say "FAILED: $_"; exit 1 }
