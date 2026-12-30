//! The part of the workspace that works for the planner: files on disk.

use std::io::{Error, ErrorKind};
use std::path::{Component, Path, PathBuf};
use std::sync::PoisonError;

use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{Context, Entity, Focusable, Window};
use jiff::ZonedDateTime;
use notes_core::categories::Categories;
use notes_core::tasks::{self, Applied, Fields};
use notes_core::vault;

use super::{Mode, Planner, PlannerEvent};
use crate::workspace::{Modal, Workspace};

#[derive(Clone)]
pub enum Job {
    Write(PathBuf, Fields),
    Undo(Applied),
}

impl Job {
    fn path(&self) -> &Path {
        match self {
            Self::Write(path, _) => path,
            Self::Undo(applied) => &applied.path,
        }
    }
}

/// Folder for new tasks from the configuration.
fn folder(root: &Path, setting: &str) -> std::io::Result<PathBuf> {
    let setting = Path::new(setting);
    let is_inside = setting
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    if is_inside {
        Ok(root.join(setting))
    } else {
        let error = "složka úkolů musí být uvnitř vaultu";
        Err(Error::new(ErrorKind::InvalidInput, error))
    }
}

impl Workspace {
    /// Runs jobs one after another, in the order they came.
    pub(crate) fn start_task_jobs(mut jobs: mpsc::UnboundedReceiver<Job>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            while let Some(job) = jobs.next().await {
                let path = job.path().to_path_buf();
                let is_undo = matches!(job, Job::Undo(_));
                let Ok(ready) = this.update(cx, |this, cx| this.flush_path(&path, cx)) else {
                    return;
                };
                let result = if ready {
                    let Ok(work_tree) = this.update(cx, |this, _| this.work_tree.clone()) else {
                        return;
                    };
                    cx.background_executor()
                        .spawn(async move {
                            let _guard = work_tree.read().unwrap_or_else(PoisonError::into_inner);
                            match &job {
                                Job::Write(path, fields) => {
                                    tasks::write(path, fields, &ZonedDateTime::now())
                                }
                                Job::Undo(applied) => tasks::undo(applied, &ZonedDateTime::now()),
                            }
                        })
                        .await
                        .map_err(|error| error.to_string())
                } else {
                    Err("poznámka má změny, které nejde uložit".to_owned())
                };
                let done = this.update(cx, |this, cx| {
                    let applied = match result {
                        Ok(applied) => Some(applied),
                        Err(error) => {
                            let path = this.relative(&path);
                            this.show(format!("{path}: změna se neuložila, {error}"), cx);
                            None
                        }
                    };
                    this.planner
                        .update(cx, |planner, _| planner.finished(is_undo, applied));
                    this.files_changed();
                    this.check_documents(Some([path].into()), cx);
                    this.rescan(cx);
                });
                if done.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// The file must contain what is in the open editor.
    fn flush_path(&mut self, path: &Path, cx: &mut Context<Self>) -> bool {
        match self.documents.iter().position(|d| d.path == path) {
            Some(ix) => self.flush(ix, cx),
            None => true,
        }
    }

    pub(crate) fn on_planner_event(
        &mut self,
        _: &Entity<Planner>,
        event: &PlannerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.clone() {
            PlannerEvent::Open(path) => self.open(path, window, cx),
            PlannerEvent::Job(job) => {
                let _ = self.task_jobs.unbounded_send(job);
            }
            PlannerEvent::Create { title, fields } => {
                match folder(&self.vault.work_root, &self.config.tasks) {
                    Ok(dir) if dir.is_dir() => self.create_task(dir, title, fields, cx),
                    Ok(dir) => {
                        self.modal = Some(Modal::ConfirmTaskFolder { dir, title, fields });
                        self.modal_focus.focus(window, cx);
                        cx.notify();
                    }
                    Err(error) => self.show(error.to_string(), cx),
                }
            }
            PlannerEvent::Rename { path, title } => match vault::valid_name(&title) {
                Ok(name) => {
                    let to = path.with_file_name(format!("{name}.md"));
                    self.plan_rename(path, to, window, cx);
                }
                Err(error) => self.show(format!("Úkol nejde přejmenovat: {error}"), cx),
            },
            PlannerEvent::Trash(path) => {
                self.modal = Some(Modal::ConfirmTrash(path));
                self.modal_focus.focus(window, cx);
                cx.notify();
            }
            PlannerEvent::Categories(edit) => {
                let root = self.vault.work_root.clone();
                let update = cx
                    .background_executor()
                    .spawn(async move { Categories::update(&root, |c| c.apply(&edit)) });
                cx.spawn(async move |this, cx| {
                    let result = update.await;
                    let _ = this.update(cx, |this, cx| {
                        this.files_changed();
                        this.on_categories(result, cx);
                    });
                })
                .detach();
            }
        }
    }

    pub(crate) fn on_categories(
        &mut self,
        result: std::io::Result<Categories>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(categories) => self
                .planner
                .update(cx, |planner, cx| planner.set_categories(categories, cx)),
            Err(error) => self.show(format!("Kategorie nejde načíst ani uložit: {error}"), cx),
        }
    }

    pub(crate) fn create_task(
        &mut self,
        dir: PathBuf,
        title: String,
        fields: Fields,
        cx: &mut Context<Self>,
    ) {
        let work_tree = self.work_tree.clone();
        let create = cx.background_executor().spawn(async move {
            let _guard = work_tree.read().unwrap_or_else(PoisonError::into_inner);
            std::fs::create_dir_all(&dir)?;
            tasks::create(&dir, &title, &fields, &ZonedDateTime::now())
        });
        cx.spawn(async move |this, cx| {
            let result = create.await;
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = result {
                    this.show(format!("Úkol nejde vytvořit: {error}"), cx);
                }
                this.files_changed();
                this.rescan(cx);
            });
        })
        .detach();
    }

    /// `None` keeps the last used view.
    pub(crate) fn show_planner(
        &mut self,
        mode: Option<Mode>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.narrow {
            self.sidebar_visible = false;
        }
        self.message = None;
        self.git.update(cx, |git, cx| git.close_diff(cx));
        self.planner.update(cx, |planner, cx| {
            planner.visible = true;
            let mode = mode.unwrap_or(planner.mode);
            planner.show(mode, cx);
        });
        window.set_window_title(notes_core::config::APP_NAME);
        self.planner.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(crate) fn hide_planner(&mut self, cx: &mut Context<Self>) {
        self.planner.update(cx, |planner, _| {
            planner.visible = false;
            planner.close_forms();
        });
        cx.notify();
    }
}
