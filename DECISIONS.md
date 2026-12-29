# Rozhodnutí

## Fáze 0

### Verze

- `gpui` a `gpui_platform` **=0.3.0** z crates.io (oficiální vydání z `zed-industries/gpui`). `gpui-kit` 1.2.0
  se připíná na stejnou verzi, takže půjde přidat bez druhé kopie `gpui`.
- `gpui_platform` nemá backend Waylandu ve výchozích features, musí se zapnout `wayland`. X11 je vypnuté.
- nixpkgs je připnuté na stejnou revizi v `devenv.yaml` i `flake.nix`; seznam nástrojů a knihoven je společný
  v `nix/deps.nix`. Rust 1.100.1 pochází z nixpkgs, `rust-overlay` není potřeba.

### Build

- Skript pro testy se jmenuje `tests`, ne `test`: vestavěný příkaz shellu `test` by měl přednost.
- Navíc jsou skripty `lint` (fmt + clippy) a `nix-build-gentle` (`--max-jobs 1 --cores 4`).
- Linker je mold s `--thread-count=4`.

### Math

- RaTeX → SVG s obrysy → `resvg` → bitmapa přímo v pixelech displeje. Účaří leží přesně na hranici pixelu.
- RaTeX zapisuje rozměry SVG v `pt`, `usvg` je převádí na px (4/3×). Kód to vrací zpět; hlídá to test účaří.

### Excalidraw

- Soubor se drží jako původní text a vyměňuje se jen blok s daty. Beze změny scény se vrací původní bajty.
- Scéna zůstává obecný JSON (`preserve_order`, `arbitrary_precision`), takže neznámé klíče, pořadí i zápis čísel přežijí.
- `lz-str` 0.2.1 občas zapíše o jedno `=` víc než JavaScriptová knihovna. Zarovnání proto počítáme sami.
- `synthetic-states.*` jsou syntetické kresby vygenerované původní knihovnou `lz-string` 1.5.0, ne skutečné soubory pluginu.

### Základ editoru (doporučení, čeká na schválení)

**Vlastní editor nad primitivy GPUI**, `zorite-editor` jen jako zdroj inspirace nebo jednotlivých částí.

`gpui-editor` ze specifikace se dnes jmenuje `zorite-editor` (0.11.17), je **MIT**, ne GPL, a math už umí. Přesto nesedí:

- závisí na `gpui-pre`, jiném balíčku než `gpui` 0.3.0, takže by vznikly dvě kopie, nebo by byl nutný fork či starší `gpui-kit`,
- inline vzorce svisle centruje v řádku, nesází je na účaří,
- při načtení přepisuje některé zápisy `$$` a uloží je při první úpravě, což porušuje kapitolu 2,
- vstup kurzoru do vzorce předává strukturnímu editoru, kdežto spec chce zdroj s doplňováním,
- undo ukládá kopie celého textu.
