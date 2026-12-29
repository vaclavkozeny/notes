//! Phase 0 prototype: a GPUI window with a tiny live-preview editor.
//! Usage: `phase0 [ATTACHMENT_DIR]`; nothing is written unless an image is pasted.

mod editor;
mod math;
mod projection;

use std::path::PathBuf;

use gpui::{App, AppContext, Bounds, KeyBinding, TaskExt, WindowBounds, WindowOptions, px, size};

fn main() {
    let attachments = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("notes-phase0"));
    gpui_platform::application().run(move |cx: &mut App| {
        cx.bind_keys([
            KeyBinding::new("left", editor::Left, None),
            KeyBinding::new("right", editor::Right, None),
            KeyBinding::new("up", editor::Up, None),
            KeyBinding::new("down", editor::Down, None),
            KeyBinding::new("home", editor::Home, None),
            KeyBinding::new("end", editor::End, None),
            KeyBinding::new("backspace", editor::Backspace, None),
            KeyBinding::new("enter", editor::Enter, None),
            KeyBinding::new("ctrl-v", editor::Paste, None),
            KeyBinding::new("ctrl-q", editor::Quit, None),
        ]);
        if std::env::var_os("PHASE0_LOG_KEYS").is_some() {
            cx.observe_keystrokes(|event, _, _| eprintln!("{:?}", event.keystroke))
                .detach();
        }
        cx.on_action(|_: &editor::Quit, cx| cx.quit());
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let bounds = Bounds::centered(None, size(px(900.), px(640.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            app_id: Some("notes-phase0".into()),
            ..Default::default()
        };
        cx.open_window(options, |window, cx| {
            let editor = cx.new(|cx| editor::Editor::new(attachments, cx));
            editor.read(cx).focus.clone().focus(window, cx);
            editor
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
