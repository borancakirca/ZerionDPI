$p = 'http://127.0.0.1:18650'; $f = "$env:TEMP\RobloxPlayerInstaller.exe"
Invoke-WebRequest 'https://www.roblox.com/download/client?os=win' -OutFile $f -Proxy $p -UserAgent 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)' -UseBasicParsing
$s = Get-AuthenticodeSignature $f
if ($s.Status -eq 'Valid' -and $s.SignerCertificate.Subject -match 'O=Roblox Corporation') { $env:HTTPS_PROXY = $p; Start-Process $f } else { 'Dosya dogrulanamadi, calistirilmadi.' }
