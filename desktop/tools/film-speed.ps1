# Runs a measuring program held to a few of this computer's processors, and prints its processor time beside its
# wall time (desktop/docs/h264-speed-2026-12-28.md). Mask 0xF is threads 0-3: two cores of two threads, as an i3-6100U.
#   powershell -File desktop/tools/film-speed.ps1 -Mask 0xF -Runs 3 PROGRAM ARGUMENTS...
param([int64]$Mask = 0xF, [int]$Runs = 3, [Parameter(Position = 0)][string]$Program, [Parameter(ValueFromRemainingArguments)][string[]]$Rest)
# this shell first: the program inherits its processors from its start
(Get-Process -Id $PID).ProcessorAffinity = [IntPtr]$Mask
for ($i = 0; $i -lt $Runs; $i++) {
    $p = New-Object System.Diagnostics.Process
    $p.StartInfo.FileName = $Program
    $p.StartInfo.Arguments = ($Rest | ForEach-Object { '"' + $_ + '"' }) -join ' '
    $p.StartInfo.UseShellExecute = $false
    $p.StartInfo.RedirectStandardOutput = $true
    $null = $p.Start()
    $null = $p.Handle
    $said = $p.StandardOutput.ReadToEnd().Trim()
    $p.WaitForExit()
    $cpu = $p.TotalProcessorTime.TotalMilliseconds
    $n = if ($said -match ' (\d+) frames') { [int]$Matches[1] } else { 0 }
    $of = if ($n) { ' = {0:N2} ms a frame' -f ($cpu / $n) } else { '' }
    "$said | processor {0:N0} ms$of" -f $cpu
}
