//! `shell mcp`: the desktop shell as an MCP server (JSON-RPC over stdio) for Claude Code, so a
//! session can ask about and act on the desktop: the pinned hosts (wake one, send it files, ping
//! the phone), the shelf, the calendar, notifications, and other Claude Code sessions and
//! background tasks.
//!
//! It's a thin client of the running shell: each tool is a `shell msg` command or a
//! `shell msg query` (`crate::query`). Register it with
//! `claude mcp add --scope user shell -- shell mcp`.

use std::io::{BufRead, Write};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::services::ipc;

const PROTOCOLS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
/// How long `wake_host` waits for the host to come online.
const WAKE_WAIT: Duration = Duration::from_secs(150);

pub fn serve() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(request) = serde_json::from_str::<Value>(&line) else {
            write(&mut out, json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "parse error"}}));
            continue;
        };
        // Notifications (no id) want no answer.
        let Some(id) = request.get("id").cloned() else { continue };
        let method = request.get("method").and_then(Value::as_str).unwrap_or("");
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        let response = match method {
            "initialize" => {
                let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOLS[0]);
                let version = if PROTOCOLS.contains(&asked) { asked } else { PROTOCOLS[0] };
                Ok(json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "shell", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": "The user's desktop shell (Hyprland, NixOS): their pinned machines and phone, the shelf (a holding area for files), their calendar, notifications, and Claude Code sessions/background tasks shown on the bar. Your Claude in Chrome browser runs out of sight on this desktop, with a pill on the bar saying what it does; keep a document beside it with browser_doc, and tell the user about it or a page with browser_show.",
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": tools()})),
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                let result = match call(&name, &args) {
                    Ok(text) => json!({"content": [{"type": "text", "text": text}]}),
                    Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
                };
                Ok(result)
            }
            _ => Err(json!({"code": -32601, "message": format!("no method {method}")})),
        };
        let message = match response {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err(error) => json!({"jsonrpc": "2.0", "id": id, "error": error}),
        };
        write(&mut out, message);
    }
}

fn write(out: &mut impl Write, message: Value) {
    let _ = writeln!(out, "{message}");
    let _ = out.flush();
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {"type": "object", "properties": properties, "required": required},
    })
}

fn tools() -> Vec<Value> {
    let host = json!({"type": "string", "description": "The host's name, as list_hosts gives it"});
    let paths = json!({"type": "array", "items": {"type": "string"}, "description": "Absolute paths"});
    vec![
        tool(
            "list_hosts",
            "The user's machines and phone pinned to the bar: online or not (Tailscale), address, whether it can be woken, ssh destination, the phone's battery and KDE Connect state.",
            json!({}),
            &[],
        ),
        tool(
            "wake_host",
            "Wake a sleeping machine (Wake-on-LAN sent by the router), and by default wait until it's online on the tailnet (up to 150 s).",
            json!({"host": host, "wait": {"type": "boolean", "description": "Wait for it to come online (default true)"}}),
            &["host"],
        ),
        tool(
            "send_to_host",
            "Send files to a pinned host: by KDE Connect to a connected phone, by Taildrop otherwise (a machine running the shell puts them on its shelf). A sleeping wakeable host is woken first. Returns once started; the shell notifies when done.",
            json!({"host": host, "paths": paths}),
            &["host", "paths"],
        ),
        tool(
            "phone",
            "Do something on the phone over KDE Connect: ping (a notification), clipboard (send this machine's clipboard to it), browse (open its storage in the file manager), ring (rings loudly to find it; only when the user asks).",
            json!({"host": {"type": "string", "description": "The phone's host name (default: the first phone)"}, "action": {"type": "string", "enum": ["ping", "clipboard", "browse", "ring"]}}),
            &["action"],
        ),
        tool("notify", "Show a desktop notification.", json!({"title": {"type": "string"}, "body": {"type": "string"}}), &["title"]),
        tool("list_shelf", "The files on the shelf (the user's holding area for files on the desktop).", json!({}), &[]),
        tool("shelf_add", "Put files on the shelf, where the user can drag them into other apps.", json!({"paths": paths}), &["paths"]),
        tool(
            "agenda",
            "The user's upcoming calendar events.",
            json!({"days": {"type": "integer", "description": "How many days ahead (default 7, at most 60)"}}),
            &[],
        ),
        tool(
            "list_agents",
            "Claude Code sessions running in herdr (working, needs the user, idle) and the shell's background tasks (with their summary and diffstat when done).",
            json!({}),
            &[],
        ),
        tool(
            "start_task",
            "Start a background Claude Code task in one of the configured jj repos (list_repos). It runs in herdr, in a jj workspace of its own; the user is notified if it needs them, and reviews and applies it from the bar.",
            json!({"repo": {"type": "string"}, "prompt": {"type": "string"}}),
            &["repo", "prompt"],
        ),
        tool("list_repos", "The repos background tasks can run in.", json!({}), &[]),
        tool(
            "browser_show",
            "Tell the user something from your browser session (Claude in Chrome, which runs out of sight on this desktop and starts by itself on your first browser call): a bubble under the browser's pill on the bar, which doesn't interrupt them. Use it when you found what they asked for, when the document you keep (if you keep one, see browser_doc) has news worth a look, or when they need to look at, decide or take over something on a page (signing in, a CAPTCHA, a payment). Give a short message; add a screenshot (save one with the computer tool's save_to_disk and pass its path) when seeing a page helps; set open_button for a button that brings up the page you're on, or with show \"doc\" the document. When you keep a document, point at it rather than at raw pages, unless they need that page itself.",
            json!({
                "message": {"type": "string", "description": "One or two short sentences"},
                "screenshot": {"type": "string", "description": "Absolute path to a PNG or JPEG to show"},
                "open_button": {"type": "boolean", "description": "Offer a button that brings the browser up (default false)"},
                "show": {"type": "string", "enum": ["page", "doc"], "description": "What the button brings up: the tab you're on (default) or your document"},
            }),
            &["message"],
        ),
        tool(
            "browser_doc",
            "Open a document beside your browser, in a window of its own on the same hidden workspace, so the user sees it with the browser when they bring it up. Optional: worth it when a browsing task builds up something to keep or compare (findings, a shortlist, a comparison across pages); skip it for a quick lookup or a single answer, which a browser_show message carries. Pick what fits: usually an artifact you publish and keep updating (interactive, and it updates in place when you publish a new version; give its claude.ai URL), or a local Markdown or HTML file (an absolute path; call again after changing it to show the change). The same document again brings it to the front; another replaces it. Then tell them with browser_show and show \"doc\" when there's news.",
            json!({"target": {"type": "string", "description": "An https URL, or an absolute path to a local file"}}),
            &["target"],
        ),
        tool("browser_stop", "Close your browser (it also closes by itself after 10 minutes without a browser call). Its tabs are lost.", json!({}), &[]),
    ]
}

/// A command to the running shell.
fn msg(command: &str, args: &[String]) -> Result<String, String> {
    ipc::request(command, args).map(|r| r.trim().to_string()).map_err(|e| format!("The shell isn't running ({e})"))
}

fn query(what: &[&str]) -> Result<Value, String> {
    let args: Vec<String> = what.iter().map(|s| s.to_string()).collect();
    let reply = msg("query", &args)?;
    let value: Value = serde_json::from_str(&reply).map_err(|_| format!("The shell answered {reply:?} (is it an older build without queries?)"))?;
    match value.get("error").and_then(Value::as_str) {
        Some(e) => Err(e.to_string()),
        None => Ok(value),
    }
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}

fn string(args: &Value, key: &str) -> Result<String, String> {
    args.get(key).and_then(Value::as_str).map(str::to_string).filter(|s| !s.is_empty()).ok_or_else(|| format!("`{key}` is required"))
}

fn strings(args: &Value, key: &str) -> Result<Vec<String>, String> {
    let list: Vec<String> = args.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    if list.is_empty() {
        return Err(format!("`{key}` needs at least one entry"));
    }
    Ok(list)
}

fn find_host(name: &str) -> Result<Value, String> {
    let hosts = query(&["hosts"])?;
    hosts["hosts"]
        .as_array()
        .and_then(|list| list.iter().find(|h| h["name"] == name).cloned())
        .ok_or_else(|| format!("No pinned host {name:?} (this machine isn't listed); list_hosts has them"))
}

fn call(name: &str, args: &Value) -> Result<String, String> {
    match name {
        "list_hosts" => query(&["hosts"]).map(|v| pretty(&v)),
        "wake_host" => {
            let host = string(args, "host")?;
            let before = find_host(&host)?;
            if before["online"] == true {
                return Ok(format!("{host} is already online"));
            }
            if before["can_wake"] != true {
                return Err(format!("{host} can't be woken (no wake in hosts.json)"));
            }
            msg("wake", std::slice::from_ref(&host))?;
            if args.get("wait").and_then(Value::as_bool) == Some(false) {
                return Ok(format!("Sent the wake packet to {host}; the bar shows it waking"));
            }
            let start = Instant::now();
            while start.elapsed() < WAKE_WAIT {
                std::thread::sleep(Duration::from_secs(3));
                let now = find_host(&host)?;
                if now["online"] == true {
                    return Ok(format!("{host} is awake and online ({}s)", start.elapsed().as_secs()));
                }
                if now["busy"].is_null() && !now["last_error"].is_null() {
                    return Err(format!("{host} didn't wake: {}", now["last_error"].as_str().unwrap_or("")));
                }
            }
            Err(format!("{host} isn't online after {} s", WAKE_WAIT.as_secs()))
        }
        "send_to_host" => {
            let host = string(args, "host")?;
            let paths = strings(args, "paths")?;
            find_host(&host)?;
            for p in &paths {
                if !std::path::Path::new(p).is_absolute() || !std::path::Path::new(p).exists() {
                    return Err(format!("{p} isn't an absolute path to something that exists"));
                }
            }
            let mut words = vec![host.clone()];
            words.extend(paths.iter().cloned());
            msg("send", &words)?;
            Ok(format!("Sending {} to {host}; the shell notifies when it's done", if paths.len() == 1 { "1 file".to_string() } else { format!("{} files", paths.len()) }))
        }
        "phone" => {
            let action = string(args, "action")?;
            if !["ping", "clipboard", "browse", "ring"].contains(&action.as_str()) {
                return Err("action is one of ping, clipboard, browse, ring".into());
            }
            let host = match args.get("host").and_then(Value::as_str) {
                Some(h) => h.to_string(),
                None => {
                    let hosts = query(&["hosts"])?;
                    hosts["hosts"]
                        .as_array()
                        .and_then(|l| l.iter().find(|h| !h["phone"].is_null()))
                        .and_then(|h| h["name"].as_str().map(str::to_string))
                        .ok_or("No phone is pinned")?
                }
            };
            let phone = find_host(&host)?;
            if phone["phone"]["connected"] != true {
                return Err(format!("{host} isn't connected over KDE Connect right now"));
            }
            msg("phone", &[host.clone(), action.clone()])?;
            Ok(format!("Sent {action} to {host}"))
        }
        "notify" => {
            let title = string(args, "title")?;
            let body = args.get("body").and_then(Value::as_str).unwrap_or("");
            std::process::Command::new("notify-send").args(["-a", "Claude", &title, body]).status().map_err(|e| format!("notify-send: {e}"))?;
            Ok("Shown".into())
        }
        "list_shelf" => query(&["shelf"]).map(|v| pretty(&v)),
        "shelf_add" => {
            let paths = strings(args, "paths")?;
            msg("shelf-add", &paths)?;
            Ok(format!("Put {} on the shelf", paths.len()))
        }
        "agenda" => {
            let days = args.get("days").and_then(Value::as_i64).unwrap_or(7).to_string();
            query(&["agenda", &days]).map(|v| pretty(&v))
        }
        "list_agents" => query(&["agents"]).map(|v| pretty(&v)),
        "list_repos" => query(&["repos"]).map(|v| pretty(&v)),
        "browser_show" => {
            let mut words = vec![string(args, "message")?];
            if let Some(path) = args.get("screenshot").and_then(Value::as_str).filter(|p| !p.is_empty()) {
                if !std::path::Path::new(path).is_absolute() || !std::path::Path::new(path).is_file() {
                    return Err(format!("{path} isn't an absolute path to a file"));
                }
                words.extend(["--image".to_string(), path.to_string()]);
            }
            if args.get("open_button").and_then(Value::as_bool) == Some(true) {
                words.push("--open".into());
            }
            if args.get("show").and_then(Value::as_str) == Some("doc") {
                words.push("--doc".into());
            }
            msg("browser-show", &words)?;
            Ok("Shown in a bubble under the browser's pill".into())
        }
        "browser_stop" => msg("browser-stop", &[]).map(|_| "Closing the browser".into()),
        "browser_doc" => {
            let target = string(args, "target")?;
            let local = std::path::Path::new(&target);
            if local.is_absolute() {
                if !local.is_file() {
                    return Err(format!("{target} isn't a file"));
                }
            } else if !target.starts_with("https://") && !target.starts_with("http://") {
                return Err("target must be an http(s) URL or an absolute path".into());
            }
            msg("browser-doc", std::slice::from_ref(&target))?;
            Ok("Opening the document beside the browser".into())
        }
        "start_task" => {
            let repo = string(args, "repo")?;
            let prompt = string(args, "prompt")?;
            let repos = query(&["repos"])?;
            if !repos.as_array().is_some_and(|l| l.iter().any(|r| r["name"] == repo.as_str())) {
                return Err(format!("No repo {repo:?}; list_repos has them"));
            }
            msg("task", &[repo.clone(), prompt])?;
            Ok(format!("Started in {repo}; it shows in the bar's Claude panel, and list_agents follows it"))
        }
        other => Err(format!("No tool {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_are_well_formed() {
        let tools = tools();
        let mut names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), tools.len());
        for t in &tools {
            assert_eq!(t["inputSchema"]["type"], "object");
            for required in t["inputSchema"]["required"].as_array().unwrap() {
                assert!(t["inputSchema"]["properties"].get(required.as_str().unwrap()).is_some(), "{t}");
            }
        }
    }

    #[test]
    fn arguments_are_checked() {
        assert!(call("send_to_host", &json!({"host": "x"})).is_err());
        assert!(call("phone", &json!({"action": "explode"})).is_err());
        assert!(call("nope", &json!({})).is_err());
    }
}
