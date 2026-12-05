//! End to end on an isolated bus; never claims a name on the user's session.
#[path = "../examples/tray_support/mod.rs"]
mod fake;
use aylur_shell::{
    bus,
    services::tray::{self, Action},
};
use std::time::{Duration, Instant};
fn wait(mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !predicate() {
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn topic(name: &str) -> serde_json::Value {
    bus::last(name)
        .and_then(|s| serde_json::from_str(&s).ok())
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
#[test]
fn watcher_item_menu_lifecycle() {
    use std::io::BufRead;
    let cache = std::env::temp_dir().join(format!("aylur-tray-test-{}", std::process::id()));
    std::fs::create_dir_all(&cache).unwrap();
    let mut child = std::process::Command::new("dbus-daemon")
        .env("XDG_RUNTIME_DIR", &cache)
        .args(["--session", "--nofork", "--print-address=1"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("dbus-daemon required for tray integration test");
    let mut address = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", address.trim());
    std::env::set_var("XDG_CACHE_HOME", &cache);
    let _bus = Bus(child, cache);
    tray::start();
    let (c, status, log) = fake::connect().unwrap();
    wait(|| fake::register(&c).is_ok());
    wait(|| {
        topic("tray")["items"]
            .as_array()
            .is_some_and(|i| i.len() == 1)
    });
    let watcher = zbus::blocking::Proxy::new(
        &c,
        "org.kde.StatusNotifierWatcher",
        "/StatusNotifierWatcher",
        "org.kde.StatusNotifierWatcher",
    )
    .unwrap();
    assert!(watcher
        .get_property::<bool>("IsStatusNotifierHostRegistered")
        .unwrap());
    assert_eq!(watcher.get_property::<i32>("ProtocolVersion").unwrap(), 0);
    assert_eq!(
        watcher
            .get_property::<Vec<String>>("RegisteredStatusNotifierItems")
            .unwrap()
            .len(),
        1
    );
    let host = format!("org.kde.StatusNotifierHost-{}", std::process::id());
    assert!(zbus::blocking::fdo::DBusProxy::new(&c)
        .unwrap()
        .name_has_owner(host.as_str().try_into().unwrap())
        .unwrap());
    drop(watcher);
    let item = topic("tray")["items"][0].clone();
    assert_eq!(item["id"], "fake-tray");
    assert_eq!(item["title"], "Telegram · prueba SNI");
    let path = item["icon"]["png_path"].as_str().unwrap();
    let image = image::open(path).unwrap();
    assert_eq!((image.width(), image.height()), (24, 24));
    let key = format!(
        "{}{}",
        item["service"].as_str().unwrap(),
        item["path"].as_str().unwrap()
    );
    tray::action(key.clone(), Action::Activate);
    wait(|| {
        topic("tray_menu")["root"]["children"]
            .as_array()
            .is_some_and(|c| c.len() == 7)
    });
    let menu = topic("tray_menu");
    assert_eq!(menu["root"]["children"][1]["checked"], true);
    assert_eq!(menu["root"]["children"][3]["enabled"], false);
    tray::action(key.clone(), Action::Secondary);
    tray::action(key.clone(), Action::Scroll(120));
    tray::action(key.clone(), Action::Click(2));
    tray::action(key.clone(), Action::Menu(5));
    wait(|| {
        let log = log.lock().unwrap();
        [
            "activate",
            "show:0",
            "secondary",
            "scroll:120:vertical",
            "event:2:clicked",
            "show:5",
        ]
        .iter()
        .all(|v| log.iter().any(|s| s == v))
    });
    wait(|| topic("tray_menu")["root"]["children"][0]["id"] == 6);
    *status.lock().unwrap() = "Passive".into();
    c.emit_signal(
        None::<&str>,
        "/StatusNotifierItem",
        "org.kde.StatusNotifierItem",
        "NewStatus",
        &("Passive",),
    )
    .unwrap();
    wait(|| topic("tray")["items"][0]["status"] == "Passive");
    *status.lock().unwrap() = "NeedsAttention".into();
    c.emit_signal(
        None::<&str>,
        "/StatusNotifierItem",
        "org.kde.StatusNotifierItem",
        "NewIcon",
        &(),
    )
    .unwrap();
    wait(|| topic("tray")["items"][0]["icon"]["name"] == "dialog-warning");
    // The alternative registration form is a well-known bus service, with the
    // conventional object path. Both registrations disappear with their owner.
    c.request_name("org.example.AylurFakeTray").unwrap();
    {
        let watcher = zbus::blocking::Proxy::new(
            &c,
            "org.kde.StatusNotifierWatcher",
            "/StatusNotifierWatcher",
            "org.kde.StatusNotifierWatcher",
        )
        .unwrap();
        watcher
            .call::<_, _, ()>(
                "RegisterStatusNotifierItem",
                &("org.example.AylurFakeTray",),
            )
            .unwrap();
    }
    wait(|| {
        topic("tray")["items"]
            .as_array()
            .is_some_and(|a| a.len() == 2)
    });
    drop(c);
    wait(|| {
        topic("tray")["items"]
            .as_array()
            .is_some_and(|i| i.is_empty())
    });
}
