# Installs custom\out over an installed WinRust of the SAME version this branch is based on, applies custom\settings and
# turns the WinRust-update task off (an update would replace these files). Run as administrator, as the user who uses WinRust.
# The files it replaces are kept in custom\backup; install.ps1 -Restore puts them back.
param([switch]$Restore)
$ErrorActionPreference = 'Stop'
$files = @{ 'topbar.exe' = "$env:ProgramFiles\topbar\topbar.exe"; 'reshell.exe' = "$env:ProgramFiles\topbar\reshell.exe"; 'rtaskmgr-win32.exe' = "$env:ProgramFiles\rtaskmgr\rtaskmgr-win32.exe"; 'rust-explorer.exe' = "$env:ProgramFiles\rust-explorer\rust-explorer.exe" }
$from = if ($Restore) { "$PSScriptRoot\backup" } else { "$PSScriptRoot\out" }
$use = @($files.Keys | Where-Object { (Test-Path "$from\$_") -and (Test-Path $files[$_]) })
if (-not $use) { throw "nothing to install in $from" }
if (-not $Restore) {
    Disable-ScheduledTask WinRust-update | Out-Null
    New-Item -ItemType Directory -Force "$PSScriptRoot\backup" | Out-Null
    foreach ($f in $use) { if (-not (Test-Path "$PSScriptRoot\backup\$f")) { Copy-Item $files[$f] "$PSScriptRoot\backup\$f" } }
    Copy-Item "$PSScriptRoot\settings\appdata\*" $env:APPDATA -Recurse -Force
    Copy-Item "$PSScriptRoot\settings\programdata\*" "$env:ProgramData\WinRust" -Recurse -Force
}
$tasks = 'reshell', 'topbar', 'rs-overlay' # reshell first: it brings the Windows taskbar back when the bar stops
foreach ($t in $tasks) { Stop-ScheduledTask $t -ErrorAction SilentlyContinue }
Get-Process reshell, topbar, rs-shell, rust-explorer, rtaskmgr-win32 -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep 1
try { foreach ($f in $use) { Copy-Item "$from\$f" $files[$f] -Force; "installed $f" } }
finally { foreach ($t in 'topbar', 'rs-overlay', 'reshell') { Start-ScheduledTask $t } }
Start-Sleep 8
if (-not (Get-Process topbar -ErrorAction SilentlyContinue)) { Write-Warning 'topbar is not running: use install.ps1 -Restore' }
