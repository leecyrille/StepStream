# Lets the card maker write to a virtual disk of 8 GB that has a drive with a file on it, as an SD card from a
# camera would. Then Windows itself and a look at the raw disk say whether it is right. Needs an administrator.
#
#   card-maker.ps1 "StepStream Card Maker.exe" made.img.gz
#
# The second file gets the first part of the disk, for starting it in QEMU (boot.sh).
param([string]$maker, [string]$made)
$ErrorActionPreference = 'Stop'
$vhd = "$env:RUNNER_TEMP\card.vhdx"
"create vdisk file=`"$vhd`" maximum=8192 type=expandable`nselect vdisk file=`"$vhd`"`nattach vdisk`nconvert mbr`ncreate partition primary`nformat fs=fat32 quick label=HOLIDAY`nassign letter=X" |
  Set-Content "$env:RUNNER_TEMP\make.txt"
diskpart /s "$env:RUNNER_TEMP\make.txt" | Out-Host
'photo' | Set-Content X:\photo.txt
$disk = (Get-Partition -DriveLetter X).DiskNumber
"disk $disk, $((Get-Disk $disk).Size) bytes"

$log = "$env:RUNNER_TEMP\maker.txt"
$options = @('--to-disk', $disk, '--set', 'pads=1', '--set', 'share_password=arrows', '--set', 'ssh_password=arrows',
  '--set', '"wifi_name=Test & net"', '--log', $log)
# A file that another program has open must not stop it.
$open = [IO.File]::Open('X:\photo.txt', 'Open', 'Read', 'ReadWrite')
$start = Get-Date
$p = Start-Process $maker $options -PassThru
$null = $p.Handle # or there is no exit code later
$ended = $p.WaitForExit(600000)
$open.Dispose()
"after $([int]((Get-Date) - $start).TotalSeconds) s: ended $ended, exit code $($p.ExitCode)"
if (Test-Path $log) { "the card maker says: $(Get-Content $log)" }
if (-not $ended -or $p.ExitCode -ne 0) { exit 1 }

# Windows' view of it.
Start-Sleep 3
Update-Disk $disk
$part = Get-Partition -DiskNumber $disk
$part | Format-Table PartitionNumber, Offset, Size, MbrType, DriveLetter | Out-Host
if (-not $part.DriveLetter) { $part | Add-PartitionAccessPath -AssignDriveLetter; $part = Get-Partition -DiskNumber $disk }
$drive = "$($part.DriveLetter):"
Get-Volume -DriveLetter $part.DriveLetter | Format-Table | Out-Host
Get-ChildItem "$drive\" | Format-Table Name, Length | Out-Host
$text = Get-Content "$drive\stepstream.txt"
$text | Select-String '^[a-z]' | Out-Host
foreach ($line in 'wifi_name=Test & net', 'pads=1', 'share_password=arrows', 'sound=auto') {
  if ($text -notcontains $line) { "missing: $line"; exit 1 }
}
if ((Get-Volume -DriveLetter $part.DriveLetter).FileSystemLabel -ne 'STEPSTREAM') { 'wrong label'; exit 1 }

# The raw beginning of the disk, up to the end of that part.
$size = $part.Offset + $part.Size
$in = [IO.File]::Open("\\.\PhysicalDrive$disk", 'Open', 'Read', 'ReadWrite')
$out = [IO.Compression.GZipStream]::new([IO.File]::Create("$PWD\$made"), [IO.Compression.CompressionLevel]::Fastest)
$block = [byte[]]::new(4MB)
for ($at = 0; $at -lt $size; $at += $n) { $n = $in.Read($block, 0, $block.Length); if (-not $n) { break }; $out.Write($block, 0, $n) }
$out.Dispose(); $in.Dispose()
"$at bytes of the disk in $made"
"select vdisk file=`"$vhd`"`ndetach vdisk" | Set-Content "$env:RUNNER_TEMP\end.txt"
diskpart /s "$env:RUNNER_TEMP\end.txt" | Out-Null
