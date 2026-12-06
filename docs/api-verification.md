# trade2 endpoint verification

This document is a record of measurements, not estimates. Date: 2026-12-05.
Every request was sent with `User-Agent: poe2-pricecheck-dev/0.1 (contact: <address>)`.

## Summary table

| Endpoint | Method | HTTP | Size | Note |
|---|---|---|---|---|
| `/api/trade2/data/stats` | GET | 200 | 855 031 B | 10 categories |
| `/api/trade2/data/items` | GET | 200 | 186 695 B | 10 categories |
| `/api/trade2/data/static` | GET | 200 | 184 282 B | 15 categories |
| `/api/trade2/data/leagues` | GET | 200 | 382 B | PoE2 leagues |
| `/api/trade2/search/poe2/{league}` | POST | 200 | 6 841 B | query id plus hash list |
| `/api/trade2/fetch/{hash,...}?query={id}` | GET | 200 | 24 102 B | 10 results |

## Data files

The `data/*` responses have the shape `{"result": [<category>, ...]}`. Each category:

```json
{ "id": "explicit", "label": "Explicit", "entries": [ { "id": "...", "text": "...", "type": "..." } ] }
```

Category counts (measured):

```
stats : pseudo 36, explicit 3108, implicit 182, fractured 1264, crafted 1081,
        enchant 1001, rune 595, desecrated 755, sanctum 164, skill 131
items : accessory 153, armour 1552, currency 617, flask 48, gem 905,
        jewel 24, map 63, weapon 521, sanctum 13, wombgift 5
static: 15 categories
```

Note: entries in `items` have NO `name` field, only `type`. So "Gold Amulet" is a
base type; unique item names do not come from this file. Entries in `stats`
carry a `#` placeholder in `text`, for example `"# to maximum Life"` with id
`explicit.stat_3299347043`.

## Search

```
POST /api/trade2/search/poe2/Standard
Content-Type: application/json
Origin: https://www.pathofexile.com
Referer: https://www.pathofexile.com/trade2/search/poe2/Standard

{"query":{"status":{"option":"online"},"type":"Gold Amulet"},"sort":{"price":"asc"}}
```

Response: `{"id":"H4sIA...","complexity":3,"result":[<hash>,...],"total":834}`.

The `type` field matches a base type. `name` is used to search for uniques. On the
first attempt, passing `Goldrim` to both `name` and `type` returned
`400 Unknown item base type`; `Goldrim` is not a base type.

## Fetch

```
GET /api/trade2/fetch/{h1,h2,...,h10}?query={id}
```

Response: `{"result":[{"id":...,"listing":{...},"item":{...}}]}`.

- 10 hashes: 200, 24 102 B, 10 results.
- 11 hashes: **400 `{"error":{"code":2,"message":"Invalid query"}}`**.
  Exceeding the limit of 10 therefore rejects the whole request; it is not
  partially served.

Sample `listing.price`: `{"type":"~b/o","amount":1,"currency":"exalted"}`.
`item.explicitMods` is now an **array of objects**:

```json
{"description": "+177 to [Accuracy|Accuracy] Rating",
 "domain": "explicit",
 "hash": "stat.explicit.stat_803737631",
 "mods": [{"name":"Steady","tier":"P3","level":48,"magnitudes":[{"min":"168","max":"236"}]}]}
```

This differs from the old PoE1 format: not a plain string, and it carries a
`hash`. The Phase 1 parser must target this shape.

## Rate limit headers (measured)

Search response:

```
X-Rate-Limit-Policy: trade-search-request-limit
X-Rate-Limit-Rules: Ip
X-Rate-Limit-Ip: 5:10:60,15:60:300,30:300:1800,600:21600:3600
X-Rate-Limit-Ip-State: 1:10:0,2:60:0,2:300:0,220:21600:0
```

Fetch response:

```
X-Rate-Limit-Ip: 12:4:10,16:12:300,50:300:300,1000:21600:1800
X-Rate-Limit-Ip-State: 1:4:0,1:12:0,1:300:0,243:21600:0
```

Format is `max:window:penalty`. Search and fetch have **separate policies**.
Rules and state arrive in the same order; `src/ratelimit.rs` applies that
pairing.

Careful: after one search the `...:21600:0` row shows 220 uses. The 21600 second
bucket counts all trade requests together.

## What the request must carry (measured 2026-12-07)

Three things were found by running the CLI end to end, not by reading the API:

**1. A stat-only query returns nothing.** Without `type`, a perfectly valid
stat filter answers `200` with `total: 0`. The base type is not optional for a
useful price check:

```
{"query":{"status":{"option":"online"},"stats":[{"type":"and","filters":[
  {"id":"explicit.stat_3032590688","value":{"min":18,"max":18}}]}]}}
                                                        -> 200, total 0

same query plus "type":"Expert Dualstring Bow"           -> 200, total 36
```

**2. `sort` is a sibling of `query`, not a field inside it.**

```
{"query":{"status":...,"sort":{"price":"asc"}}}          -> 400 Invalid query
{"query":{"status":...},"sort":{"price":"asc"}}          -> 200
```

**3. A two-value stat is filtered on the midpoint.** Ten listings returned for
`min=max=18` on `Adds # to # Physical Damage to Attacks` all had a different
lower end (10-15), a different upper end (21-26) and the same midpoint (18.0).
See `docs/ui-spec.md` §5. This was measured on one stat id; a second two-value
shape has not been tested.

## 429 (measured 2026-12-07)

A `429` response carries **no** `X-Rate-Limit-*` headers. It carries only:

```
retry-after: 509
```

The body is `{"error":{"code":3,"message":"Rate limit exceeded"}}`. A client
that only reads the rate limit headers learns nothing from a 429 and will be
refused again immediately; `Retry-After` must be honoured on its own. Measured
directly: twelve searches in one burst produced twelve identical 429s before
this was handled.

The penalty is not a property of the request being refused. A full window
(`used == max`, `active penalty 0`) needs no sleep; the window drains by itself.

## Not verified

- The currency exchange endpoint was not tried this round.
- The poe.ninja PoE2 economy data was not called.
- The meaning of the `complexity` field in a search response (3 was observed) is
  not verified.

## stats.json shape (Phase 0 discovery, 6 December)

File: `/api/trade2/data/stats`, 855 031 bytes, HTTP 200.

```
root
└── result : array, 10 categories
    └── { id, label, entries[] }
        └── { id, text, type }        <- every entry has exactly these 3 keys
```

Category distribution:

| category | label | count |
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
| **total** | | **8317** |

### Four findings that matter for Phase 1

1. **The option mechanism lives in the `id` field, not in `text`.**
   3655 entries carry an option and all of them use `|` inside `id`:
   `explicit.stat_2954116742|11184`. The `text` field stays the same
   ("Allocates Zarokh's Gift"). To make a choice you read the value to the right
   of `|`. Those 3655 entries rest on 15 unique base ids; the largest,
   `stat_2954116742`, accounts for 875 entries.

2. **Only 40 entries are marked `(Local)`.** Distribution: explicit 8,
   fractured 8, desecrated 8, augment 6, crafted 5, enchant 4, implicit 1.
   The local/global distinction cannot be resolved from the stats file alone;
   the item class has to enter the picture. 40 out of 8317 is a very small
   minority.

3. **105 multiline templates.** They contain `\n`; a single-line lookup will
   not hold, and pairwise combination has to be tried first.

4. **95 templates carry 2+ `#` on the same line.** Example:
   `Adds # to # Physical Damage to Attacks`. The parser must expect a list of
   values, not a single value.

Also: 4126 entries contain no `#` at all (for example "Monsters are Armoured").
No value extraction applies to those; only presence matching is meaningful.

## Search filter placement (measured, 2026-12-06)

Two attempts were made, both against real responses:

| sent | result |
|---|---|
| `{"query":{"rarity":"rare","type":"Gold Amulet"}}` | **400** `Unknown or invalid top-level filter: rarity` |
| `{"query":{"type":"Gold Amulet","filters":{"type_filters":{"filters":{"rarity":{"option":"rare"}}}}}}` | **200** `total 816` |

So `rarity` is not a top-level field; it lives under
`filters.type_filters.filters.rarity.option` and its value is a **choice**
(`{"option":"rare"}`), not a plain string. An empty `filters: {}`,
`{"type_filters":{}}` or `{"type_filters":{"filters":{}}}` all return **200**:
the filter blocks are optional.

The rarity option is **case insensitive**, measured on 2026-12-07:

```
{"type":"Linen Belt", rarity option "Rare"}   -> 200, total 101
{"type":"Linen Belt", rarity option "rare"}   -> 200, total 101
```

The client sends the capitalised form (`Rare`); both are accepted.

`"Expert Dualstring Bow"` -> **400** `Unknown item base type`. That base type
does not exist in PoE2; the base type list must come from `data/items` and must
not be typed by hand.

## Unique search shape (measured)

```
{"query":{"status":{"option":"online"},"name":"Goldrim"}}   -> 200, total 23
```

The `name` field matches a unique item name. The returned item:

```
name     = "Goldrim"
typeLine = "Goldrim"
baseType = "Felt Cap"
rarity   = "Unique"
frameTypeId = "Unique"
```

So **unique names are not in `trade2/data/items`** (that file lists base types
only), yet search works through the `name` field. No separate unique list is
needed; the tool uses the `name` line the user copied from the item.

For a magic item `name` is empty and `typeLine` reads "Glowing Gold Amulet of
Reprieve" with `baseType` "Gold Amulet". For a rare item both `name` and
`typeLine` are populated, but `baseType` is always the real base.

## Mod description format (measured, 105 mod lines)

Of the 105 mod lines collected from live `fetch` responses:

- **90 contain brackets**: `+74 to [Accuracy|Accuracy] Rating`
- **64 contain `|`**: `[ItemRarity|Rarity of Items]`
- In `[X|Y]` the **right side is the displayed text**, the left side is an
  internal key. Comparisons use the right side.
- `[X]` form (`[Armour]`, `[Evasion]`) has a single part; use X directly.
- Numbers arrive signed: `+74`, `-10`, `12%`.
- The `hash` field reads `stat.explicit.stat_803737631` while a stats.json id
  reads `explicit.stat_803737631`. The `stat.` prefix has to be dropped.

### Match measurement

89 of the 105 lines are unique. All 89 resolve to the correct id in stats.json
with the following normalization (**89/89**):

1. Bracket cleanup: `[A|B]` -> `B`, `[A]` -> `A`
2. Replace numbers with `#`, **two variants**: signed (`+30%` -> `+#%`) and
   unsigned (`+30%` -> `#%`)
3. stats.json contains both `+#% ...` and `# ...`: 276 templates start with `+`,
   **0 templates start with `-`**
4. The `(Local)` suffix: 40 templates end with `" (Local)"`. The global form of
   the same text also exists. The distinction comes from the item class.

### Why the (Local) distinction is mandatory

The same line can resolve to two different ids:

```
+43 to Evasion Rating          -> explicit.stat_2144192055  (global)
+43 to Evasion Rating (Local)  -> explicit.stat_53045048    (local, armour/weapon)
```

The correct id on a `Felt Cap` (armour) is **53045048**. Measured: 9 of the 89
corpus lines only produce the correct result with the `(Local)` suffix.

`trade2/data/items` provides the base type to category mapping:
`Felt Cap` -> armour, `Crude Bow` -> weapon, `Gold Amulet` -> accessory,
`Waystone (Tier 1)` -> map. The clipboard text gives the base type, never the
category.

## Fetch hash limit (measured)

| hash count | HTTP | result |
|---|---|---|
| 10 | 200 | 10 results |
| 11 | **400** | `{"error":{"code":2,"message":"Invalid query"}}` |

With 11 hashes the request is **not partially served, it is rejected as a
whole**. `src/fetch.rs` keeps that limit as a constant (`MAX_HASHES = 10`) and
splits; one test proves no chunk exceeds the limit, another proves no URL is
built for 11 hashes.

## Clipboard format

The nine real samples in `tests/corpus/clipboard/` confirmed three things that
the trade API documentation does not state:

1. Modifiers are preceded by a brace header line carrying the source and the
   tier, e.g. `{ Desecrated Prefix Modifier "Lady's" (Tier: 5) }`. There is no
   section heading like PoE1's `Implicit Modifiers:`.
2. The rolled value is followed by the tier range in parentheses:
   `144(135-154)% increased Physical Damage`. Four shapes were observed,
   including a decimal lower bound: `29(23.1-29) Life Regeneration per second`.
3. Rune mods carry no header; the marker is a trailing `(rune)` suffix. Mods
   whose text is a name rather than a value end with `- Unscalable Value`.

Per-sample counts (mod lines extracted, resolved, and not filterable) are
tabulated in the corpus test: `tests/clipboard_corpus.rs`.

---

## `(Local)` templates: the exact list

Measured on `trade2/data/stats` (2026-12-07). `(Local)` marks a template that
refers to the item's own base defence rather than to a global modifier. There
are **40 such entries across 7 categories**, and they cover only **six
families**:

```
# to maximum Energy Shield      explicit, fractured, rune, desecrated
# to Evasion Rating              explicit, fractured, rune, desecrated
#% increased Evasion Rating     explicit, fractured, crafted, enchant, desecrated
# to Armour                      explicit, fractured, rune, desecrated
#% increased Armour              explicit, fractured, crafted, enchant, desecrated
# to Accuracy Rating             explicit, fractured, crafted, rune, desecrated
#% increased Attack Speed        explicit, fractured, crafted, enchant, rune, desecrated
#% increased Block chance       explicit, fractured, crafted, enchant, rune, desecrated
Culling Strike                  implicit (constant, no value)
```

That is eight templates once `Culling Strike` is included, repeated across the
categories that can roll them.

**Consequence, and a corrected assumption:** `#% increased Physical Damage`
has **no** `(Local)` form. On the corpus crossbow, `144% increased Physical
Damage` resolves to the global id `explicit.stat_1509134228`. The distinction
between a weapon's flat physical damage and a ring's is not local versus
global; it is the `to Attacks` suffix:

```
Adds # to # Physical Damage          explicit.stat_1940865751
Adds # to # Physical Damage to Attacks   explicit.stat_3032590688
```

So a `(Local)` lookup is only ever relevant for armour, evasion, energy shield,
accuracy, attack speed and block. Everything else is global regardless of item
class.

## Local versus global, measured

```
Starkonja's Head (helmet):  153% increased Evasion Rating
  -> #% increased Evasion Rating (Local)   explicit.stat_124859000
Golem Bond (belt):          20% increased Evasion Rating
  -> #% increased Evasion Rating           explicit.stat_2106365538
```

Same text, different class, different id. Pinned by
`tests/clipboard_corpus.rs::same_text_different_class_gives_different_ids`.
