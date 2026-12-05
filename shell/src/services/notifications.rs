//! org.freedesktop.Notifications server (zbus) producing the same JSON the
//! original gjs `myshell` produced: { dnd, count, icon, notifications, popups }.

use super::{apps, util};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;
use zbus::zvariant::{OwnedValue, Value};

const POPUP_TIMEOUT_MS: u64 = 5000;
const PATH: &str = "/org/freedesktop/Notifications";
const IFACE: &str = "org.freedesktop.Notifications";

#[derive(Clone, Serialize, Deserialize)]
struct Action {
    id: String,
    label: String,
    /// position in the list; eww passes this back instead of the raw key so
    /// app-provided strings never reach a shell command line
    #[serde(default)]
    index: usize,
}

#[derive(Clone, Serialize, Deserialize)]
struct Time {
    hour: String,
    minute: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Notification {
    id: u32,
    app_name: String,
    app_icon: String,
    summary: String,
    body: String,
    actions: Vec<Action>,
    time: Time,
    #[serde(default)]
    timestamp: i64,
    image: Option<String>,
}

#[derive(Default)]
struct State {
    next_id: u32,
    dnd: bool,
    list: Vec<Notification>,
    popups: Vec<u32>,
}

enum Signal {
    Closed(u32, u32),
    Action(u32, String),
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static SIGNALS: OnceLock<Mutex<Sender<Signal>>> = OnceLock::new();

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = guard.get_or_insert_with(load);
    let r = f(st);
    sync(st);
    r
}

fn cache_file() -> PathBuf {
    util::cache_dir().join("notifications.json")
}

fn image_dir() -> PathBuf {
    util::cache_dir().join("notifications")
}

fn load() -> State {
    let list: Vec<Notification> = std::fs::read(cache_file())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let next_id = list.iter().map(|n| n.id).max().unwrap_or(0) + 1;
    State {
        next_id,
        list,
        ..Default::default()
    }
}

fn sync(st: &State) {
    let popups: Vec<&Notification> = st
        .popups
        .iter()
        .filter_map(|id| st.list.iter().find(|n| n.id == *id))
        .collect();
    let icon = if st.dnd {
        "󰂛"
    } else if st.list.is_empty() {
        "󰂚"
    } else {
        "󱅫"
    };
    crate::bus::publish(
        "notifications",
        &json!({
            "dnd": {
                "enabled": st.dnd,
                "state": if st.dnd { "on" } else { "off" },
                "icon": if st.dnd { "󰂛" } else { "󰂚" },
            },
            "count": st.list.len(),
            "icon": icon,
            "notifications": st.list,
            "popups": popups,
        }),
    );
    let _ = std::fs::create_dir_all(util::cache_dir());
    if let Ok(data) = serde_json::to_vec(&st.list) {
        let _ = std::fs::write(cache_file(), data);
    }
}

fn emit(sig: Signal) {
    if let Some(tx) = SIGNALS.get() {
        let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(sig);
    }
}

fn remove(st: &mut State, id: u32) -> bool {
    st.popups.retain(|p| *p != id);
    let Some(pos) = st.list.iter().position(|n| n.id == id) else {
        return false;
    };
    let n = st.list.remove(pos);
    if let Some(img) = n
        .image
        .filter(|i| i.starts_with(&*image_dir().to_string_lossy()))
    {
        let _ = std::fs::remove_file(img);
    }
    true
}

pub fn command(args: &[&str]) -> Result<(), String> {
    let id = |s: &str| s.parse::<u32>().map_err(|e| e.to_string());
    match args {
        ["close", n] => {
            let n = id(n)?;
            if with_state(|st| remove(st, n)) {
                emit(Signal::Closed(n, 2));
            }
        }
        ["dismiss", n] => {
            let n = id(n)?;
            with_state(|st| st.popups.retain(|p| *p != n));
        }
        ["action", n, index] => {
            let (n, index) = (id(n)?, index.parse::<usize>().map_err(|e| e.to_string())?);
            let key = with_state(|st| {
                let key = st
                    .list
                    .iter()
                    .find(|x| x.id == n)?
                    .actions
                    .get(index)?
                    .id
                    .clone();
                remove(st, n);
                Some(key)
            });
            if let Some(key) = key {
                emit(Signal::Action(n, key));
                emit(Signal::Closed(n, 2));
            }
        }
        ["clear"] => {
            let ids: Vec<u32> = with_state(|st| {
                let ids: Vec<u32> = st.list.iter().map(|n| n.id).collect();
                ids.iter().for_each(|i| {
                    remove(st, *i);
                });
                ids
            });
            ids.into_iter().for_each(|i| emit(Signal::Closed(i, 2)));
        }
        ["dnd"] => with_state(|st| {
            st.dnd = !st.dnd;
            if st.dnd {
                st.popups.clear();
            }
        }),
        _ => return Err("notify: expected close ID|dismiss ID|action ID INDEX|clear|dnd".into()),
    }
    Ok(())
}

/// Save the `image-data` hint (iiibiiay) as a PNG.
fn save_image_data(v: &OwnedValue, id: u32) -> Option<String> {
    let value: Value = v.try_clone().ok()?.into();
    let (w, h, stride, alpha, bits, channels, data) =
        <(i32, i32, i32, bool, i32, i32, Vec<u8>)>::try_from(value).ok()?;
    if w <= 0 || h <= 0 || bits != 8 || !(3..=4).contains(&channels) {
        return None;
    }
    let (w, h, stride, channels) = (w as usize, h as usize, stride as usize, channels as usize);
    let mut pixels = Vec::with_capacity(w * h * channels);
    for row in 0..h {
        let start = row * stride;
        pixels.extend_from_slice(data.get(start..start + w * channels)?);
    }
    std::fs::create_dir_all(image_dir()).ok()?;
    let path = image_dir().join(format!("{id}.png"));
    let file = std::fs::File::create(&path).ok()?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(if alpha && channels == 4 {
        png::ColorType::Rgba
    } else {
        png::ColorType::Rgb
    });
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().ok()?;
    writer.write_image_data(&pixels).ok()?;
    Some(path.to_string_lossy().into_owned())
}

fn icon_or_path(s: &str) -> Option<String> {
    if s.is_empty() {
        return None;
    }
    if let Some(p) = util::file_uri_to_path(s) {
        return std::path::Path::new(&p).exists().then_some(p);
    }
    apps::icon_path(s)
}

struct Server;

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Server {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
    ) -> u32 {
        let actions: Vec<Action> = actions
            .chunks(2)
            .filter(|c| c.len() == 2 && !c[1].is_empty())
            .enumerate()
            .map(|(index, c)| Action {
                id: c[0].clone(),
                label: c[1].clone(),
                index,
            })
            .collect();
        let now = chrono::Local::now();
        let time = Time {
            hour: now.format("%-H").to_string(),
            minute: now.format("%M").to_string(),
        };

        let (id, dnd) = {
            let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
            let st = guard.get_or_insert_with(load);
            let id = if replaces_id > 0 && st.list.iter().any(|n| n.id == replaces_id) {
                replaces_id
            } else {
                st.next_id += 1;
                st.next_id - 1
            };
            (id, st.dnd)
        };

        let hint_str = |k: &str| {
            hints
                .get(k)
                .and_then(|v| <&str>::try_from(&**v).ok())
                .map(str::to_string)
        };
        let image = ["image-data", "image_data", "icon_data"]
            .iter()
            .find_map(|k| hints.get(*k).and_then(|v| save_image_data(v, id)))
            .or_else(|| {
                hint_str("image-path")
                    .or_else(|| hint_str("image_path"))
                    .and_then(|p| icon_or_path(&p))
            })
            .or_else(|| icon_or_path(&app_icon))
            .or_else(|| icon_or_path(&app_name.to_lowercase()));

        let n = Notification {
            id,
            app_name,
            app_icon,
            summary,
            body,
            actions,
            time,
            timestamp: now.timestamp(),
            image,
        };
        with_state(|st| {
            match st.list.iter_mut().find(|x| x.id == id) {
                Some(slot) => *slot = n,
                None => st.list.push(n),
            }
            if !dnd && !st.popups.contains(&id) {
                st.popups.push(id);
            }
        });
        if !dnd {
            let ms = if expire_timeout > 0 {
                expire_timeout as u64
            } else {
                POPUP_TIMEOUT_MS
            };
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(ms));
                with_state(|st| st.popups.retain(|p| *p != id));
            });
        }
        id
    }

    fn close_notification(&self, id: u32) {
        if with_state(|st| remove(st, id)) {
            emit(Signal::Closed(id, 3));
        }
    }

    fn get_capabilities(&self) -> Vec<String> {
        ["actions", "body", "icon-static", "persistence"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        (
            "aylur-shell".into(),
            "aylur-shell".into(),
            env!("CARGO_PKG_VERSION").into(),
            "1.2".into(),
        )
    }
}

pub fn start() {
    with_state(|_| ());
    let (tx, rx) = channel::<Signal>();
    let _ = SIGNALS.set(Mutex::new(tx));
    thread::spawn(move || {
        let conn = loop {
            match zbus::blocking::connection::Builder::session()
                .and_then(|b| b.name(IFACE))
                .and_then(|b| b.serve_at(PATH, Server))
                .and_then(|b| b.build())
            {
                Ok(c) => break c,
                Err(e) => {
                    eprintln!(
                        "aylur-shell: notifications: {e} (is another notification daemon running?)"
                    );
                    thread::sleep(Duration::from_secs(10));
                }
            }
        };
        for sig in rx {
            let r = match sig {
                Signal::Closed(id, reason) => {
                    conn.emit_signal(None::<()>, PATH, IFACE, "NotificationClosed", &(id, reason))
                }
                Signal::Action(id, key) => {
                    conn.emit_signal(None::<()>, PATH, IFACE, "ActionInvoked", &(id, key))
                }
            };
            if let Err(e) = r {
                eprintln!("aylur-shell: notifications: {e}");
            }
        }
    });
}
