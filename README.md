# poe2-pricecheck

Path of Exile 2 için hafif bir fiyat kontrol aracı. Awakened PoE Trade ve
Exiled Exchange 2'nin yaptığı işi yapar, ancak Electron/Chromium kullanmaz.

Rust + egui. Tek native pencere, WebView yok, arka planda sürekli dönen
render yok.

## Durum

- [x] **Faz 0** — depo, veri önbelleği, rate limit ayrıştırıcı, boş pencere
- [x] **Faz 1 (kısmi)** — pano ayrıştırıcı, stat id eşlemesi. Gerçek pano
      örnekleri bekleniyor; ayrıntı aşağıda.
- [ ] Faz 2 — global hotkey, pano yakalama ve geri yükleme
- [ ] Faz 3 — trade API arama/sorgu + rate limit governor
- [ ] Faz 4 — overlay penceresi
- [ ] Faz 5 — performans ölçümü

## Kısıtlar

Bu araç oyunun belleğini okumaz, paket dinlemez, DLL enjekte etmez. Tek veri
kaynağı oyunun kendi kopyalama özelliğidir: Ctrl+Alt+C gönderilir, pano
okunur, eski pano içeriği geri yazılır.

Tek tuşa basış tek oyun aksiyonu üretir. Makro zinciri yoktur.

---

# Windows'ta derleme (birincil yol)

Bu bölüm Windows 10/11 içindir. Sırayla uygula; her adımın çıktısını
kontrol et. Komutlar PowerShell içindir.

## 1. Rust araç zinciri

```powershell
winget install Rustlang.Rustup
```

Kurulumdan sonra **terminali kapat ve yeniden aç** (PATH güncellenir).
Kontrol:

```powershell
rustc --version
cargo --version
```

Beklenen: ikisi de sürüm yazdırır (`rustc 1.7x` veya üstü). `cargo` bulunamazsa
`%USERPROFILE%\.cargo\bin` PATH'te değil demektir; terminali yeniden açmak
genelde çözer.

Varsayılan araç zinciri MSVC olmalı:

```powershell
rustup show
```

`stable-x86_64-pc-windows-msvc` görünmeli. Değilse:

```powershell
rustup default stable-msvc
```

## 2. MSVC linker (zorunlu)

Rust, `link.exe` için Visual Studio Build Tools'a ihtiyaç duyar. Rustup
tek başına bunu getirmez. **Bu adım atlanırsa derleme `linker 'link.exe'
not found` hatası verir.**

```powershell
winget install Microsoft.VisualStudio.2022.BuildTools
```

Kurulum başladığında açılan **Visual Studio Installer** penceresinde
"Desktop development with C++" iş yükünü (workload) seç ve kur. Bu iş yükü
şunları getirir:

- MSVC v143 derleyici ve linker
- Windows 10/11 SDK
- C++ CMake araçları

Kurulum boyutu ~7 GB. Yalnızca bu iş yükü yeterli, tam Visual Studio gerekmez.

Kurulumdan sonra terminali yeniden aç ve kontrol et:

```powershell
where.exe link
```

Bir yol döndürmeli (`...\MSVC\14.4x.x\bin\Hostx64\x64\link.exe`).
Bulunamazsa "x64 Native Tools Command Prompt for VS 2022" içinden derle.

## 3. Depoyu al ve derle

```powershell
git clone https://github.com/Zedit42/poe2-pricecheck
cd poe2-pricecheck
cargo build --release
```

Beklenen son çıktı:

```
Finished `release` profile [optimized] target(s)
```

İlk derleme bağımlılıkları indirdiği için birkaç dakika sürer (egui/eframe).
Sonraki derlemeler saniyeler içinde biter.

`Cargo.lock` commit'lidir; bağımlılık sürümleri sabittir.

## 4. Veri dosyalarını indir

```powershell
.\target\release\poe2-pricecheck.exe data --refresh
```

Beklenen çıktı (boyutlar 2026-12-06 ölçümü):

```
indiriliyor: stats ... tamam (835 KB)
indiriliyor: items ... tamam (182 KB)
indiriliyor: static ... tamam (180 KB)
```

Sonra doğrula:

```powershell
.\target\release\poe2-pricecheck.exe data --status
.\target\release\poe2-pricecheck.exe data --check
```

`data --check` üç dosya için "gecerli json" yazmalı ve sonda
`3 gecerli, 0 sorunlu` demeli.

Önbellek konumu Windows'ta:

```
%LOCALAPPDATA%\poe2pricecheck\poe2-price-check\cache\data\
```

## 5. Boş pencereyi aç (artifact kanıtı)

```powershell
.\target\release\poe2-pricecheck.exe gui
```

420x300 bir pencere açılır, "poe2-pricecheck" ve sürüm numarası görünür.
ESC veya "Kapat" düğmesi ile kapanır.

Pencere açılmıyorsa konsol çıktısını olduğu gibi gönder; hata mesajı
orada yazacak.

## 6. Pano ayrıştırıcıyı dene (Faz 1)

```powershell
.\target\release\poe2-pricecheck.exe parse item.txt
```

veya panodan doğrudan:

```powershell
Get-Clipboard | .\target\release\poe2-pricecheck.exe parse -
```

Her mod satırı için hangi stat id'ye çözüldüğünü yazar; çözülemeyen satır
`ESLESMEDI` olarak görünür.

---

# GitHub Actions (park edildi)

`.github/workflows/build.yml` depoda duruyor: `windows-latest` üzerinde
fmt + clippy + test + release build yapar ve `.exe` dosyasını artifact
olarak yayınlar.

**Şu an çalışmıyor.** GitHub hesabında ödeme kaynaklı bir kilit var; iş
başlamadan reddediliyor:

```
The job was not started because your account is locked due to a billing issue.
```

Kilit açıldığında workflow kendiliğinden çalışır, kod tarafında bir değişiklik
gerekmez. O zamana kadar derleme Windows makinede yapılıyor.

---

# macOS'ta tip kontrolü

Gerçek derleme Windows'ta yapılır. macOS'ta yalnızca sözdizimi ve tip
kontrolü koşulabilir:

```sh
rustup target add x86_64-pc-windows-msvc
cargo check --target x86_64-pc-windows-msvc --no-default-features
```

`--no-default-features` ile TLS kapanır. Sebep: TLS yığını (`ring`) C kodu
içeriyor ve macOS'tan MSVC hedefine derlenmiyor. Tip kontrolü TLS dışındaki
tüm kodu kapsar; TLS'e dokunulmaz.

---

# Komutlar

| komut | ne yapar |
|---|---|
| `data --refresh` | üç veri dosyasını indirir ve önbelleğe yazar |
| `data --status` | önbellek durumu (boyut, tazelik) |
| `data --check` | önbelleği ayrıştırıp doğrular |
| `stats --say` | stats.json sayım raporu |
| `parse <dosya>` / `parse -` | pano metnini ayrıştırır |
| `gui` | boş pencereyi açar |

---

# Faz 1 durumu ve bilinen belirsizlik

**Ölçülmüş olan** (`tests/corpus_kilit.rs`, 7 test):

Canlı `trade2/fetch` yanıtlarından çıkarılmış **89 benzersiz mod satırı**
(2026-12-06). Bu satırların tamamı normalize edilip stats.json'da doğru
stat id'ye çözülüyor: **89/89**.

Bu ölçüm şunları kanıtlar: köşe parantez işaretlemesi temizleniyor,
sayılar `#` yer tutucusuna çevriliyor, `+` işaretli ve işaretsiz iki
varyant deneniyor, `(Local)` sablonları item sınıfına göre önceliklendiriliyor.

**Ölçülmemiş olan:** pano metninin kendi biçimi. Gerçek Ctrl+Alt+C çıktısı
elimizde yok. `src/parser.rs` içindeki blok yapısı ve bölüm başlıkları
(`"Implicit Modifiers:"` gibi) **beklentidir**. Gerçek örnekler geldiğinde:

1. `tests/corpus/panolar/` altına konacak
2. `src/parser.rs` bu veriye göre düzeltilecek
3. Her pano için "kaç mod satırı çözüldü" testi eklenecek

Ölçülmüş tek gerçek sayı: mod satırı çözme oranı **89/89**. Pano ayrıştırma
başarısı henüz ölçülmedi.

## Bilinen açık maddeler

- **`reduced` tersliği yok.** Oyunun `"10% reduced X"` metni, stats.json'da
  `"#% reduced X"` olarak ayrı bir şablon; `"-#% increased X"` diye
  aranmıyor. Ölçüldü: 55 şablonda `reduced` geçiyor, hiçbiri aynı şablonda
  `increased` ile birlikte değil. Bu dönüşüm Faz 1'in kalan işi.
- **Option statları.** stats.json'da 3655 girdi `id` alanında `|` ile seçim
  taşıyor (`explicit.stat_3891355829|1`). Seçim değeri pano metninden değil
  item verisinden gelir; fiyat aramasında bu alan kullanılmıyor.
- **Çok satırlı şablonlar.** 105 şablon `\n` içeriyor. Parser `\n`'i koruyor
  ve tek blok olarak arıyor; ikili kombinasyon (iki ayrı satırı birleştirme)
  henüz yok.
- **Pseudo statlar.** Toplam direnç gibi hesaplanan statlar yok.

---

# Veri kaynakları

| dosya | endpoint | boyut (ölçüldü) |
|---|---|---|
| stats | `/api/trade2/data/stats` | 855 031 B |
| items | `/api/trade2/data/items` | 186 695 B |
| static | `/api/trade2/data/static` | 184 282 B |

Endpoint doğrulaması ve ölçüm kaydı: `docs/API-DOGRULAMA.md`.

## Sert kurallar

- User-Agent uygulama adı ve iletişim bilgisi içerir (GGG'nin istediği
  biçim). `config.example.toml` bunu zorunlu kılar; eksikse araç çalışmaz.
- Rate limit başlıkları (`X-Rate-Limit-Ip`, `X-Rate-Limit-Ip-State`) her
  yanıtta ayrıştırılır ve istekler buna göre throttle edilir.
- Polling yok. Her istek açık bir kullanıcı eyleminden gelir.
- Fetch isteği **en fazla 10 hash** kabul eder. 11 hash gönderildiğinde
  istek kısmen işlenmez, tamamen reddedilir (HTTP 400). `src/fetch.rs`
  bu sınırı sabit tutar ve bolme yapar.
- `config.toml` `.gitignore`'dadır. Depoya yalnızca `config.example.toml`
  girer. POESESSID, çerez, token hiçbir koşulda commit edilmez.

---

# Test

```sh
cargo test
```

- `src/` içinde 43 birim testi: normalizasyon, indeks, ayrıştırıcı,
  rate limit, önbellek, yapılandırma, fetch bölme
- `tests/corpus_kilit.rs` içinde 7 korpus testi: ölçülmüş trade verisi

# Lisans

MIT
