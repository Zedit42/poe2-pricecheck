# trade2 endpoint dogrulamasi

Bu belge tahmin degil, olcum kaydidir. Tarih: 2026-12-05.
Tum istekler `User-Agent: poe2-pricecheck-dev/0.1 (contact: <adres>)` ile atildi.

## Ozet tablo

| Endpoint | Yontem | HTTP | Boyut | Not |
|---|---|---|---|---|
| `/api/trade2/data/stats` | GET | 200 | 855 031 B | 10 kategori |
| `/api/trade2/data/items` | GET | 200 | 186 695 B | 10 kategori |
| `/api/trade2/data/static` | GET | 200 | 184 282 B | 15 kategori |
| `/api/trade2/data/leagues` | GET | 200 | 382 B | PoE2 ligleri |
| `/api/trade2/search/poe2/{lig}` | POST | 200 | 6 841 B | query id + hash listesi |
| `/api/trade2/fetch/{hash,...}?query={id}` | GET | 200 | 24 102 B | 10 sonuc |

## Veri dosyalari

`data/*` yanitlari `{"result": [<kategori>, ...]}` seklinde. Her kategori:

```json
{ "id": "explicit", "label": "Explicit", "entries": [ { "id": "...", "text": "...", "type": "..." } ] }
```

Kategori sayilari (olculdu):

```
stats : pseudo 36, explicit 3108, implicit 182, fractured 1264, crafted 1081,
        enchant 1001, rune 595, desecrated 755, sanctum 164, skill 131
items : accessory 153, armour 1552, currency 617, flask 48, gem 905,
        jewel 24, map 63, weapon 521, sanctum 13, wombgift 5
static: 15 kategori
```

Not: `items` girdilerinde `name` alani YOK, yalnizca `type` var. Yani
"Gold Amulet" bir base type; unique isimleri bu dosyadan gelmez.
`stats` girdilerinde `text` alani `#` yer tutucusu iceriyor, ornek:
`"# to maximum Life"`, id `explicit.stat_3299347043`.

## Arama

```
POST /api/trade2/search/poe2/Standard
Content-Type: application/json
Origin: https://www.pathofexile.com
Referer: https://www.pathofexile.com/trade2/search/poe2/Standard

{"query":{"status":{"option":"online"},"type":"Gold Amulet"},"sort":{"price":"asc"}}
```

Yanit: `{"id":"H4sIA...","complexity":3,"result":[<hash>,...],"total":834}`.

`type` alani base type ile eslesir. `name` ile unique aranir. Ilk denemede
`name` ve `type` ikisine de `Goldrim` verildiginde `400 Unknown item base type`
alindi; `Goldrim` bir base type degil.

## Fetch

```
GET /api/trade2/fetch/{h1,h2,...,h10}?query={id}
```

Yanit `{"result":[{"id":...,"listing":{...},"item":{...}}]}`.

- 10 hash: 200, 24 102 B, 10 sonuc.
- 11 hash: **400 `{"error":{"code":2,"message":"Invalid query"}}`**.
  Yani 10 sinirini asmak istegi tamamen reddettirir, kismen islenmez.

`listing.price` ornegi: `{"type":"~b/o","amount":1,"currency":"exalted"}`.
`item.explicitMods` artik **nesne** dizisi:

```json
{"description": "+177 to [Accuracy|Accuracy] Rating",
 "domain": "explicit",
 "hash": "stat.explicit.stat_803737631",
 "mods": [{"name":"Steady","tier":"P3","level":48,"magnitudes":[{"min":"168","max":"236"}]}]}
```

Bu, eski PoE1 formatindan farkli: duz string degil, icinde `hash` var.
Faz 1 parser'i bu yapiyi hedeflemeli.

## Rate limit basliklari (olculdu)

Arama yaniti:

```
X-Rate-Limit-Policy: trade-search-request-limit
X-Rate-Limit-Rules: Ip
X-Rate-Limit-Ip: 5:10:60,15:60:300,30:300:1800,600:21600:3600
X-Rate-Limit-Ip-State: 1:10:0,2:60:0,2:300:0,220:21600:0
```

Fetch yaniti:

```
X-Rate-Limit-Ip: 12:4:10,16:12:300,50:300:300,1000:21600:1800
X-Rate-Limit-Ip-State: 1:4:0,1:12:0,1:300:0,243:21600:0
```

Bicim `max:window:penalty`. Arama ve fetch **ayri politikalara** sahip.
Kurallar ile durum ayni sirada; `src/ratelimit.rs` bu eslesmeyi uyguluyor.

Dikkat: arama sonrasi `...:21600:0` satirinda kullanim 220, arama sonrasi 1.
Yani 21600 saniyelik kova tum trade isteklerini ortak sayiyor.

## Dogrulanmayanlar

- Currency exchange endpoint'i bu turda denenmedi.
- poe.ninja PoE2 economy verisi cagrilmadi.
- Arama `complexity` alaninin anlami (3 goruldu) dogrulanmadi.

## stats.json sekli (Faz 0 keşfi, 6 Aralık)

Dosya: `/api/trade2/data/stats`, 855 031 bayt, HTTP 200.

```
root
└── result : dizi, 10 kategori
    └── { id, label, entries[] }
        └── { id, text, type }        <- her entry tam olarak bu 3 anahtar
```

Kategori dağılımı:

| kategori | label | adet |
|---|---|---|
| pseudo | Pseudo | 36 |
| explicit | Explicit | 3108 |
| implicit | Implicit | 182 |
| fractured | Fractured | 1264 |
| crafted | Crafted | 1081 |
| enchant | Enchant | 1001 |
| rune | Augment | 595 |
| desecrated | Desecrated | 755 |
| sanctum | Sanctum | 164 |
| skill | Skill | 131 |
| **toplam** | | **8317** |

### Faz 1 icin kritik dort bulgu

1. **Option mekanizmasi `text` alaninda degil, `id` alaninda.**
   3655 entry option tutuyor ve hepsinde ayirici `id` icinde:
   `explicit.stat_2954116742|11184`. `text` alani ayni kalir
   ("Allocates Zarokh's Gift"). Yani secim yapmak icin `id`'nin `|`
   sagindaki degeri almak gerekir. 3655 entry 15 benzersiz temel id'ye
   dayaniyor; en kalabalki `stat_2954116742` 875 entry ile.

2. **`(Local)` yalnizca 40 entry'de var.** Dagitim: explicit 8, fractured 8,
   desecrated 8, augment 6, crafted 5, enchant 4, implicit 1. Yani local/global
   ayrimi stats dosyasindan tek basina cozulemez; item class'i da isin icine
   girmeli. 40 sayi, 8317 icinde cok kucuk bir azinlik.

3. **Cok satirli template 105 tane.** Bunlar `\n` iceriyor; tek satir
   lookup'i tutmaz, once ikili kombinasyon denenmeli.

4. **Ayni satirda 2+ `#` olan 95 template.** Ornek:
   `Adds # to # Physical Damage to Attacks`. Parser tek deger degil deger
   listesi beklemeli.

Ayrica: `#` hic icermeyen 4126 sabit entry var (ornek:
"Monsters are Armoured"). Bunlar icin deger cikarimi yapilmaz, yalnizca
varlik eslesmesi aranir.
