# Keeps this WinRust install safe from antivirus mistakes and Windows updates.
#   protect.ps1 -Save      copy the installed programs, tasks, registry settings and preferences to "C:\Program Files\WinRust-backup"
#                          and exclude exactly those program files from Microsoft Defender. Run it again after every change.
#   protect.ps1 -Restore   put back whatever is missing or different, and start it (also: Start menu, "Repair WinRust")
#   protect.ps1 -Unprotect remove the Defender exclusions again (the copy stays)
# The copy lives in Program Files because only administrators can write there: a restore runs these files with full rights.
# WinRust.exe, the installer, is left out on purpose: Defender calls it a trojan, and nothing needs it once WinRust is installed.
param([switch]$Save, [switch]$Restore, [switch]$Unprotect, [switch]$Quiet)
$ErrorActionPreference = 'Stop'
$mode = if ($Save) { '-Save' } elseif ($Unprotect) { '-Unprotect' } else { '-Restore' }
$me = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Start-Process powershell -Verb RunAs -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`" $mode"
    return
}
$pf = $env:ProgramFiles; $bak = "$pf\WinRust-backup"
$dirs = 'topbar', 'rtaskmgr', 'wintools', 'photoview', 'rust-explorer', 'rust-settings', 'rs-search'
$tasks = 'topbar', 'rs-overlay', 'reshell', 'rtaskmgr', 'rs-launcher'
$menu = "$env:ProgramData\Microsoft\Windows\Start Menu\Programs"
$ifeo = 'HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options'
$keys = @('taskmgr.exe', 'notepad.exe', 'calc.exe', 'regedit.exe', 'mmc.exe', 'wmplayer.exe', 'SearchHost.exe' | ForEach-Object { "$ifeo\$_" }) +
    'HKLM\SOFTWARE\plugin-launcher', 'HKLM\SOFTWARE\WinRust', 'HKCU\Software\rs-shell', 'HKCU\Software\WinRust',
    'HKCU\Software\Classes\Directory\shell\open', 'HKCU\Software\Classes\Folder\shell\open', 'HKCU\Software\Classes\Drive\shell\open'
$winlogon = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon'
function Say($s) { Write-Host $s; if (Test-Path $bak) { "$(Get-Date -f 'yyyy-MM-dd HH:mm:ss') $s" | Add-Content "$bak\log.txt" } }
function Get-Programs($root) { foreach ($d in $dirs) { if (Test-Path "$root\$d") { Get-ChildItem "$root\$d" -Recurse -File -Filter *.exe } } }

if ($Save) {
    $missing = @($dirs | Where-Object { -not @(Get-ChildItem "$pf\$_" -File -Filter *.exe -ErrorAction SilentlyContinue) })
    if ($missing) { throw "not saving an incomplete install, missing: $($missing -join ', '). Run -Restore first." }
    $new = "$bak.new"
    if (Test-Path $new) { Remove-Item $new -Recurse -Force }
    'programs', 'tasks', 'registry', 'appdata', 'programdata', 'menu' | ForEach-Object { New-Item -ItemType Directory -Force "$new\$_" | Out-Null }
    foreach ($f in Get-Programs $pf) {
        $to = "$new\programs" + $f.FullName.Substring($pf.Length)
        New-Item -ItemType Directory -Force (Split-Path $to) | Out-Null
        Copy-Item $f.FullName $to
    }
    foreach ($t in $tasks) { if (Get-ScheduledTask $t -ErrorAction SilentlyContinue) { Export-ScheduledTask $t | Set-Content "$new\tasks\$t.xml" -Encoding Unicode } }
    $i = 0
    foreach ($k in $keys) { if (Test-Path "Registry::$($k -replace '^HKLM', 'HKEY_LOCAL_MACHINE' -replace '^HKCU', 'HKEY_CURRENT_USER')") { $i++; reg.exe export $k "$new\registry\$i.reg" /y | Out-Null } }
    "$((Get-ItemProperty $winlogon).AutoRestartShell)" | Set-Content "$new\registry\AutoRestartShell.txt"
    Get-ChildItem $env:APPDATA | Where-Object Name -match '^(topbar-|WinRust$|rtaskmgr$|rust-explorer$)' | Copy-Item -Destination "$new\appdata" -Recurse -Force
    if (Test-Path "$env:ProgramData\WinRust") { Copy-Item "$env:ProgramData\WinRust" "$new\programdata" -Recurse -Force }
    $sh = New-Object -ComObject WScript.Shell
    Get-ChildItem $menu -Recurse -Filter *.lnk | Where-Object { $sh.CreateShortcut($_.FullName).TargetPath -match '\\(topbar|rtaskmgr|wintools|photoview|rust-explorer|rust-settings|rs-search)\\[^\\]+\.exe$' } |
        Copy-Item -Destination "$new\menu" -Force
    Copy-Item $PSCommandPath "$new\protect.ps1" -Force
    if (Test-Path $bak) { if (Test-Path "$bak\log.txt") { Copy-Item "$bak\log.txt" $new }; Remove-Item $bak -Recurse -Force } # only once the new copy is complete
    Rename-Item $new $bak
    $l = $sh.CreateShortcut("$menu\Repair WinRust.lnk")
    $l.TargetPath = "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe"
    $l.Arguments = "-NoProfile -ExecutionPolicy Bypass -File `"$bak\protect.ps1`" -Restore"
    $l.Save()
    $files = @(Get-Programs $pf) + @(Get-Programs "$bak\programs") | ForEach-Object FullName
    Add-MpPreference -ExclusionPath $files
    $have = (Get-MpPreference).ExclusionPath
    Say "saved $(@(Get-Programs "$bak\programs").Count) programs, $(@(Get-ChildItem "$bak\tasks").Count) tasks, $i registry keys; Defender exclusions $(@($files | Where-Object { $have -contains $_ }).Count) of $($files.Count)"
}
elseif ($Unprotect) {
    $mine = @((Get-MpPreference).ExclusionPath | Where-Object { $_ -match '\\(topbar|rtaskmgr|wintools|photoview|rust-explorer|rust-settings|rs-search)\\[^\\]+\.exe$' -and $_ -like "$pf\*" })
    if ($mine) { Remove-MpPreference -ExclusionPath $mine }
    Say "removed $($mine.Count) Defender exclusions"
}
else {
    if (-not (Test-Path "$bak\programs")) { throw "there is no copy in $bak" }
    $fix = @(Get-Programs "$bak\programs" | ForEach-Object {
        $to = $pf + $_.FullName.Substring("$bak\programs".Length)
        if (-not (Test-Path $to) -or (Get-FileHash $to).Hash -ne (Get-FileHash $_.FullName).Hash) { [pscustomobject]@{ From = $_.FullName; To = $to } }
    })
    if ($fix) {
        # reshell first: it brings the Windows taskbar back when the bar stops
        if ($fix.To -match '\\(topbar|rs-shell)\\?') { Stop-ScheduledTask reshell -ErrorAction SilentlyContinue; Get-Process reshell -ErrorAction SilentlyContinue | Stop-Process -Force }
        foreach ($f in $fix) {
            Get-Process ([IO.Path]::GetFileNameWithoutExtension($f.To)) -ErrorAction SilentlyContinue | Stop-Process -Force
            Start-Sleep -Milliseconds 400
            New-Item -ItemType Directory -Force (Split-Path $f.To) | Out-Null
            Copy-Item $f.From $f.To -Force
            Say "restored $($f.To)"
        }
    }
    # after the programs: these send Task Manager, Notepad and others to our files, which have to exist
    $ErrorActionPreference = 'Continue'
    Get-ChildItem "$bak\registry\*.reg" | ForEach-Object { $p = Start-Process reg.exe -ArgumentList "import `"$($_.FullName)`"" -WindowStyle Hidden -Wait -PassThru; if ($p.ExitCode) { Say "registry file $($_.Name) was not imported" } }
    $v = Get-Content "$bak\registry\AutoRestartShell.txt"
    if ($v -match '^\d+$') { Set-ItemProperty $winlogon AutoRestartShell ([int]$v) -Type DWord }
    foreach ($x in Get-ChildItem "$bak\tasks\*.xml") {
        if (-not (Get-ScheduledTask $x.BaseName -ErrorAction SilentlyContinue)) { Register-ScheduledTask $x.BaseName -Xml (Get-Content $x.FullName -Raw) | Out-Null; Say "restored task $($x.BaseName)" }
    }
    # preferences: only the ones that are gone, so newer choices are kept
    foreach ($s in @("$bak\appdata", $env:APPDATA), @("$bak\programdata", $env:ProgramData)) {
        Get-ChildItem $s[0] -Recurse -File | ForEach-Object {
            $to = $s[1] + $_.FullName.Substring($s[0].Length)
            if (-not (Test-Path $to)) { New-Item -ItemType Directory -Force (Split-Path $to) | Out-Null; Copy-Item $_.FullName $to; Say "restored $to" }
        }
    }
    Get-ChildItem "$bak\menu\*.lnk" | Where-Object { $n = $_.Name; -not (Get-ChildItem $menu -Recurse -Filter $n) } | Copy-Item -Destination $menu
    foreach ($t in 'topbar', 'rs-overlay', 'reshell') { if ((Get-ScheduledTask $t -ErrorAction SilentlyContinue).State -ne 'Running') { Start-ScheduledTask $t } }
    Start-Sleep 6
    $up = @(Get-Process topbar, rs-shell, reshell -ErrorAction SilentlyContinue | ForEach-Object Name | Sort-Object -Unique)
    Say "repair finished: $($fix.Count) programs put back; running: $($up -join ', ')"
    if ($up.Count -lt 3) { Say 'WARNING: part of WinRust did not start' }
}
