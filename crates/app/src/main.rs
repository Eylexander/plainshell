// Release builds should not open a console window next to the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use gpui_kit::{
    AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, application, assets, px, size,
};
use termirust::{MIN_WINDOW_SIZE, workspace::Workspace};

fn main() {
    application().with_assets(assets::Assets).run(|cx| {
        gpui_kit::init(cx);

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
        let window = gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| Workspace::new()));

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
