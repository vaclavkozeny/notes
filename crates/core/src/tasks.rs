//! Tasks in the format of the Obsidian plugin TaskNotes: one note per task,
//! everything in its frontmatter.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use jiff::ZonedDateTime;
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;

use crate::disk::{self, Fingerprint};
use crate::frontmatter::{EditError, Frontmatter, Raw, encode};
use crate::vault::{FileKind, file_kind};

pub const OPEN: &str = "open";
pub const IN_PROGRESS: &str = "in-progress";
pub const DONE: &str = "done";

/// Shown length of tasks without `timeEstimate`.
pub const DEFAULT_MINUTES: u32 = 60;

/// Keys with their new values; `None` removes the key.
pub type Fields = Vec<(&'static str, Option<String>)>;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum When {
    #[default]
    None,
    At {
        date: Date,
        time: Option<Time>,
        text: String,
    },
    Invalid(String),
}

impl When {
    fn parse(text: &str) -> Self {
        let at = |date, time| Self::At {
            date,
            time,
            text: text.to_owned(),
        };
        if let (10, Ok(date)) = (text.len(), text.parse()) {
            return at(date, None);
        }
        // With an offset it is a moment, shown in the local time.
        if let Ok(moment) = text.parse::<jiff::Timestamp>() {
            let local = moment.to_zoned_datetime(TimeZone::system()).datetime();
            return at(local.date(), Some(local.time()));
        }
        match text.parse::<DateTime>() {
            Ok(local) if text.len() > 10 => at(local.date(), Some(local.time())),
            _ => Self::Invalid(text.to_owned()),
        }
    }

    pub fn date(&self) -> Option<Date> {
        match self {
            Self::At { date, .. } => Some(*date),
            _ => None,
        }
    }

    pub fn time(&self) -> Option<Time> {
        match self {
            Self::At { time, .. } => *time,
            _ => None,
        }
    }

    /// Value for the file. An unchanged time keeps its original notation.
    pub fn moved_to(&self, date: Date, time: Option<Time>) -> String {
        if let Self::At {
            time: old, text, ..
        } = self
            && *old == time
            && text.parse::<jiff::Timestamp>().is_err()
        {
            return format!("{date}{}", &text[10..]);
        }
        match time {
            None => date.to_string(),
            Some(time) => format!("{date}T{:02}:{:02}", time.hour(), time.minute()),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Task {
    pub path: PathBuf,
    pub title: String,
    /// The title is a property, not the name of the file.
    pub has_title: bool,
    /// Value from the file; a missing one means `open`.
    pub status: String,
    pub priority: Option<String>,
    pub scheduled: When,
    pub due: When,
    /// Minutes.
    pub estimate: Option<u32>,
    pub completed: Option<Date>,
    pub category: Option<String>,
    pub color: Option<String>,
    /// Repeats, so it must not be moved or completed here.
    pub recurring: bool,
}

impl Task {
    /// `None` when the note is not a task.
    pub fn parse(path: &Path, text: &str) -> Option<Self> {
        let properties = Frontmatter::parse(text)?;
        let is_task = |tag: &String| tag.trim_start_matches('#').eq_ignore_ascii_case("task");
        if !properties.list("tags").iter().any(is_task) {
            return None;
        }
        let mut task = Self {
            path: path.to_path_buf(),
            title: stem(path),
            status: OPEN.into(),
            recurring: properties.has("recurrence")
                && (properties.scalar("recurrence").is_some()
                    || properties.raw("recurrence").is_err()),
            ..Self::default()
        };
        for key in [
            "title",
            "status",
            "priority",
            "scheduled",
            "due",
            "timeEstimate",
            "completedDate",
            "category",
            "color",
        ] {
            let value = properties.scalar(key);
            // A date written as a list or a block is wrong, not missing.
            let value = value.or_else(|| {
                let is_broken = matches!(key, "scheduled" | "due") && properties.raw(key).is_err();
                is_broken.then(|| "nečitelný zápis".to_owned())
            });
            if value.is_some() {
                task.set(key, value.as_deref());
            }
        }
        Some(task)
    }

    /// Mirrors a change of the file.
    pub fn set(&mut self, key: &str, value: Option<&str>) {
        let owned = value.map(str::to_owned);
        let when = || value.map_or(When::None, When::parse);
        match key {
            "title" => {
                self.has_title = value.is_some();
                self.title = owned.unwrap_or_else(|| stem(&self.path));
            }
            // TaskNotes supports checkboxes as a status.
            "status" => {
                self.status = match value {
                    None | Some("false") => OPEN.into(),
                    Some("true") => DONE.into(),
                    Some(other) => other.into(),
                }
            }
            "priority" => self.priority = owned,
            "scheduled" => self.scheduled = when(),
            "due" => self.due = when(),
            "timeEstimate" => {
                self.estimate = value
                    .and_then(|value| value.parse::<f64>().ok())
                    .filter(|minutes| *minutes >= 1. && *minutes < 1e6)
                    .map(|minutes| minutes as u32);
            }
            "completedDate" => self.completed = when().date(),
            "category" => self.category = owned,
            "color" => self.color = owned,
            _ => {}
        }
    }

    pub fn is_done(&self) -> bool {
        self.status == DONE
    }

    /// Unreadable dates, shown to the user.
    pub fn problem(&self) -> Option<String> {
        match (&self.scheduled, &self.due) {
            (When::Invalid(text), _) => Some(format!("Neplatné datum scheduled: {text}")),
            (_, When::Invalid(text)) => Some(format!("Neplatný termín due: {text}")),
            _ => None,
        }
    }

    pub fn is_late(&self, today: Date) -> bool {
        let limit = self.due.date().or(self.scheduled.date());
        !self.is_done() && limit.is_some_and(|date| date < today)
    }

    pub fn length(&self) -> u32 {
        self.estimate.unwrap_or(DEFAULT_MINUTES)
    }

    fn priority_rank(&self) -> u8 {
        match self.priority.as_deref() {
            Some("high") => 3,
            Some("normal") => 2,
            Some("low") => 1,
            _ => 0,
        }
    }

    /// Order in lists: by date, tasks without one are last.
    pub fn sort_key(&self) -> impl Ord + use<> {
        let date = self.scheduled.date();
        (
            date.is_none(),
            date,
            self.scheduled.time(),
            Reverse(self.priority_rank()),
            self.title.to_lowercase(),
            self.path.clone(),
        )
    }

    pub fn move_to(&self, date: Date, time: Option<Time>) -> Fields {
        vec![("scheduled", Some(self.scheduled.moved_to(date, time)))]
    }

    pub fn change_status(&self, status: &str, today: Date) -> Fields {
        if self.status == status {
            return Vec::new();
        }
        let mut fields = vec![("status", Some(status.to_owned()))];
        if status == DONE {
            fields.push(("completedDate", Some(today.to_string())));
        } else {
            fields.push(("completedDate", None));
        }
        fields
    }
}

fn stem(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name.strip_suffix(".md").unwrap_or(&name).to_owned()
}

/// The same format as TaskNotes: local time with milliseconds and an offset.
pub fn timestamp(now: &ZonedDateTime) -> String {
    now.strftime("%Y-%m-%dT%H:%M:%S.%3f%:z").to_string()
}

#[derive(Debug, thiserror::Error)]
pub enum TaskError {
    #[error(transparent)]
    Edit(#[from] EditError),
    #[error(transparent)]
    Save(#[from] disk::SaveError),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("úkol se mezitím změnil")]
    Changed,
}

/// Finished change, everything needed to take it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub path: PathBuf,
    before: Vec<(&'static str, Raw)>,
    after: Vec<(&'static str, Raw)>,
}

fn write_raw(
    path: &Path,
    now: &ZonedDateTime,
    changes: impl FnOnce(&Frontmatter) -> Result<Vec<(&'static str, Raw)>, TaskError>,
) -> Result<Applied, TaskError> {
    let text = disk::read_text(path)?;
    let properties = Frontmatter::parse(&text).ok_or(EditError::Missing)?;
    let after = changes(&properties)?;
    let mut before = Vec::new();
    for (key, _) in &after {
        before.push((*key, properties.raw(key)?));
    }
    if before != after {
        let modified = encode(&timestamp(now), properties.raw("dateModified")?.as_deref());
        let mut all: Vec<(&str, Raw)> = after.clone();
        all.push(("dateModified", Some(modified)));
        let new = properties.edit(&all)?;
        disk::save(path, &new, Fingerprint::of(text.as_bytes()))?;
    }
    Ok(Applied {
        path: path.to_path_buf(),
        before,
        after,
    })
}

/// Writes the fields and `dateModified`, nothing else.
pub fn write(path: &Path, fields: &Fields, now: &ZonedDateTime) -> Result<Applied, TaskError> {
    write_raw(path, now, |properties| {
        let mut raw = Vec::new();
        for (key, value) in fields {
            let old = properties.raw(key)?;
            let value = value.as_ref().map(|value| encode(value, old.as_deref()));
            raw.push((*key, value));
        }
        Ok(raw)
    })
}

/// Takes a change back unless somebody changed the same keys since then.
pub fn undo(applied: &Applied, now: &ZonedDateTime) -> Result<Applied, TaskError> {
    write_raw(&applied.path, now, |properties| {
        for (key, value) in &applied.after {
            if properties.raw(key)? != *value {
                return Err(TaskError::Changed);
            }
        }
        Ok(applied.before.clone())
    })
}

/// Creates a note for a new task. A taken name gets `-2`, `-3`…
pub fn create(
    dir: &Path,
    title: &str,
    fields: &Fields,
    now: &ZonedDateTime,
) -> io::Result<PathBuf> {
    let title = title.trim();
    if title.is_empty() {
        let error = "název úkolu je prázdný";
        return Err(io::Error::new(ErrorKind::InvalidInput, error));
    }
    // Characters that would break links or the file system.
    let name: String = title
        .chars()
        .map(|c| {
            if "/\\:[]#^|\0\n\r\t".contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut name = name.trim_start_matches('.').to_owned();
    while name.len() > 200 {
        name.pop();
    }
    let name = match name.trim() {
        "" => "Úkol",
        name => name,
    };
    for number in 1.. {
        let stem = match number {
            1 => name.to_owned(),
            _ => format!("{name}-{number}"),
        };
        let path = dir.join(format!("{stem}.md"));
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        let mut text = String::from("---\n");
        let mut line = |key: &str, value: &str| {
            text.push_str(&format!("{key}: {}\n", encode(value, None)));
        };
        if stem != title {
            line("title", title);
        }
        for (key, value) in fields {
            if let Some(value) = value {
                line(key, value);
            }
        }
        line("dateCreated", &timestamp(now));
        line("dateModified", &timestamp(now));
        text.push_str("tags:\n  - task\n---\n\n");
        let written = file
            .write_all(text.as_bytes())
            .and_then(|()| file.sync_all());
        if let Err(error) = written {
            let _ = fs::remove_file(&path);
            return Err(error);
        }
        return Ok(path);
    }
    unreachable!("the loop ends with a free name")
}

/// Remembers parsed notes, so that only changed ones are read again.
#[derive(Default)]
pub struct Index {
    notes: HashMap<PathBuf, (SystemTime, u64, Option<Task>)>,
}

impl Index {
    pub fn update(&mut self, files: &[PathBuf]) -> Vec<Task> {
        let mut notes = HashMap::with_capacity(self.notes.len());
        let mut tasks = Vec::new();
        for path in files.iter().filter(|p| file_kind(p) == FileKind::Note) {
            let Ok(metadata) = fs::metadata(path) else {
                continue;
            };
            let time = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let len = metadata.len();
            let known = self.notes.remove(path);
            let task = match known {
                Some((old_time, old_len, task)) if (old_time, old_len) == (time, len) => task,
                _ => read_properties(path).and_then(|text| Task::parse(path, &text)),
            };
            tasks.extend(task.clone());
            notes.insert(path.clone(), (time, len, task));
        }
        self.notes = notes;
        tasks
    }
}

/// Reads long notes only until the end of their frontmatter.
fn read_properties(path: &Path) -> Option<String> {
    const START: u64 = 4096;
    let mut file = File::open(path).ok()?;
    let mut bytes = Vec::new();
    Read::by_ref(&mut file)
        .take(START)
        .read_to_end(&mut bytes)
        .ok()?;
    let start = String::from_utf8_lossy(&bytes);
    if !start.trim_start_matches('\u{feff}').starts_with("---") {
        return None;
    }
    if bytes.len() < START as usize || Frontmatter::parse(&start).is_some() {
        return Some(start.into_owned());
    }
    file.read_to_end(&mut bytes).ok()?;
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    const FIXTURE: &str =
        include_str!("../../../fixtures/vault/_todo/tasks/Matematika - desetiminutovka.md");

    fn now() -> ZonedDateTime {
        "2026-12-29T09:05:07.042+01:00[Europe/Prague]"
            .parse()
            .unwrap()
    }

    /// Lines that differ, as `-old` and `+new`.
    fn diff(old: &str, new: &str) -> Vec<String> {
        let missing = |from: &str, other: &str, sign: char| -> Vec<String> {
            let other: Vec<_> = other.lines().collect();
            let lines = from.lines().filter(|line| !other.contains(line));
            lines.map(|line| format!("{sign}{line}")).collect()
        };
        [missing(old, new, '-'), missing(new, old, '+')].concat()
    }

    fn file(text: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Úkol.md");
        fs::write(&path, text).unwrap();
        (dir, path)
    }

    #[test]
    fn real_task() {
        let task = Task::parse(Path::new("a/Matematika - desetiminutovka.md"), FIXTURE).unwrap();
        assert_eq!(task.title, "Matematika - desetiminutovka");
        assert_eq!(task.scheduled.date(), Some(date(2026, 11, 4)));
        assert_eq!(task.scheduled.time(), None);
        assert_eq!(task.completed, Some(date(2026, 11, 4)));
        assert!(task.is_done() && !task.recurring && task.problem().is_none());
        assert!(Task::parse(Path::new("a.md"), "---\ntags: [x]\n---\n").is_none());
        assert!(Task::parse(Path::new("a.md"), "#task\n").is_none());
    }

    #[test]
    fn moving_changes_only_the_date() {
        let (_dir, path) = file(FIXTURE);
        let task = Task::parse(&path, FIXTURE).unwrap();
        let applied = write(&path, &task.move_to(date(2026, 12, 30), None), &now()).unwrap();
        let new = fs::read_to_string(&path).unwrap();
        assert_eq!(
            diff(FIXTURE, &new),
            [
                "-scheduled: 2026-11-04",
                "-dateModified: 2026-11-08T15:31:43.815+01:00",
                "+scheduled: 2026-12-30",
                "+dateModified: 2026-12-29T09:05:07.042+01:00",
            ]
        );
        undo(&applied, &now()).unwrap();
        let back = fs::read_to_string(&path).unwrap();
        assert_eq!(
            diff(FIXTURE, &back),
            [
                "-dateModified: 2026-11-08T15:31:43.815+01:00",
                "+dateModified: 2026-12-29T09:05:07.042+01:00",
            ]
        );
        // The same day writes nothing.
        write(&path, &task.move_to(date(2026, 11, 4), None), &now()).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), back);
    }

    #[test]
    fn completing_and_returning() {
        let (_dir, path) = file(FIXTURE);
        let task = Task::parse(&path, FIXTURE).unwrap();
        let today = date(2026, 12, 29);
        let applied = write(&path, &task.change_status(OPEN, today), &now()).unwrap();
        let opened = fs::read_to_string(&path).unwrap();
        assert!(opened.contains("status: open\n") && !opened.contains("completedDate"));
        let task = Task::parse(&path, &opened).unwrap();
        write(&path, &task.change_status(DONE, today), &now()).unwrap();
        let done = fs::read_to_string(&path).unwrap();
        assert!(done.contains("completedDate: 2026-12-29\n---\n\nLineární"));
        // Somebody else has changed the task since the first move.
        assert!(matches!(undo(&applied, &now()), Err(TaskError::Changed)));
        assert_eq!(fs::read_to_string(&path).unwrap(), done);
    }

    #[test]
    fn times_keep_their_notation() {
        let day = date(2026, 1, 2);
        let nine = Some(Time::constant(9, 0, 0, 0));
        let moved = |text: &str, time| When::parse(text).moved_to(day, time);
        assert_eq!(moved("2025-05-05T09:00", nine), "2026-01-02T09:00");
        assert_eq!(moved("2025-05-05T09:00:00", nine), "2026-01-02T09:00:00");
        assert_eq!(moved("2025-05-05T10:30:00", nine), "2026-01-02T09:00");
        assert_eq!(moved("2025-05-05", nine), "2026-01-02T09:00");
        assert_eq!(moved("2025-05-05T09:00", None), "2026-01-02");
        assert_eq!(When::None.moved_to(day, None), "2026-01-02");
        assert!(matches!(When::parse("2026-13-01"), When::Invalid(_)));
        assert!(matches!(When::parse("zítra"), When::Invalid(_)));
        assert!(matches!(
            When::parse("2025-05-05T08:00:00Z"),
            When::At { .. }
        ));
    }

    #[test]
    fn unknown_and_wrong_values_are_kept_visible() {
        let text = "---\ntags: task\nstatus: čeká\nscheduled: příští týden\ntimeEstimate: -5\n\
                    recurrence: FREQ=DAILY\ncategory: skola\n---\n";
        let task = Task::parse(Path::new("x.md"), text).unwrap();
        assert_eq!(task.status, "čeká");
        assert!(!task.is_done() && task.recurring && task.estimate.is_none());
        assert!(task.problem().unwrap().contains("příští týden"));
        let bare = Task::parse(Path::new("x.md"), "---\ntags: [task]\nstatus:\n---\n").unwrap();
        assert_eq!((bare.status.as_str(), bare.recurring), (OPEN, false));
        let checkbox = "---\ntags: [task]\nstatus: true\n---\n";
        assert!(Task::parse(Path::new("x.md"), checkbox).unwrap().is_done());
    }

    #[test]
    fn new_tasks_never_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let fields: Fields = vec![
            ("status", Some("open".into())),
            ("priority", None),
            ("scheduled", Some("2026-12-30T10:00".into())),
        ];
        let first = create(dir.path(), "Úkol", &fields, &now()).unwrap();
        let second = create(dir.path(), "Úkol", &fields, &now()).unwrap();
        let odd = create(dir.path(), "a/b: [c]", &fields, &now()).unwrap();
        assert_eq!(second.file_name().unwrap(), "Úkol-2.md");
        assert_eq!(odd.file_name().unwrap(), "a b c.md");
        assert_eq!(
            fs::read_to_string(&first).unwrap(),
            "---\nstatus: open\nscheduled: 2026-12-30T10:00\n\
             dateCreated: 2026-12-29T09:05:07.042+01:00\n\
             dateModified: 2026-12-29T09:05:07.042+01:00\ntags:\n  - task\n---\n\n"
        );
        let mut index = Index::default();
        let files = [first.clone(), second, odd];
        let titles: Vec<_> = index.update(&files).into_iter().map(|t| t.title).collect();
        assert_eq!(titles, ["Úkol", "Úkol", "a/b: [c]"]);
        write(&first, &vec![("status", Some("done".into()))], &now()).unwrap();
        assert!(index.update(&files)[0].is_done());
        assert_eq!(index.update(&files[1..]).len(), 2);
        assert!(create(dir.path(), "  ", &fields, &now()).is_err());
    }
}
