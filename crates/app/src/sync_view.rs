//! Presentation of the synchronization state.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::SystemTime;

use gpui::{IntoElement, div, prelude::*, px};
use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};
use notes_sync::{State, Status};

use crate::theme::{self, color};
use crate::ui;

const TERMINALS: &[&str] = &[
    "xdg-terminal-exec",
    "foot",
    "kitty",
    "alacritty",
    "ghostty",
    "wezterm",
    "konsole",
    "gnome-terminal",
    "xterm",
];

/// Text for the status bar and its color. Nothing without a repository.
pub fn summary(status: &Status, automatic: bool) -> Option<(String, u32)> {
    let last = status.last_push.map(time).unwrap_or_default();
    let (text, color) = match &status.state {
        State::Starting | State::Off => return None,
        State::Synced if !automatic => ("odesláno".into(), theme::MUTED),
        State::Pending if !automatic => ("neodeslané změny".into(), theme::GOLD),
        State::Synced => (format!("synchronizováno {last}"), theme::MUTED),
        State::Pending => (format!("čeká na sync, naposledy {last}"), theme::MUTED),
        State::Running => ("synchronizuji…".into(), theme::MUTED),
        State::Offline => (format!("offline, naposledy {last}"), theme::GOLD),
        State::LocalOnly if !automatic => ("bez remote".into(), theme::MUTED),
        State::LocalOnly => ("jen lokální commity".into(), theme::GOLD),
        State::Error(_) => (format!("chyba syncu, naposledy {last}"), theme::LOVE),
        State::Blocked(_) => ("sync stojí".into(), theme::LOVE),
    };
    let text = text.trim_end().trim_end_matches(", naposledy").to_owned();
    if status.skipped.is_empty() {
        return Some((text, color));
    }
    let files = ui::plural(status.skipped.len(), "soubor", "soubory", "souborů");
    Some((format!("{text} · {files} nad 50 MB mimo git"), theme::GOLD))
}

/// Newest entries first.
pub fn log(status: &Status) -> impl IntoElement + use<> {
    div()
        .id("sync-log")
        .max_h(px(360.))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_1()
        .when(status.log.is_empty(), |div| {
            div.child("Zatím se nic nestalo.")
        })
        .children(status.log.iter().rev().map(|(at, text)| {
            div()
                .flex()
                .gap_3()
                .child(
                    div()
                        .flex_none()
                        .text_color(color(theme::MUTED))
                        .child(time(*at)),
                )
                .child(div().flex_1().min_w_0().child(text.clone()))
        }))
}

/// Time of day, with the date if it was not today.
fn time(at: SystemTime) -> String {
    let Ok(at) = Timestamp::try_from(at) else {
        return String::new();
    };
    let at = at.to_zoned_datetime(TimeZone::system());
    let format = if at.date() == ZonedDateTime::now().date() {
        "%H:%M"
    } else {
        "%-d. %-m. %H:%M"
    };
    at.strftime(format).to_string()
}

pub fn open_terminal(configured: Option<&str>, dir: &Path) -> Result<(), String> {
    let environment = std::env::var("TERMINAL").ok();
    let candidates = configured
        .map(|terminal| vec![terminal])
        .unwrap_or_else(|| {
            let environment = environment.as_deref().filter(|name| !name.is_empty());
            environment
                .into_iter()
                .chain(TERMINALS.iter().copied())
                .collect()
        });
    for candidate in candidates {
        let mut words = candidate.split_whitespace();
        let Some(program) = words.next() else {
            continue;
        };
        let child = Command::new(program)
            .args(words)
            .current_dir(dir)
            // Libraries for our window are not meant for other programs.
            .env_remove("LD_LIBRARY_PATH")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn();
        if let Ok(mut child) = child {
            // Collects the exit status, otherwise a zombie would stay.
            std::thread::spawn(move || child.wait());
            return Ok(());
        }
    }
    Err("Nenašel jsem terminál. Nastav ho v config.toml: terminal = \"foot\"".into())
}
