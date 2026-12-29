# Installs ZerionDPI, the real Discord and the real Roblox on a throwaway machine, imitates the
# DNS block, and checks that Discord opens and that nothing else changes.
# -Fresh: Discord is installed for the first time while ZerionDPI is on.
# -Silent: with -s, which leaves out Discord's own first start. Alone, such a
# Discord never gets past "checking for updates"; ZerionDPI has to make up for it.
param([switch]$Fresh, [switch]$Silent)
$ErrorActionPreference = 'Stop'
$out = New-Item -ItemType Directory out -Force
$app = "$env:LOCALAPPDATA\Programs\ZerionDPI"
$log = "$env:LOCALAPPDATA\ZerionDPI\islemler.log"
$settings = "$env:APPDATA\discord\settings.json"
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$failed = @()

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class W {
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string c, IntPtr t);
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr w, int id);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr w, uint m, IntPtr a, IntPtr b);
}
'@
function Click($id) { [void][W]::PostMessage([W]::GetDlgItem([W]::FindWindow('ZerionDPI.Window', 0), $id), 0xF5, 0, 0) }
function Check($name, $ok) {
  if ($ok) { "OK    $name" } else { "HATA  $name"; $script:failed += $name }
}
function Until($seconds, $test) {
  foreach ($i in 1..$seconds) { if (& $test) { return $true }; Start-Sleep 1 }
  return $false
}
function Shot($name) {
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  [System.Drawing.Graphics]::FromImage($i).CopyFromScreen(0, 0, 0, 0, $i.Size)
  $i.Save("$out\$name.png")
}
function Discord-Main { Get-CimInstance Win32_Process -Filter "Name='Discord.exe'" | Where-Object CommandLine -notmatch '--type=' }
function Discord-Status { Get-ChildItem "$env:APPDATA\discord\logs" -Filter *.log -EA 0 | Get-Content | Select-String 'splashScreenPreload: onStateUpdate' | Select-Object -Last 1 }
# Everything a tool like this could leave behind outside Discord.
function Computer-State {
  $inet = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings'
  @(
    "proxy: $($inet.ProxyEnable) $($inet.ProxyServer) $($inet.AutoConfigURL)"
    "winhttp: $(netsh winhttp show proxy)"
    "dns: $((Get-DnsClientServerAddress | ForEach-Object { "$($_.InterfaceIndex)=$($_.ServerAddresses)" }) -join ' ')"
    "env: $([Environment]::GetEnvironmentVariables('User').Keys + [Environment]::GetEnvironmentVariables('Machine').Keys | Sort-Object)"
    "hosts: $((Get-FileHash "$env:WINDIR\System32\drivers\etc\hosts").Hash)"
    "certs: $((Get-ChildItem Cert:\CurrentUser\Root, Cert:\LocalMachine\Root).Thumbprint.Count)"
    # Without the network card of the test machine's cloud, which can appear at any time.
    "drivers: $(((Get-CimInstance Win32_SystemDriver).Name | Where-Object { $_ -notin 'Mana', 'mana_bus' } | Sort-Object) -join ' ')"
    "divert: $((Get-CimInstance Win32_SystemDriver | Where-Object Name -match 'divert').Name)"
  )
}

# --- Discord, then the block
Invoke-WebRequest 'https://discord.com/api/downloads/distributions/app/installers/latest?channel=stable&platform=win&arch=x64' -OutFile "$env:TEMP\DiscordSetup.exe"
function Install-Discord {
  if ($Silent) { Start-Process "$env:TEMP\DiscordSetup.exe" -ArgumentList '-s' } else { Start-Process "$env:TEMP\DiscordSetup.exe" }
  Check 'Discord kuruldu' (Until 90 { Test-Path "$env:LOCALAPPDATA\Discord\app-*\Discord.exe" })
}
if (-not $Fresh) {
  Install-Discord
  Check 'Discord engelsizken acildi' (Until 90 { (Discord-Status) -match 'launching' })
  Start-Sleep 5
  Get-Process Discord, Update -EA 0 | Stop-Process -Force
  Start-Sleep 1
  Remove-Item "$env:APPDATA\discord\logs\*.log" -EA 0
}
$blocked = 'discord.com', 'updates.discord.com', 'gateway.discord.gg', 'cdn.discordapp.com', 'media.discordapp.net',
  'dl.discordapp.net', 'dl2.discordapp.net', 'stable.dl2.discordapp.net', 'discordapp.com', 'remote-auth-gateway.discord.gg',
  'www.roblox.com', 'apis.roblox.com', 'auth.roblox.com', 'gamejoin.roblox.com', 'ecsv2.roblox.com',
  'clientsettings.roblox.com', 'clientsettingscdn.roblox.com'
Add-Content "$env:WINDIR\System32\drivers\etc\hosts" ("`r`n" + (($blocked | ForEach-Object { "127.0.0.1 $_" }) -join "`r`n"))
ipconfig /flushdns | Out-Null
$before = Computer-State

# --- Install and start the way Windows does at sign-in
$setup = Start-Process dist\ZerionDPI-Setup.exe -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/TASKS=autostart' -Wait -PassThru
Check 'Kurulum bitti' ($setup.ExitCode -eq 0 -and (Test-Path "$app\ZerionDPI.exe") -and (Test-Path "$app\ZerionDPI-cli.exe"))
Check 'Belgeler kuruldu' (@('BENI OKU.txt', 'LISANS.txt', 'UCUNCU TARAF LISANSLARI.txt' | Where-Object { Test-Path "$app\$_" }).Count -eq 3)
$command = (Get-ItemProperty $run).ZerionDPI
Check 'Bilgisayar acilinca baslama kaydi' ($command -eq "`"$app\ZerionDPI.exe`" --autostart")
Start-Process "$app\ZerionDPI.exe" -ArgumentList '--autostart'
Check 'Motor acildi' (Until 30 { (Test-Path $log) -and (Select-String 'ZerionDPI açık' $log -Encoding utf8) })
Check 'Acilista Discord kendiliginden acilmadi' (-not (Discord-Main))

# --- Discord opened from its own icon
if ($Fresh) { Install-Discord }
if ($Silent) { Check 'Discord kurucusu bitti' (Until 90 { -not (Get-Process DiscordSetup, Update, Discord -EA 0) }) }
if (-not $Fresh -or $Silent) { Start-Process "$env:LOCALAPPDATA\Discord\Update.exe" -ArgumentList '--processStart', 'Discord.exe' }
Check 'Discord ZerionDPI ile baglandi' (Until 60 { (Discord-Main).CommandLine -match '--proxy-server=https=127.0.0.1:' })
Check 'Guncelleyici engeli asti' (Until 90 { (Discord-Status) -match 'launching' })
Check 'Discord sohbet sunucusuna ulasti' (Until 60 { Select-String 'gateway\S*.discord.gg bağlandı' $log -Encoding utf8 })
Start-Process "$app\ZerionDPI.exe"
Start-Sleep 6
Shot 'acik'
"son guncelleyici durumu: $(Discord-Status)"
Copy-Item $log "$out\islemler-1.log"
# Every page of the panel; ids are in src/view.rs
Click 112
Click 105
Check 'Paneldeki baglanti testi calisti' (Until 40 { Select-String 'Bağlantı testi bitti, en uygun yöntem: (?!yok)' $log -Encoding utf8 })
foreach ($page in @(112, 'test'), @(113, 'gunluk'), @(114, 'ayarlar'), @(115, 'yardim'), @(116, 'gecikme')) {
  Click $page[0]
  Start-Sleep $(if ($page[0] -eq 116) { 14 } else { 1 })
  Shot $page[1]
}
# Light theme and English, and back
$options = "$env:LOCALAPPDATA\ZerionDPI\ayarlar.txt"
Click 142
Click 143
Check 'Tema ve dil secildi' (Until 5 { "$(Get-Content $options -EA 0)" -eq 'dil=en tema=acik bildirim=acik' })
Click 114
Start-Sleep 1
Shot 'acik-tema-ingilizce'
Click 142
Click 143
Check 'Tema ve dil geri alindi' (Until 5 { "$(Get-Content $options -EA 0)" -eq 'dil=tr tema=koyu bildirim=acik' })
Click 111
$during = Computer-State

# --- Roblox, installed from the panel. The game does not run on this machine,
# so this ends where its installer has fetched and placed it.
$player = "$env:LOCALAPPDATA\Roblox\Versions\*\RobloxPlayerBeta.exe", "$env:ProgramFiles\Roblox\Versions\*\RobloxPlayerBeta.exe", "${env:ProgramFiles(x86)}\Roblox\Versions\*\RobloxPlayerBeta.exe"
# Roblox's site is sometimes too busy (5xx) for minutes; then the button is pressed again.
foreach ($try in 1..5) {
  Click 109
  [void](Until 60 { (Select-String "Roblox'un kurucusu açıldı" $log -Encoding utf8) -or @(Select-String 'Roblox kurulamadı' $log -Encoding utf8).Count -ge $try })
  if (-not ((Select-String 'Roblox kurulamadı' $log -Encoding utf8 | Select-Object -Last 1) -match 'yanıtı: 5\d\d')) { break }
  if (Select-String "Roblox'un kurucusu açıldı" $log -Encoding utf8) { break }
  Start-Sleep 20
}
Check 'Roblox kurucusu acildi' (Select-String "Roblox'un kurucusu açıldı" $log -Encoding utf8)
Check 'Roblox kurucusu engeli asti' (Until 30 { Select-String 'clientsettingscdn.roblox.com bağlandı \(yöntem' $log -Encoding utf8 })
Check 'Roblox kuruldu' (Until 60 { (Test-Path $player) -contains $true })
Shot 'roblox'
Check 'Roblox kurucusu bitti' (Until 60 { -not (Get-Process RobloxPlayerInstaller -EA 0) })
Start-Sleep 10
Click 109
Check 'Roblox panelden acildi' (Until 20 { Select-String 'Roblox açılıyor|Roblox ZerionDPI ile yeniden|Roblox bağlandı' $log -Encoding utf8 })
Get-Content $log -Encoding utf8 | Select-String 'roblox' | Select-Object -Last 25 | ForEach-Object { "   $_" }

# --- Off and on with the switch
Click 101
Check 'Kapatinca Discord kapandi' (Until 20 { -not (Get-Process Discord -EA 0) })
Check 'Discord ayari geri alindi' (Until 10 { -not (Test-Path $settings) -or -not (Select-String 'NEW_UPDATE_ENDPOINT' $settings) })
Start-Sleep 1
Shot 'kapali'
Click 101
Check 'Acinca Discord kendisi acildi' (Until 40 { (Discord-Main).CommandLine -match '--proxy-server=https=127.0.0.1:' })

# --- Only one of the apps; the other is left alone
$choice = "$env:LOCALAPPDATA\ZerionDPI\uygulamalar.txt"
Click 101
[void](Until 20 { -not (Get-Process Discord -EA 0) })
Click 133
Check 'Secim hatirlandi' (Until 5 { (Get-Content $choice -Encoding utf8 -EA 0) -eq 'Sadece Roblox' })
Click 101
Check 'Sadece Roblox ile acildi' (Until 40 { Select-String 'ZerionDPI açık. Seçim: Sadece Roblox' $log -Encoding utf8 })
Start-Sleep 6
Shot 'sadece-roblox'
Check 'Sadece Roblox seciliyken Discord acilmadi' (-not (Discord-Main))
Check 'Sadece Roblox seciliyken Discord ayari yok' (-not (Test-Path $settings) -or -not (Select-String 'NEW_UPDATE_ENDPOINT' $settings))
Click 132
Check 'Sadece Discord secildi' (Until 10 { (Test-Path $settings) -and (Select-String 'NEW_UPDATE_ENDPOINT' $settings) })
Start-Sleep 1
Shot 'sadece-discord'
Click 131

# --- The start-up switch
Click 114
Click 102
Check 'Baslangic secenegi kapandi' (Until 5 { -not (Get-ItemProperty $run).ZerionDPI })

# --- The installer as the update button starts it
$old = (Get-Process ZerionDPI).Id
$update = Start-Process dist\ZerionDPI-Setup.exe -ArgumentList '/SILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/MERGETASKS=!autostart', '/UPDATE=open' -PassThru
Check 'Guncelleme bitti' ((Until 60 { $update.HasExited }) -and $update.ExitCode -eq 0)
Check 'Guncellemeden sonra ZerionDPI geri geldi' (Until 20 { $new = (Get-Process ZerionDPI -EA 0).Id; $new -and $new -ne $old })
Check 'Guncellemeden sonra Discord acildi' (Until 60 { (Discord-Main).CommandLine -match '--proxy-server=https=127.0.0.1:' })
Check 'Guncelleme baslangic secenegine dokunmadi' (-not (Get-ItemProperty $run).ZerionDPI)
Shot 'guncellemeden-sonra'
Click 114
Click 102
Check 'Baslangic secenegi acildi' (Until 5 { (Get-ItemProperty $run).ZerionDPI -eq $command })

# --- Uninstall
Start-Process "$app\unins000.exe" -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES' -Wait
Check 'Kaldirma temiz' (Until 20 { -not (Test-Path "$app\ZerionDPI.exe") -and -not (Get-Process ZerionDPI -EA 0) })
Check 'Baslangic kaydi silindi' (-not (Get-ItemProperty $run -EA 0).ZerionDPI)
Check 'Kaldirinca Discord ayari temiz' (-not (Test-Path $settings) -or -not (Select-String 'NEW_UPDATE_ENDPOINT' $settings))
$after = Computer-State
Check 'Acikken bilgisayar ayarlari ayni' (-not (Compare-Object $before $during))
Check 'Kaldirinca bilgisayar ayarlari ayni' (-not (Compare-Object $before $after))
Compare-Object $before $during | Format-List | Out-String
Compare-Object $before $after | Format-List | Out-String

if ($failed) {
  # The uploaded files need a sign-in; this is readable in the job itself.
  '=== islemler.log'; Get-Content "$out\islemler-1.log" -Encoding utf8 -EA 0
  '=== guncelleyici'
  Get-ChildItem "$env:APPDATA\discord\logs" -Filter 'Discord_updater*' -EA 0 | Get-Content |
    Where-Object { $_ -notmatch 'updater_client::db' } | Select-Object -Last 60 |
    ForEach-Object { $_.Substring(0, [Math]::Min(500, $_.Length)) }
}
if ($failed) { throw "Basarisiz: $($failed -join ', ')" }
