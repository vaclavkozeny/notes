//! Background thread that decides what to do and reports the state.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, PoisonError, RwLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use crate::command::Interrupt;
use crate::repository::{Blocked, Error, Repository};
use crate::schedule::Schedule;

const LOG_LENGTH: usize = 200;
/// Someone else may push between our fetch and push.
const ATTEMPTS: usize = 3;

/// Held for writing while git replaces files in the work tree. Whoever reads
/// or saves them holds it for reading and never sees a half-finished state.
pub type WorkTreeLock = Arc<RwLock<()>>;

#[derive(Debug, Clone)]
pub struct Options {
    /// Otherwise git is touched only by `sync_now`.
    pub automatic: bool,
    /// Commit after this long without a change…
    pub delay: Duration,
    /// …but at the latest this long after the first one.
    pub max_delay: Duration,
    /// Larger files are not committed.
    pub max_file_size: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            automatic: true,
            delay: Duration::from_secs(60),
            max_delay: Duration::from_secs(600),
            max_file_size: 50 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// The first check has not finished yet.
    Starting,
    /// Not a git repository.
    Off,
    /// Everything is on the remote.
    Synced,
    /// Changes wait for the next commit or push.
    Pending,
    Running,
    Offline,
    /// The branch has no remote counterpart.
    LocalOnly,
    Error(String),
    Blocked(Blocked),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub state: State,
    pub last_push: Option<SystemTime>,
    /// Files too large to be committed.
    pub skipped: Vec<PathBuf>,
    pub log: VecDeque<(SystemTime, String)>,
    /// Root of the repository.
    pub root: Option<PathBuf>,
    /// Commits made since the start.
    pub commits: usize,
}

enum Command {
    Changed,
    /// With the message for the commit.
    Sync(Option<String>),
    Close(Sender<()>),
}

/// Dropping it stops the thread without the final push.
pub struct Engine {
    commands: Sender<Command>,
    interrupt: Interrupt,
}

impl Engine {
    /// `on_status` is called from the background thread.
    pub fn start(
        work_root: PathBuf,
        options: Options,
        work_tree: WorkTreeLock,
        on_status: impl Fn(Status) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (commands, receiver) = mpsc::channel();
        let interrupt = Interrupt::default();
        let worker = Worker {
            schedule: Schedule::new(options.delay, options.max_delay),
            work_root,
            options,
            work_tree,
            interrupt: interrupt.clone(),
            on_status: Box::new(on_status),
            message: None,
            diverged: false,
            problem: None,
            status: Status {
                state: State::Starting,
                last_push: None,
                skipped: Vec::new(),
                log: VecDeque::new(),
                root: None,
                commits: 0,
            },
        };
        thread::Builder::new()
            .name("git-sync".into())
            .spawn(move || worker.run(receiver))?;
        Ok(Self {
            commands,
            interrupt,
        })
    }

    /// Something in the work root changed.
    pub fn changed(&self) {
        let _ = self.commands.send(Command::Changed);
    }

    /// An empty message is replaced by the usual one.
    pub fn sync_now(&self, message: &str) {
        let message = Some(message.trim().to_owned()).filter(|text| !text.is_empty());
        let _ = self.commands.send(Command::Sync(message));
    }

    /// Commits and tries to push within `limit`. The receiver gets a message
    /// or is disconnected when it is done.
    pub fn close(&self, limit: Duration) -> Receiver<()> {
        let (sender, receiver) = mpsc::channel();
        self.interrupt.set(Instant::now() + limit);
        let _ = self.commands.send(Command::Close(sender));
        receiver
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reason {
    /// Look at the remote; local changes wait for their time.
    Start,
    Scheduled,
    Manual,
    Close,
}

struct Worker {
    work_root: PathBuf,
    options: Options,
    work_tree: WorkTreeLock,
    interrupt: Interrupt,
    schedule: Schedule,
    status: Status,
    on_status: Box<dyn Fn(Status) + Send>,
    /// Written by the user for the coming commit.
    message: Option<String>,
    /// Only a person can continue; meanwhile we just commit.
    diverged: bool,
    /// Result of the last failed attempt, shown until the next one.
    problem: Option<State>,
}

impl Worker {
    fn run(mut self, commands: Receiver<Command>) {
        self.cycle(Reason::Start);
        loop {
            let next = self.schedule.next().filter(|_| self.options.automatic);
            let command = match next {
                Some(at) => commands.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => commands.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match command {
                Ok(Command::Changed) => self.on_change(),
                Ok(Command::Sync(message)) => {
                    self.message = message;
                    self.cycle(Reason::Manual);
                    self.message = None;
                }
                Ok(Command::Close(done)) => {
                    if self.options.automatic {
                        self.cycle(Reason::Close);
                    }
                    let _ = done.send(());
                    return;
                }
                Err(RecvTimeoutError::Timeout) => self.cycle(Reason::Scheduled),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn on_change(&mut self) {
        if self.status.state == State::Off {
            return;
        }
        self.schedule.changed(Instant::now());
        if matches!(self.status.state, State::Synced) {
            self.set_state(State::Pending);
        }
    }

    fn set_state(&mut self, state: State) {
        self.status.state = state;
        (self.on_status)(self.status.clone());
    }

    fn log(&mut self, text: impl Into<String>) {
        let text = hide_credentials(&text.into());
        // Repeated attempts would push out everything interesting.
        if self
            .status
            .log
            .back()
            .is_some_and(|(_, last)| *last == text)
        {
            self.status.log.pop_back();
        }
        if self.status.log.len() == LOG_LENGTH {
            self.status.log.pop_front();
        }
        self.status.log.push_back((SystemTime::now(), text));
    }

    fn cycle(&mut self, reason: Reason) {
        if self.status.state == State::Off && reason != Reason::Manual {
            return;
        }
        if self.status.state != State::Starting {
            self.set_state(State::Running);
        }
        let result = self.synchronize(reason);
        let now = Instant::now();
        let state = match result {
            Ok(state) => {
                if self.problem.as_ref() != Some(&state) {
                    self.schedule.settled();
                    self.problem = None;
                }
                state
            }
            Err(Error::NotRepository) => {
                self.schedule.committed();
                State::Off
            }
            Err(Error::Blocked(blocked)) => {
                self.schedule.settled();
                self.schedule.committed();
                self.log(explain(&blocked));
                State::Blocked(blocked)
            }
            Err(Error::Offline(text)) => {
                self.schedule.failed(now);
                self.log(format!("Bez spojení: {text}"));
                State::Offline
            }
            Err(Error::Rejected) => {
                self.schedule.failed(now);
                self.log("Na remote stále přibývají změny, zkusím to později");
                State::Pending
            }
            Err(Error::Other(text)) => {
                self.schedule.failed(now);
                let text = hide_credentials(&text);
                self.log(format!("Chyba: {text}"));
                State::Error(text)
            }
        };
        if self.schedule.is_waiting(now) {
            self.problem = Some(state.clone());
        }
        self.set_state(state);
    }

    fn synchronize(&mut self, reason: Reason) -> Result<State, Error> {
        let repository = Repository::open(&self.work_root, self.interrupt.clone())?;
        self.status.root = Some(repository.root.clone());
        if reason == Reason::Start && !self.options.automatic {
            return self.look(&repository);
        }
        repository.check_untouched()?;

        if reason == Reason::Start {
            if repository.has_changes()? {
                self.schedule.changed(Instant::now());
            }
        } else {
            self.commit(&repository)?;
        }

        let Some(upstream) = repository.upstream() else {
            if self.status.state == State::Starting {
                self.log(
                    "Větev nesleduje žádnou vzdálenou, commituji jen lokálně. \
                     Zálohování zapne: git push -u origin HEAD",
                );
            }
            return Ok(State::LocalOnly);
        };
        if self.status.last_push.is_none() {
            self.status.last_push = repository.last_push();
        }
        let asked = matches!(reason, Reason::Start | Reason::Manual);
        if self.diverged && !asked {
            // Resolved by hand once the remote commits are part of ours.
            if repository.distance()?.behind > 0 {
                return Err(Error::Blocked(Blocked::Diverged));
            }
        }
        self.diverged = false;
        if reason == Reason::Scheduled
            && self.schedule.is_waiting(Instant::now())
            && let Some(problem) = &self.problem
        {
            return Ok(problem.clone());
        }

        let mut fetch = asked;
        for _ in 0..ATTEMPTS {
            if fetch {
                repository.fetch(&upstream)?;
                if reason == Reason::Start
                    && self.schedule.has_changes()
                    && repository.distance()?.behind > 0
                {
                    // The coming commit has to be first.
                    return Ok(State::Pending);
                }
                self.integrate(&repository)?;
            }
            if repository.distance()?.ahead == 0 {
                break;
            }
            match repository.push(&upstream) {
                Ok(()) => {
                    self.status.last_push = Some(SystemTime::now());
                    self.log("Odesláno na remote");
                    break;
                }
                // There may be no time left to finish a rebase.
                Err(Error::Rejected) if reason != Reason::Close => fetch = true,
                Err(error) => return Err(error),
            }
        }
        if repository.distance()?.ahead > 0 {
            return Err(Error::Rejected);
        }
        Ok(if self.schedule.has_changes() {
            State::Pending
        } else {
            State::Synced
        })
    }

    /// Finds out the state without the network and without any change.
    fn look(&mut self, repository: &Repository) -> Result<State, Error> {
        if repository.has_changes()? {
            self.schedule.changed(Instant::now());
        }
        let is_ahead = match repository.upstream() {
            Some(_) => repository.distance()?.ahead > 0,
            None => return Ok(State::LocalOnly),
        };
        self.status.last_push = repository.last_push();
        Ok(if is_ahead || self.schedule.has_changes() {
            State::Pending
        } else {
            State::Synced
        })
    }

    fn commit(&mut self, repository: &Repository) -> Result<(), Error> {
        let committed = repository.commit(self.options.max_file_size, self.message.as_deref())?;
        self.schedule.committed();
        if committed.files > 0 {
            self.status.commits += 1;
            self.log(format!("Commit, počet souborů: {}", committed.files));
        }
        if committed.skipped != self.status.skipped {
            for path in &committed.skipped {
                self.log(format!(
                    "Soubor je moc velký, necommituji ho: {}",
                    path.display()
                ));
            }
            self.status.skipped = committed.skipped;
        }
        Ok(())
    }

    /// Takes over remote commits.
    fn integrate(&mut self, repository: &Repository) -> Result<(), Error> {
        let work_tree = self.work_tree.clone();
        let _guard = work_tree.write().unwrap_or_else(PoisonError::into_inner);
        let distance = repository.distance()?;
        if distance.behind == 0 {
            return Ok(());
        }
        if distance.ahead == 0 {
            repository.fast_forward()?;
        } else {
            let result = repository.rebase();
            self.diverged = result == Err(Error::Blocked(Blocked::Diverged));
            result?;
        }
        self.log(format!(
            "Převzato z remote, počet commitů: {}",
            distance.behind
        ));
        Ok(())
    }
}

fn explain(blocked: &Blocked) -> String {
    match blocked {
        Blocked::InProgress(what) => {
            format!("V repozitáři je rozdělaná operace ({what}), nezasahuji do něj")
        }
        Blocked::DetachedHead => "Repozitář není na žádné větvi, nezasahuji do něj".into(),
        Blocked::Diverged => {
            "Místní a vzdálené změny kolidují, rebase jsem vrátil zpět a dál commituji jen lokálně"
                .into()
        }
    }
}

/// Removes `user:password@` from addresses.
fn hide_credentials(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at + 3);
        out.push_str(before);
        let end = after
            .find(|c: char| c == '/' || c == '\'' || c == '"' || c.is_whitespace())
            .unwrap_or(after.len());
        let host = after[..end].rfind('@').map_or(0, |at| at + 1);
        out.push_str(&after[host..end]);
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_do_not_get_to_the_log() {
        assert_eq!(
            hide_credentials("unable to access 'https://me:tok@en@host.cz/a.git/': 403 a@b"),
            "unable to access 'https://host.cz/a.git/': 403 a@b"
        );
    }
}
