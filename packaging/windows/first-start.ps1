# The released zip on a Windows that never had StepStream: unpack it, start it as a person
# does, look at it, play a song, make the shortcuts.
#
#   packaging/windows/first-start.ps1 out
#
# Runs by .github/workflows/windows-first-start.yml. GitHub's Windows has no graphics card and no sound,
# and it never shows the "Windows protected your PC" question.
param([string]$Out = "out")
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$bad = 0
function Check([string]$what, $ok, [string]$more = "") {
  $line = "$(if ($ok) { 'ok ' } else { 'BAD' }) $what$(if ($more) { ": $more" })"
  Write-Host $line
  Add-Content "$Out\report.txt" $line
  if (-not $ok) { $script:bad++ }
}
function Shot([string]$name) {
  Add-Type -AssemblyName System.Windows.Forms, System.Drawing
  $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
  $p = New-Object Drawing.Bitmap $b.Width, $b.Height
  $g = [Drawing.Graphics]::FromImage($p)
  try { $g.CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size) } catch { Write-Host "no picture: $_" }
  $p.Save("$Out\$name.png")
}
$os = Get-CimInstance Win32_OperatingSystem
Add-Content "$Out\report.txt" "$($os.Caption) $($os.Version) $env:PROCESSOR_ARCHITECTURE"
$dir = "$env:USERPROFILE\Downloads\StepStream test"
New-Item -ItemType Directory -Force $dir | Out-Null
$zip = "$dir\StepStream-windows-x64.zip"
Invoke-WebRequest "https://github.com/leecyrille/StepStream/releases/latest/download/StepStream-windows-x64.zip" -OutFile $zip
# As a browser marks a download.
Set-Content -Path $zip -Stream Zone.Identifier -Value "[ZoneTransfer]`r`nZoneId=3"
New-Item -ItemType Directory -Force "$dir\unpacked" | Out-Null
if ($os.Caption -match "Server") {
  # Its File Explorer stops at a download with a question that Windows at home doesn't ask.
  Unblock-File $zip
  Expand-Archive $zip "$dir\unpacked"
} else {
  # What the File Explorer's "Extract all" uses.
  $shell = New-Object -ComObject Shell.Application
  $shell.NameSpace("$dir\unpacked").CopyHere($shell.NameSpace($zip).Items(), 0x614)
}
$game = "$dir\unpacked\STEPcraft"
Check "the zip unpacks" (Test-Path "$game\StepStream Unlocked.exe")
$config = "$env:APPDATA\STEPcraft\config"
Check "nothing of the game is here yet" (-not (Test-Path $config))
Start-Process "$game\StepStream Unlocked.exe"
Start-Sleep 40
Shot "1-first-start"
$log = Get-Content "$config\logs\stepcraft.log" -Raw -ErrorAction SilentlyContinue
Copy-Item "$config\logs\stepcraft.log" "$Out\first.log" -ErrorAction SilentlyContinue
Check "starts with a double-click" ($log -match "first frame")
Check "the window is there" ([bool](Get-Process stepcraft -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0))
Get-Process stepcraft -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep 3
Start-Process "$game\stepcraft.exe" "--autoplay --profile C450 --show-all --quit-after 70 --screenshot-after 45 --screenshot-path `"$Out\3-song-own.png`""
Start-Sleep 45
Shot "2-song"
Start-Sleep 45
$log = Get-Content "$config\logs\stepcraft.log" -Raw
Copy-Item "$config\logs\stepcraft.log" "$Out\song.log"
Check "finds its own songs" ($log -match " [1-9]\d* songs \(") ([regex]::Match($log, "\d+ songs \(").Value.Trim(" ("))
Check "the visualizer's library loads" ($log -match "visualizer: projectM \d")
# It needs OpenGL 3.3, which Windows has only with a graphics card's driver.
Write-Host ([regex]::Match($log, "visualizer: projectM stopped.*").Value)
Check "closes by itself when told to" (-not (Get-Process stepcraft -ErrorAction SilentlyContinue))
Get-Process stepcraft -ErrorAction SilentlyContinue | Stop-Process -Force
$p = Start-Process "$game\stepcraft.exe" "shortcuts" -Wait -PassThru
$links = Get-ChildItem "$env:APPDATA\Microsoft\Windows\Start Menu\Programs", ([Environment]::GetFolderPath("Desktop")) -Recurse -Filter "StepStream*.lnk"
Check "makes its shortcuts" ($links.Count -gt 0) "$($links.Count)"
Get-Content "$Out\report.txt"
exit $bad
