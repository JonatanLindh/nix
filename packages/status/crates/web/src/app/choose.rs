//! Two copies of the same, one here and one just downloaded: what's in them,
//! and a button for each.

use collect::{
    Collector, Refusal,
    choose::{App, Chosen, Comparison, Copy, Pick},
    media::{Audio, Media, language_code},
};
use serde::Deserialize;
use topcoat::{
    Result,
    context::{Cx, context},
    icon::icon,
    router::{
        content::Form,
        error::{RouterErrorExt, SeeOther, see_other},
        href, page, path_param, query_params, route,
    },
    view::{View, class, component, view},
};

use crate::{
    auth, icons,
    parts::{BUTTON, BUTTON_MAIN},
    words,
};

path_param!(app);
path_param!(download);

pub fn address(app: App, download: &str) -> String {
    format!("/choose/{}/{download}", app.path())
}

#[query_params(error = bad_request)]
struct Query {
    done: Option<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct Input {
    pick: String,
    /// The file it was compared with
    current: i64,
}

fn explain(refusal: &Refusal) -> String {
    match refusal {
        Refusal::NotFound => "It isn't waiting any more.".to_owned(),
        Refusal::NotAllowed => "Only an administrator can do that.".to_owned(),
        Refusal::Changed => {
            "There's no simple choice here any more: something changed, or something else is wrong with it. Sonarr or Radarr says more."
                .to_owned()
        }
        Refusal::Failed(error) => format!("That didn't work: {error}. Try again in a moment."),
    }
}

#[page("/choose/{app}/{download}")]
async fn choose(cx: &Cx) -> Result<impl View> {
    auth::require_admin(cx).await?;
    let user = auth::require_user(cx).await?;
    let app = App::parse(app(cx)).ok_or_not_found()?;
    let query = query_params::<Query>(cx)?;
    let done = match query.done.as_deref() {
        Some("replaced") => Some("The new one is in the library now."),
        Some("replacing") => Some("The new one is being imported. That can take a few minutes."),
        Some("kept") => Some("Yours stays, and this release won't be fetched again."),
        _ => None,
    };
    let comparison = match done {
        Some(_) => None,
        None => Some(context::<Collector>(cx).compare(&user, app, download(cx)).await),
    };
    let error = query.error.as_deref().map(|error| match error {
        "changed" => "Something changed in the meantime. This is how it is now.",
        _ => "That didn't work, or only in part. Try again in a moment.",
    });
    let back = href!(super::admin::downloads::downloads);
    Ok(view! {
        <div class="mx-auto mt-6 max-w-3xl rounded-xl border border-line p-1">
            <div class="space-y-4 rounded-lg border border-line-strong bg-panel p-5">
                if let Some(error) = error {
                    <p role="alert" class="text-bad">(error)</p>
                }
                match comparison {
                    None => {
                        <p role="status">(done.unwrap_or_default())</p>
                        <a href=(back) class=(BUTTON)>"Back"</a>
                    }
                    Some(Err(refusal)) => {
                        <p>(explain(&refusal))</p>
                        <a href=(back) class=(BUTTON)>"Back"</a>
                    }
                    Some(Ok(comparison)) => compared(comparison: &comparison),
                }
            </div>
        </div>
    })
}

const UNKNOWN: &str = "?";

/// "15 Mbit/s", "768 kbit/s"
fn rate(bits: Option<i64>) -> Option<String> {
    bits.map(|bits| match bits {
        ..1_000_000 => format!("{} kbit/s", bits / 1000),
        _ => words::bitrate(bits),
    })
}

fn audio(track: &Audio) -> String {
    let channels = track.channels.map(|n| match n {
        8 => "7.1".to_owned(),
        6 => "5.1".to_owned(),
        2 => "stereo".to_owned(),
        1 => "mono".to_owned(),
        n => format!("{n} channels"),
    });
    let language = track.language.as_ref().map(|l| l.to_uppercase());
    let parts = [language, Some(track.format.clone()), channels, rate(track.bitrate)];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// How many languages, and which the other one hasn't.
fn subtitles(this: &Media, other: Option<&Media>) -> String {
    let count = match this.subtitles.len() {
        0 => "None".to_owned(),
        1 => this.subtitles[0].to_uppercase(),
        n => format!("{n} languages"),
    };
    let Some(other) = other else { return count };
    let more = this.subtitles.iter().filter(|l| !other.subtitles.contains(l));
    let more: Vec<_> = more.map(|l| l.to_uppercase()).collect();
    if more.is_empty() || this.subtitles.len() == 1 {
        count
    } else {
        format!("{count}, only here: {}", more.join(", "))
    }
}

/// Languages that only one of them has, of those that matter: sound in what it
/// was made in, subtitles in English, and Swedish for either. And whether it's
/// the new one that's without.
fn languages(here: &Media, new: &Media, original: Option<&str>) -> Vec<(String, bool)> {
    let original = original.and_then(|name| Some((name, language_code(name)?)));
    let original = original.unwrap_or(ENGLISH);
    let sound = |m: &Media, code: &str| {
        let has = m.audio.iter().any(|a| a.language.as_deref() == Some(code));
        (has, m.audio.iter().any(|a| a.language.is_none()))
    };
    let text = |m: &Media, code: &str| (m.subtitles.iter().any(|l| l == code), m.unmarked_subtitles);

    let mut compared = vec![("sound", original, sound(here, original.1), sound(new, original.1))];
    if original != SWEDISH {
        compared.push(("sound", SWEDISH, sound(here, SWEDISH.1), sound(new, SWEDISH.1)));
    }
    for language in [ENGLISH, SWEDISH] {
        compared.push(("subtitles", language, text(here, language.1), text(new, language.1)));
    }
    let changed = compared.into_iter().filter(|(_, _, here, new)| here.0 != new.0);
    changed
        .map(|(what, (language, _), here, new)| {
            let is_lost = here.0;
            let (which, unmarked) = if is_lost {
                ("The new one", new.1)
            } else {
                ("Yours", here.1)
            };
            let but = if unmarked {
                ", but some don't say their language"
            } else {
                ""
            };
            (format!("{which} has no {language} {what}{but}."), is_lost)
        })
        .collect()
}

const ENGLISH: (&str, &str) = ("English", "en");
const SWEDISH: (&str, &str) = ("Swedish", "sv");

type Row = (&'static str, [Vec<String>; 2]);

fn rows(comparison: &Comparison) -> Vec<Row> {
    let copies = [&comparison.here, &comparison.new];
    let of = |what: &dyn Fn(&Copy) -> Option<String>| {
        copies.map(|copy| vec![what(copy).unwrap_or_else(|| UNKNOWN.to_owned())])
    };
    let mut rows: Vec<Row> = Vec::new();
    if copies.iter().any(|c| c.media.is_some()) {
        rows.push(("Video bitrate", of(&|c| rate(c.media.as_ref()?.bitrate))));
        rows.push((
            "Video",
            of(&|c| {
                c.media
                    .as_ref()
                    .map(|m| format!("{} · {}×{}", m.codec, m.width, m.height))
            }),
        ));
        let hdr = |c: &Copy| match &c.media {
            Some(media) if media.hdr.is_empty() => vec!["None (SDR)".to_owned()],
            Some(media) => media.hdr.clone(),
            None => vec![UNKNOWN.to_owned()],
        };
        rows.push(("HDR", copies.map(hdr)));
        let sound = |c: &Copy| match &c.media {
            Some(media) => media.audio.iter().map(audio).collect(),
            None => vec![UNKNOWN.to_owned()],
        };
        rows.push(("Audio", copies.map(sound)));
        let [here, new] = copies.map(|c| c.media.as_ref());
        let text =
            |this: Option<&Media>, other| vec![this.map_or_else(|| UNKNOWN.to_owned(), |this| subtitles(this, other))];
        rows.push(("Subtitles", [text(here, new), text(new, here)]));
    }
    rows.push(("Size", of(&|c| Some(words::bytes(c.size.max(0) as u64)))));
    rows.push(("Score", of(&|c| c.score.map(|s| s.to_string()))));
    rows
}

/// What the bitrates say, where they can be compared: the same format, at
/// about the same resolution.
fn verdict(here: &Media, new: &Media) -> Option<String> {
    let alike = here.codec == new.codec && (here.width - new.width).abs() * 20 <= here.width;
    let (before, after) = (here.bitrate? as f64, new.bitrate? as f64);
    if !alike {
        return Some("They're in different formats or resolutions, so the bitrates don't compare directly.".to_owned());
    }
    let more = ((after / before).max(before / after) - 1.0) * 100.0;
    let which = if after > before { "The new one" } else { "Yours" };
    Some(if more < 10.0 {
        "The video bitrates are about the same.".to_owned()
    } else {
        format!("{which} has {more:.0}% more video bitrate, in the same format: likely the better picture.")
    })
}

#[component]
async fn compared(cx: &Cx, comparison: &Comparison) -> Result<impl View> {
    let app = comparison.app.name();
    let languages = match (&comparison.here.media, &comparison.new.media) {
        (Some(here), Some(new)) => languages(here, new, comparison.language.as_deref()),
        _ => Vec::new(),
    };
    let verdict = match (&comparison.here.media, &comparison.new.media) {
        (Some(here), Some(new)) => verdict(here, new),
        _ => Some("One of the files couldn't be read, so this isn't all there is to know.".to_owned()),
    };
    Ok(view! {
        <h1 class="flex items-center gap-2.5 text-[17px] font-medium">
            icon(data: icons::FILM, size: 18)
            <span class="min-w-0 break-words">
                (format!("{} {}", comparison.title, comparison.subtitle))
            </span>
        </h1>
        <p>
            (format!(
                "{app} downloaded another copy, but prefers the one that's already here. It goes by the release's name; this is what's in the files."
            ))
        </p>
        <div>
            <table class="w-full table-fixed text-left text-sm">
                <thead>
                    <tr class="align-top">
                        <td class="w-18 sm:w-24"></td>
                        for (title, copy) in [("Yours", &comparison.here), ("New", &comparison.new)] {
                            <th scope="col" class="py-2 pr-3 font-normal">
                                <span class="text-[15px] font-medium">(title)</span>
                                <span class="mt-1 block font-mono text-xs break-all text-muted">
                                    (&copy.name)
                                </span>
                            </th>
                        }
                    </tr>
                </thead>
                <tbody>
                    for (name, cells) in rows(comparison) {
                        <tr class="border-t border-line align-top">
                            <th scope="row" class="py-2 pr-2 font-normal text-muted">(name)</th>
                            for lines in cells {
                                <td class="py-2 pr-3 break-words tabular-nums">
                                    for line in lines {
                                        <p>(line)</p>
                                    }
                                </td>
                            }
                        </tr>
                    }
                </tbody>
            </table>
        </div>
        for (line, is_lost) in languages {
            <p class=(class!(if is_lost { "text-warn" } else { "text-ok" }))>(line)</p>
        }
        if let Some(verdict) = verdict {
            <p>(verdict)</p>
        }
        <p class="text-sm text-muted">
            "Using the new one deletes yours from the library for good. Keeping yours takes the new one out of the queue, and it isn't fetched again; what still has to seed goes on seeding."
        </p>
        <form
            method="post"
            action=(address(comparison.app, &comparison.download))
            class="flex flex-wrap gap-2"
        >
            <input type="hidden" name="current" value=(comparison.current.to_string())>
            <button name="pick" value="new" class=(class!(BUTTON_MAIN))>"Use the new one"</button>
            <button name="pick" value="here" class=(BUTTON)>"Keep mine"</button>
            <a href=(href!(super::admin::downloads::downloads)) class=(BUTTON)>"Back"</a>
        </form>
    })
}

#[route(POST "/choose/{app}/{download}")]
async fn pick(cx: &Cx, Form(input): Form<Input>) -> Result<SeeOther> {
    auth::require_admin(cx).await?;
    let user = auth::require_user(cx).await?;
    let app = App::parse(app(cx)).ok_or_not_found()?;
    let pick = match input.pick.as_str() {
        "new" => Some(Pick::New),
        "here" => Some(Pick::Here),
        _ => None,
    };
    let pick = pick.ok_or_bad_request("new or here")?;
    let download = download(cx);
    let chosen = context::<Collector>(cx).choose(&user, app, download, input.current, pick);
    let result = match chosen.await {
        Ok(Chosen::Replaced) => "done=replaced",
        Ok(Chosen::Replacing) => "done=replacing",
        Ok(Chosen::Kept) => "done=kept",
        Err(Refusal::Changed | Refusal::NotFound) => "error=changed",
        Err(Refusal::NotAllowed | Refusal::Failed(_)) => "error=failed",
    };
    Ok(see_other(format!("{}?{result}", address(app, download))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media(codec: &str, width: i64, bitrate: i64, subtitles: &[&str]) -> Media {
        Media {
            codec: codec.into(),
            width,
            bitrate: Some(bitrate),
            subtitles: subtitles.iter().map(|s| s.to_string()).collect(),
            ..Media::default()
        }
    }

    #[test]
    fn bitrates_only_where_they_compare() {
        let here = media("HEVC", 3840, 8_141_293, &[]);
        let says = |new: Media| verdict(&here, &new).unwrap();
        assert!(says(media("HEVC", 3840, 15_030_876, &[])).starts_with("The new one has 85% more"));
        assert!(says(media("HEVC", 3840, 4_070_000, &[])).starts_with("Yours has 100% more"));
        assert!(says(media("HEVC", 3840, 8_500_000, &[])).contains("about the same"));
        assert!(says(media("AVC", 3840, 15_000_000, &[])).contains("don't compare"));
        assert!(says(media("HEVC", 1920, 15_000_000, &[])).contains("don't compare"));
    }

    #[test]
    fn languages_lost_or_gained() {
        let sound = |language: Option<&str>, subtitles| Media {
            audio: vec![Audio {
                language: language.map(Into::into),
                ..Audio::default()
            }],
            ..media("HEVC", 3840, 1, subtitles)
        };
        let lost = |line: &str| (line.to_owned(), true);
        let gained = |line: &str| (line.to_owned(), false);
        let full = sound(Some("en"), &["en", "sv"]);
        let dubbed = sound(Some("it"), &["en"]);
        assert_eq!(languages(&full, &full, Some("English")), []);
        assert_eq!(
            languages(&full, &dubbed, Some("English")),
            [
                lost("The new one has no English sound."),
                lost("The new one has no Swedish subtitles.")
            ]
        );
        // For an Italian one it's the other way around
        assert_eq!(
            languages(&full, &dubbed, Some("Italian")),
            [
                gained("Yours has no Italian sound."),
                lost("The new one has no Swedish subtitles.")
            ]
        );
        // Swedish sound counts too, once
        let swedish = sound(Some("sv"), &["en", "sv"]);
        assert_eq!(
            languages(&swedish, &full, Some("Japanese")),
            [lost("The new one has no Swedish sound.")]
        );
        assert_eq!(languages(&swedish, &full, Some("Swedish")).len(), 1);
        // English when it isn't known
        assert_eq!(
            languages(&full, &sound(None, &["en", "sv"]), Some("Unknown")),
            [lost(
                "The new one has no English sound, but some don't say their language."
            )]
        );
    }

    #[test]
    fn subtitles_the_other_has_not() {
        let (a, b) = (media("", 0, 1, &["en", "sv", "el"]), media("", 0, 1, &["en", "sv"]));
        assert_eq!(subtitles(&a, Some(&b)), "3 languages, only here: EL");
        assert_eq!(subtitles(&b, Some(&a)), "2 languages");
        assert_eq!(subtitles(&b, None), "2 languages");
    }
}
