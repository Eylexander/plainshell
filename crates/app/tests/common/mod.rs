#![allow(dead_code)] // Each test file uses a different part of this.

use std::{path::PathBuf, rc::Rc, sync::Mutex, time::Duration};

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Entity, TestAppContext, Window, WindowBounds,
    WindowOptions, point, px,
    test::{TestAppContextExt, TestWindowExt},
};
use termirust::{MIN_WINDOW_SIZE, device::KeyStore, session::Session};
use termirust_vault::{Contents, DataKey, Secret, Vault};

pub const PASSWORD: &str = "correct horse battery";

/// Stands in for the credential store, so tests never touch the real one.
#[derive(Default)]
pub struct MemoryStore(pub Mutex<Option<DataKey>>);

impl KeyStore for MemoryStore {
    fn store(&self, key: &DataKey) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(key.clone());
        Ok(())
    }
    fn recall(&self) -> Option<DataKey> {
        self.0.lock().unwrap().clone()
    }
    fn forget(&self) -> Result<(), String> {
        *self.0.lock().unwrap() = None;
        Ok(())
    }
}

pub struct Harness {
    pub cx: TestAppContext,
    pub window: AnyWindowHandle,
    pub session: Entity<Session>,
    pub store: Rc<MemoryStore>,
    pub path: PathBuf,
    _dir: tempfile::TempDir,
}

impl Harness {
    /// Starts the app at its smallest size. `prepare` can put a vault in place first.
    pub async fn start(cx: &TestAppContext, prepare: impl FnOnce(&PathBuf, &MemoryStore)) -> Self {
        let cx = cx.clone();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.trv");
        let store = Rc::new(MemoryStore::default());
        prepare(&path, &store);

        cx.update(gpui_kit::init);
        let (vault_path, key_store) = (path.clone(), store.clone());
        let (window, session) = cx
            .update(|cx| {
                let bounds = Bounds::new(point(px(0.), px(0.)), MIN_WINDOW_SIZE);
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                };
                gpui_kit::open_window(options, cx, move |window, cx| {
                    cx.new(|cx| Session::new(vault_path, key_store, window, cx))
                })
            })
            .await
            .expect("open test window");
        let mut harness = Self {
            cx,
            window,
            session,
            store,
            path,
            _dir: dir,
        };
        harness.ui(|_, _| ());
        harness
    }

    /// Starts with an unlocked vault.
    pub async fn unlocked(cx: &TestAppContext, contents: Contents) -> Self {
        let mut harness = Self::start(cx, |path, store| {
            let mut vault = Vault::create(path, &Secret::new(PASSWORD.into())).unwrap();
            vault.update(|c| *c = contents).unwrap();
            store.store(vault.data_key()).unwrap();
        })
        .await;
        harness.wait_for("new-host").await;
        harness
    }

    pub fn ui<R>(&mut self, act: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                act(window, cx)
            })
            .unwrap()
    }

    pub async fn wait_for(&mut self, id: &'static str) {
        self.cx
            .wait_for(self.window, Duration::from_secs(5), move |window, _| {
                window.try_find(id).is_some()
            })
            .await;
    }

    pub async fn wait_gone(&mut self, id: &'static str) {
        self.cx
            .wait_for(self.window, Duration::from_secs(5), move |window, _| {
                window.try_find(id).is_none()
            })
            .await;
    }

    /// Lets background work finish.
    pub fn settle(&mut self) {
        self.cx.run_until_parked();
    }

    pub fn click(&mut self, id: &'static str) {
        self.ui(|window, cx| window.click(id, cx));
    }

    /// Replaces the text of a field.
    pub fn fill(&mut self, id: &'static str, text: &str) {
        self.ui(|window, cx| {
            window.click(id, cx);
            window.press(
                if cfg!(target_os = "macos") {
                    "cmd-a"
                } else {
                    "ctrl-a"
                },
                cx,
            );
            window.press("backspace", cx);
            window.input(text, cx);
        });
    }

    pub fn label(&mut self, id: &'static str) -> Option<String> {
        self.ui(|window, _| window.try_find(id)?.label().map(Into::into))
    }

    pub fn exists(&mut self, id: &'static str) -> bool {
        self.ui(|window, _| window.try_find(id).is_some())
    }

    /// What is on disk, read after locking.
    pub async fn saved(&mut self) -> Contents {
        self.click("lock");
        self.wait_for("gate-submit").await;
        let vault = Vault::open(&self.path, &Secret::new(PASSWORD.into())).unwrap();
        vault.contents().clone()
    }
}
