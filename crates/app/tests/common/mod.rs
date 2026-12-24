#![allow(dead_code)] // Each test file uses a different part of this.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    sync::Mutex,
    time::{Duration, Instant},
};

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ClipboardItem, ElementId, Entity, Pixels, Point,
    ScrollDelta, TestAppContext, VisualTestContext, Window, WindowBounds, WindowOptions, point, px,
    test::{TestAppContextExt, TestWindowExt},
};
use termirust::{MIN_WINDOW_SIZE, device::KeyStore, session::Session};
use termirust_vault::{Auth, Contents, DataKey, Host, HostId, KnownServer, Secret, Vault};

#[path = "../../../ssh/tests/support/mod.rs"]
pub mod server;
use server::TestServer;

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

        // Connections run on real threads, which tests forbid by default.
        cx.executor().allow_parking();
        cx.update(termirust::init);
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
        // The text on a terminal is only collected while a screen reader could ask for it.
        VisualTestContext::from_window(window, &harness.cx).simulate_accessibility_activation();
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

    /// Waits for something that depends on a real server, in real time.
    pub fn wait_until(&mut self, what: &str, mut done: impl FnMut(&mut Window) -> bool) {
        let start = Instant::now();
        loop {
            self.cx.run_until_parked();
            if self.ui(|window, _| done(window)) {
                return;
            }
            if start.elapsed() > Duration::from_secs(10) {
                let screens = self.screens();
                panic!("waited too long for {what}. Terminals: {screens:#?}");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn wait_shown(&mut self, id: &'static str) {
        self.wait_until(id, |window| window.try_find(id).is_some());
    }

    pub fn double_click(&mut self, id: impl Into<ElementId>) {
        self.ui(|window, cx| window.double_click(id, cx));
    }

    /// Chooses an entry of the menu that is open.
    pub fn choose(&mut self, entry: &str) {
        self.settle();
        self.ui(|window, cx| {
            let menu = window.within("popup-menu");
            let at = menu.find_by_label(entry).bounds().center();
            window.drag(at, at, cx);
        });
        self.settle();
    }

    pub fn press(&mut self, key: &str) {
        self.ui(|window, cx| window.press(key, cx));
    }

    pub fn type_line(&mut self, text: &str) {
        self.ui(|window, cx| {
            window.input(text, cx);
            window.press("enter", cx);
        });
    }

    /// A point on the only terminal in view, in pixels from the corner of its first cell.
    pub fn on_terminal(&mut self, x: f32, y: f32) -> Point<Pixels> {
        let corner = self.ui(|window, _| window.find("terminal").bounds().origin);
        corner + point(px(8. + x), px(4. + y))
    }

    /// Drags across the terminal with the left button.
    pub fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        let from = self.on_terminal(from.0, from.1);
        let to = self.on_terminal(to.0, to.1);
        self.ui(|window, cx| window.drag(from, to, cx));
    }

    /// Turns the wheel over the terminal. Positive is up.
    pub fn wheel(&mut self, lines: f32) {
        let delta = ScrollDelta::Lines(point(0., lines));
        self.ui(|window, cx| window.scroll("terminal", delta, cx));
    }

    pub fn clipboard(&mut self) -> Option<String> {
        self.ui(|_, cx| cx.read_from_clipboard()?.text())
    }

    pub fn set_clipboard(&mut self, text: &str) {
        let item = ClipboardItem::new_string(text.into());
        self.ui(|_, cx| cx.write_to_clipboard(item));
    }

    /// The text of every terminal in view, from left to right.
    pub fn screens(&mut self) -> Vec<String> {
        self.ui(|window, _| {
            let shown = window.find_all("terminal");
            let texts = shown.iter().filter_map(|e| e.value());
            texts.map(str::to_owned).collect()
        })
    }

    /// Waits until every terminal in view is connected, and their text is as expected.
    pub fn wait_screens(&mut self, what: &str, expected: impl Fn(&[&str]) -> bool) {
        self.wait_until(what, |window| {
            let shown = window.find_all("terminal");
            let texts: Vec<_> = shown.iter().filter_map(|e| e.value()).collect();
            // Anything else that a session can show has a button to close it.
            window.try_find("session-close").is_none() && expected(&texts)
        });
    }

    /// Waits for text on the only terminal in view.
    pub fn wait_screen(&mut self, text: &str) {
        self.wait_screens(text, |shown| matches!(shown, [one] if one.contains(text)));
    }

    /// What is on disk, read after locking.
    pub async fn saved(&mut self) -> Contents {
        self.click("lock");
        self.settle();
        if self.exists("ok") {
            self.click("ok");
        }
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

/// A host whose identity and password are already saved.
pub fn known(server: &TestServer, name: &str, password: &str) -> (Host, KnownServer) {
    let host = Host {
        address: "127.0.0.1".into(),
        port: server.port,
        username: server::USER.into(),
        auth: Auth::Password(Some(Secret::new(password.into()))),
        ..host(name)
    };
    let saved = KnownServer {
        address: host.address.clone(),
        port: host.port,
        algorithm: "ssh-ed25519".into(),
        fingerprint: server.fingerprint(),
    };
    (host, saved)
}

/// Starts the app with a saved host and connects to it.
pub async fn connected(cx: &TestAppContext, server: &TestServer) -> (Harness, Host) {
    let (host, saved) = known(server, "web", "hunter2");
    let contents = Contents {
        hosts: vec![host.clone()],
        known_servers: vec![saved],
        ..Default::default()
    };
    let mut h = Harness::unlocked(cx, contents).await;
    h.double_click(row(&host));
    h.wait_screen("$");
    (h, host)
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

/// App shortcuts, which macOS spells differently.
pub mod shortcut {
    const MAC: bool = cfg!(target_os = "macos");
    pub const CLOSE: &str = if MAC { "cmd-w" } else { "ctrl-shift-w" };
    pub const COPY: &str = if MAC { "cmd-c" } else { "ctrl-shift-c" };
    pub const PASTE: &str = if MAC { "cmd-v" } else { "ctrl-shift-v" };
    pub const FIND: &str = if MAC { "cmd-f" } else { "ctrl-shift-f" };
    pub const SPLIT_RIGHT: &str = if MAC { "cmd-d" } else { "ctrl-shift-e" };
}
