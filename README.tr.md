<div align="center">

# Nabiz

**Windows 11 görev çubuğunda yaşayan hafif bir sistem izleyici.**<br>
CPU, ekran kartı ve SSD sıcaklığı · CPU / GPU / RAM kullanımı · canlı internet hızı

[![Son sürüm](https://img.shields.io/github/v/release/febroine/nabiz?label=s%C3%BCr%C3%BCm&color=4FD1C5)](https://github.com/febroine/nabiz/releases/latest)
[![İndirme](https://img.shields.io/github/downloads/febroine/nabiz/total?label=indirme&color=4FD1C5)](https://github.com/febroine/nabiz/releases)
[![Windows 11](https://img.shields.io/badge/Windows-11-0078D4?logo=windows11&logoColor=white)](#gereksinimler)
[![Rust](https://img.shields.io/badge/Rust%20ile-yaz%C4%B1ld%C4%B1-B7410E?logo=rust&logoColor=white)](#kaynaktan-derleme)
[![Lisans: MIT](https://img.shields.io/github/license/febroine/nabiz?label=lisans&color=555)](LICENSE)

[English](README.md) · **Türkçe**

<a href="https://github.com/febroine/nabiz/releases/latest/download/nabiz.exe"><img alt="nabiz.exe'yi indir" src="https://img.shields.io/badge/%C4%B0ndir-nabiz.exe-2EA043?style=for-the-badge&logo=github&logoColor=white"></a>

<sub>Tek dosya, ~540 KB · kurulum gerektirmez · ~13 MB bellek · pratikte %0 işlemci</sub>

<br>

<img src="docs/card-tr.png" alt="Windows 11 görev çubuğunda Nabiz ve açık ayrıntı kartı: işlemci, ekran kartı, depolama, bellek ve ağ" width="360">

</div>

<br>

Nabiz, bilgisayarının nabzını görev çubuğunda ortalanmış simgelerin solundaki boş köşeye yerleştirir:
hep gözünün önünde ama hiç ayağına dolanmadan. Yerel bir Rust programı; Electron yok, .NET yok, arka
plan hizmeti yok, telemetri yok. TrafficMonitor, NetSpeedMonitor ya da HWiNFO ile sistem tepsisi
kurulumuna hafif bir alternatif.

> Adı *nabız* kelimesinden geliyor; her klavyede yazılabilsin diye ı yerine i ile yazılıyor.

## İçindekiler

- [Öne çıkanlar](#öne-çıkanlar)
- [Başlarken](#başlarken)
- [Görünümler](#görünümler)
- [Neyi ölçüyor?](#neyi-ölçüyor)
- [Ayarlar](#ayarlar)
- [Sık sorulanlar](#sık-sorulanlar)
- [Kaldırma](#kaldırma)
- [Kaynaktan derleme](#kaynaktan-derleme)

## Öne çıkanlar

- 🪶 **Gerçekten hafif**<br>Ölçülen yük: 16 iş parçacıklı bir işlemcide yaklaşık %0,01 CPU ve ~13 MB özel bellek. Yalnızca görünen bir sayı değişince yeniden çizer; ekran kapalıyken ya da tam ekran bir uygulama açıkken bekler ve kendini Windows'a verimli mod (EcoQoS) olarak bildirir.
- 🌡️ **Sıcaklıklar dahil**<br>İşlemci (Intel ve AMD Ryzen), ekran kartı (her marka) ve NVMe SSD sıcaklığı. Değerler ısındıkça önce turuncuya, sonra kırmızıya döner.
- 🎨 **Windows'un parçası gibi**<br>Segoe UI Variable, saatle aynı iki satırlık ritim, açık/koyu temaya uyan renkler ve seçilebilen üç görünüm.
- 🔎 **Üzerine gelince ayrıntı kartı**<br>Son 60 ölçümün grafikleri, işlemci ve ekran kartı modeli, video belleği, GB cinsinden bellek, SSD modeli.
- 🌍 **Türkçe ve İngilizce**<br>Windows'un diline uyar; menüden istediğin zaman değiştirebilirsin.
- 🧹 **Geride iz bırakmaz**<br>Menüdeki *Kaldır…* otomatik başlatmayı, zamanlanmış görevi, kurulu kopyayı ve ayarları siler.

## Başlarken

### Gereksinimler

- Windows 11 (x64); görev çubuğu altta ve simgeleri ortalanmış olmalı
- CPU sıcaklığı için: Intel Core ya da AMD Ryzen (Zen) işlemci ve yönetici yetkisi olan bir hesap

### İlk çalıştırma

1. **[`nabiz.exe`'yi indir](https://github.com/febroine/nabiz/releases/latest/download/nabiz.exe)** ve çalıştır.
   Kurulum gerekmez; şerit hemen görev çubuğunda belirir.
2. Program henüz kod imzalı olmadığı için Windows **"Windows bilgisayarınızı korudu"** uyarısı
   gösterebilir. **Ek bilgi → Yine de çalıştır**'a tıkla. İstersen önce dosyanın SHA-256 değerini
   sürüm sayfasındakiyle karşılaştırabilirsin.
3. Ardından Nabiz **CPU sıcaklığını** kurmayı önerir. Kabul edip tek bir yönetici onayı (UAC) verirsen:
   - kendini sıradan programların değiştiremediği `C:\Program Files\Nabiz` klasörüne kopyalar,
   - yüklü değilse imzalı, açık kaynak [PawnIO](https://pawnio.eu) sürücüsünü kurar,
   - Nabiz'i **bir daha sormadan** yönetici olarak başlatan bir zamanlanmış görev ekler,
   - *Windows ile başlat*'ı açar (menüden kapatabilirsin).

   **Hayır** dersen Nabiz CPU sıcaklığı olmadan çalışmaya devam eder; sonra menüden etkinleştirebilirsin.

**Fare:** şeridin üzerine gel → ayrıntı kartı · sol tık → Görev Yöneticisi · sağ tık → menü.

## Görünümler

Sağ tık → **Görünüm**.

| İki satır + çubuk (varsayılan) | Sade metin | Mikro grafikler |
|:---:|:---:|:---:|
| <img src="docs/style-tworow.png" alt="Seviye çubuklu iki satır" width="270"> | <img src="docs/style-plain.png" alt="Sade metin" width="270"> | <img src="docs/style-graphs.png" alt="Mikro grafikler" width="270"> |
| Üstte değer, altta etiket ve sıcaklık, solda ince bir seviye çubuğu | En sıkışık hâli: her ölçüm tek satır | Her değerin arkasında küçük bir grafik |

## Neyi ölçüyor?

| Ölçüm | Kaynak | Yönetici? |
|---|---|:---:|
| CPU kullanımı | Windows sistem süreleri | Hayır |
| CPU sıcaklığı | [PawnIO](https://pawnio.eu) sürücüsü: Intel MSR, AMD SMN (Ryzen / Zen) | Evet, bir kez kurulur |
| GPU kullanımı ve video belleği | Windows'un GPU performans sayaçları, Görev Yöneticisi'yle aynı hesap | Hayır |
| GPU sıcaklığı | D3DKMT bağdaştırıcı verisi, sürücü bildiriyorsa (WDDM 2.4+) | Hayır |
| Bellek | Windows bellek durumu | Hayır |
| SSD sıcaklığı | Windows'un kurulu olduğu sürücünün NVMe sağlık kaydı; diğer diskler için genel depolama sorgusu | Hayır |
| İnternet hızı | Fiziksel ağ bağdaştırıcılarının bayt sayaçları (VPN ve sanal bağdaştırıcılar sayılmaz) | Hayır |

Sıcaklık renkleri: CPU ve GPU 80 °C'de turuncu, 90 °C'de kırmızı; SSD 65 °C ve 75 °C'de.

## Ayarlar

Hepsi sağ tık menüsünde; `HKCU\Software\Nabiz` altında saklanır:

- **Görünüm**: iki satır + çubuk, sade metin, mikro grafikler
- **Göster**: işlemci, ekran kartı, bellek, SSD sıcaklığı, ağ hızı
- **Güncelleme aralığı**: 1, 2 ya da 5 saniye
- **CPU sıcaklığını göster** / **CPU sıcaklığını etkinleştir…**
- **Windows ile başlat**
- **Tüm ekranlarda göster**: şeridi diğer ekranların görev çubuklarına da ekler (başlangıçta kapalı); birden çok şerit varken Nabiz tam ekran uygulamalarda da güncellemeyi sürdürür
- **Dil**: otomatik, Türkçe, English

## Sık sorulanlar

<details>
<summary><b>CPU sıcaklığı neden yönetici yetkisi ve sürücü istiyor?</b></summary>
<br>
Windows'ta CPU sıcaklığı için herkese açık bir arayüz yok. Sensör yazmaçları yalnızca çekirdek
modundan okunabildiği için bütün izleme programları (HWiNFO, LibreHardwareMonitor, FanControl…) bir
sürücü kullanır. Nabiz, yalnızca küçük imzalı modülleri çalıştıran imzalı, açık kaynak PawnIO
sürücüsünü kullanır; Nabiz'in içinde biri Intel, biri AMD için iki modül vardır ve Nabiz sadece onların
izin verdiğini yapabilir. Sürücüyü açmak yönetici yetkisi gerektirdiğinden, ilk kurulumdan sonra bir
zamanlanmış görev Nabiz'i onay sormadan yönetici olarak başlatır.
</details>

<details>
<summary><b>PawnIO indirmesi güvenli mi?</b></summary>
<br>
Kurulum, resmî yükleyiciyi PawnIO'nun GitHub sürümlerinden HTTPS ile yalnızca yöneticilerin
yazabildiği <code>Program Files\Nabiz</code> klasörüne indirir ve SHA-256 değeri kaynak kodda sabitlenen
değerle eşleşmezse çalıştırmaz. Adres ve özet değeri <a href="THIRD_PARTY.md">THIRD_PARTY.md</a> dosyasında.
</details>

<details>
<summary><b>Şerit görünmüyor ya da başka bir yerde.</b></summary>
<br>
Nabiz, ortalanmış simgelerin solundaki boşluğu kullanır. Çok sayıda uygulama açıksa ya da simgeler
sola hizalıysa bildirim alanının yanına geçer. Diğer ekranlar için menüden <b>Tüm ekranlarda
göster</b>'i aç; Windows'un görev çubuğunu o ekranda da göstermesi gerekir (Ayarlar → Kişiselleştirme →
Görev çubuğu → Görev çubuğu davranışları). Dikey görev çubukları henüz desteklenmiyor. İki tarafta da yer yoksa şerit, uygulama düğmelerinin üstünü kapatmak
yerine uygulamalar kapanana kadar gizlenir. Nabiz çalışırken <code>nabiz.exe</code>'yi yeniden
çalıştırmak menüsünü fare imlecinin yanında açar; ayarlara her zaman ulaşabilirsin.
</details>

<details>
<summary><b>GPU ya da SSD sıcaklığı görünmüyor.</b></summary>
<br>
GPU sıcaklığı yalnızca ekran kartı sürücüsü Windows'a bildiriyorsa görünür (güncel NVIDIA, AMD ve
Intel sürücülerinin çoğu bildirir). SSD sıcaklığı Windows'un kurulu olduğu sürücüden okunur; bazı USB
kutuları ve RAID denetleyicileri bu bilgiyi iletmez. Okunamayan seçenekler menüde soluk görünür.
</details>

<details>
<summary><b>Nasıl güncellerim?</b></summary>
<br>
Yeni <code>nabiz.exe</code>'yi indirip çalıştır. Çalışan kopyanın yerine geçer; CPU sıcaklığı kuruluysa
kurulu kopyayı güncellemeyi önerir (tek bir yönetici onayı).
</details>

<details>
<summary><b>Bir şey ters gidiyor. Nasıl kayıt alırım?</b></summary>
<br>
<code>NABIZ_LOG=1</code> ortam değişkenini ayarlayıp Nabiz'i başlat; <code>%TEMP%\nabiz.log</code>
dosyasına yazar. Bu dosyayı bir <a href="https://github.com/febroine/nabiz/issues">GitHub issue</a>'ya ekleyebilirsin.
</details>

## Kaldırma

Sağ tık → **Kaldır…**. Otomatik başlatma kaydını, zamanlanmış görevi, `Program Files\Nabiz` kopyasını
ve ayarları siler, sonra Nabiz'i kapatır. Ardından indirdiğin `nabiz.exe`'yi de silebilirsin.

PawnIO, başka programların da kullanabileceği ayrı bir programdır. Başka bir şey kullanmıyorsa
**Ayarlar → Uygulamalar → Yüklü uygulamalar**'dan kaldırabilirsin.

## Kaynaktan derleme

```sh
cargo build --release
```

Kararlı Rust, `x86_64-pc-windows-msvc` ya da `x86_64-pc-windows-gnu`. Program
`target/release/nabiz.exe` olarak çıkar. Testler: `cargo test --release`.

## Lisans

MIT, bkz. [LICENSE](LICENSE). Gömülü PawnIO modülleri LGPL-2.1, bkz. [THIRD_PARTY.md](THIRD_PARTY.md).
