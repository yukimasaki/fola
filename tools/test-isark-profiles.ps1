$ErrorActionPreference='Stop'
$out=(Resolve-Path "$PSScriptRoot/../target").Path
$fx="$env:windir\Microsoft.NET\Framework64\v4.0.30319"
$meta=Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\UnionMetadata\10.*\Windows.winmd" | Sort-Object FullName -Descending | Select-Object -First 1
if(!$meta){throw 'Windows SDK metadata is required for Windows Hello'}
$catalog = Get-ChildItem "$out\*\build\arke-app*\*\out\profiles.tsv","$out\*\build\arke-app*\out\profiles.tsv" -ErrorAction SilentlyContinue |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (!$catalog) { throw 'Run cargo check -p arke-app before the profile tests.' }
& "$fx\csc.exe" "/resource:$($catalog.FullName),profiles.tsv" "/resource:$PSScriptRoot\..\crates\app\src\settings.rs,settings.rs" /nologo /target:exe /main:ProfileTests /optimize+ /codepage:65001 "/out:$Out\Flutto.ProfileTests.exe" /r:System.Web.Extensions.dll /r:System.IO.Compression.dll /r:System.IO.Compression.FileSystem.dll /r:System.Security.dll "/r:$fx\System.Runtime.WindowsRuntime.dll" "/r:$env:windir\Microsoft.NET\assembly\GAC_MSIL\System.Runtime\v4.0_4.0.0.0__b03f5f7f11d50a3a\System.Runtime.dll" "/r:$meta" "$PSScriptRoot\..\crates\app\src\plugins\profiles\*.cs" "$PSScriptRoot\ProfileTests.cs"
if ($LASTEXITCODE) {throw 'Profile test build failed'}
$oldLanguage = $env:FLUTTO_PROFILE_LANG
try {
    $tested = 0
    foreach ($line in Get-Content -LiteralPath $catalog.FullName -Encoding UTF8) {
        $lang, $key, $text = $line -split "\t"
        if ($key -ne 'profile.cancel') { continue }
        $env:FLUTTO_PROFILE_LANG = $lang
        & "$out\Flutto.ProfileTests.exe" $text
        if ($LASTEXITCODE) { throw "Profile locale failed: $lang" }
        $tested++
    }
    if ($tested -ne 15) { throw "Expected 15 profile languages, got $tested" }
    Write-Output "PASS $tested profile languages"
} finally {
    $env:FLUTTO_PROFILE_LANG = $oldLanguage
}
& "$out\Flutto.ProfileTests.exe"
exit $LASTEXITCODE
