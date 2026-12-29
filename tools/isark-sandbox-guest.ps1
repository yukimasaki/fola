# Guest only. All installation and registry checks are confined to Windows Sandbox.
param([Parameter(Mandatory)][ValidatePattern('^[a-f0-9]{32}$')][string]$RunId)
$ErrorActionPreference = 'Stop'
if ($env:USERNAME -ne 'WDAGUtilityAccount' -or $PSScriptRoot -ne 'C:\FluttoInput' -or
    !(Test-Path 'C:\FluttoResults') -or $env:USERPROFILE -notlike 'C:\Users\WDAGUtilityAccount*') {
    throw 'Refusing to run outside the dedicated Sandbox'
}
$out = 'C:\FluttoResults'
$m = Get-Content -Raw "$PSScriptRoot\manifest.json" | ConvertFrom-Json
if ($m.id -cne $RunId -or (Test-Path "$out\done")) { throw 'Invalid or reused sandbox run' }
$base = "$env:LOCALAPPDATA\Programs\Flutto"
$exe = "$base\flutto.exe"
$data = "$env:APPDATA\Flutto"
$cache = "$env:LOCALAPPDATA\Flutto"
$link = "$([Environment]::GetFolderPath('Programs'))\Flutto.lnk"
$desktop = "$([Environment]::GetFolderPath('DesktopDirectory'))\Flutto.lnk"
$uninstall = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{6BAEF36B-0B5D-46A4-A37A-624A185D4B81}_is1'
$checks = @()
function Confirm-Step($ok,$label) {
    if (!$ok) { throw "Failed: $label" }
    $script:checks += $label
    Add-Content "$out\steps.log" "$(Get-Date -Format o) $label"
}
function Wait-Check([scriptblock]$condition,$label) {
    $limit = (Get-Date).AddSeconds(45)
    do {
        if (& $condition) { Confirm-Step $true $label; return }
        Start-Sleep -Milliseconds 600
    } while ((Get-Date) -lt $limit)
    throw "Timeout: $label"
}
function Invoke-Checked($file,$arguments) {
    $p = Start-Process -FilePath $file -ArgumentList $arguments -PassThru
    if (!$p.WaitForExit(120000)) { throw "Timeout: $file" }
    Confirm-Step ($p.ExitCode -eq 0) "$file exit $($p.ExitCode)"
}
function Test-Window {
    Get-Process flutto -ErrorAction Ignore | Where-Object { $_.Path -eq $exe -and $_.MainWindowHandle -and $_.Responding }
}
function Test-Installation($v) {
    Confirm-Step ((Get-Item $exe).VersionInfo.ProductVersion.Trim() -ceq $v) "Installed executable $v"
    Confirm-Step ((Get-ItemProperty $uninstall).DisplayVersion -eq $v) "Registered version $v"
    foreach ($path in $link,$desktop) {
        Confirm-Step ((Test-Path $path) -and ((New-Object -ComObject WScript.Shell).CreateShortcut($path).TargetPath -eq $exe)) "Shortcut $path"
    }
}
function Get-ShellState {
    $keys = @('Folder\shell\open\command','Folder\shell\explore\command','Folder\shell\opennewwindow\command',
        'CLSID\{E9C972AD-AD36-47CB-9570-72C735C74F5B}\LocalServer32',
        'CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command')
    foreach ($k in $keys) {
        $reg = Get-Item -LiteralPath "HKCU:\Software\Classes\$k" -ErrorAction Ignore
        if ($reg) {
            foreach ($name in ($reg.GetValueNames() | Sort-Object)) { "$k|$name|$($reg.GetValue($name))" }
        }
    }
    $run = Get-Item 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction Ignore
    if ($run -and ($run.GetValueNames() -contains 'Flutto')) { "Run|$($run.GetValue('Flutto'))" }
}
function Test-Settings {
    $s = Get-Content -Raw -Encoding UTF8 "$data\settings.json" | ConvertFrom-Json
    $c = Get-Content -Raw -Encoding UTF8 "$data\profiles.json" | ConvertFrom-Json
    Confirm-Step ($s.show_thumbnails -eq $false -and $s.open_folders_in_arke -and $s.win_e_opens_arke) 'Preferences retained'
    Confirm-Step ($s.network_thumbnails -eq ($initial.version -lt 4 -and $s.version -ge 4)) "Network thumbnails (schema $($s.version), value $($s.network_thumbnails))"
    Confirm-Step ($c.Default -eq 'main' -and $c.Items[0].Name -eq $RunId) 'Profile retained'
}
$result = 'FAIL'
$reason = ''
try {
    if ($m.arke) {
        . "$PSScriptRoot\coexist.ps1"
        Test-Coexistence
        $result = 'PASS'
        return
    }
    foreach ($name in 'old','new') {
        Confirm-Step ((Get-FileHash "$PSScriptRoot\$name.exe").Hash -eq $m.$name) "$name setup SHA256"
    }
    foreach ($path in $base,$data,$cache,$uninstall,$link,$desktop) { Confirm-Step (!(Test-Path $path)) "Clean: $path" }
    $before = @(Get-ShellState) -join "`n"
    $before | Set-Content "$out\before.txt"
    $silent = '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /CURRENTUSER'
    Invoke-Checked "$PSScriptRoot\old.exe" "$silent /TASKS=desktopicon /LOG=$out\install.log"
    Test-Installation $m.previous
    Start-Process -FilePath $exe
    Wait-Check { Test-Window } 'First launch'
    Invoke-Checked $exe '--quit'
    Wait-Check { !(Get-Process flutto -ErrorAction Ignore) } 'First exit'
    $null = New-Item -Path $data -ItemType Directory -Force
    $initial = Get-Content -Raw -Encoding UTF8 "$data\settings.json" | ConvertFrom-Json
    Confirm-Step ($initial.version -gt 0) "Old settings schema $($initial.version)"
    $fixture = @{version=$initial.version;show_thumbnails=$false;network_thumbnails=$false;keep_running=$true;onboarding_done=$true;open_folders_in_arke=$true;win_e_opens_arke=$true}
    foreach ($key in $fixture.Keys) {
        $initial | Add-Member -NotePropertyName $key -NotePropertyValue $fixture[$key] -Force
    }
    $catalog = @{Default='main'; Items=@(@{Id='main';Name=$RunId;Color=3570392;Auth=0})}
    [IO.File]::WriteAllText("$data\settings.json",($initial | ConvertTo-Json -Depth 80))
    [IO.File]::WriteAllText("$data\profiles.json",($catalog | ConvertTo-Json -Depth 5))
    Start-Process -FilePath $exe
    Wait-Check { Test-Window } 'Launch with test profile'
    Wait-Check { (Get-ShellState) -match 'Folder\\shell\\open\\command.*flutto\.exe' } 'Folder integration active'
    Wait-Check { (Get-ShellState) -match '52205fd8.*flutto\.exe.*--home' } 'Win+E registration active'
    Get-ShellState | Set-Content "$out\active.txt"
    Test-Settings
    Invoke-Checked "$PSScriptRoot\new.exe" "$silent /LAUNCH /LOG=$out\update.log"
    Test-Installation $m.version
    Confirm-Step ((Get-FileHash $exe).Hash -eq $m.app) 'Candidate executable SHA256'
    Wait-Check { Test-Window } 'Relaunch after upgrade'
    Test-Settings
    Wait-Check { (Get-ShellState) -match 'Folder\\shell\\open\\command.*flutto\.exe' } 'Folder integration after upgrade'
    Wait-Check { (Get-ShellState) -match '52205fd8.*flutto\.exe.*--home' } 'Win+E registration after upgrade'
    Invoke-Checked "$base\unins000.exe" "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /KEEPSETTINGS /LOG=$out\keep.log"
    Wait-Check { !(Test-Path $base) -and !(Test-Path $uninstall) } 'Uninstalled with settings retained'
    Confirm-Step ((@(Get-ShellState) -join "`n") -ceq $before) 'Shell restored with settings retained'
    $saved = Get-Content -Raw -Encoding UTF8 "$data\settings.json" | ConvertFrom-Json
    Confirm-Step ($saved.show_thumbnails -eq $false -and !$saved.open_folders_in_arke) 'Preference retained and takeover disabled'
    Invoke-Checked "$PSScriptRoot\new.exe" "$silent /TASKS=desktopicon /LOG=$out\reinstall.log"
    Test-Installation $m.version
    Start-Process -FilePath $exe
    Wait-Check { Test-Window } 'Launch after reinstall'
    $restored = Get-Content -Raw -Encoding UTF8 "$data\profiles.json" | ConvertFrom-Json
    Confirm-Step ($restored.Items[0].Name -eq $RunId) 'Profile after reinstall'
    if (!$m.immediate) {
        Wait-Check {
            $process = Test-Window
            $owner = Get-Content "$data\live-main" -ErrorAction Ignore
            $owner -and ($process.Id -contains [int]$owner)
        } 'Profile watcher ready'
    }
    Invoke-Checked "$base\unins000.exe" "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /REMOVESETTINGS /LOG=$out\uninstall.log"
    Wait-Check { !(Get-Process -Name 'flutto','Flutto.*' -ErrorAction Ignore) } 'No Flutto processes'
    Wait-Check { !(Test-Path $base) } 'Install folder removed'
    foreach ($path in $data,$cache,$uninstall,$link,$desktop) { Confirm-Step (!(Test-Path $path)) "Removed: $path" }
    $after = @(Get-ShellState) -join "`n"
    $after | Set-Content "$out\after.txt"
    Confirm-Step ($before -ceq $after) 'Shell registration restored'
    $testDir = New-Item -ItemType Directory -Path "$env:TEMP\FluttoAfterRemoval-$RunId"
    $shell = New-Object -ComObject Shell.Application
    $shell.Open($testDir.FullName)
    Wait-Check {
        $shell.Windows() | Where-Object {
            $_.FullName -eq "$env:WINDIR\explorer.exe" -and $_.Document.Folder.Self.Path -eq $testDir.FullName
        }
    } 'Explorer opened a folder after uninstall'
    $result = 'PASS'
} catch {
    $reason = "$($_.Exception.Message) at line $($_.InvocationInfo.ScriptLineNumber)"
} finally {
    if ($result -ne 'PASS') {
        Get-Process -Name 'flutto','Flutto.*' -ErrorAction Ignore |
            Select-Object Id,Path,MainWindowTitle | Out-File "$out\processes.txt" -Encoding utf8
        foreach ($path in $base,$data,$cache,$uninstall,$link,$desktop) {
            "$path = $(Test-Path $path)" | Add-Content "$out\remaining.txt"
        }
        Get-ShellState | Set-Content "$out\failure-shell.txt"
    }
    @{id=$RunId;direct=$m.direct;removeFirst=$m.removeFirst;immediate=$m.immediate;previous=$m.previous;version=$m.version;result=$result;error=$reason;checks=$checks} |
        ConvertTo-Json -Depth 4 | Set-Content "$out\result.json" -Encoding UTF8
    Set-Content "$out\done" $result
}
if ($result -ne 'PASS') { throw $reason }
