# Měření

ThinkPad T480, release build z `nix build`, syntetický vault s 5 000 poznámkami (31 MB na disku) a poznámkou
o 5 000 řádcích. Aplikace běžela v samostatném headless sway, okno 1100 × 760, měřítko 1.

`NOTES_TIMING=1` vypisuje časy na stderr. Odezva je čas od zpracování vstupu v editoru do konce vykreslení
snímku v aplikaci. Nezahrnuje doručení klávesy, práci GPU, compositor ani displej.

## Fáze 1 (2026-12-29)

| Metrika | Cíl | Naměřeno |
|---|---|---|
| Start: první snímek, teplá cache (9 běhů) | < 500 ms | 159–326 ms, medián 286 ms |
| Start: načtený strom, teplá cache (9 běhů) | < 500 ms | 174–357 ms, medián 310 ms |
| Start: úplně první spuštění po buildu (1 běh) | – | 669 ms, strom 695 ms |
| Psaní uprostřed 5 000 řádků (2 × 66 vstupů) | < 16 ms | medián 1,5–2,4 ms, p95 2,5–3,1 ms, nejhůř 5,0 ms |
| CPU v klidu (2 × 10 s) | ~0 % | pod rozlišením měření (10 ms za 10 s) |
| RAM po startu (RSS / PSS) | – | 86 / 52 MB |
| RAM s otevřenou dlouhou poznámkou | – | 89 / 54 MB |
| RAM po hledání s 5 000 výsledky | – | 94 / 59 MB |

### Po přibalení písem a ikon (2026-12-29, c86f879)

| Metrika | Naměřeno |
|---|---|
| První snímek, teplá cache (5 běhů) | 149–187 ms |
| Psaní uprostřed 5 000 řádků (66 vstupů) | medián 1,5 ms, p95 2,0 ms, nejhůř 3,6 ms |
| RAM (RSS / PSS) po startu, s dlouhou poznámkou, po hledání | 87 / 51, 90 / 54, 96 / 60 MB |

## Fáze 2 (2026-12-29, e7c886a)

Stejný postup, vault není git repozitář.

| Metrika | Cíl | Naměřeno |
|---|---|---|
| První snímek, teplá cache (5 běhů) | < 500 ms | 158–316 ms |
| Psaní uprostřed 5 000 řádků (66 vstupů) | < 16 ms | medián 2,7 ms, p95 4,2 ms, nejhůř 5,8 ms |
| CPU v klidu (10 s) | ~0 % | 0,1 % (jeden 10ms dílek) |
| RAM (RSS / PSS) po startu, s dlouhou poznámkou, po hledání | – | 88 / 52, 91 / 55, 96 / 59 MB |
| Zavření s commitem a pushem na místní remote | – | 162 ms |
| Zavření se zaseknutým pushem | limit 5 s | 5,05 s |

## Fáze 3 (2026-12-29, 73e6360)

Stejný postup, živý náhled zapnutý.

| Metrika | Cíl | Naměřeno |
|---|---|---|
| První snímek, teplá cache (5 běhů) | < 500 ms | 155–170 ms |
| Načtený strom, teplá cache (5 běhů) | < 500 ms | 194–211 ms |
| Psaní uprostřed 5 000 řádků (66 vstupů) | < 16 ms | medián 3,1 ms, p95 4,8 ms, nejhůř 7,3 ms |
| Nabídka ve vzorci (vývojový build, 1 běh) | < 50 ms | nejhůř 18,2 ms |
| CPU v klidu (10 s) | ~0 % | pod rozlišením měření |
| RAM (RSS / PSS) po startu, s dlouhou poznámkou, po hledání | – | 95 / 61, 97 / 63, 112 / 78 MB |

## Fáze 4 (2026-12-29, 94e1089)

Stejný postup. První snímek tentokrát kolísal u všech starších buildů mezi 140 a 310 ms podle stavu
stroje, takže rozdíl proti fázi 3 není z aplikace. Pozdější strom ano: čekal na načtení úkolů.
Opraveno ve fázi 5.

| Metrika | Cíl | Naměřeno |
|---|---|---|
| První snímek, teplá cache (5 běhů) | < 500 ms | 284–294 ms |
| Načtený strom, teplá cache (5 běhů) | < 500 ms | 520–1022 ms |
| Psaní uprostřed 5 000 řádků (66 vstupů) | < 16 ms | medián 3,1 ms, p95 3,8 ms, nejhůř 6,1 ms |
| CPU v klidu (10 s) | ~0 % | pod rozlišením měření |
| RAM (RSS / PSS) po startu, s dlouhou poznámkou, po hledání | – | 99 / 69, 101 / 71, 117 / 88 MB |

## Fáze 5 (2026-12-29, fd2d56a)

Stejný postup. Strom už nečeká na úkoly, přibude 18–69 ms po prvním snímku. Kreslení RAM nezvedlo.

| Metrika | Cíl | Naměřeno |
|---|---|---|
| První snímek, teplá cache (5 běhů) | < 500 ms | 160–300 ms |
| Načtený strom, teplá cache (5 běhů) | < 500 ms | 179–361 ms |
| Psaní uprostřed 5 000 řádků (67 vstupů) | < 16 ms | medián 3,1 ms, p95 3,9 ms, nejhůř 4,6 ms |
| CPU v klidu (10 s) | ~0 % | pod rozlišením měření |
| RAM (RSS / PSS) po startu, s dlouhou poznámkou, po hledání | – | 99 / 69, 101 / 71, 117 / 87 MB |

## Fáze 6 (2026-12-29, 2733a85)

Stejný postup. Typst a jeho data přidaly asi 6 MB RAM. Export běží na pozadí.

| Metrika | Cíl | Naměřeno |
|---|---|---|
| První snímek, teplá cache (5 běhů) | < 500 ms | 150–181 ms |
| Načtený strom, teplá cache (5 běhů) | < 500 ms | 189–232 ms |
| Psaní uprostřed 5 000 řádků (67 vstupů) | < 16 ms | medián 3,1 ms, p95 4,4 ms, nejhůř 6,0 ms |
| CPU v klidu (10 s) | ~0 % | pod rozlišením měření |
| RAM (RSS / PSS) po startu, s dlouhou poznámkou, po hledání | – | 105 / 75, 106 / 77, 123 / 94 MB |
| Export `fixtures/export` (5 stránek), od potvrzení po soubor | – | 0,6 s |
| RAM (RSS) po exportu | – | 150 MB |

## Fáze 7 (2026-12-29, 298e5bf)

Stejný postup. Start vychází podle stavu počítače buď kolem 150 ms, nebo kolem 300 ms; střídavé měření
s balíčkem fáze 6 (3 × 5 běhů každý) dalo u obou stejné dvě skupiny.

| Metrika | Cíl | Naměřeno |
|---|---|---|
| První snímek, teplá cache (20 běhů) | < 500 ms | 155–312 ms |
| Načtený strom, teplá cache (20 běhů) | < 500 ms | 173–388 ms |
| Psaní uprostřed 5 000 řádků (66 vstupů) | < 16 ms | medián 1,8 ms, p95 2,5 ms, nejhůř 3,9 ms |
| CPU v klidu (10 s) | ~0 % | pod rozlišením měření |
| RAM (RSS / PSS) po startu, s dlouhou poznámkou, po hledání | – | 116 / 86, 117 / 88, 132 / 102 MB |
| Export `fixtures/export` (5 stránek) | – | 0,3 s |
| RAM (RSS) po exportu | – | 158 MB |

## Po připomínkách (2026-12-29, 713883c)

Stejný postup, balíček z `nix build`.

| Metrika | Cíl | Naměřeno |
|---|---|---|
| První snímek, teplá cache (10 běhů) | < 500 ms | 156–314 ms |
| Načtený strom, teplá cache (10 běhů) | < 500 ms | 200–388 ms |
| Psaní uprostřed 5 000 řádků (66 vstupů) | < 16 ms | medián 1,9 ms, p95 3,4 ms, nejhůř 6,1 ms |
| CPU v klidu (10 s) | ~0 % | pod rozlišením měření |
| RAM (RSS / PSS) po startu, s dlouhou poznámkou, po hledání | – | 105 / 71, 106 / 72, 122 / 88 MB |

## Po druhých připomínkách (2026-12-29, 5583be5)

Stejný postup, balíček z `nix build`, starty 5 běhů.

| Metrika | Cíl | Naměřeno |
|---|---|---|
| První snímek, teplá cache | < 500 ms | 169–186 ms |
| Načtený strom, teplá cache | < 500 ms | 193–229 ms |
| Psaní uprostřed 5 000 řádků (66 vstupů) | < 16 ms | medián 3,4 ms, p95 4,2 ms, nejhůř 5,2 ms |
| CPU v klidu (10 s) | ~0 % | pod rozlišením měření |
| RAM (RSS / PSS) po startu, s dlouhou poznámkou, po hledání | – | 112 / 77, 113 / 78, 129 / 94 MB |

## Víc složek (2026-12-30, ea728e0)

Stejný postup, balíček z `nix build`, starty 5 běhů.

| Metrika | Cíl | Naměřeno |
|---|---|---|
| První snímek, teplá cache | < 500 ms | 298–324 ms |
| Načtený strom, teplá cache | < 500 ms | 332–396 ms |
| Psaní uprostřed 5 000 řádků (66 vstupů) | < 16 ms | medián 3,5 ms, p95 4,5 ms, nejhůř 5,3 ms |
| CPU v klidu (10 s) | ~0 % | pod rozlišením měření |
| RAM (RSS / PSS) po startu, s dlouhou poznámkou, po hledání | – | 106 / 70, 108 / 71, 123 / 86 MB |

Pomalejší start než u 5583be5 není změnou v kódu: při střídavém spouštění obou verzí (po 6 bězích) byl první snímek
144–320 ms u staré a 147–309 ms u nové.

## Tabulky a lišta s ikonami (2026-12-30, 32913c1)

Stejný postup, balíček z `nix build`, starty 5 běhů.

| Metrika | Cíl | Naměřeno |
|---|---|---|
| První snímek, teplá cache | < 500 ms | 144–294 ms |
| Načtený strom, teplá cache | < 500 ms | 182–364 ms |
| Psaní uprostřed 5 000 řádků (66 vstupů) | < 16 ms | medián 3,2 ms, p95 3,7 ms, nejhůř 4,3 ms |
| Psaní v buňce tabulky s 500 řádky (31 vstupů) | < 16 ms | medián 6,6 ms, p95 13,7 ms, nejhůř 14,8 ms |
| CPU v klidu (10 s) | ~0 % | pod rozlišením měření |
| RAM (RSS / PSS) po startu, s dlouhou poznámkou, po hledání | – | 114 / 77, 115 / 78, 127 / 90 MB |

## Panel Git (2026-12-30, 4966054)

Stejný postup, balíček z `nix build`, starty 5 běhů.

| Metrika | Cíl | Naměřeno |
|---|---|---|
| První snímek, teplá cache | < 500 ms | 307–332 ms |
| Načtený strom, teplá cache | < 500 ms | 360–400 ms |
| Psaní uprostřed 5 000 řádků (66 vstupů) | < 16 ms | medián 2,0 ms, p95 3,6 ms, nejhůř 6,8 ms |
| CPU v klidu (10 s) | ~0 % | pod rozlišením měření |
| RAM (RSS / PSS) po startu, s dlouhou poznámkou, po hledání | – | 118 / 89, 119 / 90, 125 / 95 MB |
