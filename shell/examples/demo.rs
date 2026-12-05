//! Live demo of the engine on X11: a left dock bar, a close-on-outside
//! overlay popup, a click-through OSD and a managed launcher dialog.
//!
//!     cargo run --release --example demo
//!
//! Env: DEMO_OPEN=popup,launcher,osd opens windows at start;
//!      DEMO_QUIT_AFTER=<secs> quits through the bus (for measurements);
//!      DEMO_TOGGLE_EVERY=<secs> toggles the popup through bus commands.
//! Clicking the launcher icon toggles the popup, the clock toggles the
//! launcher dialog, the power button closes everything.

mod common;

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use aylur_shell::bus;
use aylur_shell::ui::*;
use common::*;

struct DemoApp {
    d: Demo,
    osd: bool,
}

impl App for DemoApp {
    type Msg = Msg;

    fn windows(&self) -> Vec<WindowSpec> {
        let mut v = vec![WindowSpec { name: "bar_left".into(), kind: WindowKind::Dock { edge: Edge::Left, thickness: 69 } }];
        if self.d.popup {
            v.push(WindowSpec {
                name: "popup".into(),
                kind: WindowKind::Overlay { rect: None, close_on_outside: true, click_through: false },
            });
        }
        if self.osd {
            v.push(WindowSpec {
                name: "osd".into(),
                kind: WindowKind::Overlay { rect: None, close_on_outside: false, click_through: true },
            });
        }
        if self.d.dialog {
            v.push(WindowSpec {
                name: "launcher".into(),
                kind: WindowKind::Dialog { rect: Some(Rect { x: 700, y: 250, w: 460, h: 420 }) },
            });
        }
        v
    }

    fn view(&self, window: &str, _screen: Screen) -> Element<Msg> {
        match window {
            "bar_left" => self.d.bar(),
            "popup" => self.d.popup(69.0),
            "osd" => self.d.osd(),
            "launcher" => self.d.launcher(),
            _ => text("?"),
        }
    }

    fn update(&mut self, msg: Msg) -> Vec<Effect> {
        eprintln!("demo: update {msg:?}");
        let toggles = matches!(msg, Msg::TogglePopup | Msg::ToggleDialog | Msg::Close | Msg::Submit);
        let spawn = if let Msg::Spawn(s) = &msg { Some(Effect::Spawn(format!("echo 'demo: spawned {s}' >&2"))) } else { None };
        if let Msg::Volume(_) = msg {
            self.osd = true;
        }
        self.d.update(msg);
        let mut fx: Vec<Effect> = spawn.into_iter().collect();
        if toggles || self.osd {
            fx.push(Effect::WindowsChanged);
        }
        fx
    }

    fn on_topic(&mut self, topic: &str, value: &serde_json::Value) -> Vec<String> {
        if topic != "sys" {
            return vec![];
        }
        self.d.cpu = value["cpu"].as_f64().unwrap_or(0.0) as f32;
        self.d.minutes = value["minutes"].as_str().unwrap_or("00").to_string();
        vec!["bar_left".into(), "popup".into()]
    }

    fn on_command(&mut self, args: &[String]) -> (Result<(), String>, Vec<Effect>) {
        eprintln!("demo: command {args:?}");
        match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
            ["toggle", "popup"] => {
                self.d.popup = !self.d.popup;
                (Ok(()), vec![Effect::WindowsChanged])
            }
            ["toggle", "launcher"] => {
                self.d.dialog = !self.d.dialog;
                (Ok(()), vec![Effect::WindowsChanged])
            }
            ["quit"] => (Ok(()), vec![Effect::Quit]),
            _ => (Err(format!("unknown command {args:?}")), vec![]),
        }
    }

    fn on_outside_click(&mut self, window: &str) -> Vec<Effect> {
        eprintln!("demo: outside {window}");
        match window {
            "popup" => self.d.popup = false,
            "launcher" => self.d.dialog = false,
            _ => return vec![],
        }
        vec![Effect::WindowsChanged]
    }

    fn on_key(&mut self, window: &str, key: KeyPress) -> Vec<Effect> {
        eprintln!("demo: key {window} {key:?}");
        vec![]
    }
}

/// (cpu ms used so far, VmRSS kB, VmHWM kB) of this process.
fn self_stats() -> (u64, u64, u64) {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let after = stat.rsplit(')').next().unwrap_or("");
    let f: Vec<&str> = after.split_whitespace().collect();
    // fields after ")" start at index 3 (state): utime = 14th, stime = 15th field overall
    let ticks = f.get(11).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) + f.get(12).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    let hz = 100; // USER_HZ on Linux
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let kb = |key: &str| {
        status
            .lines()
            .find(|l| l.starts_with(key))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    };
    (ticks * 1000 / hz, kb("VmRSS:"), kb("VmHWM:"))
}

fn env_secs(name: &str) -> Option<f64> {
    std::env::var(name).ok()?.parse().ok()
}

fn main() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/shots");
    let img = make_test_image(&dir.join("test-cover.png"));
    let mut app = DemoApp { d: Demo::new(img), osd: false };
    let open = std::env::var("DEMO_OPEN").unwrap_or_default();
    app.d.popup = open.contains("popup");
    app.d.dialog = open.contains("launcher");
    app.osd = open.contains("osd");

    // A fake "sys" service: one publish per second, like services/sys
    // (DEMO_NO_SYS=1 disables it to measure a truly idle loop).
    let sys = std::env::var_os("DEMO_NO_SYS").is_none();
    std::thread::spawn(move || {
        if !sys {
            return;
        }
        let mut n = 0u64;
        loop {
            let cpu = ((n as f64 * 0.7).sin() * 0.4 + 0.5).clamp(0.0, 1.0);
            bus::publish("sys", &serde_json::json!({ "cpu": cpu, "minutes": format!("{:02}", n % 60) }));
            n += 1;
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    if let Some(s) = env_secs("DEMO_TOGGLE_EVERY") {
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs_f64(s));
            let (tx, rx) = mpsc::channel();
            bus::command(vec!["toggle".into(), "popup".into()], tx);
            eprintln!("demo: toggle reply {:?}", rx.recv());
        });
    }
    if let Some(s) = env_secs("DEMO_QUIT_AFTER") {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs_f64(s));
            let (tx, _rx) = mpsc::channel();
            bus::command(vec!["quit".into()], tx);
        });
    }
    if let Some(s) = env_secs("DEMO_STATS_EVERY") {
        std::thread::spawn(move || {
            let start = std::time::Instant::now();
            let mut last = self_stats().0;
            loop {
                std::thread::sleep(Duration::from_secs_f64(s));
                let (cpu, rss, hwm) = self_stats();
                eprintln!(
                    "stats: t={:.0}s cpu_total={cpu}ms cpu_last={}ms ({:.2}%) rss={rss}kB peak={hwm}kB",
                    start.elapsed().as_secs_f64(),
                    cpu - last,
                    (cpu - last) as f64 / (s * 10.0)
                );
                last = cpu;
            }
        });
    }
    let r = run(app);
    let (cpu, rss, hwm) = self_stats();
    eprintln!("demo: exit cpu_total={cpu}ms rss={rss}kB peak={hwm}kB");
    if let Err(e) = r {
        eprintln!("demo: {e}");
        std::process::exit(1);
    }
}
