//! Offscreen renders of the bar and OSD views with the topic values captured
//! in the VM (reference/topics) plus fake data, into target/shots/views_bar/.
//! Also writes `cmp_*.png`: the reference screenshot and our render of the
//! same region side by side (reference left), zoomed.
//!
//!     cargo run --release --example views_bar

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use aylur_shell::bus::TOPICS;
use aylur_shell::ui::{render_to_png, render_to_png_at, Element, Screen};
use aylur_shell::views::{bar, osd, BarPos, Msg, State};
use image::{imageops, Rgba, RgbaImage};
use serde_json::{json, Value};

const W: u32 = 1566;
const H: u32 = 840;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn state(pos: BarPos) -> State {
    let mut topics = HashMap::new();
    for name in TOPICS {
        let p = root().join(format!("reference/topics/{name}.json"));
        if let Ok(s) = std::fs::read_to_string(&p) {
            if let Ok(v) = serde_json::from_str::<Value>(&s) {
                topics.insert(*name, v);
            }
        }
    }
    State {
        pos,
        screen: Screen { width: W, height: H },
        topics,
        open: HashSet::new(),
        launcher_query: String::new(),
        clipboard_query: String::new(),
        ui: HashMap::new(),
    }
}

/// Busy session: occupied workspaces, i3 mode, a playing player, caps lock,
/// unread notifications, muted mic, volume revealed.
fn busy(st: &mut State, cover: &Path) {
    st.topics.insert(
        "wm",
        json!({"active":2,"active_empty":false,"mode":"resize","workspaces":[
            {"id":1,"windows":2},{"id":2,"windows":1},{"id":3,"windows":0},{"id":4,"windows":3},{"id":5,"windows":0}]}),
    );
    let player = json!({"busName":"org.mpris.MediaPlayer2.spotify","name":"spotify","icon":"\u{f1bc}",
        "artist":"Daft Punk","title":"Instant Crush","cover":cover,"status":"Playing","canNext":true,
        "canPrev":true,"canPlay":true,"shuffle":false,"loop":"None","volume":0.8,"length":337.0,"lengthStr":"5:37"});
    st.topics.insert("media", json!({"preferred":player.clone(),"players":[player]}));
    if let Some(k) = st.topics.get_mut("keyboard") {
        k["caps"] = json!(true);
    }
    if let Some(v) = st.topics.get_mut("volume") {
        v["mute"] = json!({"state":"on","icon":"\u{f036d}"});
    }
    let notes = fake_notifications(cover);
    st.topics.insert("notifications", notes);
    st.ui.insert("bar_reveal_volume", 1);
}

fn fake_notifications(cover: &Path) -> Value {
    let list = json!([
        {"id":3,"app_name":"Firefox","app_icon":"","summary":"Descarga completa",
         "body":"kali-linux-2026.4-installer-amd64.iso se guardó en ~/Descargas. Tamaño: 4.1 GB, tardó 12 minutos.",
         "actions":[{"id":"open","label":"Abrir","index":0},{"id":"folder","label":"Mostrar carpeta","index":1}],
         "time":{"hour":"16","minute":"58"},"image":cover},
        {"id":2,"app_name":"notify-send","app_icon":"","summary":"Prueba","body":"Notificación de referencia para el port",
         "actions":[],"time":{"hour":"16","minute":"53"},"image":null},
        {"id":1,"app_name":"Burp Suite","app_icon":"","summary":"Scan terminado","body":"3 issues de severidad alta.",
         "actions":[{"id":"view","label":"Ver","index":0}],"time":{"hour":"16","minute":"40"},"image":null}
    ]);
    json!({"dnd":{"enabled":false,"state":"off","icon":"\u{f009a}"},"count":3,"icon":"\u{f116b}",
           "notifications":list.clone(),"popups":list})
}

fn render(el: &Element<Msg>, w: u32, h: u32, out: &Path, name: &str) -> PathBuf {
    let p = out.join(name);
    render_to_png(el, w, h, &p).expect("render");
    p
}

fn load(p: &Path) -> RgbaImage {
    image::open(p).expect("open png").to_rgba8()
}

/// Our window drawn at (x, y) over a flat canvas of the wallpaper color.
fn compose(win: &Path, x: i64, y: i64, bg: Rgba<u8>) -> RgbaImage {
    let mut canvas = RgbaImage::from_pixel(W, H, bg);
    imageops::overlay(&mut canvas, &load(win), x, y);
    canvas
}

/// Reference | ours, cropped to (x, y, w, h) and zoomed.
fn compare(reference: &RgbaImage, ours: &RgbaImage, r: (u32, u32, u32, u32), zoom: u32, out: &Path) {
    let (x, y, w, h) = r;
    let a = imageops::crop_imm(reference, x, y, w, h).to_image();
    let b = imageops::crop_imm(ours, x, y, w, h).to_image();
    let vertical = w > h;
    let (cw, ch) = if vertical { (w, h * 2 + 2) } else { (w * 2 + 2, h) };
    let mut c = RgbaImage::from_pixel(cw, ch, Rgba([255, 0, 255, 255]));
    imageops::overlay(&mut c, &a, 0, 0);
    if vertical {
        imageops::overlay(&mut c, &b, 0, h as i64 + 2);
    } else {
        imageops::overlay(&mut c, &b, w as i64 + 2, 0);
    }
    imageops::resize(&c, cw * zoom, ch * zoom, imageops::FilterType::Nearest).save(out).expect("save");
}

fn main() {
    std::env::set_var("AYLUR_SHELL_ASSETS", root().join("../eww/assets"));
    let out = root().join("target/shots/views_bar");
    std::fs::create_dir_all(&out).expect("mkdir");
    let cover = out.join("cover.png");
    if !cover.exists() {
        RgbaImage::from_fn(200, 200, |x, y| Rgba([(x + 40) as u8, (y / 2 + 60) as u8, 160, 255])).save(&cover).unwrap();
    }
    let refdir = root().join("reference");
    let ref_left = load(&refdir.join("bar_left.png"));
    let ref_top = load(&refdir.join("bar_top.png"));
    let ref_osd = load(&refdir.join("osd_left_vol.png"));
    let ref_noti = load(&refdir.join("notification_popup.png"));
    let bg = *ref_left.get_pixel(700, 300);

    // ---- vertical bar, reference data
    let st = state(BarPos::Left);
    let p = render(&bar::vertical(&st), 53, H, &out, "bar_left.png");
    let ours = compose(&p, 0, 0, bg);
    ours.save(out.join("full_bar_left.png")).unwrap();
    // `--example views_bar -- probe`: print pixel rows to measure offsets.
    if std::env::args().any(|a| a == "probe") {
        for y in [100u32, 300, 420] {
            let row = |img: &RgbaImage| (0..64).map(|x| format!("{:3}", img.get_pixel(x, y)[0])).collect::<Vec<_>>().join("");
            println!("y={y}\nref {}\nour {}", row(&ref_left), row(&ours));
        }
    }
    compare(&ref_left, &ours, (0, 0, 70, 200), 4, &out.join("cmp_left_top.png"));
    compare(&ref_left, &ours, (0, 380, 70, 90), 4, &out.join("cmp_left_clock.png"));
    compare(&ref_left, &ours, (0, 550, 70, 290), 3, &out.join("cmp_left_bottom.png"));

    // ---- horizontal bar, reference data
    let st_top = state(BarPos::Top);
    let p = render(&bar::horizontal(&st_top), W, 35, &out, "bar_top.png");
    let ours = compose(&p, 0, 0, bg);
    ours.save(out.join("full_bar_top.png")).unwrap();
    compare(&ref_top, &ours, (0, 0, 380, 40), 3, &out.join("cmp_top_left.png"));
    compare(&ref_top, &ours, (1230, 0, 336, 40), 3, &out.join("cmp_top_right.png"));

    // ---- busy session
    let mut st = state(BarPos::Left);
    busy(&mut st, &cover);
    let p = render(&bar::vertical(&st), 53, H, &out, "bar_left_busy.png");
    compose(&p, 0, 0, bg).save(out.join("full_bar_left_busy.png")).unwrap();
    // pointer over workspace 3 (hover color)
    render_to_png_at(&bar::vertical(&st), 53, H, Some((26.0, 116.0)), &out.join("bar_left_busy_hover.png")).unwrap();
    let mut st_top = state(BarPos::Top);
    busy(&mut st_top, &cover);
    let p = render(&bar::horizontal(&st_top), W, 35, &out, "bar_top_busy.png");
    compose(&p, 0, 0, bg).save(out.join("full_bar_top_busy.png")).unwrap();

    // ---- volume osd
    let st = state(BarPos::Left);
    let p = render(&osd::volume(&st), W, H, &out, "osd.png");
    let ours = compose(&p, 0, 0, bg);
    compare(&ref_osd, &ours, (1480, 300, 86, 240), 3, &out.join("cmp_osd.png"));

    // ---- caps lock osd
    let mut st = state(BarPos::Left);
    st.topics.insert("lock_osd", json!({"caps":true,"num":false,"seq":1}));
    render(&osd::lock(&st), W, H, &out, "lock_osd_on.png");
    st.topics.insert("lock_osd", json!({"caps":false,"num":false,"seq":2}));
    let p = render(&osd::lock(&st), W, H, &out, "lock_osd_off.png");
    compose(&p, 0, 0, bg).save(out.join("full_lock_osd_off.png")).unwrap();

    // ---- notification popups: the reference one, then three with hover
    let mut st = state(BarPos::Top);
    if let Some(n) = st.topics.get_mut("notifications") {
        let list = n["notifications"].clone();
        n["popups"] = list;
    }
    let p = render(&osd::notifications(&st), W, H, &out, "notifications_ref.png");
    let ours = compose(&p, 0, 0, bg);
    compare(&ref_noti, &ours, (530, 35, 506, 100), 2, &out.join("cmp_notification.png"));
    st.topics.insert("notifications", fake_notifications(&cover));
    st.ui.insert("notifications_popup_hover", 2);
    let p = render(&osd::notifications(&st), W, H, &out, "notifications.png");
    compose(&p, 0, 0, bg).save(out.join("full_notifications.png")).unwrap();
    st.pos = BarPos::Left;
    render(&osd::notifications(&st), W, H, &out, "notifications_left.png");

    println!("wrote {}", out.display());
}
