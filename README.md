# ZerionDPI

Türkiye'de Discord masaüstü uygulamasını açan, **sadece Discord'a dokunan** açık kaynaklı DPI aşım aracı (Windows 10/11).

*Discord-only DPI bypass for Windows. No driver, no admin rights, no system-wide changes.*

**[ZerionDPI-Setup.exe indir](https://github.com/borancakirca/ZerionDPI/releases)**

> **Durum: ilk sürüm.** Windows'ta, Türk Telekom hattında gerçek engele karşı denendi: Discord açıldı, mesajlar ve resimler geldi, ses kanalına bağlandı. Valorant açıkken de denendi, sorun çıkmadı. Her değişiklikte, DNS engeli taklit edilen bir makinede gerçek Discord'un açılıp sohbet sunucusuna bağlandığı otomatik test ediliyor. Diğer servis sağlayıcılar henüz denenmedi.

## Oyunlara neden etki etmez?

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

- **Ayarlar > Bilgisayar açılınca başlat** açıksa ZerionDPI her açılışta hazır olur; Discord'u kendi simgesinden her zamanki gibi açman yeterli.
- **Kapat** düğmesi ZerionDPI ile birlikte Discord'u da kapatır.

| Sayfa | Ne gösterir? |
| --- | --- |
| Durum | Discord'un bağlantısı, kullanılan yöntem ve son işlem |
| Bağlantı testi | Hangi yöntemin hattında çalıştığı; raporu kopyalayabilirsin |
| Günlük | ZerionDPI'ın yaptığı her işlem |
| Ayarlar | Bilgisayar açılınca başlatma |
| Yardım | BENİ OKU, sorun bildirme, yeni sürümler ve lisanslar |

GoodbyeDPI veya zapret servisi kuruluysa önce onu kaldır; yoksa sürücüsü çalışmaya devam eder.

Sorun bildirirken **Bağlantı testi** sayfasındaki raporu ve **Günlük** sayfasındaki kaydı ekle.

## Bilgisayarda neyi değiştirir?

- Discord'un kendi ayar dosyasına (`%APPDATA%\discord\settings.json`) tek satır ekler: `NEW_UPDATE_ENDPOINT`. Discord'un güncelleyicisi başka bir proxy ayarı tanımaz. ZerionDPI kapanınca satır silinir.
- "Bilgisayar açılınca başlat" açıksa senin kullanıcına ait bir başlangıç kaydı ekler. Seçeneği kapatınca silinir.

Bunun dışında hiçbir şeye dokunmaz: sürücü, servis, sertifika, DNS, sistem proxy'si ve ortam değişkenleri aynı kalır. Bunu [her değişiklikte çalışan test](.github/scripts/windows-test.ps1) denetler.

## Nasıl çalışır?

Engel iki parçalı: servis sağlayıcının DNS'i Discord için engel sayfasının adresini veriyor; doğru adrese gidilse bile bağlantının ilk mesajında (TLS ClientHello) `discord.com` adı görülünce bağlantı kesiliyor.

1. ZerionDPI yalnızca `127.0.0.1` üzerinde dinleyen küçük bir proxy açar ve Discord'u bu proxy ile başlatır. Ayar sadece o Discord sürecine verilir. Güncelleme isteklerini de aynı yerden Discord'a iletir.
2. Discord adreslerini şifreli DNS (DNS over HTTPS) ile çözer.
3. İlk mesajı, sunucu adı ortadan bölünecek şekilde birden fazla TLS kaydına ayırır. Sunucu bunu normal okur, DPI cihazı adı göremez.
4. Yöntem bir sunucuda tutmazsa Discord fark etmeden diğerini dener ve çalışanı hatırlar.

Sertifika kurmaz; mesajlarını, girişini ve diğer şifreli trafiğini okuyamaz. Yalnızca Discord'un herkese açık güncelleme dosyalarını kendisi indirip iletir. [Discord dışındaki adresler](src/hosts.rs) değiştirilmeden geçirilir.

## Bilinen sınırlar

- **Sesli sohbet:** ses UDP ile doğrudan gider, ZerionDPI'dan geçmez. Servis sağlayıcın sesi de engelliyorsa bu sürüm onu açmaz.
- Tarayıcıdaki discord.com'u açmaz; masaüstü uygulaması içindir.
- Exe imzalı olmadığı için SmartScreen uyarı verebilir.

## Derleme

```bash
cargo build --release
```

Kurulum dosyası [Inno Setup](https://jrsoftware.org/isinfo.php) ile `installer/ZerionDPI.iss` üzerinden üretilir. GitHub Actions her değişiklikte Windows'ta test edip kurulum dosyasını hazırlar; `v0.1.0` gibi bir etiket gönderilince Release oluşturur.

## Lisans

[MIT](LICENSE). Discord ile bağlantısı yoktur.
