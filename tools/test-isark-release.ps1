# Read-only Windows packaging checks. Does not launch or install the artifacts.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+(-(rc|nightly)\.\d+)?$')][string]$Version,
    [ValidateSet('x64','arm64')][string]$Arch = 'x64',
    [string]$Directory = (Join-Path $PSScriptRoot '..\dist'),
    [switch]$RequireSignature
)
$ErrorActionPreference = 'Stop'
$dir = (Resolve-Path -LiteralPath $Directory).Path
$stem = "flutto-$Version"
if ($Arch -eq 'arm64') { $stem += '-arm64' }
foreach ($file in @("flutto-$Version-source.zip", "flutto-$Version-source.zip.sha256", "LICENSE", "NOTICE", "THIRD_PARTY_NOTICES.md", "flutto-$Version.md", 'THIRD_PARTY_LICENSES.md')) {
    if ((Get-Item -LiteralPath (Join-Path $dir $file)).Length -eq 0) { throw "Empty file $file" }
}
if (!(Select-String -LiteralPath (Join-Path $dir 'THIRD_PARTY_LICENSES.md') -Pattern 'winreg ' -Quiet)) {
    throw 'Missing Windows registry dependency in license inventory'
}
if ($RequireSignature -and $env:FLUTTO_CERT_SHA1 -notmatch '^[0-9A-Fa-f]{40}$') {
    throw 'Set FLUTTO_CERT_SHA1 to the expected publisher certificate thumbprint'
}
foreach ($file in @("$stem.exe", "$stem-setup.exe")) {
    $path = Join-Path $dir $file
    $hash = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
    if ((Get-Content -LiteralPath "$path.sha256" -Raw).TrimEnd() -cne "$hash  $file") {
        throw "Invalid checksum or filename for $file"
    }
    $item = Get-Item -LiteralPath $path
    if ($item.VersionInfo.ProductName.TrimEnd() -cne 'Flutto Filer' -or $item.VersionInfo.ProductVersion.TrimEnd() -cne $Version) {
        throw "Invalid Flutto version resource for $file"
    }
    if ($file -eq "$stem.exe") {
        $bytes = [IO.File]::ReadAllBytes($path)
        $pe = [BitConverter]::ToInt32($bytes, 60)
        $expected = if ($Arch -eq 'x64') { 0x8664 } else { 0xaa64 }
        if ([BitConverter]::ToUInt32($bytes, $pe) -ne 0x4550 -or
            [BitConverter]::ToUInt16($bytes, $pe + 4) -ne $expected -or
            $item.VersionInfo.OriginalFilename -ne 'flutto.exe') { throw "Wrong platform or original filename for $file" }
        $binary = [Text.Encoding]::ASCII.GetString($bytes)
        foreach ($marker in @('--labs-import-host', 'main.rhai', 'libde265')) {
            if ($binary.Contains($marker)) { throw "Unexpected development marker $marker in $file" }
        }
        $binary = $null
        $bytes = $null
    }
    $sig = Get-AuthenticodeSignature -LiteralPath $path
    if ($sig.Status -eq 'Valid') {
        if (!$sig.TimeStamperCertificate -or ($env:FLUTTO_CERT_SHA1 -and $sig.SignerCertificate.Thumbprint -ne $env:FLUTTO_CERT_SHA1)) {
            throw "Unexpected publisher or missing timestamp for $file"
        }
    } elseif ($RequireSignature -or $sig.Status -ne 'NotSigned') {
        throw "Invalid or missing signature for $file ($($sig.Status))"
    }
    [pscustomobject]@{ File = $file; Bytes = $item.Length; Authenticode = $sig.Status; SHA256 = $hash }
}
