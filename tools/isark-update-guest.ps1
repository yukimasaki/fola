# Disposable Windows Sandbox only. No external network or host trust changes.
$ErrorActionPreference='Stop'
if($env:USERNAME -ne 'WDAGUtilityAccount' -or $PSScriptRoot -ne 'C:\FluttoInput' -or !(Test-Path C:\FluttoResults)){throw 'Sandbox only'}
Start-Transcript C:\FluttoResults\guest.log
$dir="$env:LOCALAPPDATA\Programs\Flutto"
if(Test-Path $dir){throw 'Fresh guest required'}
$setup=Start-Process C:\FluttoInput\old.exe -ArgumentList '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CURRENTUSER' -Wait -PassThru
if($setup.ExitCode){throw 'Install failed'}
Copy-Item C:\FluttoInput\client.exe "$dir\flutto.exe" -Force
$data="$env:APPDATA\Flutto"
$null=New-Item $data -ItemType Directory -Force
[IO.File]::WriteAllText("$data\settings.json",'{"onboarding_done":true,"show_hidden":true,"update_auto":false,"keep_running":false}')
$cert=New-SelfSignedCertificate -DnsName localhost -CertStoreLocation Cert:\LocalMachine\My -NotAfter (Get-Date).AddDays(1)
Export-Certificate -Cert $cert -FilePath "$env:TEMP\mock.cer" | Out-Null
Import-Certificate -FilePath "$env:TEMP\mock.cer" -CertStoreLocation Cert:\LocalMachine\Root | Out-Null
$listener=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,18443)
$listener.Start()
$ipv6=[Net.Sockets.TcpListener]::new([Net.IPAddress]::IPv6Loopback,18443)
$ipv6.Start()
$base='https://localhost:18443'
$name='flutto-0.14.1-setup.exe'
[byte[]]$payload=[IO.File]::ReadAllBytes('C:\FluttoInput\new.exe')
$sha=(Get-FileHash C:\FluttoInput\new.exe).Hash
'bad-bytes'|Set-Content C:\mode.txt
# GPUI's debug renderer loads HLSL at its compile-time absolute path.
$shader=(Get-Content C:\FluttoInput\shader.txt -Raw -Encoding utf8).Trim()
if($shader -notmatch '^C:\\.+\\target\\(?:ul-[a-f0-9]{8}|update56)\\src\\third_party\\gpui-pre-windows\\src$'){throw 'Unexpected shader path'}
$null=New-Item -ItemType Directory $shader -Force
Copy-Item C:\FluttoInput\*.hlsl $shader
Start-Process "$dir\flutto.exe" -RedirectStandardError C:\FluttoResults\client.log -RedirectStandardOutput C:\FluttoResults\stdout.log
'Ready'|Set-Content C:\FluttoResults\ready.txt
while($true){
    while(!$listener.Pending() -and !$ipv6.Pending()){Start-Sleep -Milliseconds 45}
    $connection=if($ipv6.Pending()){$ipv6.AcceptTcpClient()}else{$listener.AcceptTcpClient()}
    $tls=[Net.Security.SslStream]::new($connection.GetStream(),$false)
    try {
        $tls.ReadTimeout=10000
        $tls.AuthenticateAsServer($cert,$false,[Security.Authentication.SslProtocols]::Tls12,$false)
        $reader=[IO.StreamReader]::new($tls)
        $path=$reader.ReadLine().Split(' ')[1]
        $offset=0
        while($line=$reader.ReadLine()){if($line -match '^Range: bytes=(\d+)-'){$offset=[int]$Matches[1]}}
        $mode=(Get-Content C:\mode.txt -Raw).Trim()
        "$mode $path range=$offset" | Add-Content C:\FluttoResults\requests.log
        $status='200 OK'
        $extra=''
        $body=$null
        $text=''
        $cut=$false
        $sig=if($mode -in 'wrong-version','wrong-key','wrong-name','failure'){$mode}else{'good'}
        $size=if($mode -eq 'failure'){(Get-Item C:\FluttoInput\failure.exe).Length}else{$payload.Length}
        if($path.StartsWith('/repos/')){
            $assets=@(@{name=$name;size=$size;browser_download_url="$base/$name"})
            if($mode -ne 'failure'){$assets+=@{name="$name.sha256";browser_download_url="$base/$name.sha256"}}
            $release=@{tag_name='v0.14.1';body='UNSIGNED';html_url="$base/page";assets=$assets}
            $text=ConvertTo-Json -InputObject @($release) -Depth 6 -Compress
        }elseif($path.EndsWith('notes.md.minisig')){
            $body=[IO.File]::ReadAllBytes('C:\FluttoInput\notes.minisig')
        }elseif($path.EndsWith('notes.md')){
            $body=[IO.File]::ReadAllBytes('C:\FluttoInput\notes.md')
        }elseif($path -eq "/$name.minisig"){
            if($mode -eq 'missing'){$status='404 Missing'}else{$body=[IO.File]::ReadAllBytes("C:\FluttoInput\$sig.minisig")}
        }elseif($path -eq "/$name.sha256"){
            $text=if($mode -eq 'bad-hash'){'0'*64}else{$sha}
        }elseif($path -eq "/$name"){
            $body=$payload
            if($mode -eq 'failure'){$body=[IO.File]::ReadAllBytes('C:\FluttoInput\failure.exe')}
            if($mode -eq 'bad-bytes'){$body=$payload.Clone();$body[8192]=$body[8192] -bxor 1}
            if($mode -eq 'cut'){$cut=$true}
            if($offset -gt 0 -and $offset -lt $body.Length){
                $status='206 Partial Content'
                $extra="Content-Range: bytes $offset-$($body.Length-1)/$($body.Length)"+[Environment]::NewLine
            }else{$offset=0}
        }else{$status='404 Missing'}
        if($null -eq $body){$body=[Text.Encoding]::UTF8.GetBytes($text)}
        $length=$body.Length-$offset
        $header=[Text.Encoding]::ASCII.GetBytes(("HTTP/1.1 $status","Content-Length: $length","Connection: close","$extra",'') -join [Environment]::NewLine)
        $tls.Write($header,0,$header.Length)
        if($cut){$length=[Math]::Min($length,1048576)}
        $tls.Write($body,$offset,$length)
        $tls.Flush()
    }catch{$_|Out-String|Add-Content C:\FluttoResults\errors.log}finally{$tls.Dispose();$connection.Dispose()}
}
