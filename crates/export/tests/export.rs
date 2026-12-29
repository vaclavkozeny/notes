//! Needs `pdftotext` and others from the development shell.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use export::{Error, Exported, Note, Options, Paper, export};
use notes_core::links::LinkKind;

const FONTS: [&[u8]; 8] = [
    include_bytes!("../../app/assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../../app/assets/fonts/Inter-Bold.ttf"),
    include_bytes!("../../app/assets/fonts/Inter-Italic.ttf"),
    include_bytes!("../../app/assets/fonts/Inter-BoldItalic.ttf"),
    include_bytes!("../../app/assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../../app/assets/fonts/JetBrainsMono-Bold.ttf"),
    include_bytes!("../../app/assets/fonts/JetBrainsMono-Italic.ttf"),
    include_bytes!("../../app/assets/fonts/JetBrainsMono-BoldItalic.ttf"),
];

fn find(target: &str, _: LinkKind) -> Option<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let name = if target.ends_with(".excalidraw") {
        format!("vault/_graphics/Excalidraw/{target}.md")
    } else {
        format!("export/{target}")
    };
    Some(root.join(name)).filter(|path| path.is_file())
}

fn run(title: &str, text: &str, options: &Options) -> Exported {
    let note = Note {
        title,
        text,
        font: "Inter",
        code_font: "JetBrains Mono",
        fonts: &FONTS,
        find: &find,
    };
    export(&note, options, &AtomicBool::new(false)).unwrap_or_else(|error| {
        let source = export::source(&note, options).unwrap();
        panic!("{error}\n{source}")
    })
}

fn tool(name: &str, args: &[&str], pdf: &[u8]) -> String {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.pdf");
    std::fs::write(&path, pdf).unwrap();
    let mut command = Command::new(name);
    command.args(args).arg(&path);
    if name == "pdftotext" {
        command.arg("-");
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{name}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn everything_from_a_note() {
    let text = include_str!("../../../fixtures/export/Ukázka exportu.md");
    let exported = run("Ukázka exportu", text, &Options::default());
    if let Some(path) = std::env::var_os("EXPORT_PDF") {
        std::fs::write(path, &exported.pdf).unwrap();
    }
    assert!(exported.pages >= 5, "{} pages", exported.pages);
    let shown = tool("pdftotext", &["-layout"], &exported.pdf);
    for wanted in [
        "Příliš žluťoučký kůň úpěl ďábelské ódy",
        "ěščřžýáíéúůťďň ĚŠČŘŽÝÁÍÉÚŮŤĎŇ",
        "„uvozovky“",
        "kódem s # znaky $",
        "s vlastním textem",
        "#set text(red) *ne*",
        "V PDF je rozbalený.",
        "Question",
        "položka číslo 45",
        "// řádek 70",
        "Terminated",
        "Co se nepodařilo zobrazit",
        "Vložená poznámka",
        "<b>HTML</b> zůstane textem",
    ] {
        assert!(shown.contains(wanted), "{wanted:?} is missing in\n{shown}");
    }
    for unwanted in ["tajné", "[!tip]", "**", "[[", "komentář"] {
        assert!(!shown.contains(unwanted), "{unwanted:?} in\n{shown}");
    }
    // The header of the table is on every page of it.
    assert!(shown.matches("Hodnota").count() >= 2);
    let starts = [
        "Vzorec \\neexistuje",
        "Obrázek chybí.png",
        "Obrázek rozbitý.png",
        "Obrázek z webu",
    ];
    let problems = &exported.problems;
    assert_eq!(problems.len(), starts.len(), "{problems:?}");
    for (problem, start) in problems.iter().zip(starts) {
        assert!(problem.starts_with(start), "{problem}");
    }
    let fonts = tool("pdffonts", &[], &exported.pdf);
    for line in fonts.lines().skip(2) {
        // Columns from the end: two of the object, unicode, subset, embedded.
        let flags: Vec<&str> = line.split_whitespace().rev().take(5).collect();
        assert_eq!((flags[2], flags[4]), ("yes", "yes"), "{fonts}");
    }
}

#[test]
fn options_and_cancelling() {
    let options = Options {
        paper: Paper::A5,
        page_numbers: false,
        title: false,
        ..Options::default()
    };
    let exported = run("Název", "jen text", &options);
    assert!(tool("pdfinfo", &[], &exported.pdf).contains("419.5"));
    let shown = tool("pdftotext", &[], &exported.pdf);
    assert_eq!(shown.trim(), "jen text");
    let note = Note {
        title: "",
        text: "a",
        font: "Inter",
        code_font: "Inter",
        fonts: &[],
        find: &|_, _| None,
    };
    let result = export(&note, &options, &AtomicBool::new(true));
    assert_eq!(result.unwrap_err(), Error::Cancelled);
}

/// The formulas on which RaTeX was compared with MiTeX.
#[test]
fn formulas() {
    let text: String = include_str!("../../../fixtures/export/vzorce.txt")
        .lines()
        .map(|latex| format!("$${latex}$$\n\n${latex}$\n\n"))
        .collect();
    let exported = run("Vzorce", &text, &Options::default());
    assert_eq!(exported.problems, Vec::<String>::new());
}

/// Nothing that can be written in a note breaks the translation.
#[test]
fn strange_notes() {
    for text in [
        "",
        "---\n---\n",
        "> [!tip]",
        "> [!tip]\n> > [!bug] a\n> > b\n> c",
        "- > [!note] v seznamu\n  > text\n- b",
        "| a |\n|---|\n",
        "| a | b |\n|---|---|\n| $x$ | ![[ikona.png]] | navíc |\n| ![[široký obrázek.png]] |",
        "$$\n\n\nx\n\n$$",
        "$ $ $$ $$ $$$$",
        "# \n## $x$ `a`\n###### ![[ikona.png]]",
        "1. a\n\n   ```\n   \"\\\n   ```\n2. [ ] b",
        "#\"; #panic() \\u{0} \u{0}\u{7} \"",
        "![[ikona.png|0]] ![[ikona.png|99999]] ![a|10x5](ikona.png)",
        "[a](b.md) [b](javascript:x) <http://a.cz> https://",
        "> [!tip] - nadpis\n> > a\n",
        "```\n```\n~~~neznámý jazyk\nx",
        "[^1] ==zvýraznění== %%poznámka%%\n\n[^1]: a",
        "* * *\n- - a\n+",
    ] {
        run("\"#", text, &Options::default());
    }
}
