//! Keeps a folder committed and pushed with the system `git`.
//!
//! It never force pushes, resets, cleans or resolves conflicts, and does not
//! touch a repository in the middle of a merge or a rebase.

mod command;
mod diff;
mod engine;
mod repository;
mod schedule;

pub use diff::{Changes, Diff, DiffLine, FileChange, FileState, changes, diff};
pub use engine::{Engine, Options, State, Status, WorkTreeLock};
pub use repository::Blocked;
