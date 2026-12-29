# Only run in the disposable Flutto update lab. This deliberately interrupts setup.
param([ValidateSet('Brief','Timeout','Interrupt')][string]$Mode='Brief')
$ErrorActionPreference='Stop'
if($env:USERNAME -ne 'WDAGUtilityAccount' -or !(Test-Path C:\FluttoResults\ready.txt)){throw 'Sandbox only'}
$exe="$env:LOCALAPPDATA\Programs\Flutto\flutto.exe"
$old=(Get-FileHash C:\FluttoInput\client.exe).Hash
if((Get-FileHash $exe).Hash -ne $old -or (Test-Path "$exe.new") -or (Test-Path "$exe.kept")){throw 'Use a fresh lab'}
$setup='C:\FluttoInput\new.exe'
$flags='/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOREDIRECTIONGUARD /LAUNCH /LOG=C:\FluttoResults\fault.log'
$proc=Start-Process $setup -ArgumentList $flags -PassThru
$sw=[Diagnostics.Stopwatch]::StartNew()
$lock=$null
try{
    while($sw.Elapsed.TotalSeconds -lt 14 -and !$lock){
        if([IO.File]::Exists("$exe.new")){
            try{$lock=[IO.File]::Open("$exe.new",'Open','Read','ReadWrite')}catch [IO.IOException]{}
        }else{Start-Sleep -Milliseconds 2}
    }
    if(!$lock){throw 'No lock'}
    while($sw.Elapsed.TotalSeconds -lt 16 -and ![IO.File]::Exists("$exe.kept")){Start-Sleep -Milliseconds 25}
    # Hold the staged file across at least one replacement attempt.
    Start-Sleep -Milliseconds 300
    "window=$($sw.ElapsedMilliseconds) exe=$([IO.File]::Exists($exe)) kept=$([IO.File]::Exists("$exe.kept")) new=$($lock.Length)"
    if(![IO.File]::Exists("$exe.kept") -or $proc.HasExited){throw 'Missed replacement attempt'}
    if((Get-FileHash $exe).Hash -ne $old){throw 'Live executable disappeared before replacement'}
    if((Get-FileHash "$exe.kept").Hash -ne $old){throw 'Invalid backup'}
    switch($Mode){
        'Brief' {Start-Sleep -Milliseconds 1000}
        'Timeout' {Start-Sleep -Milliseconds 11200}
        'Interrupt' {
            $worker=@(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($proc.Id)" | Where-Object {
                $_.Name -eq 'new.tmp' -and $_.ExecutablePath -like "$env:TEMP\is-*.tmp\new.tmp"
            })
            if($worker.Count -ne 1 -or $proc.HasExited -or $proc.Path -ne $setup){throw 'Unexpected setup worker'}
            $worker[0].ExecutablePath
            Stop-Process -Id $worker[0].ProcessId -Force
        }
    }
}finally{if($lock){$lock.Dispose()}}
Start-Sleep 3
if(!$proc.WaitForExit(20000)){throw 'Setup still running'}
"exit=$($proc.ExitCode)"
Get-ChildItem (Split-Path $exe) -Filter 'flutto.exe*'|ForEach-Object {"$($_.Name) $($_.Length) previous=$((Get-FileHash $_.FullName).Hash -eq $old)"}
$version=Get-ItemPropertyValue 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{6BAEF36B-0B5D-46A4-A37A-624A185D4B81}_is1' DisplayVersion
"version=$version"
if($Mode -eq 'Brief'){
    if($proc.ExitCode -ne 0 -or $version -ne '0.14.1' -or (Get-FileHash $exe).Hash -eq $old){throw 'Short lock prevented upgrade'}
}else{
    if($proc.ExitCode -eq 0 -or $version -ne '0.14.0' -or (Get-FileHash $exe).Hash -ne $old){throw 'Previous version lost'}
}
Get-Process flutto -ea Ignore | Select-Object Id,Responding,MainWindowTitle
