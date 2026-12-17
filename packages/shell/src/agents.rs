//! Claude on the bar (`services::agents`): one icon while Claude Code sessions run or
//! background tasks exist, and the panel it opens.
//!
//! The icon is a four-pointed spark. It twinkles (a quarter turn, dipping as it goes, then a
//! rest) in the accent while something works; turns the warning colour and breathes while a
//! session or task waits for you; and carries a small dot while a finished task waits for a
//! look. Click opens the panel under it: sessions (click one to bring it forward) and tasks
//! (answer, look at the diff, apply or throw away), which live in herdr.

use chrono::Utc;
use rune::{Beat, Color, Easing, El, LoopSpec, Sequence, Tx, col, el, row, text};

use crate::bar::Bar;
use crate::icons::icon;
use crate::panel::{self, Kind, Panel, Side};
use crate::runtime::detach;
use crate::services::agents::{self, Agents, Session, SessionState, Task, TaskState};
use crate::theme::{self, P};
use crate::ui;

pub const WIDTH: f32 = 400.0;

/// Working: a quarter turn that dips and comes back (a four-pointed star looks the same after
/// it, so the loop has no seam), then a rest.
const TWINKLE: &[Beat] = &[
    Beat::new(0.0),
    Beat::new(0.35).rotate(std::f32::consts::FRAC_PI_4).scale(0.62).easing(Easing::EASE_IN),
    Beat::new(0.7).rotate(std::f32::consts::FRAC_PI_2).scale(1.0).easing(Easing::EASE_OUT),
    Beat::new(1.3).rotate(std::f32::consts::FRAC_PI_2),
];

/// The icon, while there's anything to show.
pub fn pill(s: &Bar) -> Option<El> {
    let a = &s.agents;
    if a.is_empty() {
        return None;
    }
    let (needs, working, review) = (a.needs_you() > 0, a.working() > 0, a.to_review() > 0);
    let open = s.panel == Some(Kind::Agents);
    let spark = icon("spark", 16.0).key("agents-icon");
    let spark = if needs {
        spark.color(P.warn_text).looping(LoopSpec::scale(1.1, 0.0, 0.88, 1.08))
    } else if working {
        spark.color(P.accent).looping(LoopSpec::sequence(Sequence::new(TWINKLE).repeating()).essential(true))
    } else {
        spark.color(P.text.alpha(0.85))
    };
    let dot = (review && !needs).then(|| {
        el().key("agents-dot")
            .absolute(18.0, 3.0)
            .size(7.0, 7.0)
            .radius(3.5)
            .fill(P.accent)
            .border(1.5, theme::srgb(0x081216, 0.8))
            .transition(rune::Transition::scale(0.3).combined(rune::Transition::opacity()))
    });
    Some(
        ui::button("agents", ui::rest(open))
            .px(8.0)
            .mr(2.0)
            .transition(rune::Transition::opacity().combined(rune::Transition::scale(0.9)))
            .child(spark)
            .children(dot)
            .on_layout_tx(|s: &mut Bar, rect, tx: &mut Tx| {
                s.agents_x = rect[0];
                tx.live_only();
            })
            .on_press(|s: &mut Bar| s.agents_panel()),
    )
}

pub struct AgentsPanel {
    pub host: panel::Host<AgentsPanel>,
    pub agents: Agents,
}

impl AgentsPanel {
    pub fn new() -> Self {
        Self { host: panel::Host::new(Kind::Agents, Side::Left), agents: Agents::default() }
    }

    /// Opens under the pill at `x` along the bar.
    pub fn show_at(&mut self, x: f32) {
        if let Some(me) = &self.host.me {
            me.set_align(rune::Align::Start, (x - panel::MARGIN).max(0.0));
        }
        if !self.host.open {
            panel::open(self);
        }
    }
}

impl Panel for AgentsPanel {
    fn host(&self) -> &panel::Host<Self> {
        &self.host
    }

    fn host_mut(&mut self) -> &mut panel::Host<Self> {
        &mut self.host
    }
}

pub fn view(s: &AgentsPanel, _: &mut rune::Cx<AgentsPanel>) -> El {
    panel::surface(&s.host, |blur| {
        let new = ui::pill("new-task", "New task…").on_press(|s: &mut AgentsPanel| {
            panel::close(s);
            crate::launcher::toggle("task", None);
        });
        let header = ui::header("Claude").child(new);
        ui::glass_card(blur).child(header).child(body(&s.agents))
    })
}

fn body(a: &Agents) -> El {
    let mut body = col().w_full().gap(8.0);
    if a.is_empty() {
        return body.child(ui::empty("No sessions or tasks")).child(row().w_full().center().pb(6.0).child(ui::small("Start a task from the launcher with @", P.text_faint)));
    }
    if !a.sessions.is_empty() {
        body = body.child(ui::section("Sessions").key("sessions-title")).child(col().key("sessions").w_full().gap(2.0).children(a.sessions.iter().map(session_row)));
    }
    if !a.tasks.is_empty() {
        body = body.child(ui::section("Tasks").key("tasks-title")).child(col().key("tasks").w_full().gap(8.0).children(a.tasks.iter().map(task_card)));
    }
    body
}

/// "now", "4 min", "2 h", "3 d".
fn short_age(since: chrono::DateTime<Utc>) -> String {
    let secs = (Utc::now() - since).num_seconds().max(0);
    match secs {
        0..60 => "now".into(),
        60..3600 => format!("{} min", secs / 60),
        3600..86400 => format!("{} h", secs / 3600),
        _ => format!("{} d", secs / 86400),
    }
}

/// A light for a state: turning arrows while working, a dot otherwise.
fn light(key: String, state: SessionState) -> El {
    match state {
        SessionState::Working => icon("refresh", 13.0).color(P.accent).key(key).looping(rune::LoopSpec::rotation(1.0)),
        SessionState::NeedsYou => el().key(key).size(9.0, 9.0).radius(4.5).fill(P.warn),
        SessionState::Idle => el().key(key).size(9.0, 9.0).radius(4.5).fill(P.text.alpha(0.3)),
    }
}

fn session_row(s: &Session) -> El {
    let status = match s.state {
        SessionState::NeedsYou => s.note.clone().unwrap_or_else(|| "Needs you".into()),
        SessionState::Working => s.prompt.clone().map_or_else(|| "Working".into(), |p| format!("Working · {p}")),
        SessionState::Idle => s.prompt.clone().unwrap_or_else(|| "Idle".into()),
    };
    let status_color = if s.state == SessionState::NeedsYou { P.warn_text } else { P.text_dim };
    let id = s.id.clone();
    let focusable = s.focusable();
    let r = ui::button(format!("session-{}", s.id), Color::TRANSPARENT)
        .w_full()
        .h(48.0)
        .radius(10.0)
        .px(10.0)
        .gap(12.0)
        .child(row().size(14.0, 14.0).center().child(light(format!("session-{}-light", s.id), s.state)))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(2.0)
                .child(text(s.project()).font(theme::STRONG).color(P.text).truncate())
                .child(text(status).font(theme::SMALL).color(status_color).truncate()),
        )
        .child(ui::small(short_age(s.since), P.text_faint));
    if focusable {
        r.on_press(move |p: &mut AgentsPanel| {
            agents::focus_session(&id);
            panel::close(p);
        })
    } else {
        r.inert()
    }
}

fn task_card(t: &Task) -> El {
    let state = match t.state {
        TaskState::Starting => "Starting".to_string(),
        TaskState::Running => format!("Running · {} · {}", plural(t.steps, "step"), short_age(t.started)),
        TaskState::NeedsYou => "Needs you".to_string(),
        TaskState::Done => format!("Done · {}", t.finished.map(short_age).unwrap_or_default()),
        TaskState::Failed => "Failed".to_string(),
    };
    let lit = match t.state {
        TaskState::Starting | TaskState::Running => SessionState::Working,
        TaskState::Failed | TaskState::NeedsYou => SessionState::NeedsYou,
        TaskState::Done => SessionState::Idle,
    };
    let mut card = ui::tile()
        .key(format!("task-{}", t.id))
        .gap(6.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(10.0)
                .child(row().size(14.0, 14.0).center().child(light(format!("task-{}-light", t.id), lit)))
                .child(col().grow(1.0).shrink().gap(2.0).child(text(t.title()).font(theme::STRONG).color(P.text).truncate()).child(ui::small(format!("{} · {state}", t.repo), P.text_dim))),
        );
    if let Some(doing) = t.doing.as_ref().filter(|_| t.running()) {
        card = card.child(row().key("doing").pl(24.0).child(text(doing.clone()).font(theme::SMALL).color(P.text.alpha(0.7)).truncate()));
    }
    if let Some(summary) = t.summary.as_ref().filter(|s| !s.is_empty()) {
        // The first paragraph is the gist; Open has the rest.
        let gist = summary.split("\n\n").next().unwrap_or(summary).replace('\n', " ");
        card = card.child(col().key("summary").w_full().pl(24.0).child(text(gist).font(theme::SMALL).color(P.text.alpha(0.8)).wrap().max_lines(4).w_full()));
    }
    match t.diffstat.as_deref() {
        Some("") if !t.running() => card = card.child(row().key("diffstat").pl(24.0).child(ui::small("No changes", P.text_faint))),
        Some(stat) if !stat.is_empty() => card = card.child(row().key("diffstat").pl(24.0).child(ui::mono(stat.to_string()))),
        _ => {}
    }
    if let Some(question) = t.question.as_ref().filter(|_| t.state == TaskState::NeedsYou) {
        card = card.child(
            col().key("question").w_full().pl(24.0).child(
                col()
                    .w_full()
                    .padding(8.0)
                    .radius(10.0)
                    .fill(P.warn.alpha(0.12))
                    .child(text(question.clone()).font(theme::SMALL).color(P.warn_text).wrap().max_lines(6).w_full()),
            ),
        );
    }
    if let Some(error) = &t.error {
        card = card.child(col().key("error").w_full().pl(24.0).child(text(error.clone()).font(theme::SMALL).color(P.warn_text).wrap().max_lines(4).w_full()));
    }

    let id = t.id.clone();
    let mut buttons = row().key("buttons").w_full().gap(6.0).pl(24.0).pt(2.0);
    let small = |key: &str, label: &str| ui::button(format!("{key}-{id}"), P.fill_hover).h(26.0).radius(13.0).px(11.0).child(ui::small(label.to_string(), P.text));
    if t.diffstat.as_deref().is_some_and(|d| !d.is_empty()) {
        let id = id.clone();
        buttons = buttons.child(small("diff", "Diff").on_press(move |_: &mut AgentsPanel| agents::diff(&id)));
    }
    // Its herdr workspace: "Show" (a question gets the prominent Answer instead).
    let answer = t.state == TaskState::NeedsYou;
    if !answer && t.state != TaskState::Starting {
        let id = id.clone();
        buttons = buttons.child(small("open", "Show").on_press(move |p: &mut AgentsPanel| {
            agents::open(&id);
            panel::close(p);
        }));
    }
    buttons = buttons.child(el().grow(1.0));
    let label = if t.running() { "Stop" } else { "Discard" };
    {
        let id = id.clone();
        buttons = buttons.child(small("discard", label).on_press(move |_: &mut AgentsPanel| detach(agents::discard(id.clone()))));
    }
    if answer {
        let id = id.clone();
        buttons = buttons.child(
            ui::button(format!("answer-{id}"), P.warn)
                .h(26.0)
                .radius(13.0)
                .px(12.0)
                .hover_fill(P.warn.alpha(0.85))
                .child(ui::small("Answer", P.ink))
                .on_press(move |p: &mut AgentsPanel| {
                    agents::open(&id);
                    panel::close(p);
                }),
        );
    } else if t.applicable() {
        let id = id.clone();
        buttons = buttons.child(
            ui::button(format!("apply-{id}"), P.accent)
                .h(26.0)
                .radius(13.0)
                .px(12.0)
                .hover_fill(P.accent.alpha(0.85))
                .child(ui::small("Apply", P.ink))
                .on_press(move |_: &mut AgentsPanel| detach(agents::apply(id.clone()))),
        );
    }
    card.child(buttons)
}

fn plural(n: usize, word: &str) -> String {
    if n == 1 { format!("1 {word}") } else { format!("{n} {word}s") }
}
