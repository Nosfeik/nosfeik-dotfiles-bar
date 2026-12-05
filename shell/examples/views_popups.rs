//! Offscreen renders of the calendar, media, quicksettings and powermenu
//! views into target/shots/views_popups/ (no X needed).
//!
//!     cargo run --release --example views_popups
//!
//! For each view it writes:
//! * `<view>_<pos>.png`      the transparent window, as the engine draws it
//! * `<view>_<pos>_desk.png` the same composed over the empty desktop of the
//!   reference capture, to compare with `shell/reference/<view>_<pos>.png`
//! * `<view>_<pos>_cmp.png`  reference crop | our crop, side by side
//!
//! and prints the bounding box of the panel background (#171717) in both.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use aylur_shell::ui::{render_to_png, render_to_png_at, Screen};
use aylur_shell::views::{popups, BarPos, Msg, State};
use image::{GenericImage, GenericImageView, Rgba, RgbaImage};
use serde_json::{json, Value};

const W: u32 = 1566;
const H: u32 = 840;

fn manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn load_topics() -> HashMap<&'static str, Value> {
    let dir = manifest().join("reference/topics");
    let mut out = HashMap::new();
    for name in [
        "sys",
        "volume",
        "notifications",
        "media",
        "media_positions",
        "wm",
        "keyboard",
        "weather",
    ] {
        let v = std::fs::read_to_string(dir.join(format!("{name}.json")))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or(Value::Null);
        out.insert(name, v);
    }
    out
}

fn state(pos: BarPos, topics: &HashMap<&'static str, Value>) -> State {
    State {
        pos,
        screen: Screen { width: W, height: H },
        topics: topics.clone(),
        open: HashSet::new(),
        launcher_query: String::new(),
        clipboard_query: String::new(),
        ui: HashMap::new(),
    }
}

/// Players, positions and notifications to exercise the lists.
fn fake_topics(topics: &mut HashMap<&'static str, Value>) {
    let repo = manifest().join("..");
    let cover = repo.join("eww/assets/wallpapers/1.jpeg");
    let cover2 = repo.join("eww/assets/wallpapers/4.jpeg");
    let player = |name: &str, title: &str, artist: &str, cover: &Path, status: &str, icon: &str| {
        json!({
            "busName": format!("org.mpris.MediaPlayer2.{name}"), "name": name, "icon": icon,
            "artist": artist, "title": title, "cover": cover.to_string_lossy(), "status": status,
            "canNext": true, "canPrev": name != "mpv", "canPlay": true,
            "shuffle": if name == "spotify" { json!(true) } else { Value::Null },
            "loop": if name == "spotify" { json!("Playlist") } else { json!("None") },
            "volume": if name == "spotify" { 65.0 } else { 40.0 }, "length": 245.0, "lengthStr": "4:05"
        })
    };
    let spotify = player("spotify", "Midnight City", "M83", &cover, "Playing", "\u{F04C7}");
    let mpv = player("mpv", "big_buck_bunny_1080p.mkv", "Unknown artist", &cover2, "Paused", "\u{F0381}");
    topics.insert("media", json!({ "preferred": spotify, "players": [spotify, mpv] }));
    topics.insert(
        "media_positions",
        json!({
            "spotify": {"position": 98.0, "positionStr": "1:38", "length": 245.0, "lengthStr": "4:05"},
            "mpv": {"position": 12.0, "positionStr": "0:12", "length": 245.0, "lengthStr": "4:05"}
        }),
    );
    let n = |id: u32, summary: &str, body: &str, image: Value, actions: Value| {
        json!({"id": id, "app_name": "notify-send", "app_icon": "", "summary": summary, "body": body,
               "actions": actions, "time": {"hour": "16", "minute": format!("{:02}", 50 + id)}, "image": image})
    };
    topics.insert(
        "notifications",
        json!({
            "dnd": {"enabled": false, "state": "off", "icon": "\u{F009A}"}, "count": 3, "icon": "\u{F116B}",
            "notifications": [
                n(3, "Prueba", "Notificación de referencia para el port", Value::Null, json!([])),
                n(2, "Spotify", "Midnight City — M83", json!(cover.to_string_lossy()),
                  json!([{"id": "prev", "label": "Previous", "index": 0}, {"id": "next", "label": "Next", "index": 1}])),
                n(1, "Burp Suite", "Scan finished: 3 issues found on https://example.com/api/v1/login, review them in the dashboard", Value::Null,
                  json!([{"id": "open", "label": "Open", "index": 0}])),
            ],
            "popups": []
        }),
    );
}

fn over(dst: &mut RgbaImage, src: &RgbaImage) {
    for (x, y, p) in src.enumerate_pixels() {
        let a = p[3] as u32;
        if a == 0 {
            continue;
        }
        let d = dst.get_pixel_mut(x, y);
        for c in 0..3 {
            d[c] = ((p[c] as u32 * a + d[c] as u32 * (255 - a)) / 255) as u8;
        }
        d[3] = 255;
    }
}

/// Bounding box of exact #171717 pixels outside the bar.
fn panel_bbox(img: &RgbaImage, pos: BarPos) -> Option<(u32, u32, u32, u32)> {
    let (x0, y0) = if pos == BarPos::Left { (62, 0) } else { (0, 37) };
    let mut b: Option<(u32, u32, u32, u32)> = None;
    for y in y0..img.height() {
        for x in x0..img.width() {
            let p = img.get_pixel(x, y);
            if p[0] == 0x17 && p[1] == 0x17 && p[2] == 0x17 && p[3] == 255 {
                b = Some(match b {
                    None => (x, y, x, y),
                    Some((a, b2, c, d)) => (a.min(x), b2.min(y), c.max(x), d.max(y)),
                });
            }
        }
    }
    b
}

fn side_by_side(a: &RgbaImage, b: &RgbaImage, rect: (u32, u32, u32, u32)) -> RgbaImage {
    let (x, y, w, h) = rect;
    let mut out = RgbaImage::from_pixel(w * 2 + 4, h, Rgba([255, 0, 255, 255]));
    let ca = a.view(x, y, w, h).to_image();
    let cb = b.view(x, y, w, h).to_image();
    let _ = out.copy_from(&ca, 0, 0);
    let _ = out.copy_from(&cb, w + 4, 0);
    out
}

fn main() -> Result<(), String> {
    let repo = manifest().join("..");
    std::env::set_var("AYLUR_SHELL_ASSETS", repo.join("eww/assets"));
    let out = manifest().join("target/shots/views_popups");
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let reference = manifest().join("reference");

    let mut real = load_topics();
    let mut fake = real.clone();
    // The quicksettings captures were taken with an empty list.
    if let Some(n) = real.get_mut("notifications") {
        n["notifications"] = json!([]);
    }
    fake_topics(&mut fake);

    type View = fn(&State) -> aylur_shell::ui::Element<Msg>;
    let views: [(&str, View, bool); 5] = [
        ("calendar", popups::calendar, false),
        ("media", popups::media, true),
        ("quicksettings", popups::quicksettings, false),
        ("quicksettings_full", popups::quicksettings, true),
        ("powermenu", popups::powermenu, false),
    ];
    for pos in [BarPos::Left, BarPos::Top] {
        let p = pos.as_str();
        // media_<pos>.png has no popup: the bare desktop with the bar.
        let desk = image::open(reference.join(format!("media_{p}.png"))).map_err(|e| e.to_string())?.to_rgba8();
        for (name, view, use_fake) in views {
            let st = state(pos, if use_fake { &fake } else { &real });
            let el = view(&st);
            let t = std::time::Instant::now();
            let file = out.join(format!("{name}_{p}.png"));
            render_to_png(&el, W, H, &file)?;
            let elapsed = t.elapsed();
            let mine = image::open(&file).map_err(|e| e.to_string())?.to_rgba8();
            let mut composed = desk.clone();
            over(&mut composed, &mine);
            composed.save(out.join(format!("{name}_{p}_desk.png"))).map_err(|e| e.to_string())?;

            let ours = panel_bbox(&composed, pos);
            let ref_path = reference.join(format!("{name}_{p}.png"));
            let theirs = image::open(&ref_path).ok().map(|i| i.to_rgba8());
            let ref_box = theirs.as_ref().and_then(|r| panel_bbox(r, pos));
            println!("{name:>18} {p:<4} {elapsed:>9.2?}  ours {ours:?}  reference {ref_box:?}");
            if name == "powermenu" {
                for (x, y) in [(700, 150), (1140, 800), (1300, 820)] {
                    let r = theirs.as_ref().map(|r| *r.get_pixel(x, y));
                    println!("    pixel ({x},{y}) ours {:?} reference {:?}", composed.get_pixel(x, y), r);
                }
            }
            if let (Some(r), Some(a), Some(b)) = (theirs.as_ref(), ours, ref_box) {
                let x = a.0.min(b.0).saturating_sub(16);
                let y = a.1.min(b.1).saturating_sub(16);
                let w = (a.2.max(b.2) + 16).min(W - 1) - x;
                let h = (a.3.max(b.3) + 16).min(H - 1) - y;
                side_by_side(r, &composed, (x, y, w, h))
                    .save(out.join(format!("{name}_{p}_cmp.png")))
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    // Hover states: first notification (red close button) and a power button.
    let mut st = state(BarPos::Left, &fake);
    st.ui.insert("quicksettings_hover", 3);
    let el = popups::quicksettings(&st);
    render_to_png_at(&el, W, H, Some((300.0, 120.0)), &out.join("quicksettings_hover_left.png"))?;
    let el = popups::powermenu(&st);
    render_to_png_at(&el, W, H, Some((780.0, 400.0)), &out.join("powermenu_hover_left.png"))?;

    println!("wrote PNGs to {}", out.display());
    Ok(())
}
