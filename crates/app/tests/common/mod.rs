#![allow(dead_code)] // Each test file uses a different part of this.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    sync::Mutex,
    time::Duration,
};

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, Entity, ScrollDelta, TestAppContext,
    Window, WindowBounds, WindowOptions, point, px,
    test::{TestAppContextExt, TestWindowExt},
};
use termirust::{MIN_WINDOW_SIZE, device::KeyStore, session::Session};
use termirust_vault::{Auth, Contents, DataKey, Host, HostId, Secret, Vault};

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
    pub async fn start(cx: &TestAppContext, prepare: impl FnOnce(&Path, &MemoryStore)) -> Self {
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

    pub async fn wait_for(&mut self, id: impl Into<ElementId>) {
        let id = id.into();
        self.cx
            .wait_for(self.window, Duration::from_secs(5), move |window, _| {
                window.try_find(id.clone()).is_some()
            })
            .await;
    }

    pub async fn wait_gone(&mut self, id: impl Into<ElementId>) {
        let id = id.into();
        self.cx
            .wait_for(self.window, Duration::from_secs(5), move |window, _| {
                window.try_find(id.clone()).is_none()
            })
            .await;
    }

    /// Scrolls the page to a field, the way a person would.
    fn reveal(&mut self, id: &ElementId) {
        self.ui(|window, cx| {
            for step in [-40., 40.] {
                for _ in 0..30 {
                    // A click lands on the centre, which can be hidden while an edge still shows.
                    let target = window.find(id.clone());
                    let scrolls = target.path().contains(&"page".into());
                    if !scrolls
                        || window
                            .find("page")
                            .bounds()
                            .contains(&target.bounds().center())
                    {
                        return;
                    }
                    let delta = ScrollDelta::Pixels(point(px(0.), px(step)));
                    window.scroll("page", delta, cx);
                    window.render_frame(cx);
                }
            }
            panic!("{id:?} cannot be scrolled into view");
        });
    }

    /// Whether all of something on the page can be seen without scrolling.
    pub fn visible(&mut self, id: impl Into<ElementId>) -> bool {
        self.ui(|window, _| {
            let page = window.find("page").bounds();
            window.try_find(id).is_some_and(|e| {
                page.contains(&e.bounds().origin) && page.contains(&e.bounds().bottom_right())
            })
        })
    }

    /// Lets background work finish.
    pub fn settle(&mut self) {
        self.cx.run_until_parked();
    }

    pub fn click(&mut self, id: impl Into<ElementId>) {
        let id = id.into();
        self.reveal(&id);
        self.ui(|window, cx| window.click(id, cx));
    }

    /// Replaces the text of a field.
    pub fn fill(&mut self, id: impl Into<ElementId>, text: &str) {
        let id = id.into();
        self.reveal(&id);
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

    pub fn label(&mut self, id: impl Into<ElementId>) -> Option<String> {
        self.ui(|window, _| window.try_find(id)?.label().map(Into::into))
    }

    pub fn exists(&mut self, id: impl Into<ElementId>) -> bool {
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

pub fn host(name: &str) -> Host {
    Host {
        id: HostId::new(),
        name: name.into(),
        address: format!("{name}.example.com"),
        port: 22,
        username: "admin".into(),
        auth: Auth::Password(None),
        group: None,
        tags: vec![],
    }
}

/// The ID of a host in the sidebar.
pub fn row(host: &Host) -> String {
    format!("host-{}", host.id)
}

/// A new private key, made by the real `ssh-keygen`.
pub fn private_key(passphrase: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("key");
    let status = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-C", "test", "-N", passphrase, "-f"])
        .arg(&path)
        .status()
        .expect("ssh-keygen is installed");
    assert!(status.success());
    fs::read_to_string(path).unwrap()
}
