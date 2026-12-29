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
| F2, Delete ve stromu | přejmenovat, přesunout do koše | `rename`, `trash` |
| Ctrl+Q | konec | `quit` |

Názvy ostatních akcí jsou v `crates/app/src/keymap.rs`.

Barvu složky a ikonu složky nebo souboru nastavíš pravým tlačítkem ve stromu.

## Konfigurace

`~/.config/notes/config.toml`, všechno je nepovinné:

```toml
vault = "/home/ja/poznamky"
font_family = "Inter"
ui_font_family = "JetBrains Mono"
code_font_family = "JetBrains Mono"
font_size = 16.0
autosave_ms = 1000

[keys]
quick_open = "ctrl-o"
```
