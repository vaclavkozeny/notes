# SPEC: nativní poznámková aplikace (Rust + GPUI)

Pracovní název: `notes` (přejmenuj na jednom místě, v `Cargo.toml` a konstantě `APP_NAME`).

## 1. Zadání

Postav desktopovou aplikaci na markdown poznámky, která mi nahradí Obsidian. Je to osobní nástroj pro jednoho uživatele. Žádný Electron, webview ani JavaScript runtime.

- **Stack:** Rust (stable, pokud GPUI nevyžaduje jinak) + GPUI.
- **Platforma:** Linux, Wayland. NixOS na ThinkPadu T480 (integrovaná grafika Intel), tiling compositor MangoWM. macOS a Windows neřeš.
- **Data:** složka s `.md` soubory (vault). Soubory na disku jsou jediný zdroj pravdy. Index a cache musí jít kdykoli smazat a znovu vytvořit.
- **Kompatibilita:** stejný vault musí jít souběžně otevřít v Obsidianu, včetně kreseb z pluginu Excalidraw.

### Jak pracovat

1. Postupuj po fázích z kapitoly 6. Po každé fázi se zastav, napiš, co funguje a co ne, a počkej na můj souhlas.
2. API knihoven ověřuj v jejich aktuální dokumentaci a zdrojácích, ne po paměti. GPUI se mění rychle.
3. Verze připni přesně a commitni `Cargo.lock`. V projektu smí být jen jedna verze `gpui`.
4. Když narazíš na rozhodnutí, které spec neřeší a které se později těžko mění, zeptej se. Drobnosti rozhodni sám a zapiš do `DECISIONS.md`.
5. **Vyvíjej a testuj jen na testovacím vaultu ve `fixtures/vault`, nikdy na mém skutečném.** Testy gitu dělej proti dočasnému lokálnímu bare repozitáři.
6. Kód, identifikátory a komentáře anglicky, UI česky.

### Rozložení mého vaultu

```
obsidian/                    # vault root: tuhle složku otevírá Obsidian
├── .obsidian/  .space/  .makemd/  .trash/
├── token.txt                # citlivé, nikdy nečti
└── git/                     # work root: git repozitář a vše, s čím aplikace pracuje
    ├── .git/  .gitignore  README.md
    ├── Home/  TUL/          # poznámky
    ├── _graphics/
    │   ├── Attachment/      # vložené obrázky
    │   └── Excalidraw/      # kresby
    └── _todo/
        ├── tasks/           # úkoly (TaskNotes), např. "VSU - bonus.md"
        └── agenda.base  kanban.base  tasks.base
```

- Rozlišuj dva kořeny. **Work root** (`obsidian/git`) je složka, kterou uživatel v aplikaci otevře: strom, index, hledání, zápis i sync se týkají jen jí. **Vault root** (`obsidian`) je nejbližší nadřazená složka s `.obsidian`; není-li žádná, je shodný s work rootem.
- Vault root slouží jen k vyhodnocení cest v odkazech, protože Obsidian je píše vůči němu, např. `[[git/TUL/Poznámka]]`. Nově vkládané odkazy piš jako nejkratší jednoznačný název. Musí-li obsahovat cestu, piš ji vůči vault rootu, aby fungovala i v Obsidianu.
- Mimo work root nic nečti ani nezapisuj, kromě zjištění, že `.obsidian` existuje.

- Cesty k přílohám, kresbám a úkolům jsou nastavitelné, výchozí hodnoty odpovídají tomuto rozložení. Jsou relativní k work rootu. Když neexistují, zeptej se v aplikaci, než je vytvoříš.
- Soubory `.base` ukaž ve stromu, ale neotvírej je a nikdy neměň. Nahrazuje je kalendář a kanban.
- Názvy souborů obsahují mezery, diakritiku a tečky. `fixtures/vault` odpovídá work rootu; pro testy odkazů přidej i variantu s nadřazenou složkou a `.obsidian`.

## 2. Neporušitelná pravidla pro data

- Zapisuj atomicky: dočasný soubor ve stejné složce, fsync, rename.
- Soubor, který uživatel nezměnil, nikdy nepřepisuj. Otevření a zavření poznámky nesmí změnit ani bajt.
- Při úpravě frontmatteru měň jen dotčené klíče. Pořadí, komentáře, neznámé klíče a konce řádků zachovej.
- Změní-li soubor jiný program a buffer je čistý, tiše ho načti znovu. Má-li buffer neuložené změny, ukaž lištu s volbou „načíst z disku / nechat moje“ a do rozhodnutí neukládej.
- Mazání z UI přesouvá do systémového koše.
- Přejmenování nebo přesun souboru opraví odkazy, které na něj vedou. Před zápisem ukaž počet dotčených souborů.

## 3. Funkce

### 3.1 Strom souborů

- Levý panel: rozbalovací složky, vytvoření, přejmenování, smazání, přesun přetažením.
- Sleduje změny na disku. Ignoruje `.git`, `.obsidian` a skryté soubory.
- Rychlé otevření souboru (fuzzy, Ctrl+P).
- **Fulltext (Ctrl+Shift+F)** nad knihovnami ripgrepu (`ignore`, `grep-searcher`, `grep-regex`), ne nad vlastním indexem. Respektuje `.gitignore`, prohledává `.md`; u kreseb jen sekci `## Text Elements`, ne data kresby.
  - Výsledky přibývají průběžně při psaní, nový dotaz zruší předchozí. Seskup je podle souboru s okolním řádkem, klik nebo Enter otevře přesné místo.
  - Přepínače: velikost písmen (výchozí smart case), celé slovo, regex, ignorovat diakritiku (výchozí zapnuto, `ukol` najde `úkol`; vyřeš rozšířením písmen dotazu na třídy znaků).
  - U otevřených poznámek hledej v aktuálním bufferu, i když ještě není uložený.
- Záložky otevřených souborů.

### 3.2 Markdown

CommonMark + GFM (tabulky, checkboxy, přeškrtnutí) a z Obsidianu:

- wikilinky `[[Poznámka]]`, `[[Poznámka|text]]`, `[[Poznámka#Nadpis]]`,
- embedy `![[obrázek.png]]`, `![[obrázek.png|400]]`, `![[kresba.excalidraw]]`,
- callouts (viz níže), tagy `#tag`, YAML frontmatter,
- bloky kódu se zvýrazněním syntaxe.

**Callouts** jako v Obsidianu, všechny typy včetně aliasů, každý s ikonou a barvou:

| Typ | Aliasy | Barva |
|---|---|---|
| `note` | | modrá |
| `abstract` | `summary`, `tldr` | tyrkysová |
| `info` | | modrá |
| `todo` | | modrá |
| `tip` | `hint`, `important` | tyrkysová |
| `success` | `check`, `done` | zelená |
| `question` | `help`, `faq` | oranžová |
| `warning` | `caution`, `attention` | oranžová |
| `failure` | `fail`, `missing` | červená |
| `danger` | `error` | červená |
| `bug` | | červená |
| `example` | | fialová |
| `quote` | `cite` | šedá |

- Vlastní nadpis (`> [!tip] Nadpis`), skládání (`[!tip]-` sbalený, `[!tip]+` rozbalený), vnoření a libovolný markdown uvnitř včetně math a obrázků. Bez nadpisu se zobrazí název typu.
- Na velikosti písmen typu nezáleží. Neznámý typ se zobrazí jako `note`, zdroj zůstane beze změny.
- Rozbalení kliknutím je jen stav zobrazení, do souboru se nezapisuje.
- Po napsání `> [!` nabídni seznam typů s ikonami. Barvy patří do tématu. Ikony vezmi ze sady Lucide.

Nepodporovaná syntaxe (např. dataview) se zobrazí jako obyčejný text a zůstane beze změny.

### 3.3 Editor s live preview

- Buffer je vždy surový markdown text. Vykreslení je jen projekce nad ním, nikdy samostatný model, který se zpět převádí na markdown.
- Značky jsou skryté a objeví se jen tam, kde je kurzor nebo výběr: u inline prvků po jednotlivých prvcích, u blokových po blocích.
- **Povinně v live preview:** nadpisy (různá velikost), tučné, kurzíva, inline a blokový math, obrázky, checkboxy, odkazy, callouts (rámeček, ikona, skládání; zdroj se odkryje, když je kurzor uvnitř).
- **Stačí zvýrazněný zdroj:** tabulky, HTML.
- Zkratky: Ctrl+B, Ctrl+I, Ctrl+K (odkaz), Ctrl+E přepíná live preview / čistý zdroj.
- Undo/redo se slučováním úprav, výběr myší i klávesnicí, měkké zalamování, IME a mrtvé klávesy (česká diakritika), hledání v souboru.
- Kurzor se při odkrytí nebo skrytí značek nesmí ztratit ani skočit na jiné místo v textu.
- Automatické ukládání 1 s po poslední změně a při ztrátě fokusu.

### 3.4 Math

- `$...$` inline a `$$...$$` blokově, syntaxe kompatibilní s KaTeX.
- Použij RaTeX (nativní Rust, MIT). Vykresluj ostře i při škálování displeje.
- Inline vzorec musí sedět na účaří okolního textu.
- Cache podle (zdroj vzorce, velikost, barva, měřítko). Chybný vzorec ukaž jako zdroj červeně, nikdy nespadni.

**Doplňování při psaní** funguje jen uvnitř `$...$` a `$$...$$`, nikdy v běžném textu, v kódu ani uvnitř `\text{}`.

- **Nabídka:** objeví se od 2 písmen i bez zpětného lomítka, nebo hned po `\`. Napíšu `del`, vyberu `delta` a vloží se `\delta`. Každá položka ukazuje vykreslený symbol a název příkazu.
- Ovládání: šipky, Tab nebo Enter potvrdí, Esc zavře. Bez potvrzení se text nikdy nezmění, takže `del` jde nechat jako `del`. Řaď podle shody začátku, pak podle četnosti použití. Velikost písmen rozlišuje `\delta` a `\Delta`, nabídni ale obojí.
- Nabízej jen příkazy, které RaTeX umí vykreslit. Seznam odvoď z jeho parseru nebo ho ověř testem, který vykreslí každou položku.
- **Šablony** doplní závorky a kurzor postaví do první. Příklady (`•` = kurzor):

| Napíšu | Vloží se |
|---|---|
| `_`, `^` | `_{•}`, `^{•}` |
| `sum`, `prod`, `int` | `\sum_{•}^{}`, `\prod_{•}^{}`, `\int_{•}^{}` |
| `lim` | `\lim_{•}` |
| `frac`, `binom` | `\frac{•}{}`, `\binom{•}{}` |
| `sqrt`, `vec`, `hat`, `bar`, `text`, `mathbb` a další s jedním parametrem | `\sqrt{•}` … |
| `sqrt` s odmocnitelem (samostatná položka) | `\sqrt[•]{}` |
| `matrix`, `pmatrix`, `cases`, `aligned` | celé prostředí `\begin{…}` a `\end{…}` |

- Počet parametrů ber z definice příkazu, ne z ručního výčtu jen pro příklady výše.
- Je-li otevřená nabídka, Tab potvrzuje ji, jinak se pohybuje v šabloně. Tab skočí do další závorky, Shift+Tab zpět, z poslední Tab vyskočí za šablonu. Při opuštění šablony odstraň nevyplněné `_{}` a `^{}`; prázdné povinné parametry nech.
- Napsání `}` před automaticky vloženou `}` ji jen přeskočí. Backspace v prázdné dvojici smaže obě závorky i předcházející `_` nebo `^`. Je-li vybraný text, `_`, `^` a šablony ho obalí.
- Páruj také `$`, `(`, `[`, `{`. Celé doplnění je jeden krok undo.
- Ověř na české klávesnici, kde se `^`, `_`, `{`, `}`, `\` a `$` píšou přes AltGr a `^` může přijít jako mrtvá klávesa.
- Vlastní zkratky a šablony jdou přidat v `config.toml`, automatické závorky i nabídku lze vypnout.

### 3.5 Obrázky

- Ctrl+V s obrázkem ve schránce ho uloží do nastavené složky (výchozí `_graphics/Attachment/`) jako `Pasted image YYYYMMDDHHmmss.png` a na místo kurzoru vloží `![[...]]`.
- Složku přílohy lze nastavit: pevná ve vaultu, nebo podsložka vedle aktuální poznámky.
- Přetažení souboru obrázku do editoru dělá totéž.
- Ověř, že GPUI na Waylandu vrací ze schránky obrázková data. Pokud ne, použij jako náhradu `wl-paste`.
- Formáty PNG, JPEG, WebP, GIF (první snímek), SVG. Dekóduj mimo UI vlákno.

### 3.6 Úkoly a kalendář

Každý úkol je vlastní poznámka. Formát je stejný jako u Obsidian pluginu TaskNotes, který už ve vaultu používám. Úkol je libovolný `.md` ve vaultu s tagem `task`. Skutečný příklad (`fixtures/vault/_todo/tasks/Matematika - desetiminutovka.md`):

```yaml
---
status: done
priority: normal
scheduled: 2026-11-04
dateCreated: 2026-10-25T10:00:43.780+01:00
dateModified: 2026-11-08T15:31:43.815+01:00
tags:
  - task
completedDate: 2026-11-04
---
```

| Klíč | Význam v aplikaci |
|---|---|
| `scheduled` | Den v kalendáři. `YYYY-MM-DD` = celodenní, `YYYY-MM-DDTHH:mm` = s časem. Chybí = úkol bez termínu |
| `timeEstimate` | Délka v minutách. Chybí = v týdnu se zobrazí jako 60 minut, do souboru se nic nedopisuje |
| `due` | Termín odevzdání. Zobraz jako značku, přetahuje se jen `scheduled` |
| `status` | `open`, `in-progress`, `done`. Neznámou hodnotu zachovej a ukaž jako nehotový úkol |
| `completedDate` | Při dokončení nastav na dnešek, při vrácení klíč odstraň |
| `dateModified` | Aktualizuj při každé změně úkolu z aplikace, ve stejném formátu |
| `category`, `color` | Moje rozšíření, nepovinná: id kategorie a barva, která přebije barvu kategorie |

- Názvy a typy klíčů ověř v dokumentaci TaskNotes. Ostatní klíče pluginu (`priority`, `contexts`, `projects`, `recurrence`, `reminders`, `timeEntries`…) zachovej beze změny. Úkol s `recurrence` označ ikonou, další výskyty nepočítej a jeho přetažení ani dokončení z aplikace nepovol.
- Název úkolu je `title`, pokud existuje, jinak název souboru. Tělo poznámky jsou podrobnosti.
- Složka pro nové úkoly je nastavitelná, výchozí `_todo/tasks/`. Při shodě názvu přidej `-2`, `-3`… Existující úkoly nech tam, kde jsou.
- Kategorie (id, název, barva) jsou v `.notes/categories.toml` ve work rootu, aby se synchronizovaly. Spravují se v UI. Smazání kategorie nesmaže úkoly.
- Pohledy: **měsíc** a **týden** s hodinovou osou. Týden začíná pondělím, časy ve 24h formátu, české názvy.
- Přetažení na jiný den změní datum ve `scheduled` a případný čas zachová. V týdnu přetažení mění i čas a tažení za okraj `timeEstimate` (krok 15 minut).
- Pohled **kanban**: sloupce podle `status` (`open`, `in-progress`, `done`), neznámé hodnoty mají vlastní sloupec. Úkol bez `status` patří do `open`, do souboru se to samo nedopisuje.
  - Přetažení karty do jiného sloupce změní `status`, případně `completedDate`, a `dateModified`.
  - Karta ukazuje název, datum, kategorii a prioritu. Zpožděné úkoly zvýrazni.
  - Řazení ve sloupci podle `scheduled`, pak podle priority. Ruční pořadí se neukládá.
  - `done` ukazuje jen posledních 30 dní podle `completedDate`, starší na kliknutí.
  - Filtr kategorií je společný s kalendářem.
- Boční seznam úkolů bez termínu, odkud je lze přetáhnout do kalendáře.
- Klik na prázdné místo úkol vytvoří, klik na úkol otevře rychlou úpravu, dvojklik poznámku.
- Filtr podle kategorie, odškrtnutí přímo v kalendáři, Ctrl+Z vrátí poslední přesun v kalendáři i kanbanu.
- Změna v souboru se projeví v kalendáři a naopak. Úkol s neplatným datem se ukáže v seznamu s upozorněním, nezmizí.

### 3.7 Kreslení

- Plátno s posunem a zoomem. Nástroje: výběr, obdélník, elipsa, kosočtverec, čára, šipka, text.
- Vlastnosti: barva čáry a výplně, tloušťka, plná/čárkovaná, velikost textu. Vícenásobný výběr, posun, změna velikosti, pořadí vrstev, kopírování, mazání, undo/redo.
- **Přichytávání:** konec čáry nebo šipky se v blízkosti tvaru přichytí k jeho obrysu a zvýrazní cíl. Přichycený konec sleduje tvar při posunu i změně velikosti. Držení Ctrl přichytávání dočasně vypne. Smazání tvaru konec uvolní, čáru nesmaže.
- Text uvnitř tvaru (dvojklik na tvar) a zarovnání tvarů k mřížce.
- Stačí čisté čáry, ručně kreslený vzhled není potřeba.

**Formát:** soubory pluginu Obsidian Excalidraw (`*.excalidraw.md`), nikoli vlastní.

- Nové kresby ukládej do `_graphics/Excalidraw/` jako `Drawing YYYY-MM-DD HH.mm.ss.excalidraw.md`.
- Čti blok `json` i `compressed-json` (LZ-String, base64). Zapisuj ve stejné variantě, v jaké byl soubor načten; nové kresby jako nekomprimovaný `json`. Base64 je v souboru rozdělené na řádky oddělené prázdným řádkem, před dekódováním odstraň všechny bílé znaky.
- Udržuj konzistentní i sekci `## Text Elements`: každý text s odkazem na id prvku (`1440@144 ^Rn5PKmXw`). Frontmatter, varování pod ním a oddělovače `%%` zachovej.
- Text uvnitř tvaru je samostatný prvek `text` s `containerId`, tvar na něj odkazuje v `boundElements`. Pozor, `boundElements` může být `null` i prázdné pole a obojí musí přežít uložení.
- Vazby ukládej tak, jak je zná Excalidraw. Na šipce `startBinding` a `endBinding` ve tvaru `{ elementId, focus, gap, fixedPoint }`, na tvaru zpětný odkaz `{ id, type: "arrow" }` v `boundElements`. Obě strany měň vždy společně.
- `focus` určuje boční posun šipky vůči středu tvaru, `gap` mezeru od obrysu. Při posunu tvaru je zachovej a dopočítej z nich nové koncové body. Dvě protisměrné šipky mezi stejnou dvojicí tvarů se nesmí slít do jedné.
- **Prvky a vlastnosti, které aplikace neumí (volná kresba, obrázky, rámy), zachovej beze změny a zobraz aspoň zástupně.**
- Strukturu ověř v dokumentaci pluginu a na dvou skutečných kresbách ve `fixtures/vault/_graphics/Excalidraw/` (obě plugin 2.12.4, `compressed-json`):
  - `Drawing 2026-11-17 11.26.14`: 3 obdélníky, 3 texty, z toho 1 uvnitř tvaru, žádné šipky.
  - `Drawing 2025-01-05 15.56.31`: stavový diagram procesu, 7 elips s textem uvnitř a 8 dvoubodových šipek, všech 16 konců přichycených. Mezi Waiting a Running i Waiting a Swapped vedou dvě protisměrné šipky.
- Automatické testy na druhé kresbě: načtení a uložení beze změny dat; po posunu elipsy Waiting sleduje tvar všech 6 jejích šipek, jejich druhé konce zůstanou na obrysu protějšího tvaru a ostatní prvky se nezmění.
- `![[kresba.excalidraw]]` zobrazí v poznámce náhled, klik otevře editor.

### 3.8 Git auto sync

Vault upravuji jen na jednom počítači, sync slouží hlavně jako záloha.

- Kořen repozitáře zjisti přes `git rev-parse --show-toplevel`, nemusí to být složka otevřená v aplikaci. Commituj jen změny uvnitř work rootu.
- Volej systémový `git` jako podproces, mimo UI vlákno. Žádná vlastní práce s přihlašovacími údaji. Nastav `GIT_TERMINAL_PROMPT=0` a SSH v `BatchMode`, aby nic neviselo na dotazu.
- **Start:** fetch a fast-forward, pokud je remote napřed.
- **Průběžně:** 60 s po poslední změně commit a push, nejdéle však po 10 minutách nepřetržité práce. Obě hodnoty nastavitelné. Ručně přes Ctrl+Shift+S.
- **Zavření:** ulož, commitni a zkus push s limitem 5 s. Co se nestihne, odejde při dalším startu.
- **Offline:** commituj lokálně, push opakuj s prodlužujícím se intervalem, bez vyskakovacích oken.
- **Rozejité historie:** zkus rebase. Při konfliktu udělej `rebase --abort`, zastav sync, ukaž trvalou lištu s vysvětlením a tlačítkem „otevřít terminál ve vaultu“. Editace a lokální commity fungují dál.
- **Nikdy:** force push, `reset --hard`, `clean`, automatické řešení konfliktů, zásah do repa s rozdělaným merge nebo rebase.
- Stavová lišta: synchronizováno / čeká / offline / chyba, s časem posledního pushe a logem na klik.
- Zpráva commitu: `notes: YYYY-MM-DD HH:mm (N souborů)`. U souborů nad 50 MB varuj a necommituj je.
- Není-li vault git repozitář, sync je vypnutý a aplikace funguje normálně.

### 3.9 Export do PDF

- Ctrl+Shift+E exportuje aktuální poznámku. Dialog: umístění, formát (výchozí A4), okraje, velikost písma, číslování stránek, zda vložit název poznámky jako nadpis. Poslední volby si pamatuj.
- Výchozí umístění je mimo work root (`~/Downloads`), aby se PDF nedostala do gitu. Po exportu nabídni otevření v systémovém prohlížeči, odkud jde i tisknout.
- Vždy světlý vzhled bez ohledu na téma aplikace. Frontmatter se neexportuje.
- Vykresli vše z kapitoly 3.2 včetně tabulek a callouts, dál math, obrázky a kresby. Vzorce a kresby vektorově, text vybratelný a prohledávatelný včetně české diakritiky, písma vložená.
- Wikilinky převeď na prostý text, webové odkazy zůstanou klikací. Nadpisy vytvoří osnovu PDF.
- Stránkování: nadpis nezůstane sám na konci stránky, obrázek ani vzorec se nerozdělí, dlouhý kód a tabulky pokračují na další stránce s opakovanou hlavičkou tabulky. Široký obrázek nebo vzorec zmenši na šířku stránky.
- Chybějící obrázek nebo chybný vzorec export nezastaví: na jeho místo dej viditelný zástupný text a na konci vypiš seznam problémů.
- Export běží mimo UI vlákno a jde zrušit.
- Sazbu stránek nepiš sám. První kandidát je Typst jako knihovna (markdown → Typst → PDF), vzorce buď přes RaTeX jako vektorová grafika, nebo převodem přes MiTeX. Porovnej obojí na vzorcích z `fixtures/` a vyber podle věrnosti. Žádný LaTeX, Chromium ani jiný externí program.

## 4. Nefunkční požadavky

Cíle měř v release buildu na vaultu s 5 000 poznámkami a výsledky zapisuj do `BENCHMARKS.md`:

| Metrika | Cíl |
|---|---|
| Start do použitelného okna (teplá cache) | < 500 ms |
| Odezva na stisk klávesy v poznámce o 5 000 řádcích | < 16 ms |
| Přesun úkolu v kalendáři | bez viditelného zpoždění |
| CPU v klidu | ~0 % |
| RAM | změřit po každé fázi, vysvětlit skoky |

- I/O, git, indexace a dekódování obrázků nikdy na UI vlákně.
- Zkratky musí fungovat na české klávesnici: žádné klíčové akce na Alt+číslice ani Ctrl+číslice. Všechny jdou přemapovat v konfiguraci.
- Okno musí fungovat v tiling compositoru, včetně malých šířek.
- Konfigurace v `~/.config/notes/config.toml`, cache v `~/.cache/notes/`. Barvy v tématu, výchozí Duskfox; balíček v NixOS je přepíše systémovou paletou.

## 5. Architektura

Cargo workspace. Logika bez závislosti na GPUI, aby šla testovat bez okna:

- `core`: vault, index, frontmatter, odkazy, úkoly, sledování změn
- `markdown`: inkrementální parser a mapování zdroj ↔ zobrazení
- `sync`: stavový automat gitu
- `drawing`: model kresby, geometrie přichytávání, formát Excalidraw
- `export`: markdown → PDF
- `app`: GPUI, editor, kalendář, plátno, nastavení

**Kandidáti na knihovny** (ověř stav, licenci a kompatibilitu verzí):

- `gpui-kit` (dříve `gpui-component`, Apache-2.0): panely, záložky, vstupy, dialogy.
- RaTeX (MIT): math.
- Základ editoru je otevřená otázka, viz fáze 0:
  - `gpui-editor` z projektu Zorite: umí live preview markdownu, obrázky, undo a IME, dokumentace nezmiňuje math. **GPL-3.0-or-later**, takže by pod GPL spadla i šířená aplikace. Pro mě je to přijatelné, ale upozorni mě, než ho použiješ.
  - Vlastní editor nad primitivy GPUI: nejvíc práce, plná kontrola.
  - `writ`: jen jako inspirace, aktuální verze už GPUI nepoužívá.

**NixOS:** vývojové prostředí je **devenv** (`devenv.nix`, `devenv.yaml`) s automatickým načtením přes direnv (`.envrc`). Všechny nástroje včetně Rust toolchainu pocházejí z něj, nic neinstaluj globálně. Řeš i běhové knihovny (vulkan-loader, wayland, libxkbcommon, fontconfig, freetype). Vedle toho `flake.nix` s balíčkem, který jde spustit přes `nix run` a přidat do mé flake konfigurace. Verzi toolchainu a nativních knihoven drž v obou stejnou. Nepoužívej Home Manager.

### Šetrný build

Na notebooku musí jít při kompilaci normálně pracovat. Build smí použít nejvýš **polovinu logických vláken** (T480 má 8, tedy 4). Nastav to hned na začátku fáze 0, před prvním buildem:

- V devenv shellu exportuj `CARGO_BUILD_JOBS` a `RUST_TEST_THREADS` jako polovinu `nproc`, nejméně 1. Do `.cargo/config.toml` dej jako pojistku `[build] jobs = 4`.
- Omez i linker, `jobs` se na jeho vlastní vlákna nevztahuje (u mold a lld `--threads=4` přes `link-arg`).
- Těžké příkazy spouštěj s nízkou prioritou: `nice -n 15 ionice -c 3 cargo …`. Připrav na to skripty v devenv (`build`, `check`, `test`) a používej je místo holého `cargo`.
- Nix build spouštěj s `--max-jobs 1 --cores 4`.
- Nikdy nepouštěj víc buildů najednou, ani ze subagentů. Limit nezvyšuj bez mého souhlasu.
- Pro průběžnou kontrolu používej `cargo check`, release build jen na měření a na konci fáze. Závislosti v dev profilu kompiluj s `opt-level = 2`, vlastní kód s nižším.

## 6. Fáze

**0. Ověření rizik.** Žádná aplikace, jen malé prototypy:
  a) okno GPUI běží přes `nix run` na Waylandu,
  b) řádek textu s inline vzorcem na účaří,
  c) nadpis a tučný text se skrýváním značek podle kurzoru,
  d) obrázek ze schránky,
  e) načtení a zápis souboru Excalidraw beze ztráty dat.
  Výstup: doporučení základu editoru s důvody. **Zastav se.**

**1. Použitelné minimum.** Strom, záložky, editor se zvýrazněným zdrojem, atomické ukládání, sledování změn, Ctrl+P, fulltext.
  *Hotovo, když* můžu den psát poznámky a `git diff` ukazuje jen moje změny.

**2. Git sync.** Celá kapitola 3.8.
  *Hotovo, když* projdou testy: offline, remote napřed, rozejité historie, konflikt, ukončení během pushe.

**3. Live preview.** Dvě části, mezi nimi se zastav: **3a)** kapitoly 3.2, 3.3 a 3.5, vykreslení math, callouts, wikilinky; **3b)** doplňování v math.
  *Hotovo, když* projde sada testů pohybu kurzoru přes skryté značky a testy šablon (Tab, přeskočení závorky, Backspace, undo) a je splněný cíl odezvy. Nabídka v math se objeví do 50 ms.

**4. Kalendář a kanban.** Kapitola 3.6.
  *Hotovo, když* přetažení změní ve frontmatteru jen `scheduled` (případně `timeEstimate`) a `dateModified` přetažení v kanbanu jen `status`, `completedDate` a `dateModified`, a plugin TaskNotes úkol dál správně zobrazí.

**5. Kreslení.** Kapitola 3.7.
  *Hotovo, když* kresba projde cestou Obsidian → aplikace → Obsidian beze ztráty a šipky drží na tvarech.

**6. Export do PDF.** Kapitola 3.9.
  *Hotovo, když* se testovací poznámka se vším z kapitoly 3.2, vzorci, obrázkem a kresbou vyexportuje správně na víc stránek a text z PDF jde vytáhnout i s diakritikou.

**7. Dotažení.** Nastavení v UI, výkon, balíček pro Nix, README.

## 7. Testy

- Unit testy pro `core`, `markdown`, `sync`, `drawing`.
- Property testy: libovolná posloupnost úprav a undo vrátí původní text; mapování zdroj ↔ zobrazení nikdy neukáže mimo hranici znaku; neznámý obsah Excalidraw přežije načtení a uložení.
- `cargo fmt`, `clippy -D warnings` a testy musí projít před koncem každé fáze.

## 8. Co se nedělá

Pluginy, mobilní verze, spolupráce více lidí, graf poznámek, šifrování, hromadný export, přímý tisk na tiskárnu, opakované úkoly, připomínky a notifikace, synchronizace s Google Calendar, volná kresba perem.
