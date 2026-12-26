#![allow(dead_code)] // Each test file uses a different part of this.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc,
    },
    time::{Duration, Instant},
};

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ClipboardItem, ElementId, Entity, ExternalPaths,
    FileDropEvent, Modifiers, MouseButton, Pixels, Point, ScrollDelta, TestAppContext,
    VisualTestContext, Window, WindowBounds, WindowOptions, point, px, size,
    test::{ClickOptions, TestAppContextExt, TestWindowExt},
};
use plainshell::{MIN_WINDOW_SIZE, device::Device, session::Session, updates::Updater};
use plainshell_update::{Error, Release};
use plainshell_vault::{
    Auth, Contents, DataKey, Host, HostId, KnownServer, Secret, Snippet, SnippetId, Vault,
};

#[path = "../../../ssh/tests/support/mod.rs"]
pub mod server;
use server::TestServer;

pub mod cloud;

pub const PASSWORD: &str = "correct horse battery";

/// Stands in for this device, so tests touch neither the real credential store nor real files.
#[derive(Default)]
pub struct MemoryStore(pub Mutex<Option<DataKey>>, pub PathBuf);

impl Device for MemoryStore {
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
    fn home(&self) -> PathBuf {
        self.1.clone()
    }
    fn username(&self) -> String {
        "me".into()
    }
    fn computer(&self) -> String {
        "desktop".into()
    }
}

/// Stands in for the releases on GitHub and for the installer.
#[derive(Default)]
pub struct Releases {
    /// The newest version, and whether this copy could install it. Nothing if there is no
    /// connection.
    pub newest: Mutex<Option<(&'static str, bool)>>,
    /// Downloads end at once without this. Otherwise it says how far they are.
    pub steps: Mutex<Option<mpsc::Receiver<u8>>>,
    /// Whether downloads fail.
    pub cut_off: AtomicBool,
    /// What goes wrong the next time something is installed.
    pub problem: Mutex<Option<Error>>,
    pub log: Mutex<Vec<&'static str>>,
}

impl Releases {
    fn note(&self, what: &'static str) {
        self.log.lock().unwrap().push(what);
    }

    pub fn log(&self) -> Vec<&'static str> {
        self.log.lock().unwrap().clone()
    }
}

impl Updater for Releases {
    fn check(&self) -> Result<Option<Release>, Error> {
        self.note("check");
        match *self.newest.lock().unwrap() {
            None => Err(Error::Connection("no cable".into())),
            Some(("", _)) => Ok(None),
            Some((version, can)) => Ok(Some(Release::made_up(version.parse().unwrap(), can))),
        }
    }

    fn page(&self, release: &Release) -> String {
        format!("https://example.com/{}", release.version)
    }

    fn get(&self, _: &Release, progress: &dyn Fn(u8)) -> Result<PathBuf, Error> {
        self.note("get");
        if let Some(steps) = self.steps.lock().unwrap().take() {
            steps.iter().for_each(progress);
        }
        if self.cut_off.load(Relaxed) {
            return Err(Error::Connection("no cable".into()));
        }
        Ok("update".into())
    }

    fn install(&self, file: &Path) -> Result<(), Error> {
        assert_eq!(file, Path::new("update"));
        self.note("install");
        self.problem.lock().unwrap().take().map_or(Ok(()), Err)
    }

    fn restart(&self, file: &Path, _: &mut App) -> Result<(), Error> {
        assert_eq!(file, Path::new("update"));
        self.note("restart");
        Ok(())
    }
}

pub struct Harness {
    pub cx: TestAppContext,
    pub window: AnyWindowHandle,
    pub session: Entity<Session>,
    pub store: Rc<MemoryStore>,
    pub releases: Arc<Releases>,
    pub path: PathBuf,
    _dir: tempfile::TempDir,
}

impl Harness {
    /// Starts the app at its smallest size. `prepare` can put a vault in place first.
    pub async fn start(cx: &TestAppContext, prepare: impl FnOnce(&Path, &MemoryStore)) -> Self {
        let cx = cx.clone();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("plainshell.vault");
        let home = dir.path().join("home");
        fs::create_dir(&home).unwrap();
        let store = Rc::new(MemoryStore(Mutex::default(), home));
        prepare(&path, &store);

        // Connections run on real threads, which tests forbid by default.
        cx.executor().allow_parking();
        let releases = Arc::new(Releases::default());
        cx.update(|cx| plainshell::init(dir.path(), releases.clone(), cx));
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
            releases,
            path,
            _dir: dir,
        };
        // The text on a terminal is only collected while a screen reader could ask for it.
        VisualTestContext::from_window(window, &harness.cx).simulate_accessibility_activation();
        // Only the window in use tells its parts when they get or lose the keyboard.
        harness.ui(|window, _| window.activate_window());
        harness.settle();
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
                for _ in 0..60 {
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

    /// Moves the app's clock, which stands still in tests, and lets its timers run.
    pub fn pass(&mut self, time: Duration) {
        self.cx.executor().advance_clock(time);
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
            window.press(shortcut::SELECT_ALL, cx);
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

    /// Asks the window to close, as its title bar does. Returns whether it may right away.
    pub fn close_window(&mut self) -> bool {
        VisualTestContext::from_window(self.window, &self.cx).simulate_close()
    }

    /// What the taskbar and the title bar of the desktop show.
    pub fn title(&mut self) -> String {
        self.ui(|_, _| ());
        let title = VisualTestContext::from_window(self.window, &self.cx).window_title();
        title.unwrap_or_default()
    }

    pub fn is_open(&self) -> bool {
        self.cx.windows().contains(&self.window)
    }

    pub fn wait_closed(&mut self) {
        let start = Instant::now();
        while self.is_open() {
            assert!(start.elapsed() < Duration::from_secs(10), "still open");
            self.cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Waits for something that depends on a real server, in real time.
    pub fn wait_until(&mut self, what: &str, mut done: impl FnMut(&mut Window) -> bool) {
        let start = Instant::now();
        loop {
            self.cx.run_until_parked();
            if self.ui(|window, _| done(window)) {
                return;
            }
            // Long, because everything is slower while other tests run too.
            if start.elapsed() > Duration::from_secs(30) {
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

    pub fn resize(&mut self, width: f32, height: f32) {
        VisualTestContext::from_window(self.window, &self.cx)
            .simulate_resize(size(px(width), px(height)));
        self.settle();
    }

    /// Clicks something with the middle mouse button.
    pub fn middle_click(&mut self, id: impl Into<ElementId>) {
        let at = self.ui(|window, _| window.find(id).bounds().center());
        let mut window = VisualTestContext::from_window(self.window, &self.cx);
        window.simulate_mouse_down(at, MouseButton::Middle, Modifiers::none());
        window.simulate_mouse_up(at, MouseButton::Middle, Modifiers::none());
        self.settle();
    }

    /// Drags files from another program over a side, and lets go of them there.
    pub fn drop_files(&mut self, side: Side, paths: &[PathBuf]) {
        let position = self.ui(|window, _| window.find(side.id()).bounds().center());
        let paths = ExternalPaths(paths.iter().cloned().collect());
        let mut window = VisualTestContext::from_window(self.window, &self.cx);
        window.simulate_event(FileDropEvent::Entered { position, paths });
        window.simulate_event(FileDropEvent::Pending { position });
        window.simulate_event(FileDropEvent::Submit { position });
        self.settle();
    }

    /// Clicks something in the menu, or on the page with the hosts, after leaving an open tab.
    pub fn page(&mut self, id: &'static str) {
        if !self.exists(id) {
            self.click("home");
            self.settle();
        }
        self.click(id);
    }

    /// Clicks a host once.
    pub fn select(&mut self, host: &Host) {
        self.show_hosts(host);
        self.click(row(host));
    }

    /// Opens a terminal in a new tab.
    pub fn connect(&mut self, host: &Host) {
        self.show_hosts(host);
        self.double_click(row(host));
    }

    fn show_hosts(&mut self, host: &Host) {
        if !self.exists(row(host)) {
            self.click("home");
            self.settle();
        }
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

    /// Opens the palette with its shortcut.
    pub fn palette(&mut self) {
        self.press(shortcut::PALETTE);
        self.settle();
        assert!(self.exists("command"), "the palette did not open");
    }

    /// Whether the palette is open and lists something in view with this name.
    pub fn offers(&mut self, label: &str) -> bool {
        self.ui(|window, _| {
            window.try_find("command").is_some()
                && window.within("command").try_find_by_label(label).is_some()
        })
    }

    /// Chooses from the palette after looking for it, as the list can be longer than its view.
    pub fn pick(&mut self, label: &str) {
        self.ui(|window, cx| window.input(label, cx));
        self.settle();
        self.ui(|window, cx| {
            let list = window.within("command");
            let at = list.find_by_label(label).bounds().center();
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

    /// The folder that stands in for the user's own.
    pub fn home(&self) -> PathBuf {
        self.store.1.clone()
    }

    /// Opens a host's files and waits for both sides.
    pub fn open_files(&mut self, host: &Host) {
        self.select(host);
        self.click(format!("files-{}", host.id));
        self.wait_path(Side::Remote, server::sftp::HOME);
        let home = self.home().display().to_string();
        self.wait_path(Side::Local, &home);
    }

    /// The rows of a side as a screen reader names them.
    pub fn rows(window: &mut Window, side: Side) -> Vec<String> {
        if window.try_find(side.id()).is_none() {
            return vec![];
        }
        let pane = window.within(side.id());
        let rows = (0usize..).map_while(|row| pane.try_find(("row", row)));
        rows.map(|row| row.label().unwrap_or_default().to_owned())
            .collect()
    }

    pub fn names(&mut self, side: Side) -> Vec<String> {
        self.ui(|window, _| Self::rows(window, side))
    }

    /// The names alone, without what kind of thing they are.
    pub fn short_names(&mut self, side: Side) -> Vec<String> {
        let names = self.names(side).into_iter();
        names
            .map(|name| name.split(", ").next().unwrap().to_owned())
            .collect()
    }

    pub fn wait_names(&mut self, side: Side, expected: &[&str]) {
        let what = format!("{expected:?}");
        self.wait_until(&what, |window| Self::rows(window, side) == expected);
    }

    pub fn wait_label(&mut self, id: &'static str, expected: &str) {
        self.wait_until(expected, |window| {
            window
                .try_find(id)
                .is_some_and(|e| e.label() == Some(expected))
        });
    }

    /// The text of a field.
    pub fn field(&mut self, id: impl Into<ElementId>) -> String {
        self.ui(|window, _| window.find(id).value().unwrap_or_default().to_owned())
    }

    /// The folder that a side shows.
    pub fn path(&mut self, side: Side) -> String {
        self.ui(|window, _| {
            let pane = window.within(side.id());
            pane.find("path").value().unwrap_or_default().to_owned()
        })
    }

    pub fn wait_path(&mut self, side: Side, expected: &str) {
        self.wait_until(expected, |window| {
            if window.try_find(side.id()).is_none() {
                return false;
            }
            let pane = window.within(side.id());
            pane.try_find("path")
                .is_some_and(|path| path.value() == Some(expected))
        });
    }

    pub fn summary(&mut self, side: Side) -> String {
        self.ui(|window, _| {
            let pane = window.within(side.id());
            pane.find("summary").label().unwrap_or_default().to_owned()
        })
    }

    pub fn click_in(&mut self, side: Side, id: impl Into<ElementId>) {
        self.ui(|window, cx| window.within(side.id()).click(id, cx));
        self.settle();
    }

    pub fn fill_in(&mut self, side: Side, id: impl Into<ElementId>, text: &str) {
        self.click_in(side, id);
        self.ui(|window, cx| {
            window.press(shortcut::SELECT_ALL, cx);
            window.input(text, cx);
        });
    }

    fn row_of(&mut self, side: Side, name: &str) -> (&'static str, usize) {
        let names = self.short_names(side);
        let row = names.iter().position(|shown| shown == name);
        (
            "row",
            row.unwrap_or_else(|| panic!("{name} is not in {names:?}")),
        )
    }

    pub fn click_row(&mut self, side: Side, name: &str, clicks: usize) {
        let row = self.row_of(side, name);
        self.ui(|window, cx| {
            let mut pane = window.within(side.id());
            if clicks == 2 {
                pane.double_click(row, cx);
            } else {
                pane.click(row, cx);
            }
        });
        self.settle();
    }

    pub fn right_click_row(&mut self, side: Side, name: &str) {
        let row = self.row_of(side, name);
        self.ui(|window, cx| window.within(side.id()).right_click(row, cx));
    }

    pub fn right_click_at(&mut self, at: Point<Pixels>) {
        let corner = self.ui(|window, _| window.find("terminal").bounds().origin);
        self.ui(|window, cx| {
            let options = ClickOptions::new()
                .with_button(MouseButton::Right)
                .with_offset(at - corner);
            window.click_with_options("terminal", options, cx);
        });
    }

    /// Gives a side the keyboard by clicking the empty part of its list.
    pub fn focus_side(&mut self, side: Side) {
        self.ui(|window, cx| {
            let mut pane = window.within(side.id());
            let size = pane.find("table").bounds().size;
            pane.click_at("table", point(size.width / 2., size.height - px(20.)), cx);
        });
        self.settle();
    }

    /// What is on disk, read after locking.
    pub async fn saved(&mut self) -> Contents {
        self.saved_with(PASSWORD).await
    }

    pub async fn saved_with(&mut self, password: &str) -> Contents {
        self.page("lock");
        self.settle();
        if self.exists("ok") {
            self.click("ok");
        }
        self.wait_for("gate-submit").await;
        let vault = Vault::open(&self.path, &Secret::new(password.into())).unwrap();
        vault.contents().clone()
    }
}

/// The two halves of a files tab.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Side {
    Local,
    Remote,
}

impl Side {
    fn id(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Remote => "remote",
        }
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

pub fn snippet(name: &str, command: &str) -> Snippet {
    Snippet {
        id: SnippetId::new(),
        name: name.into(),
        command: command.into(),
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
    h.connect(&host);
    h.wait_screen("$");
    (h, host)
}

/// The ID of a host on its page.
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
    pub const NEW_TAB: &str = if MAC { "cmd-t" } else { "ctrl-t" };
    pub const CLOSE_TAB: &str = if MAC { "cmd-w" } else { "ctrl-w" };
    pub const REOPEN: &str = if MAC { "cmd-shift-t" } else { "ctrl-shift-t" };
    pub const COPY: &str = if MAC { "cmd-c" } else { "ctrl-shift-c" };
    pub const PASTE: &str = if MAC { "cmd-v" } else { "ctrl-shift-v" };
    pub const FIND: &str = if MAC { "cmd-f" } else { "ctrl-shift-f" };
    pub const PALETTE: &str = if MAC { "cmd-shift-p" } else { "ctrl-shift-p" };
    pub const LARGER: &str = if MAC { "cmd-+" } else { "ctrl-+" };
    pub const SMALLER: &str = if MAC { "cmd--" } else { "ctrl--" };
    pub const NORMAL: &str = if MAC { "cmd-0" } else { "ctrl-0" };
    pub const SPLIT_RIGHT: &str = if MAC { "cmd-d" } else { "ctrl-shift-e" };
    pub const SPLIT_DOWN: &str = if MAC { "cmd-shift-d" } else { "ctrl-shift-o" };
    // In fields, lists and other text, where the toolkit decides.
    pub const SELECT_ALL: &str = if MAC { "cmd-a" } else { "ctrl-a" };
    pub const COPY_TEXT: &str = if MAC { "cmd-c" } else { "ctrl-c" };
    pub const TO_START: &str = if MAC { "cmd-up" } else { "ctrl-home" };
}
