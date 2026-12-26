//! A tab with what a command did on each host.

use std::{
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
    time::Duration,
};

use async_channel::Sender;
use gpui_kit::{
    AnyElement, App, ClickEvent, ClipboardItem, Context, Entity, EntityId, EventEmitter,
    FocusHandle, Focusable, Hsla, IntoElement, KeyDownEvent, Render, Role, SharedString,
    Subscription, TestSupportExt, Window,
    component::{
        ActiveTheme, Disableable, IconName, Sizable, StyledExt,
        button::{Button, ButtonVariants},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        input::{Textarea, TextareaState},
        menu::PopupMenu,
        scroll::ScrollableElement,
    },
    div, point,
    prelude::*,
    px, transparent_black,
};
use plainshell_ssh::{Command, Error, Exit, Output, Target, run_command};
use plainshell_terminal::PlainText;
use plainshell_vault::{HostId, Snippet};

use crate::{
    actions::{Close, NextTab, OpenTerminal, PreviousTab, SESSION},
    connection::{Connection, ConnectionEvent, Mark, SessionEvent},
    snippets::first_line,
    theme, ui,
};

/// At least this much of each host's output is kept, and at most twice as much.
const OUTPUT_BYTES: usize = 128 * 1024;

/// How long new output can wait before it is shown, so that a lot of it stays cheap.
const REFRESH: Duration = Duration::from_millis(100);

/// What the tab asks of the window around it, and which host that is about.
pub struct RunEvent {
    pub host: Option<HostId>,
    pub event: SessionEvent,
}

pub struct RunView {
    snippet: Snippet,
    jobs: Vec<Job>,
    shown: usize,
    output: Entity<TextareaState>,
    wake: Sender<()>,
    whole: FocusHandle,
    /// The host that is shown, in the list.
    row: FocusHandle,
    _focused: [Subscription; 2],
}

/// The command on one host.
struct Job {
    host: HostId,
    connection: Entity<Connection>,
    /// Gone once it was asked to stop.
    command: Option<Command>,
    stop: Stop,
    printed: Arc<Printed>,
    _events: Subscription,
}

#[derive(Clone, Copy, PartialEq)]
enum Stop {
    No,
    Asked,
    Done,
}

/// What the connection's thread and the interface both reach.
struct Printed {
    text: Mutex<PlainText>,
    /// Whether there is more than what was shown last.
    new: AtomicBool,
}

impl Printed {
    fn text(&self) -> MutexGuard<'_, PlainText> {
        self.text.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct Printer {
    printed: Arc<Printed>,
    wake: Sender<()>,
}

impl Output for Printer {
    fn write(&mut self, bytes: &[u8]) {
        self.printed.text().write(bytes);
        self.printed.new.store(true, SeqCst);
        // Full means that it will be shown anyway.
        let _ = self.wake.try_send(());
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Busy,
    Waiting,
    Good,
    Bad,
    Neutral,
}

impl Tone {
    fn color(self, cx: &App) -> Hsla {
        let theme = cx.theme();
        match self {
            Self::Busy => theme.link,
            Self::Waiting => theme.warning,
            Self::Good => theme.success,
            Self::Bad => theme.danger,
            Self::Neutral => theme.muted_foreground,
        }
    }
}

impl Job {
    fn is_open(&self, cx: &App) -> bool {
        self.connection.read(cx).is_open()
    }

    fn status(&self, cx: &App) -> (SharedString, Tone) {
        let connection = self.connection.read(cx);
        let Some(result) = connection.result() else {
            return match self.stop {
                Stop::Asked => ("Stopping\u{2026}".into(), Tone::Busy),
                _ if connection.needs_answer() => ("Needs your answer".into(), Tone::Waiting),
                _ if connection.is_live() => ("Running".into(), Tone::Busy),
                _ => ("Connecting\u{2026}".into(), Tone::Busy),
            };
        };
        if self.stop != Stop::No {
            return ("Stopped".into(), Tone::Neutral);
        }
        let exit = self.command.as_ref().and_then(Command::exit);
        match (result, exit) {
            (Ok(()), Some(Exit::Status(0))) => ("Done".into(), Tone::Good),
            (Ok(()), Some(Exit::Status(code))) => {
                (format!("Failed, exit code {code}").into(), Tone::Bad)
            }
            (Ok(()), Some(Exit::Signal(name))) => {
                (format!("Ended by signal {name}").into(), Tone::Bad)
            }
            (Ok(()), _) => ("Ended".into(), Tone::Neutral),
            (Err(Error::ServerChanged { .. }), _) => ("Different identity".into(), Tone::Bad),
            (Err(Error::NoCommand), _) => ("Did not run".into(), Tone::Bad),
            (Err(_), _) if connection.was_live() => ("Connection lost".into(), Tone::Bad),
            (Err(_), _) => ("Could not connect".into(), Tone::Bad),
        }
    }
}

impl EventEmitter<RunEvent> for RunView {}
impl EventEmitter<PanelEvent> for RunView {}

impl RunView {
    /// Starts on all hosts at once.
    pub fn new(
        snippet: Snippet,
        hosts: Vec<(HostId, SharedString, Target)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (wake, woken) = async_channel::bounded(1);
        cx.spawn_in(window, async move |this, cx| {
            while woken.recv().await.is_ok() {
                if this.update_in(cx, Self::show_output).is_err() {
                    break;
                }
                cx.background_executor().timer(REFRESH).await;
            }
        })
        .detach();
        let whole = cx.focus_handle();
        let _focused = [
            cx.on_focus_in(&whole, window, |this, _, cx| {
                this.emit(SessionEvent::Focused, cx);
            }),
            cx.on_focus(&whole, window, |this, window, cx| this.focus(window, cx)),
        ];
        let mut view = Self {
            snippet,
            jobs: vec![],
            shown: 0,
            output: cx.new(|cx| TextareaState::new(window, cx)),
            wake,
            whole,
            row: cx.focus_handle().tab_stop(true),
            _focused,
        };
        for (host, name, target) in hosts {
            let job = view.start(host, name, target, window, cx);
            view.jobs.push(job);
        }
        view
    }

    /// Gives the keyboard to the question of the host that is shown, if there is one.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        let field = self.job().connection.read(cx).field(cx);
        field.as_ref().unwrap_or(&self.whole).focus(window, cx);
    }

    fn start(
        &self,
        host: HostId,
        name: SharedString,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Job {
        let connection = cx.new(|cx| Connection::new(name, &target, cx).inside_tab());
        let _events = cx.subscribe_in(&connection, window, move |this, from, event, window, cx| {
            this.on_connection(host, from.entity_id(), event, window, cx);
        });
        let printed = Arc::new(Printed {
            text: Mutex::new(PlainText::new(OUTPUT_BYTES)),
            new: AtomicBool::new(false),
        });
        let printer = Printer {
            printed: printed.clone(),
            wake: self.wake.clone(),
        };
        let (command, events) = run_command(target, self.snippet.command.clone(), printer);
        connection.update(cx, |it, cx| it.follow(events, window, cx));
        Job {
            host,
            connection,
            command: Some(command),
            stop: Stop::No,
            printed,
            _events,
        }
    }

    fn emit(&self, event: SessionEvent, cx: &mut Context<Self>) {
        cx.emit(RunEvent { host: None, event });
    }

    /// The host whose output is in view.
    fn job(&self) -> &Job {
        &self.jobs[self.shown]
    }

    fn on_connection(
        &mut self,
        host: HostId,
        from: EntityId,
        event: &ConnectionEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            // Cancels only this host.
            ConnectionEvent::Session(SessionEvent::Close) => self.stop(host, window, cx),
            ConnectionEvent::Session(event) => cx.emit(RunEvent {
                host: Some(host),
                event: event.clone(),
            }),
            // Only terminals connect again by themselves.
            ConnectionEvent::StopTrying => {}
            ConnectionEvent::Entered { .. } => {
                self.show_output(window, cx);
                let shown = self.job().connection.clone();
                if shown.entity_id() == from
                    && self.whole.contains_focused(window, cx)
                    && let Some(field) = shown.read(cx).field(cx)
                {
                    field.focus(window, cx);
                }
                self.emit(SessionEvent::Changed, cx);
                cx.notify();
            }
        }
    }

    /// Runs the command once more on a host where it has ended.
    pub fn again(
        &mut self,
        host: HostId,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = self.jobs.iter().position(|job| job.host == host) else {
            return;
        };
        if self.jobs[at].is_open(cx) {
            return;
        }
        let name = self.jobs[at].connection.read(cx).name.clone();
        self.jobs[at] = self.start(host, name, target, window, cx);
        if at == self.shown {
            self.show(at, window, cx);
        }
        self.emit(SessionEvent::Changed, cx);
    }

    fn stop(&mut self, host: HostId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(job) = self.jobs.iter_mut().find(|job| job.host == host) else {
            return;
        };
        if !job.is_open(cx) {
            return;
        }
        let Some(command) = job.command.take() else {
            return;
        };
        job.stop = Stop::Asked;
        let connection = job.connection.clone();
        let ended = command.stop();
        cx.spawn_in(window, async move |this, cx| {
            ended.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let mut jobs = this.jobs.iter_mut();
                if let Some(job) = jobs.find(|job| job.connection == connection) {
                    job.stop = Stop::Done;
                    connection.update(cx, |it, cx| it.cancelled(window, cx));
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn stop_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hosts: Vec<_> = self.jobs.iter().map(|job| job.host).collect();
        for host in hosts {
            self.stop(host, window, cx);
        }
    }

    /// Stops everything. The result completes once all connections have ended.
    pub fn end(&mut self) -> impl Future<Output = ()> + use<> {
        let commands = self.jobs.iter_mut().filter_map(|job| job.command.take());
        let ended: Vec<_> = commands.map(Command::stop).collect();
        async move {
            for ended in ended {
                ended.await;
            }
        }
    }

    /// How many connections closing this would end.
    pub fn open(&self, cx: &App) -> usize {
        self.jobs.iter().filter(|job| job.is_open(cx)).count()
    }

    pub fn name(&self) -> SharedString {
        self.snippet.name.clone().into()
    }

    /// What matters most comes first.
    pub fn mark(&self, cx: &App) -> Mark {
        let tones: Vec<_> = self.jobs.iter().map(|job| job.status(cx).1).collect();
        let order = [
            (Tone::Waiting, Mark::Asks),
            (Tone::Busy, Mark::Busy),
            (Tone::Bad, Mark::Failed),
            (Tone::Good, Mark::Done),
        ];
        let mark = order.into_iter().find(|(tone, _)| tones.contains(tone));
        mark.map_or(Mark::Ended, |(_, mark)| mark)
    }

    pub fn menu(&self, entries: PopupMenu) -> PopupMenu {
        entries
            .action_context(self.whole.clone())
            .menu("Open terminal", Box::new(OpenTerminal))
    }

    pub fn is_live_on(&self, host: HostId, cx: &App) -> bool {
        let mut jobs = self.jobs.iter().filter(|job| job.host == host);
        jobs.any(|job| job.connection.read(cx).is_live())
    }

    fn show(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = at;
        let printed = self.job().printed.clone();
        printed.new.store(false, SeqCst);
        let text = SharedString::from(printed.text().text().to_owned());
        self.output.update(cx, |output, cx| {
            output.set_value(text, window, cx);
            to_end(output, cx);
        });
        cx.notify();
    }

    /// Shows what is new. The view stays at the end, or wherever someone is reading or selecting.
    fn show_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let printed = self.job().printed.clone();
        if !printed.new.swap(false, SeqCst) {
            return;
        }
        let text = SharedString::from(printed.text().text().to_owned());
        self.output.update(cx, |output, cx| {
            let line = output.line_height().unwrap_or(px(20.));
            let offset = output.scroll_offset();
            let below = output.content_height_f64()
                + output.scroll_y_f64()
                + -f64::from(f32::from(output.input_bounds().size.height));
            let selected = output.selected_range();
            let upwards = output.is_selection_reversed();
            // Text that someone is selecting must not move away.
            let following = below < f64::from(f32::from(line)) * 2. && selected.is_empty();
            let old = output.value();
            // Not when the start was cut off, as other text would be selected then.
            let same = old.get(..selected.end) == text.get(..selected.end);
            output.set_value(text, window, cx);
            if same && !selected.is_empty() {
                output.set_selected_range_with_direction(selected, upwards, cx);
            }
            if following {
                to_end(output, cx);
            } else {
                output.set_scroll_offset(offset, cx);
            }
        });
        cx.notify();
    }

    fn copy(&self, cx: &mut Context<Self>) {
        let text = self.job().printed.text().text().to_owned();
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.whole.is_focused(window) && !self.row.is_focused(window) {
            return;
        }
        let to = match event.keystroke.key.as_str() {
            "up" => self.shown.saturating_sub(1),
            "down" => (self.shown + 1).min(self.jobs.len() - 1),
            _ => return,
        };
        self.show(to, window, cx);
        cx.stop_propagation();
    }

    /// Everything in a few words, for the top of the tab.
    fn summary(&self, cx: &App) -> String {
        let count = |tone| {
            let tones = self.jobs.iter().map(|job| job.status(cx).1);
            tones.filter(|t| *t == tone).count()
        };
        let mut parts = vec![format!("{} of {} done", count(Tone::Good), self.jobs.len())];
        for (tone, words) in [
            (Tone::Bad, "failed"),
            (Tone::Waiting, "waiting for you"),
            (Tone::Busy, "running"),
        ] {
            match count(tone) {
                0 => {}
                n => parts.push(format!("{n} {words}")),
            }
        }
        let stopped = self.jobs.iter().filter(|job| job.stop != Stop::No);
        match stopped.filter(|job| !job.is_open(cx)).count() {
            0 => {}
            n => parts.push(format!("{n} stopped")),
        }
        parts.join(", ")
    }

    fn header(&self, cx: &Context<Self>) -> AnyElement {
        let summary = SharedString::from(self.summary(cx));
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .font_family(cx.theme().mono_font_family.clone())
                            .child(first_line(&self.snippet.command)),
                    )
                    .child(
                        div()
                            .id("run-summary")
                            .role(Role::Status)
                            .test_support()
                            .aria_label(summary.clone())
                            .child(ui::hint(summary, cx)),
                    ),
            )
            .when(self.jobs.len() > 1, |header| {
                let stoppable = |job: &Job| job.stop == Stop::No && job.is_open(cx);
                header.child(
                    Button::new("run-stop-all")
                        .small()
                        .label("Stop all")
                        .disabled(!self.jobs.iter().any(stoppable))
                        .on_click(cx.listener(|this, _, window, cx| this.stop_all(window, cx))),
                )
            })
            .into_any_element()
    }

    fn host_row(&self, at: usize, job: &Job, cx: &Context<Self>) -> AnyElement {
        let name = job.connection.read(cx).name.clone();
        let (status, tone) = job.status(cx);
        let shown = at == self.shown;
        div()
            .id(("run-host", at))
            .role(Role::ListBoxOption)
            .test_support()
            .aria_label(SharedString::from(format!("{name}, {status}")))
            .aria_selected(shown)
            .when(shown, |row| row.track_focus(&self.row))
            .border_1()
            .border_color(transparent_black())
            .focus_visible(|row| row.border_color(cx.theme().ring))
            .v_flex()
            .px_2()
            .py_1()
            .rounded(cx.theme().radius)
            .when(shown, |row| row.bg(cx.theme().accent))
            .when(!shown, |row| row.hover(|row| row.bg(cx.theme().muted)))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.show(at, window, cx);
                this.focus(window, cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_none()
                            .size(px(6.))
                            .rounded_full()
                            .bg(tone.color(cx)),
                    )
                    .child(div().truncate().text_sm().child(name)),
            )
            .child(
                div()
                    .pl(px(14.))
                    .truncate()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(status),
            )
            .into_any_element()
    }

    /// The host in view, unless there is something else to deal with first.
    fn result(&self, cx: &Context<Self>) -> AnyElement {
        let job = self.job();
        let host = job.host;
        let connection = job.connection.read(cx);
        let (status, _) = job.status(cx);
        let printed = job.printed.text();
        let (empty, cut) = (printed.text().is_empty(), printed.is_cut());
        drop(printed);

        let button = if connection.is_open() {
            Button::new("run-stop")
                .small()
                .label("Stop")
                .disabled(job.stop != Stop::No)
                .on_click(cx.listener(move |this, _, window, cx| this.stop(host, window, cx)))
        } else {
            Button::new("run-again")
                .small()
                .label("Run again")
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(RunEvent {
                        host: Some(host),
                        event: SessionEvent::Reconnect,
                    });
                }))
        };
        let note = match connection.result() {
            // A server that reports the end has really ended it.
            Some(Err(Error::Cancelled)) => Some(ui::hint(
                "The command was asked to end, but the server did not confirm it. It may still \
                 be running there.",
                cx,
            )),
            Some(Err(error)) => Some(ui::error("run-error", error.to_string(), cx)),
            _ => None,
        };
        let title = SharedString::from(format!("{}: {status}", connection.name));
        div()
            .v_flex()
            .size_full()
            .gap_2()
            .p_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("run-status")
                            .role(Role::Status)
                            .test_support()
                            .aria_label(title.clone())
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_semibold()
                            .child(title),
                    )
                    .child(
                        Button::new("run-copy")
                            .ghost()
                            .small()
                            .icon(IconName::Copy)
                            .tooltip("Copy output")
                            .accessibility_label("Copy output")
                            .disabled(empty)
                            .on_click(cx.listener(|this, _, _, cx| this.copy(cx))),
                    )
                    .child(button),
            )
            .children(note)
            .when(cut, |result| {
                result.child(
                    div()
                        .id("run-cut")
                        .test_support()
                        .child(ui::hint("There was more output. Only the end is kept.", cx)),
                )
            })
            .child(if empty {
                let text = if connection.is_open() {
                    "No output yet"
                } else {
                    "No output"
                };
                ui::hint(text, cx)
            } else {
                div()
                    .id("run-output")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .font_family(cx.theme().mono_font_family.clone())
                    .child(
                        Textarea::new(&self.output)
                            .readonly(true)
                            .h_full()
                            .text_sm()
                            .aria_label("Output"),
                    )
                    .into_any_element()
            })
            .into_any_element()
    }
}

fn to_end(output: &mut TextareaState, cx: &mut Context<TextareaState>) {
    // More than there is. Drawing limits it to the end.
    output.set_scroll_offset(point(px(0.), px(-1e9)), cx);
}

impl Focusable for RunView {
    /// Never a field: see the files.
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.whole.clone()
    }
}

impl BasePanel for RunView {
    fn panel_name(&self) -> &'static str {
        "run"
    }

    fn zoomable(&self, _: &App) -> bool {
        false
    }

    fn on_removed(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.emit(SessionEvent::Closed, cx);
    }
}

impl Panel for RunView {
    /// The tabs at the top of the window do that.
    fn title_bar(&self, _: &App) -> bool {
        false
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Render for RunView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let connection = self.job().connection.clone();
        let cover = connection.update(cx, |connection, cx| connection.cover(cx));
        let rows = self.jobs.iter().enumerate();
        let rows: Vec<_> = rows.map(|(at, job)| self.host_row(at, job, cx)).collect();
        div()
            .id(("run", cx.entity_id()))
            .test_support()
            .key_context(SESSION)
            .track_focus(&self.whole)
            .on_key_down(cx.listener(Self::key_down))
            .on_action(cx.listener(|this, _: &Close, _, cx| this.emit(SessionEvent::Close, cx)))
            .on_action(cx.listener(|this, _: &OpenTerminal, _, cx| {
                let host = Some(this.job().host);
                let event = SessionEvent::OpenTerminal;
                cx.emit(RunEvent { host, event });
            }))
            .on_action(cx.listener(|this, _: &NextTab, _, cx| {
                this.emit(SessionEvent::Step(1), cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousTab, _, cx| {
                this.emit(SessionEvent::Step(-1), cx);
            }))
            .size_full()
            .p_1()
            .bg(theme::look(cx).bar)
            .child(
                ui::pane(cx).child(self.header(cx)).child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .child(
                            div()
                                .flex_none()
                                .w(px(170.))
                                .h_full()
                                .border_r_1()
                                .border_color(cx.theme().border)
                                .child(
                                    div()
                                        .size_full()
                                        .p_2()
                                        .child(
                                            div()
                                                .id("run-hosts")
                                                .role(Role::ListBox)
                                                .aria_label("Hosts")
                                                .v_flex()
                                                .gap_1()
                                                .children(rows),
                                        )
                                        .overflow_y_scrollbar(),
                                ),
                        )
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .child(match cover {
                                    Some(cover) => cover,
                                    None => self.result(cx),
                                }),
                        ),
                ),
            )
    }
}
