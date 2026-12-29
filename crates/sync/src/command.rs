//! Running `git` without prompts, with time limits and interruption.

use std::ffi::OsStr;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process_group};

const POLL: Duration = Duration::from_millis(15);
/// Time to clean up lock files after a polite request to stop.
const GRACE: Duration = Duration::from_secs(2);

/// Set when the application is closing: network operations end by then.
#[derive(Debug, Clone, Default)]
pub struct Interrupt(Arc<Mutex<Option<Instant>>>);

impl Interrupt {
    pub fn set(&self, deadline: Instant) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(deadline);
    }

    pub fn deadline(&self) -> Option<Instant> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// `git` could not be started.
    Start(String),
    /// Stopped after the time limit or because the application is closing.
    Stopped,
    /// Exit status other than zero.
    Exit { stdout: String, stderr: String },
}

impl Failure {
    pub fn text(&self) -> String {
        match self {
            Self::Start(error) => format!("git nejde spustit: {error}"),
            Self::Stopped => "operace překročila časový limit".into(),
            Self::Exit { stderr, stdout } if stderr.trim().is_empty() => stdout.trim().into(),
            Self::Exit { stderr, .. } => stderr.trim().into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Git {
    pub dir: PathBuf,
    pub ssh_command: String,
    pub interrupt: Interrupt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Never stopped: a killed commit or rebase would leave a mess.
    Local,
    /// Stopped after the limit; a killed fetch or push changes nothing.
    Network(Duration),
}

impl Git {
    pub fn local<S: AsRef<OsStr>>(&self, args: &[S]) -> Result<String, Failure> {
        self.run(Kind::Local, args, &[])
    }

    pub fn run<S: AsRef<OsStr>>(
        &self,
        kind: Kind,
        args: &[S],
        input: &[u8],
    ) -> Result<String, Failure> {
        let mut command = Command::new("git");
        command
            .current_dir(&self.dir)
            .arg("--literal-pathspecs")
            .args(args)
            .env("LC_ALL", "C")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_SSH_COMMAND", &self.ssh_command)
            // Credential helpers still work, only windows asking for a password do not.
            .env("GIT_ASKPASS", "true")
            .env("SSH_ASKPASS_REQUIRE", "never")
            .env("GIT_EDITOR", "true")
            .env("GIT_OPTIONAL_LOCKS", "0")
            // Libraries for our window are not meant for other programs.
            .env_remove("LD_LIBRARY_PATH")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // `git push` starts ssh; both have to be stopped together.
            .process_group(0);
        for name in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_OBJECT_DIRECTORY",
            "GIT_NAMESPACE",
            "GIT_PREFIX",
        ] {
            command.env_remove(name);
        }
        let mut child = command
            .spawn()
            .map_err(|error| Failure::Start(error.to_string()))?;
        let stdin = child.stdin.take();
        let input = input.to_vec();
        thread::spawn(move || {
            if let Some(mut stdin) = stdin {
                // Fails only when git ends early, which its status explains.
                let _ = stdin.write_all(&input);
            }
        });
        let stdout = collect(child.stdout.take());
        let stderr = collect(child.stderr.take());
        let status = match kind {
            Kind::Local => child
                .wait()
                .map_err(|error| Failure::Start(error.to_string()))?,
            Kind::Network(limit) => match self.wait(&mut child, limit) {
                Some(status) => status,
                None => return Err(Failure::Stopped),
            },
        };
        let text = |thread: thread::JoinHandle<Vec<u8>>| {
            String::from_utf8_lossy(&thread.join().unwrap_or_default()).into_owned()
        };
        let (stdout, stderr) = (text(stdout), text(stderr));
        if status.success() {
            Ok(stdout)
        } else {
            Err(Failure::Exit { stdout, stderr })
        }
    }

    fn wait(&self, child: &mut Child, limit: Duration) -> Option<std::process::ExitStatus> {
        let limit = Instant::now() + limit;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return Some(status),
                Ok(None) => {}
                Err(_) => return None,
            }
            let deadline = self.interrupt.deadline().map_or(limit, |at| at.min(limit));
            if Instant::now() >= deadline {
                stop(child);
                return None;
            }
            thread::sleep(POLL);
        }
    }
}

fn collect(stream: Option<impl Read + Send + 'static>) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut stream) = stream {
            let _ = stream.read_to_end(&mut bytes);
        }
        bytes
    })
}

fn stop(child: &mut Child) {
    let group = Pid::from_child(child);
    let _ = kill_process_group(group, Signal::TERM);
    let deadline = Instant::now() + GRACE;
    while Instant::now() < deadline {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        thread::sleep(POLL);
    }
    let _ = kill_process_group(group, Signal::KILL);
    let _ = child.wait();
}
