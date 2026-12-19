# Writes a Phai ISO onto a USB stick as it is (Rufus's DD mode) and reads every byte back to compare.
# Run as administrator (Windows asks). EVERYTHING ON THE STICK IS ERASED.
#
#   powershell -ExecutionPolicy Bypass -File desktop\tools\usb-write.ps1 -Iso FILE -Serial SERIAL [-Log FILE]
#
# The stick is named by its serial number (Get-Disk | fl Number,FriendlyName,SerialNumber), never by its
# disk number, which changes when another is plugged in. Refused: a disk that is not USB, one Windows
# starts from, two with the same serial number, one smaller than the ISO.
#
#   -TryFile FILE    instead of a stick: writes onto an ordinary file that is there already, at least the ISO's
#                    size, by the same code (a test, no administrator needed)
param([Parameter(Mandatory)][string]$Iso, [string]$Serial, [string]$Log = "$env:TEMP\phai-usb.log", [string]$TryFile)
$ErrorActionPreference = 'Stop'
function Say($t) { Write-Host $t; Add-Content -Path $Log -Value $t -Encoding UTF8 }
# .NET Framework's FileStream refuses a path like \\.\PhysicalDrive1: the handle is opened by CreateFileW
Add-Type -Namespace Phai -Name Raw -MemberDefinition @'
[DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
public static extern Microsoft.Win32.SafeHandles.SafeFileHandle CreateFileW(string name, uint access, uint share, IntPtr security, uint how, uint flags, IntPtr template);
'@
function Open-Raw([string]$path, [bool]$write) {
    $access = if ($write) { 3221225472 } else { 2147483648 }   # GENERIC_READ (and GENERIC_WRITE)
    $flags = if ($write) { 2147483648 } else { 0 }             # FILE_FLAG_WRITE_THROUGH
    $h = [Phai.Raw]::CreateFileW($path, [uint32]$access, 3, [IntPtr]::Zero, 3, [uint32]$flags, [IntPtr]::Zero)
    if ($h.IsInvalid) { throw "cannot open ${path}: $((New-Object ComponentModel.Win32Exception ([Runtime.InteropServices.Marshal]::GetLastWin32Error())).Message)" }
    $a = if ($write) { [IO.FileAccess]::ReadWrite } else { [IO.FileAccess]::Read }
    # the comma: a stream is not to be unrolled
    return , ([IO.FileStream]::new($h, $a, 4096))
}
Set-Content -Path $Log -Value "start $(Get-Date -Format s)" -Encoding UTF8
try {
    $size = (Get-Item -LiteralPath $Iso).Length
    if ($size -eq 0 -or $size % 512) { throw "$Iso is not a whole disk image" }
    if ($TryFile) {
        $path = (Resolve-Path -LiteralPath $TryFile).ProviderPath
        if ($path -like '\\.\*' -or (Get-Item -LiteralPath $path).Length -lt $size) { throw "$TryFile is not a file as large as the ISO" }
    } else {
        if (-not $Serial.Trim()) { throw 'no serial number given' }
        $found = @(Get-Disk | Where-Object { $_.BusType -eq 'USB' -and "$($_.SerialNumber)".Trim() -eq $Serial.Trim() })
        if ($found.Count -ne 1) { throw "$($found.Count) USB disks with serial number $Serial" }
        $disk = $found[0]
        if ($disk.IsBoot -or $disk.IsSystem) { throw 'Windows starts from that disk' }
        if ($disk.Size -lt $size) { throw 'the stick is smaller than the ISO' }
        Say "stick: disk $($disk.Number) $($disk.FriendlyName) $($disk.Size) bytes; ISO: $size bytes"
        # its partitions taken off, so Windows holds none of them while the image is written
        if ($disk.PartitionStyle -ne 'RAW') { Clear-Disk -Number $disk.Number -RemoveData -RemoveOEM -Confirm:$false }
        $path = "\\.\PhysicalDrive$($disk.Number)"
    }
    $buf = New-Object byte[] (4MB)
    $in = [IO.File]::OpenRead($Iso)
    $want = [Security.Cryptography.SHA256]::Create()
    $out = Open-Raw $path $true
    # the first 4 MB (the partition table) go last: Windows mounts nothing while the rest is written,
    # and a stick pulled out half way does not start
    $first = New-Object byte[] (4MB)
    $firstLen = $in.Read($first, 0, $first.Length)
    [void]$want.TransformBlock($first, 0, $firstLen, $null, 0)
    $done = [long]$firstLen; $next = 10
    [void]$out.Seek($done, 'Begin')
    while (($n = $in.Read($buf, 0, $buf.Length)) -gt 0) {
        $out.Write($buf, 0, $n)
        [void]$want.TransformBlock($buf, 0, $n, $null, 0)
        $done += $n
        if ($done * 100 / $size -ge $next) { Say "written $next%"; $next += 10 }
    }
    $out.Flush($true)
    [void]$out.Seek(0, 'Begin')
    $out.Write($first, 0, $firstLen)
    $out.Flush($true); $out.Close(); $in.Close()
    [void]$want.TransformFinalBlock($buf, 0, 0)
    # read back from the stick itself (no Windows cache: raw disks are read unbuffered)
    $got = [Security.Cryptography.SHA256]::Create()
    $in = Open-Raw $path $false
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
