//! What is being copied, what still has to be, and how it went.

use std::time::{Duration, Instant};

use gpui_kit::{
    AnyElement, Context, EventEmitter, IntoElement, Render, Role, ScrollStrategy, SharedString,
    Task, TestSupportExt, UniformListScrollHandle, Window,
    assets::IconName,
    component::{
        ActiveTheme, Icon, Sizable, StyledExt, WindowExt,
        button::{Button, ButtonVariants},
        progress::Progress as Bar,
    },
    div,
    prelude::*,
    px, relative, uniform_list,
};
use plainshell_ssh::files::{Arrived, Copy, FileError, Files, Problem, Progress};

use crate::ui;

/// How often the speed is measured.
const TICK: Duration = Duration::from_secs(1);
/// How often progress is drawn at most.
const REDRAW: Duration = Duration::from_millis(50);
const ROW_HEIGHT: f32 = 30.;
/// More than this would take the room that the files need.
const ROWS_IN_VIEW: usize = 4;
/// How many problems are listed one by one.
const LISTED: usize = 100;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Direction {
    Up,
    Down,
}

fn direction(copy: &Copy) -> Direction {
    match copy {
        Copy::Upload { .. } => Direction::Up,
        Copy::Download { .. } => Direction::Down,
    }
}

pub(crate) enum QueueEvent {
    /// Something new is in the folder it was copied to.
    Arrived(Direction),
    /// It started or stopped being busy.
    Changed,
}

struct Job {
    id: usize,
    name: SharedString,
    copy: Copy,
    replace: bool,
    /// What does not have to be copied again when this is retried.
    arrived: Arrived,
    state: State,
}

enum State {
    Waiting,
    Running {
        progress: Progress,
        /// Bytes per second, and the bytes when that was measured.
        speed: Option<u64>,
        measured: u64,
    },
    Done(Vec<Problem>),
    Failed(FileError),
    Cancelled,
}

impl State {
    fn is_unfinished(&self) -> bool {
        matches!(self, Self::Waiting | Self::Running { .. })
    }
}

/// The work for the job that is running. Dropping it cancels the copy.
struct Running {
    id: usize,
    _copying: Task<()>,
    /// `None` while a cancelled copy cleans up.
    _measuring: Option<Task<()>>,
}

pub(crate) struct Queue {
    /// `None` while there is no connection. Jobs wait for the next one.
    files: Option<Files>,
    jobs: Vec<Job>,
    next_id: usize,
    running: Option<Running>,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<QueueEvent> for Queue {}

impl Queue {
    pub fn new() -> Self {
        Self {
            files: None,
            jobs: vec![],
            next_id: 0,
            running: None,
            scroll: UniformListScrollHandle::new(),
        }
    }

    pub fn connected(&mut self, files: Files, cx: &mut Context<Self>) {
        self.files = Some(files);
        self.run_next(cx);
    }

    pub fn disconnected(&mut self, cx: &mut Context<Self>) {
        self.files = None;
        cx.notify();
    }

    /// How many are not finished.
    pub fn unfinished(&self) -> usize {
        let unfinished = self.jobs.iter().filter(|job| job.state.is_unfinished());
        unfinished.count()
    }

    pub fn unfinished_in(&self, way: Direction) -> usize {
        let jobs = self.jobs.iter().filter(|job| job.state.is_unfinished());
        jobs.filter(|job| direction(&job.copy) == way).count()
    }

    pub fn is_empty(&self) -> bool {
        self.jobs.is_empty()
    }

    /// Copies these after everything that is waiting already. Each is replaced or not.
    pub fn add(
        &mut self,
        jobs: impl IntoIterator<Item = (SharedString, Copy, bool)>,
        cx: &mut Context<Self>,
    ) {
        for (name, copy, replace) in jobs {
            self.jobs.push(Job {
                id: self.next_id,
                name,
                copy,
                replace,
                arrived: Arrived::default(),
                state: State::Waiting,
            });
            self.next_id += 1;
        }
        self.run_next(cx);
    }

    /// Stops everything that is not finished.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.running = None;
        for job in &mut self.jobs {
            if job.state.is_unfinished() {
                job.state = State::Cancelled;
            }
        }
        self.changed(cx);
    }

    fn changed(&self, cx: &mut Context<Self>) {
        cx.emit(QueueEvent::Changed);
        cx.notify();
    }

    fn job(&mut self, id: usize) -> Option<&mut Job> {
        self.jobs.iter_mut().find(|job| job.id == id)
    }

    fn run_next(&mut self, cx: &mut Context<Self>) {
        self.changed(cx);
        let Some(files) = self.files.as_ref().filter(|_| self.running.is_none()) else {
            return;
        };
        let waiting = |job: &Job| matches!(job.state, State::Waiting);
        let Some(ix) = self.jobs.iter().position(waiting) else {
            return;
        };
        self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        let job = &mut self.jobs[ix];
        job.state = State::Running {
            progress: Progress::default(),
            speed: None,
            measured: 0,
        };
        let id = job.id;
        let mut transfer = files.transfer(job.copy.clone(), job.replace, job.arrived.clone());
        let copying = cx.spawn(async move |this, cx| {
            let mut drawn: Option<Instant> = None;
            while let Some(progress) = transfer.next().await {
                let due = drawn.is_none_or(|drawn| drawn.elapsed() >= REDRAW);
                let shown = this.update(cx, |this, cx| {
                    this.advance(id, progress);
                    if due {
                        cx.notify();
                    }
                });
                if shown.is_err() {
                    return;
                }
                if due {
                    drawn = Some(Instant::now());
                }
            }
            let result = transfer.finish().await;
            let _ = this.update(cx, |this, cx| this.finished(id, result, cx));
        });
        let measuring = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, |this, cx| this.measure(id, cx)).is_err() {
                    return;
                }
            }
        });
        self.running = Some(Running {
            id,
            _copying: copying,
            _measuring: Some(measuring),
        });
    }

    fn advance(&mut self, id: usize, now: Progress) {
        if let Some(State::Running { progress, .. }) = self.job(id).map(|job| &mut job.state) {
            *progress = now;
        }
    }

    /// Measured at fixed times, so that a copy that has stalled shows that.
    fn measure(&mut self, id: usize, cx: &mut Context<Self>) {
        if let Some(State::Running {
            progress,
            speed,
            measured,
        }) = self.job(id).map(|job| &mut job.state)
        {
            let now = progress.bytes.saturating_sub(*measured) / TICK.as_secs().max(1);
            *speed = Some(speed.map_or(now, |last| (last + now) / 2));
            *measured = progress.bytes;
            cx.notify();
        }
    }

    fn finished(
        &mut self,
        id: usize,
        result: Result<Vec<Problem>, FileError>,
        cx: &mut Context<Self>,
    ) {
        self.running = None;
        if matches!(result, Err(FileError::Lost)) {
            // The others would fail as well. They go on once there is a connection again.
            self.files = None;
        }
        if let Some(job) = self.job(id) {
            let direction = direction(&job.copy);
            job.state = match result {
                Ok(problems) => State::Done(problems),
                Err(error) => State::Failed(error),
            };
            cx.emit(QueueEvent::Arrived(direction));
        }
        self.run_next(cx);
    }

    fn cancel(&mut self, id: usize, cx: &mut Context<Self>) {
        let Some(job) = self.job(id).filter(|job| job.state.is_unfinished()) else {
            return;
        };
        job.state = State::Cancelled;
        let direction = direction(&job.copy);
        if self.running.as_ref().is_some_and(|it| it.id == id) {
            self.running = None;
            if let Some(files) = &self.files {
                self.running = Some(Self::clean_up(id, direction, files, cx));
            }
        }
        self.run_next(cx);
    }

    /// Waits until a cancelled copy has removed its unfinished file. The next one starts after
    /// that.
    fn clean_up(id: usize, direction: Direction, files: &Files, cx: &Context<Self>) -> Running {
        let idle = files.idle();
        let cleaning = cx.spawn(async move |this, cx| {
            idle.await;
            let _ = this.update(cx, |this, cx| {
                this.running = None;
                // Part of a folder can have arrived.
                cx.emit(QueueEvent::Arrived(direction));
                this.run_next(cx);
            });
        });
        Running {
            id,
            _copying: cleaning,
            _measuring: None,
        }
    }

    fn retry(&mut self, id: usize, replace: bool, cx: &mut Context<Self>) {
        let Some(job) = self.job(id).filter(|job| !job.state.is_unfinished()) else {
            return;
        };
        job.state = State::Waiting;
        job.replace |= replace;
        self.run_next(cx);
    }

    fn clear_finished(&mut self, cx: &mut Context<Self>) {
        self.jobs.retain(|job| job.state.is_unfinished());
        self.changed(cx);
    }

    fn show_problems(&self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(job) = self.jobs.iter().find(|job| job.id == id) else {
            return;
        };
        let State::Done(problems) = &job.state else {
            return;
        };
        let name = job.name.clone();
        let more = problems.len().saturating_sub(LISTED);
        let problems: Vec<_> = problems.iter().take(LISTED).cloned().collect();
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let text = SharedString::from(
                problems
                    .iter()
                    .map(|p| format!("{}: {}", p.name, p.reason))
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
            alert
                .title(format!("Not copied from \u{201c}{name}\u{201d}"))
                .child(
                    div()
                        .id("problems")
                        .role(Role::Label)
                        .test_support()
                        .aria_label(text)
                        .v_flex()
                        .gap_2()
                        .max_h(px(240.))
                        .overflow_y_scroll()
                        .children(problems.iter().map(|problem| {
                            div()
                                .v_flex()
                                .text_sm()
                                .child(problem.name.clone())
                                .child(ui::hint(problem.reason.clone(), cx))
                        }))
                        .when(more > 0, |list| list.child(format!("and {more} more"))),
                )
                .ok_text("Close")
        });
    }

    fn status(&self, job: &Job) -> String {
        match &job.state {
            State::Waiting if self.files.is_none() => "Waiting for the connection".into(),
            State::Waiting => "Waiting".into(),
            State::Running {
                progress, speed, ..
            } => {
                let p = progress;
                if p.total_files == 0 {
                    return "Starting\u{2026}".into();
                }
                let mut text = if p.total_files == 1 {
                    let (now, all) = (ui::size(p.bytes), ui::size(p.total_bytes));
                    format!("{now} of {all}")
                } else {
                    format!("{} of {} files", p.files, p.total_files)
                };
                if let Some(speed) = speed {
                    text += &format!(", {}/s", ui::size(*speed));
                }
                text
            }
            State::Done(problems) => match problems.len() {
                0 => "Done".into(),
                n => format!("Done, {n} not copied"),
            },
            State::Failed(error) => error.to_string(),
            State::Cancelled => "Cancelled".into(),
        }
    }

    fn row(&self, ix: usize, cx: &Context<Self>) -> AnyElement {
        let job = &self.jobs[ix];
        let id = job.id;
        let status = SharedString::from(self.status(job));
        let theme = cx.theme();
        let icon = match direction(&job.copy) {
            Direction::Up => IconName::Upload,
            Direction::Down => IconName::Download,
        };
        let button = |id: &'static str, label: &'static str| {
            Button::new(id).ghost().xsmall().accessibility_label(label)
        };
        let failed = matches!(job.state, State::Failed(_));
        let mut buttons = vec![];
        match &job.state {
            State::Waiting | State::Running { .. } => buttons.push(
                button("cancel-copy", "Cancel")
                    .icon(IconName::Close)
                    .tooltip("Cancel")
                    .on_click(cx.listener(move |this, _, _, cx| this.cancel(id, cx))),
            ),
            State::Failed(FileError::Exists) => buttons.push(
                button("replace-copy", "Replace")
                    .label("Replace")
                    .on_click(cx.listener(move |this, _, _, cx| this.retry(id, true, cx))),
            ),
            State::Done(problems) if problems.is_empty() => {}
            state => {
                if matches!(state, State::Done(_)) {
                    buttons.push(
                        button("problems-copy", "Details")
                            .label("Details")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.show_problems(id, window, cx)
                            })),
                    );
                }
                buttons.push(
                    button("retry-copy", "Try again")
                        .icon(IconName::RotateCw)
                        .tooltip("Try again")
                        .on_click(cx.listener(move |this, _, _, cx| this.retry(id, false, cx))),
                );
            }
        }
        let bar = match &job.state {
            State::Running { progress, .. } if progress.total_bytes > 0 => {
                let part = progress.bytes as f64 / progress.total_bytes as f64;
                Some(
                    div().flex_none().w(px(90.)).child(
                        Bar::new("progress")
                            .value((part * 100.) as f32)
                            .accessibility_label(format!("Copying {}", job.name))
                            .xsmall(),
                    ),
                )
            }
            _ => None,
        };
        div()
            .id(("transfer", ix))
            .role(Role::Status)
            .test_support()
            .aria_label(format!("{}: {status}", job.name))
            .flex()
            .items_center()
            .gap_2()
            .w_full()
            .h(px(ROW_HEIGHT))
            .px_3()
            .text_sm()
            .child(
                Icon::new(icon)
                    .xsmall()
                    .flex_none()
                    .text_color(theme.muted_foreground),
            )
            .child(div().flex_1().min_w_0().truncate().child(job.name.clone()))
            .children(bar)
            .child(
                div()
                    .min_w_0()
                    .max_w(relative(0.6))
                    .truncate()
                    .text_xs()
                    .text_color(if failed {
                        theme.danger
                    } else {
                        theme.muted_foreground
                    })
                    .child(status),
            )
            .children(buttons)
            .into_any_element()
    }

    fn header(&self, cx: &Context<Self>) -> impl IntoElement {
        let (all, unfinished) = (self.jobs.len(), self.unfinished());
        let text = SharedString::from(if unfinished == 0 {
            "Transfers".to_owned()
        } else {
            format!("Transfers, {} of {all} finished", all - unfinished)
        });
        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(ROW_HEIGHT))
            .px_3()
            .child(
                div()
                    .id("transfers-title")
                    .role(Role::Status)
                    .test_support()
                    .aria_label(text.clone())
                    .text_sm()
                    .font_semibold()
                    .child(text),
            )
            .when(unfinished < all, |header| {
                header.child(
                    Button::new("clear-finished")
                        .ghost()
                        .xsmall()
                        .label("Clear finished")
                        .on_click(cx.listener(|this, _, _, cx| this.clear_finished(cx))),
                )
            })
    }
}

impl Render for Queue {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.jobs.len().min(ROWS_IN_VIEW);
        div()
            .id("transfers")
            .test_support()
            .v_flex()
            .flex_none()
            .w_full()
            .pb_1()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(self.header(cx))
            .child(
                uniform_list(
                    "transfer-list",
                    self.jobs.len(),
                    cx.processor(|this, shown: std::ops::Range<usize>, _, cx| {
                        shown.map(|ix| this.row(ix, cx)).collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.scroll)
                .w_full()
                .h(px(ROW_HEIGHT * rows as f32)),
            )
    }
}

/// The start of a list of names, and how many more there are.
pub(crate) fn some_of(names: &[SharedString]) -> String {
    const NAMED: usize = 5;
    let mut text = names
        .iter()
        .take(NAMED)
        .map(|name| format!("\u{201c}{name}\u{201d}"))
        .collect::<Vec<_>>()
        .join(", ");
    if names.len() > NAMED {
        text += &format!(" and {} more", names.len() - NAMED);
    }
    text
}
