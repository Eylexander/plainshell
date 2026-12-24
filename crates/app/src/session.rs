//! The window's root: either locked, or showing an open vault.

use std::{path::PathBuf, rc::Rc};

use gpui_kit::{
    AnyElement, Context, Entity, IntoElement, Render, Window, component::WindowExt, prelude::*,
};
use termirust_vault::Vault;

use crate::{device::Device, gate::Gate, workspace::Workspace};

pub struct Session {
    path: PathBuf,
    device: Rc<dyn Device>,
    screen: Screen,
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
        let gate = Self::gate(&path, &device, window, cx);
        gate.update(cx, |gate, cx| gate.try_remembered(window, cx));
        Self {
            path,
            device,
            screen: Screen::Locked(gate),
        }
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

        let home = self.device.home();
        let session = cx.weak_entity();
        let lock = move |window: &mut Window, cx: &mut gpui_kit::App| {
            let _ = session.update(cx, |this, cx| this.lock(window, cx));
        };
        self.screen = Screen::Unlocked(cx.new(|cx| Workspace::new(vault, home, lock, window, cx)));
        cx.notify();
    }

    /// Drops the vault, which wipes its keys and releases the file.
    fn lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.screen = Screen::Locked(Self::gate(&self.path, &self.device, window, cx));
        cx.notify();
    }
}

impl Render for Session {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let screen: AnyElement = match &self.screen {
            Screen::Locked(gate) => gate.clone().into_any_element(),
            Screen::Unlocked(workspace) => workspace.clone().into_any_element(),
        };
        screen
    }
}
