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
