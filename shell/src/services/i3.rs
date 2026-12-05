//! i3 IPC (no i3-msg): workspaces 1-5 and the binding mode,
//! all driven by subscribed events.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ChangeWindowAttributesAux, ConnectionExt, EventMask};
use x11rb::rust_connection::RustConnection;

const WORKSPACES: i64 = 10;
const MAGIC: &[u8] = b"i3-ipc";
const RUN_COMMAND: u32 = 0;
const SUBSCRIBE: u32 = 2;
const GET_TREE: u32 = 4;
const GET_BINDING_STATE: u32 = 12;
const EVENT_MODE: u32 = 0x8000_0002;
const EVENT_SHUTDOWN: u32 = 0x8000_0006;

static MODE: Mutex<String> = Mutex::new(String::new());

fn socket_path() -> Option<PathBuf> {
    // A stale I3SOCK (inherited from an older i3) refuses connections.
    if let Some(p) = std::env::var_os("I3SOCK")
        .map(PathBuf::from)
        .filter(|p| UnixStream::connect(p).is_ok())
    {
        return Some(p);
    }
    // i3 puts its socket at $XDG_RUNTIME_DIR/i3/ipc-socket.<pid>
    let mut dirs = Vec::new();
    if let Some(rt) = std::env::var_os("XDG_RUNTIME_DIR") {
        dirs.push(PathBuf::from(rt).join("i3"));
    }
    if let Ok(entries) = std::fs::read_dir("/tmp") {
        let user = std::env::var("USER").unwrap_or_default();
        dirs.extend(entries.flatten().map(|e| e.path()).filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&format!("i3-{user}")))
        }));
    }
    let sockets: Vec<_> = dirs
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|rd| rd.flatten())
        .filter(|e| e.file_name().to_string_lossy().starts_with("ipc-socket"))
        .collect();
    // After a crash or a new login the old ipc-socket.<pid> stays behind and
    // refuses connections: prefer the one whose pid is a running i3.
    let alive = |e: &std::fs::DirEntry| {
        e.file_name()
            .to_string_lossy()
            .rsplit('.')
            .next()
            .and_then(|pid| std::fs::read_to_string(format!("/proc/{pid}/comm")).ok())
            .is_some_and(|comm| comm.trim() == "i3")
    };
    let newest = |list: Vec<&std::fs::DirEntry>| {
        list.into_iter()
            .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
            .map(|e| e.path())
    };
    newest(sockets.iter().filter(|e| alive(e)).collect())
        .or_else(|| newest(sockets.iter().collect()))
}

fn send(stream: &mut UnixStream, kind: u32, payload: &[u8]) -> std::io::Result<()> {
    let mut msg = Vec::with_capacity(14 + payload.len());
    msg.extend_from_slice(MAGIC);
    msg.extend_from_slice(&(payload.len() as u32).to_ne_bytes());
    msg.extend_from_slice(&kind.to_ne_bytes());
    msg.extend_from_slice(payload);
    stream.write_all(&msg)
}

fn recv(stream: &mut UnixStream) -> std::io::Result<(u32, Vec<u8>)> {
    let mut header = [0u8; 14];
    stream.read_exact(&mut header)?;
    if &header[..6] != MAGIC {
        return Err(std::io::Error::other("bad i3 ipc magic"));
    }
    let len = u32::from_ne_bytes(header[6..10].try_into().unwrap_or_default()) as usize;
    let kind = u32::from_ne_bytes(header[10..14].try_into().unwrap_or_default());
    let mut payload = vec![0u8; len];
    stream.read_exact(&mut payload)?;
    Ok((kind, payload))
}

fn request(kind: u32, payload: &str) -> std::io::Result<Vec<u8>> {
    let path = socket_path().ok_or_else(|| std::io::Error::other("i3 socket not found"))?;
    let mut s = UnixStream::connect(path)?;
    send(&mut s, kind, payload.as_bytes())?;
    Ok(recv(&mut s)?.1)
}

pub fn run_command(cmd: &str) -> Result<(), String> {
    let reply = request(RUN_COMMAND, cmd).map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_slice(&reply).map_err(|e| e.to_string())?;
    match v
        .as_array()
        .and_then(|a| a.iter().find(|r| r["success"] != true))
    {
        Some(fail) => Err(fail["error"]
            .as_str()
            .unwrap_or("i3 command failed")
            .to_string()),
        None => Ok(()),
    }
}

pub fn start() {
    thread::spawn(|| loop {
        if let Err(e) = event_loop() {
            eprintln!("aylur-shell: i3: {e}");
        }
        thread::sleep(Duration::from_secs(1));
    });
}

fn event_loop() -> std::io::Result<()> {
    let path = socket_path().ok_or_else(|| std::io::Error::other("i3 socket not found"))?;
    let mut events = UnixStream::connect(path)?;
    send(
        &mut events,
        SUBSCRIBE,
        br#"["workspace","window","mode","shutdown"]"#,
    )?;
    recv(&mut events)?; // {"success":true}
                        // A restarted bar may inherit passthrough with the pointer already outside.
    let binding_state: Value = serde_json::from_slice(&request(GET_BINDING_STATE, "")?)?;
    *MODE.lock().unwrap_or_else(|e| e.into_inner()) = binding_state["name"]
        .as_str()
        .unwrap_or("default")
        .to_string();
    let mut pointer = PointerWatch::new().map_err(std::io::Error::other)?;
    refresh(&mut pointer);
    loop {
        // Queries can queue crossing events while waiting for their replies.
        let mut crossed = false;
        while pointer
            .conn
            .poll_for_event()
            .map_err(std::io::Error::other)?
            .is_some()
        {
            crossed = true;
        }
        if crossed {
            refresh(&mut pointer);
            continue;
        }
        let mut fds = [
            libc::pollfd {
                fd: events.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: pointer.conn.stream().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        // Block indefinitely: no timer, thread wakeups or pointer queries at idle.
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) };
        if ready < 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        if fds[1].revents != 0 {
            // Drain X events before blocking again (also detects a disconnected X server).
            while pointer
                .conn
                .poll_for_event()
                .map_err(std::io::Error::other)?
                .is_some()
            {}
            refresh(&mut pointer);
        }
        if fds[0].revents == 0 {
            continue;
        }
        let (kind, payload) = recv(&mut events)?;
        match kind {
            EVENT_MODE => {
                let v: Value = serde_json::from_slice(&payload).unwrap_or_default();
                *MODE.lock().unwrap_or_else(|e| e.into_inner()) =
                    v["change"].as_str().unwrap_or("default").to_string();
                refresh(&mut pointer);
            }
            EVENT_SHUTDOWN => return Ok(()), // i3 restart/exit: reconnect
            _ => refresh(&mut pointer),
        }
    }
}

#[derive(Default)]
struct TreeInfo {
    windows: [u32; WORKSPACES as usize],
    active: i64,
    /// The focused workspace shows a fullscreen window (or one is global).
    fullscreen: bool,
}

/// Any container below this node in fullscreen (1 = output, 2 = global).
/// The node itself is not checked: i3 reports every workspace with
/// `fullscreen_mode: 1`.
fn has_fullscreen(node: &Value, min_mode: u64) -> bool {
    ["nodes", "floating_nodes"]
        .iter()
        .filter_map(|k| node[*k].as_array())
        .flatten()
        .any(|c| {
            (c["type"] == "con" && c["fullscreen_mode"].as_u64().unwrap_or(0) >= min_mode)
                || has_fullscreen(c, min_mode)
        })
}

fn count_windows(node: &Value) -> u32 {
    let own = u32::from(node["window"].is_u64());
    let children = ["nodes", "floating_nodes"]
        .iter()
        .filter_map(|k| node[*k].as_array())
        .flatten()
        .map(count_windows)
        .sum::<u32>();
    own + children
}

fn find_focused(node: &Value) -> Option<&Value> {
    if node["focused"] == true {
        return Some(node);
    }
    ["nodes", "floating_nodes"]
        .iter()
        .filter_map(|k| node[*k].as_array())
        .flatten()
        .find_map(find_focused)
}

fn walk(node: &Value, info: &mut TreeInfo) {
    if node["type"] == "workspace" {
        let num = node["num"].as_i64().unwrap_or(-1);
        if (1..=WORKSPACES).contains(&num) {
            info.windows[(num - 1) as usize] = count_windows(node);
        }
        if find_focused(node).is_some() {
            info.active = num;
            info.fullscreen |= has_fullscreen(node, 1);
        }
        // Global fullscreen (mode 2) covers every output.
        info.fullscreen |= has_fullscreen(node, 2);
        return;
    }
    for child in ["nodes", "floating_nodes"]
        .iter()
        .filter_map(|k| node[*k].as_array())
        .flatten()
    {
        walk(child, info);
    }
}

/// VMware with open-vm-tools grabs only inside its console and releases outside.
/// Passthrough there swallowed host Super+N after release (host-gui tests 3/10).
fn is_vm_console(class: &str, title: &str) -> bool {
    let c = class.to_ascii_lowercase();
    c == "virtualbox machine"
        // Qt changes WM_CLASS after mapping; i3 can retain the initial class.
        // Dialogs and the mini-toolbar also use VirtualBoxVM, without this title.
        || (c == "virtualboxvm" && title.ends_with("- Oracle VirtualBox"))
        || c == "virt-manager"
        || c == "virt-viewer"
        || c == "remote-viewer"
        || c.starts_with("qemu")
}

fn focused_vm(tree: &Value) -> Option<u32> {
    let node = find_focused(tree)?;
    is_vm_console(
        node["window_properties"]["class"].as_str().unwrap_or(""),
        node["name"].as_str().unwrap_or(""),
    )
    .then(|| {
        node["window"]
            .as_u64()
            .and_then(|id| u32::try_from(id).ok())
    })
    .flatten()
}

struct PointerWatch {
    conn: RustConnection,
    client: Option<u32>,
    frame: Option<u32>,
}

impl PointerWatch {
    fn new() -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let (conn, _) = x11rb::connect(None)?;
        Ok(Self {
            conn,
            client: None,
            frame: None,
        })
    }

    fn inside(&mut self, client: Option<u32>) -> bool {
        if self.client != client {
            if let Some(frame) = self.frame.take() {
                // A closed frame may already be gone; consume BadWindow locally.
                if let Ok(cookie) = self.conn.change_window_attributes(
                    frame,
                    &ChangeWindowAttributesAux::new().event_mask(EventMask::NO_EVENT),
                ) {
                    let _ = cookie.check();
                }
            }
            self.client = client;
        }
        let Some(client) = client else {
            return false;
        };
        if self.frame.is_none() {
            // Core Enter/Leave on i3's frame includes the decoration and child
            // crossings. Unlike root motion it costs nothing for unrelated mouse
            // movement, and unlike polling it has no idle wakeups. Query again in
            // sync_passthrough on every IPC/crossing event (host-gui test 9).
            // Private Xvfb+i3 probe: 10s each without a VM, inside, and outside:
            // 0ms scheduler CPU and 0 context switches in all three idle samples.
            let Some(frame) = self
                .conn
                .query_tree(client)
                .ok()
                .and_then(|c| c.reply().ok())
                .map(|r| r.parent)
            else {
                return false;
            };
            let selected = self
                .conn
                .change_window_attributes(
                    frame,
                    &ChangeWindowAttributesAux::new()
                        .event_mask(EventMask::ENTER_WINDOW | EventMask::LEAVE_WINDOW),
                )
                .ok()
                .is_some_and(|c| c.check().is_ok());
            if !selected {
                return false;
            }
            self.frame = Some(frame);
        }
        let frame = self.frame.unwrap();
        // Query the root child as well: an overlay (e.g. the bar) can cover the
        // frame without changing the focused i3 container.
        self.conn
            .query_tree(frame)
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|r| self.conn.query_pointer(r.root).ok()?.reply().ok())
            .is_some_and(|p| p.same_screen && p.child == frame)
    }
}

fn passthrough_command(vm: bool, inside: bool, mode: &str) -> Option<&'static str> {
    match (vm && inside, mode) {
        (true, "" | "default") => Some("mode passthrough"),
        (false, "passthrough") => Some("mode default"),
        _ => None,
    }
}

fn sync_passthrough(tree: &Value, mode: &str, pointer: &mut PointerWatch) {
    let vm = focused_vm(tree);
    let inside = pointer.inside(vm);
    if let Some(command) = passthrough_command(vm.is_some(), inside, mode) {
        let _ = run_command(command);
    }
}

fn refresh(pointer: &mut PointerWatch) {
    let Ok(tree) = request(GET_TREE, "") else {
        return;
    };
    let Ok(tree) = serde_json::from_slice::<Value>(&tree) else {
        return;
    };
    let mut info = TreeInfo::default();
    walk(&tree, &mut info);
    let mode = MODE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    sync_passthrough(&tree, &mode, pointer);
    let workspaces: Vec<Value> = (1..=WORKSPACES)
        .map(|id| json!({"id": id, "windows": info.windows[(id - 1) as usize]}))
        .collect();
    let active_empty =
        !(1..=WORKSPACES).contains(&info.active) || info.windows[(info.active - 1) as usize] == 0;
    crate::bus::publish(
        "wm",
        &json!({
            "workspaces": workspaces,
            "active": info.active,
            "active_empty": active_empty,
            "fullscreen": info.fullscreen,
            "mode": if mode.is_empty() { "default".to_string() } else { mode },
        }),
    );
}

/// Apply the bar's reserved space without opening any windows. The UI calls
/// this after choosing a position (53px left, or 35px top, as in bar-daemon).
/// Persistence is separate so `bar default` need not overwrite the preference.
pub fn set_bar_gaps(pos: &str) -> Result<(), String> {
    let gap = |px: u32| crate::ui::scale::i3_gap(px as f32);
    let command = match pos {
        "left" => format!(
            "gaps left all set {}; gaps top all set 0",
            gap(crate::views::LEFT_RESERVED)
        ),
        "top" => format!(
            "gaps left all set 0; gaps top all set {}",
            gap(crate::views::TOP_RESERVED)
        ),
        _ => return Err("bar: position must be 'left' or 'top'".into()),
    };
    run_command(&command)
}

/// Read the old daemon's preference; the UI owns the current position and
/// resolves `bar default <fallback>` and `bar toggle` against it.
pub fn saved_bar_position() -> Option<String> {
    let text = std::fs::read_to_string(super::util::cache_dir().join("bar-position")).ok()?;
    let pos = text.trim();
    matches!(pos, "left" | "top").then(|| pos.to_owned())
}

/// Remember an explicit position or toggle in the same cache file as before.
pub fn remember_bar_position(pos: &str) -> Result<(), String> {
    if !matches!(pos, "left" | "top") {
        return Err("bar: position must be 'left' or 'top'".into());
    }
    let dir = super::util::cache_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("bar-position"), pos).map_err(|e| e.to_string())
}

/// Full layout tree (GET_TREE) as JSON.
pub fn tree() -> Result<Value, String> {
    let reply = request(GET_TREE, "").map_err(|e| e.to_string())?;
    serde_json::from_slice(&reply).map_err(|e| e.to_string())
}

/// Number of the focused workspace (GET_WORKSPACES); -1 for named workspaces.
pub fn focused_workspace_num() -> Result<i64, String> {
    const GET_WORKSPACES: u32 = 1;
    let reply = request(GET_WORKSPACES, "").map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_slice(&reply).map_err(|e| e.to_string())?;
    v.as_array()
        .and_then(|a| a.iter().find(|w| w["focused"] == true))
        .and_then(|w| w["num"].as_i64())
        .ok_or_else(|| "no focused workspace".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(fs: u64, focused_ws: i64) -> Value {
        let ws = |num: i64, child_fs: u64| {
            json!({"type": "workspace", "num": num, "fullscreen_mode": 1, "nodes": [
                {"type": "con", "window": 1, "fullscreen_mode": child_fs,
                 "focused": num == focused_ws, "nodes": [], "floating_nodes": []}
            ], "floating_nodes": []})
        };
        json!({"type": "root", "nodes": [{"type": "output", "nodes": [
            {"type": "con", "nodes": [ws(1, 0), ws(4, fs)], "floating_nodes": []}
        ], "floating_nodes": []}], "floating_nodes": []})
    }

    fn info(t: &Value) -> TreeInfo {
        let mut i = TreeInfo::default();
        walk(t, &mut i);
        i
    }

    #[test]
    fn vm_console_classes() {
        for class in [
            "VirtualBox Machine",
            "virt-manager",
            "virt-viewer",
            "remote-viewer",
            "qemu-system-x86_64",
        ] {
            assert!(is_vm_console(class, "guest"));
        }
        for class in ["Vmware", "kitty", "VirtualBox Manager"] {
            assert!(!is_vm_console(class, "guest"));
        }
        assert!(is_vm_console(
            "VirtualBoxVM",
            "Kali [Running] - Oracle VirtualBox"
        ));
        for title in ["", "Settings", "Kali - Oracle VirtualBox - Settings"] {
            assert!(!is_vm_console("VirtualBoxVM", title));
        }
    }

    #[test]
    fn pointer_and_mode_policy() {
        assert_eq!(
            passthrough_command(true, true, "default"),
            Some("mode passthrough")
        );
        assert_eq!(
            passthrough_command(true, true, ""),
            Some("mode passthrough")
        );
        // Outside + mode default must stay default, including a mode IPC event.
        assert_eq!(passthrough_command(true, false, "default"), None);
        assert_eq!(
            passthrough_command(true, false, "passthrough"),
            Some("mode default")
        );
        assert_eq!(
            passthrough_command(false, true, "passthrough"),
            Some("mode default")
        );
        assert_eq!(passthrough_command(true, true, "passthrough"), None);
        for inside in [false, true] {
            assert_eq!(passthrough_command(true, inside, "resize"), None);
        }
    }

    #[test]
    fn focused_console_uses_i3_title_and_actual_focus() {
        let mut t = json!({"nodes": [], "floating_nodes": [{
            "focused": true, "window": 42, "name": "Kali - Oracle VirtualBox",
            "window_properties": {"class": "VirtualBoxVM"}
        }]});
        assert_eq!(focused_vm(&t), Some(42));
        t["floating_nodes"][0]["name"] = json!("");
        assert_eq!(focused_vm(&t), None);
        t["floating_nodes"][0]["window_properties"]["class"] = json!("qemu");
        t["floating_nodes"][0]["focused"] = json!(false);
        assert_eq!(focused_vm(&t), None);
    }

    #[test]
    fn workspace_fullscreen_flag_alone_is_ignored() {
        assert!(!info(&tree(0, 4)).fullscreen);
    }

    #[test]
    fn fullscreen_window_on_focused_workspace() {
        let i = info(&tree(1, 4));
        assert_eq!(i.active, 4);
        assert!(i.fullscreen);
    }

    #[test]
    fn fullscreen_window_on_other_workspace() {
        assert!(!info(&tree(1, 1)).fullscreen);
    }

    #[test]
    fn global_fullscreen_anywhere() {
        assert!(info(&tree(2, 1)).fullscreen);
    }
}
