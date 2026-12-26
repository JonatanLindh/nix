//! Being rid of something that was asked for: what that would do, and a button
//! to do it.

use collect::{
    Collector, Done, Part, Proposal, Refusal, Removals, Standing, Subject, User, Want,
    removal::{Fate, Leaving},
    storage::Kind,
};
use serde::Deserialize;
use topcoat::{
    Result,
    context::{Cx, context},
    icon::icon,
    router::{
        content::Form,
        error::{RouterErrorExt, SeeOther, see_other},
        page, path_param, query_params, route,
    },
    view::{View, class, component, view},
};

use crate::{
    auth, icons,
    parts::{BUTTON, BUTTON_MAIN},
    words,
};

path_param!(request);
path_param!(part);

pub fn address(subject: Subject, part: Part) -> String {
    match subject {
        Subject::Request(id) => format!("/request/{id}/{part}"),
        Subject::Title(Kind::Show, id) => format!("/storage/show/{id}/{part}"),
        Subject::Title(Kind::Film, id) => format!("/storage/film/{id}/{part}"),
    }
}

/// Where people came from.
fn back(subject: Subject) -> &'static str {
    match subject {
        Subject::Request(_) => "/",
        Subject::Title(..) => super::admin::storage::PAGE,
    }
}

fn requested(cx: &Cx) -> Option<(Subject, Part)> {
    Some((Subject::Request(request(cx).parse().ok()?), Part::parse(part(cx))?))
}

fn stored(cx: &Cx) -> Option<(Subject, Part)> {
    let kind = match super::kind(cx) {
        "show" => Kind::Show,
        "film" => Kind::Film,
        _ => return None,
    };
    Some((
        Subject::Title(kind, super::id(cx).parse().ok()?),
        Part::parse(part(cx))?,
    ))
}

#[query_params(error = bad_request)]
struct Query {
    done: Option<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct Input {
    want: String,
}

fn explain(refusal: &Refusal) -> String {
    match refusal {
        Refusal::NotFound => "It isn't here any more.".to_owned(),
        Refusal::NotAllowed => "Only whoever asked for it can do that.".to_owned(),
        Refusal::Changed => "Something changed in the meantime. This is how it is now.".to_owned(),
        Refusal::Failed(error) => format!("That didn't work: {error}. Try again in a moment."),
    }
}

#[page("/request/{request}/{part}")]
async fn removal(cx: &Cx) -> Result<impl View> {
    let user = auth::require_user(cx).await?;
    let (subject, part) = requested(cx).ok_or_not_found()?;
    Ok(view! { looked_at(user: &user, subject: subject, part: part) })
}

#[page("/storage/{kind}/{id}/{part}")]
async fn removal_of_title(cx: &Cx) -> Result<impl View> {
    let user = auth::require_admin(cx).await?;
    let (subject, part) = stored(cx).ok_or_not_found()?;
    Ok(view! { looked_at(user: &user, subject: subject, part: part) })
}

#[component]
async fn looked_at(cx: &Cx, user: &User, subject: Subject, part: Part) -> Result<impl View> {
    let query = query_params::<Query>(cx)?;
    let done = match query.done.as_deref() {
        Some("removed") => Some("It's gone. What still has to seed goes by itself later."),
        Some("asked") => Some("Thanks! Whoever looks after the server takes a look before it's deleted."),
        Some("kept") => Some("It stays."),
        Some("listed") => {
            Some("Nothing was removed: this page only lists what would go, for now. It's in the server's log.")
        }
        _ => None,
    };
    let proposal = match done {
        Some(_) => None,
        None => Some(context::<Collector>(cx).propose(user, subject, part).await),
    };
    let error = query.error.as_deref().map(|error| match error {
        "changed" => explain(&Refusal::Changed),
        "refused" => explain(&Refusal::NotAllowed),
        _ => "That didn't work, or only in part. Try again in a moment.".to_owned(),
    });
    Ok(view! {
        <div class="mx-auto mt-6 max-w-xl rounded-xl border border-line p-1">
            <div class="space-y-4 rounded-lg border border-line-strong bg-panel p-5">
                if let Some(error) = error {
                    <p role="alert" class="text-bad">(error)</p>
                }
                match proposal {
                    None => {
                        <p role="status">(done.unwrap_or_default())</p>
                        <a href=(back(subject)) class=(BUTTON)>"Back"</a>
                    }
                    Some(Err(refusal)) => {
                        <p>(explain(&refusal))</p>
                        <a href=(back(subject)) class=(BUTTON)>"Back"</a>
                    }
                    Some(Ok(proposal)) => proposed(proposal: &proposal, user: user),
                }
            </div>
        </div>
    })
}

/// What happens, in a line each.
fn consequences(proposal: &Proposal) -> Vec<String> {
    let plan = &proposal.plan;
    let mut lines = Vec::new();
    let is_film = proposal.part == Part::All;
    if proposal.standing == Standing::Asked {
        lines.push("The request is withdrawn. Nothing was downloaded yet.".to_owned());
        return lines;
    }
    if proposal.standing == Standing::OnItsWay {
        lines.push("It's no longer looked for or downloaded.".to_owned());
    } else if proposal.is_partial {
        lines.push("The rest of the season isn't fetched any more, nor any episode still to come.".to_owned());
    }
    match plan.files.len() {
        0 => {}
        _ if is_film => lines.push("The film is deleted, for everyone.".to_owned()),
        1 => lines.push("The episode that's here is deleted, for everyone.".to_owned()),
        n => lines.push(format!("The {n} episodes that are here are deleted, for everyone.")),
    }
    match plan.kept {
        0 => {}
        1 => lines.push("1 episode was here before it was asked for, and stays.".to_owned()),
        n => lines.push(format!("{n} episodes were here before it was asked for, and stay.")),
    }
    let size = |bytes: i64| words::bytes(bytes.max(0) as u64);
    match (plan.now, plan.later) {
        (0, 0) => {}
        (now, 0) => lines.push(format!("That frees {}.", size(now))),
        (0, later) => lines.push(format!(
            "That frees {}, once the downloads have been shared for long enough.",
            size(later)
        )),
        (now, later) => lines.push(format!(
            "That frees {} now, and {} once the downloads have been shared for long enough.",
            size(now),
            size(later)
        )),
    }
    lines
}

fn fate(torrent: &Leaving) -> String {
    let days = |minutes: i64| match minutes / (24 * 60) {
        1 => "1 day".to_owned(),
        days => format!("{days} days"),
    };
    let what = match torrent.fate {
        Fate::Remove => "Removed now".to_owned(),
        Fate::RemoveIfBarely(_) => "Removed now: too little was downloaded to have to seed it".to_owned(),
        Fate::Seed(None) => "Removed once it has seeded to its limit".to_owned(),
        Fate::Seed(Some(minutes)) => format!("Private: removed once it has seeded for {}", days(minutes)),
        Fate::Shared => "Stays: other episodes came with it".to_owned(),
        Fate::Unknown => "Left alone: no telling which indexer it's from. Remove it by hand".to_owned(),
    };
    format!("{what} · {}", words::bytes(torrent.size.max(0) as u64))
}

#[component]
async fn proposed(cx: &Cx, proposal: &Proposal, user: &User) -> Result<impl View> {
    let is_here = proposal.standing == Standing::Here;
    let heading = match (is_here, user.admin) {
        (false, _) => "Cancel",
        (true, true) => "Delete",
        (true, false) => "Done with",
    };
    let others = proposal.others.join(", ");
    let blocked = if proposal.plan.entangled {
        Some("It's part of a download that also has another season, so it can't be removed by itself yet.".to_owned())
    } else if !is_here && !others.is_empty() {
        Some(format!("{others} asked for it too, so it can't be cancelled here."))
    } else {
        None
    };
    let (want, button) = match (is_here, user.admin) {
        (false, _) => ("cancel", "Cancel it"),
        (true, true) => ("delete", "Delete it"),
        (true, false) => ("ask", "Ask to have it deleted"),
    };
    let only_lists = context::<Collector>(cx).removals() == Removals::List;
    Ok(view! {
        <h1 class="flex items-center gap-2.5 text-[17px] font-medium">
            icon(data: icons::TRASH, size: 18)
            (format!("{heading} {} {}", proposal.title, proposal.subtitle))
        </h1>
        if let Some(blocked) = blocked {
            <p class="text-warn">(blocked)</p>
            <a href=(back(proposal.subject)) class=(BUTTON)>"Back"</a>
        } else if proposal.wished && !user.admin {
            <p>
                "You've asked to have it deleted. Whoever looks after the server takes a look first."
            </p>
            <a href=(back(proposal.subject)) class=(BUTTON)>"Back"</a>
        } else {
            if is_here && !user.admin {
                <p>
                    "Whoever looks after the server is asked to delete it, for everyone. Nothing happens until then."
                </p>
            } else {
                <ul class="list-disc space-y-1.5 pl-5">
                    for line in consequences(proposal) {
                        <li>(line)</li>
                    }
                </ul>
            }
            if is_here && !others.is_empty() {
                <p class="text-warn">
                    (match proposal.subject {
                        Subject::Request(_) => format!("Also asked for by {others}."),
                        Subject::Title(..) => format!("Asked for by {others}."),
                    })
                </p>
            }
            if user.admin && !proposal.plan.torrents.is_empty() {
                <div class="space-y-3 border-t border-line pt-4">
                    for torrent in &proposal.plan.torrents {
                        <div>
                            <p class="font-mono text-[13px] break-all">
                                (&torrent.name)
                            </p>
                            <p class="text-sm text-muted">(fate(torrent))</p>
                        </div>
                    }
                </div>
            }
            if only_lists && want != "ask" {
                <p class="text-sm text-warn">
                    "For now this only lists what would go. Nothing is removed."
                </p>
            }
            <form
                method="post"
                action=(address(proposal.subject, proposal.part))
                class="flex flex-wrap gap-2"
            >
                <button name="want" value=(want) class=(class!(BUTTON_MAIN))>
                    (button)
                </button>
                if user.admin && proposal.wished {
                    <button name="want" value="keep" class=(BUTTON)>"Keep it"</button>
                }
                <a href=(back(proposal.subject)) class=(BUTTON)>"Back"</a>
            </form>
        }
    })
}

#[route(POST "/request/{request}/{part}")]
async fn remove(cx: &Cx, Form(input): Form<Input>) -> Result<SeeOther> {
    let user = auth::require_user(cx).await?;
    let (subject, part) = requested(cx).ok_or_not_found()?;
    carry_out(cx, &user, subject, part, &input).await
}

#[route(POST "/storage/{kind}/{id}/{part}")]
async fn remove_title(cx: &Cx, Form(input): Form<Input>) -> Result<SeeOther> {
    let user = auth::require_admin(cx).await?;
    let (subject, part) = stored(cx).ok_or_not_found()?;
    carry_out(cx, &user, subject, part, &input).await
}

async fn carry_out(cx: &Cx, user: &User, subject: Subject, part: Part, input: &Input) -> Result<SeeOther> {
    let want = match input.want.as_str() {
        "cancel" => Some(Want::Cancel),
        "ask" => Some(Want::Ask),
        "delete" => Some(Want::Delete),
        "keep" => Some(Want::Keep),
        _ => None,
    };
    let want = want.ok_or_bad_request("cancel, ask, delete or keep")?;
    let result = match context::<Collector>(cx).remove(user, subject, part, want).await {
        Ok(Done::Listed) => "done=listed",
        Ok(Done::Removed) => "done=removed",
        Ok(Done::Asked) => "done=asked",
        Ok(Done::Kept) => "done=kept",
        Err(Refusal::Changed | Refusal::NotFound) => "error=changed",
        Err(Refusal::NotAllowed) => "error=refused",
        Err(Refusal::Failed(_)) => "error=failed",
    };
    Ok(see_other(format!("{}?{result}", address(subject, part))))
}
