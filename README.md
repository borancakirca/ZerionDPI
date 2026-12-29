# ZerionDPI

Türkiye'de Discord ve Roblox'u açan, **başka hiçbir programa dokunmayan** açık kaynaklı DPI aşım aracı (Windows 10/11).

*DPI bypass for Discord and Roblox only, on Windows. No driver, no admin rights, no system-wide changes.*

**[ZerionDPI-Setup.exe indir](https://github.com/borancakirca/ZerionDPI/releases/latest/download/ZerionDPI-Setup.exe)** (tek dosya; BENİ OKU ve lisanslar da içinde)

> **Durum:** Windows'ta, Türk Telekom ve Superbox hatlarında denendi. Discord açıldı, mesajlar ve resimler geldi, ses kanalına bağlandı. Roblox kuruldu ve oyun açıldı. Valorant açıkken de denendi, sorun çıkmadı. Her değişiklikte, DNS engeli taklit edilen bir makinede gerçek Discord'un sohbet sunucusuna bağlandığı ve gerçek Roblox'un kurulduğu otomatik test ediliyor. Diğer servis sağlayıcılar henüz denenmedi.

## Diğer oyunlara neden etki etmez?

GoodbyeDPI ve zapret, WinDivert adlı bir çekirdek sürücüsüyle bilgisayarın ağ trafiğine girer. ZerionDPI bunu yapmaz:

| | GoodbyeDPI / zapret | ZerionDPI |
| --- | --- | --- |
| Çekirdek sürücüsü | WinDivert | Yok |
| Yönetici izni | Gerekli | Gerekmez |
| Sistem DNS / proxy ayarı | Kuruluma göre değişir | Değişmez |
| Valorant ve diğer oyunların trafiği | Sürücünün bulunduğu ağ yolundan geçer | ZerionDPI'a hiç uğramaz |

## Kullanım

1. `ZerionDPI-Setup.exe` dosyasını indirip kur. Yönetici izni istemez.
2. ZerionDPI'ı aç ve **Aç** düğmesine bas. Discord açılır; zaten açıksa **bir kez kapanıp yeniden açılır**.
3. Pencereyi kapatabilirsin, saatin yanındaki simgede çalışmaya devam eder.

**Yalnızca birini istiyorsan** Durum sayfasında **Sadece Discord** veya **Sadece Roblox** seç. Seçmediğin uygulamaya ZerionDPI dokunmaz. Seçim hatırlanır.

**Roblox için** Durum sayfasındaki **Roblox'u kur** veya **Roblox'u aç** düğmesine bas. Kurucu Roblox'un kendi sitesinden iner ve imzası kontrol edilmeden çalıştırılmaz. ZerionDPI açıkken Roblox'u kendi simgesinden açarsan birkaç saniye sonra bir kez kapanıp ZerionDPI ile yeniden açılır.

- **Ayarlar > Bilgisayar açılınca başlat** açıksa ZerionDPI her açılışta hazır olur; Discord'u kendi simgesinden her zamanki gibi açman yeterli.
- **Kapat** düğmesi ZerionDPI ile birlikte Discord'u da kapatır. Roblox'u kapatmaz, ama ZerionDPI kapalıyken yeni oyun açılmayabilir.

| Sayfa | Ne gösterir? |
| --- | --- |
| Durum | Hangi uygulama için çalışacağı, Discord ve Roblox'un bağlantısı, kullanılan yöntem ve son işlem |
| Bağlantı testi | Hangi yöntemin hattında çalıştığı; raporu kopyalayabilirsin |
| Gecikme | Gecikmenin modemden mi, hattan mı, sunucudan mı geldiği ve ne yapabileceğin |
| Günlük | ZerionDPI'ın yaptığı her işlem |
| Ayarlar | Bilgisayar açılınca başlatma, bildirimler, açık tema ve İngilizce |
| Yardım | BENİ OKU, sorun bildirme, sürümler ve lisanslar |

**Güncelleme:** yeni sürüm çıkınca sol altta **Yeni sürümü kur** düğmesi belirir. Bastığında kurulum dosyası GitHub'dan iner, SHA-256 özeti karşılaştırılır ve kurulur; ZerionDPI kaldığı yerden devam eder. Sen basmadan hiçbir şey inmez.

**Ping yüksekse** Gecikme sayfasını aç. Oyun ve ses ZerionDPI'dan geçmediği için ZerionDPI ping'i artırmaz, düşürmez de; sayfa gecikmenin nerede oluştuğunu gösterir.

GoodbyeDPI veya zapret servisi kuruluysa önce onu kaldır; yoksa sürücüsü çalışmaya devam eder.

Sorun bildirirken **Bağlantı testi** sayfasındaki raporu ve **Günlük** sayfasındaki kaydı ekle.

## Bilgisayarda neyi değiştirir?

- Discord'un kendi ayar dosyasına (`%APPDATA%\discord\settings.json`) tek satır ekler: `NEW_UPDATE_ENDPOINT`. Discord'un güncelleyicisi başka bir proxy ayarı tanımaz. ZerionDPI kapanınca satır silinir.
- Açtığı Roblox'a `HTTPS_PROXY` değişkenini verir. Bu yalnızca o Roblox süreci için geçerlidir, Windows'un ortam değişkenlerine yazılmaz.
- Günlüğü, uygulama seçimini ve ayarlarını kendi klasöründe (`%LOCALAPPDATA%\ZerionDPI`) tutar. Kaldırınca klasör silinir.
- "Bilgisayar açılınca başlat" açıksa senin kullanıcına ait bir başlangıç kaydı ekler. Seçeneği kapatınca silinir.

Bunun dışında hiçbir şeye dokunmaz: sürücü, servis, sertifika, DNS, sistem proxy'si ve Windows'un ortam değişkenleri aynı kalır. Bunu [her değişiklikte çalışan test](.github/scripts/windows-test.ps1) denetler.

## Nasıl çalışır?

Engel iki parçalı: servis sağlayıcının DNS'i Discord için engel sayfasının adresini veriyor; doğru adrese gidilse bile bağlantının ilk mesajında (TLS ClientHello) `discord.com` adı görülünce bağlantı kesiliyor. Roblox'ta da aynı yöntem kullanılır.

1. ZerionDPI yalnızca `127.0.0.1` üzerinde dinleyen küçük bir proxy açar ve Discord ve Roblox'u bu proxy ile başlatır. Ayar sadece o süreçlere verilir. Discord'un güncelleme isteklerini de aynı yerden iletir.
2. Discord ve Roblox adreslerini şifreli DNS (DNS over HTTPS) ile çözer.
3. İlk mesajı, sunucu adı ortadan bölünecek şekilde birden fazla TLS kaydına ayırır. Sunucu bunu normal okur, DPI cihazı adı göremez.
4. Yöntem bir sunucuda tutmazsa Discord fark etmeden diğerini dener ve çalışanı hatırlar.

Sertifika kurmaz; mesajlarını, girişini ve diğer şifreli trafiğini okuyamaz. Yalnızca Discord'un herkese açık güncelleme dosyalarını kendisi indirip iletir. [Discord ve Roblox dışındaki adresler](src/hosts.rs) değiştirilmeden geçirilir.

## Bilinen sınırlar

- **Sesli sohbet:** ses UDP ile doğrudan gider, ZerionDPI'dan geçmez. Servis sağlayıcın sesi de engelliyorsa bu sürüm onu açmaz.
- **Roblox:** oyun sunucularına bağlantı UDP ile doğrudan gider. Servis sağlayıcın onu da engelliyorsa bu sürüm açmaz.
- Tarayıcıdaki discord.com ve roblox.com'u açmaz; uygulamalar içindir. Oyunları Roblox uygulamasının içinden aç.
- Açılınca ve 12 saatte bir yeni sürüm olup olmadığını GitHub'a sorar. Kendiliğinden bir şey indirmez veya kurmaz.
- Gecikme sayfası açıkken modemine, 1.1.1.1'e, Discord'a ve Roblox'a bağlantı süresini ölçer. Durum sayfası da açıkken yalnızca seçili uygulamayı ölçer.
- Exe imzalı olmadığı için SmartScreen uyarı verebilir.

## Derleme

```bash
cargo build --release
```

Kurulum dosyası [Inno Setup](https://jrsoftware.org/isinfo.php) ile `installer/ZerionDPI.iss` üzerinden üretilir. GitHub Actions her değişiklikte Windows'ta test edip kurulum dosyasını hazırlar; `v0.4.0` gibi bir etiket gönderilince Release oluşturur.

## Lisans

[MIT](LICENSE). Discord veya Roblox ile bağlantısı yoktur.
