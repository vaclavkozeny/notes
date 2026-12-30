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

### Základ editoru (schváleno)

**Vlastní editor nad primitivy GPUI**, `zorite-editor` jen jako zdroj inspirace nebo jednotlivých částí.

`gpui-editor` ze specifikace se dnes jmenuje `zorite-editor` (0.11.17), je **MIT**, ne GPL, a math už umí. Přesto nesedí:

- závisí na `gpui-pre`, jiném balíčku než `gpui` 0.3.0, takže by vznikly dvě kopie, nebo by byl nutný fork či starší `gpui-kit`,
- inline vzorce svisle centruje v řádku, nesází je na účaří,
- při načtení přepisuje některé zápisy `$$` a uloží je při první úpravě, což porušuje kapitolu 2,
- vstup kurzoru do vzorce předává strukturnímu editoru, kdežto spec chce zdroj s doplňováním,
- undo ukládá kopie celého textu.

## Fáze 1

### Struktura

- Složka `crates/core` obsahuje balíček `notes-core`, protože `core` by zastínil standardní knihovnu.
- Bez `gpui-kit`: textová pole jsou stejný editor v jednořádkovém režimu, zbytek je pár jednoduchých prvků.

### Ukládání

- Aplikace si pamatuje otisk posledního známého obsahu souboru. Těsně před zápisem ho porovná s diskem,
  takže cizí změnu nepřepíše, ani když sledování disku něco propásne. Mezi kontrolou a přejmenováním zbývá
  okamžik, který na běžném souborovém systému zavřít nejde.
- Soubor, který není v UTF-8, se neotevře (jinak by ho uložení poškodilo). Konce řádků CRLF se zachovávají.
- Vnější smazání otevřené poznámky ukáže stejný pruh jako konflikt: „Zavřít“ / „Uložit znovu“.
- Přejmenování a koš nejdřív uloží otevřené poznámky. S nevyřešeným konfliktem se odmítnou.
- Tažení ve stromu bez dotčených odkazů proběhne hned. Jinak se zobrazí počet souborů a čeká se na potvrzení.
- Opravený odkaz dostane nejkratší jednoznačný tvar, stejně jako v Obsidianu.

### Rozhraní

- V této fázi se otevírají jen poznámky. Kresby, `.base` a ostatní soubory jsou ve stromu vidět, ale neotevřou se.
- Pod 640 px šířky se postranní panel skryje a otevírá se přes poznámku.
- Kurzor nebliká, aby okno v klidu nic nepřekreslovalo.
- Hledání skončí po 5 000 řádcích a oznámí to.
- Panely a rozměry se zatím nedají nastavit; konfigurace umí `vault`, písma (`font_family` poznámky, `ui_font_family` okolí, `code_font_family` kód), `font_size`, `autosave_ms` a `[keys]`.
- Složka s poznámkami se zadává argumentem nebo v konfiguraci, jinak se otevře naposledy použitá.
  Když žádná není nebo zmizela, zeptá se systémovým dialogem (XDG portál).

### Vzhled

- Písma Inter 4.1 a JetBrains Mono 2.304 (OFL) i ikony Lucide 1.96.0 (ISC) jsou přímo v binárce, takže vzhled
  nezávisí na nainstalovaných písmech.
- Barvy složek a ikony se ukládají do `.notes/appearance.toml` ve work rootu, stejně jako kategorie úkolů, aby se
  synchronizovaly. Soubor vznikne až při prvním nastavení. Barvy jsou jména z tématu, ne hodnoty. Přejmenování
  a mazání v aplikaci nastavení přenese; při přejmenování mimo ni zůstane u staré cesty.

### Známé omezení gpui 0.3.0

- Když compositor pošle modifikátory dřív než mapu kláves, `gpui` zpanikaří. Nastalo to jen v testu, kde byly
  pouze virtuální klávesnice.

## Fáze 2

- `crates/sync` (balíček `notes-sync`) nezná GPUI. Testy běží proti dočasnému bare repozitáři s náhradním `ssh`,
  které umí být offline nebo se zaseknout.
- Start jen stáhne a posune větev a odešle dřívější commity. Čerstvé změny počkají na svých 60 s. Když jsou
  necommitnuté změny a remote je napřed, převezme se až po commitu.
- Průběžný sync dělá rovnou push. Fetch a rebase následují, jen když ho remote odmítne.
- Commituje se výslovný seznam souborů (`commit --only`), takže rozdělaný index mimo work root zůstane, jak byl.
  Vynechávají se vnořené repozitáře a nedokončené dočasné zápisy.
- Rebase je vždy bez autostash: jeho rozbalení by mohlo kolidovat s právě psanou poznámkou. Změny mimo work root
  tak můžou rebase odložit, stav pak ukáže chybu gitu.
- Po dobu, kdy git vyměňuje soubory, aplikace neukládá ani nečte otevřené poznámky (zámek `WorkTreeLock`).
- Časový limit mají jen fetch a push (120 s). Commit a rebase se nikdy nezabíjejí.
- Při zavírání se rebase nezačíná. Druhý požadavek na zavření nebo „Zavřít hned“ nečeká.
- Větev bez upstreamu se commituje jen lokálně, aplikace upstream sama nenastavuje.
- Opakování po chybě: 30 s, pak dvojnásobek až do 15 minut. Přihlašovací údaje v adresách se do logu nepíšou.
- `git` bere aplikace z `PATH`, aby platilo uživatelovo nastavení, credential helpery a ssh.

## Fáze 3

- `crates/markdown`: `blocks` určí po každé změně bloky celé poznámky, `preview` promítne jeden řádek na kousky textu.
  Buffer zůstává surový markdown. Prvek se odkryje, když se ho kurzor dotkne z kterékoli strany, proto nikdy není ve skrytém.
- Výjimka: kurzor hned za značkou seznamu nebo checkboxu je už v textu a značku neodkrývá.
- Dokud je stisknuté tlačítko myši, náhled se nepřekresluje, aby text neujel pod ukazatelem. Řádek s kurzorem drží
  na místě, i když se bloky nad ním rozbalí nebo sbalí.
- Klik na zobrazený odkaz ho otevře (jako v Obsidianu), v odkrytém zdroji Ctrl+klik. Neexistující poznámku nabídne vytvořit.
- Vzorce se kreslí na UI vlákně s cache (řádově 1 ms), jinak by při psaní blikaly. Obrázky a barvy kódu na pozadí.
- Obrázky se zmenší na použitou šířku. Bitmapy nad 96 MB, které nejsou vidět, se uvolní.
- SVG nečte žádné další soubory. Obrázky se hledají jen mezi soubory ve work rootu.
- Zvýraznění kódu: `syntect` s definicemi z `two-face` (čistý Rust, bez C knihovny).
- Názvy symbolů a maker RaTeX nezveřejňuje, jsou proto vypsané ze zdrojáků v `assets/math-names.txt`. Funkce, prostředí
  a počty parametrů jdou z jeho registru. Test vykreslí každou nabízenou položku; po povýšení RaTeXu seznam obnov.
- Prázdné `_{}` a `^{}` zmizí, i když kurzor ze šablony odejde šipkou nebo myší.
- Závorky a `$` se párují v celé poznámce kromě kódu. `$` za číslicí nebo písmenem se nepáruje kvůli cenám.
- Četnost příkazů je v `~/.cache/notes/session.toml`, nic osobního se do vaultu nepíše.
- Nabídka nad odkazy `[[` a hledání v poznámce ignorují diakritiku stejně jako fulltext.

## Fáze 4

- Klíče a formáty jsou ověřené v dokumentaci a zdrojácích TaskNotes. `dateModified` se píše jako v jeho `getCurrentTimestamp`
  (místní čas, milisekundy, posun). Kromě toho čteme `status: true/false`, které TaskNotes také zná.
- `core::frontmatter` není YAML parser. Mění jen hodnotu daného klíče na jeho řádku; co nezná (víceřádkové hodnoty,
  seznamy, dvojitý klíč), odmítne změnit a řekne to.
- Uvozovky původní hodnoty zůstanou, stejně tak sekundy v čase, když se mění jen den.
- Změna se ukáže hned a zapíše se na pozadí. Do té doby se ignorují starší výsledky čtení vaultu.
- Ctrl+Z vrací jen klíče, které přesun změnil, a jen když je mezitím nezměnil někdo jiný.
- Název úkolu bez klíče `title` je název souboru, takže jeho úprava soubor přejmenuje a opraví odkazy.
  Nový úkol dostane `title`, jen když název nejde použít pro soubor nebo je obsazený.
- Zpožděný je nehotový úkol po `due`, bez `due` po `scheduled`.
- Hotové úkoly bez `completedDate` jsou v kanbanu mezi staršími.
- Přetažení do řádku „celý den“ odebere čas, do seznamu bez termínu odebere `scheduled`.
- Barva úkolu a kategorie je název z palety (jako u složek) nebo `#rrggbb`.

## Fáze 5

- **Pravidla šipek jsou z Excalidrawu 0.18** (`focus` + `gap`). Test počítá všech 16 konců v kresbě
  z Obsidianu a vychází do 1,5 px od uložených. Novější `fixedPoint` se u nových vazeb píše jako
  `null`, protože ho kresby ve vaultu nemají.
- Když by šipka po posunu tvar minula, natočí se ke středu, aby konec zůstal na obrysu. Uložený
  `focus` se tím nemění, takže po návratu tvaru je šipka zase stejná.
- Šipka, kterou posuneš bez jejích tvarů, se odpojí. Oba konce na jednom tvaru se nepřichytí.
- JSON zůstává zdrojem pravdy: mění se jen dotčené klíče dotčených prvků, pořadí klíčů i neznámé
  vlastnosti přežijí. Smazané prvky se ze souboru odstraní, `isDeleted` z Obsidianu zůstane.
- Zamčené prvky, obrázky, rámy a volná kresba nejdou vybrat. Volná kresba se vykreslí čarou, ostatní
  jako přeškrtnutý rámeček.
- Otočené prvky jdou posouvat, ne měnit jejich velikost.
- Text se kreslí písmem aplikace, ne ručním písmem Excalidrawu. Zalomení uložené v souboru se
  používá tak, jak je, a přepočítá se až při změně textu nebo tvaru.
- Kresby jsou na bílém pozadí v barvách ze souboru, i když je zbytek aplikace tmavý (změněno 2026-12-29, dřív se převáděly).
- Šrafovaná výplň se kreslí jako plná; v souboru zůstává.
- Psaný text se do kresby zapíše po Esc, kliknutí vedle nebo při zavření záložky.
- Vadnou kresbu na disku aplikace nikdy nepřepíše, ukáže konflikt.
- Strom souborů nečeká na načtení úkolů; ve fázi 4 ho to zdržovalo asi o 230 ms.

## Fáze 6

- Vzorce v PDF kreslí RaTeX jako vektorové obrysy, stejně jako v editoru. Porovnání s MiTeX 0.2.7 na
  `fixtures/export/vzorce.txt` a na příkazech z nabídky: RaTeX zvládl všech 26 vzorců, MiTeX 25 (chybí
  `\ce`), navíc ztratil čáry v tabulce `array` a `\tag`. Z 686 příkazů nabídky jich MiTeX nezná 48.
  Cena: text uvnitř vzorce nejde v PDF vybrat ani najít.
- Markdown se převádí do Typstu a veškerý text jde do řetězců, takže nic v poznámce není příkaz Typstu.
- Písma: vložená z aplikace (Inter, JetBrains Mono), jiná nastavená se hledají v systému.
- Sbalené callouty se vytisknou rozbalené. Vložené poznámky a kresby, které nejsou obrázek, zůstanou textem.
- Obrázky z webu se nestahují, na jejich místě je zástupný text.
- Text se bere z editoru včetně změn, které ještě nejsou uložené.
- Existující PDF se přepíše až po druhém potvrzení. Poslední volby jsou v `session.toml` v cache.
- Kresba se samostatně neexportuje, jen vložená v poznámce.

## Fáze 7

- Nastavení píše do `config.toml` jen změněné klíče, komentáře a pořadí zůstanou (`toml_edit`). Soubor s chybou se nepřepíše.
- Zkratka se nahrává stiskem. Odmítne se Alt a Ctrl s číslicí, znak bez Ctrl nebo Alt tam, kde se píše, a zkratka,
  kterou už ve stejném místě má jiná akce. V konfiguraci má akce vždy jen jednu vlastní zkratku.
- Vypnutí synchronizace neudělá poslední commit; změny počkají v pracovním stromu.
- Knihovny pro dlopen jsou v balíčku v RPATH, ne v `LD_LIBRARY_PATH`, aby je nedědil git a terminál.

## Připomínky po fázi 7

- (Už neplatí, viz Tabulky a lišta s ikonami.) Tabulka se vykreslí, když v ní není kurzor; jinak je vidět její zdroj, stejně jako u vzorců a calloutů. Buňky navíc
  oproti hlavičce se neukážou (tak to má i GFM), ve zdroji zůstávají. O šířce sloupců rozhoduje prvních 300 řádků.
- Vzorec v textu delší než řádek se zalomí za znaménkem nebo relací mimo závorky. Teprve co zalomit nejde, se zmenší.
- Velikost vzorců a nadpisů je v procentech textu, takže Ctrl a kolečko mění všechno najednou. Export do PDF
  nastavený styl nepoužívá.
- Barva stromu platí i pro lištu s kartami a stavový řádek. Text zůstává světlý, světlé pozadí tedy není vhodné.
- Pravoúhlá šipka z Excalidrawu se přidáním bodu změní na obyčejnou lomenou, protože pravoúhlou by si Excalidraw
  při další úpravě přepočítal po svém. Připojení k tvarům zůstane. Dokud se neohne, nemění se.

## Druhé připomínky po fázi 7

- Vložené kresby a SVG se kreslí přesně v tolika pixelech, kolik zaberou na displeji. Dřív se zmenšovaly z většího
  obrázku a čáry byly zubaté. Používají písma poznámek a systémová písma, emoji mají přednost z barevného písma.
- Připnutá záložka zůstává na svém místě a nejde zavřít, dokud se neodepne (kliknutím na špendlík, z nabídky nebo
  zkratkou). Při smazání souboru se zavře. Připnutí je v relaci, ne ve vaultu.
- Záložky mají 180 px, při nedostatku místa se zužují do 72 px a pak se lišta posouvá.
- Počet slov a znaků je bez vlastností na začátku a bez konců řádků, značky Markdownu se do znaků počítají. Slovo
  obsahuje aspoň jedno písmeno nebo číslici. Počítá se na pozadí po krátké pauze v psaní, v úzkém okně se neukazuje.
- Hodiny probudí aplikaci jednou za minutu.

## Víc složek (2026-12-30)

- Volba automatického syncu je v `config.toml` podle cesty složky, ne v relaci, kterou jde smazat. Výchozí odpověď
  na dotaz (Enter i Esc) je ruční sync.
- Když `config.toml` nejde přečíst, sync se sám nespustí. Mohlo by v něm být, že je vypnutý.
- Přepnutí složky projde stejným uložením a posledním odesláním jako konec aplikace, pak se okno postaví znovu.
- Vkládání obrázků je všude stejné (`![[…]]`), pro Hugo se zatím nepřizpůsobuje.

## Tabulky a lišta s ikonami (2026-12-30)

- Tabulka zůstává vykreslená i s kurzorem uvnitř (dřív se ukázal zdroj). Zdroj je vidět jen u řádku, který nemá stejně
  buněk jako záhlaví, třeba když se píše ručně, a u tabulek v calloutech a citacích.
- Úprava mění jen řádky, kterých se týká. Zdrojový text se nezarovnává mezerami, aby v gitu nebyly zbytečné změny.
- Záhlaví nejde přesunout ani smazat, protože by se tabulka rozpadla.
- Panel nástrojů je pod stromem souborů; když je strom schovaný, je pod poznámkou. Nikdy nezakrývá ani neposouvá text.
- Lišta s ikonami zůstává i při schovaném stromu, v úzkém okně se otevírá spolu s ním. Kalendář se do ní přesunul
  z lišty záložek.
- Znak napsaný přes vybraný text ho obalí: `*`, `_`, `` ` ``, `~`, `$` a závorky, i zavírací. Text zůstane vybraný,
  takže tučné písmo vznikne dvojím stisknutím `*`. Ve vzorcích obalují jen závorky, `$`, `_` a `^`.

## Panel Git (2026-12-30)

- Commitují se vždy všechny změny v otevřené složce, soubory jednotlivě vybrat nejde. Panel ukazuje stejný seznam, jaký
  commit vezme, soubory nad 50 MB se ale vynechají až při commitu.
- Zpráva je jednořádková. Když commit neprojde, zůstane v poli.
- Diff je proti poslednímu commitu, ne proti indexu, a jen ke čtení. Soubory nad 2 MB se neporovnávají.
- Automatický sync se nezměnil. Zprávu jde napsat i při něm, jen musí předběhnout jeho vlastní commit.
