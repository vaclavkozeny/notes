//! `~/.config/notes/config.toml` and the disposable session state.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const APP_NAME: &str = "notes";

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Folder to open at start (the work root).
    pub vault: Option<PathBuf>,
    /// Font of the notes.
    pub font_family: String,
    /// Font of everything around them.
    pub ui_font_family: String,
    pub code_font_family: String,
    pub font_size: f32,
    pub autosave_ms: u64,
    /// Folder for inserted images; `./name` is next to the note.
    pub attachments: String,
    /// Folder for new tasks.
    pub tasks: String,
    /// Folder for new drawings.
    pub drawings: String,
    pub sync: Sync,
    /// Folder -> whether it synchronizes by itself.
    pub auto_sync: BTreeMap<String, bool>,
    pub math: Math,
    pub style: Style,
    /// Terminal program with arguments, otherwise a usual one is searched for.
    pub terminal: Option<String>,
    /// Action name -> keystroke, e.g. `quick_open = "ctrl-o"`.
    pub keys: BTreeMap<String, String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            vault: None,
            font_family: "Inter".into(),
            ui_font_family: "JetBrains Mono".into(),
            code_font_family: "JetBrains Mono".into(),
            font_size: 16.,
            autosave_ms: 1000,
            attachments: "_graphics/Attachment".into(),
            tasks: "_todo/tasks".into(),
            drawings: "_graphics/Excalidraw".into(),
            sync: Sync::default(),
            auto_sync: BTreeMap::new(),
            math: Math::default(),
            style: Style::default(),
            terminal: None,
            keys: BTreeMap::new(),
        }
    }
}

/// Help while writing formulas.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Math {
    /// Size next to the text in percent.
    pub scale: u64,
    /// Menu with commands.
    pub menu: bool,
    /// Pairs of brackets and braces after `_` and `^`.
    pub auto_brackets: bool,
    /// Own shortcuts, `•` marks places for the cursor.
    pub snippets: BTreeMap<String, String>,
}

impl Default for Math {
    fn default() -> Self {
        Self {
            scale: 100,
            menu: true,
            auto_brackets: true,
            snippets: BTreeMap::new(),
        }
    }
}

/// Colors are `#rrggbb`, empty ones are those of the theme. Sizes are in
/// percent of the text.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Style {
    pub background: String,
    pub sidebar: String,
    pub bold: String,
    pub italic: String,
    pub h1_size: u64,
    pub h1_color: String,
    pub h2_size: u64,
    pub h2_color: String,
    pub h3_size: u64,
    pub h3_color: String,
    pub h4_size: u64,
    pub h4_color: String,
    pub h5_size: u64,
    pub h5_color: String,
    pub h6_size: u64,
    pub h6_color: String,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            background: String::new(),
            sidebar: String::new(),
            bold: String::new(),
            italic: String::new(),
            h1_size: 160,
            h1_color: String::new(),
            h2_size: 140,
            h2_color: String::new(),
            h3_size: 125,
            h3_color: String::new(),
            h4_size: 115,
            h4_color: String::new(),
            h5_size: 110,
            h5_color: String::new(),
            h6_size: 105,
            h6_color: String::new(),
        }
    }
}

impl Style {
    /// Size and color by the level.
    pub fn headings(&self) -> [(u64, &str); 6] {
        [
            (self.h1_size, &self.h1_color),
            (self.h2_size, &self.h2_color),
            (self.h3_size, &self.h3_color),
            (self.h4_size, &self.h4_color),
            (self.h5_size, &self.h5_color),
            (self.h6_size, &self.h6_color),
        ]
    }
}

/// Automatic git synchronization.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sync {
    /// For folders without their own choice.
    pub enabled: bool,
    /// Seconds from the last change to a commit.
    pub delay_s: u64,
    /// Longest time without a commit during uninterrupted work.
    pub max_delay_s: u64,
}

impl Default for Sync {
    fn default() -> Self {
        Self {
            enabled: true,
            delay_s: 60,
            max_delay_s: 600,
        }
    }
}

impl Config {
    /// A broken file is reported and replaced by defaults, never overwritten.
    /// It may say that nothing should be sent, so then nothing is.
    pub fn load() -> (Self, Option<String>) {
        let Some(path) = dir("XDG_CONFIG_HOME", ".config").map(|dir| dir.join("config.toml"))
        else {
            return Default::default();
        };
        match fs::read_to_string(&path) {
            Ok(text) => match toml::from_str(&text) {
                Ok(config) => (config, None),
                Err(error) => (Self::silent(), Some(format!("{}: {error}", path.display()))),
            },
            Err(error) if error.kind() == ErrorKind::NotFound => Default::default(),
            Err(error) => (Self::silent(), Some(format!("{}: {error}", path.display()))),
        }
    }
}

impl Config {
    fn silent() -> Self {
        let mut config = Self::default();
        config.sync.enabled = false;
        config
    }
}

/// One value in the configuration, `None` goes back to the default.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// Empty for the top level.
    pub table: &'static str,
    pub key: String,
    pub value: Option<Setting>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Setting {
    Text(String),
    Whole(u64),
    Number(f64),
    Flag(bool),
}

impl Config {
    /// Writes only these values, the rest of the file stays as it is.
    /// A file that cannot be read is not touched.
    pub fn change(changes: &[Change]) -> Result<Self, String> {
        let dir = dir("XDG_CONFIG_HOME", ".config").ok_or("chybí domovská složka")?;
        let path = dir.join("config.toml");
        let fail = |error: &dyn std::fmt::Display| format!("{}: {error}", path.display());
        let old = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
            Err(error) => return Err(fail(&error)),
        };
        let (config, new) = apply(&old, changes).map_err(|error| fail(&error))?;
        if new != old {
            fs::create_dir_all(&dir)
                .and_then(|()| crate::disk::write_atomic(&path, new.as_bytes()))
                .map_err(|error| fail(&error))?;
        }
        Ok(config)
    }
}

fn apply(text: &str, changes: &[Change]) -> Result<(Config, String), String> {
    let mut document: toml_edit::DocumentMut = text
        .parse()
        .map_err(|error: toml_edit::TomlError| error.to_string())?;
    for change in changes {
        let mut table: &mut dyn toml_edit::TableLike = document.as_table_mut();
        if !change.table.is_empty() {
            if change.value.is_none() && !table.contains_key(change.table) {
                continue;
            }
            table = table
                .entry(change.table)
                .or_insert_with(toml_edit::table)
                .as_table_like_mut()
                .ok_or_else(|| format!("{} není tabulka", change.table))?;
        }
        let Some(value) = &change.value else {
            table.remove(&change.key);
            continue;
        };
        let mut value: toml_edit::Value = match value {
            Setting::Text(text) => text.into(),
            Setting::Whole(number) => i64::try_from(*number).unwrap_or(i64::MAX).into(),
            Setting::Number(number) => (*number).into(),
            Setting::Flag(flag) => (*flag).into(),
        };
        match table.get_mut(&change.key) {
            Some(item) => {
                // Spaces and a comment on the same line.
                if let Some(old) = item.as_value() {
                    *value.decor_mut() = old.decor().clone();
                }
                *item = value.into();
            }
            None => {
                table.insert(&change.key, value.into());
            }
        }
    }
    let text = document.to_string();
    let config = toml::from_str(&text).map_err(|error| error.to_string())?;
    Ok((config, text))
}

/// What was open in one folder.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Folder {
    pub vault: Option<PathBuf>,
    pub tabs: Vec<PathBuf>,
    pub pinned: Vec<PathBuf>,
    pub active: Option<PathBuf>,
    pub expanded: Vec<PathBuf>,
    /// The calendar or kanban was open instead of a note.
    pub planner_open: bool,
    /// `month`, `week` or `kanban`.
    pub planner: String,
    /// The question about synchronization has not been answered.
    pub sync_undecided: bool,
}

/// Open tabs and similar; safe to delete.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    #[serde(flatten)]
    pub current: Folder,
    /// Other folders, the last used first.
    pub folders: Vec<Folder>,
    /// How often commands in formulas were used.
    pub math_usage: BTreeMap<String, u32>,
    pub export: ExportChoice,
}

/// The last choices in the dialog for PDF.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportChoice {
    /// Empty before the first export.
    pub dir: PathBuf,
    pub paper: String,
    pub margin_mm: f64,
    pub font_size: f64,
    pub page_numbers: bool,
    pub title: bool,
}

impl Default for ExportChoice {
    fn default() -> Self {
        Self {
            dir: PathBuf::new(),
            paper: "A4".into(),
            margin_mm: 20.,
            font_size: 11.,
            page_numbers: true,
            title: true,
        }
    }
}

const FOLDERS: usize = 20;

impl Session {
    /// Puts away the current folder and takes out what is known about `root`.
    pub fn enter(&mut self, root: &Path) {
        if self.current.vault.as_deref() == Some(root) {
            return;
        }
        let is_wanted = |folder: &Folder| folder.vault.as_deref() == Some(root);
        let next = self.folders.iter().position(is_wanted);
        let next = next.map(|ix| self.folders.remove(ix)).unwrap_or_default();
        let old = std::mem::replace(&mut self.current, next);
        if old.vault.is_some() {
            self.folders.insert(0, old);
            self.folders.truncate(FOLDERS);
        }
    }

    pub fn load() -> Self {
        session_path()
            .and_then(|path| fs::read_to_string(path).ok())
            .and_then(|text| toml::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let path = session_path().ok_or("chybí domovská složka")?;
        let text = toml::to_string(self).map_err(|error| error.to_string())?;
        path.parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| crate::disk::write_atomic(&path, text.as_bytes()))
            .map_err(|error| error.to_string())
    }
}

fn session_path() -> Option<PathBuf> {
    Some(dir("XDG_CACHE_HOME", ".cache")?.join("session.toml"))
}

fn dir(variable: &str, fallback: &str) -> Option<PathBuf> {
    env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(fallback)))
        .map(|base| base.join(APP_NAME))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_config_uses_defaults_and_typos_are_reported() {
        let config: Config = toml::from_str("font_size = 18\n[keys]\nsave = \"ctrl-s\"").unwrap();
        assert_eq!(config.font_size, 18.);
        assert_eq!(config.autosave_ms, 1000);
        assert_eq!(config.keys["save"], "ctrl-s");
        assert!(toml::from_str::<Config>("fontsize = 18").is_err());
    }

    #[test]
    fn folders_are_remembered() {
        // Written by a version that knew only one.
        let text = "vault = \"/a\"\ntabs = [\"/a/x.md\"]\n[math_usage]\nalpha = 2\n";
        let mut session: Session = toml::from_str(text).unwrap();
        session.enter(Path::new("/b"));
        assert_eq!(session.current, Folder::default());
        session.current.vault = Some("/b".into());
        let text = toml::to_string(&session).unwrap();
        assert_eq!(toml::from_str::<Session>(&text).unwrap(), session);
        session.enter(Path::new("/a"));
        assert_eq!(session.current.tabs, [Path::new("/a/x.md")]);
        assert_eq!(session.folders.len(), 1);
        assert_eq!(session.math_usage["alpha"], 2);
    }

    #[test]
    fn folders_can_choose_synchronization() {
        let change = Change {
            table: "auto_sync",
            key: "/home/a/můj web/content".into(),
            value: Some(Setting::Flag(false)),
        };
        let (config, _) = apply("[sync]\ndelay_s = 30\n", &[change]).unwrap();
        assert!(!config.auto_sync["/home/a/můj web/content"]);
    }

    #[test]
    fn changes_keep_the_rest_of_the_file() {
        let change = |table, key: &str, value| Change {
            table,
            key: key.into(),
            value,
        };
        let text = "# moje\nfont_size = 18 # větší\n\n[keys]\n# hledání\nsave = \"ctrl-s\"\n";
        let changes = [
            change("", "font_size", Some(Setting::Number(15.5))),
            change("", "tasks", Some(Setting::Text("úkoly \"nové\"".into()))),
            change("keys", "bold", Some(Setting::Text("ctrl-g".into()))),
            change("sync", "enabled", Some(Setting::Flag(false))),
            change("sync", "delay_s", Some(Setting::Whole(5))),
            change("math", "menu", None),
        ];
        let (config, new) = apply(text, &changes).unwrap();
        assert_eq!(
            new,
            "# moje\nfont_size = 15.5 # větší\ntasks = 'úkoly \"nové\"'\n\n\
             [keys]\n# hledání\nsave = \"ctrl-s\"\nbold = \"ctrl-g\"\n\n\
             [sync]\nenabled = false\ndelay_s = 5\n"
        );
        assert_eq!((config.font_size, config.sync.delay_s), (15.5, 5));
        let (config, new) = apply(&new, &[change("keys", "save", None)]).unwrap();
        assert!(!new.contains("save") && config.keys.len() == 1);
        assert_eq!(apply(text, &[]).unwrap().1, text);
        assert!(apply("font_size = ", &changes).is_err());
        assert!(apply("neznámé = 1", &changes).is_err());
        assert!(apply("sync = 1", &changes).is_err());
    }
}
