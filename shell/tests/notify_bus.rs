//! org.freedesktop.Notifications end to end on an isolated bus; never claims a
//! name on the user's session and keeps the cache in a temp dir.
use aylur_shell::{bus, services::notifications};
use serde_json::Value as Json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zbus::zvariant::Value;

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

fn wait(mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !predicate() {
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn topic(name: &str) -> Json {
    bus::last(name)
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}
fn ids(key: &str) -> Vec<u64> {
    topic("notifications")[key]
        .as_array()
        .map(|a| a.iter().filter_map(|n| n["id"].as_u64()).collect())
        .unwrap_or_default()
}
fn find(id: u32) -> Json {
    topic("notifications")["notifications"]
        .as_array()
        .and_then(|a| a.iter().find(|n| n["id"] == id).cloned())
        .unwrap_or_default()
}
struct Bus(std::process::Child, std::path::PathBuf);
impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_dir_all(&self.1);
    }
}

type Signals = Arc<Mutex<Vec<(String, u32, String)>>>;

/// Record ActionInvoked(id, key) and NotificationClosed(id, reason).
fn record_signals(proxy: &zbus::blocking::Proxy<'static>) -> Signals {
    let log: Signals = Default::default();
    let iter = proxy.receive_all_signals().unwrap();
    let sink = log.clone();
    std::thread::spawn(move || {
        for msg in iter {
            let header = msg.header();
            let Some(member) = header.member().map(|m| m.to_string()) else {
                continue;
            };
            let entry = match member.as_str() {
                "ActionInvoked" => msg
                    .body()
                    .deserialize::<(u32, String)>()
                    .map(|(id, key)| (member.clone(), id, key)),
                "NotificationClosed" => msg
                    .body()
                    .deserialize::<(u32, u32)>()
                    .map(|(id, reason)| (member.clone(), id, reason.to_string())),
                _ => continue,
            };
            if let Ok(entry) = entry {
                sink.lock().unwrap().push(entry);
            }
        }
    });
    log
}

fn has(log: &Signals, member: &str, id: u32, arg: &str) -> bool {
    log.lock()
        .unwrap()
        .iter()
        .any(|(m, i, a)| m == member && *i == id && a == arg)
}

fn notify(
    proxy: &zbus::blocking::Proxy,
    replaces: u32,
    summary: &str,
    actions: &[&str],
    timeout: i32,
) -> u32 {
    let hints: HashMap<&str, Value> = HashMap::new();
    proxy
        .call(
            "Notify",
            &(
                "Aylur Test",
                replaces,
                "",
                summary,
                "cuerpo de prueba",
                actions,
                hints,
                timeout,
            ),
        )
        .unwrap()
}

fn cmd(args: &[&str]) {
    notifications::command(args).unwrap();
}

#[test]
fn notifications_server_lifecycle() {
    use std::io::BufRead;
    let cache = std::env::temp_dir().join(format!("aylur-notify-test-{}", std::process::id()));
    std::fs::create_dir_all(&cache).unwrap();
    let mut child = std::process::Command::new("dbus-daemon")
        .env("XDG_RUNTIME_DIR", &cache)
        .args(["--session", "--nofork", "--print-address=1"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("dbus-daemon required for notifications integration test");
    let mut address = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", address.trim());
    std::env::set_var("XDG_CACHE_HOME", &cache);
    let _bus = Bus(child, cache.clone());

    notifications::start();
    // Empty state is published on start, before the bus name is claimed.
    assert_eq!(topic("notifications")["count"], 0);
    assert_eq!(topic("notifications")["dnd"]["enabled"], false);

    let c = zbus::blocking::Connection::session().unwrap();
    let dbus = zbus::blocking::fdo::DBusProxy::new(&c).unwrap();
    wait(|| {
        dbus.name_has_owner(NAME.try_into().unwrap())
            .unwrap_or(false)
    });
    let proxy = zbus::blocking::Proxy::new(&c, NAME, PATH, NAME).unwrap();
    let signals = record_signals(&proxy);

    let caps: Vec<String> = proxy.call("GetCapabilities", &()).unwrap();
    for cap in ["actions", "body"] {
        assert!(caps.iter().any(|c| c == cap), "missing capability {cap}");
    }
    let (server, ..): (String, String, String, String) =
        proxy.call("GetServerInformation", &()).unwrap();
    assert_eq!(server, "aylur-shell");

    // Two actions; a pair with an empty label is dropped.
    let first = notify(
        &proxy,
        0,
        "Hola",
        &["ok", "Aceptar", "no", "Rechazar", "skip", ""],
        60_000,
    );
    wait(|| ids("notifications") == [first as u64]);
    let n = find(first);
    assert_eq!(n["app_name"], "Aylur Test");
    assert_eq!(n["summary"], "Hola");
    assert_eq!(n["body"], "cuerpo de prueba");
    assert_eq!(
        n["actions"],
        serde_json::json!([
            {"id": "ok", "label": "Aceptar", "index": 0},
            {"id": "no", "label": "Rechazar", "index": 1},
        ])
    );
    assert_eq!(ids("popups"), [first as u64]);
    assert_eq!(topic("notifications")["count"], 1);

    // replaces_id keeps the id and the position in the list.
    let second = notify(&proxy, 0, "Segunda", &[], 60_000);
    assert_ne!(second, first);
    wait(|| ids("notifications") == [first as u64, second as u64]);
    assert_eq!(notify(&proxy, first, "Hola otra vez", &[], 60_000), first);
    wait(|| find(first)["summary"] == "Hola otra vez");
    assert_eq!(ids("notifications"), [first as u64, second as u64]);
    assert_eq!(find(first)["actions"], serde_json::json!([]));
    // An unknown replaces_id gets a fresh id instead.
    let third = notify(&proxy, 9999, "Tercera", &["go", "Ir"], 60_000);
    assert!(third != 9999 && third != first && third != second);
    wait(|| ids("notifications").len() == 3);

    // Invoking an action emits ActionInvoked(id, key) then closes it (reason 2).
    cmd(&["action", &third.to_string(), "0"]);
    wait(|| has(&signals, "ActionInvoked", third, "go"));
    wait(|| has(&signals, "NotificationClosed", third, "2"));
    assert_eq!(ids("notifications"), [first as u64, second as u64]);
    assert!(!ids("popups").contains(&(third as u64)));
    // An out of range action index changes nothing.
    cmd(&["action", &second.to_string(), "5"]);
    assert_eq!(ids("notifications"), [first as u64, second as u64]);

    // dismiss only hides the popup; close removes it and emits reason 2.
    cmd(&["dismiss", &second.to_string()]);
    assert!(!ids("popups").contains(&(second as u64)));
    assert!(ids("notifications").contains(&(second as u64)));
    cmd(&["close", &second.to_string()]);
    wait(|| has(&signals, "NotificationClosed", second, "2"));
    assert_eq!(ids("notifications"), [first as u64]);
    // CloseNotification over D-Bus uses reason 3.
    proxy
        .call::<_, _, ()>("CloseNotification", &(first,))
        .unwrap();
    wait(|| has(&signals, "NotificationClosed", first, "3"));
    assert!(ids("notifications").is_empty());

    // dnd: turning it on clears current popups; while on, new notifications
    // are stored but never become popups; turning it off does not bring them back.
    let before = notify(&proxy, 0, "Antes de dnd", &[], 60_000);
    wait(|| ids("popups") == [before as u64]);
    cmd(&["dnd"]);
    let t = topic("notifications");
    assert_eq!(t["dnd"]["enabled"], true);
    assert_eq!(t["dnd"]["state"], "on");
    assert!(ids("popups").is_empty());
    let quiet = notify(&proxy, 0, "Silenciosa", &[], 60_000);
    wait(|| ids("notifications").contains(&(quiet as u64)));
    assert!(ids("popups").is_empty());
    cmd(&["dnd"]);
    assert_eq!(topic("notifications")["dnd"]["enabled"], false);
    assert_eq!(topic("notifications")["dnd"]["state"], "off");
    assert!(ids("popups").is_empty());

    // expire_timeout ends the popup but keeps the notification.
    let short = notify(&proxy, 0, "Corta", &[], 300);
    wait(|| ids("popups") == [short as u64]);
    wait(|| ids("popups").is_empty());
    assert!(ids("notifications").contains(&(short as u64)));

    // clear empties the list, closing each one, and persists the empty list.
    let all = ids("notifications");
    assert_eq!(all.len(), 3);
    cmd(&["clear"]);
    assert!(ids("notifications").is_empty());
    assert_eq!(topic("notifications")["count"], 0);
    for id in all {
        wait(|| has(&signals, "NotificationClosed", id as u32, "2"));
    }
    let saved = std::fs::read_to_string(cache.join("bar-daemon/notifications.json")).unwrap();
    assert_eq!(saved, "[]");

    for bad in [
        &["close", "x"][..],
        &["action", "1"],
        &["action", "1", "x"],
        &["nope"],
    ] {
        assert!(notifications::command(bad).is_err());
    }
}
