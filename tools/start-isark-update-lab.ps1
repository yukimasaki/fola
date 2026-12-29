#requires -Version 7.4
# Run via pwsh.exe -File in a separate shell. Tests the committed updater.
param([Parameter(Mandatory)][string]$Previous,[Parameter(Mandatory)][string]$Candidate)
$ErrorActionPreference='Stop'
$Previous=(Resolve-Path -LiteralPath $Previous).Path
$Candidate=(Resolve-Path -LiteralPath $Candidate).Path
$root=(Resolve-Path "$PSScriptRoot\..").Path
Push-Location $root
try {
    $lab="$root\target\ul-$([guid]::NewGuid().ToString('N').Substring(0,8))"
    if($lab -notmatch '^C:\\'){throw 'Use a checkout on C: for the debug shader path'}
    $lab
    if(Test-Path $lab){throw 'Use a fresh lab'}
    $null=New-Item -ItemType Directory "$lab\input","$lab\src"
    git archive HEAD --format=tar -o "$lab\src.tar"
    if($LASTEXITCODE){throw 'archive'}
    tar.exe -xf "$lab\src.tar" -C "$lab\src"
    if($LASTEXITCODE){throw 'extract'}
    Copy-Item -LiteralPath $Candidate -Destination "$lab\input\new.exe"
    Copy-Item -LiteralPath $Previous -Destination "$lab\input\old.exe"
    $null=New-Item -ItemType Directory "$lab\src\tools\xtask\src\bin" -Force
    Copy-Item tools\isark-update-fixture.rs "$lab\src\tools\xtask\src\bin\fixture.rs"
    Set-Location "$lab\src"
    $path="$lab\src\crates\app\src\update.rs"
    $code=[IO.File]::ReadAllText($path)
    $code=$code.Replace('https://api.github.com/','https://localhost:18443/').Replace('https://github.com/','https://localhost:18443/')
    [IO.File]::WriteAllText($path,$code)
    '#![windows_subsystem="windows"] fn main(){std::process::exit(1)}' | rustc - -C target-feature=+crt-static -o "$lab\input\failure.exe"
    if($LASTEXITCODE){throw 'failure stub'}
    $env:CARGO_NET_OFFLINE='true'
    $env:CARGO_TARGET_DIR="$lab\src\target"
    cargo run --locked -p xtask --bin fixture *> "$lab\sign.log"
    if($LASTEXITCODE){Get-Content "$lab\sign.log" -Tail 16;throw 'fixture'}
    $env:ARKE_VERSION='0.14.0'
    $env:ARKE_CHANNEL='stable'
    $env:FLUTTO_RELEASES_REPO='flutto-sandbox/local'
    cargo build --locked -p arke-app --bin flutto *> "$lab\build.log"
    Get-Content "$lab\build.log" -Tail 10
    if($LASTEXITCODE){throw 'build'}
    Copy-Item target\debug\flutto.exe "$lab\input\client.exe"
    Set-Location $root
    $ErrorActionPreference='Stop'
    if(@((wsb.exe list --raw|ConvertFrom-Json).WindowsSandboxEnvironments).Count){throw 'Existing Sandbox'}
    $run=(New-Item -ItemType Directory "$lab\run-$([guid]::NewGuid().ToString('N'))").FullName
    $run
    $null=New-Item -ItemType Directory "$run\results","$run\input"
    Copy-Item "$lab\input\*.exe","$lab\input\*.minisig","$lab\input\notes.md" "$run\input"
    $shader="$lab\src\third_party\gpui-pre-windows\src"
    Copy-Item "$shader\*.hlsl" "$run\input"
    $shader | Set-Content "$run\input\shader.txt" -Encoding utf8
    Copy-Item tools\isark-update-fault-guest.ps1 "$run\input\fault.ps1"
    Copy-Item tools\isark-update-guest.ps1 "$run\input\guest.ps1"
    if(!(Test-Path "$run\input\client.exe")){throw 'Missing client'}
    $xml=@"
<Configuration>
<Networking>Disable</Networking><vGPU>Disable</vGPU><MemoryInMB>6144</MemoryInMB>
<ClipboardRedirection>Disable</ClipboardRedirection>
<MappedFolders>
<MappedFolder><HostFolder>$([Security.SecurityElement]::Escape($run))\input</HostFolder><SandboxFolder>C:\FluttoInput</SandboxFolder><ReadOnly>true</ReadOnly></MappedFolder>
<MappedFolder><HostFolder>$([Security.SecurityElement]::Escape($run))\results</HostFolder><SandboxFolder>C:\FluttoResults</SandboxFolder><ReadOnly>false</ReadOnly></MappedFolder>
</MappedFolders>
<LogonCommand><Command>powershell.exe -NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File C:\FluttoInput\guest.ps1</Command></LogonCommand>
</Configuration>
"@
    $xml|Set-Content "$run\test.wsb" -Encoding utf8
    Start-Process "$env:SystemRoot\System32\WindowsSandbox.exe" -ArgumentList ('"{0}\test.wsb"' -f $run)
    Start-Sleep 9
    wsb.exe list --raw
} finally {Pop-Location}
