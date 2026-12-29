# notes

Nativní editor markdownových poznámek (Rust + GPUI, Wayland). Zadání je v `SPEC.md`, rozhodnutí v
`DECISIONS.md`, měření v `BENCHMARKS.md`.

```sh
nix run . -- ~/cesta/ke/složce     # release
devenv shell -- cargo run -- fixtures/vault
devenv shell -- tests              # také: build, check, lint, nix-build-gentle
```

## Zkratky

| Zkratka | Akce | Název v `[keys]` |
|---|---|---|
| Ctrl+P | otevřít poznámku | `quick_open` |
| Ctrl+Shift+F | hledat v poznámkách | `search_notes` |
| Ctrl+Shift+T | strom souborů | `show_files` |
| Ctrl+Shift+L | skrýt nebo zobrazit panel | `toggle_sidebar` |
| Ctrl+N | nová poznámka | `new_note` |
| Ctrl+W | zavřít záložku | `close_tab` |
| Ctrl+Tab, Ctrl+Shift+Tab | další, předchozí záložka | `next_tab`, `previous_tab` |
| Ctrl+S | uložit hned (jinak se ukládá samo) | `save` |
| Ctrl+E | živý náhled / čistý zdroj | `toggle_preview` |
| Ctrl+F, F3, Shift+F3 | hledání v poznámce, další, předchozí | `find`, `find_next`, `find_previous` |
| Ctrl+B, Ctrl+I, Ctrl+K | tučné, kurzíva, odkaz | `bold`, `italic`, `insert_link` |
| Tab, Shift+Tab | potvrdit nabídku, další a předchozí místo v šabloně | `indent`, `outdent` |
| Ctrl+Shift+C, Ctrl+Shift+K | kalendář, kanban | `show_calendar`, `show_kanban` |
| šipky, T, Ctrl+Z v kalendáři | předchozí a další období, dnešek, vrátit změnu | `previous_period`, `next_period`, `today`, `undo_task` |
| Ctrl+Shift+S | synchronizovat hned | `sync_now` |
| F2, Delete ve stromu | přejmenovat, přesunout do koše | `rename`, `trash` |
| Ctrl+Q | konec | `quit` |

Názvy ostatních akcí jsou v `crates/app/src/keymap.rs`.

Barvu složky a ikonu složky nebo souboru nastavíš pravým tlačítkem ve stromu.

## Git

Je-li složka v git repozitáři, aplikace její změny sama commituje a odesílá. Stav je vpravo dole, kliknutí ukáže log.
Nikdy nedělá force push ani neřeší konflikty; při kolizi se zastaví a řekne to. Vypne se přes `enabled = false`.

## Konfigurace

`~/.config/notes/config.toml`, všechno je nepovinné:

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

[math]
menu = true                          # nabídka příkazů ve vzorcích
auto_brackets = true                 # párové závorky a _{} ^{}

[math.snippets]                      # vlastní zkratky, • je místo pro kurzor
dd = "\\frac{\\mathrm{d}•}{\\mathrm{d}x}"

[sync]
enabled = true
delay_s = 60                         # commit a push po poslední změně
max_delay_s = 600                    # nejdéle při nepřetržité práci

[keys]
quick_open = "ctrl-o"
```
