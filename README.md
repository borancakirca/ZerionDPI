# ZerionDPI

Türkiye'de Discord masaüstü uygulamasını açan, **sadece Discord'a dokunan** açık kaynaklı DPI aşım aracı (Windows 10/11).

*Discord-only DPI bypass for Windows. No driver, no admin rights, no system-wide changes.*

> **Durum: erken sürüm.** Motor, Türk Telekom hattında gerçek engele karşı macOS üzerinde test edildi. Windows'ta Discord uygulamasıyla uçtan uca test ve sesli sohbet testi henüz yapılmadı.

## Oyunlara neden etki etmez?

GoodbyeDPI ve zapret, WinDivert adlı bir çekirdek sürücüsüyle bilgisayarın ağ trafiğine girer. ZerionDPI bunu yapmaz:

| | GoodbyeDPI / zapret | ZerionDPI |
| --- | --- | --- |
| Çekirdek sürücüsü | WinDivert | Yok |
| Yönetici izni | Gerekli | Gerekmez |
| Sistem DNS / proxy ayarı | Kuruluma göre değişir | Değişmez |
| Valorant ve diğer oyunların trafiği | Sürücünün bulunduğu ağ yolundan geçer | ZerionDPI'a hiç uğramaz |

## Kullanım

1. `ZerionDPI.exe` dosyasını indir ve Discord yerine onu aç.
2. Bağlantını test eder, çalışan yöntemi seçer ve Discord'u başlatır. Discord zaten açıksa **kapatıp yeniden açar**.
3. Discord açık olduğu sürece pencere açık kalsın (küçültebilirsin). Discord'dan çıkınca kendisi kapanır.

GoodbyeDPI veya zapret servisi kuruluysa önce onu kaldır; yoksa sürücüsü çalışmaya devam eder.

```text
ZerionDPI              Discord'u ZerionDPI ile başlatır
ZerionDPI check        hangi yöntemin çalıştığını gösterir
ZerionDPI serve        yalnızca yerel proxy'yi çalıştırır
ZerionDPI --verbose    her bağlantıyı yazar (sorun bildirirken kullan)
```

## Nasıl çalışır?

Engel iki parçalı: servis sağlayıcının DNS'i Discord için engel sayfasının adresini veriyor; doğru adrese gidilse bile bağlantının ilk mesajında (TLS ClientHello) `discord.com` adı görülünce bağlantı kesiliyor.

1. ZerionDPI yalnızca `127.0.0.1` üzerinde dinleyen küçük bir proxy açar ve Discord'u bu proxy ile başlatır. Ayar sadece o Discord sürecine verilir.
2. Discord adreslerini şifreli DNS (DNS over HTTPS) ile çözer.
3. İlk mesajı, sunucu adı ortadan bölünecek şekilde birden fazla TLS kaydına ayırır. Sunucu bunu normal okur, DPI cihazı adı göremez.
4. Yöntem bir sunucuda tutmazsa Discord fark etmeden diğerini dener ve çalışanı hatırlar.

Sertifika kurmaz ve şifreli trafiği okuyamaz. [Discord dışındaki adresler](src/hosts.rs) değiştirilmeden geçirilir.

## Bilinen sınırlar

- **Sesli sohbet:** ses UDP ile doğrudan gider, ZerionDPI'dan geçmez. Servis sağlayıcın sesi de engelliyorsa bu sürüm onu açmaz.
- Tarayıcıdaki discord.com'u açmaz; masaüstü uygulaması içindir.
- Discord'un içinden başlatılan programlar `HTTPS_PROXY` değişkenini devralır. Oyunları kendi başlatıcısından aç.
- Exe imzalı olmadığı için SmartScreen uyarı verebilir.

## Derleme

```bash
cargo build --release
```

Her değişiklikte GitHub Actions Windows üzerinde test edip `ZerionDPI.exe` üretir. `v0.1.0` gibi bir etiket gönderilince Release oluşturur.

## Lisans

[MIT](LICENSE). Discord ile bağlantısı yoktur.
