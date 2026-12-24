// Release builds should not open a console window next to the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::rc::Rc;

use gpui_kit::{AppContext, TitlebarOptions, WindowOptions, application, component::TitleBar};
use termirust::{
    MIN_WINDOW_SIZE,
    device::{ThisDevice, vault_path},
    icons::Icons,
    session::Session,
    settings::Settings,
};

fn main() {
    let Some(path) = vault_path() else {
        eprintln!(
            "TermiRust could not find your data folder. Set TERMIRUST_DATA_DIR to choose one."
        );
        std::process::exit(1);
    };
    application().with_assets(Icons).run(move |cx| {
        let folder = path.parent().expect("the vault is in a folder");
        termirust::init(folder, cx);

        let options = WindowOptions {
            window_bounds: Some(Settings::window_bounds(cx)),
            window_min_size: Some(MIN_WINDOW_SIZE),
            titlebar: Some(TitlebarOptions {
                title: Some("TermiRust".into()),
                ..TitleBar::title_bar_options()
            }),
            ..TitleBar::window_options()
        };
        let window = gpui_kit::open_window(options, cx, move |window, cx| {
            let device = Rc::new(ThisDevice {
                vault: path.clone(),
            });
            cx.new(|cx| Session::new(path, device, window, cx))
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
