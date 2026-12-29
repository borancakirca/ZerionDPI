# Temporary: what does Discord's first start leave on the disk, and which processes run?
param([switch]$Silent)
$d = "$env:LOCALAPPDATA\Discord"
$t0 = Get-Date
function Say($m) { "[{0,6:n1}s] $m" -f ((Get-Date) - $t0).TotalSeconds }
function Tree($name) {
  Say "--- $name"
  Get-ChildItem $d -EA 0 | ForEach-Object { "   $($_.LastWriteTime.ToString('HH:mm:ss.f')) $($_.Length) $($_.Name)" }
  Get-ChildItem "$d\app-*" -Directory -EA 0 | ForEach-Object { "   $($_.FullName)"; Get-ChildItem $_ -EA 0 | Where-Object { $_.PSIsContainer } | ForEach-Object { "      dir $($_.LastWriteTime.ToString('HH:mm:ss.f')) $($_.Name)" } }
  Get-ChildItem "$d\app-*\modules" -EA 0 | ForEach-Object { "      modul $($_.LastWriteTime.ToString('HH:mm:ss.f')) $($_.Name) -> $((Get-ChildItem $_ -EA 0).Name -join ',')" }
  Get-ChildItem "$d\install-state" -Recurse -EA 0 | ForEach-Object { "      state $($_.LastWriteTime.ToString('HH:mm:ss.f')) $($_.Length) $($_.Name)" }
  $db = "$d\installer.db"
  if (Test-Path $db) {
    Copy-Item $db "$env:TEMP\i.db"
    $text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes("$env:TEMP\i.db"))
    ([regex]::Matches($text, '[\x20-\x7e]{12,}') | Select-Object -Last 14).Value | ForEach-Object { "      db $($_.Substring(0, [Math]::Min(230, $_.Length)))" }
  }
}
# Every Discord process, from its creation event on.
function Watch($seconds) {
  $seen = @{}
  $end = (Get-Date).AddSeconds($seconds)
  while ((Get-Date) -lt $end) {
    $now = @{}
    foreach ($p in Get-CimInstance Win32_Process -Filter "Name='Discord.exe' OR Name='Update.exe' OR Name='updater_bootstrap.exe'") {
      $now[$p.ProcessId] = 1
      if (-not $seen[$p.ProcessId]) {
        $seen[$p.ProcessId] = 1
        Say "+ $($p.ProcessId) <- $($p.ParentProcessId) $($p.CommandLine.Substring(0, [Math]::Min(200, $p.CommandLine.Length)))"
      }
    }
    foreach ($id in @($seen.Keys)) { if ($seen[$id] -eq 1 -and -not $now[$id]) { $seen[$id] = 2; Say "- $id" } }
    Start-Sleep -Milliseconds 60
  }
}
function Status { Get-ChildItem "$env:APPDATA\discord\logs" -Filter *.log -EA 0 | Get-Content | Select-String 'onStateUpdate' | Select-Object -Last 1 }
function Stop-All { Get-Process Discord, Update -EA 0 | Stop-Process -Force; Start-Sleep 2 }

Invoke-WebRequest 'https://discord.com/api/downloads/distributions/app/installers/latest?channel=stable&platform=win&arch=x64' -OutFile "$env:TEMP\DiscordSetup.exe"
Say "kurulum, silent=$Silent"
if ($Silent) { Start-Process "$env:TEMP\DiscordSetup.exe" -ArgumentList '-s' } else { Start-Process "$env:TEMP\DiscordSetup.exe" }
Watch 40
Tree 'kurulumdan sonra'; Say "durum: $(Status)"
if ($Silent) {
  $exe = (Get-ChildItem "$d\app-*\Discord.exe")[0].FullName
  foreach ($a in '--x', '--squirrel-firstrun', '--x') {
    Stop-All
    Say "=== aciliyor: $a"
    Start-Process $exe -ArgumentList $a
    Watch 15
    Tree "sonra: $a"; Say "durum: $(Status)"
  }
}
Stop-All
exit 0
