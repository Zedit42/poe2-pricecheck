# poe2-pricecheck

Path of Exile 2 icin hafif bir fiyat kontrol araci. Awakened PoE Trade ve
Exiled Exchange 2'nin yaptigi isi yapar, ancak Electron/Chromium kullanmaz.

Rust + egui. Tek native pencere, WebView yok.

## Durum

Faz 0 tamamlandi: depo, CI, Windows artifact dongusu, trade2 veri dosyalarinin
indirilip onbellege alinmasi.

Fazlar:
- [x] Faz 0: depo, CI, veri onbellegi
- [ ] Faz 1: pano ayristirici (mod listesi + stat id)
- [ ] Faz 2: global hotkey, pano yakalama ve geri yukleme
- [ ] Faz 3: trade API arama/sorgu + rate limit governor
- [ ] Faz 4: overlay penceresi
- [ ] Faz 5: performans olcumu

## Kisitlar

Bu arac oyunun bellegini okumaz, paket dinlemez, DLL enjekte etmez. Tek veri
kaynagi oyunun kendi kopyalama ozelligidir: Ctrl+Alt+C gonderilir, pano okunur,
eski pano icerigi geri yazilir.

## Derleme

Windows hedefi macOS'ta derlenemez. Gercek derleme GitHub Actions
`windows-latest` uzerinde yapilir ve `.exe` artifact olarak yayinlanir.
Yerelde yalnizca tip kontrolu yapilir:

```
rustup target add x86_64-pc-windows-msvc
cargo check --target x86_64-pc-windows-msvc
```

## Kullanim

```
cargo run -- data --status     # onbellek durumu
cargo run -- data --refresh    # uc veri dosyasini indir ve onbellekle
```

Onbellek konumu isletim sistemine gore `directories` ile belirlenir.

## Lisans

MIT
