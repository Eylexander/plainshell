//! The window's root: either locked, or showing an open vault.

use std::{path::PathBuf, rc::Rc};

use gpui_kit::{
    AnyElement, Context, Entity, IntoElement, Render, Subscription, Window,
    component::{StyledExt, TitleBar, WindowExt},
    div,
    prelude::*,
};
use plainshell_vault::Vault;

use crate::{
    NAME, actions::CloseWindow, device::Device, gate::Gate, settings::Settings, theme,
    workspace::Workspace,
};

pub struct Session {
    path: PathBuf,
    device: Rc<dyn Device>,
    screen: Screen,
    _look: Subscription,
}

enum Screen {
    Locked(Entity<Gate>),
    Unlocked(Entity<Workspace>),
}

impl Session {
    pub fn new(
        path: PathBuf,
        device: Rc<dyn Device>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        theme::apply(window, cx);
        let _look = window.observe_window_appearance(theme::apply_in);
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| this.may_close(window, cx))
                .unwrap_or(true)
        });

        let gate = Self::gate(&path, &device, window, cx);
        gate.update(cx, |gate, cx| gate.try_remembered(window, cx));
        Self {
            path,
            device,
            screen: Screen::Locked(gate),
            _look,
        }
    }

    /// Whether the window can close now. If not, the user has been asked.
    fn may_close(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let may = match &self.screen {
            Screen::Locked(_) => true,
            Screen::Unlocked(workspace) => {
                workspace.update(cx, |workspace, cx| workspace.may_close(window, cx))
            }
        };
        if may {
            Settings::remember_window(window, cx);
        }
        may
    }

    fn gate(
        path: &std::path::Path,
        device: &Rc<dyn Device>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Gate> {
        let session = cx.weak_entity();
        let opened = move |vault, remember, window: &mut Window, cx: &mut gpui_kit::App| {
            let _ = session.update(cx, |this, cx| this.unlock(vault, remember, window, cx));
        };
        cx.new(|cx| Gate::new(path.into(), device.clone(), opened, window, cx))
    }

    fn unlock(
        &mut self,
        vault: Vault,
        remember: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = if remember {
            self.device.store(vault.data_key())
        } else {
            self.device.forget()
        };
        // Signing in worked, so this is only worth a passing mention.
        if let Err(message) = result {
            window.push_notification(message, cx);
        }

        let device = self.device.clone();
        let session = cx.weak_entity();
        let lock = move |window: &mut Window, cx: &mut gpui_kit::App| {
            let _ = session.update(cx, |this, cx| this.lock(window, cx));
        };
        self.screen =
            Screen::Unlocked(cx.new(|cx| Workspace::new(vault, device, lock, window, cx)));
        cx.notify();
    }

    /// Drops the vault, which wipes its keys and releases the file.
    fn lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.screen = Screen::Locked(Self::gate(&self.path, &self.device, window, cx));
        cx.notify();
    }
}

impl Render for Session {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let screen: AnyElement = match &self.screen {
            Screen::Locked(gate) => gate.clone().into_any_element(),
            Screen::Unlocked(workspace) => workspace.clone().into_any_element(),
        };
        div()
            .v_flex()
            .size_full()
            .on_action(cx.listener(|this, _: &CloseWindow, window, cx| {
                if this.may_close(window, cx) {
                    window.remove_window();
                }
            }))
            .child(
                TitleBar::new()
                    .child(div().text_sm().child(NAME))
                    // Only Linux needs this. The others ask the window by themselves.
                    .on_close_window(|_, window, cx| {
                        window.dispatch_action(Box::new(CloseWindow), cx);
                    }),
            )
            .child(div().flex_1().min_h_0().child(screen))
    }
}
