//! Numbers in the bottom bar: length of the note and the time.

use std::time::Duration;

use gpui::{AppContext, Context, EntityId, Task};
use jiff::ZonedDateTime;

use crate::workspace::Workspace;

/// Counting waits for a pause in writing.
const DELAY: Duration = Duration::from_millis(200);

#[derive(Default)]
pub(crate) struct Counts {
    /// Note and its revision these numbers belong to.
    of: Option<(EntityId, u64)>,
    words: usize,
    characters: usize,
    running: Option<Task<()>>,
}

/// Words and characters without properties at the beginning and line breaks.
fn count(text: &str) -> (usize, usize) {
    let body = text
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
        .map_or(text, |(_, body)| body);
    let is_word = |word: &&str| word.contains(char::is_alphanumeric);
    let words = body.split_whitespace().filter(is_word).count();
    let characters = body.chars().filter(|c| !matches!(c, '\n' | '\r')).count();
    (words, characters)
}

pub(crate) fn time() -> String {
    ZonedDateTime::now().strftime("%H:%M").to_string()
}

impl Workspace {
    /// Words and characters of a note; starts counting when they are old.
    pub(crate) fn counts(&mut self, ix: usize, cx: &mut Context<Self>) -> Option<(usize, usize)> {
        let document = &self.documents[ix];
        document.editor()?;
        let now = (document.id(), document.revision(cx));
        let counts = &mut self.counts;
        if counts.of != Some(now) && counts.running.is_none() {
            let is_other = counts.of.is_none_or(|(id, _)| id != now.0);
            let delay = if is_other { Duration::ZERO } else { DELAY };
            counts.running = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(delay).await;
                let read = this.update(cx, |this, cx| {
                    let ix = this.document_index(now.0)?;
                    let document = &this.documents[ix];
                    let text = document.editor()?.read(cx).text().to_owned();
                    Some((document.revision(cx), text))
                });
                let result = match read {
                    Ok(Some((revision, text))) => {
                        let work = cx.background_spawn(async move { count(&text) });
                        Some((revision, work.await))
                    }
                    _ => None,
                };
                let _ = this.update(cx, |this, cx| {
                    this.counts.running = None;
                    if let Some((revision, (words, characters))) = result {
                        this.counts.of = Some((now.0, revision));
                        this.counts.words = words;
                        this.counts.characters = characters;
                    }
                    cx.notify();
                });
            }));
        }
        let is_known = counts.of.is_some_and(|(id, _)| id == now.0);
        is_known.then_some((counts.words, counts.characters))
    }

    /// Repaints the clock when the minute changes.
    pub(crate) fn start_clock(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let now = ZonedDateTime::now();
                let rest = 60_000 - now.second() as u64 * 1000 - now.millisecond() as u64;
                let timer = cx
                    .background_executor()
                    .timer(Duration::from_millis(rest + 20));
                timer.await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counting() {
        assert_eq!(count(""), (0, 0));
        assert_eq!(count("---\ntags: a\n---\nJeden  dva\n- tři\n"), (3, 15));
        assert_eq!(count("---\nbez konce"), (2, 12));
    }
}
