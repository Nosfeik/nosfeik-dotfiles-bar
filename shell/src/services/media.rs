//! MPRIS players over D-Bus (replaces playerctl and the gjs media module).
//! Players are tracked through NameOwnerChanged and PropertiesChanged
//! signals; the playback position is sampled once a second only while
//! something is playing.

use super::util;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::Duration;
use zbus::blocking::{fdo, Connection, MessageIterator};
use zbus::names::InterfaceName;
use zbus::zvariant::{OwnedValue, Value as ZValue};
use zbus::{MatchRule, MessageType};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";
const PREFERRED: &str = "spotify";

#[derive(Clone, Default)]
struct Player {
    bus: String,
    owner: String,
    name: String,
    props: Arc<HashMap<String, OwnedValue>>,
}

static POSITION_WAKE: (Mutex<u64>, Condvar) = (Mutex::new(0), Condvar::new());

static CONN: OnceLock<Connection> = OnceLock::new();
static PLAYERS: Mutex<BTreeMap<String, Player>> = Mutex::new(BTreeMap::new());

fn players() -> std::sync::MutexGuard<'static, BTreeMap<String, Player>> {
    PLAYERS.lock().unwrap_or_else(|e| e.into_inner())
}

fn short_name(bus: &str) -> String {
    bus.trim_start_matches(PREFIX)
        .split('.')
        .next()
        .unwrap_or("")
        .to_string()
}

fn icon_for(name: &str) -> &'static str {
    match name {
        "spotify" => "",
        "firefox" => "󰈹",
        "mpv" => "",
        _ => "",
    }
}

fn length_str(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn prop_str(p: &HashMap<String, OwnedValue>, k: &str) -> Option<String> {
    p.get(k)
        .and_then(|v| <&str>::try_from(&**v).ok())
        .map(str::to_string)
}

fn prop_bool(p: &HashMap<String, OwnedValue>, k: &str) -> Option<bool> {
    p.get(k).and_then(|v| bool::try_from(&**v).ok())
}

fn prop_f64(p: &HashMap<String, OwnedValue>, k: &str) -> Option<f64> {
    p.get(k).and_then(|v| f64::try_from(&**v).ok())
}

fn as_i64(v: &ZValue) -> Option<i64> {
    match v {
        ZValue::I64(x) => Some(*x),
        ZValue::U64(x) => i64::try_from(*x).ok(),
        ZValue::I32(x) => Some(i64::from(*x)),
        ZValue::U32(x) => Some(i64::from(*x)),
        ZValue::F64(x) => Some(*x as i64),
        ZValue::Value(inner) => as_i64(inner),
        _ => None,
    }
}

fn metadata(p: &HashMap<String, OwnedValue>) -> HashMap<String, OwnedValue> {
    p.get("Metadata")
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| HashMap::<String, OwnedValue>::try_from(v).ok())
        .unwrap_or_default()
}

fn track_length(md: &HashMap<String, OwnedValue>) -> f64 {
    md.get("mpris:length")
        .and_then(|v| as_i64(v))
        .map(|us| us as f64 / 1e6)
        .unwrap_or(-1.0)
}

fn to_json(pl: &Player) -> Value {
    let p = &pl.props;
    let md = metadata(p);
    let artists: Vec<String> = md
        .get("xesam:artist")
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| Vec::<String>::try_from(v).ok())
        .filter(|a| !a.is_empty())
        .unwrap_or_else(|| vec!["Unknown artist".into()]);
    let title = prop_str(&md, "xesam:title").unwrap_or_else(|| "Unknown title".into());
    let cover = prop_str(&md, "mpris:artUrl")
        .and_then(|u| util::file_uri_to_path(&u))
        .unwrap_or_default();
    let length = track_length(&md);
    json!({
        "busName": pl.bus,
        "name": pl.name,
        "icon": icon_for(&pl.name),
        "artist": artists.join(", "),
        "title": title,
        "cover": cover,
        "status": prop_str(p, "PlaybackStatus").unwrap_or_default(),
        "canNext": prop_bool(p, "CanGoNext").unwrap_or(false),
        "canPrev": prop_bool(p, "CanGoPrevious").unwrap_or(false),
        "canPlay": prop_bool(p, "CanPlay").unwrap_or(false),
        "shuffle": prop_bool(p, "Shuffle"),
        "loop": prop_str(p, "LoopStatus"),
        "volume": prop_f64(p, "Volume").map(|v| (v * 100.0).round()).unwrap_or(-1.0),
        "length": length.round(),
        "lengthStr": length_str(length),
    })
}

fn publish() {
    let map = players();
    let list: Vec<Value> = map.values().map(to_json).collect();
    let preferred = list
        .iter()
        .find(|p| p["name"] == PREFERRED)
        .or_else(|| list.iter().find(|p| p["status"] == "Playing"))
        .or_else(|| list.first())
        .cloned()
        // an empty player instead of null so eww expressions like
        // `media.preferred.name` never index into null
        .unwrap_or_else(|| to_json(&Player::default()));
    drop(map);
    crate::bus::publish("media", &json!({ "preferred": preferred, "players": list }));
    let mut generation = POSITION_WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
    *generation = generation.wrapping_add(1);
    POSITION_WAKE.1.notify_one();
}

fn props_proxy<'a>(conn: &'a Connection, bus: &'a str) -> zbus::Result<fdo::PropertiesProxy<'a>> {
    fdo::PropertiesProxy::builder(conn)
        .destination(bus)?
        .path(MPRIS_PATH)?
        .build()
}

fn player_iface() -> InterfaceName<'static> {
    InterfaceName::from_static_str_unchecked(PLAYER_IFACE)
}

fn load_player(conn: &Connection, bus: &str) {
    let Ok(proxy) = props_proxy(conn, bus) else {
        return;
    };
    let Ok(props) = proxy.get_all(Some(player_iface()).into()) else {
        return;
    };
    let owner = fdo::DBusProxy::new(conn)
        .ok()
        .and_then(|d| d.get_name_owner(bus.try_into().ok()?).ok())
        .map(|o| o.to_string())
        .unwrap_or_default();
    players().insert(
        bus.to_string(),
        Player {
            bus: bus.to_string(),
            owner,
            name: short_name(bus),
            props: Arc::new(props),
        },
    );
}

pub fn start() {
    thread::spawn(|| {
        let conn = match Connection::session() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("aylur-shell: media: {e}");
                return;
            }
        };
        let conn = CONN.get_or_init(|| conn);
        if let Ok(dbus) = fdo::DBusProxy::new(conn) {
            for name in dbus.list_names().unwrap_or_default() {
                if name.as_str().starts_with(PREFIX) {
                    load_player(conn, name.as_str());
                }
            }
        }
        publish();
        thread::spawn(move || watch_properties(conn));
        thread::spawn(move || positions_loop(conn));
        watch_names(conn);
    });
}

fn watch_names(conn: &'static Connection) {
    let Ok(dbus) = fdo::DBusProxy::new(conn) else {
        return;
    };
    let Ok(signals) = dbus.receive_name_owner_changed() else {
        return;
    };
    for sig in signals {
        let Ok(args) = sig.args() else { continue };
        let name = args.name().to_string();
        if !name.starts_with(PREFIX) {
            continue;
        }
        if args.new_owner().is_some() {
            load_player(conn, &name);
        } else {
            players().remove(&name);
        }
        publish();
    }
}

fn watch_properties(conn: &'static Connection) {
    let rule = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .interface("org.freedesktop.DBus.Properties")
        .and_then(|b| b.member("PropertiesChanged"))
        .and_then(|b| b.path(MPRIS_PATH))
        .map(|b| b.build());
    let Ok(rule) = rule else { return };
    let Ok(iter) = MessageIterator::for_match_rule(rule, conn, None) else {
        return;
    };
    for msg in iter.flatten() {
        let header = msg.header();
        let Some(sender) = header.sender().map(|s| s.to_string()) else {
            continue;
        };
        let bus = players()
            .values()
            .find(|p| p.owner == sender)
            .map(|p| p.bus.clone());
        if let Some(bus) = bus {
            load_player(conn, &bus);
            publish();
        }
    }
}

fn positions_loop(conn: &'static Connection) {
    loop {
        // Remember the generation before sampling so a racing signal cannot
        // be lost before the following wait.
        let generation = *POSITION_WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
        let snapshot: Vec<Player> = players().values().cloned().collect();
        let playing = snapshot
            .iter()
            .any(|p| prop_str(&p.props, "PlaybackStatus").as_deref() == Some("Playing"));
        let mut out = serde_json::Map::new();
        for p in &snapshot {
            let pos = props_proxy(conn, &p.bus)
                .ok()
                .and_then(|pr| pr.get(player_iface(), "Position").ok())
                .and_then(|v| as_i64(&v))
                .map(|us| us as f64 / 1e6)
                .unwrap_or(0.0);
            let length = track_length(&metadata(&p.props)).round();
            out.insert(
                p.name.clone(),
                json!({
                    "position": pos.round(),
                    "positionStr": length_str(pos),
                    "length": length,
                    "lengthStr": length_str(length),
                }),
            );
        }
        crate::bus::publish("media_positions", &Value::Object(out));
        let guard = POSITION_WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
        if playing {
            drop(
                POSITION_WAKE
                    .1
                    .wait_timeout_while(guard, Duration::from_secs(1), |g| *g == generation)
                    .unwrap_or_else(|e| e.into_inner()),
            );
        } else {
            drop(
                POSITION_WAKE
                    .1
                    .wait_while(guard, |g| *g == generation)
                    .unwrap_or_else(|e| e.into_inner()),
            );
        }
    }
}

fn find_bus(name: &str) -> Option<Player> {
    let map = players();
    if name == "preferred" || name.is_empty() {
        return map
            .values()
            .find(|p| p.name == PREFERRED)
            .or_else(|| {
                map.values()
                    .find(|p| prop_str(&p.props, "PlaybackStatus").as_deref() == Some("Playing"))
            })
            .or_else(|| map.values().next())
            .cloned();
    }
    map.values().find(|p| p.name == name).cloned()
}

pub fn command(args: &[&str]) -> Result<(), String> {
    let conn = CONN.get().ok_or("media: no D-Bus session")?;
    let (name, cmd, arg) = match args {
        [n, c] => (*n, *c, None),
        [n, c, a] => (*n, *c, Some(*a)),
        _ => return Err("player: expected <name> <command> [arg]".into()),
    };
    let p = find_bus(name).ok_or("player: no such player")?;
    let call = |method: &str| -> Result<(), String> {
        conn.call_method(
            Some(p.bus.as_str()),
            MPRIS_PATH,
            Some(PLAYER_IFACE),
            method,
            &(),
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
    };
    let set = |prop: &str, value: ZValue| -> Result<(), String> {
        props_proxy(conn, &p.bus)
            .and_then(|pr| {
                pr.set(player_iface(), prop, &value)
                    .map_err(zbus::Error::from)
            })
            .map_err(|e| e.to_string())
    };
    let number = || {
        arg.and_then(|a| a.parse::<f64>().ok())
            .ok_or("player: missing number")
    };
    match cmd {
        "play-pause" => call("PlayPause"),
        "next" | "up" => call("Next"),
        "prev" | "down" => call("Previous"),
        "shuffle" => set(
            "Shuffle",
            ZValue::Bool(!prop_bool(&p.props, "Shuffle").unwrap_or(false)),
        ),
        "loop" => {
            let next = match prop_str(&p.props, "LoopStatus").as_deref() {
                Some("None") => "Track",
                Some("Track") => "Playlist",
                _ => "None",
            };
            set("LoopStatus", ZValue::from(next))
        }
        "volume" => set("Volume", ZValue::F64((number()? / 100.0).clamp(0.0, 1.0))),
        "position" => {
            let md = metadata(&p.props);
            let track = md
                .get("mpris:trackid")
                .and_then(|v| v.try_clone().ok())
                .and_then(|v| zbus::zvariant::OwnedObjectPath::try_from(v).ok())
                .ok_or("player: track has no id")?;
            let us = (number()? * 1e6) as i64;
            conn.call_method(
                Some(p.bus.as_str()),
                MPRIS_PATH,
                Some(PLAYER_IFACE),
                "SetPosition",
                &(track, us),
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
        }
        other => Err(format!("player: unknown command {other}")),
    }
}
