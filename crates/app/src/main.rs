// Release builds should not open a console window next to the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{rc::Rc, sync::Arc};

use gpui_kit::{
    AppContext, TitlebarOptions, WindowOptions, application, component::TitleBar, point, px,
};
use plainshell::{
    MIN_WINDOW_SIZE, NAME,
    device::{ThisDevice, vault_path},
    icons::Icons,
    session::Session,
    settings::Settings,
    updates::Updates,
};
use plainshell_update::Source;

fn main() {
    let Some(path) = vault_path() else {
        eprintln!("{NAME} could not find your data folder. Set PLAINSHELL_DATA_DIR to choose one.");
        std::process::exit(1);
    };
    application().with_assets(Icons).run(move |cx| {
        let folder = path.parent().expect("the vault is in a folder");
        let updates = Source::new(folder.join("update"));
        plainshell::init(folder, Arc::new(updates.clone()), cx);
        // A download that still waits for a restart is not needed twice.
        if !Settings::get(cx).gets_updates() {
            updates.clean();
        }
        // While developing, there is always a newer version.
        if !cfg!(debug_assertions) {
            Updates::watch(cx);
        }
        // Afterwards this file may be another one, and the system may no longer know its name.
        if let Ok(program) = std::env::current_exe() {
            cx.set_restart_path(program);
        }

        let options = WindowOptions {
            window_bounds: Some(Settings::window_bounds(cx)),
            window_min_size: Some(MIN_WINDOW_SIZE),
            // Linux finds the icon by this, in `packaging/arch/plainshell.desktop`.
            app_id: Some("plainshell".into()),
            window_decorations: Some(Settings::decorations(cx)),
            titlebar: Some(TitlebarOptions {
                title: Some(NAME.into()),
                // In the middle of the bar, which is higher than usual.
                traffic_light_position: Some(point(px(12.), px(17.))),
                ..TitleBar::title_bar_options()
            }),
            ..TitleBar::window_options()
        };
        let window = gpui_kit::open_window(options, cx, move |window, cx| {
            // By then the desktop has said who draws the title bar.
            window.on_next_frame(|window, cx| Settings::add_shadow(window, cx));
            let device = Rc::new(ThisDevice {
                vault: path.clone(),
            });
            cx.new(|cx| Session::new(path, device, window, cx))
        });

        cx.spawn(async move |_| {
            // Without a window there is nothing to interact with, so never keep running.
            if let Err(error) = window.await {
                eprintln!("{NAME} could not open its window: {error:#}");
                std::process::exit(1);
            }
        })
        .detach();
    });
}
