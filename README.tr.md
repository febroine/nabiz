# Nabiz: Windows 11 görev çubuğunda CPU, GPU sıcaklığı ve ağ hızı

[English](README.md) · **Türkçe**

**CPU sıcaklığı, ekran kartı (GPU) sıcaklığı, SSD sıcaklığı**, CPU / GPU / RAM kullanımı ve
**canlı internet hızı** Windows 11 görev çubuğunda, ortalanmış simgelerin solundaki boş köşede.
Yerel bir Rust programı: ~13 MB bellek, pratikte %0 işlemci; Electron yok, .NET yok, telemetri yok.
TrafficMonitor, NetSpeedMonitor ya da HWiNFO ile sistem tepsisi kurulumuna hafif bir alternatif.

![Windows 11 görev çubuğunda Nabiz: CPU 70°, GPU 43°, RAM, SSD 33° ve ağ hızı](docs/strip.png)

Adı *nabız* kelimesinden geliyor; her klavyede yazılabilsin diye ı yerine i ile yazılıyor.

## Neden?

- **Hafif:** ~500 KB'lık tek bir Rust programı. Ölçülen yük: 16 iş parçacıklı bir işlemcide tüm CPU'nun
  yaklaşık %0,01'i, ~13 MB özel bellek. Yalnızca görünen sayı değişince yeniden çizer, ekran kapanınca
  ölçümü durdurur ve Windows'a kendini "verimli mod" (EcoQoS) olarak bildirir.
- **Windows'a yakışan görünüm:** Saat ve tarihle aynı ritimde iki satır, Segoe UI Variable, açık/koyu
  temaya göre renkler. Sıcaklık 80°'yi geçince turuncu, 90°'yi geçince kırmızı (SSD'de 65° / 75°).
- **Üç görünüm:** İki satır + doluluk çubuğu (varsayılan), sade metin, mikro grafikler. Sağ tık → Görünüm.
- **Üzerine gelince ayrıntı kartı:** Son iki dakikanın grafikleri, işlemci ve ekran kartı adı, video
  belleği, bellek miktarı, SSD modeli. Kart, görev çubuğundaki şeritle aynı genişlikte.
- **Türkçe ve İngilizce:** Windows'un görüntüleme dilini izler; sağ tık → Dil ile değiştirilebilir.
- **Temiz kaldırma:** Sağ tık → Kaldır… otomatik başlatmayı, zamanlanmış görevi, Program Files
  kopyasını ve ayarları siler.

## Kullanım

`nabiz.exe`'yi çalıştır. Sol tık Görev Yöneticisi'ni açar, sağ tık ayarları.

### CPU sıcaklığı

Windows'ta işlemci sıcaklığı yalnızca çekirdek sürücüsüyle okunabilir. Nabiz bunun için
[PawnIO](https://pawnio.eu)'yu kullanır (LibreHardwareMonitor ve FanControl'ün de kullandığı imzalı, açık
kaynak sürücü).

İlk açılışta Nabiz **bir kez** yönetici izni ister (tek UAC onayı), sonra:

1. PawnIO kurulu değilse winget'in resmi paketinden kurar,
2. kendini `Program Files\Nabiz` klasörüne kopyalar (sıradan programların değiştiremediği bir klasör),
3. bu kopyayı soru sormadan yönetici olarak başlatan bir zamanlanmış görev oluşturur,
4. "Windows ile başlat"ı açar.

Bundan sonra Nabiz hiçbir şey sormadan açılır. UAC'yi reddedersen aynı sürüm için bir daha sormaz,
CPU sıcaklığı olmadan çalışır.

Desteklenen işlemciler: Intel Core (MSR üzerinden), AMD Ryzen / Zen ailesi (SMN üzerinden).

### Ekran kartı

Yalnızca Windows'un kendi arayüzleri kullanılır; marka fark etmez, ek kütüphane yüklenmez:

- **Hangi kart:** DXGI (en çok ayrılmış belleği olan donanım kartı).
- **Sıcaklık:** D3DKMT kart performans verisi, sürücü bildiriyorsa (WDDM 2.4+).
- **Kullanım ve video belleği:** Windows'un GPU performans sayaçları, Görev Yöneticisi gibi hesaplanır
  (en meşgul motor).

### SSD sıcaklığı

Windows'un kurulu olduğu diskin SMART / sağlık kaydından (NVMe) ya da diğer disklerde Windows'un genel
sıcaklık sorgusundan okunur. Sürücü ya da yönetici izni gerekmez. Diskin güç tasarrufu durumlarını
bozmamak için 10 saniyede bir okunur.

## Derleme

```
cargo build --release
```

Rust kararlı sürüm; `x86_64-pc-windows-gnu` ya da `-msvc` hedefleriyle derlenir.

Hata ayıklama için `NABIZ_LOG=1` ortam değişkeniyle başlatırsan `%TEMP%\nabiz.log` dosyasına yazar.

## Bilinen eksikler

- Dikey görev çubuğu ve ikincil monitörlerdeki görev çubukları henüz desteklenmiyor.
- Simgeler sola yaslıysa şerit bildirim alanının soluna geçer.

## Lisans

MIT, bkz. [LICENSE](LICENSE). Gömülü PawnIO modülleri LGPL-2.1, bkz. [THIRD_PARTY.md](THIRD_PARTY.md).
