//! Logging in with a Jellyfin administrator's account.

use collect::Collector;
use serde::Deserialize;
use topcoat::{
    Result,
    context::{Cx, context},
    icon::icon,
    router::{
        content::Form,
        error::{SeeOther, see_other},
        href, page, query_params, route,
    },
    view::{View, view},
};

use super::admin;
use crate::{
    auth::{self, Failures},
    icons,
    parts::BUTTON_MAIN,
};

#[query_params(error = bad_request)]
struct Query {
    error: Option<String>,
}

#[derive(Deserialize)]
struct Input {
    name: String,
    password: String,
}

#[page]
pub async fn login(cx: &Cx) -> Result<impl View> {
    let error = query_params::<Query>(cx)?.error.as_deref().map(|error| match error {
        "wrong" => "That isn't an administrator's name and password.",
        "wait" => "Too many wrong passwords. Try again in five minutes.",
        _ => "Jellyfin can't be asked right now. Try again in a moment.",
    });
    let field = "mt-1.5 w-full rounded-md border border-line-strong bg-canvas px-3 py-2";
    Ok(view! {
        <form
            method="post"
            action=(href!(submit))
            class="mx-auto mt-10 max-w-sm rounded-xl border border-line p-1"
        >
            <h1 class="flex items-center gap-2.5 px-4 pt-2.5 pb-3">
                icon(data: icons::LOG_IN, size: 17)
                "Log in"
            </h1>
            <div class="space-y-4 rounded-lg border border-line-strong bg-panel p-5">
                <p class="text-sm text-muted">
                    "With a Jellyfin administrator's account."
                </p>
                if let Some(error) = error {
                    <p role="alert" class="text-sm text-bad">(error)</p>
                }
                <label class="block text-sm">
                    "Name"
                    <input
                        name="name"
                        required=""
                        autocomplete="username"
                        autocapitalize="none"
                        class=(field)
                    >
                </label>
                <label class="block text-sm">
                    "Password"
                    <input
                        name="password"
                        type="password"
                        autocomplete="current-password"
                        class=(field)
                    >
                </label>
                <button class=(topcoat::view::class!(BUTTON_MAIN, "w-full py-2"))>
                    "Log in"
                </button>
            </div>
        </form>
    })
}

#[route(POST)]
async fn submit(cx: &Cx, Form(input): Form<Input>) -> Result<SeeOther> {
    let failures = context::<Failures>(cx);
    let back = |error: &str| Ok(see_other(format!("{}?error={error}", href!(login).resolve(cx))));
    if failures.too_many() {
        return back("wait");
    }
    match context::<Collector>(cx)
        .is_jellyfin_admin(&input.name, &input.password)
        .await
    {
        Ok(true) => {
            auth::log_in(cx).await?;
            Ok(see_other(href!(admin::overview).resolve(cx)))
        }
        Ok(false) => {
            failures.add();
            back("wrong")
        }
        Err(_) => back("jellyfin"),
    }
}
