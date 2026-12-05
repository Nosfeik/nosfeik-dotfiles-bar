//! Tray chevron + overflow popup with fake items, offscreen (no D-Bus):
//! collapsed and expanded, top and left bar, 1x and 1.6x.
//!
//!     cargo run --release --example tray_arrow
//!
//! Writes target/tray-arrow/{top,left}-{collapsed,expanded}-{1x,1.6x}.png,
//! a crop of the screen around the tray (bar window + popup window composited).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use aylur_shell::bus::TOPICS;
use aylur_shell::ui::scale::Scale;
use aylur_shell::ui::{render_to_png_scaled, Element, Screen};
use aylur_shell::views::{bar, tray, BarPos, Msg, State, LEFT_DOCK, TOP_RESERVED};
use image::{imageops, Rgba, RgbaImage};
use serde_json::{json, Value};

const W: u32 = 1566;
const H: u32 = 840;
const APPS: &str = "/usr/share/icons/hicolor/scalable/apps";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn state(pos: BarPos) -> State {
    let mut topics = HashMap::new();
    for name in TOPICS {
        let p = root().join(format!("reference/topics/{name}.json"));
        if let Some(v) = std::fs::read_to_string(&p).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()) {
            topics.insert(*name, v);
        }
    }
    let names = ["blueman", "org.pulseaudio.pavucontrol", "htop", "nvtop", "org.kde.dolphin", "spectacle", "kup"];
    let mut items: Vec<Value> = names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            json!({"id": n, "service": format!(":1.{i}"), "path": "/StatusNotifierItem", "title": n,
                "status": "Active", "icon": {"name": n, "theme_path": APPS}})
        })
        .collect();
    // Passive items stay hidden.
    items.push(json!({"id": "p", "service": ":1.99", "path": "/I", "title": "p", "status": "Passive", "icon": {}}));
    topics.insert("tray", json!({ "items": items }));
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

fn render(el: Element<Msg>, w: u32, h: u32, scale: Scale, tmp: &Path) -> Result<RgbaImage, String> {
    render_to_png_scaled(el, w, h, scale, None, tmp)?;
    Ok(image::open(tmp).map_err(|e| e.to_string())?.to_rgba8())
}

fn shot(pos: BarPos, open: bool, factor: f32, out: &Path) -> Result<(), String> {
    let scale = Scale::new(factor);
    let px = |v: u32| scale.px(v as f32) as u32;
    let mut st = state(pos);
    if open {
        st.open.insert(tray::POPUP);
    }
    let tmp = out.with_extension("tmp.png");
    let mut screen = RgbaImage::from_pixel(px(W), px(H), Rgba([0x3b, 0x42, 0x52, 255]));
    let (bar_img, crop) = match pos {
        BarPos::Top => (render(bar::horizontal(&st), W, TOP_RESERVED, scale, &tmp)?, (W - 760, 0, 760, 190)),
        BarPos::Left => (render(bar::vertical(&st), LEFT_DOCK, H, scale, &tmp)?, (0, H - 460, 340, 460)),
    };
    imageops::overlay(&mut screen, &bar_img, 0, 0);
    if open {
        let popup = render(tray::popup(&st, st.screen), W, H, scale, &tmp)?;
        imageops::overlay(&mut screen, &popup, 0, 0);
    }
    let _ = std::fs::remove_file(&tmp);
    let (x, y, w, h) = crop;
    imageops::crop_imm(&screen, px(x), px(y), px(w), px(h))
        .to_image()
        .save(out)
        .map_err(|e| e.to_string())
}

fn main() -> Result<(), String> {
    std::env::set_var("AYLUR_SHELL_ASSETS", root().join("../eww/assets"));
    let dir = root().join("target/tray-arrow");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for (pos, p) in [(BarPos::Top, "top"), (BarPos::Left, "left")] {
        for (open, o) in [(false, "collapsed"), (true, "expanded")] {
            for (factor, f) in [(1.0, "1x"), (1.6, "1.6x")] {
                let out = dir.join(format!("{p}-{o}-{f}.png"));
                shot(pos, open, factor, &out)?;
                println!("{}", out.display());
            }
        }
    }
    Ok(())
}
