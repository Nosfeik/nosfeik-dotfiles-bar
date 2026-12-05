//! Services → UI. Replaces bar-daemon's hub.rs: services keep calling
//! `publish(topic, &value)` with the same topics and JSON as before; instead
//! of fanning lines out to `bar-daemon listen` clients, the latest value is
//! queued for the UI thread, which is woken through a pipe it polls.
//!
//! CONTRACT shared by services/*, ipc.rs and ui/*.

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock};

/// Existing topics retain bar-daemon's JSON contracts (see services/README.md).
/// Additional UI events, with monotonically increasing process-local `seq`
/// values so repeated requests survive value deduplication:
///
/// - `osd`: `{"kind":"volume","seq":1}`. Triggered by volume up/down and
///   sink mute-toggle, not slider changes or microphone mute. UI shows/retriggers
///   the volume OSD for 2000ms; the `volume` topic supplies its contents.
/// - `lock_osd`: `{"caps":true,"num":false,"seq":1}`. Triggered only by a
///   Caps Lock transition, preserving the old behavior. UI shows/retriggers for
///   1200ms only once a bar exists. Initial XKB state does not trigger it.
/// - `screen`: `{"width":1920,"height":1080,"seq":1}`. RandR size change,
///   debounced by 800ms, after requesting a wallpaper repaint. Zero dimensions
///   mean no connected output. UI recreates/repositions its windows and applies
///   i3 gaps for its current bar position. The old VirtualBox workaround exposed
///   the whole screen 1200ms after reopening; that repaint belongs to the UI.
/// - `wallpaper_background`: `{"path":"/home/user/.config/eww/assets/wallpaper.png","seq":1}`.
///   Emitted after writing the resized launcher background. UI invalidates its
///   cached image at `path`; the legacy asset path is retained for compatibility.
///
/// The bus coalesces topics: views must treat these as latest-state triggers,
/// not as a lossless event log, and own all window visibility/expiry timers.
pub const TOPICS: &[&str] = &[
    "rog",
    "tray",
    "tray_menu",
    "wm",
    "volume",
    "sys", // Includes nullable system battery telemetry; see services/README.md.
    "notifications",
    "media",
    "media_positions",
    "apps",
    "wallpapers",
    "clipboard",
    "display",
    "keyboard",
    "weather",
    "osd",
    "brightness",
    "lock_osd",
    "screen",
    "wallpaper_background",
];

/// Something the UI thread must handle.
pub enum Inbound {
    Topic(&'static str, serde_json::Value),
    /// IPC command and the channel the reply goes to.
    Command(Vec<String>, Sender<Result<(), String>>),
}

#[derive(Default)]
struct State {
    last: HashMap<&'static str, String>,
    queue: Vec<Inbound>,
    /// Write end of the wake pipe; set by the UI with `set_wake_fd`.
    wake_fd: Option<i32>,
}

fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(Default::default)
}

fn lock() -> std::sync::MutexGuard<'static, State> {
    state().lock().unwrap_or_else(|e| e.into_inner())
}

fn wake(fd: Option<i32>) {
    if let Some(fd) = fd {
        let b = 1u8;
        // Non-blocking pipe: a full pipe already means "wake up".
        unsafe { libc::write(fd, &b as *const u8 as *const libc::c_void, 1) };
    }
}

/// Publish a new value. Identical consecutive values are dropped.
pub fn publish(topic: &'static str, value: &serde_json::Value) {
    let line = value.to_string();
    let mut s = lock();
    if s.last.get(topic).map(String::as_str) == Some(line.as_str()) {
        return;
    }
    s.last.insert(topic, line);
    // Only the newest value of a topic matters.
    s.queue.retain(|i| !matches!(i, Inbound::Topic(t, _) if *t == topic));
    s.queue.push(Inbound::Topic(topic, value.clone()));
    let fd = s.wake_fd;
    drop(s);
    wake(fd);
}

/// Queue an IPC command for the UI thread.
pub fn command(args: Vec<String>, reply: Sender<Result<(), String>>) {
    let mut s = lock();
    s.queue.push(Inbound::Command(args, reply));
    let fd = s.wake_fd;
    drop(s);
    wake(fd);
}

/// UI side: register the write end of a non-blocking pipe.
pub fn set_wake_fd(fd: i32) {
    let mut s = lock();
    s.wake_fd = Some(fd);
    let pending = !s.queue.is_empty();
    drop(s);
    if pending {
        wake(Some(fd));
    }
}

/// UI side: take everything queued, in order.
pub fn drain() -> Vec<Inbound> {
    std::mem::take(&mut lock().queue)
}

/// Latest raw JSON of a topic, if any (debugging / `aylur-shell dump`).
pub fn last(topic: &str) -> Option<String> {
    lock().last.get(topic).cloned()
}
