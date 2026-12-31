//! Native markdown notes.

mod assets;
mod canvas;
mod code;
mod colors;
mod document;
mod editor;
mod embeds;
mod export_view;
mod folders;
mod git_panel;
mod keymap;
mod math;
mod math_commands;
mod media;
mod palette;
mod planner;
mod ribbon;
mod search_panel;
mod settings;
mod status;
mod sync_view;
mod theme;
mod timing;
mod tree;
mod ui;
mod workspace;

use std::path::PathBuf;

use gpui::{
    App, AppContext, Bounds, PathPromptOptions, TaskExt, WindowBounds, WindowOptions, px, size,
};
use notes_core::config::{APP_NAME, Config, Session};
use notes_core::vault::Vault;

use workspace::Workspace;

fn main() {
    timing::start();
    let (config, config_problem) = Config::load();
    let session = Session::load();
    let argument = std::env::args_os().nth(1).map(PathBuf::from);
    let chosen = argument.or_else(|| config.vault.clone());
    let vault = match (&chosen, &session.current.vault) {
        (Some(path), _) => match Vault::open(path) {
            Ok(vault) => Some(vault),
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                std::process::exit(1);
            }
        },
        // The last used folder may be gone; then ask for another one.
        (None, Some(path)) => Vault::open(path).ok(),
        (None, None) => None,
    };

    gpui_platform::application()
        .with_assets(assets::Assets)
        .run(move |cx: &mut App| {
            let mut problems: Vec<String> = config_problem.into_iter().collect();
            problems.extend(keymap::bind(&config, cx));
            if let Err(error) = assets::load_fonts(cx) {
                problems.push(format!("Písma nejde načíst: {error}"));
            }
            for problem in &problems {
                eprintln!("{problem}");
            }
            cx.on_window_closed(|cx, _| cx.quit()).detach();
            if let Some(vault) = vault {
                return open_window(vault, config, session, problems, cx);
            }
            let answer = cx.prompt_for_paths(PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some("Otevřít složku s poznámkami".into()),
            });
            cx.spawn(async move |cx| {
                let result = match answer.await {
                    Ok(Ok(Some(paths))) => paths
                        .first()
                        .map(|path| Vault::open(path).map_err(|error| error.to_string())),
                    Ok(Err(error)) => Some(Err(error.to_string())),
                    // Cancelled.
                    Ok(Ok(None)) | Err(_) => None,
                };
                cx.update(|cx| match result {
                    Some(Ok(vault)) => open_window(vault, config, session, problems, cx),
                    Some(Err(error)) => {
                        eprintln!(
                            "Složku nejde vybrat: {error}\n\
                             Zadej ji při spuštění: {APP_NAME} SLOŽKA"
                        );
                        cx.quit();
                    }
                    None => cx.quit(),
                })
            })
            .detach();
        });
}

fn open_window(
    vault: Vault,
    config: Config,
    session: Session,
    problems: Vec<String>,
    cx: &mut App,
) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1100.), px(760.)),
            cx,
        ))),
        window_min_size: Some(size(px(280.), px(200.))),
        app_id: Some(APP_NAME.into()),
        ..Default::default()
    };
    cx.open_window(options, move |window, cx| {
        window.set_window_title(APP_NAME);
        window.on_next_frame(|_, _| timing::report("first frame", timing::start()));
        cx.new(|cx| Workspace::new(vault, config, session, problems, window, cx))
    })
    .detach_and_log_err(cx);
    cx.activate(true);
}
