# notes

Nativní editor markdownových poznámek pro Linux a Wayland (Rust + GPUI). Pracuje přímo se složkou
z Obsidianu: živý náhled, vzorce, kalendář a kanban nad úkoly TaskNotes, kresby Excalidraw,
synchronizace přes git a export do PDF.

Zadání je v `SPEC.md`, rozhodnutí v `DECISIONS.md`, měření v `BENCHMARKS.md`.

## Spuštění

```sh
nix run . -- ~/cesta/ke/složce     # bez cesty se otevře poslední složka, poprvé se zeptá
```

Jako vstup systémového flake; balíček přidá i položku do menu:

```nix
inputs.notes.url = "git+file:///cesta/k/tomuto/repozitáři";
environment.systemPackages = [ inputs.notes.packages.x86_64-linux.default ];
```

Je-li otevřená složka v git repozitáři, aplikace její změny **sama commituje a odesílá** (viz Git).

## Vývoj

```sh
devenv shell -- cargo run -- fixtures/vault
devenv shell -- tests              # také: build, check, lint, nix-build-gentle
```

`crates/app` je rozhraní, `core` soubory, odkazy a úkoly, `markdown` náhled, `drawing` kresby,
`sync` git a `export` PDF. Testuj jen na `fixtures/vault`, ne na skutečných poznámkách.

## Zkratky

| Zkratka | Akce | Název v `[keys]` |
|---|---|---|
| Ctrl+P | otevřít poznámku | `quick_open` |
| Ctrl+Shift+F | hledat v poznámkách | `search_notes` |
| Ctrl+Shift+T | strom souborů | `show_files` |
| Ctrl+Shift+L | skrýt nebo zobrazit panel | `toggle_sidebar` |
| Ctrl+N | nová poznámka | `new_note` |
| Ctrl+W | zavřít záložku | `close_tab` |
| Ctrl+Shift+P | připnout nebo odepnout záložku (jde i pravým tlačítkem) | `pin_tab` |
| Ctrl+Tab, Ctrl+Shift+Tab | další, předchozí záložka | `next_tab`, `previous_tab` |
| Ctrl+S | uložit hned (jinak se ukládá samo) | `save` |
| Ctrl+E | živý náhled / čistý zdroj | `toggle_preview` |
| Ctrl+F, F3, Shift+F3 | hledání v poznámce, další, předchozí | `find`, `find_next`, `find_previous` |
| Ctrl+B, Ctrl+I, Ctrl+K | tučné, kurzíva, odkaz | `bold`, `italic`, `insert_link` |
| Tab, Shift+Tab | potvrdit nabídku, další a předchozí místo v šabloně | `indent`, `outdent` |
| Ctrl+Shift+C, Ctrl+Shift+K | kalendář, kanban | `show_calendar`, `show_kanban` |
| Ctrl+Shift+A | nový úkol | `new_task` |
| Ctrl+T | vložit tabulku | `insert_table` |
| Alt+šipky v tabulce | posunout řádek nebo sloupec | `move_row_up`, `move_row_down`, `move_column_left`, `move_column_right` |
| šipky, T, Ctrl+Z v kalendáři | předchozí a další období, dnešek, vrátit změnu | `previous_period`, `next_period`, `today`, `undo_task` |
| Ctrl+Shift+N | nová kresba | `new_drawing` |
| Ctrl+Shift+E | export poznámky do PDF | `export_pdf` |
| V, R, D, O, A, L, T v kresbě | výběr, obdélník, kosočtverec, elipsa, šipka, čára, text | `tool_select`, `tool_rectangle`, `tool_diamond`, `tool_ellipse`, `tool_arrow`, `tool_line`, `tool_text` |
| Ctrl+D, G, F v kresbě | duplikovat, mřížka, zobrazit vše | `duplicate`, `toggle_grid`, `zoom_fit` |
| Ctrl+šipka nahoru/dolů, s Shiftem | vrstva výš/níž, úplně nahoru/dolů | `forward`, `backward`, `to_front`, `to_back` |
| Ctrl+Shift+S | synchronizovat hned, při ruční synchronizaci napsat zprávu commitu | `sync_now` |
| Ctrl+Shift+G | změny v gitu | `show_git` |
| Ctrl+Shift+O | otevřít jinou složku | `open_folder` |
| F2, Delete ve stromu | přejmenovat, přesunout do koše | `rename`, `trash` |
| Ctrl+, | nastavení | `show_settings` |
| Ctrl+Q | konec | `quit` |

Všechny akce jsou v nastavení na kartě Zkratky, tam jde každou změnit.

Velikost textu poznámek mění Ctrl a kolečko myši.

## Tabulky

Tabulka se upravuje rovnou ve vykreslených buňkách. Tab a Shift+Tab chodí po buňkách, Enter o řádek níž a na konci přidá
nový, na prázdném posledním řádku tabulku ukončí. Zarovnání, přidávání, mazání a přesouvání řádků a sloupců je v panelu
pod stromem souborů, který se ukáže, když je v tabulce kurzor. Zdrojový text tabulky ukáže Ctrl+E.

## Víc složek a synchronizace

Jinou složku otevře její název dole ve stromu nebo Ctrl+Shift+O. Každá si pamatuje své záložky a to, jestli se
synchronizuje sama. Na to se aplikace zeptá, když složku v gitovém repozitáři otevře poprvé, a dokud nedostane odpověď,
nic neodesílá. Přepínač je i ve spodní liště. Při ruční synchronizaci aplikace sama necommituje, nestahuje ani
neodesílá. Ctrl+Shift+S nebo ikona mraku otevře panel Git, kde napíšeš zprávu a Enter všechno commitne a odešle. Bez
zprávy má commit datum a čas. Commitují se jen změny v otevřené složce, push ale odešle i dřívější neodeslané commity
celé větve.

Panel Git ukazuje soubory změněné od posledního commitu (A nový, M upravený, D smazaný). Klik nebo šipky nahoru a dolů
otevřou jejich změny na místě poznámky, Esc je zavře.

Barvu složky a ikonu složky nebo souboru nastavíš pravým tlačítkem ve stromu.

## Kresby

Soubory `.excalidraw.md` z Obsidianu se otevírají v záložce jako poznámky, `![[kresba.excalidraw]]`
ukáže v poznámce náhled a klik kresbu otevře. Dvojklik na tvar píše text dovnitř. Konec šipky se
u tvaru přichytí, s Ctrl ne. Kolečko posouvá, Ctrl+kolečko mění měřítko, prostřední tlačítko
posouvá plátno, Shift drží směr nebo poměr stran. Vybranou čáru nebo šipku ohneš tažením za tečku uprostřed
úseku, se Shiftem do pravého úhlu; dvojklik na bod nebo jeho narovnání ho odebere. Tlačítko s křivkou přepíná
ostré a zaoblené ohyby. Obrázky, rámy a volná kresba zůstávají v souboru
beze změny, ale nejdou tu upravovat.

## Export do PDF

Ctrl+Shift+E se zeptá na soubor, formát, okraje, velikost písma, čísla stránek a nadpis; volby si pamatuje.
Výchozí složka je `~/Downloads`. Co se nepodaří zobrazit, má v PDF zástupný text a je v seznamu na konci.

## Git

Je-li složka v git repozitáři, aplikace její změny sama commituje a odesílá. Stav je vpravo dole, kliknutí ukáže log.
Nikdy nedělá force push ani neřeší konflikty; při kolizi se zastaví a řekne to. Vypne se přes `enabled = false`.

## Konfigurace

Nejčastější volby jsou v nastavení (Ctrl+, nebo ozubené kolo vpravo dole) a platí hned. Ukládají se do
`~/.config/notes/config.toml`, kde se změní jen dotčené řádky. Všechno je nepovinné:

```toml
vault = "/home/ja/poznamky"
font_family = "Inter"
ui_font_family = "JetBrains Mono"
code_font_family = "JetBrains Mono"
font_size = 16.0
autosave_ms = 1000

terminal = "foot"                    # jinak $TERMINAL a obvyklé programy

attachments = "_graphics/Attachment"  # "./obrazky" = podsložka vedle poznámky
tasks = "_todo/tasks"                # složka pro nové úkoly
drawings = "_graphics/Excalidraw"      # složka pro nové kresby

[math]
scale = 100                           # velikost vzorců v procentech
menu = true                          # nabídka příkazů ve vzorcích
auto_brackets = true                 # párové závorky, _{} ^{} a znaky kolem vybraného textu

[style]                              # vše jde nastavit i v Nastavení → Styl
background = "#191724"               # pozadí poznámek
sidebar = "#1f1d2e"                  # strom souborů a lišty
bold = "#f6c177"
italic = "#9ccfd8"
h1_size = 160                        # v procentech textu, h1 až h6
h1_color = "#eb6f92"

[math.snippets]                      # vlastní zkratky, • je místo pro kurzor
dd = "\\frac{\\mathrm{d}•}{\\mathrm{d}x}"

[sync]
enabled = true                       # pro složky bez vlastní volby
delay_s = 60                         # commit a push po poslední změně
max_delay_s = 600                    # nejdéle při nepřetržité práci

[auto_sync]                          # zapisuje přepínač ve spodní liště
"/home/já/web/content" = false

[keys]
quick_open = "ctrl-o"
```
