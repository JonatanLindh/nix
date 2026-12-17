//! `shell msg query <what>`: the running shell's state as JSON, for `shell mcp` (and scripts).
//! Answered on the IPC task, from what the services last published.

use chrono::{Duration, Local};
use serde_json::{Value, json};

use crate::services::{agenda, agents, hosts, shelf};

pub fn answer(args: &[String]) -> String {
    let value = match args.first().map(String::as_str) {
        Some("hosts") => hosts_json(),
        Some("agents") => agents_json(),
        Some("repos") => json!(agents::repos().iter().map(|r| json!({"name": r.name, "path": r.path})).collect::<Vec<_>>()),
        Some("shelf") => shelf_json(),
        Some("agenda") => agenda_json(args.get(1).and_then(|d| d.parse().ok()).unwrap_or(7)),
        other => json!({"error": format!("unknown query {other:?}: hosts, agents, repos, shelf, agenda [days]")}),
    };
    value.to_string()
}

fn hosts_json() -> Value {
    let live = hosts::live();
    let shown: Vec<Value> = live
        .shown()
        .map(|h| {
            let peer = live.peer(h);
            let phone = live.phone(h).map(|p| {
                json!({
                    "name": p.name,
                    "connected": p.reachable && p.paired,
                    "paired": p.paired,
                    "battery": p.battery.map(|(percent, charging)| json!({"percent": percent, "charging": charging})),
                    "signal": p.signal.as_ref().map(|(kind, bars)| json!({"type": kind, "bars": bars})),
                })
            });
            json!({
                "name": h.name,
                "tailscale_name": h.peer,
                "online": live.online(h),
                "status": live.status(h),
                "ip": peer.map(|p| p.node.ip.clone()),
                "can_wake": h.wake.is_some(),
                "ssh": (!h.is_phone()).then(|| h.ssh().to_string()),
                "phone": phone,
                "busy": live.busy.get(&h.name).map(|b| format!("{b:?}")),
                "last_error": live.failed.get(&h.name),
            })
        })
        .collect();
    json!({"this_machine": live.ts.me.as_ref().map(|m| m.name.clone()), "hosts": shown})
}

fn agents_json() -> Value {
    let a = agents::agents();
    let sessions: Vec<Value> = a
        .sessions
        .iter()
        .map(|s| {
            json!({
                "id": s.id,
                "project": s.project(),
                "cwd": s.cwd,
                "state": format!("{:?}", s.state),
                "since": s.since.to_rfc3339(),
                "prompt": s.prompt,
                "needs": s.note,
            })
        })
        .collect();
    let tasks: Vec<Value> = a
        .tasks
        .iter()
        .map(|t| {
            json!({
                "id": t.id,
                "repo": t.repo,
                "prompt": t.prompt,
                "state": format!("{:?}", t.state),
                "started": t.started.to_rfc3339(),
                "steps": t.steps,
                "doing": t.doing,
                "summary": t.summary,
                "diffstat": t.diffstat,
                "change": t.change,
                "workspace": t.workspace(),
                "error": t.error,
                "question": t.question,
                "herdr_workspace": t.herdr,
            })
        })
        .collect();
    json!({"sessions": sessions, "tasks": tasks})
}

fn shelf_json() -> Value {
    json!(shelf::items().iter().map(|i| json!({"path": i.path, "name": i.name, "kind": i.kind, "temp": i.temp, "url": i.url})).collect::<Vec<_>>())
}

fn agenda_json(days: i64) -> Value {
    let Some(agenda) = agenda::latest() else { return json!({"error": "the calendars haven't been read yet"}) };
    let now = Local::now().naive_local();
    let until = now + Duration::days(days.clamp(1, 60));
    let events: Vec<Value> = agenda
        .events
        .events
        .iter()
        .filter(|e| e.end > now && e.start < until)
        .map(|e| {
            json!({
                "title": e.title,
                "start": e.start.format("%Y-%m-%d %H:%M").to_string(),
                "end": e.end.format("%Y-%m-%d %H:%M").to_string(),
                "all_day": e.all_day,
                "location": (!e.location.is_empty()).then_some(&e.location),
                "calendar": e.calendar,
            })
        })
        .collect();
    json!({"now": now.format("%Y-%m-%d %H:%M").to_string(), "events": events, "errors": agenda.events.errors})
}
