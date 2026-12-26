//! Every check, whether or not it's fine.

use collect::{Snapshot, health::Check};
use topcoat::{
    Result,
    context::Cx,
    icon::IconData,
    router::page,
    view::{View, component, view},
};

use super::{Section, disks, live_section};
use crate::{
    auth, icons,
    parts::{fold, heading, level_icon},
};

#[page]
pub async fn health(cx: &Cx) -> Result<impl View> {
    auth::require_admin(cx).await?;
    Ok(view! { live_section(section: Section::Health) })
}

#[component]
pub async fn content(cx: &Cx, snapshot: &Snapshot) -> Result<impl View> {
    let state = &snapshot.health;
    let connections: Vec<_> = state.vpn.iter().chain(&state.indexers).collect();
    Ok(view! {
        <div class="divide-y divide-line">
            checks(symbol: icons::RADAR, title: "Connections", checks: connections)
            checks(
                symbol: icons::LAYOUT_DASHBOARD,
                title: "Apps",
                checks: state.apps.iter().collect()
            )
            checks(
                symbol: icons::SERVER,
                title: "Services",
                checks: state.units.iter().collect()
            )
            if !state.disks.is_empty() {
                <section class="p-5">
                    heading(symbol: icons::HARD_DRIVE, title: "Disks")
                    disks(health: state)
                </section>
            }
        </div>
    })
}

#[component]
async fn checks(cx: &Cx, symbol: IconData, title: &'static str, checks: Vec<&Check>) -> Result<impl View> {
    Ok(view! {
        if !checks.is_empty() {
            <section class="p-5">
                heading(symbol: symbol, title: title)
                <div class="space-y-2">
                    for check in checks {
                        fold(
                            id: format!("check-{}", check.name),
                            symbol: level_icon(check.level),
                            tone: check.level.into(),
                            title: check.name.clone(),
                            note: String::new(),
                            aside: if check.text.len() > 40 {
                                "Has a warning".to_owned()
                            } else {
                                check.text.clone()
                            },
                            <ul class="space-y-1 font-mono text-[13px] break-words">
                                for line in if check.details.is_empty() {
                                    vec![check.text.clone()]
                                } else {
                                    check.details.clone()
                                } {
                                    <li>(line)</li>
                                }
                            </ul>
                        )
                    }
                </div>
            </section>
        }
    })
}
