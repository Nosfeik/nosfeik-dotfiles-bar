//! One JSON string-array line per Unix socket client, followed by `ok` or
//! `error: ...`. Backend commands run on client threads, independently of the
//! UI loop: volume, notify, player, apps, wallpaper, clipboard, display, keyboard,
//! i3 and workspace. Only theme/bar/toggle/open/close/close-all (window state) enter
//! bus::command and wait for the App's reply. Views also own menu refreshes before opening
//! (apps::query, wallpaper::refresh, clipboard::reset_query, display::refresh).
//! `dump <topic>` is a read-only exception: it returns bus::last as one raw JSON
//! line, or an error if unknown/unpublished. There is no streaming `listen`.

use crate::bus;
use crate::services::{
    apps, clipboard, display, i3, keyboard, media, notifications, pulse, wallpaper, workspace,
};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

pub fn socket_path() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) => PathBuf::from(dir).join("aylur-shell.sock"),
        None => PathBuf::from(format!("/tmp/aylur-shell-{}.sock", unsafe {
            libc::getuid()
        })),
    }
}

/// Bind before starting services, so a second invocation cannot start duplicate
/// backends. Keep this guard alive until the UI exits to remove the socket.
pub struct Server {
    listener: UnixListener,
    path: PathBuf,
}

impl Server {
    pub fn bind() -> Result<Self, String> {
        let path = socket_path();
        if UnixStream::connect(&path).is_ok() {
            return Err(format!("already running ({})", path.display()));
        }
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("cannot remove {}: {e}", path.display())),
        }
        let listener = UnixListener::bind(&path)
            .map_err(|e| format!("cannot bind {}: {e}", path.display()))?;
        Ok(Self { listener, path })
    }

    pub fn start(&self) -> std::io::Result<()> {
        let listener = self.listener.try_clone()?;
        std::thread::Builder::new()
            .name("ipc".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    match stream {
                        Ok(stream) => {
                            std::thread::spawn(move || handle_client(stream));
                        }
                        Err(e) => eprintln!("aylur-shell: ipc: {e}"),
                    }
                }
            })?;
        Ok(())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn handle_client(mut stream: UnixStream) {
    let mut line = String::new();
    let reply = match BufReader::new(&stream).read_line(&mut line) {
        Ok(0) => return,
        Ok(_) => match serde_json::from_str::<Vec<String>>(line.trim()) {
            Ok(args) => request(&args),
            Err(e) => Err(format!("expected a JSON array of strings: {e}")),
        },
        Err(e) => Err(e.to_string()),
    };
    match reply {
        Ok(reply) => {
            let _ = writeln!(stream, "{reply}");
        }
        Err(e) => {
            let _ = writeln!(stream, "error: {}", e.replace(['\n', '\r'], " "));
        }
    }
}

fn request(args: &[String]) -> Result<String, String> {
    if args.first().map(String::as_str) == Some("dump") {
        let [_, topic] = args else {
            return Err("usage: dump <topic>".into());
        };
        if !bus::TOPICS.contains(&topic.as_str()) {
            return Err(format!("unknown topic {topic}"));
        }
        return bus::last(topic).ok_or_else(|| format!("topic {topic} has no value yet"));
    }
    dispatch(args)?;
    Ok("ok".into())
}

/// Dispatch backend work directly; window and theme commands wait for the UI.
pub fn dispatch(args: &[String]) -> Result<(), String> {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a.as_slice() {
        ["rog", rest @ ..] => crate::services::rog::command(rest),
        ["volume", rest @ ..] => pulse::command(rest),
        ["brightness", rest @ ..] => crate::services::brightness::command(rest),
        ["notify", rest @ ..] => notifications::command(rest),
        ["player", rest @ ..] => media::command(rest),
        ["apps", rest @ ..] => apps::command(rest),
        ["wallpaper", rest @ ..] => wallpaper::command(rest),
        ["clipboard", rest @ ..] => clipboard::command(rest),
        ["display", rest @ ..] => display::command(rest),
        ["keyboard", rest @ ..] => keyboard::command(rest),
        ["weather", rest @ ..] => crate::services::weather::command(rest),
        ["i3", rest @ ..] if !rest.is_empty() => i3::run_command(&rest.join(" ")),
        ["workspace", rest @ ..] => workspace::command_args(rest),
        ["theme" | "bar" | "toggle" | "open" | "close" | "close-all", ..] => {
            let (tx, rx) = mpsc::channel();
            bus::command(args.to_vec(), tx);
            rx.recv()
                .map_err(|_| "UI reply channel closed".to_string())?
        }
        _ => Err(format!("unknown command: {}", a.join(" "))),
    }
}

fn connect(retries: u32) -> std::io::Result<UnixStream> {
    let path = socket_path();
    for attempt in 0..=retries {
        match UnixStream::connect(&path) {
            Ok(stream) => return Ok(stream),
            Err(e) if attempt == retries => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_millis(250)),
        }
    }
    unreachable!()
}

/// Match bar-daemon's autostart retries: bar waits 40 × 250ms, others 4 × 250ms.
/// Return dump JSON to the caller; successful commands have no stdout output.
/// `workspace` has its own entry point (no retries, local fallback).
pub fn run_client(args: &[String]) -> Result<Option<String>, String> {
    let retries = match args.first().map(String::as_str) {
        Some("workspace") => return workspace::client(args),
        Some("bar") => 40,
        _ => 4,
    };
    let stream = connect(retries)
        .map_err(|e| format!("daemon not running ({}): {e}", socket_path().display()))?;
    exchange(stream, args)
}

/// One attempt, no retries: None if no daemon is listening.
pub fn try_daemon(args: &[String]) -> Option<Result<Option<String>, String>> {
    let stream = UnixStream::connect(socket_path()).ok()?;
    Some(exchange(stream, args))
}

fn exchange(mut stream: UnixStream, args: &[String]) -> Result<Option<String>, String> {
    let line = serde_json::to_string(args).map_err(|e| e.to_string())?;
    writeln!(stream, "{line}").map_err(|e| e.to_string())?;
    let mut reply = String::new();
    BufReader::new(stream)
        .read_line(&mut reply)
        .map_err(|e| e.to_string())?;
    let reply = reply.trim();
    if let Some(error) = reply.strip_prefix("error: ") {
        return Err(error.into());
    }
    if reply.is_empty() {
        return Err("daemon closed without a reply".into());
    }
    if args.first().map(String::as_str) == Some("dump") {
        serde_json::from_str::<serde_json::Value>(reply).map_err(|e| e.to_string())?;
        Ok(Some(reply.into()))
    } else if reply == "ok" {
        Ok(None)
    } else {
        Err(format!("unexpected reply: {reply}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn exchange(line: &str) -> String {
        let (mut client, server) = UnixStream::pair().unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let worker = std::thread::spawn(move || handle_client(server));
        writeln!(client, "{line}").unwrap();
        let mut reply = String::new();
        BufReader::new(client).read_line(&mut reply).unwrap();
        worker.join().unwrap();
        reply
    }

    #[test]
    fn protocol_and_command_routing() {
        assert!(exchange("{}").starts_with("error: expected a JSON array"));
        assert!(exchange(r#"["listen","wm"]"#).starts_with("error: unknown command"));
        assert!(exchange(r#"["dump","not-a-topic"]"#).starts_with("error: unknown topic"));
        assert!(exchange(r#"["dump"]"#).starts_with("error: usage:"));
        assert!(exchange(r#"["dump","wm"]"#).contains("has no value yet"));
        let value = serde_json::json!({"active": 2, "mode": "default"});
        bus::publish("wm", &value);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&exchange(r#"["dump","wm"]"#)).unwrap(),
            value
        );
        // Validation of backend commands does not wait for an App reply.
        assert!(exchange(r#"["volume","invalid"]"#).starts_with("error: volume:"));
        assert!(exchange(r#"["apps","invalid"]"#).starts_with("error: apps:"));
        assert!(exchange(r#"["wallpaper","invalid"]"#).starts_with("error: wallpaper:"));
        assert!(exchange(r#"["clipboard","invalid"]"#).starts_with("error: clipboard:"));
        assert!(exchange(r#"["display","invalid"]"#).starts_with("error: display:"));
        assert!(exchange(r#"["notify","invalid"]"#).starts_with("error: notify:"));
        assert!(exchange(r#"["workspace","nope"]"#).starts_with("error: usage: workspace"));

        for command in ["theme", "bar", "toggle", "open", "close", "close-all"] {
            let args = vec![command.to_string(), "calendar".into()];
            let expected = args.clone();
            let worker = std::thread::spawn(move || dispatch(&args));
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                let queued = bus::drain();
                if let Some((args, reply)) = queued.into_iter().find_map(|i| match i {
                    bus::Inbound::Command(args, reply) => Some((args, reply)),
                    _ => None,
                }) {
                    assert_eq!(args, expected);
                    reply.send(Err("view rejected command".into())).unwrap();
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "UI command never reached the bus"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(worker.join().unwrap(), Err("view rejected command".into()));
        }
    }
}
