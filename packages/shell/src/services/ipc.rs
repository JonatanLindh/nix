//! Commands from outside: `shell msg <command> [args...]` writes a line to a socket the running
//! shell listens on. Hyprland binds use it in place of Quickshell's global shortcuts. A plain
//! command is sent as its text; one with arguments (file paths, which may hold any character)
//! as a JSON array of the command and them.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::Duration;

use futures::SinkExt;
use futures::channel::mpsc::Sender;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;

use super::Result;

/// `SHELL_SOCKET` overrides it, so a development copy can run beside the real shell.
fn socket() -> PathBuf {
    if let Some(path) = std::env::var_os("SHELL_SOCKET") {
        return path.into();
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into());
    PathBuf::from(runtime).join("shell.sock")
}

/// A command received: its name ("session", "shelf", ...) and arguments.
#[derive(Debug, PartialEq)]
pub struct Message {
    pub command: String,
    pub args: Vec<String>,
}

impl Message {
    /// A line as sent: plain text, or a JSON array of the command and its arguments.
    fn parse(line: &str) -> Option<Self> {
        let line = line.trim();
        if !line.starts_with('[') {
            return Some(Self {
                command: line.to_string(),
                args: Vec::new(),
            });
        }
        let mut words = serde_json::from_str::<Vec<String>>(line).ok()?.into_iter();
        Some(Self {
            command: words.next()?,
            args: words.collect(),
        })
    }

    fn line(command: &str, args: &[String]) -> String {
        if args.is_empty() {
            return command.to_string();
        }
        let words: Vec<&str> = std::iter::once(command)
            .chain(args.iter().map(String::as_str))
            .collect();
        serde_json::to_string(&words).expect("strings serialize")
    }
}

/// Each command received.
pub fn watch() -> futures::channel::mpsc::Receiver<Message> {
    crate::runtime::stream(8, async |out| {
        crate::runtime::supervise("ipc", Duration::from_secs(5), out, serve).await
    })
}

async fn serve(mut out: Sender<Message>) -> Result {
    let path = socket();
    // Left behind by a shell that didn't exit cleanly; one that's running answers instead.
    if std::os::unix::net::UnixStream::connect(&path).is_err() {
        let _ = std::fs::remove_file(&path);
    }
    let listener = UnixListener::bind(&path)?;
    loop {
        let (stream, _) = listener.accept().await?;
        let (read, mut write) = stream.into_split();
        let mut line = String::new();
        // A client that connects and hangs up (`running`) sends nothing, and one may be gone
        // before its answer: neither is the server's failure, so neither stops it.
        if BufReader::new(read).read_line(&mut line).await.is_err() || line.trim().is_empty() {
            continue;
        }
        let answer = match Message::parse(&line) {
            // A question about the shell's state, answered as JSON (`crate::query`).
            Some(message) if message.command == "query" => format!("{}\n", crate::query::answer(&message.args)),
            Some(message) => {
                out.send(message).await?;
                "ok\n".to_string()
            }
            None => "error: can't read the command\n".to_string(),
        };
        let _ = write.write_all(answer.as_bytes()).await;
    }
}

/// Whether a shell is already listening, so a second one doesn't start (and double every bar).
pub fn running() -> bool {
    std::os::unix::net::UnixStream::connect(socket()).is_ok()
}

/// Sends a command and returns the shell's reply (for `shell mcp`).
pub fn request(command: &str, args: &[String]) -> std::io::Result<String> {
    let mut stream = std::os::unix::net::UnixStream::connect(socket())?;
    stream.write_all(format!("{}\n", Message::line(command, args)).as_bytes())?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply)?;
    Ok(reply)
}

/// The client side, for `shell msg <command> [args...]`. Prints the shell's reply.
pub fn send(command: &str, args: &[String]) -> std::io::Result<()> {
    let mut stream = std::os::unix::net::UnixStream::connect(socket())?;
    stream.write_all(format!("{}\n", Message::line(command, args)).as_bytes())?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply)?;
    print!("{reply}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_round_trip() {
        let plain = Message::parse(&Message::line("shelf", &[])).unwrap();
        assert_eq!(plain.command, "shelf");
        assert!(plain.args.is_empty());
        let args = vec!["/a b/c\nd.pdf".to_string(), "/[x]".to_string()];
        let line = Message::line("shelf-add", &args);
        assert!(!line.contains('\n'));
        assert_eq!(
            Message::parse(&line),
            Some(Message {
                command: "shelf-add".into(),
                args
            })
        );
        assert_eq!(Message::parse("[]"), None);
        assert_eq!(Message::parse("[1]"), None);
    }
}
