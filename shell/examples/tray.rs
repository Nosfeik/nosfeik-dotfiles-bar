//! `tray --item`: fake item on the real session; Ctrl-C removes it.
//! `tray --host`: run only the tray service, leaving the installed bar alone.
//! `dbus-run-session -- .../tray --shots`: exercise SNI and render offscreen.
mod tray_support;
use aylur_shell::{
    bus,
    services::tray,
    ui,
    views::{self, BarPos, State},
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::{Duration, Instant},
};
fn wait(mut f: impl FnMut() -> bool) -> Result<(), String> {
    let until = Instant::now() + Duration::from_secs(10);
    while !f() {
        if Instant::now() > until {
            return Err("tray timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}
fn topic(name: &str) -> serde_json::Value {
    bus::last(name)
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}
fn main() -> Result<(), String> {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "--item".into());
    if mode == "--host" {
        tray::start();
        loop {
            std::thread::sleep(Duration::from_secs(1));
            if let Some(s) = bus::last("tray") {
                println!("{s}");
            }
        }
    }
    if mode == "--shots" {
        tray::start();
    }
    let (c, _status, _log) = tray_support::connect().map_err(|e| e.to_string())?;
    wait(|| tray_support::register(&c).is_ok())?;
    if mode != "--shots" {
        println!(
            "Fake SNI registered as {}; Ctrl-C to remove",
            c.unique_name().unwrap()
        );
        loop {
            std::thread::park();
        }
    }
    wait(|| {
        topic("tray")["items"]
            .as_array()
            .is_some_and(|a| !a.is_empty())
    })?;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let out = root.join("target/tray");
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let topics = bus::TOPICS
        .iter()
        .filter_map(|name| {
            let data =
                std::fs::read_to_string(root.join(format!("reference/topics/{name}.json"))).ok()?;
            Some((*name, serde_json::from_str(&data).ok()?))
        })
        .collect();
    let mut st = State {
        pos: BarPos::Top,
        screen: ui::Screen {
            width: 1566,
            height: 840,
        },
        topics,
        open: HashSet::new(),
        launcher_query: String::new(),
        clipboard_query: String::new(),
        ui: HashMap::new(),
    };
    st.topics.insert("tray", topic("tray"));
    ui::render_to_png(
        &views::bar::horizontal(&st),
        1566,
        35,
        &out.join("bar-tray.png"),
    )?;
    st.pos = BarPos::Left;
    ui::render_to_png(
        &views::bar::vertical(&st),
        53,
        840,
        &out.join("bar-tray-vertical.png"),
    )?;
    let i = &topic("tray")["items"][0];
    let key = format!(
        "{}{}",
        i["service"].as_str().unwrap(),
        i["path"].as_str().unwrap()
    );
    tray::action(key, tray::Action::Menu(0));
    wait(|| topic("tray_menu")["root"].is_object())?;
    st.topics.insert("tray_menu", topic("tray_menu"));
    ui::render_to_png(
        &views::tray::menu(&st, st.screen),
        360,
        360,
        &out.join("tray-menu.png"),
    )?;
    std::fs::write(out.join("topic.json"), topic("tray").to_string()).map_err(|e| e.to_string())?;
    println!("wrote {}", out.display());
    Ok(())
}
