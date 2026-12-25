# Temporary: does the real Roblox use a proxy that only its own process gets?
param([string]$Mode)
$ErrorActionPreference = 'Continue'
$root = "$env:LOCALAPPDATA\Roblox"
$start = Get-Date
function Say($t) { "[{0,4:n0}s] $t" -f ((Get-Date) - $start).TotalSeconds }
function Cut($t, $n) { "$t".Substring(0, [Math]::Min($n, "$t".Length)) }
function Procs { Get-CimInstance Win32_Process | Where-Object Name -match 'roblox|webview2' | ForEach-Object { "   $($_.ProcessId) <- $($_.ParentProcessId) $($_.Name) $(Cut $_.CommandLine 260)" } }
$proxy = Start-Process .\target\release\ZerionDPI-cli.exe -ArgumentList 'serve', '--method', 'record', '--verbose' -RedirectStandardOutput proxy.log -NoNewWindow -PassThru

$ProgressPreference = 'SilentlyContinue'
if ($Mode -eq 'none') {
  Invoke-WebRequest 'https://www.roblox.com/download/client?os=win' -OutFile "$env:TEMP\RobloxPlayerInstaller.exe" -UserAgent 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)'
  $i = Start-Process "$env:TEMP\RobloxPlayerInstaller.exe" -PassThru
  Start-Sleep 40
  Say "kurucu bitti: $($i.HasExited) kod: $($i.ExitCode)"
  Procs
  Get-ChildItem $root, 'C:\Program Files\Roblox', 'C:\Program Files (x86)\Roblox' -Recurse -Depth 3 -EA 0 | Select-Object -First 30 | ForEach-Object { "$($_.Length) $($_.FullName)" }
  Get-ChildItem "$root\logs", $env:TEMP -Filter *.log -Recurse -EA 0 | Where-Object FullName -match 'roblox|RBX' | ForEach-Object { "--- $($_.FullName)"; Get-Content $_.FullName -Tail 40 | ForEach-Object { Cut $_ 260 } }
  Get-Process | Where-Object Name -match 'roblox' | Stop-Process -Force
}
# The same packages that the installer fetches, from Roblox's own server.
$version = (Invoke-RestMethod 'https://clientsettingscdn.roblox.com/v2/client-version/WindowsPlayer').clientVersionUpload
$dir = "$root\Versions\$version"
$map = @{ 'shaders' = 'shaders'; 'ssl' = 'ssl'; 'WebView2RuntimeInstaller' = 'WebView2RuntimeInstaller'
  'content-textures2' = 'content/textures'; 'content-textures3' = 'PlatformContent/pc/textures'; 'content-terrain' = 'PlatformContent/pc/terrain'
  'content-platform-fonts' = 'PlatformContent/pc/fonts'; 'content-platform-dictionaries' = 'PlatformContent/pc/shared_compression_dictionaries' }
$packages = (Invoke-RestMethod "https://setup.rbxcdn.com/$version-rbxPkgManifest.txt") -split "`r?`n" | Where-Object { $_ -match '\.zip$' }
New-Item -ItemType Directory $dir, pk -Force | Out-Null
$packages | ForEach-Object -Parallel { Invoke-WebRequest "https://setup.rbxcdn.com/$using:version-$_" -OutFile "pk/$_" } -ThrottleLimit 6
foreach ($p in $packages) {
  $n = $p -replace '\.zip$'
  $to = if ($map[$n]) { $map[$n] } elseif ($n -match '^content-(.+)') { "content/$($Matches[1])" } elseif ($n -match '^extracontent-luapackages') { 'ExtraContent/LuaPackages' } elseif ($n -match '^extracontent-(.+)') { "ExtraContent/$($Matches[1])" } else { '' }
  # Their zips use backslashes, which tar understands.
  New-Item -ItemType Directory "$dir/$to" -Force | Out-Null
  & "$env:WINDIR\System32\tar.exe" -xf "pk/$p" -C "$dir/$to"
}
Set-Content "$dir\AppSettings.xml" "<?xml version=`"1.0`" encoding=`"UTF-8`"?>`r`n<Settings>`r`n`t<ContentFolder>content</ContentFolder>`r`n`t<BaseUrl>http://www.roblox.com</BaseUrl>`r`n</Settings>"
$exe = Get-Item "$dir\RobloxPlayerBeta.exe"
Say "hazir: $($exe.FullName) $($exe.Length) $((Get-AuthenticodeSignature $exe.FullName).Status) paket: $($packages.Count)"
Get-ChildItem $dir | ForEach-Object { "   $($_.Length) $($_.Name)" }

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
