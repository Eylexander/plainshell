// Release builds should not open a console window next to the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::rc::Rc;

use gpui_kit::{
    AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, application, assets, px, size,
};
use termirust::{
    MIN_WINDOW_SIZE,
    device::{SystemStore, vault_path},
    session::Session,
};

fn main() {
    let Some(path) = vault_path() else {
        eprintln!(
            "TermiRust could not find your data folder. Set TERMIRUST_DATA_DIR to choose one."
        );
        std::process::exit(1);
    };
    application().with_assets(assets::Assets).run(move |cx| {
        termirust::init(cx);

        let bounds = Bounds::centered(None, size(px(1200.), px(760.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(MIN_WINDOW_SIZE),
            titlebar: Some(TitlebarOptions {
                title: Some("TermiRust".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let window = gpui_kit::open_window(options, cx, move |window, cx| {
            let store = Rc::new(SystemStore {
                vault: path.clone(),
            });
            cx.new(|cx| Session::new(path, store, window, cx))
        });

        cx.spawn(async move |_| {
            // Without a window there is nothing to interact with, so never keep running.
            if let Err(error) = window.await {
                eprintln!("TermiRust could not open its window: {error:#}");
                std::process::exit(1);
            }
        })
        .detach();
    });
}
