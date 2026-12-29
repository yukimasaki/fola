# Dot-sourced by the sandbox guest after checking the guest identity and manifest.
if ($env:USERNAME -ne 'WDAGUtilityAccount' -or $PSScriptRoot -ne 'C:\FluttoInput' -or !$m.arke) {
    throw 'Dedicated Sandbox only'
}
$products = @('Arke','Flutto')
$uninstallKeys = @{Flutto=$uninstall; Arke=$uninstall.Replace('6BAEF36B-0B5D-46A4-A37A-624A185D4B81','3593FF9D-559F-4CAF-98F5-21A310C846D4')}
$classes = @{Arke='{8F3B6C21-4E7A-4D2B-9C5E-A1D04F7E3340}';Flutto='{E9C972AD-AD36-47CB-9570-72C735C74F5B}'}
$folderKey = 'HKCU:\Software\Classes\Folder\shell\open\command'
$winKey = 'HKCU:\Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command'
$issues = New-Object Collections.Generic.List[string]
$wsh = New-Object -ComObject WScript.Shell
$shell = New-Object -ComObject Shell.Application
$quiet = '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART'
function Binary($name) { "$env:LOCALAPPDATA\Programs\$name\$($name.ToLowerInvariant()).exe" }
function Config($name) { "$env:APPDATA\$name\settings.json" }
function Shortcut($name,$type) { "$([Environment]::GetFolderPath($type))\$name.lnk" }
function Read-Value($key,$value='') {
    $k = Get-Item -LiteralPath $key -ErrorAction Ignore
    if ($k) { $k.GetValue($value) }
}
function Owner($key) {
    $cmd = Read-Value $key
    if (!$cmd) { return 'Windows' }
    foreach ($n in $products) { if ($cmd -like "*$(Binary $n)*") { return $n } }
    return "Other: $cmd"
}
function Assert-Coexist($ok,$label) {
    if (!$ok) { $issues.Add($label); Add-Content "$out\issues.log" $label }
    else { Confirm-Step $true $label }
}
function Snapshot($stage) {
    $state = [ordered]@{stage=$stage;folder=(Owner $folderKey);winE=(Owner $winKey);delegate=(Read-Value $folderKey 'DelegateExecute')}
    foreach ($name in $products) {
        $cfg = if (Test-Path (Config $name)) { Get-Content -Raw -Encoding UTF8 (Config $name) | ConvertFrom-Json }
        $state[$name] = [ordered]@{installed=(Test-Path (Binary $name));registered=(Test-Path $uninstallKeys[$name]);running=[bool](Get-Process $name -ea Ignore)
            folder=$cfg.open_folders_in_arke;winE=$cfg.win_e_opens_arke;startup=(Test-Path (Shortcut $name 'Startup'))
            start=(Test-Path (Shortcut $name 'Programs'));hidden=$cfg.show_hidden;com=(Read-Value "HKCU:\Software\Classes\CLSID\$($classes[$name])\LocalServer32")}
    }
    $state | ConvertTo-Json -Depth 5 -Compress | Add-Content "$out\states.jsonl" -Encoding UTF8
}
function Install-App($name,$setup,$version) {
    Invoke-Checked "$PSScriptRoot\$setup.exe" "$quiet /SP- /CURRENTUSER /TASKS=desktopicon /LOG=$out\install-$name.log"
    Confirm-Step ((Get-Item (Binary $name)).VersionInfo.ProductVersion.Trim() -eq $version -and
        (Get-ItemProperty $uninstallKeys[$name]).DisplayVersion -eq $version) "$name installed $version"
}
function Quit-App($name) {
    if (Get-Process $name -ea Ignore) {
        Invoke-Checked (Binary $name) '--quit'
        Wait-Check { !(Get-Process $name -ea Ignore) } "$name quit"
    }
}
function Set-Integration($name,[bool]$folders,[bool]$hotkey) {
    Quit-App $name
    $path = Config $name
    $null = New-Item -ItemType Directory -Path (Split-Path $path) -Force
    $cfg = if (Test-Path $path) { Get-Content -Raw -Encoding UTF8 $path | ConvertFrom-Json } else { [pscustomobject]@{version=4} }
    $props = @{keep_running=$true;onboarding_done=$true;open_folders_in_arke=$folders;win_e_opens_arke=$hotkey;autostart=$true;show_hidden=($name -eq 'Arke')}
    foreach ($key in $props.Keys) { $cfg | Add-Member -NotePropertyName $key -NotePropertyValue $props[$key] -Force }
    [IO.File]::WriteAllText($path,($cfg | ConvertTo-Json -Depth 80))
    Start-Process -FilePath (Binary $name)
    Wait-Check { Get-Process $name -ea Ignore | Where-Object { $_.MainWindowHandle -and $_.Responding } } "$name started ($folders/$hotkey)"
    Start-Sleep -Seconds 2
}
function Check-Links($name) {
    foreach ($type in 'Programs','Startup','DesktopDirectory') {
        $file = Shortcut $name $type
        Assert-Coexist ((Test-Path $file) -and ($wsh.CreateShortcut($file).TargetPath -eq (Binary $name))) "$name $type target"
    }
}
function Remove-App($name) {
    $dir = Split-Path (Binary $name)
    Invoke-Checked "$dir\unins000.exe" "$quiet /REMOVESETTINGS /LOG=$out\remove-$name.log"
    Wait-Check { !(Test-Path $dir) -and !(Get-Process $name -ea Ignore) } "$name removed"
    Assert-Coexist (!(Test-Path $uninstallKeys[$name]) -and !(Test-Path (Config $name))) "$name registration and settings removed"
    foreach ($type in 'Programs','Startup','DesktopDirectory') { Assert-Coexist (!(Test-Path (Shortcut $name $type))) "$name $type removed" }
}
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class GuestInput {
    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out int pid);
    public static void Home() {
        keybd_event(0x5b,0,1,UIntPtr.Zero);
        try { keybd_event(0x45,0,0,UIntPtr.Zero); }
        finally { keybd_event(0x45,0,2,UIntPtr.Zero); keybd_event(0x5b,0,3,UIntPtr.Zero); }
    }
}
'@
function Foreground {
    $ownerPid = 0
    $null = [GuestInput]::GetWindowThreadProcessId([GuestInput]::GetForegroundWindow(),[ref]$ownerPid)
    if ($ownerPid) { (Get-Process -Id $ownerPid -ea Ignore).Name }
}
function Probe($stage,$wantFolder,$wantKey) {
    Snapshot $stage
    $actual = Owner $folderKey
    $key = Owner $winKey
    Assert-Coexist ($actual -eq $wantFolder) "$stage folder expected $wantFolder got $actual"
    Assert-Coexist ($key -eq $wantKey) "$stage Win+E expected $wantKey got $key"
    $dir = New-Item -ItemType Directory -Path "$env:TEMP\Probe-$stage"
    $opened = @()
    try {
        Start-Process -FilePath $dir.FullName -Verb Open
        Start-Sleep -Milliseconds 1800
        foreach ($name in $products) {
            if (Get-Process $name -ea Ignore | Where-Object MainWindowTitle -like "*$($dir.Name)*") { $opened += $name }
        }
        if ($shell.Windows() | Where-Object { $_.Document.Folder.Self.Path -eq $dir.FullName }) { $opened += 'Windows' }
    } catch { Add-Content "$out\issues.log" "$stage $($_.Exception.Message)" }
    $front = Foreground
    [GuestInput]::Home()
    Start-Sleep -Milliseconds 1600
    $hot = Foreground
    "$stage folder=$opened front=$front WinEForeground=$hot" | Add-Content "$out\probes.log"
    Assert-Coexist ($opened.Count -eq 1 -and $opened[0] -eq $wantFolder) "$stage folder launch expected $wantFolder got $opened"
    $target = if ($wantKey -eq 'Windows') { 'explorer' } else { $wantKey }
    Assert-Coexist ($hot -eq $target) "$stage Win+E foreground expected $target got $hot"
}

function Install-Index($name) {
    $sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    $proc = Start-Process -FilePath (Binary $name) -ArgumentList "--indexd install --user $sid" -PassThru
    if (!$proc.WaitForExit(60000)) { throw "Installing $name index timed out" }
    Assert-Coexist ($proc.ExitCode -eq 0) "$name index install exit $($proc.ExitCode)"
    try {
        Start-Service -Name "$($name)Index" -ErrorAction Stop
    } catch { Assert-Coexist $false "$name index start: $_" }
    Start-Sleep -Seconds 2
    Check-Index $name $true
}
function Check-Index($name,$enabled) {
    $service = Get-CimInstance Win32_Service -Filter "Name='$($name)Index'"
    $ok = if ($enabled) { $service.State -eq 'Running' -and $service.PathName -like "*$name-indexd.exe*" } else { !$service }
    Assert-Coexist $ok "$name index expected=$enabled state=$($service.State) path=$($service.PathName)"
}
function Check-AutoPlay($enabled) {
    foreach ($device in 'Drive','Phone') {
        $k = "HKLM:\Software\Microsoft\Windows\CurrentVersion\Explorer\AutoplayHandlers\Handlers\Flutto.$($device)AutoPlay"
        Assert-Coexist (((Read-Value $k 'Provider') -eq 'Flutto') -eq $enabled) "$device AutoPlay metadata expected=$enabled"
    }
}
function Test-UserCommands($enabled, [switch]$Seed) {
    # Model the launch spelling used by the UI, different from the uninstall command.
    $exe = "$env:LOCALAPPDATA\Programs\Flutto\Flutto.exe"
    $class = '{B2ECA133-DC80-4A09-AA39-3C64DB406C93}'
    $commands = @{
        'Flutto.DriveAutoPlay\shell\open\command' = ('"{0}" --autoplay-drive "%1."' -f $exe)
        'Flutto.PhoneAutoPlay\CLSID' = $class
        "CLSID\$class\LocalServer32" = ('"{0}" --wpd-autoplay-server' -f $exe)
    }
    foreach ($path in $commands.Keys) {
        if ($Seed) {
            $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey("Software\Classes\$path")
            try { $key.SetValue('', $commands[$path]) } finally { $key.Dispose() }
        }
        $actual = Read-Value "HKCU:\Software\Classes\$path"
        $ok = if ($enabled) { $actual -ceq $commands[$path] } else { $null -eq $actual }
        Assert-Coexist $ok "AutoPlay $path expected=$enabled"
    }
}
function Test-Coexistence {
    Confirm-Step ((Get-FileHash "$PSScriptRoot\old.exe").Hash -eq $m.old) 'Upstream SHA256'
    Confirm-Step ((Get-FileHash "$PSScriptRoot\new.exe").Hash -eq $m.new) 'Flutto SHA256'
    foreach ($name in $products) { Confirm-Step (!(Test-Path (Binary $name)) -and !(Test-Path (Config $name))) "Clean $name" }
    Snapshot 'clean'
    Install-App Arke old $m.previous
    Set-Integration Arke $true $true
    if ($m.direct) { Install-Index Arke }
    Probe 'original' Arke Arke
    Install-App Flutto new $m.version
    Confirm-Step ((Get-FileHash (Binary Flutto)).Hash -eq $m.app) 'Installed Flutto SHA256'
    Set-Integration Flutto $false $false
    Probe 'flutto-off' Arke Arke
    foreach ($name in $products) { Check-Links $name }
    if ($m.direct) {
        Install-Index Flutto
        Check-Index Arke $true
        Invoke-Checked (Binary Flutto) '--register-device-autoplay'
        Check-AutoPlay $true
        if ($m.removeFirst -eq 'Arke') {
            Test-UserCommands $true -Seed
        } else {
            Invoke-Checked (Binary Flutto) '--unregister-device-autoplay'
            Check-AutoPlay $false
        }
        Set-Integration Flutto $true $true
        Probe 'both-on' Flutto Flutto
    } else {
        Set-Integration Flutto $true $false
        Probe 'folders-only' Flutto Arke
        Set-Integration Flutto $true $true
        Probe 'both-on' Flutto Flutto
        Set-Integration Flutto $false $false
        Probe 'release' Arke Arke
        Set-Integration Flutto $true $true
        Set-Integration Arke $true $true
        Probe 'original-restart' Arke Arke
        Set-Integration Arke $false $false
        Probe 'original-off' Flutto Flutto
        Set-Integration Flutto $false $false
        Probe 'both-off' Windows Windows
        Set-Integration Arke $true $true
        Set-Integration Flutto $true $true
    }
    Snapshot 'before-removal'
    $first = $m.removeFirst
    $other = if ($first -eq 'Arke') { 'Flutto' } else { 'Arke' }
    Remove-App $first
    if ($m.direct) {
        Check-Index $first $false
        Check-Index $other $true
        Check-AutoPlay ($first -eq 'Arke')
        if ($first -eq 'Arke') { Test-UserCommands $true }
    }
    Check-Links $other
    $kept = Get-Content -Raw -Encoding UTF8 (Config $other) | ConvertFrom-Json
    Assert-Coexist ($kept.show_hidden -eq ($other -eq 'Arke') -and $kept.open_folders_in_arke -and $kept.win_e_opens_arke) 'Surviving settings intact'
    Probe 'one-left' $other $other
    Remove-App $other
    if ($m.direct) {
        Check-Index $other $false
        Check-AutoPlay $false
        if ($first -eq 'Arke') { Test-UserCommands $false }
    }
    Probe 'both-removed' Windows Windows
    if ($issues.Count) { throw "$($issues.Count) coexistence checks failed; see issues.log" }
}
