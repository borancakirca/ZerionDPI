# Temporary: finds out why the real Discord does not open on this machine,
# without any block and without ZerionDPI.
param([string]$Mode)
$ErrorActionPreference = 'Continue'
$root = "$env:LOCALAPPDATA\Discord"
$logs = "$env:APPDATA\discord\logs"
$start = Get-Date
function Say($text) { "[{0,4:n0}s] $text" -f ((Get-Date) - $start).TotalSeconds }
function Cut($text, $n) { "$text".Substring(0, [Math]::Min($n, "$text".Length)) }
function Procs {
  Get-CimInstance Win32_Process | Where-Object { $_.Name -match '^(Discord|Update|updater_bootstrap)' -and $_.CommandLine -notmatch '--type=' } |
    ForEach-Object { "   $($_.ProcessId) <- $($_.ParentProcessId) $(Cut $_.CommandLine 220)" }
}
function States { Get-ChildItem $logs -Filter *.log -EA 0 | Get-Content | Select-String 'onStateUpdate' | ForEach-Object { $_.Line } }
# Prints what changes until Discord says it is launching.
function Watch($seconds) {
  $last = ''
  $until = (Get-Date).AddSeconds($seconds)
  while ((Get-Date) -lt $until) {
    $now = (Procs) -join "`n"
    if ($now -ne $last) { Say 'surecler:'; $now; $last = $now }
    if ((States) -match 'launching') { Say 'SONUC: launching'; return }
    Start-Sleep 1
  }
  Say "SONUC: $seconds saniyede launching yok"
}
function Stop-Discord { Get-Process Discord, Update, DiscordSetup, updater_bootstrap -EA 0 | Stop-Process -Force; Start-Sleep 2 }

Invoke-WebRequest 'https://discord.com/api/downloads/distributions/app/installers/latest?channel=stable&platform=win&arch=x64' -OutFile "$env:TEMP\DiscordSetup.exe"
function Open($switches) {
  $exe = Get-ChildItem "$root\app-*\Discord.exe" | Select-Object -Last 1
  Say "aciliyor: $switches"
  if ($switches) { Start-Process $exe.FullName -ArgumentList $switches } else { Start-Process $exe.FullName }
}
Say "kurulum basliyor ($Mode)"
if ($Mode -match '^silent') {
  Start-Process "$env:TEMP\DiscordSetup.exe" -ArgumentList '-s' -Wait
  Start-Sleep 3
  if ($Mode -eq 'silent-repair') { Open; Watch 20; Stop-Discord }
  Open '--squirrel-firstrun'
} else {
  # Interrupts the first start, as ZerionDPI does to route it.
  Start-Process "$env:TEMP\DiscordSetup.exe"
  $until = (Get-Date).AddSeconds(90)
  while ((Get-Date) -lt $until -and -not ((Procs) -match 'squirrel-firstrun')) { Start-Sleep -Milliseconds 200 }
  if ($Mode -match 'late') { Start-Sleep 4 }
  Say 'ilk acilis kesiliyor'
  Get-Process Discord -EA 0 | Stop-Process -Force
  Start-Sleep 1
  if ($Mode -match 'keep') { Open '--squirrel-firstrun' } else { Open }
}
Watch 90

'=== klasorler'
Get-ChildItem $root, "$root\app-*", "$root\app-*\modules" -EA 0 | ForEach-Object { "$($_.LastWriteTime.ToString('HH:mm:ss')) $($_.Length) $($_.FullName)" }
'=== durumlar'
States | Group-Object { $_ -replace '^\[[^\]]*\]\s*' } | ForEach-Object { "$($_.Count) $(Cut $_.Name 300)" }
'=== guncelleyici'
Get-ChildItem $logs -Filter 'Discord_updater*' -EA 0 | ForEach-Object {
  "--- $($_.Name)"
  Get-Content $_.FullName | Where-Object { $_ -notmatch 'updater_client::db' } | Select-Object -First 160 | ForEach-Object { Cut $_ 700 }
}
'=== SquirrelSetup.log'
Get-Content "$root\SquirrelSetup.log" -Tail 60 -EA 0 | ForEach-Object { Cut $_ 300 }
exit 0
