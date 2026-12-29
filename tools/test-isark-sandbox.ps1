# Defaults to preflight. Run in 64-bit PowerShell on the host.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Previous,
    [Parameter(Mandatory)][string]$Version,
    [string]$Directory,
    [switch]$Run,
    [switch]$ImmediateRemoval,
    [switch]$DirectCoexist,
    [ValidateSet('Arke','Flutto')][string]$RemoveFirst,
    [switch]$RequireSignature,
    [ValidateRange(2,60)][int]$TimeoutMinutes = 12
)
$ErrorActionPreference = 'Stop'
if ($Version -notmatch '^\d+\.\d+\.\d+(-(rc|nightly)\.\d+)?$') { throw 'Invalid candidate version' }
if ($DirectCoexist -and !$RemoveFirst) { throw 'Specify -RemoveFirst for coexistence' }
if (!$Directory) { $Directory = Join-Path $PSScriptRoot '..\dist' }
$guest = Join-Path $PSScriptRoot 'isark-sandbox-guest.ps1'
$tokens = $null
$errors = $null
$null = [Management.Automation.Language.Parser]::ParseFile($guest,[ref]$tokens,[ref]$errors)
if ($errors) { throw ($errors -join '; ') }
$old = Get-Item -LiteralPath $Previous
$oldVersion = $old.VersionInfo.ProductVersion.Trim()
if ($RemoveFirst) {
    if ($ImmediateRemoval -or $RequireSignature) { throw 'Use a separate lifecycle run for these options' }
    if ($old.VersionInfo.ProductName.Trim() -cne 'Arke' -or $oldVersion -ne '0.14.1' -or
        (Get-FileHash $old.FullName).Hash -ne '8e1c9b51a9863770b147b5089b07d7131d29018509b6187b6ce105609d1f5712') {
        throw 'Expected official Arke 0.14.1 x64 setup'
    }
    $coexist = Join-Path $PSScriptRoot 'isark-sandbox-coexist.ps1'
    $null = [Management.Automation.Language.Parser]::ParseFile($coexist,[ref]$tokens,[ref]$errors)
    if ($errors) { throw ($errors -join '; ') }
} elseif ($old.VersionInfo.ProductName.Trim() -cne 'Flutto Filer' -or $oldVersion -notmatch '^\d+\.\d+\.\d+$' -or
    $old.Name -ne "flutto-$oldVersion-setup.exe" -or [version]$oldVersion -ge [version]($Version.Split('-')[0])) {
    throw 'Expected a previous stable Flutto x64 setup, older than the candidate'
}
if ($RequireSignature) {
    $sig = Get-AuthenticodeSignature -LiteralPath $old.FullName
    if ($sig.Status -ne 'Valid' -or !$sig.TimeStamperCertificate -or $sig.SignerCertificate.Thumbprint -ne $env:FLUTTO_CERT_SHA1) {
        throw 'Historical setup signature or publisher mismatch'
    }
}
$oldHash = (Get-FileHash -LiteralPath $old.FullName).Hash
if (Test-Path -LiteralPath "$($old.FullName).sha256") {
    if ((Get-Content -Raw -LiteralPath "$($old.FullName).sha256").Trim() -ne "$oldHash  $($old.Name)") { throw 'Old setup checksum mismatch' }
} elseif (!$RemoveFirst) { Write-Warning "No historical checksum. Use a trusted local build only. SHA256 $oldHash" }
$artifacts = & "$PSScriptRoot\test-isark-release.ps1" -Version $Version -Directory $Directory -RequireSignature:$RequireSignature
$setup = $artifacts | Where-Object File -eq "flutto-$Version-setup.exe"
$app = $artifacts | Where-Object File -eq "flutto-$Version.exe"
if (!$setup.SHA256 -or !$app.SHA256) { throw 'Candidate verification incomplete' }
$id = [guid]::NewGuid().ToString('N')
$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot "..\target\sandbox\$id"))
$inbox = "$root\input"
$outbox = "$root\results"
$xml = @"
<Configuration>
  <vGPU>Disable</vGPU>
  <MemoryInMB>6144</MemoryInMB>
  <VideoInput>Disable</VideoInput>
  <Networking>Disable</Networking>
  <ClipboardRedirection>Disable</ClipboardRedirection>
  <AudioInput>Disable</AudioInput>
  <MappedFolders>
    <MappedFolder><HostFolder>$([Security.SecurityElement]::Escape($inbox))</HostFolder><SandboxFolder>C:\FluttoInput</SandboxFolder><ReadOnly>true</ReadOnly></MappedFolder>
    <MappedFolder><HostFolder>$([Security.SecurityElement]::Escape($outbox))</HostFolder><SandboxFolder>C:\FluttoResults</SandboxFolder><ReadOnly>false</ReadOnly></MappedFolder>
  </MappedFolders>
  <LogonCommand><Command>powershell.exe -NoProfile -ExecutionPolicy Bypass -File C:\FluttoInput\guest.ps1 -RunId $id</Command></LogonCommand>
</Configuration>
"@
$null = [xml]$xml
$product = if ($RemoveFirst) { "Arke (remove $RemoveFirst first)" } else { "Flutto" }
Write-Host "Preflight OK: $product $oldVersion -> $Version (x64). Candidate SHA256 $($setup.SHA256)"
if (!$Run) { return }
if ((Test-Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending') -or
    !(Test-Path "$env:SystemRoot\System32\WindowsSandbox.exe")) { throw 'Sandbox unavailable or restart pending' }
$null = New-Item -ItemType Directory -Path $inbox,$outbox
Copy-Item -LiteralPath $old.FullName -Destination "$inbox\old.exe"
Copy-Item -LiteralPath (Join-Path $Directory $setup.File) -Destination "$inbox\new.exe"
Copy-Item -LiteralPath $guest -Destination "$inbox\guest.ps1"
if ($RemoveFirst) { Copy-Item -LiteralPath $coexist -Destination "$inbox\coexist.ps1" }
@{id=$id; direct=[bool]$DirectCoexist; arke=[bool]$RemoveFirst; removeFirst=$RemoveFirst; immediate=[bool]$ImmediateRemoval; previous=$oldVersion; version=$Version; old=$oldHash; new=$setup.SHA256; app=$app.SHA256} |
    ConvertTo-Json | Set-Content "$inbox\manifest.json" -Encoding UTF8
$xml | Set-Content "$root\test.wsb" -Encoding UTF8
Write-Host "Results: $outbox"
Start-Process -FilePath "$env:SystemRoot\System32\WindowsSandbox.exe" -ArgumentList ('"{0}\test.wsb"' -f $root)
$until = (Get-Date).AddMinutes($TimeoutMinutes)
while (!(Test-Path "$outbox\done")) {
    if ((Get-Date) -gt $until) { throw "Sandbox timeout. Inspect $outbox and close the Sandbox window." }
    Start-Sleep -Seconds 2
}
$report = Get-Content -Raw "$outbox\result.json" | ConvertFrom-Json
Write-Host 'Close the Sandbox window to discard the guest.'
if ($report.version -ne $Version -or $report.previous -ne $oldVersion -or $report.id -ne $id -or $report.result -ne 'PASS') { throw "Sandbox failed: $($report.error) ($outbox)" }
$report
