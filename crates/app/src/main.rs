//! Native markdown notes.

mod assets;
mod document;
mod editor;
mod keymap;
mod palette;
mod search_panel;
mod theme;
mod timing;
mod tree;
mod ui;
mod workspace;

use std::path::PathBuf;

use gpui::{App, AppContext, Bounds, TaskExt, WindowBounds, WindowOptions, px, size};
use notes_core::config::{APP_NAME, Config, Session};
use notes_core::vault::Vault;

use workspace::Workspace;

fn main() {
    timing::start();
    let (config, config_problem) = Config::load();
    let session = Session::load();
    let argument = std::env::args_os().nth(1).map(PathBuf::from);
    let path = argument
        .or_else(|| config.vault.clone())
        .or_else(|| session.vault.clone());
    let Some(path) = path else {
        eprintln!(
            "Použití: {APP_NAME} SLOŽKA\n\
             Příště se otevře naposledy použitá složka. Napevno ji jde nastavit\n\
             v ~/.config/{APP_NAME}/config.toml: vault = \"/cesta/ke/složce\""
        );
        std::process::exit(2);
    };
    let vault = match Vault::open(&path) {
        Ok(vault) => vault,
        Err(error) => {
            eprintln!("{}: {error}", path.display());
            std::process::exit(1);
        }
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
        });
}
