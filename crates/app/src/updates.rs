//! Newer versions of the app: when to look for them, and how far the newest one has come.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use async_channel::{Receiver, Sender};
use gpui_kit::{App, AppContext, Context, Entity, Global, SharedString};
use plainshell_update::{Error, Release, Source};

use crate::{background::in_background, settings::Settings};

const HOUR: Duration = Duration::from_secs(60 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Where newer versions come from, or a stand-in for tests. All but the last one may block.
pub trait Updater: Send + Sync {
    fn check(&self) -> Result<Option<Release>, Error>;
    /// The page to download a release from by hand.
    fn page(&self, release: &Release) -> String;
    /// Downloads a release. `progress` gets a percentage.
    fn get(&self, release: &Release, progress: &dyn Fn(u8)) -> Result<PathBuf, Error>;
    /// Installs a download, unless the app has to close first.
    fn install(&self, file: &Path) -> Result<(), Error>;
    /// Has the new version open once this one has closed.
    fn restart(&self, file: &Path, cx: &mut App) -> Result<(), Error>;
}

impl Updater for Source {
    fn check(&self) -> Result<Option<Release>, Error> {
        Source::check(self)
    }

    fn page(&self, release: &Release) -> String {
        Source::page(self, release)
    }

    fn get(&self, release: &Release, progress: &dyn Fn(u8)) -> Result<PathBuf, Error> {
        Source::get(self, release, progress)
    }

    fn install(&self, file: &Path) -> Result<(), Error> {
        self.package.map_or(Ok(()), |package| package.install(file))
    }

    fn restart(&self, file: &Path, cx: &mut App) -> Result<(), Error> {
        match self.package.and_then(|package| package.installer(file)) {
            Some(mut installer) => match installer.spawn() {
                Ok(_) => Ok(()),
                Err(error) => Err(Error::Install(error.to_string())),
            },
            None => {
                cx.restart();
                Ok(())
            }
        }
    }
}

pub struct Updates {
    updater: Arc<dyn Updater>,
    check: Check,
    release: Option<(Release, Stage)>,
    /// When it last began to download without being asked.
    tried: Option<Instant>,
}

enum Check {
    Never,
    Running,
    Newest,
    Failed(SharedString),
}

enum Stage {
    /// With the file, if it was downloaded but not installed yet.
    Found(Option<PathBuf>),
    Getting(u8),
    Installing,
    Installed(PathBuf),
}

/// What the background work reports.
enum Step {
    Got(u8),
    /// Installing it is up to the user.
    Downloaded(PathBuf),
    Installing,
    Done(PathBuf, Result<(), Error>),
    Failed(Error),
}

/// How the window can help an update along.
pub enum Next {
    Nothing,
    /// Open this page, because this copy cannot replace itself.
    Page(String),
    /// Wait until it is time to restart, or for a problem, if there is something to say about it.
    Wait(Receiver<Result<(), Option<SharedString>>>),
    Restart,
}

struct Shared(Entity<Updates>);

impl Global for Shared {}

impl Updates {
    pub fn init(updater: Arc<dyn Updater>, cx: &mut App) {
        let updates = cx.new(|_| Self {
            updater,
            check: Check::Never,
            release: None,
            tried: None,
        });
        cx.set_global(Shared(updates));
    }

    pub fn of(cx: &App) -> Entity<Self> {
        cx.global::<Shared>().0.clone()
    }

    /// Looks for a newer version now and once a day, as long as the user wants that.
    pub fn watch(cx: &mut App) {
        let updates = Self::of(cx);
        cx.spawn(async move |cx| {
            loop {
                cx.update(|cx| {
                    let settings = Settings::get(cx);
                    // A clock that went backwards must not stop this for good.
                    let is_due = now().abs_diff(settings.checked) >= DAY.as_secs();
                    if settings.updates && is_due {
                        updates.update(cx, |updates, cx| updates.look(true, cx));
                    }
                    // If that failed the last time.
                    updates.update(cx, |updates, cx| updates.download(cx));
                });
                cx.background_executor().timer(HOUR).await;
            }
        })
        .detach();
    }

    /// Looks for a newer version because the user asked.
    pub fn check(&mut self, cx: &mut Context<Self>) {
        self.look(false, cx);
    }

    fn look(&mut self, quietly: bool, cx: &mut Context<Self>) {
        if self.release.is_some() || matches!(self.check, Check::Running) {
            return;
        }
        self.check = Check::Running;
        cx.notify();
        let updater = self.updater.clone();
        let answer = in_background(move |answer| {
            let _ = answer.send_blocking(updater.check());
        });
        cx.spawn(async move |this, cx| {
            let Ok(answer) = answer.recv().await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.check = match answer {
                    Ok(Some(release)) => {
                        this.release = Some((release, Stage::Found(None)));
                        this.download(cx);
                        Check::Never
                    }
                    Ok(None) => {
                        // Then it asks again after the next start, which does no harm.
                        let _ = Settings::change(cx, |settings| settings.checked = now());
                        Check::Newest
                    }
                    Err(_) if quietly => Check::Never,
                    Err(error) => Check::Failed(error.to_string().into()),
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// Downloads the newer version, if the user wants that to happen by itself. After a problem it
    /// waits for a day, because downloads are large.
    fn download(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let rests = self.tried.is_some_and(|at| now - at < DAY);
        if rests || !Settings::get(cx).gets_updates() {
            return;
        }
        let Some((release, stage @ Stage::Found(None))) = &mut self.release else {
            return;
        };
        if !release.can_install() {
            return;
        }
        self.tried = Some(now);
        *stage = Stage::Getting(0);
        cx.notify();
        let (updater, release) = (self.updater.clone(), release.clone());
        let steps = in_background(move |steps| {
            let _ = steps.send_blocking(match get(&*updater, &release, &steps) {
                Ok(file) => Step::Downloaded(file),
                Err(error) => Step::Failed(error),
            });
        });
        // Nobody asked for it, so nobody hears of a problem.
        self.follow(steps, cx);
    }

    /// The user has just switched downloading on.
    pub fn download_now(&mut self, cx: &mut Context<Self>) {
        self.tried = None;
        self.download(cx);
    }

    /// Does whatever is next for the newer version.
    pub fn go_on(&mut self, cx: &mut Context<Self>) -> Next {
        let Some((release, stage)) = &mut self.release else {
            return Next::Nothing;
        };
        let file = match stage {
            Stage::Found(_) if !release.can_install() => {
                return Next::Page(self.updater.page(release));
            }
            Stage::Found(file) => file.take(),
            Stage::Getting(_) | Stage::Installing => return Next::Nothing,
            Stage::Installed(_) => return Next::Restart,
        };
        *stage = match file {
            Some(_) => Stage::Installing,
            None => Stage::Getting(0),
        };
        cx.notify();
        let (updater, release) = (self.updater.clone(), release.clone());
        let steps = in_background(move |steps| get_and_install(&*updater, &release, file, &steps));
        Next::Wait(self.follow(steps, cx))
    }

    /// Shows how far the background work is, and returns what came of an installation.
    fn follow(
        &self,
        steps: Receiver<Step>,
        cx: &mut Context<Self>,
    ) -> Receiver<Result<(), Option<SharedString>>> {
        let (tell, told) = async_channel::bounded(1);
        cx.spawn(async move |this, cx| {
            while let Ok(step) = steps.recv().await {
                let result = this.update(cx, |this, cx| this.arrived(step, cx));
                if let Ok(Some(result)) = result {
                    // Nobody may be waiting any more.
                    let _ = tell.try_send(result);
                }
            }
        })
        .detach();
        told
    }

    fn arrived(
        &mut self,
        step: Step,
        cx: &mut Context<Self>,
    ) -> Option<Result<(), Option<SharedString>>> {
        let (_, stage) = self.release.as_mut()?;
        cx.notify();
        let result;
        (*stage, result) = match step {
            Step::Got(percent) => (Stage::Getting(percent), None),
            Step::Downloaded(file) => (Stage::Found(Some(file)), None),
            Step::Installing => (Stage::Installing, None),
            Step::Done(file, Ok(())) => (Stage::Installed(file), Some(Ok(()))),
            Step::Done(file, Err(Error::Declined)) => (Stage::Found(Some(file)), Some(Err(None))),
            // Another try should not depend on this file.
            Step::Done(_, Err(error)) | Step::Failed(error) => {
                let text = error.to_string().into();
                (Stage::Found(None), Some(Err(Some(text))))
            }
        };
        result
    }

    /// Has the new version open once the app has closed.
    pub fn restart(cx: &mut App) -> Result<(), SharedString> {
        let updates = Self::of(cx).read(cx);
        let Some((_, Stage::Installed(file))) = &updates.release else {
            return Ok(());
        };
        let (updater, file) = (updates.updater.clone(), file.clone());
        let result = updater.restart(&file, cx);
        result.map_err(|error| error.to_string().into())
    }

    /// What the user can do about a newer version, or what is happening to it.
    pub fn label(&self) -> Option<SharedString> {
        let (release, stage) = self.release.as_ref()?;
        Some(match stage {
            Stage::Found(None) => format!("Update to {}", release.version).into(),
            Stage::Getting(percent) => format!("Downloading\u{2026} {percent}%").into(),
            Stage::Installing => "Installing\u{2026}".into(),
            Stage::Found(Some(_)) | Stage::Installed(_) => "Restart to update".into(),
        })
    }

    /// Whether nothing can be done right now.
    pub fn is_busy(&self) -> bool {
        let stage = self.release.as_ref().map(|(_, stage)| stage);
        matches!(self.check, Check::Running)
            || matches!(stage, Some(Stage::Getting(_) | Stage::Installing))
    }

    /// What came of looking for a newer version.
    pub fn status(&self) -> Option<SharedString> {
        if let Some((release, stage)) = &self.release {
            let state = match stage {
                Stage::Found(Some(_)) | Stage::Installed(_) => "ready",
                _ => "available",
            };
            return Some(format!("Version {} is {state}.", release.version).into());
        }
        match &self.check {
            Check::Never => None,
            Check::Running => Some("Looking\u{2026}".into()),
            Check::Newest => Some("This is the newest version.".into()),
            Check::Failed(text) => Some(text.clone()),
        }
    }
}

fn get(updater: &dyn Updater, release: &Release, steps: &Sender<Step>) -> Result<PathBuf, Error> {
    updater.get(release, &|percent| {
        let _ = steps.send_blocking(Step::Got(percent));
    })
}

fn get_and_install(
    updater: &dyn Updater,
    release: &Release,
    file: Option<PathBuf>,
    steps: &Sender<Step>,
) {
    let tell = |step| {
        let _ = steps.send_blocking(step);
    };
    let file = match file {
        Some(file) => file,
        None => match get(updater, release, steps) {
            Ok(file) => file,
            Err(error) => return tell(Step::Failed(error)),
        },
    };
    tell(Step::Installing);
    let result = updater.install(&file);
    tell(Step::Done(file, result));
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_secs()
}
