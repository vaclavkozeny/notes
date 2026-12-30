//! Scenarios from the specification against a temporary bare repository.
//! The network is a fake `ssh` that can be offline or hang.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use notes_sync::{
    Blocked, Diff, DiffLine, Engine, FileState, Options, State, Status, WorkTreeLock,
};
use tempfile::TempDir;

const SSH: &str = r#"#!/bin/sh
dir=$(dirname "$0")
if [ -e "$dir/offline" ]; then
  echo "ssh: Could not resolve hostname fake: Temporary failure in name resolution" >&2
  exit 255
fi
if [ -e "$dir/hang" ]; then echo $$ > "$dir/pid"; exec sleep 60; fi
for last; do :; done
eval "$last"
"#;

struct World {
    dir: TempDir,
}

struct Running {
    engine: Engine,
    statuses: Receiver<Status>,
    lock: WorkTreeLock,
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

impl World {
    /// Remote, our clone with a `vault` folder and someone else's clone.
    fn new() -> Self {
        let world = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        let ssh = world.path("ssh");
        fs::write(&ssh, SSH).unwrap();
        fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();
        git(
            world.dir.path(),
            &["init", "-q", "--bare", "-b", "main", "remote.git"],
        );
        let ours = world.clone_as("ours");
        fs::create_dir(ours.join("vault")).unwrap();
        fs::write(ours.join("vault/Poznámka č. 1.md"), "jedna\n").unwrap();
        fs::write(ours.join("outside.txt"), "venku\n").unwrap();
        git(&ours, &["add", "-A"]);
        git(&ours, &["commit", "-qm", "start"]);
        git(&ours, &["push", "-q", "-u", "origin", "HEAD:main"]);
        world.clone_as("theirs");
        world
    }

    fn clone_as(&self, name: &str) -> PathBuf {
        let path = self.path(name);
        let url = format!("ssh://fake{}", self.path("remote.git").display());
        let ssh = format!("core.sshCommand={}", self.path("ssh").display());
        git(
            self.dir.path(),
            &[
                "clone",
                "-q",
                "-c",
                &ssh,
                "-c",
                "ssh.variant=ssh",
                &url,
                name,
            ],
        );
        for (key, value) in [
            ("user.name", "Test"),
            ("user.email", "test@example.com"),
            ("commit.gpgsign", "false"),
        ] {
            git(&path, &["config", key, value]);
        }
        path
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn note(&self) -> PathBuf {
        self.path("ours/vault/Poznámka č. 1.md")
    }

    fn toggle(&self, name: &str, on: bool) {
        if on {
            fs::write(self.path(name), "").unwrap();
        } else {
            fs::remove_file(self.path(name)).unwrap();
        }
    }

    fn push_theirs(&self, file: &str, text: &str) {
        let theirs = self.path("theirs");
        fs::write(theirs.join(file), text).unwrap();
        git(&theirs, &["add", "-A"]);
        git(&theirs, &["commit", "-qm", "theirs"]);
        git(&theirs, &["push", "-q"]);
    }

    fn head(&self, repository: &str) -> String {
        git(&self.path(repository), &["rev-parse", "main"])
    }

    fn start(&self) -> Running {
        self.start_with(Options {
            delay: Duration::from_millis(200),
            max_delay: Duration::from_secs(2),
            ..Options::default()
        })
    }

    fn start_with(&self, options: Options) -> Running {
        let (sender, statuses) = mpsc::channel();
        let lock = WorkTreeLock::default();
        let engine = Engine::start(
            self.path("ours/vault"),
            options,
            lock.clone(),
            move |status| {
                let _ = sender.send(status);
            },
        )
        .unwrap();
        Running {
            engine,
            statuses,
            lock,
        }
    }
}

impl Running {
    /// The next state that is not just a sign of work.
    fn settle(&self) -> Status {
        loop {
            let status = self
                .statuses
                .recv_timeout(Duration::from_secs(20))
                .expect("no status");
            if !matches!(status.state, State::Running | State::Starting) {
                return status;
            }
        }
    }

    fn wait(&self, state: &State) -> Status {
        loop {
            let status = self.settle();
            if status.state == *state {
                return status;
            }
            eprintln!("passing {:?}", status.state);
        }
    }

    fn close(self) {
        self.engine
            .close(Duration::from_secs(5))
            .recv_timeout(Duration::from_secs(20))
            .unwrap();
    }
}

#[test]
fn commits_only_the_work_root_and_pushes() {
    let world = World::new();
    let ours = world.path("ours");
    let running = world.start();
    assert_eq!(running.settle().state, State::Synced);

    fs::write(world.note(), "změna\n").unwrap();
    fs::write(ours.join("vault/new *.md"), "nová\n").unwrap();
    fs::write(ours.join("outside.txt"), "rozdělané\n").unwrap();
    git(&ours, &["add", "outside.txt"]);
    // Staged by hand and deleted again.
    fs::write(ours.join("vault/gone.md"), "x").unwrap();
    git(&ours, &["add", "vault/gone.md"]);
    fs::remove_file(ours.join("vault/gone.md")).unwrap();
    running.engine.changed();
    assert_eq!(running.settle().state, State::Pending);
    let status = running.wait(&State::Synced);

    assert!(status.last_push.is_some());
    assert_eq!(world.head("ours"), world.head("remote.git"));
    let files = git(
        &ours,
        &[
            "-c",
            "core.quotePath=false",
            "show",
            "--format=%s",
            "--name-only",
        ],
    );
    assert!(
        files.starts_with("notes: 20") && files.contains("(2 souborů)"),
        "{files}"
    );
    assert!(
        files.ends_with("vault/Poznámka č. 1.md\nvault/new *.md"),
        "{files}"
    );
    assert_eq!(git(&ours, &["status", "--short"]), "M  outside.txt");
}

#[test]
fn start_leaves_fresh_changes_for_later() {
    let world = World::new();
    fs::write(world.note(), "rozepsané\n").unwrap();
    let before = world.head("ours");
    let running = world.start_with(Options::default());
    assert_eq!(running.settle().state, State::Pending);
    assert_eq!(world.head("ours"), before);
    running.close();
    assert_ne!(world.head("ours"), before);
    assert_eq!(world.head("ours"), world.head("remote.git"));
}

#[test]
fn manual_mode_waits_for_a_request() {
    let world = World::new();
    world.push_theirs("vault/cizí.md", "cizí\n");
    fs::write(world.note(), "rozepsané\n").unwrap();
    let before = (world.head("ours"), world.head("remote.git"));
    let manual = || Options {
        automatic: false,
        delay: Duration::from_millis(50),
        max_delay: Duration::from_millis(50),
        ..Options::default()
    };
    let running = world.start_with(manual());
    assert_eq!(running.settle().state, State::Pending);
    running.engine.changed();
    std::thread::sleep(Duration::from_millis(500));
    running.close();
    assert_eq!((world.head("ours"), world.head("remote.git")), before);

    let running = world.start_with(manual());
    running.engine.sync_now("");
    running.wait(&State::Synced);
    assert_ne!(world.head("remote.git"), before.1);
    assert_eq!(world.head("ours"), world.head("remote.git"));
    running.close();
}

#[test]
fn a_commit_has_the_message_of_the_user() {
    let world = World::new();
    let ours = world.path("ours");
    let running = world.start_with(Options {
        automatic: false,
        ..Options::default()
    });
    assert_eq!(running.settle().state, State::Synced);
    for message in ["  -m \"zpráva\" #1\n", ""] {
        fs::write(world.note(), format!("text {message}\n")).unwrap();
        running.engine.sync_now(message);
        let status = running.wait(&State::Synced);
        let subject = git(&ours, &["log", "-1", "--format=%s"]);
        if message.is_empty() {
            assert!(subject.starts_with("notes: 20"), "{subject}");
            assert_eq!(status.commits, 2);
        } else {
            assert_eq!(subject, message.trim());
            assert_eq!(status.commits, 1);
        }
    }
    // Without a change there is no commit.
    running.engine.sync_now("nic");
    assert_eq!(running.wait(&State::Synced).commits, 2);
    assert_eq!(world.head("ours"), world.head("remote.git"));
}

#[test]
fn changes_since_the_last_commit() {
    let world = World::new();
    let ours = world.path("ours");
    let vault = ours.join("vault");
    fs::write(vault.join("pryč.md"), "x\n").unwrap();
    fs::write(vault.join("znovu.md"), "staré\n").unwrap();
    git(&ours, &["add", "-A"]);
    git(&ours, &["commit", "-qm", "druhý"]);
    fs::write(world.note(), "jedna\ndvě\n").unwrap();
    fs::write(ours.join("outside.txt"), "jinde\n").unwrap();
    fs::write(vault.join("nová [1].md"), "nová\n").unwrap();
    fs::write(vault.join("obr.png"), [0, 1, 2]).unwrap();
    fs::remove_file(vault.join("pryč.md")).unwrap();
    // Out of the index, but still on the disk.
    git(&ours, &["rm", "-q", "--cached", "vault/znovu.md"]);
    fs::write(vault.join("znovu.md"), "nové\n").unwrap();
    let before = git(&ours, &["status", "--porcelain"]);

    let changes = notes_sync::changes(&vault).unwrap();
    assert_eq!(changes.root, ours.canonicalize().unwrap());
    let files: Vec<_> = (changes.files.iter())
        .map(|file| (file.path.to_str().unwrap(), file.state))
        .collect();
    assert_eq!(
        files,
        [
            ("vault/Poznámka č. 1.md", FileState::Modified),
            ("vault/nová [1].md", FileState::Added),
            ("vault/obr.png", FileState::Added),
            ("vault/pryč.md", FileState::Deleted),
            ("vault/znovu.md", FileState::Modified),
        ]
    );
    let diff = |path: &str| notes_sync::diff(&vault, Path::new(path)).unwrap();
    let text = |lines| Diff::Text {
        lines,
        is_cut: false,
    };
    assert_eq!(
        diff("vault/Poznámka č. 1.md"),
        text(vec![
            DiffLine::Same(1, "jedna".into()),
            DiffLine::Added(2, "dvě".into())
        ])
    );
    assert_eq!(
        diff("vault/nová [1].md"),
        text(vec![DiffLine::Added(1, "nová".into())])
    );
    assert_eq!(diff("vault/obr.png"), Diff::Binary);
    assert_eq!(
        diff("vault/pryč.md"),
        text(vec![DiffLine::Removed(1, "x".into())])
    );
    assert_eq!(
        diff("vault/znovu.md"),
        text(vec![
            DiffLine::Removed(1, "staré".into()),
            DiffLine::Added(1, "nové".into())
        ])
    );
    assert_eq!(git(&ours, &["status", "--porcelain"]), before);

    // Before the first commit and without a repository.
    git(world.dir.path(), &["init", "-q", "empty"]);
    let empty = world.path("empty");
    fs::write(empty.join("a.md"), "a\n").unwrap();
    git(&empty, &["add", "a.md"]);
    assert_eq!(notes_sync::changes(&empty).unwrap().files.len(), 1);
    assert_eq!(
        notes_sync::diff(&empty, Path::new("a.md")).unwrap(),
        text(vec![DiffLine::Added(1, "a".into())])
    );
    fs::rename(empty.join(".git"), world.path("away")).unwrap();
    assert!(notes_sync::changes(&empty).unwrap().files.is_empty());
}

#[test]
fn offline_commits_locally_and_pushes_later() {
    let world = World::new();
    world.toggle("offline", true);
    let running = world.start();
    assert_eq!(running.settle().state, State::Offline);
    let remote = world.head("remote.git");
    fs::write(world.note(), "bez sítě\n").unwrap();
    running.engine.changed();
    assert_eq!(running.settle().state, State::Offline);
    assert_eq!(git(&world.path("ours"), &["status", "--short"]), "");
    assert_eq!(world.head("remote.git"), remote);

    world.toggle("offline", false);
    running.engine.sync_now("");
    running.wait(&State::Synced);
    assert_eq!(world.head("ours"), world.head("remote.git"));
}

#[test]
fn remote_ahead_is_fast_forwarded_at_start() {
    let world = World::new();
    world.push_theirs("vault/other.md", "od nich\n");
    let running = world.start();
    assert_eq!(running.settle().state, State::Synced);
    assert_eq!(world.head("ours"), world.head("remote.git"));
    assert!(world.path("ours/vault/other.md").exists());
    let parents = git(&world.path("ours"), &["log", "--merges", "--format=%h"]);
    assert_eq!(parents, "");
}

#[test]
fn fast_forward_never_overwrites_unsaved_work() {
    let world = World::new();
    world.push_theirs("vault/Poznámka č. 1.md", "od nich\n");
    fs::write(world.note(), "moje\n").unwrap();
    let running = world.start_with(Options::default());
    assert_eq!(running.settle().state, State::Pending);
    assert_eq!(fs::read_to_string(world.note()).unwrap(), "moje\n");
}

#[test]
fn diverged_histories_are_rebased() {
    let world = World::new();
    let running = world.start();
    running.wait(&State::Synced);
    world.push_theirs("vault/other.md", "od nich\n");
    fs::write(world.note(), "moje\n").unwrap();
    running.engine.changed();
    running.wait(&State::Synced);
    assert_eq!(world.head("ours"), world.head("remote.git"));
    assert_eq!(fs::read_to_string(world.note()).unwrap(), "moje\n");
    assert!(world.path("ours/vault/other.md").exists());
    let count = git(&world.path("ours"), &["rev-list", "--count", "HEAD"]);
    assert_eq!(count, "3");
}

#[test]
fn conflict_is_undone_and_waits_for_a_person() {
    let world = World::new();
    let ours = world.path("ours");
    let running = world.start();
    running.wait(&State::Synced);
    world.push_theirs("vault/Poznámka č. 1.md", "od nich\n");
    fs::write(world.note(), "moje\n").unwrap();
    running.engine.changed();
    running.wait(&State::Blocked(Blocked::Diverged));
    assert_eq!(fs::read_to_string(world.note()).unwrap(), "moje\n");
    assert!(!ours.join(".git/rebase-merge").exists());
    assert_eq!(git(&ours, &["status", "--short"]), "");
    let remote = world.head("remote.git");

    // Local commits go on, nothing is pushed.
    fs::write(world.note(), "moje dál\n").unwrap();
    running.engine.changed();
    running.wait(&State::Blocked(Blocked::Diverged));
    assert_eq!(git(&ours, &["status", "--short"]), "");
    assert_eq!(world.head("remote.git"), remote);

    // Resolved by hand.
    git(
        &ours,
        &["merge", "-q", "-s", "ours", "-m", "ruční", "origin/main"],
    );
    running.engine.changed();
    running.wait(&State::Synced);
    assert_eq!(world.head("ours"), world.head("remote.git"));
}

#[test]
fn unfinished_merge_is_not_touched() {
    let world = World::new();
    let ours = world.path("ours");
    world.push_theirs("vault/Poznámka č. 1.md", "od nich\n");
    fs::write(world.note(), "moje\n").unwrap();
    git(&ours, &["commit", "-qam", "moje"]);
    git(&ours, &["fetch", "-q"]);
    let merge = Command::new("git")
        .current_dir(&ours)
        .args(["merge", "-q", "origin/main"])
        .output()
        .unwrap();
    assert!(!merge.status.success());
    let status = git(&ours, &["status", "--porcelain"]);
    let running = world.start();
    let expected = State::Blocked(Blocked::InProgress("merge"));
    assert_eq!(running.settle().state, expected);
    running.engine.sync_now("");
    assert_eq!(running.settle().state, expected);
    running.close();
    assert_eq!(git(&ours, &["status", "--porcelain"]), status);
}

#[test]
fn closing_during_a_push_is_quick_and_the_rest_goes_next_time() {
    let world = World::new();
    let running = world.start();
    running.wait(&State::Synced);
    world.toggle("hang", true);
    fs::write(world.note(), "na poslední chvíli\n").unwrap();
    running.engine.changed();
    let hanging = Instant::now();
    while !world.path("pid").exists() {
        assert!(hanging.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(10));
    }
    let start = Instant::now();
    let done = running.engine.close(Duration::from_millis(500));
    done.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "{:?}",
        start.elapsed()
    );
    std::thread::sleep(Duration::from_millis(100));
    let pid = fs::read_to_string(world.path("pid")).unwrap();
    assert!(
        !Path::new("/proc").join(pid.trim()).exists(),
        "ssh survived"
    );
    assert_ne!(world.head("ours"), world.head("remote.git"));
    assert_eq!(git(&world.path("ours"), &["status", "--short"]), "");

    world.toggle("hang", false);
    let running = world.start();
    running.wait(&State::Synced);
    assert_eq!(world.head("ours"), world.head("remote.git"));
}

#[test]
fn killed_during_receiving_leaves_both_sides_usable() {
    let world = World::new();
    let hook = world.path("remote.git/hooks/pre-receive");
    let entered = world.path("entered");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(
        &hook,
        format!("#!/bin/sh\ntouch '{}'\nsleep 30\n", entered.display()),
    )
    .unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    let before = world.head("remote.git");
    let running = world.start();
    running.wait(&State::Synced);
    fs::write(world.note(), "přerušeno\n").unwrap();
    running.engine.changed();
    let start = Instant::now();
    while !entered.exists() {
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(10));
    }
    let done = running.engine.close(Duration::from_millis(200));
    done.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(world.head("remote.git"), before);

    fs::remove_file(&hook).unwrap();
    world.start().wait(&State::Synced);
    assert_eq!(world.head("ours"), world.head("remote.git"));
    git(&world.path("remote.git"), &["fsck", "--strict"]);
}

#[test]
fn large_files_are_reported_and_left_out() {
    let world = World::new();
    let running = world.start_with(Options {
        delay: Duration::from_millis(100),
        max_file_size: 1000,
        ..Options::default()
    });
    running.wait(&State::Synced);
    fs::write(world.path("ours/vault/video.mp4"), vec![0; 1001]).unwrap();
    fs::write(world.note(), "malá\n").unwrap();
    running.engine.changed();
    let status = running.wait(&State::Synced);
    assert_eq!(status.skipped, [Path::new("vault/video.mp4")]);
    let left = git(&world.path("ours"), &["status", "--short"]);
    assert_eq!(left, "?? vault/video.mp4");
}

#[test]
fn without_a_repository_or_an_upstream() {
    let world = World::new();
    let ours = world.path("ours");
    git(&ours, &["branch", "--unset-upstream"]);
    let running = world.start();
    assert_eq!(running.settle().state, State::LocalOnly);
    fs::write(world.note(), "lokálně\n").unwrap();
    running.engine.changed();
    assert_eq!(running.settle().state, State::LocalOnly);
    assert_eq!(git(&ours, &["status", "--short"]), "");

    fs::rename(ours.join(".git"), world.path("away")).unwrap();
    let running = world.start();
    assert_eq!(running.settle().state, State::Off);
    running.engine.changed();
    running.close();
}

#[test]
fn files_are_not_replaced_while_someone_reads_them() {
    let world = World::new();
    let running = world.start();
    running.wait(&State::Synced);
    world.push_theirs("vault/other.md", "od nich\n");
    let guard = running.lock.read().unwrap();
    running.engine.sync_now("");
    std::thread::sleep(Duration::from_millis(500));
    assert!(!world.path("ours/vault/other.md").exists());
    drop(guard);
    running.wait(&State::Synced);
    assert!(world.path("ours/vault/other.md").exists());
}
