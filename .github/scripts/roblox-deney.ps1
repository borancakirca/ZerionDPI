# Temporary: does the real Roblox use a proxy that only its own process gets?
param([string]$Mode)
$ErrorActionPreference = 'Continue'
$root = "$env:LOCALAPPDATA\Roblox"
$start = Get-Date
function Say($t) { "[{0,4:n0}s] $t" -f ((Get-Date) - $start).TotalSeconds }
function Cut($t, $n) { "$t".Substring(0, [Math]::Min($n, "$t".Length)) }
function Procs { Get-CimInstance Win32_Process | Where-Object Name -match 'roblox|webview2' | ForEach-Object { "   $($_.ProcessId) <- $($_.ParentProcessId) $($_.Name) $(Cut $_.CommandLine 260)" } }
$proxy = Start-Process .\target\release\ZerionDPI-cli.exe -ArgumentList 'serve', '--method', 'record', '--verbose' -RedirectStandardOutput proxy.log -NoNewWindow -PassThru

Invoke-WebRequest 'https://www.roblox.com/download/client?os=win' -OutFile "$env:TEMP\RobloxPlayerInstaller.exe" -UserAgent 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)'
Say "indirildi: $((Get-Item "$env:TEMP\RobloxPlayerInstaller.exe").Length) $((Get-AuthenticodeSignature "$env:TEMP\RobloxPlayerInstaller.exe").SignerCertificate.Subject)"
if ($Mode -eq 'installer-env') { $env:HTTPS_PROXY = 'http://127.0.0.1:18650' }
Start-Process "$env:TEMP\RobloxPlayerInstaller.exe"
Remove-Item Env:HTTPS_PROXY -EA 0
$exe = $null
foreach ($i in 1..100) { Start-Sleep 1; $exe = Get-ChildItem "$root\Versions\*\RobloxPlayerBeta.exe", "${env:ProgramFiles(x86)}\Roblox\Versions\*\RobloxPlayerBeta.exe" -EA 0 | Select-Object -Last 1; if ($exe) { break } }
Say "kurulan: $($exe.FullName)"
Start-Sleep 25
Procs
'--- kurulum sirasinda proxy'; Get-Content proxy.log -Encoding utf8 | Group-Object | ForEach-Object { "$($_.Count) $(Cut $_.Name 200)" }
Get-Process | Where-Object Name -match 'roblox' | Stop-Process -Force
Start-Sleep 2
Get-ChildItem $exe.DirectoryName | ForEach-Object { "$($_.Length) $($_.Name)" }
'--- kayit'; Get-ItemProperty 'HKCU:\Software\Classes\roblox-player\shell\open\command', 'HKCU:\Software\Classes\roblox\shell\open\command' -EA 0 | ForEach-Object { $_.'(default)' }

$logs = "$root\logs"
Remove-Item "$logs\*" -Recurse -Force -EA 0
$count = @(Get-Content proxy.log).Count
if ($Mode -eq 'env') { $env:HTTPS_PROXY = $env:https_proxy = 'http://127.0.0.1:18650' }
if ($Mode -eq 'all-env') { $env:ALL_PROXY = $env:HTTP_PROXY = $env:HTTPS_PROXY = 'http://127.0.0.1:18650'; $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--proxy-server=https=127.0.0.1:18650' }
$a = @('--app')
if ($Mode -eq 'switch') { $a += '--proxy-server=https=127.0.0.1:18650' }
Say "aciliyor: $a"
Start-Process $exe.FullName -ArgumentList $a
foreach ($n in 'HTTPS_PROXY', 'HTTP_PROXY', 'ALL_PROXY', 'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS') { Remove-Item "Env:$n" -EA 0 }
foreach ($i in 1..3) { Start-Sleep 15; Say 'surecler'; Procs }
"=== [$Mode] proxy'ye gelen"
Get-Content proxy.log -Encoding utf8 | Select-Object -Skip $count | Group-Object | ForEach-Object { "$($_.Count) $(Cut $_.Name 220)" }
"=== [$Mode] roblox baglantilari"
$ids = (Get-Process | Where-Object Name -match 'roblox').Id
Get-NetTCPConnection -EA 0 | Where-Object { $_.OwningProcess -in $ids } | ForEach-Object { "$($_.RemoteAddress):$($_.RemotePort) $($_.State)" } | Group-Object | ForEach-Object { "$($_.Count) $($_.Name)" }
"=== [$Mode] roblox gunlugu"
Get-ChildItem $logs -Filter *.log -Recurse -EA 0 | ForEach-Object { "--- $($_.Name) $($_.Length)"; Get-Content $_.FullName | Where-Object { $_ -match 'http|proxy|error|fail|curl|virtual|launch|login|landing' } | Select-Object -First 70 | ForEach-Object { Cut $_ 260 } }
if ($Mode -eq 'none') {
  '=== metinler'
  foreach ($f in Get-ChildItem $exe.DirectoryName -File | Where-Object Extension -in '.exe', '.dll') {
    $t = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($f.FullName))
    foreach ($k in 'https_proxy', 'HTTPS_PROXY', 'all_proxy', 'CurlProxy', 'HttpProxy', 'WinHttpGetIEProxy', 'WinHttpGetProxyForUrl', 'libcurl/') {
      $m = [regex]::Matches($t, "[\x20-\x7e]{0,60}$k[\x20-\x7e]{0,80}") | Select-Object -First 5
      if ($m) { "$($f.Name) [$k]: $(($m.Value) -join ' || ')" }
    }
  }
}
exit 0
