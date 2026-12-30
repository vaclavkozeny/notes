//! Git operations the synchronization consists of.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::command::{Failure, Git, Interrupt, Kind};
use crate::diff::{FileChange, FileState};

const NETWORK_LIMIT: Duration = Duration::from_secs(120);

/// Why the synchronization stopped until the user acts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Blocked {
    /// Someone's unfinished merge, rebase and similar.
    InProgress(&'static str),
    DetachedHead,
    /// Local and remote changes collide.
    Diverged,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    NotRepository,
    Blocked(Blocked),
    /// The remote cannot be reached, worth trying later.
    Offline(String),
    /// The remote has commits we do not know.
    Rejected,
    Other(String),
}

impl From<Failure> for Error {
    fn from(failure: Failure) -> Self {
        Self::Other(failure.text())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Committed {
    pub files: usize,
    /// Too large to be committed.
    pub skipped: Vec<PathBuf>,
}

/// The branch on the remote that the current branch follows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upstream {
    remote: String,
    /// Full name on the remote, `refs/heads/…`.
    branch: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Distance {
    pub ahead: usize,
    pub behind: usize,
}

pub struct Repository {
    git: Git,
    pub root: PathBuf,
    git_dir: PathBuf,
    /// The folder whose changes are committed.
    work_root: PathBuf,
}

impl Repository {
    pub fn open(work_root: &Path, interrupt: Interrupt) -> Result<Self, Error> {
        let mut git = Git {
            dir: work_root.to_path_buf(),
            ssh_command: "ssh".into(),
            interrupt,
        };
        let line = |text: String| PathBuf::from(text.trim_end_matches('\n'));
        let root = match git.local(&["rev-parse", "--show-toplevel"]) {
            Ok(text) => line(text),
            Err(Failure::Exit { stderr, .. })
                if stderr.contains("not a git repository")
                    || stderr.contains("must be run in a work tree") =>
            {
                return Err(Error::NotRepository);
            }
            Err(failure) => return Err(failure.into()),
        };
        let git_dir = line(git.local(&["rev-parse", "--absolute-git-dir"])?);
        let ssh = std::env::var("GIT_SSH_COMMAND").ok().or_else(|| {
            let configured = git.local(&["config", "core.sshCommand"]).ok()?;
            Some(configured.trim().to_owned())
        });
        git.ssh_command = format!(
            "{} -oBatchMode=yes -oConnectTimeout=10",
            ssh.as_deref().unwrap_or("ssh")
        );
        git.dir = root.clone();
        Ok(Self {
            git,
            root,
            git_dir,
            work_root: work_root.to_path_buf(),
        })
    }

    /// Finds states in which the repository belongs to someone else.
    pub fn check_untouched(&self) -> Result<(), Error> {
        let states = [
            ("rebase-merge", "rebase"),
            ("rebase-apply", "rebase"),
            ("MERGE_HEAD", "merge"),
            ("CHERRY_PICK_HEAD", "cherry-pick"),
            ("REVERT_HEAD", "revert"),
            ("BISECT_LOG", "bisect"),
        ];
        for (file, name) in states {
            if self.git_dir.join(file).exists() {
                return Err(Error::Blocked(Blocked::InProgress(name)));
            }
        }
        if !self.git.local(&["ls-files", "--unmerged"])?.is_empty() {
            return Err(Error::Blocked(Blocked::InProgress("merge")));
        }
        if self.git.local(&["symbolic-ref", "-q", "HEAD"]).is_err() {
            return Err(Error::Blocked(Blocked::DetachedHead));
        }
        Ok(())
    }

    fn changes(&self) -> Result<Vec<Change>, Error> {
        let args = [
            "status",
            "--porcelain=v2",
            "-z",
            "--untracked-files=all",
            "--no-renames",
            "--",
        ];
        let mut args: Vec<OsString> = args.iter().map(OsString::from).collect();
        args.push(self.work_root.clone().into_os_string());
        Ok(parse_status(&self.git.local(&args)?))
    }

    pub fn has_changes(&self) -> Result<bool, Error> {
        Ok(self.changes()?.iter().any(Change::is_ours))
    }

    /// The same files that a commit would take, each of them once.
    pub fn changed_files(&self) -> Result<Vec<FileChange>, Error> {
        let mut files: BTreeMap<PathBuf, FileState> = BTreeMap::new();
        for change in self.changes()?.into_iter().filter(Change::is_ours) {
            files
                .entry(change.path)
                // Deleted in the index, but on the disk again.
                .and_modify(|state| *state = FileState::Modified)
                .or_insert(change.state);
        }
        let files = files.into_iter();
        Ok(files
            .map(|(path, state)| FileChange { path, state })
            .collect())
    }

    /// The last commit, or an empty tree before the first one.
    fn last_tree(&self) -> Result<String, Error> {
        if self
            .git
            .local(&["rev-parse", "-q", "--verify", "HEAD"])
            .is_ok()
        {
            return Ok("HEAD".into());
        }
        let hash = self.git.local(&["hash-object", "-t", "tree", "--stdin"])?;
        Ok(hash.trim().to_owned())
    }

    /// Between the last commit and the disk. `None` when git does not know the
    /// file at all.
    pub fn diff(&self, path: &Path) -> Result<Option<String>, Error> {
        let git = |options: &[&str], object: OsString| {
            let mut args: Vec<OsString> = options.iter().map(OsString::from).collect();
            args.extend([object, "--".into(), path.into()]);
            self.git.local(&args)
        };
        let tree = self.last_tree()?;
        let mut object = OsString::from(&tree);
        let is_in_index = !git(&["ls-files"], "--full-name".into())?.is_empty();
        if !is_in_index && self.root.join(path).symlink_metadata().is_ok() {
            if git(&["ls-tree", "--name-only"], object.clone())?.is_empty() {
                return Ok(None);
            }
            // Without the index, git would take the file for a deleted one.
            object.push(":");
            object.push(path);
        }
        let options = [
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--unified=3",
        ];
        Ok(Some(git(&options, object)?))
    }

    /// Commits everything that changed in the work root and nothing else, even
    /// if something outside is staged. Without a message it gets the time.
    pub fn commit(&self, max_size: u64, message: Option<&str>) -> Result<Committed, Error> {
        let mut result = Committed::default();
        let mut paths = BTreeSet::new();
        for change in self.changes()?.into_iter().filter(Change::is_ours) {
            let size = fs::symlink_metadata(self.root.join(&change.path)).map(|m| m.len());
            if size.is_ok_and(|size| size > max_size) {
                result.skipped.push(change.path);
            } else {
                paths.insert(change.path);
            }
        }
        if paths.is_empty() {
            return Ok(result);
        }
        let from_input = ["--pathspec-from-file=-", "--pathspec-file-nul"];
        let add = [&["add", "-A"][..], &from_input].concat();
        self.git.run(Kind::Local, &add, &join(&paths))?;
        // What was staged and deleted again is not a change any more.
        let staged = self.changes()?.into_iter().filter(|change| change.staged);
        let staged: BTreeSet<_> = staged
            .map(|change| change.path)
            .filter(|path| paths.contains(path))
            .collect();
        if staged.is_empty() {
            return Ok(result);
        }
        result.files = staged.len();
        let message = message.map(str::to_owned).unwrap_or_else(|| {
            let now = jiff::ZonedDateTime::now();
            let time = now.strftime("%Y-%m-%d %H:%M");
            format!("notes: {time} ({} souborů)", staged.len())
        });
        let commit = [&["commit", "-q", "-m", &message, "--only"][..], &from_input].concat();
        self.git.run(Kind::Local, &commit, &join(&staged))?;
        Ok(result)
    }

    pub fn upstream(&self) -> Option<Upstream> {
        let get = |args: &[&str]| {
            let text = self.git.local(args).ok()?;
            Some(text.trim().to_owned()).filter(|text| !text.is_empty())
        };
        // Also fails when the remote branch has never been fetched.
        get(&["rev-parse", "--symbolic-full-name", "@{upstream}"])?;
        let branch = get(&["symbolic-ref", "--short", "HEAD"])?;
        let remote = get(&["config", &format!("branch.{branch}.remote")])?;
        let merge = get(&["config", &format!("branch.{branch}.merge")])?;
        (remote != ".").then_some(Upstream {
            remote,
            branch: merge,
        })
    }

    pub fn distance(&self) -> Result<Distance, Error> {
        let text = self.git.local(&[
            "rev-list",
            "--left-right",
            "--count",
            "HEAD...@{upstream}",
            "--",
        ])?;
        let mut numbers = text.split_whitespace().map(str::parse);
        match (numbers.next(), numbers.next()) {
            (Some(Ok(ahead)), Some(Ok(behind))) => Ok(Distance { ahead, behind }),
            _ => Err(Error::Other(format!(
                "nečekaný výstup git rev-list: {text}"
            ))),
        }
    }

    pub fn fetch(&self, upstream: &Upstream) -> Result<(), Error> {
        self.network(NETWORK_LIMIT, &["fetch", "--quiet", "--", &upstream.remote])
    }

    /// An ordinary push: the remote refuses it if it has unknown commits.
    pub fn push(&self, upstream: &Upstream) -> Result<(), Error> {
        let target = format!("HEAD:{}", upstream.branch);
        self.network(
            NETWORK_LIMIT,
            &["push", "--porcelain", "--", &upstream.remote, &target],
        )
    }

    fn network(&self, limit: Duration, args: &[&str]) -> Result<(), Error> {
        match self.git.run(Kind::Network(limit), args, &[]) {
            Ok(_) => Ok(()),
            Err(Failure::Stopped) => Err(Error::Offline(Failure::Stopped.text())),
            Err(Failure::Exit { stdout, .. })
                if stdout.contains("[rejected]")
                    && (stdout.contains("(fetch first)")
                        || stdout.contains("(non-fast-forward)")) =>
            {
                Err(Error::Rejected)
            }
            Err(failure) => {
                let text = failure.text();
                if is_offline(&text) {
                    Err(Error::Offline(text))
                } else {
                    Err(Error::Other(text))
                }
            }
        }
    }

    /// Moves to the remote state when there is nothing of ours to add. Git
    /// refuses if that would overwrite an uncommitted change.
    pub fn fast_forward(&self) -> Result<(), Error> {
        self.git.local(&[
            "-c",
            "merge.autoStash=false",
            "merge",
            "--quiet",
            "--ff-only",
            "@{upstream}",
        ])?;
        Ok(())
    }

    /// Puts our commits on top of the remote ones. A collision leaves
    /// everything as it was.
    pub fn rebase(&self) -> Result<(), Error> {
        let result = self.git.local(&[
            "rebase",
            "--quiet",
            // Popping the stash could collide with what is being written.
            "--no-autostash",
            "--no-update-refs",
            "@{upstream}",
        ]);
        let Err(failure) = result else {
            return Ok(());
        };
        let started = ["rebase-merge", "rebase-apply"];
        if !started.iter().any(|dir| self.git_dir.join(dir).exists()) {
            // Refused before it began, usually because of uncommitted changes.
            return Err(failure.into());
        }
        self.git.local(&["rebase", "--abort"])?;
        Err(Error::Blocked(Blocked::Diverged))
    }

    /// From the reflog, so it is known also after a restart.
    pub fn last_push(&self) -> Option<SystemTime> {
        let text = self
            .git
            .local(&[
                "log",
                "-g",
                "-1",
                "--grep-reflog=update by push",
                "--format=%gd",
                "--date=unix",
                "@{upstream}",
                "--",
            ])
            .ok()?;
        let seconds = text.trim().rsplit_once("@{")?.1.strip_suffix('}')?;
        Some(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds.parse().ok()?))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Change {
    path: PathBuf,
    staged: bool,
    state: FileState,
}

impl Change {
    /// Leaves out other repositories inside and our unfinished writes.
    fn is_ours(&self) -> bool {
        let name = self.path.file_name().unwrap_or_default().as_bytes();
        let is_repository = self.path.as_os_str().as_bytes().ends_with(b"/");
        let is_temporary = name.starts_with(b".notes-") && name.ends_with(b".tmp");
        !is_repository && !is_temporary
    }
}

/// Parses `git status --porcelain=v2 -z --no-renames`.
fn parse_status(text: &str) -> Vec<Change> {
    text.split('\0')
        .filter_map(|record| {
            let (kind, rest) = record.split_once(' ')?;
            let (path, staged, state) = match kind {
                "1" => {
                    let state = match rest.get(..2)? {
                        letters if letters.contains('D') => FileState::Deleted,
                        letters if letters.starts_with('A') => FileState::Added,
                        _ => FileState::Modified,
                    };
                    (rest.splitn(8, ' ').nth(7)?, !rest.starts_with('.'), state)
                }
                "?" => (rest, false, FileState::Added),
                _ => return None,
            };
            Some(Change {
                path: path.into(),
                staged,
                state,
            })
        })
        .collect()
}

fn join(paths: &BTreeSet<PathBuf>) -> Vec<u8> {
    let mut bytes = Vec::new();
    for path in paths {
        bytes.extend(path.clone().into_os_string().into_vec());
        bytes.push(0);
    }
    bytes
}

fn is_offline(text: &str) -> bool {
    let text = text.to_lowercase();
    [
        "could not resolve host",
        "name resolution",
        "network is unreachable",
        "no route to host",
        "connection timed out",
        "operation timed out",
        "connection refused",
        "connection reset",
        "connection closed",
        "failed to connect",
        "couldn't connect",
        "the remote end hung up",
        "host is down",
    ]
    .iter()
    .any(|known| text.contains(known))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_with_strange_names() {
        let text = "1 .M N... 100644 100644 100644 aaa bbb a b/č .md\0? new *.md\0\
                    1 A. N... 000000 100644 100644 000 bbb x\0? nested/\0\
                    ? TUL/.notes-12-3.tmp\0";
        let changes = parse_status(text);
        let ours: Vec<_> = changes
            .iter()
            .filter(|c| c.is_ours())
            .map(|c| (c.path.to_str().unwrap(), c.staged))
            .collect();
        assert_eq!(
            ours,
            [("a b/č .md", false), ("new *.md", false), ("x", true)]
        );
    }

    #[test]
    fn network_problems_are_not_errors() {
        assert!(is_offline(
            "ssh: Could not resolve hostname github.com: Temporary failure in name resolution"
        ));
        assert!(!is_offline(
            "git@github.com: Permission denied (publickey)."
        ));
    }
}
